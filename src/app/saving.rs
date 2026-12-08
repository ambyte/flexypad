//! Saving documents: Save, Save As, Save All, overwrite confirmation and the save encoding.

use crate::i18n::{t, tr};
use std::path::{Path, PathBuf};

use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::{Save, SaveAll, SaveAs, SaveWithEncoding};
use crate::document::{self, CleanState, DocumentId, SaveOption};
use crate::files::{self, SaveOutcome, file_name};
use crate::language;
use crate::session;

impl FlexyPad {
    /// Save to the document's path, or ask for one when it has none or `force_dialog` is set.
    pub(super) fn save_document(
        &mut self,
        id: DocumentId,
        force_dialog: bool,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &self.documents[index];
        if document.diff.is_some() {
            return;
        }
        if let (Some(path), false) = (&document.path, force_dialog) {
            let path = path.clone();
            self.write_document(id, path, true, then_close, window, cx);
            return;
        }
        let directory = document
            .path
            .as_ref()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .or_else(|| {
                self.settings
                    .recent_files
                    .first()
                    .and_then(|p| p.parent().map(Path::to_path_buf))
            })
            .or_else(files::documents_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let suggested = match &document.path {
            Some(path) => file_name(path),
            None => tr("saving.untitled_txt").to_string(),
        };
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = receiver.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.write_document(id, path, false, then_close, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn write_document(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        check_external: bool,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &self.documents[index];
        let text = document.editor.read(cx).value().to_string();
        let (encoding, line_ending) = (document.encoding, document.line_ending);
        let clean = CleanState {
            text: (
                document.editor.read(cx).text().len(),
                document::text_hash(&text),
            ),
            encoding,
            line_ending,
        };
        let expected = if check_external {
            document.disk_modified
        } else {
            None
        };
        self.saves_in_flight += 1;
        let task = cx.background_spawn({
            let path = path.clone();
            async move {
                files::save_file(
                    &path,
                    &text,
                    encoding,
                    line_ending,
                    check_external,
                    expected,
                )
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            this.update_in(cx, |this, window, cx| {
                this.finish_save(id, path, outcome, clean, then_close, window, cx)
            })
            .ok();
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_save(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        outcome: SaveOutcome,
        clean: CleanState,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saves_in_flight = self.saves_in_flight.saturating_sub(1);
        let name = file_name(&path);
        match outcome {
            SaveOutcome::Saved { modified } => {
                let Some(index) = self.index_of(id) else {
                    return;
                };
                let document = &mut self.documents[index];
                let saved_as_new = document.path.as_ref() != Some(&path);
                if document.path.is_none() {
                    document.language = language::detect(&path);
                }
                document.path = Some(path.clone());
                document.disk_encoding = Some(clean.encoding);
                document.clean = Some(clean);
                document.restored = None;
                // Edits made while the save was running keep the document dirty.
                document.dirty = document.differs_from_clean(cx);
                document
                    .line_changes
                    .saved_version_changed(!document.dirty, cx);
                document.backup_stale = document.dirty;
                document.disk_modified = modified;
                let language = document.language;
                document.editor.update(cx, |editor, cx| {
                    editor.set_highlighter(language.highlighter(), cx)
                });
                session::remove_backup(id.0);
                self.settings.remember_file(path);
                self.settings.save();
                if saved_as_new {
                    window.push_notification(t!("saving.saved_name", name = name), cx);
                }
                if then_close {
                    self.remove_document(id, window, cx);
                } else {
                    self.schedule_line_changes(index, cx);
                    self.schedule_session(cx);
                    cx.notify();
                }
            }
            SaveOutcome::ChangedOnDisk => {
                let view = cx.entity();
                window.open_dialog(cx, move |dialog, _, _| {
                    let (view, path, name) = (view.clone(), path.clone(), name.clone());
                    dialog
                        .title(tr("saving.file_changed_by_another_program"))
                        .child(t!("saving.was_changed_after_it_was_opened", name = name))
                        .footer(
                            DialogFooter::new()
                                .child(
                                    Button::new("cancel-overwrite")
                                        .label(tr("common.cancel"))
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("overwrite")
                                        .primary()
                                        .label(tr("saving.overwrite"))
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let path = path.clone();
                                            view.update(cx, |this, cx| {
                                                this.write_document(
                                                    id, path, false, then_close, window, cx,
                                                )
                                            });
                                        }),
                                ),
                        )
                });
            }
            SaveOutcome::Unrepresentable(encoding) => window.push_notification(
                t!(
                    "saving.could_not_save_some_characters_do",
                    short_label = encoding.short_label(),
                    name = name
                ),
                cx,
            ),
            SaveOutcome::Failed(reason) => window.push_notification(
                t!("saving.could_not_save", name = name, reason = reason),
                cx,
            ),
        }
    }

    pub(super) fn on_save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.active_document().id;
        self.save_document(id, false, false, window, cx);
    }

    pub(super) fn on_save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.active_document().id;
        self.save_document(id, true, false, window, cx);
    }

    pub(super) fn on_save_all(&mut self, _: &SaveAll, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<DocumentId> = self
            .documents
            .iter()
            .filter(|document| document.dirty)
            .map(|document| document.id)
            .collect();
        for id in ids {
            self.save_document(id, false, false, window, cx);
        }
    }

    pub(super) fn on_save_with_encoding(
        &mut self,
        action: &SaveWithEncoding,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_option(SaveOption::Encoding(action.0), cx);
    }
}
