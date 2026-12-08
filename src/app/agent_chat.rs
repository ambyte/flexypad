//! The chat of one document with its agent: the conversation, the running request, and the
//! diff waiting for the user's decision. Lives as long as its document; closing the tab drops
//! it, which cancels a running request and forgets the conversation.
//!
//! The chat does not touch the document: it asks the root view for the file's context
//! ([`AgentChatEvent::Submit`]) and to apply an accepted diff ([`AgentChatEvent::Apply`]).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::i18n::{t, tr};
use futures::StreamExt as _;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    diff::{DiffFile, DiffMode, DiffState},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    scroll::{Scrollbar, ScrollbarMode},
    spinner::Spinner,
    text::TextView,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rig::completion::Message;

use super::agent_settings::{AiStore, mode_label};
use crate::ai::agent::{self, RunEvent, RunRequest};
use crate::ai::config::{AgentMode, ModelEntry};
use crate::ai::prompt::FileInfo;
use crate::ai::runtime::AbortOnDrop;
use crate::ai::tools;
use crate::ai::working_copy::WorkingCopy;
use crate::compare;
use crate::language::Language;

/// Stream fragments are applied in batches at most this often.
const STREAM_BATCH: Duration = Duration::from_millis(40);
/// The view follows new content while scrolled this close to the bottom.
const FOLLOW_DISTANCE: f32 = 32.0;

pub(crate) enum AgentChatEvent {
    /// The user sent a message; the root view answers with [`AgentChat::start`].
    Submit,
    /// The user accepted the diff; the root view applies it without saving the file.
    Apply,
    /// A diff appeared or went away; the content area switches between editor and diff.
    ReviewChanged,
    Close,
    OpenSettings,
}

/// The document as the agent gets it at the start of a request.
pub(crate) struct RunContext {
    pub file: FileInfo,
    pub text: String,
    /// Length and hash of `text`, to detect edits made while the agent worked.
    pub snapshot: (usize, u64),
    pub language: Language,
}

/// Changes of a finished Agent-mode request, waiting for Apply or Discard.
pub(crate) struct Review {
    /// The document text they were made against.
    pub base: (usize, u64),
    pub text: String,
    pub diff: Entity<DiffState>,
    pub additions: usize,
    pub deletions: usize,
}

enum ChatItem {
    User(SharedString),
    Assistant(String),
    Tool {
        name: SharedString,
        detail: SharedString,
        failed: bool,
    },
    Notice(SharedString),
    Error(SharedString),
}

struct ActiveRun {
    mode: AgentMode,
    prompt: String,
    base: (usize, u64),
    base_text: Arc<str>,
    language: Language,
    copy: tools::SharedCopy,
    _abort: AbortOnDrop,
    _pump: Task<()>,
}

pub(crate) struct AgentChat {
    store: Entity<AiStore>,
    /// Items with their ids, the source of their element ids.
    items: Vec<(u64, ChatItem)>,
    next_item: u64,
    /// The conversation as the model sees it.
    history: Vec<Message>,
    /// Told to the model with the next message: what happened to its last changes.
    pending_note: Option<&'static str>,
    mode: AgentMode,
    model: Option<ModelEntry>,
    input: Entity<TextareaState>,
    scroll: ScrollHandle,
    run: Option<ActiveRun>,
    review: Option<Review>,
    /// A diff being computed in the background.
    review_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<AgentChatEvent> for AgentChat {}

impl AgentChat {
    pub(crate) fn new(store: Entity<AiStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(true)
                .placeholder(tr("agent.input_placeholder"))
        });
        let (mode, model) = {
            let settings = store.read(cx).settings();
            (settings.default_mode, settings.initial_model())
        };
        let subscriptions = vec![
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    cx.emit(AgentChatEvent::Submit);
                }
            }),
            cx.observe(&store, |this, store, cx| {
                // A model removed in the settings is replaced by the default.
                let settings = store.read(cx).settings();
                if this
                    .model
                    .as_ref()
                    .is_none_or(|model| !settings.models.contains(model))
                {
                    this.model = settings.initial_model();
                }
                cx.notify();
            }),
        ];
        Self {
            store,
            items: Vec::new(),
            next_item: 0,
            history: Vec::new(),
            pending_note: None,
            mode,
            model,
            input,
            scroll: ScrollHandle::new(),
            run: None,
            review: None,
            review_task: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn review(&self) -> Option<&Review> {
        self.review.as_ref()
    }

    pub(crate) fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Whether a message can be sent now; the reason is shown in the panel otherwise.
    fn can_send(&self, cx: &App) -> bool {
        self.run.is_none()
            && self.review.is_none()
            && self.review_task.is_none()
            && self.model.is_some()
            && !self.input.read(cx).value().trim().is_empty()
    }

    fn push(&mut self, item: ChatItem) {
        self.items.push((self.next_item, item));
        self.next_item += 1;
    }

    fn at_bottom(&self) -> bool {
        self.scroll.offset().y <= -self.scroll.max_offset().y + px(FOLLOW_DISTANCE)
    }

    /// Send the typed message with the document's `context`.
    pub(crate) fn start(
        &mut self,
        context: RunContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_send(cx) {
            return;
        }
        let Some(model) = self.model.clone() else {
            return;
        };
        let settings = self.store.read(cx).settings();
        let Some(provider) = settings.provider(&model.provider).cloned() else {
            self.push(ChatItem::Error(tr("agent.provider_missing").into()));
            cx.notify();
            return;
        };
        let mcp_servers = settings.mcp_servers.clone();
        let prompt = self.input.read(cx).value().trim().to_string();
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.push(ChatItem::User(prompt.clone().into()));

        let request_prompt = match self.pending_note.take() {
            Some(note) => format!("{note}\n\n{prompt}"),
            None => prompt.clone(),
        };
        let RunContext {
            file,
            text,
            snapshot,
            language,
        } = context;
        let base_text: Arc<str> = Arc::from(text.as_str());
        let copy = Arc::new(Mutex::new(WorkingCopy::new(text)));
        let (abort, mut events) = agent::start(RunRequest {
            provider,
            model: model.model,
            mode: self.mode,
            file,
            copy: copy.clone(),
            history: self.history.clone(),
            prompt: request_prompt,
            mcp_servers,
        });
        let pump = cx.spawn(async move |this, cx| {
            while let Some(first) = events.next().await {
                let mut batch = vec![first];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                if this.update(cx, |this, cx| this.apply(batch, cx)).is_err() {
                    return;
                }
                cx.background_executor().timer(STREAM_BATCH).await;
            }
        });
        self.run = Some(ActiveRun {
            mode: self.mode,
            prompt,
            base: snapshot,
            base_text,
            language,
            copy,
            _abort: abort,
            _pump: pump,
        });
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn apply(&mut self, batch: Vec<RunEvent>, cx: &mut Context<Self>) {
        let follow = self.at_bottom();
        for event in batch {
            match event {
                RunEvent::Text(text) => match self.items.last_mut() {
                    Some((_, ChatItem::Assistant(answer))) => answer.push_str(&text),
                    _ => self.push(ChatItem::Assistant(text)),
                },
                RunEvent::DiscardText => {
                    if matches!(self.items.last(), Some((_, ChatItem::Assistant(_)))) {
                        self.items.pop();
                    }
                }
                RunEvent::ToolCall { name, detail } => self.push(ChatItem::Tool {
                    name: name.into(),
                    detail: detail.into(),
                    failed: false,
                }),
                RunEvent::ToolFailed { name } => {
                    if let Some((_, ChatItem::Tool { failed, .. })) =
                        self.items.iter_mut().rev().find(
                            |(_, item)| matches!(item, ChatItem::Tool { name: n, .. } if *n == name),
                        )
                    {
                        *failed = true;
                    }
                }
                RunEvent::Notice(text) => self.push(ChatItem::Notice(text.into())),
                RunEvent::Done { messages } => {
                    self.history.extend(messages);
                    self.finish_run(cx);
                }
                RunEvent::Failed(error) => {
                    self.push(ChatItem::Error(
                        t!("agent.request_failed", error = error).into(),
                    ));
                    self.forget_run("The request failed before an answer.");
                }
            }
        }
        if follow {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// Keep the unanswered message in the history so the conversation stays coherent.
    fn forget_run(&mut self, outcome: &str) {
        if let Some(run) = self.run.take() {
            self.history.push(Message::user(run.prompt));
            self.history
                .push(Message::assistant(format!("({outcome})")));
        }
    }

    fn finish_run(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.run.take() else {
            return;
        };
        if run.mode != AgentMode::Agent {
            return;
        }
        let edited = {
            let copy = run.copy.lock().unwrap_or_else(|poison| poison.into_inner());
            copy.edited().then(|| copy.text().to_string())
        };
        let Some(text) = edited.filter(|text| *text != *run.base_text) else {
            return;
        };
        let base_text = run.base_text.clone();
        let changed = text.clone();
        let patch =
            cx.background_spawn(
                async move { compare::unified_patch("a", &base_text, "b", &changed) },
            );
        let (base, language) = (run.base, run.language);
        self.review_task = Some(cx.spawn(async move |this, cx| {
            let patch = patch.await;
            this.update(cx, |this, cx| {
                this.review_task = None;
                let files = patch.map(|patch| DiffFile::parse(&patch));
                let Some(Ok(files)) = files else {
                    this.push(ChatItem::Error(tr("agent.diff_failed").into()));
                    cx.notify();
                    return;
                };
                let files: Vec<DiffFile> = files
                    .into_iter()
                    .map(|file| {
                        if language == Language::PLAIN {
                            file
                        } else {
                            file.with_language(language.highlighter())
                        }
                    })
                    .collect();
                let additions = files.iter().map(|file| file.additions()).sum();
                let deletions = files.iter().map(|file| file.deletions()).sum();
                let diff = cx.new(|cx| {
                    DiffState::new(files, cx)
                        .with_mode(DiffMode::Unified)
                        .with_context_lines(Some(compare::CONTEXT_LINES))
                });
                this.review = Some(Review {
                    base,
                    text,
                    diff,
                    additions,
                    deletions,
                });
                this.scroll.scroll_to_bottom();
                cx.emit(AgentChatEvent::ReviewChanged);
                cx.notify();
            })
            .ok();
        }));
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.run.is_none() {
            return;
        }
        self.forget_run("Stopped by the user; changes were discarded.");
        self.push(ChatItem::Notice(tr("agent.stopped").into()));
        cx.notify();
    }

    /// The root view applied the reviewed changes to the editor, not to disk.
    pub(crate) fn review_applied(&mut self, cx: &mut Context<Self>) {
        if self.review.take().is_some() {
            self.pending_note = Some(
                "[FlexyPad] The user applied your previous changes to the editor. \
                 The file has not been saved to disk.",
            );
            self.push(ChatItem::Notice(tr("agent.changes_applied").into()));
            cx.emit(AgentChatEvent::ReviewChanged);
            cx.notify();
        }
    }

    pub(crate) fn discard_review(&mut self, cx: &mut Context<Self>) {
        if self.review.take().is_some() {
            self.pending_note = Some(
                "[FlexyPad] The user discarded your previous changes; the file is as it was \
                 before them.",
            );
            self.push(ChatItem::Notice(tr("agent.changes_discarded").into()));
            cx.emit(AgentChatEvent::ReviewChanged);
            cx.notify();
        }
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run = None;
        self.review_task = None;
        let had_review = self.review.take().is_some();
        self.items.clear();
        self.history.clear();
        self.pending_note = None;
        if had_review {
            cx.emit(AgentChatEvent::ReviewChanged);
        }
        self.focus_input(window, cx);
        cx.notify();
    }

    fn set_mode(&mut self, mode: AgentMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    fn set_model(&mut self, model: ModelEntry, cx: &mut Context<Self>) {
        self.model = Some(model);
        cx.notify();
    }
}

impl Render for AgentChat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let configured = self.store.read(cx).settings().is_configured();
        v_flex()
            .size_full()
            .bg(theme.background)
            .border_l_1()
            .border_color(theme.border)
            .child(self.render_header(cx))
            .child(div().flex_1().min_h_0().child(if configured {
                self.render_messages(cx).into_any_element()
            } else {
                self.render_setup(cx).into_any_element()
            }))
            .children(self.render_status(cx))
            .when(configured, |this| this.child(self.render_input(cx)))
    }
}

impl AgentChat {
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .flex_shrink_0()
            .h_8()
            .pl_3()
            .pr_1()
            .gap_1()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(Icon::new(IconName::Bot).small())
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("agent.title")),
            )
            .child(
                Button::new("agent-new-chat")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Lucide::SquarePen))
                    .tooltip(tr("agent.new_chat"))
                    .on_click(cx.listener(|this, _, window, cx| this.new_chat(window, cx))),
            )
            .child(
                Button::new("agent-settings")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Settings)
                    .tooltip(tr("agent.settings"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentChatEvent::OpenSettings))),
            )
            .child(
                Button::new("agent-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip(tr("agent.close_ctrl_i"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentChatEvent::Close))),
            )
    }

    fn render_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.run.is_some();
        let settings = self.store.read(cx).settings();
        let models: Vec<(ModelEntry, SharedString)> = settings
            .models
            .iter()
            .map(|model| {
                let provider = settings
                    .provider(&model.provider)
                    .map(|provider| provider.label())
                    .unwrap_or_default();
                (
                    model.clone(),
                    format!("{} · {provider}", model.model).into(),
                )
            })
            .collect();
        let current = self.model.clone();
        let label: SharedString = current
            .as_ref()
            .map(|model| model.model.clone().into())
            .unwrap_or_else(|| tr("agent.no_model").into());
        let chat = cx.entity().downgrade();
        h_flex()
            .min_w_0()
            .flex_shrink_0()
            .gap_1()
            .items_center()
            .children([AgentMode::Ask, AgentMode::Agent].map(|mode| {
                Button::new(("agent-mode", mode as usize))
                    .ghost()
                    .small()
                    .label(mode_label(mode))
                    .tooltip(match mode {
                        AgentMode::Ask => tr("agent.mode_ask_tooltip"),
                        AgentMode::Agent => tr("agent.mode_agent_tooltip"),
                    })
                    .selected(self.mode == mode)
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_mode(mode, cx)))
            }))
            .child(
                div().flex_1().min_w_0().overflow_hidden().child(
                    Button::new("agent-model")
                        .w_full()
                        .ghost()
                        .small()
                        .label(label)
                        .dropdown_caret(true)
                        .disabled(busy)
                        .tooltip(tr("agent.model"))
                        .dropdown_menu(move |menu, _, _| {
                            models.iter().fold(
                                menu.scrollable(true).max_h(px(320.0)),
                                |menu, (model, label)| {
                                    let (chat, model) = (chat.clone(), model.clone());
                                    menu.item(
                                        PopupMenuItem::new(label.clone())
                                            .checked(current.as_ref() == Some(&model))
                                            .on_click(move |_, _, cx| {
                                                chat.update(cx, |this, cx| {
                                                    this.set_model(model.clone(), cx)
                                                })
                                                .ok();
                                            }),
                                    )
                                },
                            )
                        }),
                ),
            )
    }

    fn render_setup(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .justify_center()
            .items_center()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .text_center()
                    .child(tr("agent.setup_hint")),
            )
            .child(
                Button::new("agent-setup")
                    .primary()
                    .label(tr("agent.setup"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentChatEvent::OpenSettings))),
            )
    }

    fn render_messages(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // Content and scrollbar are siblings: the rail must not move with the
        // history or contribute to its scrollable content bounds.
        let viewport = v_flex()
            .id("agent-messages")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let list = v_flex().w_full().flex_shrink_0().p_3().gap_2();
        let list = if self.items.is_empty() {
            let hint = match self.mode {
                AgentMode::Ask => tr("agent.empty_ask"),
                AgentMode::Agent => tr("agent.empty_agent"),
            };
            list.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            )
        } else {
            list.children(self.items.iter().map(|(id, item)| {
                let id = *id;
                match item {
                    ChatItem::User(text) => h_flex()
                        .w_full()
                        .justify_end()
                        .child(
                            div()
                                .max_w(relative(0.85))
                                .px_3()
                                .py_2()
                                .rounded(theme.radius)
                                .bg(theme.secondary)
                                .text_color(theme.secondary_foreground)
                                .text_sm()
                                .child(user_message_view(id, text)),
                        )
                        .into_any_element(),
                    ChatItem::Assistant(text) => div()
                        .w_full()
                        .text_sm()
                        .child(
                            TextView::markdown(
                                ("agent-answer", id),
                                SharedString::from(text.clone()),
                            )
                            .selectable(true),
                        )
                        .into_any_element(),
                    ChatItem::Tool {
                        name,
                        detail,
                        failed,
                    } => {
                        let color = if *failed {
                            theme.danger
                        } else {
                            theme.muted_foreground
                        };
                        h_flex()
                            .gap_1p5()
                            .text_xs()
                            .text_color(color)
                            .child(
                                Icon::new(if *failed {
                                    IconName::CircleX
                                } else {
                                    IconName::SquareTerminal
                                })
                                .xsmall(),
                            )
                            .child(tool_label(name))
                            .when(!detail.is_empty(), |this| {
                                this.child(div().min_w_0().truncate().child(detail.clone()))
                            })
                            .into_any_element()
                    }
                    ChatItem::Notice(text) => div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(text.clone())
                        .into_any_element(),
                    ChatItem::Error(text) => div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(text.clone())
                        .into_any_element(),
                }
            }))
        };
        div()
            .relative()
            .size_full()
            .child(viewport.child(list))
            .child(
                div()
                    .id("agent-chat-scrollbar")
                    .test_support()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(Scrollbar::width())
                    .child(
                        Scrollbar::vertical(&self.scroll)
                            .id("agent-chat-scrollbar-control")
                            .mode(ScrollbarMode::Always)
                            .viewport_from_layout(),
                    ),
            )
    }

    fn render_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        if self.run.is_some() || self.review_task.is_some() {
            return Some(
                h_flex()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .items_center()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(Spinner::new().small())
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr("agent.working")),
                    )
                    .when(self.run.is_some(), |this| {
                        this.child(
                            Button::new("agent-stop")
                                .ghost()
                                .small()
                                .icon(IconName::Square)
                                .label(tr("agent.stop"))
                                .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                        )
                    })
                    .into_any_element(),
            );
        }
        let review = self.review.as_ref()?;
        Some(
            v_flex()
                .flex_shrink_0()
                .px_3()
                .py_2()
                .gap_2()
                .border_t_1()
                .border_color(theme.border)
                .child(div().text_sm().child(t!(
                    "agent.review_summary",
                    additions = review.additions,
                    deletions = review.deletions
                )))
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            Button::new("agent-discard")
                                .small()
                                .label(tr("agent.discard"))
                                .on_click(cx.listener(|this, _, _, cx| this.discard_review(cx))),
                        )
                        .child(
                            Button::new("agent-apply")
                                .small()
                                .primary()
                                .label(tr("agent.apply"))
                                .on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(AgentChatEvent::Apply)),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn render_input(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let blocked = if self.review.is_some() || self.review_task.is_some() {
            Some(tr("agent.decide_first"))
        } else if self.model.is_none() {
            Some(tr("agent.choose_model"))
        } else {
            None
        };
        v_flex()
            .flex_shrink_0()
            .p_2()
            .pt_3()
            .gap_2()
            .border_t_1()
            .border_color(theme.border)
            .when_some(blocked, |this, reason| {
                this.child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(reason),
                )
            })
            .child(Textarea::new(&self.input).disabled(blocked.is_some()))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(self.render_controls(cx)))
                    .child(
                        Button::new("agent-send")
                            .small()
                            .primary()
                            .icon(IconName::ArrowUp)
                            .tooltip(tr("agent.send"))
                            .disabled(!self.can_send(cx))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentChatEvent::Submit))),
                    ),
            )
    }
}

/// Use the framework's selection and clipboard behavior without interpreting user markup.
fn user_message_view(id: u64, text: &str) -> TextView {
    let mut html = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '\n' => html.push_str("<br>"),
            _ => html.push(character),
        }
    }
    TextView::html(("agent-user-message", id), html).selectable(true)
}

/// What a tool call reads as in the chat.
fn tool_label(name: &str) -> SharedString {
    match name {
        "read_file" => tr("agent.tool_read").into(),
        "search_file" => tr("agent.tool_search").into(),
        "replace_text" => tr("agent.tool_replace").into(),
        "insert_lines" => tr("agent.tool_insert").into(),
        "delete_lines" => tr("agent.tool_delete").into(),
        "write_file" => tr("agent.tool_write").into(),
        other => t!("agent.tool_mcp", name = other).into(),
    }
}

#[cfg(test)]
#[path = "agent_chat/tests.rs"]
mod tests;
