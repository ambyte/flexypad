//! Opening files, re-reading them from disk, and reacting to changes made by other programs.

use crate::i18n::{t, tr};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::{NewFile, OpenFile, OpenLink, OpenRecent, ReopenWithEncoding};
use crate::document::{Document, DocumentId};
use crate::encoding::TextEncoding;
use crate::files::{self, DroppedFolder, DroppedPaths, FOLDER_OPEN_LIMIT, LoadOutcome, file_name};
use crate::language;
use crate::links::{self, LinkTarget};
use crate::session;

impl FlexyPad {
    pub fn open_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths {
            self.open_path(path, false, window, cx);
        }
    }

    /// Dropped files open at once; dropped folders are searched for supported files in the background,
    /// which open only after the user confirms.
    pub(super) fn open_dropped(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_spawn(async move { files::expand_dropped(paths) });
        cx.spawn_in(window, async move |this, cx| {
            let dropped = task.await;
            this.update_in(cx, |this, window, cx| this.finish_drop(dropped, window, cx))
                .ok();
        })
        .detach();
    }

    fn finish_drop(&mut self, dropped: DroppedPaths, window: &mut Window, cx: &mut Context<Self>) {
        let DroppedPaths { files, mut folders } = dropped;
        self.open_paths(files, window, cx);
        if folders.is_empty() {
            return;
        }
        let names = folders
            .iter()
            .map(|folder| file_name(&folder.path))
            .collect::<Vec<_>>()
            .join(", ");
        let count: usize = folders.iter().map(|folder| folder.found.len()).sum();
        if count == 0 {
            window.push_notification(t!("opening.no_supported_files_in", name = names), cx);
            return;
        }
        let note = if count > FOLDER_OPEN_LIMIT {
            t!(
                "opening.only_the_first_will_open",
                limit = FOLDER_OPEN_LIMIT
            )
        } else {
            String::new()
        };
        let mut left = FOLDER_OPEN_LIMIT;
        for folder in &mut folders {
            folder.found.truncate(left);
            left -= folder.found.len();
        }
        folders.retain(|folder| !folder.found.is_empty());
        let message = if folders.len() == 1 {
            t!(
                "opening.found_files_in_folder",
                name = names,
                count = count,
                note = note
            )
        } else {
            t!(
                "opening.found_files_in_folders",
                names = names,
                count = count,
                note = note
            )
        };
        let folders: Rc<[DroppedFolder]> = folders.into();
        let view = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let (view, folders) = (view.clone(), folders.clone());
            dialog
                .title(tr("opening.open_files_from_folder"))
                .child(message.clone())
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-folder")
                                .label(tr("common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("open-folder")
                                .primary()
                                .label(tr("opening.open_all"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let folders = folders.to_vec();
                                    view.update(cx, |this, cx| {
                                        this.open_folders(folders, window, cx)
                                    });
                                }),
                        ),
                )
        });
    }

    /// Opens the files of each folder one after another, so the tabs follow their order and only
    /// one file is read at a time. The newly opened files of a folder form a group named after it;
    /// files that were already open stay where they are.
    fn open_folders(
        &mut self,
        folders: Vec<DroppedFolder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            for folder in folders {
                let name = file_name(&folder.path);
                let mut group = None;
                for path in folder.found {
                    let task = cx.background_executor().spawn({
                        let path = path.clone();
                        async move { files::load_file(&path, false) }
                    });
                    let outcome = task.await;
                    let opened = this.update_in(cx, |this, window, cx| {
                        let id = this.finish_open(path, outcome, window, cx)?;
                        let group =
                            *group.get_or_insert_with(|| this.create_folder_group(name.clone()));
                        this.add_to_group(id, group, cx);
                        Some(())
                    });
                    if opened.is_err() {
                        return;
                    }
                }
            }
        })
        .detach();
    }

    pub(super) fn open_path(
        &mut self,
        path: PathBuf,
        confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.find_open(&path) {
            self.activate(index, window, cx);
            return;
        }
        let task = cx.background_spawn({
            let path = path.clone();
            async move { files::load_file(&path, confirmed) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            this.update_in(cx, |this, window, cx| {
                this.finish_open(path, outcome, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Web links go to the system; a linked text file opens in a tab, while a folder or a binary
    /// file (an image, a PDF) opens in the program the system has for it.
    pub(super) fn open_link(
        &mut self,
        target: LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match target {
            LinkTarget::Web(url) => return cx.open_url(&url),
            LinkTarget::File(path) => path,
        };
        if let Some(index) = self.find_open(&path) {
            self.activate(index, window, cx);
            return;
        }
        let task = cx.background_spawn({
            let path = path.clone();
            async move { (!path.is_dir()).then(|| files::load_file(&path, false)) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            this.update_in(cx, |this, window, cx| match outcome {
                None | Some(LoadOutcome::Binary) => cx.open_with_system(&path),
                Some(outcome) => {
                    this.finish_open(path, outcome, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Opens the link of `OpenLink`, found in the text of the active document.
    pub(super) fn on_open_link(
        &mut self,
        action: &OpenLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let base = self
            .active_document()
            .path
            .as_deref()
            .and_then(Path::parent);
        match links::resolve(&action.0, base) {
            Some(target) => self.open_link(target, window, cx),
            None if links::is_relative(&action.0) => window
                .push_notification(tr("opening.save_the_document_to_follow_relative_links"), cx),
            None => {}
        }
    }

    /// Shows the loaded file in a tab; returns the document when a new tab was added for it.
    fn finish_open(
        &mut self,
        path: PathBuf,
        outcome: LoadOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<DocumentId> {
        let name = file_name(&path);
        match outcome {
            LoadOutcome::Loaded { decoded, modified } => {
                if let Some(index) = self.find_open(&path) {
                    self.activate(index, window, cx);
                    return None;
                }
                let language = language::detect(&path);
                let pristine = (self.documents.len() == 1
                    && self.is_pristine(&self.documents[0], cx))
                .then(|| self.documents[0].id);
                let id = self.allocate_id();
                self.settings.remember_file(path.clone());
                self.settings.save();
                let index = self.add_document(
                    id,
                    Some(path),
                    0,
                    decoded.text,
                    decoded.encoding,
                    decoded.line_ending,
                    language,
                    false,
                    modified,
                    window,
                    cx,
                );
                // Keep the existing pane alive until its replacement has been installed.
                if let Some(pristine) = pristine {
                    self.remove_document(pristine, window, cx);
                } else {
                    self.activate(index, window, cx);
                }
                return Some(id);
            }
            LoadOutcome::Binary => window.push_notification(
                t!("opening.could_not_open_the_file_looks_binary", name = name),
                cx,
            ),
            LoadOutcome::TooLarge => window.push_notification(
                t!("opening.could_not_open_the_file_is_too_large", name = name),
                cx,
            ),
            LoadOutcome::Failed(reason) => window.push_notification(
                t!("opening.could_not_open", name = name, reason = reason),
                cx,
            ),
            LoadOutcome::NeedsConfirmation => {
                let view = cx.entity();
                window.open_dialog(cx, move |dialog, _, _| {
                    let (view, path) = (view.clone(), path.clone());
                    dialog
                        .title(tr("opening.open_large_file"))
                        .child(t!("opening.the_file_is_larger_than_64_mb_it", name = name))
                        .footer(
                            DialogFooter::new()
                                .child(
                                    Button::new("cancel-large")
                                        .label(tr("common.cancel"))
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("open-large")
                                        .primary()
                                        .label(tr("opening.open"))
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let path = path.clone();
                                            view.update(cx, |this, cx| {
                                                this.open_path(path, true, window, cx)
                                            });
                                        }),
                                ),
                        )
                });
            }
        }
        None
    }

    /// The untitled empty tab of a fresh start, replaced by the first opened file.
    fn is_pristine(&self, document: &Document, cx: &App) -> bool {
        document.path.is_none() && !document.dirty && document.editor.read(cx).text().len() == 0
    }

    fn find_open(&self, path: &Path) -> Option<usize> {
        let wanted = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.documents.iter().position(|document| {
            document.path.as_ref().is_some_and(|open| {
                std::fs::canonicalize(open).unwrap_or_else(|_| open.clone()) == wanted
            })
        })
    }

    fn reopen_with_encoding(
        &mut self,
        encoding: TextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        let (id, Some(path)) = (document.id, document.path.clone()) else {
            window.push_notification(tr("opening.the_document_has_not_been_saved_to"), cx);
            return;
        };
        if document.dirty {
            let view = cx.entity();
            window.open_dialog(cx, move |dialog, _, _| {
                let (view, path) = (view.clone(), path.clone());
                dialog
                    .title(tr("opening.reopen"))
                    .child(tr("opening.unsaved_changes_will_be_lost"))
                    .footer(
                        DialogFooter::new()
                            .child(
                                Button::new("cancel-reopen")
                                    .label(tr("common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("reopen")
                                    .primary()
                                    .label(tr("opening.reopen_2"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let path = path.clone();
                                        view.update(cx, |this, cx| {
                                            this.reload_from_disk(id, path, encoding, window, cx)
                                        });
                                    }),
                            ),
                    )
            });
            return;
        }
        self.reload_from_disk(id, path, encoding, window, cx);
    }

    /// Replaces the tab's text with the file on disk, discarding unsaved changes.
    pub(super) fn reload_tab(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &self.documents[index];
        if let Some(path) = document.path.clone() {
            self.reload_from_disk(id, path, document.encoding, window, cx);
        }
    }

    fn reload_from_disk(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        encoding: TextEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_spawn({
            let path = path.clone();
            async move { files::read_as(&path, encoding) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                let Some(index) = this.index_of(id) else {
                    return;
                };
                match result {
                    Ok((decoded, modified)) => {
                        let document = &mut this.documents[index];
                        document.encoding = encoding;
                        document.disk_encoding = Some(encoding);
                        document.line_ending = decoded.line_ending;
                        document.dirty = false;
                        document.backup_stale = false;
                        document.disk_modified = modified;
                        document
                            .editor
                            .update(cx, |editor, cx| editor.set_value(decoded.text, window, cx));
                        document.clean = Some(document.clean_state(cx));
                        document.line_changes.saved_version_changed(true, cx);
                        document.option_undo.clear();
                        document.option_redo.clear();
                        document.restored = None;
                        this.schedule_line_changes(index, cx);
                        session::remove_backup(id.0);
                        if index == this.active {
                            this.refresh_preview(cx);
                        }
                        this.schedule_session(cx);
                        cx.notify();
                    }
                    Err(error) => window.push_notification(
                        t!(
                            "opening.could_not_read",
                            file_name = file_name(&path),
                            error = error
                        ),
                        cx,
                    ),
                }
            })
            .ok();
        })
        .detach();
    }

    /// If the active file changed on disk, ask whether to reload it or keep the editor text.
    /// Runs only while the window is focused and only for the active tab.
    pub(super) fn check_external_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saves_in_flight > 0 || !window.is_window_active() {
            return;
        }
        let Some(document) = self.documents.get(self.active) else {
            return;
        };
        let (Some(path), Some(known)) = (document.path.clone(), document.disk_modified) else {
            return;
        };
        // Untitled documents can be activated before the component root is mounted.
        if window.has_active_dialog(cx) {
            return;
        }
        let (id, prompted) = (document.id, document.prompted_modified);
        let task = cx.background_spawn(async move {
            match std::fs::metadata(&path) {
                Ok(metadata) => metadata.modified().ok().map(Some),
                // `None` inside means the file is gone.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
                Err(_) => None,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(current) = task.await else {
                return;
            };
            let Some(current) = current else {
                this.update_in(cx, |this, window, cx| {
                    this.prompt_deleted_file(id, window, cx)
                })
                .ok();
                return;
            };
            if current == known || Some(current) == prompted {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                this.prompt_external_change(id, current, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// The file was deleted by another program: ask whether to keep the tab open or close it.
    fn prompt_deleted_file(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &self.documents[index];
        if index != self.active
            || self.saves_in_flight > 0
            || !window.is_window_active()
            || window.has_active_dialog(cx)
            || document.disk_modified.is_none()
        {
            return;
        }
        let name = document.title();
        let view = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let (keep_view, close_view) = (view.clone(), view.clone());
            dialog
                .title(tr("opening.file_deleted_from_disk"))
                .child(t!("opening.was_deleted_by_another_program", name = name))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("close-deleted")
                                .label(tr("tabs.close"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    close_view.update(cx, |this, cx| {
                                        this.remove_document(id, window, cx)
                                    });
                                }),
                        )
                        .child(
                            Button::new("keep-deleted")
                                .primary()
                                .label(tr("opening.keep_open"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    keep_view
                                        .update(cx, |this, cx| this.keep_after_deletion(id, cx));
                                }),
                        ),
                )
        });
    }

    /// The user kept a deleted file open: it becomes modified and is no longer watched until saved.
    fn keep_after_deletion(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &mut self.documents[index];
        document.disk_modified = None;
        document.disk_encoding = None;
        document.prompted_modified = None;
        document.clean = None;
        document.line_changes.saved_version_changed(false, cx);
        self.mark_modified(index, cx);
        self.schedule_line_changes(index, cx);
    }

    fn prompt_external_change(
        &mut self,
        id: DocumentId,
        current: SystemTime,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &mut self.documents[index];
        if index != self.active
            || self.saves_in_flight > 0
            || !window.is_window_active()
            || window.has_active_dialog(cx)
            || document.disk_modified == Some(current)
            || document.prompted_modified == Some(current)
        {
            return;
        }
        document.prompted_modified = Some(current);
        let (Some(path), encoding, dirty) =
            (document.path.clone(), document.encoding, document.dirty)
        else {
            return;
        };
        let name = file_name(&path);
        let view = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let (keep_view, reload_view) = (view.clone(), view.clone());
            let (reload_path, name) = (path.clone(), name.clone());
            let note = if dirty {
                tr("opening.unsaved_changes_in_the_editor_will")
            } else {
                ""
            };
            dialog
                .title(tr("opening.file_changed_on_disk"))
                .child(t!(
                    "opening.was_changed_by_another_program",
                    name = name,
                    note = note
                ))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("keep-external")
                                .label(tr("opening.keep"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    keep_view.update(cx, |this, cx| {
                                        this.keep_after_external_change(id, current, cx)
                                    });
                                }),
                        )
                        .child(
                            Button::new("reload-external")
                                .primary()
                                .label(tr("opening.reload"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let path = reload_path.clone();
                                    reload_view.update(cx, |this, cx| {
                                        this.reload_from_disk(id, path, encoding, window, cx)
                                    });
                                }),
                        ),
                )
        });
    }

    /// The user kept the editor text: remember the new disk state and mark the document modified.
    fn keep_after_external_change(
        &mut self,
        id: DocumentId,
        current: SystemTime,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &mut self.documents[index];
        document.disk_modified = Some(current);
        // No clean state to return to: the text now differs from the file on disk.
        document.clean = None;
        document.line_changes.saved_version_changed(false, cx);
        self.mark_modified(index, cx);
        self.schedule_line_changes(index, cx);
    }

    pub(super) fn on_new(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        self.new_untitled(window, cx);
    }

    pub(super) fn on_open(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.open_paths(paths, window, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn on_open_recent(
        &mut self,
        action: &OpenRecent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.settings.recent_files.get(action.0).cloned() {
            self.open_path(path, false, window, cx);
        }
    }

    pub(super) fn on_reopen_with_encoding(
        &mut self,
        action: &ReopenWithEncoding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reopen_with_encoding(action.0, window, cx);
    }
}
