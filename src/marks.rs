//! Pure matching helpers for selection highlighting and the Select All Occurrences command.

use std::ops::Range;

/// Documents larger than this are not scanned for occurrences.
pub const MAX_SCAN_BYTES: usize = 4 * 1024 * 1024;
/// Upper bound of marks per kind; keeps decoration sets small on huge repetitive files.
pub const MAX_MARKS: usize = 5_000;
const MAX_TARGET_CHARS: usize = 100;

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_standalone(text: &str, range: Range<usize>) -> bool {
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

/// The text for Select All Occurrences: a short single-run selection, or the word at the caret.
pub fn target_range(text: &str, selection: Range<usize>) -> Option<Range<usize>> {
    let selected = text.get(selection.clone())?;
    if !selected.is_empty() {
        if selected.chars().count() > MAX_TARGET_CHARS || selected.chars().any(char::is_whitespace)
        {
            return None;
        }
        return Some(selection);
    }

    let caret = selection.start;
    let start = text[..caret]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word_char(*c))
        .last()
        .map_or(caret, |(index, _)| index);
    let end = text[caret..]
        .char_indices()
        .find(|(_, c)| !is_word_char(*c))
        .map_or(text.len(), |(index, _)| caret + index);
    if start == end || text[start..end].chars().count() > MAX_TARGET_CHARS {
        return None;
    }
    Some(start..end)
}

/// Every occurrence of `text[target]`; whole words only when the target is made of word
/// characters. Returns nothing unless the target repeats (a single hit is just the caret).
pub fn occurrences(text: &str, target: Range<usize>) -> Vec<Range<usize>> {
    let needle = &text[target];
    repeated_matches(text, needle, needle.chars().all(is_word_char))
}

/// Highlight literal selection matches. A short selection and its matches must be standalone.
pub fn selection_occurrences(text: &str, selection: Range<usize>) -> Vec<Range<usize>> {
    let Some(needle) = text
        .get(selection.clone())
        .filter(|needle| !needle.is_empty())
    else {
        return Vec::new();
    };
    let standalone_only = needle.chars().nth(2).is_none();
    if standalone_only && !is_standalone(text, selection) {
        return Vec::new();
    }
    repeated_matches(text, needle, standalone_only)
}

fn repeated_matches(text: &str, needle: &str, standalone_only: bool) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for (start, _) in text.match_indices(needle) {
        let range = start..start + needle.len();
        if standalone_only && !is_standalone(text, range.clone()) {
            continue;
        }
        found.push(range);
        if found.len() >= MAX_MARKS {
            break;
        }
    }
    if found.len() < 2 {
        found.clear();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlighting_requires_selection_and_matches_long_substrings() {
        let text = "foobar foo_bar foo";
        assert!(selection_occurrences(text, 1..1).is_empty());
        assert_eq!(selection_occurrences(text, 0..3), vec![0..3, 7..10, 15..18]);
        assert_eq!(selection_occurrences("a\nb a\nb", 0..3), vec![0..3, 4..7]);
    }

    #[test]
    fn short_unicode_selection_and_matches_must_be_standalone() {
        let text = "да, да вода да_";
        assert_eq!(selection_occurrences(text, 0..4), vec![0..4, 6..10]);
        assert!(selection_occurrences(text, 15..19).is_empty());
        assert_eq!(selection_occurrences("x, x xx", 0..1), vec![0..1, 3..4]);
    }

    #[test]
    fn caret_inside_word_selects_whole_word() {
        let text = "let foo = foo_bar + foo;";
        assert_eq!(target_range(text, 5..5), Some(4..7));
        assert_eq!(target_range(text, 4..4), Some(4..7));
        assert_eq!(target_range(text, 7..7), Some(4..7));
    }

    #[test]
    fn caret_between_non_word_chars_has_no_target() {
        assert_eq!(target_range("a + b", 2..2), None);
    }

    #[test]
    fn selection_with_whitespace_is_ignored() {
        assert_eq!(target_range("one two", 0..7), None);
        assert_eq!(target_range("one two", 0..3), Some(0..3));
    }

    #[test]
    fn unicode_words_work() {
        let text = "привет мир привет";
        let target = target_range(text, 2..2).unwrap();
        assert_eq!(&text[target.clone()], "привет");
        assert_eq!(occurrences(text, target).len(), 2);
    }

    #[test]
    fn whole_word_matching_skips_substrings() {
        let text = "foo foo_bar foo";
        assert_eq!(occurrences(text, 0..3), vec![0..3, 12..15]);
    }

    #[test]
    fn single_occurrence_yields_nothing() {
        assert!(occurrences("alpha beta", 0..5).is_empty());
    }

    #[test]
    fn non_word_selection_matches_substrings() {
        let text = "a->b a->c";
        assert_eq!(occurrences(text, 1..3), vec![1..3, 6..8]);
    }

    #[test]
    fn invalid_ranges_are_rejected() {
        assert_eq!(target_range("héllo", 2..2), None);
        assert_eq!(target_range("abc", 1..9), None);
    }
}
