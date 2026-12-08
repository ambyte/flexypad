//! Pure helpers for "smart highlighting": find the word under the caret (or the selected
//! text) and every other occurrence of it. Used to paint marks in the editor and on its
//! overview ruler.

use std::ops::Range;

/// Documents larger than this are not scanned for repeated words.
pub const MAX_SCAN_BYTES: usize = 4 * 1024 * 1024;
/// Upper bound of marks per kind; keeps decoration sets small on huge repetitive files.
pub const MAX_MARKS: usize = 5_000;
const MAX_TARGET_CHARS: usize = 100;

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The text to look for: a short single-run selection, or the word at the caret.
pub fn target_range(text: &str, selection: Range<usize>) -> Option<Range<usize>> {
    if selection.start > selection.end
        || selection.end > text.len()
        || !text.is_char_boundary(selection.start)
        || !text.is_char_boundary(selection.end)
    {
        return None;
    }

    if !selection.is_empty() {
        let selected = &text[selection.clone()];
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
    let whole_word = needle.chars().all(is_word_char);
    let mut found = Vec::new();
    for (start, _) in text.match_indices(needle) {
        let end = start + needle.len();
        if whole_word {
            let before = text[..start].chars().next_back().is_some_and(is_word_char);
            let after = text[end..].chars().next().is_some_and(is_word_char);
            if before || after {
                continue;
            }
        }
        found.push(start..end);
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
