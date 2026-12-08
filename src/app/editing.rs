//! Commands that act on the active document: go to line, format, toggle comment, outdent,
//! undoable encoding and line-ending changes, and the highlighting language.

use crate::i18n::{t, tr};
use gpui_kit::component::{
    WindowExt as _,
    input::{Input, Outdent, OutdentInline, Position, Redo, Undo},
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::{
    FormatDocument, GoToLine, SelectAllOccurrences, SetLanguage, SetLineEnding, ToggleComment,
};
use crate::comment;
use crate::document::{OptionEdit, SaveOption};
use crate::format;
use crate::indent;
use crate::language::Language;
use crate::marks;

impl FlexyPad {
    /// Ask for `line` or `line:column` and move the caret there.
    pub(super) fn go_to_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.active_document().editor.clone();
        let input = self.go_to_line_input.clone();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            input.update(cx, |state, cx| {
                let position = editor.read(cx).cursor_position();
                state.set_value("", window, cx);
                state.set_placeholder(
                    format!("{}:{}", position.line + 1, position.character + 1),
                    window,
                    cx,
                );
                state.focus(window, cx);
            });
            let (editor, input) = (editor.clone(), input.clone());
            dialog
                .title(tr("editing.go_to_line"))
                .child(Input::new(&input))
                .on_ok(move |_, window, cx| {
                    let query = input.read(cx).value();
                    let mut parts = query.split(':').map(|part| part.trim().parse::<u32>().ok());
                    let Some(line) = parts.next().flatten().filter(|line| *line > 0) else {
                        return false;
                    };
                    let column = parts.next().flatten().unwrap_or(1).max(1);
                    editor.update(cx, |state, cx| {
                        state.set_cursor_position(Position::new(line - 1, column - 1), window, cx);
                        state.focus(window, cx);
                    });
                    true
                })
        });
    }

    pub(super) fn on_go_to_line(
        &mut self,
        _: &GoToLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to_line(window, cx);
    }

    pub(super) fn on_format_document(
        &mut self,
        _: &FormatDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        let (id, language) = (document.id, document.language);
        if !format::supports(language.id()) {
            window.push_notification(tr("editing.formatting_is_not_available"), cx);
            return;
        }
        let source = document.editor.read(cx).value().to_string();
        let task = cx.background_spawn({
            let source = source.clone();
            async move { format::pretty_print(language.id(), &source) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                let Some(index) = this.index_of(id) else {
                    return;
                };
                let document = &this.documents[index];
                match result {
                    Ok(formatted) => {
                        if &*document.editor.read(cx).value() != source.as_str() {
                            window.push_notification(
                                tr("editing.the_text_changed_during_formatting"),
                                cx,
                            );
                        } else if formatted == source {
                            window.push_notification(
                                tr("editing.the_document_is_already_formatted"),
                                cx,
                            );
                        } else {
                            document
                                .editor
                                .update(cx, |editor, cx| editor.replace_all(formatted, window, cx));
                            this.mark_modified(index, cx);
                        }
                    }
                    Err(reason) => window.push_notification(
                        t!(
                            "editing.could_not_format",
                            title = document.title(),
                            reason = reason
                        ),
                        cx,
                    ),
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn on_toggle_comment(
        &mut self,
        _: &ToggleComment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        let language = document.language;
        if !comment::supports(language.id()) {
            window.push_notification(
                t!(
                    "editing.comments_are_not_supported_for_the",
                    label = language.label()
                ),
                cx,
            );
            return;
        }
        let editor = document.editor.clone();
        let (text, selection) = {
            let state = editor.read(cx);
            (state.value().to_string(), state.selected_range())
        };
        let Some(edit) = comment::toggle(language.id(), &text, selection) else {
            return;
        };
        editor.update(cx, |state, cx| {
            state.set_selected_range(edit.range, cx);
            state.replace(edit.text, window, cx);
            state.set_selected_range(edit.selection, cx);
        });
        self.mark_modified(self.active, cx);
    }

    /// Shift+Tab. Runs before the editor, whose outdent skips lines indented by less than a tab.
    pub(super) fn on_capture_outdent_inline(
        &mut self,
        _: &OutdentInline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.outdent(window, cx);
    }

    pub(super) fn on_capture_outdent(
        &mut self,
        _: &Outdent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.outdent(window, cx);
    }

    fn outdent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.active_document();
        if document.diff.is_some() {
            return;
        }
        let editor = document.editor.clone();
        let edit = {
            let state = editor.read(cx);
            if !state.focus_handle(cx).is_focused(window) {
                return;
            }
            indent::outdent(&state.value(), state.selected_range())
        };
        let Some(edit) = edit else {
            return;
        };
        cx.stop_propagation();
        editor.update(cx, |state, cx| {
            state.set_selected_range(edit.range, cx);
            state.replace(edit.text, window, cx);
            state.set_selected_range(edit.selection, cx);
        });
        self.mark_modified(self.active, cx);
    }

    /// Put a cursor on every occurrence of the selection, or of the word at the caret. The
    /// occurrence the caret was on is added last, so it stays the active one and in view.
    pub(super) fn on_select_all_occurrences(
        &mut self,
        _: &SelectAllOccurrences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        if document.diff.is_some() {
            return;
        }
        let editor = document.editor.clone();
        let (target, others) = {
            let state = editor.read(cx);
            if state.text().len() > marks::MAX_SCAN_BYTES {
                window.push_notification(tr("editing.the_file_is_too_large_to_select_all"), cx);
                return;
            }
            // Transient copy for the scan only.
            let text = state.text().to_string();
            let Some(target) = marks::target_range(&text, state.selected_range()) else {
                return;
            };
            let others: Vec<_> = marks::occurrences(&text, target.clone())
                .into_iter()
                .filter(|range| *range != target)
                .collect();
            (target, others)
        };
        editor.update(cx, |state, cx| {
            let mut ranges = others.into_iter().chain([target]);
            if let Some(first) = ranges.next() {
                state.set_selected_range(first, cx);
            }
            for range in ranges {
                state.add_selection(range, cx);
            }
        });
    }

    pub(super) fn on_set_line_ending(
        &mut self,
        action: &SetLineEnding,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_option(SaveOption::LineEnding(action.0), cx);
    }

    /// Set a save option of the active document as an undoable change.
    pub(super) fn change_option(&mut self, option: SaveOption, cx: &mut Context<Self>) {
        let index = self.active;
        let document = &mut self.documents[index];
        if document.diff.is_some() {
            return;
        }
        let Some(previous) = document.set_option(option) else {
            return;
        };
        let text = document.snapshot(cx);
        document.option_undo.push(OptionEdit {
            option: previous,
            text,
        });
        document.option_redo.clear();
        self.options_changed(index, cx);
    }

    /// Undo or redo the last option change of the active document, if the text is in the
    /// state it was in when that change was made. Returns whether a change was replayed.
    fn replay_option(&mut self, undo: bool, cx: &mut Context<Self>) -> bool {
        let index = self.active;
        let document = &mut self.documents[index];
        let stack = if undo {
            &document.option_undo
        } else {
            &document.option_redo
        };
        let Some(&edit) = stack.last() else {
            return false;
        };
        if !document.text_matches(edit.text, cx) {
            return false;
        }
        if undo {
            document.option_undo.pop();
        } else {
            document.option_redo.pop();
        }
        if let Some(replaced) = document.set_option(edit.option) {
            let reverse = OptionEdit {
                option: replaced,
                text: edit.text,
            };
            if undo {
                document.option_redo.push(reverse);
            } else {
                document.option_undo.push(reverse);
            }
        }
        self.options_changed(index, cx);
        true
    }

    fn options_changed(&mut self, index: usize, cx: &mut Context<Self>) {
        let document = &mut self.documents[index];
        document.dirty = document.differs_from_clean(cx);
        document.backup_stale = true;
        self.schedule_session(cx);
        cx.notify();
    }

    /// Runs before the editor handles Undo, so an option change made after the last text
    /// edit is undone first.
    pub(super) fn on_capture_undo(
        &mut self,
        _: &Undo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.replay_option(true, cx) {
            cx.stop_propagation();
        } else {
            self.revert_after_undo(window, cx);
        }
    }

    pub(super) fn on_capture_redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.replay_option(false, cx) {
            cx.stop_propagation();
        }
    }

    pub(super) fn on_set_language(
        &mut self,
        action: &SetLanguage,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(language) = Language::from_id(&action.0) else {
            return;
        };
        let document = &mut self.documents[self.active];
        document.language = language;
        document.editor.update(cx, |editor, cx| {
            editor.set_highlighter(language.highlighter(), cx)
        });
        self.refresh_preview(cx);
        self.schedule_session(cx);
        cx.notify();
    }
}
