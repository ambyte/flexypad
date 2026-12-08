//! One agent run: builds the rig agent for the chat's model and mode, streams it on the AI
//! runtime and reports what happens as [`RunEvent`]s. The agent, its tools and its MCP
//! connections live and die inside the runtime task.

use futures::StreamExt as _;
use futures::channel::mpsc;
use rig::DynModel;
use rig::agent::{
    AgentHook, HookContext, InvalidToolCallAction, InvalidToolCallContext, MultiTurnStreamItem,
};
use rig::completion::Message;
use rig::operation::Completion;
use rig::streaming::{Item, StreamEvent};
use rig::tool::DynamicTool;

use super::config::{AgentMode, McpServer, ProviderEntry};
use super::mcp::{self, ResolvedServer};
use super::prompt::{self, FileInfo};
use super::providers;
use super::runtime::{self, AbortOnDrop};
use super::tools::{self, SharedCopy};

/// Model calls one request may make: each tool call costs one.
const ASK_MAX_TURNS: usize = 16;
const AGENT_MAX_TURNS: usize = 48;

pub struct RunRequest {
    pub provider: ProviderEntry,
    pub model: String,
    pub mode: AgentMode,
    pub file: FileInfo,
    pub copy: SharedCopy,
    pub history: Vec<Message>,
    pub prompt: String,
    pub mcp_servers: Vec<McpServer>,
}

pub enum RunEvent {
    /// A fragment of the assistant's answer.
    Text(String),
    /// The text since the last tool call belonged to a turn that is being retried.
    DiscardText,
    /// The agent called a tool; `detail` is a short summary of the arguments.
    ToolCall {
        name: String,
        detail: String,
    },
    /// The last call of this tool failed (the model sees why and may retry).
    ToolFailed {
        name: String,
    },
    /// Something the user should know that does not stop the run (an MCP server failed).
    Notice(String),
    /// The run finished; `messages` continue the conversation history.
    Done {
        messages: Vec<Message>,
    },
    Failed(String),
}

pub fn start(request: RunRequest) -> (AbortOnDrop, mpsc::UnboundedReceiver<RunEvent>) {
    let (sender, receiver) = mpsc::unbounded();
    let (abort, _) = runtime::spawn(async move {
        let event = match run(request, &sender).await {
            Ok(messages) => RunEvent::Done { messages },
            Err(error) => RunEvent::Failed(error),
        };
        sender.unbounded_send(event).ok();
    });
    (abort, receiver)
}

async fn run(
    request: RunRequest,
    events: &mpsc::UnboundedSender<RunEvent>,
) -> Result<Vec<Message>, String> {
    let RunRequest {
        provider,
        model,
        mode,
        file,
        copy,
        history,
        prompt,
        mcp_servers,
    } = request;
    let send = |event| {
        events.unbounded_send(event).ok();
    };

    let (key, resolved) = tokio::task::spawn_blocking({
        let provider = provider.clone();
        move || {
            let key = provider.key.resolve(&provider.secret_key());
            let servers: Vec<Result<ResolvedServer, (String, String)>> = mcp_servers
                .iter()
                .filter(|server| server.enabled)
                .map(|server| {
                    ResolvedServer::resolve(server).map_err(|error| (server.name.clone(), error))
                })
                .collect();
            (key, servers)
        }
    })
    .await
    .map_err(|error| error.to_string())?;
    let key = key?;
    let mut servers = Vec::new();
    for server in resolved {
        match server {
            Ok(server) => servers.push(server),
            Err((name, error)) => send(RunEvent::Notice(format!("MCP {name}: {error}"))),
        }
    }
    let (mcp_tools, failures) = mcp::tools(servers).await;
    for (name, error) in failures {
        send(RunEvent::Notice(format!("MCP {name}: {error}")));
    }

    let model = providers::connect(&provider, key, &model)?;
    drive(
        Drive {
            model,
            mode,
            file,
            copy,
            history,
            prompt,
            mcp_tools,
        },
        events,
    )
    .await
}

/// A request with its model connected and its MCP tools listed.
struct Drive {
    model: DynModel<Completion>,
    mode: AgentMode,
    file: FileInfo,
    copy: SharedCopy,
    history: Vec<Message>,
    prompt: String,
    mcp_tools: Vec<DynamicTool>,
}

async fn drive(
    request: Drive,
    events: &mpsc::UnboundedSender<RunEvent>,
) -> Result<Vec<Message>, String> {
    let Drive {
        model,
        mode,
        file,
        copy,
        history,
        prompt,
        mcp_tools,
    } = request;
    let send = |event| {
        events.unbounded_send(event).ok();
    };
    let text = copy
        .lock()
        .map(|copy| copy.text().to_string())
        .unwrap_or_default();
    let mut builder = rig::AgentBuilder::new(model)
        .preamble(prompt::preamble(mode, &file, !mcp_tools.is_empty()))
        .tool(tools::ReadFile(copy.clone()))
        .tool(tools::SearchFile(copy.clone()));
    if mode == AgentMode::Agent {
        builder = builder
            .tool(tools::ReplaceText(copy.clone()))
            .tool(tools::InsertLines(copy.clone()))
            .tool(tools::DeleteLines(copy.clone()))
            .tool(tools::WriteFile(copy.clone()));
    }
    let agent = builder
        .dynamic_tools(mcp_tools)
        .add_hook(UnavailableTools)
        .build();
    let max_turns = match mode {
        AgentMode::Ask => ASK_MAX_TURNS,
        AgentMode::Agent => AGENT_MAX_TURNS,
    };
    let message = Message::user(prompt::user_message(&prompt, &file, &text));
    drop(text);

    let mut stream = agent
        .prompt(message)
        .history(history)
        .max_turns(max_turns)
        .stream();
    while let Some(item) = stream.next().await {
        match item.map_err(|error| error.to_string())? {
            MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::Text {
                text,
                ..
            })) => send(RunEvent::Text(text)),
            MultiTurnStreamItem::ModelTurnRetried { .. } => send(RunEvent::DiscardText),
            MultiTurnStreamItem::ToolCall { tool_call } => {
                let name = tool_call.function.name.to_string();
                let detail = tools::describe_call(&name, &tool_call.function.arguments);
                send(RunEvent::ToolCall { name, detail });
            }
            MultiTurnStreamItem::ToolResult { tool_result } if tool_result.is_error => {
                send(RunEvent::ToolFailed {
                    name: tool_result.name.to_string(),
                });
            }
            MultiTurnStreamItem::FinalResponse(response) => return Ok(response.messages),
            _ => {}
        }
    }
    Err("the model ended the answer unexpectedly".to_string())
}

/// A call to a tool the request does not offer (an editing tool in Ask mode) is answered
/// with an explanation instead of ending the run.
struct UnavailableTools;

impl AgentHook for UnavailableTools {
    async fn on_invalid_tool_call(
        &self,
        _: &HookContext,
        event: &InvalidToolCallContext,
    ) -> Option<InvalidToolCallAction> {
        Some(InvalidToolCallAction::skip(format!(
            "The tool `{}` is not available in this request. In Ask mode the file cannot be \
             changed: show the proposed text instead.",
            event.tool_name
        )))
    }
}

/// The model ids a provider serves, for the settings. Reads the key from the store.
pub fn list_models(
    provider: ProviderEntry,
) -> futures::channel::oneshot::Receiver<Result<Vec<String>, String>> {
    runtime::detached(async move {
        let key = tokio::task::spawn_blocking({
            let provider = provider.clone();
            move || provider.key.resolve(&provider.secret_key())
        })
        .await
        .map_err(|error| error.to_string())??;
        providers::list_models(&provider, key).await
    })
}

/// Connect and check tools on the shared MCP connection, for the settings status indicator.
pub fn check_mcp(server: McpServer) -> futures::channel::oneshot::Receiver<Result<usize, String>> {
    runtime::detached(async move {
        let resolved = tokio::task::spawn_blocking(move || ResolvedServer::resolve(&server))
            .await
            .map_err(|error| error.to_string())??;
        mcp::check(resolved).await
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rig::test_utils::{MockCompletionModel, MockStreamEvent};
    use serde_json::json;

    use super::*;
    use crate::ai::working_copy::WorkingCopy;

    fn file() -> FileInfo {
        FileInfo {
            name: "notes.txt".into(),
            language: "Plain Text".into(),
            caret: (1, 1),
            selection: None,
        }
    }

    /// Runs a request against a scripted model; returns the events and the copy's text.
    fn run_scripted(
        mode: AgentMode,
        turns: Vec<Vec<MockStreamEvent>>,
    ) -> (Vec<RunEvent>, Result<Vec<Message>, String>, String, bool) {
        let copy = Arc::new(Mutex::new(WorkingCopy::new("one\ntwo\n".into())));
        let model = MockCompletionModel::from_stream_turns(turns);
        let (sender, mut receiver) = mpsc::unbounded();
        let result = runtime::get().block_on(drive(
            Drive {
                model: model.into(),
                mode,
                file: file(),
                copy: copy.clone(),
                history: Vec::new(),
                prompt: "Change two".into(),
                mcp_tools: Vec::new(),
            },
            &sender,
        ));
        drop(sender);
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            events.push(event);
        }
        let copy = copy.lock().unwrap();
        (events, result, copy.text().to_string(), copy.edited())
    }

    #[core::prelude::v1::test]
    fn agent_mode_edits_the_working_copy_through_tools() {
        let (events, result, text, edited) = run_scripted(
            AgentMode::Agent,
            vec![
                vec![
                    MockStreamEvent::tool_call(
                        "call-1",
                        "replace_text",
                        json!({"old_text": "two", "new_text": "2"}),
                    ),
                    MockStreamEvent::final_response_with_default_usage(),
                ],
                vec![
                    MockStreamEvent::text("Replaced."),
                    MockStreamEvent::final_response_with_default_usage(),
                ],
            ],
        );
        let messages = result.expect("the run finishes");
        assert!(!messages.is_empty());
        assert!(edited);
        assert_eq!(text, "one\n2\n");
        assert!(events.iter().any(
            |event| matches!(event, RunEvent::ToolCall { name, detail } if name == "replace_text" && detail == "two")
        ));
        assert!(
            events
                .iter()
                .any(|event| matches!(event, RunEvent::Text(text) if text.contains("Replaced")))
        );
    }

    #[core::prelude::v1::test]
    fn ask_mode_has_no_editing_tools() {
        let (events, result, text, edited) = run_scripted(
            AgentMode::Ask,
            vec![
                vec![
                    MockStreamEvent::tool_call(
                        "call-1",
                        "replace_text",
                        json!({"old_text": "two", "new_text": "2"}),
                    ),
                    MockStreamEvent::final_response_with_default_usage(),
                ],
                vec![
                    MockStreamEvent::text("I cannot edit in Ask mode."),
                    MockStreamEvent::final_response_with_default_usage(),
                ],
            ],
        );
        result.expect("an unavailable tool does not end the run");
        assert!(!edited);
        assert_eq!(text, "one\ntwo\n");
        assert!(
            events
                .iter()
                .any(|event| matches!(event, RunEvent::Text(text) if text.contains("Ask mode")))
        );
    }

    #[core::prelude::v1::test]
    fn failed_edits_are_reported_to_the_model() {
        let (events, result, text, _) = run_scripted(
            AgentMode::Agent,
            vec![
                vec![
                    MockStreamEvent::tool_call(
                        "call-1",
                        "replace_text",
                        json!({"old_text": "three", "new_text": "3"}),
                    ),
                    MockStreamEvent::final_response_with_default_usage(),
                ],
                vec![
                    MockStreamEvent::text("Not found."),
                    MockStreamEvent::final_response_with_default_usage(),
                ],
            ],
        );
        result.expect("a failed tool does not end the run");
        assert_eq!(text, "one\ntwo\n");
        assert!(
            events.iter().any(
                |event| matches!(event, RunEvent::ToolFailed { name } if name == "replace_text")
            )
        );
    }
}
