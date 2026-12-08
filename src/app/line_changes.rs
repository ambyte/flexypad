//! Debounced line markers for changes against a document's saved text.

use std::{num::NonZeroU32, ops::Range, time::Duration};

use gpui_kit::component::{
    ActiveTheme as _,
    input::{
        EditorState, GutterDecoration, GutterDecorationCollection, InputEdit, InputEditsEvent,
        Rope, RopeExt as _,
    },
};
use gpui_kit::*;

use super::FlexyPad;
use crate::compare::{DeletionMarker, LIVE_DIFF_BYTES, LIVE_DIFF_LINES, LineDiff, changed_lines};
use crate::{
    document::{DocumentId, text_hash},
    files,
};

const DEBOUNCE: Duration = Duration::from_millis(250);
// Raw bytes may be larger than the normalized UTF-8 text (e.g. UTF-16 or CRLF).
const DISK_BYTE_LIMIT: u64 = 4 * 1024 * 1024;
// Continuous editing can keep postponing the exact comparison.
const MAX_PENDING_MARKS: usize = 256;

fn row_bytes(text: &Rope, rows: Range<usize>) -> Range<usize> {
    text.line_start_offset(rows.start)..text.line_start_offset(rows.end)
}

fn gutter_marks(changes: LineDiff, text: &Rope, color: Hsla) -> Vec<GutterDecoration> {
    let rows = changes
        .rows
        .into_iter()
        .map(|(range, _)| GutterDecoration::new(row_bytes(text, range)).with_color(color));
    let deletions = changes.deletions.into_iter().map(|marker| {
        let offset = match marker {
            DeletionMarker::Before(row) => text.line_start_offset(row),
            DeletionMarker::After(row) => text.line_end_offset(row),
        };
        GutterDecoration::new(offset..offset).with_color(color)
    });
    rows.chain(deletions).collect()
}

pub(crate) struct LineChanges {
    collection: GutterDecorationCollection,
    pending_collection: GutterDecorationCollection,
    generation: u64,
    composing: bool,
    task: Option<Task<()>>,
    pending_marks: usize,
    /// The saved row for each current row (one-based so `None` fits in four bytes).
    /// Allocated lazily when an edit first changes the row count.
    origins: Option<Vec<Option<NonZeroU32>>>,
    saved_rows: usize,
    track_origins: bool,
}

impl LineChanges {
    pub(super) fn new(editor: &Entity<EditorState>, cx: &mut App) -> Self {
        let (collection, pending_collection) = editor.update(cx, |editor, cx| {
            (
                editor.create_gutter_decorations_collection(Vec::new(), cx),
                editor.create_gutter_decorations_collection(Vec::new(), cx),
            )
        });
        Self {
            collection,
            pending_collection,
            generation: 0,
            composing: false,
            task: None,
            pending_marks: 0,
            origins: None,
            saved_rows: 0,
            track_origins: true,
        }
    }

    fn reset_baseline(&mut self, matches_buffer: bool) {
        self.origins = None;
        self.track_origins = matches_buffer;
    }

    pub(super) fn saved_version_changed(&mut self, matches_buffer: bool, cx: &mut App) {
        self.reset_baseline(matches_buffer);
        self.clear_marks(cx);
    }

    fn clear_marks(&mut self, cx: &mut App) {
        self.collection.clear(cx);
        self.clear_pending_marks(cx);
    }

    fn clear_pending_marks(&mut self, cx: &mut App) {
        if self.pending_marks != 0 {
            self.pending_collection.clear(cx);
            self.pending_marks = 0;
        }
    }
}

impl FlexyPad {
    pub(super) fn recolor_line_changes(&self, cx: &mut Context<Self>) {
        let color = cx.theme().warning;
        for document in &self.documents {
            let state = &document.line_changes;
            for collection in [&state.collection, &state.pending_collection] {
                let ranges = collection.get_ranges(cx);
                if !ranges.is_empty() {
                    let marks = ranges
                        .into_iter()
                        .map(|range| GutterDecoration::new(range).with_color(color))
                        .collect();
                    collection.set(marks, cx);
                }
            }
        }
    }

    pub(super) fn record_line_edits(
        &mut self,
        id: DocumentId,
        event: &InputEditsEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &mut self.documents[index];
        let state = &mut document.line_changes;
        if document.path.is_none()
            || document
                .clean
                .is_some_and(|clean| clean.text.0 > LIVE_DIFF_BYTES)
        {
            return;
        }
        let current = document.editor.read(cx).text().clone();
        state.record_edits(event.edits(), document.clean.is_some(), &current, cx);
    }

    pub(super) fn line_changes_composition(&mut self, index: usize, cx: &mut Context<Self>) {
        let document = &self.documents[index];
        if document.line_changes.composing != document.editor.read(cx).is_composing() {
            self.schedule_line_changes(index, cx);
        }
    }
}

impl LineChanges {
    fn record_edits(
        &mut self,
        edits: &[(InputEdit, Rope)],
        known_baseline: bool,
        current: &Rope,
        cx: &mut App,
    ) {
        // The last edit snapshot uses the current buffer coordinates. Earlier snapshots in
        // a batch (or an already queued edit) do not; the background diff reconciles them.
        if let [(edit, text)] = edits
            && edit.old_end_position.row != edit.new_end_position.row
            && live_size(text)
            && text == current
            && !(self.composing && full_replacement(edit, text))
        {
            let color = cx.theme().warning;
            if edit.start_byte == edit.old_end_byte
                && edit.start_position.column == 0
                && edit.new_end_position.row > edit.start_position.row
            {
                // GPUI points have left affinity. For a line insertion at a
                // deletion boundary, move it with the surviving line instead.
                let target = text.line_start_offset(edit.new_end_position.row);
                for collection in [&self.collection, &self.pending_collection] {
                    move_boundary(collection, edit.start_byte, target, color, cx);
                }
            }
            if self.pending_marks < MAX_PENDING_MARKS
                && let Some(range) =
                    structural_mark(edit, text, |removed| self.only_unsaved_rows(removed))
            {
                self.pending_marks += 1;
                self.pending_collection
                    .append(vec![GutterDecoration::new(range).with_color(color)], cx);
            }
        }
        if !self.track_origins || !known_baseline {
            return;
        }
        for (edit, text) in edits {
            let old_end = edit.old_end_position;
            let new_end = edit.new_end_position;
            let rows = text.lines_len();
            let old_rows = rows + old_end.row - new_end.row;
            // GPUI reports IME commits as whole-buffer replacements. A preedit
            // that leaves the row count alone still has the same row positions.
            let keeps_ime_rows = self.composing && old_end.row == new_end.row;
            if !live_size(text)
                || old_rows > LIVE_DIFF_LINES + 1
                || (full_replacement(edit, text) && !keeps_ime_rows)
            {
                // A whole-buffer replacement gives no individual row identities.
                self.reset_baseline(false);
                return;
            }
            if self
                .origins
                .as_ref()
                .is_some_and(|origins| origins.len() != old_rows)
            {
                self.reset_baseline(false);
                return;
            }
            if old_end.row == new_end.row {
                continue;
            }
            let origins = self.origins.get_or_insert_with(|| {
                self.saved_rows = old_rows;
                (1..=old_rows as u32).map(NonZeroU32::new).collect()
            });
            // A whole-line operation leaves the following row intact. A split or join
            // inside a line instead keeps the identity of the row where it began.
            let (old_limit, new_limit) = row_limits(edit);
            // Keep paired rows in place, move the untouched tail, and mark extra rows as new.
            let paired_limit = old_limit.min(new_limit);
            origins.splice(
                paired_limit..old_limit,
                std::iter::repeat_n(None, new_limit - paired_limit),
            );
        }
    }

    fn only_unsaved_rows(&self, removed: Range<usize>) -> bool {
        let Some(origins) = &self.origins else {
            return false;
        };
        if !origins
            .get(removed.clone())
            .is_some_and(|rows| rows.iter().all(Option::is_none))
        {
            return false;
        }
        // An inserted row can also be the result of Undo. If the surrounding
        // saved rows leave a gap, we cannot rule out removing a restored row.
        let left = if removed.start == 0 {
            Some(0)
        } else {
            origins[removed.start - 1].map(NonZeroU32::get)
        };
        let right = if removed.end == origins.len() {
            Some(self.saved_rows as u32 + 1)
        } else {
            origins[removed.end].map(NonZeroU32::get)
        };
        matches!((left, right), (Some(left), Some(right)) if left + 1 == right)
    }
}

impl FlexyPad {
    pub(super) fn schedule_line_changes(&mut self, index: usize, cx: &mut Context<Self>) {
        let document = &mut self.documents[index];
        let state = &mut document.line_changes;
        state.generation += 1;
        state.task = None;
        let editor = document.editor.read(cx);
        state.composing = editor.is_composing();
        let text = editor.text();
        let Some(path) = document.path.clone().filter(|_| {
            document.diff.is_none()
                && live_size(text)
                && document
                    .clean
                    .is_none_or(|clean| clean.text.0 <= LIVE_DIFF_BYTES)
        }) else {
            state.clear_marks(cx);
            return;
        };
        // The editor moves existing gutter ranges with the text while a diff is pending.
        if state.composing {
            return;
        }
        if !document.dirty {
            state.saved_version_changed(true, cx);
            return;
        }
        let snapshot = text.clone();
        let (id, generation, clean) = (document.id, state.generation, document.clean);
        let disk_encoding = document.disk_encoding;
        state.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let Ok(Some(origins)) = this.update(cx, |this, _| {
                let state = &this.documents[this.index_of(id)?].line_changes;
                (state.generation == generation).then(|| state.origins.clone())
            }) else {
                return;
            };
            let result = cx
                .background_spawn(async move {
                    let saved = files::read_for_live_diff(&path, disk_encoding, DISK_BYTE_LIMIT)?;
                    // Until an external change is acknowledged, don't silently switch from
                    // our known saved version to unrelated bytes on disk.
                    if clean.is_some_and(|clean| {
                        (saved.text.len(), text_hash(&saved.text)) != clean.text
                    }) {
                        return None;
                    }
                    Some(changed_lines(
                        &saved.text,
                        &snapshot.to_string(),
                        origins.as_deref(),
                    ))
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(index) = this.index_of(id) else {
                    return;
                };
                let document = &mut this.documents[index];
                let state = &mut document.line_changes;
                if state.generation != generation {
                    return;
                }
                state.task = None;
                if !document.editor.read(cx).is_composing() {
                    let marks = result.filter(|changes| !changes.is_empty()).map_or_else(
                        Vec::new,
                        |changes| {
                            gutter_marks(
                                changes,
                                document.editor.read(cx).text(),
                                cx.theme().warning,
                            )
                        },
                    );
                    state.collection.set(marks, cx);
                    state.clear_pending_marks(cx);
                }
            })
            .ok();
        }));
    }
}

fn live_size(text: &Rope) -> bool {
    text.len() <= LIVE_DIFF_BYTES && text.lines_len() <= LIVE_DIFF_LINES + 1
}

fn full_replacement(edit: &InputEdit, text: &Rope) -> bool {
    edit.start_byte == 0
        && edit.new_end_byte == text.len()
        && edit.old_end_byte != 0
        && (edit.old_end_position.row > 0 || edit.new_end_position.row > 0)
}

fn move_boundary(
    collection: &GutterDecorationCollection,
    from: usize,
    to: usize,
    color: Hsla,
    cx: &mut App,
) {
    let mut ranges = collection.get_ranges(cx);
    let mut moved = false;
    for range in &mut ranges {
        if range.start == from && range.end == from {
            *range = to..to;
            moved = true;
        }
    }
    if moved {
        collection.set(
            ranges
                .into_iter()
                .map(|range| GutterDecoration::new(range).with_color(color))
                .collect(),
            cx,
        );
    }
}

fn row_limits(edit: &InputEdit) -> (usize, usize) {
    let keep_following = edit.start_position.column == 0
        && (edit.new_end_position.column == 0 || edit.start_byte == edit.old_end_byte);
    let bias = usize::from(!keep_following);
    (
        edit.old_end_position.row + bias,
        edit.new_end_position.row + bias,
    )
}

fn structural_mark(
    edit: &InputEdit,
    text: &Rope,
    only_unsaved_rows: impl FnOnce(Range<usize>) -> bool,
) -> Option<Range<usize>> {
    let (old_limit, new_limit) = row_limits(edit);
    if new_limit > old_limit {
        // A trailing newline has no bytes on its new empty row. Mark the row
        // containing that newline instead of displaying it as a deletion point.
        let range = row_bytes(text, old_limit..new_limit);
        if range.is_empty() {
            Some(row_bytes(text, old_limit.saturating_sub(1)..new_limit))
        } else {
            Some(range)
        }
    } else if new_limit < old_limit && !only_unsaved_rows(new_limit..old_limit) {
        // A join anchors below the edited row; deleting full rows anchors before
        // the surviving row. The same byte offset also handles an empty buffer.
        Some(edit.new_end_byte..edit.new_end_byte)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{DEBOUNCE, DeletionMarker, LineDiff, Rope, gutter_marks};
    use crate::app::FlexyPad;
    use crate::app::tools::tests::fixture;
    use crate::compare::LineChange;
    use crate::encoding::{LineEnding, TextEncoding};
    use crate::{files, session};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, EntityInputHandler, TestAppContext};

    fn named_fixture(
        cx: &mut TestAppContext,
        name: &str,
        text: &str,
    ) -> (AnyWindowHandle, Entity<FlexyPad>, std::path::PathBuf) {
        let (handle, view) = fixture(cx);
        let path = files::config_dir().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |view, cx| {
                let document = &mut view.documents[view.active];
                document.path = Some(path.clone());
                document.disk_encoding = Some(TextEncoding::Utf8);
                document.disk_modified = std::fs::metadata(&path).unwrap().modified().ok();
                document.editor.update(cx, |editor, cx| {
                    editor.set_value(text.to_owned(), window, cx);
                    editor.focus(window, cx);
                });
                document.clean = Some(document.clean_state(cx));
            });
            window.render_frame(cx);
        })
        .unwrap();
        (handle, view, path)
    }

    fn edit(
        cx: &mut TestAppContext,
        handle: AnyWindowHandle,
        view: &Entity<FlexyPad>,
        range: std::ops::Range<usize>,
        text: &str,
    ) {
        cx.update_window(handle, |_, window, cx| {
            view.read(cx)
                .active_document()
                .editor
                .clone()
                .update(cx, |editor, cx| {
                    editor.set_selected_range(range, cx);
                    editor.replace(text.to_owned(), window, cx);
                });
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn compare(cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.background_executor.advance_clock(DEBOUNCE);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn insertion_at_deletion_moves_the_boundary_before_reconciliation(cx: &mut TestAppContext) {
        let (handle, view, path) = named_fixture(cx, "line-boundary.txt", "A\nB\nC\nD\n");
        edit(cx, handle, &view, 2..6, "");
        compare(cx);
        edit(cx, handle, &view, 2..2, "X\n");
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            assert_eq!(state.collection.get_ranges(cx), vec![4..4]);
            assert_eq!(state.pending_collection.get_ranges(cx), vec![2..4]);
        });
        compare(cx);
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            assert_eq!(state.collection.get_ranges(cx), vec![2..4, 4..4]);
            assert!(state.pending_collection.get_ranges(cx).is_empty());
        });
        std::fs::remove_file(path).unwrap();
    }

    #[gpui_kit::test]
    fn deletion_is_painted_at_viewport_edges_and_inside_a_fold(cx: &mut TestAppContext) {
        use gpui_kit::component::ActiveTheme as _;

        // The long indented line both wraps and belongs to a fold.
        let body = format!(
            "{}block {{\n    remove\n    {}\n}}\nend\n",
            "top\n".repeat(90),
            "word ".repeat(300)
        );
        let (handle, view, path) = named_fixture(cx, "line-paint.txt", &body);
        let editor = cx.update(|cx| view.read(cx).active_document().editor.clone());
        let remove = body.find("    remove\n").unwrap();
        edit(cx, handle, &view, remove..remove + "    remove\n".len(), "");
        compare(cx);

        cx.update_window(handle, |_, window, cx| {
            editor.update(cx, |editor, cx| editor.set_soft_wrap(true, window, cx));
            window.render_frame(cx);
            let line_height = editor.read(cx).line_height().unwrap();
            let viewport = editor.read(cx).input_bounds();
            let scale = window.scale_factor();
            let assert_painted =
                |window: &gpui_kit::Window, cx: &gpui_kit::App, y: gpui_kit::Pixels| {
                    assert!(window.painted_quads().iter().any(|quad| {
                        quad.background == cx.theme().warning.into()
                            && quad.bounds.intersects(&quad.content_mask.bounds)
                            && (quad.bounds.center().y.0 / scale - f32::from(y)).abs()
                                <= f32::from(line_height)
                    }));
                };
            let boundary = line_height * 91.;
            for edge in [gpui_kit::px(1.), viewport.size.height - gpui_kit::px(1.)] {
                editor.update(cx, |editor, cx| {
                    editor.set_scroll_y_f64(f64::from(f32::from(edge - boundary)), cx)
                });
                window.render_frame(cx);
                assert_painted(window, cx, viewport.top() + edge);
            }
            editor.update(cx, |editor, cx| {
                editor.apply_highlighter_fold_candidates(
                    vec![gpui_kit::component::input::FoldRange::new(90, 92)],
                    cx,
                );
                assert!(editor.set_folded(90, true, cx));
                editor.set_scroll_y_f64(f64::from(f32::from(line_height * -60.)), cx);
            });
            window.render_frame(cx);
            assert_painted(window, cx, viewport.top() + line_height * 30.5);
        })
        .unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[gpui_kit::test]
    fn ime_commit_keeps_a_deletion_before_the_surviving_duplicate(cx: &mut TestAppContext) {
        let (handle, view, path) = named_fixture(cx, "line-ime.txt", "same\nsame\nend\n");
        edit(cx, handle, &view, 0..5, "");
        compare(cx);
        cx.update_window(handle, |_, window, cx| {
            view.read(cx)
                .active_document()
                .editor
                .clone()
                .update(cx, |editor, cx| {
                    editor.replace_and_mark_text_in_range(Some(0..4), "変", None, window, cx);
                    assert!(editor.is_composing());
                });
        })
        .unwrap();
        compare(cx);
        cx.update(|cx| {
            assert_eq!(
                view.read(cx)
                    .active_document()
                    .line_changes
                    .collection
                    .get_ranges(cx),
                vec![0..0]
            );
        });
        cx.update_window(handle, |_, window, cx| {
            view.read(cx)
                .active_document()
                .editor
                .clone()
                .update(cx, |editor, cx| editor.unmark_text(window, cx));
        })
        .unwrap();
        compare(cx);
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            assert_eq!(state.collection.get_ranges(cx), vec![0..4, 0..0]);
        });
        std::fs::remove_file(path).unwrap();
    }

    #[gpui_kit::test]
    fn redo_marks_removal_of_a_restored_row_immediately(cx: &mut TestAppContext) {
        use gpui_kit::component::input::{Redo, Undo};
        let (handle, view, path) = named_fixture(cx, "line-redo.txt", "A\nB\nC\n");
        edit(cx, handle, &view, 0..1, "X");
        edit(cx, handle, &view, 2..4, "");
        compare(cx);
        cx.update_window(handle, |_, window, cx| {
            window.dispatch_action(Box::new(Undo), cx)
        })
        .unwrap();
        compare(cx);
        cx.update(|cx| {
            assert_eq!(
                &*view.read(cx).active_document().editor.read(cx).value(),
                "X\nB\nC\n"
            )
        });
        cx.update_window(handle, |_, window, cx| {
            window.dispatch_action(Box::new(Redo), cx)
        })
        .unwrap();
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            assert_eq!(state.pending_collection.get_ranges(cx), vec![2..2]);
        });
        std::fs::remove_file(path).unwrap();
    }

    #[gpui_kit::test]
    fn save_updates_the_baseline_without_losing_newer_line_marks(cx: &mut TestAppContext) {
        let (handle, view, path) = named_fixture(cx, "line-concurrent-save.txt", "A\n");
        edit(cx, handle, &view, 0..1, "B");
        compare(cx);
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |view, cx| {
                let id = view.active_document().id;
                view.save_document(id, false, false, window, cx);
                view.active_document()
                    .editor
                    .clone()
                    .update(cx, |editor, cx| {
                        editor.set_selected_range(2..2, cx);
                        editor.replace("C\n", window, cx);
                    });
            });
        })
        .unwrap();
        compare(cx);
        cx.update(|cx| {
            let document = view.read(cx).active_document();
            assert!(document.dirty);
            assert_eq!(document.line_changes.collection.get_ranges(cx), vec![2..4]);
        });
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            if cfg!(windows) { "B\r\n" } else { "B\n" }
        );
        std::fs::remove_file(path).unwrap();
    }

    #[gpui_kit::test]
    fn restored_backup_compares_using_disk_encoding_not_next_save_encoding(
        cx: &mut TestAppContext,
    ) {
        let (handle, view, path) = named_fixture(cx, "line-encoding.txt", "A\nB\n");
        let bytes: Vec<_> = "A\nB\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        std::fs::write(&path, bytes).unwrap();
        let id = 78201;
        session::write_backup(id, "A\nChanged\n");
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.restore_snapshot(
                    session::SessionSnapshot {
                        entries: vec![session::SessionEntry {
                            id,
                            path: Some(path.clone()),
                            untitled_number: 0,
                            encoding: TextEncoding::Utf8,
                            disk_encoding: Some(TextEncoding::Utf16Le),
                            line_ending: LineEnding::Lf,
                            language: "text".into(),
                            dirty: true,
                            caret: 0,
                            pinned: false,
                            group: None,
                        }],
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        compare(cx);
        cx.update(|cx| {
            let view = view.read(cx);
            let document = &view.documents[view.index_of(crate::document::DocumentId(id)).unwrap()];
            assert_eq!(document.encoding, TextEncoding::Utf8);
            assert_eq!(document.line_changes.collection.get_ranges(cx), vec![2..10]);
        });
        session::remove_backup(id);
        std::fs::remove_file(path).unwrap();
    }

    #[core::prelude::v1::test]
    fn gutter_uses_one_color_and_utf8_ranges_for_all_changes() {
        let text = Rope::from("строка\nnew\nlast");
        let color = gpui_kit::red().into();
        let marks = gutter_marks(
            LineDiff {
                rows: vec![(0..1, LineChange::Modified), (1..3, LineChange::Added)],
                deletions: vec![DeletionMarker::Before(1), DeletionMarker::After(2)],
            },
            &text,
            color,
        );
        let ranges: Vec<_> = marks.iter().map(|mark| mark.range().clone()).collect();
        assert_eq!(ranges, vec![0..13, 13..21, 13..13, 21..21]);
        assert!(marks.iter().all(|mark| mark.color() == Some(color)));
    }

    #[core::prelude::v1::test]
    fn structural_marks_cover_a_newline_at_eof_and_skip_removing_unsaved_rows() {
        use super::{InputEdit, structural_mark};
        use gpui_kit::component::input::Point;

        let enter = InputEdit {
            start_byte: 3,
            old_end_byte: 3,
            new_end_byte: 4,
            start_position: Point::new(0, 3),
            old_end_position: Point::new(0, 3),
            new_end_position: Point::new(1, 0),
        };
        assert_eq!(
            structural_mark(&enter, &Rope::from("end\n"), |_| false),
            Some(0..4)
        );

        let delete = InputEdit {
            start_byte: 4,
            old_end_byte: 8,
            new_end_byte: 4,
            start_position: Point::new(1, 0),
            old_end_position: Point::new(2, 0),
            new_end_position: Point::new(1, 0),
        };
        let text = Rope::from("end\n");
        assert_eq!(structural_mark(&delete, &text, |_| false), Some(4..4));
        assert_eq!(structural_mark(&delete, &text, |_| true), None);
    }

    #[gpui_kit::test]
    fn line_marks_track_latest_edit_and_clear_on_save(cx: &mut TestAppContext) {
        let path =
            std::env::temp_dir().join(format!("flexypad-line-marks-{}.txt", std::process::id()));
        std::fs::write(&path, "saved\r\n").unwrap();
        let (handle, view) = fixture(cx);
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |view, cx| {
                let document = &mut view.documents[view.active];
                document.path = Some(path.clone());
                document.disk_encoding = Some(TextEncoding::Utf8);
                document.disk_modified =
                    Some(std::fs::metadata(&path).unwrap().modified().unwrap());
                document.line_ending = LineEnding::CrLf;
                document
                    .editor
                    .update(cx, |editor, cx| editor.set_value("saved\n", window, cx));
                document.clean = Some(document.clean_state(cx));
            });
        })
        .unwrap();

        let replace =
            |cx: &mut TestAppContext, range: std::ops::Range<usize>, text: &'static str| {
                cx.update_window(handle, |_, window, cx| {
                    view.read(cx)
                        .active_document()
                        .editor
                        .clone()
                        .update(cx, |editor, cx| {
                            editor.set_selected_range(range, cx);
                            editor.replace(text, window, cx);
                        });
                    window.render_frame(cx);
                })
                .unwrap();
                cx.run_until_parked();
            };
        replace(cx, 0..0, "added\n");
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            assert_eq!(state.pending_collection.get_ranges(cx), vec![0..6]);
        });
        cx.background_executor.advance_clock(DEBOUNCE);
        cx.run_until_parked();
        cx.update(|cx| {
            let document = view.read(cx).active_document();
            assert_eq!(document.line_changes.collection.get_ranges(cx), vec![0..6]);
            assert!(
                document
                    .line_changes
                    .pending_collection
                    .get_ranges(cx)
                    .is_empty()
            );
        });

        replace(cx, 6..11, "changed");
        cx.background_executor.advance_clock(DEBOUNCE / 2);
        replace(cx, 0..5, "inserted");
        cx.background_executor.advance_clock(DEBOUNCE / 2);
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(
                view.read(cx)
                    .active_document()
                    .line_changes
                    .collection
                    .get_ranges(cx),
                vec![0..9],
            )
        });

        cx.background_executor.advance_clock(DEBOUNCE / 2);
        cx.run_until_parked();
        cx.update(|cx| {
            let document = view.read(cx).active_document();
            assert_eq!(document.encoding, TextEncoding::Utf8);
            assert_eq!(document.line_ending, LineEnding::CrLf);
            assert_eq!(
                document.line_changes.collection.get_ranges(cx),
                vec![0..9, 9..17]
            );
        });

        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.save_document(view.active_document().id, false, false, window, cx)
            });
        })
        .unwrap();
        cx.run_until_parked();
        cx.update(|cx| {
            let document = view.read(cx).active_document();
            assert!(!document.dirty);
            assert!(document.line_changes.collection.get_ranges(cx).is_empty());
        });
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "inserted\r\nchanged\r\n"
        );

        replace(cx, 9..17, "");
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            assert_eq!(state.pending_collection.get_ranges(cx), vec![9..9]);
        });
        replace(cx, 0..0, "temp\n");
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            assert_eq!(state.pending_collection.get_ranges(cx), vec![14..14, 0..5]);
        });
        cx.background_executor.advance_clock(DEBOUNCE);
        cx.run_until_parked();
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            assert_eq!(state.collection.get_ranges(cx), vec![0..5, 14..14]);
            assert!(state.pending_collection.get_ranges(cx).is_empty());
        });

        replace(cx, 0..5, "");
        cx.background_executor.advance_clock(DEBOUNCE);
        cx.run_until_parked();
        cx.update(|cx| {
            let collection = &view.read(cx).active_document().line_changes.collection;
            assert_eq!(collection.get_ranges(cx), vec![9..9]);
        });

        replace(cx, 9..9, "changed\n");
        cx.update(|cx| {
            let state = &view.read(cx).active_document().line_changes;
            // Restoring the saved text clears both kinds of marks immediately.
            assert!(state.pending_collection.get_ranges(cx).is_empty());
            assert!(state.collection.get_ranges(cx).is_empty());
        });
        replace(cx, 0..9, "");
        cx.background_executor.advance_clock(DEBOUNCE);
        cx.run_until_parked();
        cx.update(|cx| {
            let collection = &view.read(cx).active_document().line_changes.collection;
            assert_eq!(collection.get_ranges(cx), vec![0..0]);
        });

        // Editing the surviving neighbor must not move the deletion to the next row.
        replace(cx, 0..7, "neighbor");
        cx.background_executor.advance_clock(DEBOUNCE);
        cx.run_until_parked();
        cx.update(|cx| {
            let collection = &view.read(cx).active_document().line_changes.collection;
            assert_eq!(collection.get_ranges(cx), vec![0..9, 0..0]);
        });
        std::fs::remove_file(path).unwrap();
    }
}
