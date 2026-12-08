//! File comparison: the active tab against the nearest tab on its left or against its own file
//! on disk, shown in a separate tab that opens right after the active one.

use crate::i18n::{t, tr};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    diff::{Diff, DiffFile, DiffMode, DiffState},
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::{CompareWithLeft, CompareWithSaved};
use crate::compare;
use crate::document::{DiffBase, DiffTab, DocumentId};
use crate::encoding::{LineEnding, TextEncoding};
use crate::files;
use crate::language::Language;

/// A finished comparison: the patch, or `None` when the texts are identical.
type PatchResult = Result<Option<String>, String>;

impl FlexyPad {
    /// The tab the active one is compared with: the nearest regular tab to its left.
    pub(super) fn compare_source(&self, cx: &App) -> Option<usize> {
        if self.documents.get(self.active)?.diff.is_some() {
            return None;
        }
        self.pane_documents(self.active_document().id, cx)
            .into_iter()
            .take_while(|id| *id != self.active_document().id)
            .filter_map(|id| self.index_of(id))
            .filter(|&index| self.documents[index].diff.is_none())
            .last()
    }

    pub(super) fn on_compare_with_left(
        &mut self,
        _: &CompareWithLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compare_with_left(window, cx);
    }

    fn compare_with_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_document().diff.is_some() {
            window.push_notification(tr("compare.this_is_a_comparison_tab_select_a"), cx);
            return;
        }
        let Some(left_index) = self.compare_source(cx) else {
            window.push_notification(tr("compare.there_is_no_tab_to_the_left_to"), cx);
            return;
        };
        let (left, right) = (&self.documents[left_index], self.active_document());
        let (left_id, right_id) = (left.id, right.id);
        let (left_name, right_name) = (left.title().to_string(), right.title().to_string());
        let language = right.language;
        // Snapshots: the diff keeps its own copy of both texts until the tab is closed.
        let left_text = left.editor.read(cx).value().to_string();
        let right_text = right.editor.read(cx).value().to_string();

        let titles = (left_name.clone(), right_name.clone());
        let task = cx.background_spawn(async move {
            Ok(compare::unified_patch(
                &left_name,
                &left_text,
                &right_name,
                &right_text,
            ))
        });
        let sides = (DiffBase::Document(left_id), right_id);
        self.spawn_compare(sides, titles, language, task, window, cx);
    }

    /// The active document is a file with unsaved changes to compare with its version on disk.
    pub(super) fn can_compare_with_saved(&self) -> bool {
        let document = self.active_document();
        document.diff.is_none() && document.path.is_some() && document.dirty
    }

    pub(super) fn on_compare_with_saved(
        &mut self,
        _: &CompareWithSaved,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compare_with_saved(window, cx);
    }

    /// The saved file on the left, the editor text on the right.
    fn compare_with_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.active_document();
        if document.diff.is_some() {
            window.push_notification(tr("compare.this_is_a_comparison_tab_select_a"), cx);
            return;
        }
        let Some(path) = document.path.clone() else {
            window.push_notification(tr("compare.the_document_has_never_been_saved"), cx);
            return;
        };
        // The file still holds the encoding of the last save, even if a new one is already chosen.
        let encoding = document
            .clean
            .map_or(document.encoding, |clean| clean.encoding);
        let right_id = document.id;
        let right_name = document.title().to_string();
        let left_name = t!("compare.saved_version", name = right_name);
        let language = document.language;
        let right_text = document.editor.read(cx).value().to_string();

        let titles = (left_name.clone(), right_name.clone());
        let task = cx.background_spawn(async move {
            let (saved, _) = files::read_as(&path, encoding)
                .map_err(|error| files::describe_io_error(&error))?;
            Ok(compare::unified_patch(
                &left_name,
                &saved.text,
                &right_name,
                &right_text,
            ))
        });
        let sides = (DiffBase::Saved, right_id);
        self.spawn_compare(sides, titles, language, task, window, cx);
    }

    fn spawn_compare(
        &mut self,
        sides: (DiffBase, DocumentId),
        titles: (String, String),
        language: Language,
        task: Task<PatchResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let patch = task.await;
            this.update_in(cx, |this, window, cx| {
                this.finish_compare(sides, titles, language, patch, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn finish_compare(
        &mut self,
        (left, right_id): (DiffBase, DocumentId),
        (left_name, right_name): (String, String),
        language: Language,
        patch: PatchResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let patch = match patch {
            Ok(Some(patch)) => patch,
            Ok(None) => {
                let message = match left {
                    DiffBase::Saved => t!("compare.no_changes_since_saved", name = right_name),
                    DiffBase::Document(_) => t!(
                        "compare.the_contents_of_and_are_identical",
                        left_name = left_name,
                        right_name = right_name
                    ),
                };
                window.push_notification(message, cx);
                return;
            }
            Err(error) => {
                window.push_notification(
                    t!("compare.could_not_read_the_saved_file", error = error),
                    cx,
                );
                return;
            }
        };
        let files = match DiffFile::parse(&patch) {
            Ok(files) => files,
            Err(error) => {
                window.push_notification(
                    t!("compare.could_not_build_the_comparison", error = error),
                    cx,
                );
                return;
            }
        };
        let highlight = language != Language::PLAIN;
        let files: Vec<DiffFile> = files
            .into_iter()
            .map(|file| {
                if highlight {
                    file.with_language(language.highlighter())
                } else {
                    file
                }
            })
            .collect();
        let additions = files.iter().map(|file| file.additions()).sum();
        let deletions = files.iter().map(|file| file.deletions()).sum();

        // Comparing the same pair again refreshes its tab instead of opening another one.
        let existing = self.documents.iter().position(|document| {
            document
                .diff
                .as_ref()
                .is_some_and(|diff| diff.left == left && diff.right == right_id)
        });
        if let Some(index) = existing {
            if let Some(diff) = self.documents[index].diff.as_mut() {
                diff.expanded = false;
                diff.additions = additions;
                diff.deletions = deletions;
                diff.state
                    .update(cx, |state, cx| state.set_files(files, cx));
            }
            self.activate(index, window, cx);
            return;
        }

        let state = cx.new(|cx| {
            DiffState::new(files, cx)
                .with_mode(DiffMode::Split)
                .with_context_lines(Some(compare::CONTEXT_LINES))
        });
        let id = self.allocate_id();
        self.add_document(
            id,
            None,
            0,
            String::new(),
            TextEncoding::Utf8,
            LineEnding::platform_default(),
            Language::PLAIN,
            false,
            None,
            window,
            cx,
        );
        let mut document = self.documents.pop().expect("document was just added");
        document.diff = Some(DiffTab {
            state,
            left,
            right: right_id,
            title: format!("{left_name} ↔ {right_name}").into(),
            mode: DiffMode::Split,
            expanded: false,
            additions,
            deletions,
        });

        // Right after the compared tab and in its group; pinned tabs stay in front.
        let anchor = self.index_of(right_id).unwrap_or(self.active);
        document.group = self.documents.get(anchor).and_then(|d| d.group);
        let position = (anchor + 1).min(self.documents.len());
        self.documents.insert(position, document);
        // The worker may finish after command focus moved to another pane. Anchor the
        // comparison beside its right-hand source, not wherever focus happens to be now.
        if let Some(node) = self.pane_of(right_id, cx) {
            let ix = self
                .pane_documents(right_id, cx)
                .iter()
                .position(|held| *held == right_id)
                .map(|ix| ix + 1);
            self.move_document_to(
                id,
                gpui_kit::component::dock::InsertTarget::Tabs {
                    node,
                    ix,
                    activate: true,
                },
                window,
                cx,
            );
            if let Some(index) = self.index_of(id) {
                self.documents[index].group = self
                    .documents
                    .get(anchor)
                    .and_then(|document| document.group);
            }
        }
        self.normalize_tabs();
        self.sync_pane_membership(true, cx);
        self.normalize_pane_order(cx);
        if let Some(index) = self.index_of(id) {
            self.activate(index, window, cx);
        }
    }

    fn active_diff(&self) -> Option<&DiffTab> {
        self.documents.get(self.active)?.diff.as_ref()
    }

    pub(super) fn set_diff_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        let Some(diff) = self
            .documents
            .get_mut(self.active)
            .and_then(|document| document.diff.as_mut())
        else {
            return;
        };
        diff.mode = mode;
        diff.state.update(cx, |state, cx| state.set_mode(mode, cx));
        cx.notify();
    }

    /// Switch between a few lines around each change and the whole files.
    pub(super) fn toggle_diff_expanded(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self
            .documents
            .get_mut(self.active)
            .and_then(|document| document.diff.as_mut())
        else {
            return;
        };
        diff.expanded = !diff.expanded;
        let expanded = diff.expanded;
        diff.state.update(cx, |state, cx| {
            if expanded {
                state.expand_unchanged(cx);
            } else {
                state.collapse_unchanged(cx);
            }
        });
        cx.notify();
    }

    /// Jump to the next or previous changed block.
    pub(super) fn step_diff(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(state) = self.active_diff().map(|diff| diff.state.clone()) else {
            return;
        };
        state.update(cx, |state, cx| {
            if forward {
                state.next_change(cx);
            } else {
                state.previous_change(cx);
            }
        });
    }

    pub(super) fn render_diff(&self, diff: &DiffTab, cx: &mut Context<Self>) -> impl IntoElement {
        // Diff has one horizontal scroll for both columns, so long lines in the side-by-side
        // mode wrap to keep both files in view; the single column follows the wrap setting.
        let wrap = diff.mode == DiffMode::Split || self.settings.word_wrap;
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(cx.theme().background)
            .child(Diff::new(&diff.state).soft_wrap(wrap).size_full())
    }
}
