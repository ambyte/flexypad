//! File comparison: turns two texts into a unified diff that the `Diff` component displays.
//! Pure logic, no I/O and no UI.

use std::time::{Duration, Instant};
use std::{num::NonZeroU32, ops::Range};

use similar::{Algorithm, DiffTag, TextDiff, capture_diff_slices_deadline};

/// Unchanged lines shown around every change while the rest is folded.
pub const CONTEXT_LINES: usize = 3;
/// A pathological input falls back to a coarser diff instead of freezing the worker.
const DIFF_TIMEOUT: Duration = Duration::from_secs(5);

/// Bound the live diff separately from explicit comparisons, including files of tiny lines.
pub(crate) const LIVE_DIFF_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const LIVE_DIFF_LINES: usize = 50_000;
const LIVE_DIFF_TIMEOUT: Duration = Duration::from_millis(75);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineChange {
    Added,
    Modified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeletionMarker {
    Before(usize),
    After(usize),
}

#[derive(Default)]
pub(crate) struct LineDiff {
    /// Sorted, nonoverlapping ranges of zero-based rows in the current text.
    pub rows: Vec<(Range<usize>, LineChange)>,
    /// Sorted anchors; a row can have deletions both before and after it.
    pub deletions: Vec<DeletionMarker>,
}

impl LineDiff {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.deletions.is_empty()
    }
}

pub(crate) fn changed_lines(
    saved: &str,
    current: &str,
    origins: Option<&[Option<NonZeroU32>]>,
) -> LineDiff {
    if saved.len().max(current.len()) > LIVE_DIFF_BYTES || saved == current {
        return LineDiff::default();
    }
    // Keep LF in each token so a missing final newline is visible, without treating the
    // editor's synthetic empty row after a final LF as an added line.
    let lines = |text| str::split_inclusive(text, '\n').take(LIVE_DIFF_LINES + 1);
    let has_trailing_row = current.is_empty() || current.ends_with('\n');
    let saved: Vec<_> = lines(saved).collect();
    let current: Vec<_> = lines(current).collect();
    if saved.len().max(current.len()) > LIVE_DIFF_LINES {
        return LineDiff::default();
    }

    let buffer_rows = current.len() + usize::from(has_trailing_row);
    let deadline = Instant::now() + LIVE_DIFF_TIMEOUT;
    let mut changes = LineDiff::default();
    let mut next_saved = 0;
    let mut next_current = 0;
    // Keep surviving rows paired with their saved counterparts, even if they were edited
    // or duplicate another row. Use content matching only between these anchors.
    let anchors = origins
        .filter(|origins| origins.len() == buffer_rows)
        .unwrap_or_default()
        .iter()
        .take(current.len())
        .enumerate()
        .filter_map(|(row, origin)| Some(((*origin)?.get() as usize - 1, row)))
        .filter(|&(origin, _)| origin < saved.len());
    for (old, new) in anchors.chain([(saved.len(), current.len())]) {
        diff_gap(
            &saved[next_saved..old],
            &current[next_current..new],
            next_current,
            buffer_rows,
            deadline,
            &mut changes,
        );
        if Instant::now() >= deadline {
            // Similar can return a coarse approximation on timeout.
            return LineDiff::default();
        }
        if new < current.len() {
            if saved[old] != current[new] {
                changes.mark_rows(new..new + 1, LineChange::Modified);
            }
            next_saved = old + 1;
            next_current = new + 1;
        }
    }
    changes
}

fn diff_gap(
    saved: &[&str],
    current: &[&str],
    offset: usize,
    buffer_rows: usize,
    deadline: Instant,
    changes: &mut LineDiff,
) {
    if saved.is_empty() {
        changes.mark_rows(offset..offset + current.len(), LineChange::Added);
    } else if current.is_empty() {
        changes.mark_deletion(offset, buffer_rows);
    } else {
        for op in capture_diff_slices_deadline(Algorithm::Myers, saved, current, Some(deadline)) {
            let (tag, old, new) = op.as_tag_tuple();
            let start = offset + new.start;
            let end = offset + new.end;
            match tag {
                DiffTag::Delete => changes.mark_deletion(start, buffer_rows),
                DiffTag::Insert => changes.mark_rows(start..end, LineChange::Added),
                DiffTag::Replace => {
                    let split = start + old.len().min(new.len());
                    changes.mark_rows(start..split, LineChange::Modified);
                    changes.mark_rows(split..end, LineChange::Added);
                    if old.len() > new.len() {
                        changes.mark_deletion(end, buffer_rows);
                    }
                }
                DiffTag::Equal => {}
            }
        }
    }
}

impl LineDiff {
    fn mark_rows(&mut self, range: Range<usize>, change: LineChange) {
        if range.is_empty() {
            return;
        }
        if let Some((previous, previous_change)) = self.rows.last_mut()
            && *previous_change == change
            && previous.end == range.start
        {
            previous.end = range.end;
        } else {
            self.rows.push((range, change));
        }
    }

    fn mark_deletion(&mut self, boundary: usize, buffer_rows: usize) {
        let marker = if boundary < buffer_rows {
            DeletionMarker::Before(boundary)
        } else {
            DeletionMarker::After(buffer_rows - 1)
        };
        if self.deletions.last() != Some(&marker) {
            self.deletions.push(marker);
        }
    }
}

/// Unified diff from `left` to `right`, or `None` when the texts are identical.
/// Both texts use `\n` line endings (decoding normalizes them).
///
/// The patch carries every line of both texts as context: the viewer can only reveal
/// lines present in the patch, and it folds unchanged runs itself.
pub fn unified_patch(
    left_name: &str,
    left_text: &str,
    right_name: &str,
    right_text: &str,
) -> Option<String> {
    if left_text == right_text {
        return None;
    }
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Myers)
        .timeout(DIFF_TIMEOUT)
        .diff_lines(left_text, right_text);
    let whole = left_text.lines().count().max(right_text.lines().count()) + 1;
    let patch = diff
        .unified_diff()
        .context_radius(whole)
        .missing_newline_hint(false)
        .header(left_name, right_name)
        .to_string();
    Some(patch)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use gpui_kit::component::diff::DiffFile;

    use super::{
        DeletionMarker, LIVE_DIFF_BYTES, LIVE_DIFF_LINES, LineChange, changed_lines, unified_patch,
    };

    #[core::prelude::v1::test]
    fn gutter_marks_current_rows_alongside_deletions() {
        use LineChange::{Added, Modified};
        let changes = changed_lines(
            "first\nold\nanchor\nremove\nlast\n",
            "first\nновая\nextra\nanchor\nlast\n",
            None,
        );
        assert_eq!(changes.rows, vec![(1..2, Modified), (2..3, Added)]);
        assert_eq!(changes.deletions, vec![DeletionMarker::Before(4)]);
        assert_eq!(changed_lines("", "\n", None).rows, vec![(0..1, Added)]);
        assert_eq!(
            changed_lines("last\n", "last", None).rows,
            vec![(0..1, Modified)]
        );
    }

    #[core::prelude::v1::test]
    fn gutter_anchors_deletions_at_document_edges_and_after_shorter_replacements() {
        use DeletionMarker::{After, Before};
        for (saved, current, expected) in [
            ("one\ntwo\nlast\n", "last\n", Before(0)),
            ("first\nlast\n", "first\n", Before(1)),
            ("first\nlast\n", "first", After(0)),
            ("one\ntwo\n", "", Before(0)),
            ("alpha\nbeta\nlast\n", "changed\nlast\n", Before(1)),
        ] {
            assert_eq!(
                changed_lines(saved, current, None).deletions,
                vec![expected]
            );
        }
        assert!(
            changed_lines("saved\n", "changed\n", None)
                .deletions
                .is_empty()
        );
    }

    #[core::prelude::v1::test]
    fn gutter_uses_edit_positions_even_when_neighboring_rows_change() {
        use LineChange::{Added, Modified};
        let origins = [1, 0, 2, 3].map(NonZeroU32::new);
        assert_eq!(
            changed_lines("left\nright\n", "LEFT\ninserted\nRIGHT\n", Some(&origins)).rows,
            vec![(0..1, Modified), (1..2, Added), (2..3, Modified)],
        );
        // The text alone cannot tell which of the repeated lines was removed.
        let origins = [2, 3, 4].map(NonZeroU32::new);
        let before = changed_lines("same\nsame\nend\n", "same\nend\n", Some(&origins));
        let after = changed_lines("same\nsame\nend\n", "edited\nend\n", Some(&origins));
        assert_eq!(before.deletions, vec![DeletionMarker::Before(0)]);
        assert_eq!(after.deletions, before.deletions);
        assert_eq!(after.rows, vec![(0..1, Modified)]);
    }

    #[core::prelude::v1::test]
    fn gutter_diff_caps_both_bytes_and_rows() {
        assert!(changed_lines("x", &"x".repeat(LIVE_DIFF_BYTES + 1), None).is_empty());
        assert!(changed_lines(&"\n".repeat(LIVE_DIFF_LINES + 1), "x", None).is_empty());
    }

    #[core::prelude::v1::test]
    fn identical_texts_have_no_patch() {
        assert!(unified_patch("a.txt", "x\ny\n", "b.txt", "x\ny\n").is_none());
    }

    #[core::prelude::v1::test]
    fn patch_is_accepted_by_the_diff_parser() {
        let patch = unified_patch(
            "a.txt",
            "one\ntwo\nthree\n",
            "b.txt",
            "one\n2\nthree\nfour\n",
        )
        .expect("texts differ");
        let files = DiffFile::parse(&patch).expect("valid patch");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions(), 2);
        assert_eq!(files[0].deletions(), 1);
    }

    #[core::prelude::v1::test]
    fn patch_keeps_every_unchanged_line() {
        let left: String = (1..=50).map(|n| format!("line {n}\n")).collect();
        let right = left.replace("line 25\n", "changed\n");
        let patch = unified_patch("a.txt", &left, "b.txt", &right).expect("texts differ");
        assert!(patch.contains(" line 1\n") && patch.contains(" line 50\n"));
        assert_eq!(patch.matches("@@ ").count(), 1);
    }

    #[core::prelude::v1::test]
    fn handles_names_with_spaces_and_missing_final_newline() {
        let patch =
            unified_patch("Untitled 1", "a\nb", "my file.rs", "a\nc").expect("texts differ");
        let files = DiffFile::parse(&patch).expect("valid patch");
        assert_eq!(files[0].additions(), 1);
        assert_eq!(files[0].deletions(), 1);
    }

    #[core::prelude::v1::test]
    fn handles_an_empty_side() {
        let patch = unified_patch("a.txt", "", "b.txt", "x\ny\n").expect("texts differ");
        let files = DiffFile::parse(&patch).expect("valid patch");
        assert_eq!(files[0].additions(), 2);
        let patch = unified_patch("a.txt", "x\ny\n", "b.txt", "").expect("texts differ");
        let files = DiffFile::parse(&patch).expect("valid patch");
        assert_eq!(files[0].deletions(), 2);
    }
}
