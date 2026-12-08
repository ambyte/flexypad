//! Outdent that also removes indentation narrower than one tab stop. Pure functions, no UI.

use std::ops::Range;

use crate::comment::{Change, Edit, apply, line_end, line_start};

/// Width of one indentation level, in spaces.
pub const TAB_SIZE: usize = 4;

/// Remove one level of indentation from the lines touched by `selection` (byte offsets into
/// `text`): up to `TAB_SIZE` leading spaces or one tab.
///
/// `None` when the editor's own outdent gives the same result, that is every indented line starts
/// with `TAB_SIZE` spaces: it also handles additional cursors, which are not visible from here.
pub fn outdent(text: &str, selection: Range<usize>) -> Option<Edit> {
    let selection = selection.start.min(text.len())..selection.end.min(text.len());
    if !text.is_char_boundary(selection.start) || !text.is_char_boundary(selection.end) {
        return None;
    }
    let start = line_start(text, selection.start);
    let end = line_end(text, selection.end);
    let full = " ".repeat(TAB_SIZE);

    let mut changes = Vec::new();
    let mut partial = false;
    let mut position = start;
    for line in text[start..end].split('\n') {
        let removed = removable_indent(line);
        if removed > 0 {
            partial |= !line.starts_with(&full);
            changes.push(Change {
                position,
                removed,
                inserted: String::new(),
            });
        }
        position += line.len() + 1;
    }
    partial.then(|| apply(text, &changes, &selection))
}

/// Length in bytes of the leading whitespace up to the first tab stop.
fn removable_indent(line: &str) -> usize {
    let mut column = 0;
    for (index, ch) in line.char_indices() {
        match ch {
            ' ' => column += 1,
            '\t' => return index + 1,
            _ => return index,
        }
        if column == TAB_SIZE {
            return index + 1;
        }
    }
    line.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, selection: Range<usize>) -> Option<(String, Range<usize>)> {
        let edit = outdent(text, selection)?;
        let mut result = text.to_string();
        result.replace_range(edit.range, &edit.text);
        Some((result, edit.selection))
    }

    #[test]
    fn short_indent_is_removed_to_the_edge() {
        assert_eq!(run("  abc", 4..4), Some(("abc".into(), 2..2)));
        assert_eq!(run(" abc", 0..0), Some(("abc".into(), 0..0)));
    }

    #[test]
    fn tabs_and_mixed_indent_lose_one_level() {
        assert_eq!(run("\t\tabc", 2..2), Some(("\tabc".into(), 1..1)));
        assert_eq!(run("  \tabc", 3..3), Some(("abc".into(), 0..0)));
    }

    #[test]
    fn full_indent_is_left_to_the_editor() {
        assert_eq!(run("    abc\n        def", 0..12), None);
        assert_eq!(run("abc", 1..1), None);
        assert_eq!(run("", 0..0), None);
    }

    #[test]
    fn every_selected_line_is_outdented() {
        assert_eq!(
            run("      a\n  b\nc\n    d", 0..19),
            Some(("  a\nb\nc\nd".into(), 0..9))
        );
    }

    #[test]
    fn caret_inside_the_indent_stays_on_its_line() {
        assert_eq!(run("x\n   y", 3..3), Some(("x\ny".into(), 2..2)));
    }
}
