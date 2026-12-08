//! The agent panel on the right of a document: opening and closing it, answering the chat's
//! requests for the file's context, and applying an accepted diff as one unsaved undo step.
//! While a diff waits for the decision, the content area shows it instead of the editor.

use crate::i18n::{t, tr};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    diff::Diff,
    h_flex,
    resizable::{ResizableState, h_resizable, resizable_panel},
    v_flex,
};
use gpui_kit::*;

use super::FlexyPad;
use super::agent_chat::{AgentChat, AgentChatEvent, RunContext};
use super::agent_settings;
use crate::actions::{OpenAgentSettings, ToggleAgentPanel};
use crate::ai::prompt::FileInfo;
use crate::document::{Document, DocumentId};

/// Width of the agent panel.
const PANEL_WIDTH: f32 = 400.0;
/// A longer selection is not repeated in the request; the agent can read the file.
const MAX_SELECTION_BYTES: usize = 20_000;

/// A document's chat and whether its panel is shown.
pub(crate) struct AgentSlot {
    chat: Entity<AgentChat>,
    layout: Entity<ResizableState>,
    open: bool,
    _subscription: Subscription,
}

impl FlexyPad {
    pub(super) fn has_agent_review(&self, document: &Document, cx: &App) -> bool {
        document
            .agent
            .as_ref()
            .is_some_and(|slot| slot.chat.read(cx).review().is_some())
    }
    pub(super) fn agent_panel_open(&self) -> bool {
        self.active_document()
            .agent
            .as_ref()
            .is_some_and(|slot| slot.open)
    }

    pub(super) fn on_toggle_agent_panel(
        &mut self,
        _: &ToggleAgentPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.active_document().id;
        self.toggle_agent_for(id, window, cx);
    }

    pub(super) fn on_open_agent_settings(
        &mut self,
        _: &OpenAgentSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        agent_settings::open(&self.ai, window, cx);
    }

    /// Show or hide the panel of a document, creating its chat on first use.
    pub(super) fn toggle_agent_for(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        if self.documents[index].diff.is_some() {
            window.push_notification(tr("agent.not_for_comparison"), cx);
            return;
        }
        if index != self.active {
            self.activate(index, window, cx);
        }
        if self.documents[index].agent.is_none() {
            let store = self.ai.clone();
            let chat = cx.new(|cx| AgentChat::new(store, window, cx));
            let subscription = cx.subscribe_in(&chat, window, move |this, _, event, window, cx| {
                this.agent_event(id, event, window, cx)
            });
            self.documents[index].agent = Some(AgentSlot {
                chat,
                layout: cx.new(|_| ResizableState::default()),
                open: false,
                _subscription: subscription,
            });
        }
        let Some(slot) = self.documents[index].agent.as_mut() else {
            return;
        };
        slot.open = !slot.open;
        if slot.open {
            let chat = slot.chat.clone();
            chat.update(cx, |chat, cx| chat.focus_input(window, cx));
            if !self.ai.read(cx).settings().is_configured() {
                agent_settings::open(&self.ai, window, cx);
            }
        } else {
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    fn agent_event(
        &mut self,
        id: DocumentId,
        event: &AgentChatEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        match event {
            AgentChatEvent::Submit => {
                let context = run_context(&self.documents[index], cx);
                if let Some(slot) = &self.documents[index].agent {
                    slot.chat
                        .update(cx, |chat, cx| chat.start(context, window, cx));
                }
            }
            AgentChatEvent::Apply => self.apply_agent_changes(id, window, cx),
            AgentChatEvent::ReviewChanged => {
                if index == self.active {
                    self.focus_editor(window, cx);
                }
                cx.notify();
            }
            AgentChatEvent::Close => {
                if let Some(slot) = self.documents[index].agent.as_mut() {
                    slot.open = false;
                }
                self.focus_editor(window, cx);
                cx.notify();
            }
            AgentChatEvent::OpenSettings => agent_settings::open(&self.ai, window, cx),
        }
    }

    /// Put the reviewed text into the editor as one undoable edit without writing to disk.
    fn apply_agent_changes(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &self.documents[index];
        let Some(chat) = document.agent.as_ref().map(|slot| slot.chat.clone()) else {
            return;
        };
        let Some((base, text)) = chat
            .read(cx)
            .review()
            .map(|review| (review.base, review.text.clone()))
        else {
            return;
        };
        if !document.text_matches(base, cx) {
            window.push_notification(
                t!("agent.file_changed_meanwhile", name = document.title()),
                cx,
            );
            return;
        }
        document
            .editor
            .update(cx, |editor, cx| editor.replace_all(text, window, cx));
        self.editor_changed(id, cx);
        chat.update(cx, |chat, cx| chat.review_applied(cx));
    }

    /// Keep the split state with the document, including while its panel is hidden.
    pub(super) fn render_agent_content_for(&self, index: usize, content: AnyElement) -> AnyElement {
        let document = &self.documents[index];
        let Some(slot) = document.agent.as_ref().filter(|slot| slot.open) else {
            return content;
        };
        h_resizable(("agent-layout", document.id.0))
            .with_state(&slot.layout)
            .child(
                resizable_panel()
                    .size_range(px(160.0)..Pixels::MAX)
                    .child(content),
            )
            .child(
                resizable_panel()
                    .size(px(PANEL_WIDTH))
                    .size_range(px(300.0)..px(900.0))
                    .fixed()
                    .child(
                        slot.chat
                            .clone()
                            .cached(StyleRefinement::default().size_full()),
                    ),
            )
            .into_any_element()
    }

    /// The diff of the agent's changes in place of the editor, while it waits for a decision.
    pub(super) fn render_agent_review(
        &self,
        document: &Document,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let chat = document.agent.as_ref()?.chat.clone();
        let (diff, additions, deletions) = {
            let review = chat.read(cx).review()?;
            (review.diff.clone(), review.additions, review.deletions)
        };
        let id = document.id;
        let theme = cx.theme().clone();
        Some(
            v_flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .px_3()
                        .py_1p5()
                        .gap_2()
                        .items_center()
                        .border_b_1()
                        .border_color(theme.border)
                        .bg(theme.secondary)
                        .child(div().flex_1().min_w_0().truncate().text_sm().child(t!(
                            "agent.review_banner",
                            additions = additions,
                            deletions = deletions,
                            name = document.title()
                        )))
                        .child(
                            Button::new("review-discard")
                                .small()
                                .label(tr("agent.discard"))
                                .on_click({
                                    let chat = chat.clone();
                                    move |_, _, cx| {
                                        chat.update(cx, |chat, cx| chat.discard_review(cx))
                                    }
                                }),
                        )
                        .child(
                            Button::new("review-apply")
                                .small()
                                .primary()
                                .label(tr("agent.apply"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_agent_changes(id, window, cx)
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .bg(theme.background)
                        .child(Diff::new(&diff).soft_wrap(true).size_full()),
                )
                .into_any_element(),
        )
    }
}

/// The document as the agent gets it: its text, the caret and the selection.
fn run_context(document: &Document, cx: &App) -> RunContext {
    let editor = document.editor.read(cx);
    let text = editor.value().to_string();
    let position = editor.cursor_position();
    let range = editor.selected_range();
    let selection = (!range.is_empty() && range.len() <= MAX_SELECTION_BYTES)
        .then(|| editor.text().slice(range).to_string());
    RunContext {
        file: FileInfo {
            name: document.title().to_string(),
            language: document.language.label().to_string(),
            caret: (position.line + 1, position.character + 1),
            selection,
        },
        snapshot: document.snapshot(cx),
        text,
        language: document.language,
    }
}
