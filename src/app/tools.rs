//! Tools menu and workflows. Blocking I/O and expensive text work run on the background executor.

use std::path::PathBuf;
use std::time::SystemTime;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    menu::{DropdownMenu as _, PopupMenu},
    v_flex,
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::{ComputeHash, FileTool, ShowDocumentProperties, TransformText, UseFileTool};
use crate::document::DocumentId;
use crate::hashes::{self, Algorithm};
use crate::i18n::{t, tr};
use crate::system_tools::{self, FileCommand};
use crate::text_tools::{self, CASE_TRANSFORMS, LINE_TRANSFORMS};

impl FlexyPad {
    pub(super) fn tools_menu(&self, focus: FocusHandle, cx: &App) -> impl IntoElement {
        let document = self.active_document();
        let is_diff = document.diff.is_some();
        let no_path = is_diff || document.path.is_none();
        let runnable = !is_diff
            && document
                .path
                .as_deref()
                .is_some_and(system_tools::is_runnable);
        let no_selection = is_diff || document.editor.read(cx).selected_range().is_empty();
        let busy = self.tools_task.is_some();
        Button::new("menu-tools")
            .ghost()
            .small()
            .label(tr("tools.menu"))
            .dropdown_menu(move |menu, window, cx| {
                menu.action_context(focus.clone())
                    .submenu(tr("tools.file_system"), window, cx, move |menu, _, _| {
                        let menu = [
                            ("tools.terminal", FileTool::Terminal, no_path || busy),
                            ("tab_bar.open_containing_folder", FileTool::Reveal, no_path),
                            ("tab_bar.copy_full_path", FileTool::CopyPath, no_path),
                            ("tools.copy_name", FileTool::CopyName, no_path),
                            ("tools.copy_folder", FileTool::CopyFolder, no_path),
                            ("tools.copy_unc", FileTool::CopyUnc, no_path || busy),
                            ("tools.open_default", FileTool::OpenDefault, no_path || busy),
                            ("tools.run", FileTool::Run, !runnable || busy),
                        ]
                        .into_iter()
                        .fold(menu, |menu, (label, tool, disabled)| {
                            menu.menu_with_disabled(
                                tr(label),
                                Box::new(UseFileTool(tool)),
                                disabled,
                            )
                        });
                        menu.separator().menu_with_disabled(
                            tr("tools.properties"),
                            Box::new(ShowDocumentProperties),
                            is_diff || busy,
                        )
                    })
                    .submenu(tr("tools.lines"), window, cx, move |menu, _, _| {
                        transform_items(menu, LINE_TRANSFORMS, is_diff || busy)
                    })
                    .submenu(tr("tools.case"), window, cx, move |menu, _, _| {
                        transform_items(menu, CASE_TRANSFORMS, is_diff || busy)
                    })
                    .submenu(tr("tools.hashes"), window, cx, move |menu, window, cx| {
                        menu.submenu(tr("tools.hash_selection"), window, cx, move |menu, _, _| {
                            hash_items(menu, false, no_selection || busy)
                        })
                        .submenu(
                            tr("tools.hash_file"),
                            window,
                            cx,
                            move |menu, _, _| hash_items(menu, true, no_path || busy),
                        )
                    })
            })
    }

    pub(super) fn on_transform_text(
        &mut self,
        action: &TransformText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        if document.diff.is_some() || self.tools_task.is_some() {
            return;
        }
        let id = document.id;
        let editor = document.editor.read(cx);
        let selection = editor.selected_range();
        let range = if selection.is_empty() {
            0..editor.text().len()
        } else {
            selection.clone()
        };
        // Rope snapshots share storage. The transient strings are allocated on the worker only.
        let rope = editor.text().clone();
        let operation = action.0;
        let selected = range.clone();
        let task = cx.background_spawn(async move {
            let source = rope.to_string();
            let start_column = source[..selected.start]
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .chars()
                .fold(0, |column, ch| {
                    if ch == '\t' {
                        column + crate::indent::TAB_SIZE - column % crate::indent::TAB_SIZE
                    } else {
                        column + 1
                    }
                });
            let replacement = text_tools::transform(
                &source[selected],
                operation,
                crate::indent::TAB_SIZE,
                start_column,
            );
            (source, replacement)
        });
        window.push_notification(tr("tools.working"), cx);
        self.tools_task = Some(cx.spawn_in(window, async move |this, cx| {
            let (source, replacement) = task.await;
            this.update_in(cx, |this, window, cx| {
                this.tools_task = None;
                cx.notify();
                let Some(index) = this.index_of(id) else {
                    return;
                };
                let editor = this.documents[index].editor.clone();
                let state = editor.read(cx);
                if state.value().as_ref() != source || state.selected_range() != selection {
                    window.push_notification(tr("tools.text_changed"), cx);
                    return;
                }
                if source[range.clone()] == replacement {
                    return;
                }
                let end = range.start + replacement.len();
                editor.update(cx, |state, cx| {
                    state.set_selected_range(range.clone(), cx);
                    state.replace(replacement, window, cx);
                    state.set_selected_range(range.start..end, cx);
                });
                this.editor_changed(id, cx);
            })
            .ok();
        }));
        cx.notify();
    }

    pub(super) fn on_use_file_tool(
        &mut self,
        action: &UseFileTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        if document.diff.is_some() {
            return;
        }
        let id = document.id;
        let Some(path) = document.path.clone() else {
            return;
        };
        match action.0 {
            FileTool::Reveal => self.reveal_in_folder(id, window, cx),
            FileTool::CopyPath => self.copy_full_path(id, cx),
            FileTool::CopyName => {
                cx.write_to_clipboard(ClipboardItem::new_string(crate::files::file_name(&path)))
            }
            FileTool::CopyFolder => {
                if let Some(parent) = path.parent() {
                    cx.write_to_clipboard(ClipboardItem::new_string(parent.display().to_string()));
                }
            }
            FileTool::Run => {
                if !system_tools::is_runnable(&path) || self.tools_task.is_some() {
                    return;
                }
                let view = cx.entity().downgrade();
                window.open_dialog(cx, move |dialog, _, _| {
                    let (view, path) = (view.clone(), path.clone());
                    dialog
                        .title(tr("tools.run_title"))
                        .child(t!(
                            "tools.run_warning",
                            name = crate::files::file_name(&path)
                        ))
                        .footer(
                            DialogFooter::new().child(close_button()).child(
                                Button::new("run-saved-file")
                                    .label(tr("tools.run_confirm"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        view.update(cx, |this, cx| {
                                            this.launch_file_tool(
                                                id,
                                                path.clone(),
                                                FileTool::Run,
                                                window,
                                                cx,
                                            );
                                        })
                                        .ok();
                                    }),
                            ),
                        )
                });
            }
            tool => self.launch_file_tool(id, path, tool, window, cx),
        }
    }

    fn launch_file_tool(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        tool: FileTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tools_task.is_some() || self.index_of(id).is_none() {
            return;
        }
        let task = cx.background_spawn(async move {
            if tool == FileTool::CopyUnc {
                return system_tools::unc_path(&path).map(Some);
            }
            let command = match tool {
                FileTool::Terminal => FileCommand::Terminal,
                FileTool::OpenDefault => FileCommand::OpenDefault,
                FileTool::Run => FileCommand::Run,
                _ => return Ok(None),
            };
            system_tools::execute(command, &path).map(|()| None)
        });
        self.tools_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.tools_task = None;
                match result {
                    Ok(Some(path)) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()))
                    }
                    Err(error) => tool_error(error, window, cx),
                    _ => {}
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub(super) fn on_compute_hash(
        &mut self,
        action: &ComputeHash,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        if document.diff.is_some() || self.tools_task.is_some() {
            return;
        }
        let (id, algorithm) = (document.id, action.algorithm);
        let (source, task) = if action.from_file {
            let Some(path) = document.path.clone() else {
                return;
            };
            let source = path.display().to_string();
            let task = cx.background_spawn(async move { hashes::file(&path, algorithm) });
            (source, task)
        } else {
            let editor = document.editor.read(cx);
            let range = editor.selected_range();
            if range.is_empty() {
                return;
            }
            let rope = editor.text().clone();
            let source = tr("tools.hash_selection").to_string();
            let task = cx.background_spawn(async move {
                let selected = rope.slice(range).to_string();
                hashes::reader(selected.as_bytes(), algorithm)
            });
            (source, task)
        };
        window.push_notification(tr("tools.working"), cx);
        self.tools_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.tools_task = None;
                cx.notify();
                if this.index_of(id).is_none() {
                    return;
                }
                match result {
                    Ok(value) => open_hash_result(algorithm, source, value, window, cx),
                    Err(error) => tool_error(error, window, cx),
                }
            })
            .ok();
        }));
        cx.notify();
    }

    pub(super) fn on_show_document_properties(
        &mut self,
        _: &ShowDocumentProperties,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.active_document();
        if document.diff.is_some() || self.tools_task.is_some() {
            return;
        }
        let (id, title, path, encoding, eol) = (
            document.id,
            document.title().to_string(),
            document.path.clone(),
            document.encoding.menu_label(),
            document.line_ending.label(),
        );
        let rope = document.editor.read(cx).text().clone();
        let task = cx.background_spawn(async move {
            let text = rope.to_string();
            let counts = text_counts(&text);
            let metadata = path.as_deref().map(std::fs::metadata).transpose();
            (counts, metadata)
        });
        window.push_notification(tr("tools.working"), cx);
        self.tools_task = Some(cx.spawn_in(window, async move |this, cx| {
            let (counts, metadata) = task.await;
            this.update_in(cx, |this, window, cx| {
                this.tools_task = None;
                cx.notify();
                if this.index_of(id).is_none() {
                    return;
                }
                let metadata = match metadata {
                    Ok(value) => value,
                    Err(error) => {
                        tool_error(error, window, cx);
                        None
                    }
                };
                let unavailable = || tr("tools.unavailable").to_string();
                let rows = vec![
                    (
                        "tools.size",
                        metadata
                            .as_ref()
                            .map(|m| file_size(m.len()))
                            .unwrap_or_else(unavailable),
                    ),
                    (
                        "tools.created",
                        timestamp(metadata.as_ref().and_then(|m| m.created().ok())),
                    ),
                    (
                        "tools.modified",
                        timestamp(metadata.as_ref().and_then(|m| m.modified().ok())),
                    ),
                    (
                        "tools.accessed",
                        timestamp(metadata.as_ref().and_then(|m| m.accessed().ok())),
                    ),
                    ("tools.encoding", encoding.to_string()),
                    ("tools.eol", eol.to_string()),
                    ("tools.line_count", counts.0.to_string()),
                    ("tools.word_count", counts.1.to_string()),
                    ("tools.char_count", counts.2.to_string()),
                ];
                window.open_dialog(cx, move |dialog, _, cx| {
                    dialog
                        .title(tr("tools.properties"))
                        .child(
                            v_flex()
                                .gap_3()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(tr("tools.disk_hint")),
                                )
                                .children(rows.iter().map(|(label, value)| {
                                    h_flex().justify_between().gap_4().child(tr(label)).child(
                                        div()
                                            .id(*label)
                                            .test_support()
                                            .aria_label(value.clone())
                                            .child(value.clone()),
                                    )
                                })),
                        )
                        .footer(DialogFooter::new().child(close_button()))
                });
            })
            .ok();
        }));
        cx.notify();
    }
}

fn transform_items(
    menu: PopupMenu,
    operations: &[(text_tools::Transform, &'static str)],
    disabled: bool,
) -> PopupMenu {
    operations
        .iter()
        .fold(menu.scrollable(true), |menu, (operation, key)| {
            menu.menu_with_disabled(tr(key), Box::new(TransformText(*operation)), disabled)
        })
}

fn hash_items(menu: PopupMenu, from_file: bool, disabled: bool) -> PopupMenu {
    Algorithm::ALL.into_iter().fold(menu, |menu, algorithm| {
        menu.menu_with_disabled(
            algorithm.label(),
            Box::new(ComputeHash {
                algorithm,
                from_file,
            }),
            disabled,
        )
    })
}

fn tool_error(error: std::io::Error, window: &mut Window, cx: &mut App) {
    window.push_notification(
        t!(
            "tools.failed",
            reason = crate::files::describe_io_error(&error)
        ),
        cx,
    );
}

fn close_button() -> Button {
    Button::new("close-tools-dialog")
        .label(tr("help.close"))
        .on_click(|_, window, cx| window.close_dialog(cx))
}

fn open_hash_result(
    algorithm: Algorithm,
    source: String,
    value: String,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, _, _| {
        let copied = value.clone();
        dialog
            .title(tr("tools.hash_result"))
            .child(
                v_flex()
                    .gap_3()
                    .child(t!("tools.hash_source", source = source))
                    .child(t!(
                        "tools.hash_value",
                        algorithm = algorithm.label(),
                        value = value
                    )),
            )
            .footer(
                DialogFooter::new().child(close_button()).child(
                    Button::new("copy-hash")
                        .label(tr("menus.copy"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                        }),
                ),
            )
    });
}

/// Match desktop file-size conventions: 1024-based units, capped at gigabytes.
fn file_size(bytes: u64) -> String {
    if bytes < 1024 {
        return t!("tools.bytes", count = bytes);
    }
    let (divisor, key) = if bytes < 1024 * 1024 {
        (1024, "tools.kilobytes")
    } else if bytes < 1024 * 1024 * 1024 {
        (1024 * 1024, "tools.megabytes")
    } else {
        (1024 * 1024 * 1024, "tools.gigabytes")
    };
    crate::i18n::format(
        key,
        &[("count", &format!("{:.2}", bytes as f64 / divisor as f64))],
    )
}

fn timestamp(time: Option<SystemTime>) -> String {
    time.map(|time| {
        chrono::DateTime::<chrono::Local>::from(time)
            .format("%Y-%m-%d %H:%M:%S %:z")
            .to_string()
    })
    .unwrap_or_else(|| tr("tools.unavailable").to_string())
}

/// Unicode scalar values, whitespace-delimited words, and editor-style logical lines.
fn text_counts(text: &str) -> (usize, usize, usize) {
    (
        text.bytes().filter(|byte| *byte == b'\n').count() + 1,
        text.split_whitespace().count(),
        text.chars().count(),
    )
}

#[cfg(test)]
pub(super) mod tests;
