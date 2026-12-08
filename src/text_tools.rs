//! UI-independent transformations of editor text, whose line endings are already LF.

use std::{cmp::Ordering, collections::HashSet};

use heck::{
    ToKebabCase, ToLowerCamelCase, ToShoutySnakeCase, ToSnakeCase, ToTitleCase, ToUpperCamelCase,
};
use rand::seq::SliceRandom;

/// A text operation that can also be deserialized as an action parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum Transform {
    SortAsc,
    SortDesc,
    SortIgnoreCaseAsc,
    SortIgnoreCaseDesc,
    SortNaturalAsc,
    SortNaturalDesc,
    Deduplicate,
    RemoveEmpty,
    TrimEnd,
    Join,
    Reverse,
    Shuffle,
    TabsToSpaces,
    SpacesToTabs,
    Upper,
    Lower,
    Title,
    Invert,
    Camel,
    Snake,
    Kebab,
    Pascal,
    Constant,
}

/// Line operations in menu order, paired with localization keys.
pub const LINE_TRANSFORMS: &[(Transform, &str)] = &[
    (Transform::SortAsc, "tools.sort_asc"),
    (Transform::SortDesc, "tools.sort_desc"),
    (Transform::SortIgnoreCaseAsc, "tools.sort_ci_asc"),
    (Transform::SortIgnoreCaseDesc, "tools.sort_ci_desc"),
    (Transform::SortNaturalAsc, "tools.sort_natural_asc"),
    (Transform::SortNaturalDesc, "tools.sort_natural_desc"),
    (Transform::Deduplicate, "tools.deduplicate"),
    (Transform::RemoveEmpty, "tools.remove_empty"),
    (Transform::TrimEnd, "tools.trim_end"),
    (Transform::Join, "tools.join"),
    (Transform::Reverse, "tools.reverse"),
    (Transform::Shuffle, "tools.shuffle"),
    (Transform::TabsToSpaces, "tools.tabs_to_spaces"),
    (Transform::SpacesToTabs, "tools.spaces_to_tabs"),
];

/// Case operations in menu order, paired with localization keys.
pub const CASE_TRANSFORMS: &[(Transform, &str)] = &[
    (Transform::Upper, "tools.upper"),
    (Transform::Lower, "tools.lower"),
    (Transform::Title, "tools.title"),
    (Transform::Invert, "tools.invert"),
    (Transform::Camel, "tools.camel"),
    (Transform::Snake, "tools.snake"),
    (Transform::Kebab, "tools.kebab"),
    (Transform::Pascal, "tools.pascal"),
    (Transform::Constant, "tools.constant"),
];

/// Transform text without accessing documents, UI state, or the filesystem.
///
/// Line operations exclude the terminal LF from their list of logical lines,
/// then restore it if any lines remain. Removing every line returns empty text.
/// If an unterminated list is reordered to end in a real empty line, its final
/// separator is necessarily LF; that is line content, not an added terminator.
/// Deduplication keeps the first occurrence and compares exact, untrimmed text.
/// Join trims line boundaries, skips whitespace-only lines, and uses one space.
/// Naming and title conversions operate independently on each line.
///
/// Tab stops use a zero-based `start_column` on the first line, then column zero
/// after each LF. A zero tab size is treated as one. Columns count Unicode scalar
/// values, not UTF-8 bytes or rendered glyph widths. Spaces-to-tabs only changes
/// the leading ASCII space/tab prefix of each supplied line (including the first
/// selected fragment); spaces inside code or strings are deliberately untouched.
pub fn transform(text: &str, operation: Transform, tab_size: usize, start_column: usize) -> String {
    match operation {
        Transform::Upper => text.to_uppercase(),
        Transform::Lower => text.to_lowercase(),
        Transform::Invert => invert_case(text),
        Transform::Title
        | Transform::Camel
        | Transform::Snake
        | Transform::Kebab
        | Transform::Pascal
        | Transform::Constant => convert_case(text, operation),
        Transform::TabsToSpaces | Transform::SpacesToTabs => {
            convert_tabs(text, tab_size.max(1), start_column, operation)
        }
        _ => transform_lines(text, operation),
    }
}

fn invert_case(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_uppercase() {
            result.extend(ch.to_lowercase());
        } else if ch.is_lowercase() {
            result.extend(ch.to_uppercase());
        } else {
            result.push(ch);
        }
    }
    result
}

fn convert_case(text: &str, operation: Transform) -> String {
    let mut result = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            result.push('\n');
        }
        let converted = match operation {
            Transform::Title => line.to_title_case(),
            Transform::Camel => line.to_lower_camel_case(),
            Transform::Snake => line.to_snake_case(),
            Transform::Kebab => line.to_kebab_case(),
            Transform::Pascal => line.to_upper_camel_case(),
            Transform::Constant => line.to_shouty_snake_case(),
            _ => unreachable!(),
        };
        result.push_str(&converted);
    }
    result
}

fn transform_lines(text: &str, operation: Transform) -> String {
    if text.is_empty() {
        return String::new();
    }
    let trailing_newline = text.ends_with('\n');
    // split_terminator removes only the terminator, retaining real blank lines.
    let mut lines: Vec<&str> = text.split_terminator('\n').collect();
    match operation {
        Transform::SortAsc => lines.sort(),
        Transform::SortDesc => lines.sort_by(|left, right| right.cmp(left)),
        Transform::SortIgnoreCaseAsc => lines.sort_by_cached_key(|line| line.to_lowercase()),
        Transform::SortIgnoreCaseDesc => {
            lines.sort_by_cached_key(|line| std::cmp::Reverse(line.to_lowercase()));
        }
        Transform::SortNaturalAsc => lines.sort_by(|left, right| natural_cmp(left, right)),
        Transform::SortNaturalDesc => lines.sort_by(|left, right| natural_cmp(right, left)),
        Transform::Deduplicate => {
            let mut seen = HashSet::with_capacity(lines.len());
            lines.retain(|line| seen.insert(*line));
        }
        Transform::RemoveEmpty => lines.retain(|line| !line.trim().is_empty()),
        Transform::TrimEnd => {
            for line in &mut lines {
                *line = line.trim_end();
            }
        }
        Transform::Join => {
            for line in &mut lines {
                *line = line.trim();
            }
            lines.retain(|line| !line.is_empty());
        }
        Transform::Reverse => lines.reverse(),
        Transform::Shuffle => lines.shuffle(&mut rand::rng()),
        _ => unreachable!(),
    }
    let mut result = lines.join(if operation == Transform::Join {
        " "
    } else {
        "\n"
    });
    if trailing_newline && !lines.is_empty() {
        result.push('\n');
    }
    result
}

/// Compare ASCII digit runs by numeric value without parsing or allocating.
/// Leading zeroes do not break ties; stable sorting retains their input order.
/// Other text retains ordinary case-sensitive Unicode lexicographic ordering.
fn natural_cmp(mut left: &str, mut right: &str) -> Ordering {
    while !left.is_empty() && !right.is_empty() {
        if left.as_bytes()[0].is_ascii_digit() && right.as_bytes()[0].is_ascii_digit() {
            let left_len = left.bytes().take_while(u8::is_ascii_digit).count();
            let right_len = right.bytes().take_while(u8::is_ascii_digit).count();
            let left_digits = left[..left_len].trim_start_matches('0');
            let right_digits = right[..right_len].trim_start_matches('0');
            let order = left_digits
                .len()
                .cmp(&right_digits.len())
                .then_with(|| left_digits.cmp(right_digits));
            if order != Ordering::Equal {
                return order;
            }
            left = &left[left_len..];
            right = &right[right_len..];
        } else {
            let left_ch = left.chars().next().expect("nonempty left text");
            let right_ch = right.chars().next().expect("nonempty right text");
            let order = left_ch.cmp(&right_ch);
            if order != Ordering::Equal {
                return order;
            }
            left = &left[left_ch.len_utf8()..];
            right = &right[right_ch.len_utf8()..];
        }
    }
    left.len().cmp(&right.len())
}

fn convert_tabs(text: &str, tab_size: usize, start_column: usize, operation: Transform) -> String {
    let mut result = String::with_capacity(text.len());
    // Only the column modulo the tab size is needed, avoiding column overflow.
    let mut column = start_column % tab_size;
    let mut leading = true;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\n' => {
                result.push(ch);
                column = 0;
                leading = true;
            }
            '\t' => {
                if operation == Transform::TabsToSpaces {
                    result.extend(std::iter::repeat_n(' ', tab_size - column));
                } else {
                    result.push(ch);
                }
                column = 0;
            }
            ' ' if leading && operation == Transform::SpacesToTabs => {
                let mut count = 1;
                while chars.peek() == Some(&' ') {
                    chars.next();
                    count += 1;
                }
                while count >= tab_size - column {
                    count -= tab_size - column;
                    result.push('\t');
                    column = 0;
                }
                result.extend(std::iter::repeat_n(' ', count));
                column += count;
            }
            _ => {
                result.push(ch);
                column = if column == tab_size - 1 {
                    0
                } else {
                    column + 1
                };
                if ch != ' ' {
                    leading = false;
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, operation: Transform) -> String {
        transform(text, operation, 4, 0)
    }

    #[test]
    fn catalogs_cover_every_operation_once_and_deserialize() {
        let operations: Vec<_> = LINE_TRANSFORMS.iter().chain(CASE_TRANSFORMS).collect();
        assert_eq!(LINE_TRANSFORMS.len(), 14);
        assert_eq!(CASE_TRANSFORMS.len(), 9);
        for (ix, (operation, key)) in operations.iter().enumerate() {
            assert!(key.starts_with("tools."));
            assert!(!operations[..ix].iter().any(|(other, _)| other == operation));
            let json = format!("\"{operation:?}\"");
            assert_eq!(
                serde_json::from_str::<Transform>(&json).unwrap(),
                *operation
            );
        }
    }

    #[test]
    fn empty_input_is_empty_for_every_operation() {
        for &(operation, _) in LINE_TRANSFORMS.iter().chain(CASE_TRANSFORMS) {
            assert_eq!(apply("", operation), "", "{operation:?}");
        }
    }

    #[test]
    fn sorts_and_reverse_preserve_terminal_newline_without_phantom_line() {
        for suffix in ["", "\n"] {
            let text = format!("c\na\nb{suffix}");
            for operation in [
                Transform::SortAsc,
                Transform::SortIgnoreCaseAsc,
                Transform::SortNaturalAsc,
            ] {
                assert_eq!(apply(&text, operation), format!("a\nb\nc{suffix}"));
            }
            for operation in [
                Transform::SortDesc,
                Transform::SortIgnoreCaseDesc,
                Transform::SortNaturalDesc,
            ] {
                assert_eq!(apply(&text, operation), format!("c\nb\na{suffix}"));
            }
            assert_eq!(apply(&text, Transform::Reverse), format!("b\na\nc{suffix}"));
        }
        assert_eq!(apply("b\n\na\n", Transform::SortAsc), "\na\nb\n");
        assert_eq!(apply("one", Transform::Reverse), "one");
    }

    #[test]
    fn unicode_ignore_case_sort_is_stable_in_both_directions() {
        let text = "Я\nёж\nЁЖ\nя\nÄ\nä";
        assert_eq!(
            apply(text, Transform::SortIgnoreCaseAsc),
            "Ä\nä\nЯ\nя\nёж\nЁЖ"
        );
        assert_eq!(
            apply(text, Transform::SortIgnoreCaseDesc),
            "ёж\nЁЖ\nЯ\nя\nÄ\nä"
        );
    }

    #[test]
    fn natural_sort_handles_huge_numbers_and_multiple_runs() {
        let huge = "9".repeat(200);
        let larger = format!("1{}", "0".repeat(200));
        let text = format!("f{larger}\nf10\nf{huge}\nf2b10\nf2b2\nf2");
        assert_eq!(
            apply(&text, Transform::SortNaturalAsc),
            format!("f2\nf2b2\nf2b10\nf10\nf{huge}\nf{larger}")
        );
        assert_eq!(
            apply("x002\nx2\nx02\nx0\nx000", Transform::SortNaturalAsc),
            "x0\nx000\nx002\nx2\nx02"
        );
        assert_eq!(
            apply("x002\nx2\nx02\nx0\nx000", Transform::SortNaturalDesc),
            "x002\nx2\nx02\nx0\nx000"
        );
        assert_eq!(
            apply("é10\né2\n猫3\n猫1", Transform::SortNaturalAsc),
            "é2\né10\n猫1\n猫3"
        );
    }

    #[test]
    fn natural_comparison_is_antisymmetric_and_transitive() {
        let values = [
            "", "0", "00", "2", "02", "10", "a", "a0", "a00", "a2b2", "a2b10", "é2", "猫",
        ];
        for left in values {
            for right in values {
                assert_eq!(natural_cmp(left, right), natural_cmp(right, left).reverse());
                for third in values {
                    if natural_cmp(left, right).is_le() && natural_cmp(right, third).is_le() {
                        assert!(natural_cmp(left, third).is_le());
                    }
                }
            }
        }
    }

    #[test]
    fn deduplication_keeps_first_exact_occurrences() {
        for suffix in ["", "\n"] {
            assert_eq!(
                apply(&format!("é\na\né\nA\na{suffix}"), Transform::Deduplicate),
                format!("é\na\nA{suffix}")
            );
        }
        assert_eq!(apply("\n\n", Transform::Deduplicate), "\n");
        assert_eq!(apply(" a\na\n a\n", Transform::Deduplicate), " a\na\n");
    }

    #[test]
    fn remove_empty_recognizes_unicode_whitespace() {
        assert_eq!(
            apply("\n \n\t\n\u{2003}\n a \n\n猫\n", Transform::RemoveEmpty),
            " a \n猫\n"
        );
        assert_eq!(apply("a\n \nb", Transform::RemoveEmpty), "a\nb");
        for text in ["", "\n", "\n\n", " \t\n\u{2003}", " \n\n"] {
            assert_eq!(apply(text, Transform::RemoveEmpty), "");
        }
    }

    #[test]
    fn trim_end_preserves_indentation_and_real_blank_lines() {
        assert_eq!(
            apply("  a \t\n\u{2003}\n b\u{2003}", Transform::TrimEnd),
            "  a\n\n b"
        );
        assert_eq!(apply(" a \n\n", Transform::TrimEnd), " a\n\n");
        assert_eq!(apply(" \n", Transform::TrimEnd), "\n");
    }

    #[test]
    fn join_uses_one_separator_and_preserves_terminal_lf() {
        assert_eq!(
            apply(" one \n\t two  words \n\n 猫\n", Transform::Join),
            "one two  words 猫\n"
        );
        assert_eq!(apply("one\ntwo", Transform::Join), "one two");
        for text in ["", "\n", " \n\t\n"] {
            assert_eq!(apply(text, Transform::Join), "");
        }
    }

    #[test]
    fn unicode_case_conversion_supports_expansion_and_uncased_text() {
        assert_eq!(
            apply("Straße é Я 猫\n", Transform::Upper),
            "STRASSE É Я 猫\n"
        );
        assert_eq!(apply("É Я İ 猫\n", Transform::Lower), "é я i\u{307} 猫\n");
        assert_eq!(
            apply("aB ßÉ яЯ 猫 12!\n", Transform::Invert),
            "Ab SSé Яя 猫 12!\n"
        );
    }

    #[test]
    fn naming_conversions_are_per_line_including_blank_lines() {
        for (operation, expected) in [
            (Transform::Title, "Hello World\n\nDéjà Vu\n"),
            (Transform::Camel, "helloWorld\n\ndéjàVu\n"),
            (Transform::Snake, "hello_world\n\ndéjà_vu\n"),
            (Transform::Kebab, "hello-world\n\ndéjà-vu\n"),
            (Transform::Pascal, "HelloWorld\n\nDéjàVu\n"),
            (Transform::Constant, "HELLO_WORLD\n\nDÉJÀ_VU\n"),
        ] {
            assert_eq!(apply("helloWorld\n\ndéjà vu\n", operation), expected);
            assert!(!apply("hello world", operation).ends_with('\n'));
            assert_eq!(apply("\n\n", operation), "\n\n");
        }
    }

    #[test]
    fn tabs_expand_at_stops_with_first_line_offset_and_unicode_columns() {
        assert_eq!(
            transform("\tA\tB\n\t猫\té\t", Transform::TabsToSpaces, 4, 2),
            "  A   B\n    猫   é   "
        );
        assert_eq!(
            transform("a\tb\t\n", Transform::TabsToSpaces, 4, 0),
            "a   b   \n"
        );
        assert_eq!(transform("\t", Transform::TabsToSpaces, 4, usize::MAX), " ");
        assert_eq!(transform("a\tb", Transform::TabsToSpaces, 0, 0), "a b");
    }

    #[test]
    fn spaces_only_contract_in_leading_indentation() {
        assert_eq!(
            apply(
                "      x = \"    \";  // keep    spaces\n  y\n\t    z\n",
                Transform::SpacesToTabs
            ),
            "\t  x = \"    \";  // keep    spaces\n  y\n\t\tz\n"
        );
        assert_eq!(
            transform("  x\n    y", Transform::SpacesToTabs, 4, 2),
            "\tx\n\ty"
        );
        assert_eq!(transform("   x", Transform::SpacesToTabs, 4, 2), "\t x");
        assert_eq!(
            transform(" x", Transform::SpacesToTabs, 4, usize::MAX),
            "\tx"
        );
        assert_eq!(
            transform("  x  y", Transform::SpacesToTabs, 0, 0),
            "\t\tx  y"
        );
    }

    #[test]
    fn tab_conversion_round_trip_preserves_indentation_width() {
        let text = " \t  x\n        猫\n\t y\n  ";
        for size in [1, 2, 3, 4, 8] {
            for column in [0, 1, 3, 7] {
                let expanded = transform(text, Transform::TabsToSpaces, size, column);
                let contracted = transform(&expanded, Transform::SpacesToTabs, size, column);
                assert_eq!(
                    transform(&contracted, Transform::TabsToSpaces, size, column),
                    expanded
                );
            }
        }
    }

    #[test]
    fn shuffle_preserves_line_multiset_and_terminal_newline() {
        for text in [
            "",
            "one",
            "one\n",
            "\n",
            "\n\n",
            "a\n\nb\na\n猫",
            "a\n\nb\na\n猫\n",
        ] {
            for _ in 0..16 {
                let shuffled = apply(text, Transform::Shuffle);
                let mut before: Vec<_> = text.split_terminator('\n').collect();
                // Interpret the result using the input's terminal-LF policy:
                // an unterminated list can end in a real empty logical line.
                let mut after: Vec<_> = if text.is_empty() {
                    Vec::new()
                } else if text.ends_with('\n') {
                    shuffled.strip_suffix('\n').unwrap().split('\n').collect()
                } else {
                    shuffled.split('\n').collect()
                };
                before.sort();
                after.sort();
                assert_eq!(after, before);
                // For unterminated input ending in a shuffled blank line, its
                // separator is necessarily an LF; use terminated input to check
                // the terminal marker independently of the line contents.
                if text.ends_with('\n') {
                    assert!(shuffled.ends_with('\n'));
                }
            }
        }
    }
}
