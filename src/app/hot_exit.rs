//! Hot exit: the session snapshot and backups of unsaved documents, written in the background
//! and restored at startup; Undo on a restored file returns to its version on disk.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::Quit;
use crate::document::{DocumentId, OptionEdit, SaveOption};
use crate::files::{self, LoadOutcome};
use crate::i18n::t;
use crate::language::Language;
use crate::session::{self, SessionEntry, SessionSnapshot};

const SESSION_DEBOUNCE: Duration = Duration::from_millis(800);

impl FlexyPad {
    pub(super) fn schedule_session(&mut self, cx: &mut Context<Self>) {
        self.session_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SESSION_DEBOUNCE).await;
            this.update(cx, |this, cx| {
                let (backups, snapshot) = this.collect_pending(cx);
                let previous = this.session_write.take();
                this.session_write = Some(cx.background_spawn(async move {
                    if let Some(previous) = previous {
                        previous.await;
                    }
                    write_session(backups, snapshot);
                }));
            })
            .ok();
        }));
    }

    /// Texts whose backup is stale, plus the session snapshot describing every document.
    pub(super) fn collect_pending(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<(u64, String)>, SessionSnapshot) {
        let mut backups = Vec::new();
        let mut entries = Vec::with_capacity(self.documents.len());
        // Comparison tabs are snapshots of other tabs: not restored, so they are not in the
        // session; `active` then points at the nearest regular tab before them.
        let active = self.documents[..self.active]
            .iter()
            .filter(|document| document.diff.is_none())
            .count()
            + usize::from(self.documents[self.active].diff.is_none());
        for document in self.documents.iter_mut().filter(|d| d.diff.is_none()) {
            let editor = document.editor.read(cx);
            if document.dirty && document.backup_stale {
                backups.push((document.id.0, editor.value().to_string()));
                document.backup_stale = false;
            }
            entries.push(SessionEntry {
                id: document.id.0,
                path: document.path.clone(),
                untitled_number: document.untitled_number,
                encoding: document.encoding,
                disk_encoding: document.disk_encoding,
                line_ending: document.line_ending,
                language: document.language.id().to_string(),
                dirty: document.dirty,
                caret: editor.selected_range().end,
                pinned: document.pinned,
                group: document.group,
            });
        }
        let snapshot = SessionSnapshot {
            dock_layout: session::dock::snapshot(
                self.dock.read(cx).dump(cx),
                &entries.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            ),
            focused_document: self
                .documents
                .get(self.active)
                .filter(|document| document.diff.is_none())
                .map(|document| document.id.0),
            entries,
            active: active.saturating_sub(1),
            next_id: self.next_id,
            groups: self.groups.clone(),
            next_group_id: self.next_group_id,
        };
        (backups, snapshot)
    }

    /// Reopen the documents of the last session. Reads files synchronously: it runs once,
    /// before the window is shown.
    pub(super) fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = session::load();
        self.restore_snapshot(snapshot, window, cx);
    }

    pub(super) fn restore_snapshot(
        &mut self,
        snapshot: SessionSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.next_id = snapshot.next_id.max(1);
        self.next_group_id = snapshot.next_group_id.max(1);
        self.groups = snapshot.groups.clone();

        let mut keep = HashSet::new();
        for entry in &snapshot.entries {
            if keep.contains(&entry.id) {
                continue;
            }
            let language = Language::from_id(&entry.language).unwrap_or(Language::PLAIN);
            let restored = if entry.dirty {
                session::read_backup(entry.id)
            } else {
                None
            };
            let (text, modified, dirty, disk_encoding) = match (restored, &entry.path) {
                (Some(text), _) => (text, None, true, entry.disk_encoding),
                (None, Some(path)) => match files::load_file(path, true) {
                    LoadOutcome::Loaded { decoded, modified } => {
                        (decoded.text, modified, false, Some(decoded.encoding))
                    }
                    _ => continue,
                },
                (None, None) if entry.dirty => continue,
                (None, None) => (String::new(), None, false, None),
            };
            keep.insert(entry.id);
            let index = self.add_document(
                DocumentId(entry.id),
                entry.path.clone(),
                entry.untitled_number,
                text,
                entry.encoding,
                entry.line_ending,
                language,
                dirty,
                modified,
                window,
                cx,
            );
            self.documents[index].disk_encoding = disk_encoding;
            if dirty && entry.path.is_some() {
                self.documents[index].restored = Some(self.documents[index].snapshot(cx));
                self.schedule_line_changes(index, cx);
            }
            let caret = entry.caret;
            self.documents[index].pinned = entry.pinned;
            self.documents[index].group = entry
                .group
                .filter(|group| self.groups.iter().any(|known| known.id == *group));
            self.documents[index]
                .editor
                .update(cx, |editor, cx| editor.set_selected_range(caret..caret, cx));
            self.next_id = self.next_id.max(entry.id + 1);
        }
        session::prune_backups(&keep);
        for group in &self.groups {
            self.next_group_id = self.next_group_id.max(group.id.0 + 1);
        }
        if !self.documents.is_empty() {
            self.active = snapshot
                .entries
                .get(snapshot.active)
                .and_then(|entry| self.index_of(DocumentId(entry.id)))
                .unwrap_or_else(|| snapshot.active.min(self.documents.len() - 1));
        }
        self.normalize_tabs();
        self.restore_dock(&snapshot, window, cx);
        if !self.documents.is_empty() {
            self.expand_group_of(self.active);
        }
        self.refresh_caret(cx);
    }

    /// Runs when Undo reaches the editor. If the active file is at the text restored from its
    /// backup and Undo leaves it unchanged, the editor had nothing to undo: return to the file
    /// on disk.
    pub(super) fn revert_after_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.active_document();
        let Some(restored) = document.restored else {
            return;
        };
        let editor_focused = document.editor.read(cx).focus_handle(cx).is_focused(window);
        if document.path.is_none() || !editor_focused || !document.text_matches(restored, cx) {
            return;
        }
        let id = document.id;
        cx.defer_in(window, move |this, window, cx| {
            let Some(index) = this.index_of(id) else {
                return;
            };
            if index == this.active && this.documents[index].text_matches(restored, cx) {
                this.revert_to_disk(id, window, cx);
            }
        });
    }

    fn revert_to_disk(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self
            .index_of(id)
            .and_then(|index| self.documents[index].path.clone())
        else {
            return;
        };
        let task = cx.background_spawn({
            let path = path.clone();
            async move { files::load_file(&path, true) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            this.update_in(cx, |this, window, cx| {
                this.finish_revert(id, &path, outcome, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Replace the text and save options with the file on disk. The text is replaced as an
    /// edit and the options are pushed on the option stack, so Undo brings the changes back.
    fn finish_revert(
        &mut self,
        id: DocumentId,
        path: &Path,
        outcome: LoadOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let name = files::file_name(path);
        let (decoded, modified) = match outcome {
            LoadOutcome::Loaded { decoded, modified } => (decoded, modified),
            LoadOutcome::Binary => {
                let message = t!("opening.could_not_open_the_file_looks_binary", name = name);
                window.push_notification(message, cx);
                return;
            }
            LoadOutcome::TooLarge => {
                let message = t!("opening.could_not_open_the_file_is_too_large", name = name);
                window.push_notification(message, cx);
                return;
            }
            LoadOutcome::Failed(reason) => {
                let message = t!("opening.could_not_read", file_name = name, error = reason);
                window.push_notification(message, cx);
                return;
            }
            LoadOutcome::NeedsConfirmation => return,
        };
        let document = &mut self.documents[index];
        document.editor.update(cx, |editor, cx| {
            editor.replace_all(decoded.text, window, cx)
        });
        let text = document.snapshot(cx);
        document.option_redo.clear();
        for option in [
            SaveOption::Encoding(decoded.encoding),
            SaveOption::LineEnding(decoded.line_ending),
        ] {
            if let Some(previous) = document.set_option(option) {
                document.option_undo.push(OptionEdit {
                    option: previous,
                    text,
                });
            }
        }
        document.clean = Some(document.clean_state(cx));
        document.disk_encoding = Some(decoded.encoding);
        document.line_changes.saved_version_changed(true, cx);
        document.dirty = false;
        document.disk_modified = modified;
        document.prompted_modified = None;
        self.schedule_line_changes(index, cx);
        if index == self.active {
            self.refresh_preview(cx);
        }
        self.schedule_session(cx);
        cx.notify();
    }

    pub(super) fn on_quit(&mut self, _: &Quit, _: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }
}

pub(super) fn write_session(backups: Vec<(u64, String)>, snapshot: SessionSnapshot) {
    for (id, text) in backups {
        session::write_backup(id, &text);
    }
    session::save(&snapshot);
}
