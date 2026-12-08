//! Unicode-aware document search. All offsets are UTF-8 bytes; no folded text mirror is kept.

use regex::{Regex, RegexBuilder};
use std::ops::Range;

pub const MAX_MATCHES: usize = 100_000;
const MAX_OUTPUT: usize = 512 * 1024 * 1024;

#[derive(Clone, Copy, Default)]
pub struct Options {
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
}

pub struct Matches {
    pub ranges: Vec<Range<usize>>,
    pub limited: bool,
}

impl Options {
    pub fn compile(self, query: &str) -> Result<Regex, regex::Error> {
        let source = if self.regex {
            query.to_owned()
        } else {
            regex::escape(query)
        };
        let source = if self.whole_word {
            // Unicode word boundaries include letters, combining marks, digits and underscore.
            format!(r"\b(?:{source})\b")
        } else {
            source
        };
        RegexBuilder::new(&source)
            .case_insensitive(!self.match_case)
            .build()
    }
}

pub fn find(text: &str, query: &str, options: Options) -> Result<Matches, regex::Error> {
    if query.is_empty() {
        return Ok(Matches {
            ranges: Vec::new(),
            limited: false,
        });
    }
    let matcher = options.compile(query)?;
    let mut ranges: Vec<_> = matcher
        .find_iter(text)
        .take(MAX_MATCHES + 1)
        .map(|m| m.range())
        .collect();
    let limited = ranges.len() > MAX_MATCHES;
    ranges.truncate(MAX_MATCHES);
    Ok(Matches { ranges, limited })
}

/// Build a single undoable replacement on a worker. `None` replaces all matches.
/// Empty regex matches advance by a Unicode character via the regex iterator.
pub fn replace(
    text: &str,
    query: &str,
    options: Options,
    replacement: &str,
    only: Option<Range<usize>>,
) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    let matcher = options.compile(query).ok()?;
    let mut output = String::new();
    let mut previous = 0;
    let mut count = 0;
    for captures in matcher.captures_iter(text) {
        let matched = captures.get(0)?;
        if only.as_ref().is_some_and(|range| *range != matched.range()) {
            continue;
        }
        count += 1;
        if count > MAX_MATCHES {
            return None;
        }
        output.push_str(&text[previous..matched.start()]);
        if options.regex {
            captures.expand(replacement, &mut output);
        } else {
            output.push_str(replacement);
        }
        if output.len() > MAX_OUTPUT {
            return None;
        }
        previous = matched.end();
        if only.is_some() {
            break;
        }
    }
    if count == 0 || output.len().checked_add(text.len() - previous)? > MAX_OUTPUT {
        return None;
    }
    output.push_str(&text[previous..]);
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_case_and_byte_offsets() {
        let text = "😀 Привет ПРИВЕТ привет Ёж ёж Σ σ ς";
        let found = find(text, "привет", Options::default()).unwrap();
        assert_eq!(found.ranges.len(), 3);
        for range in found.ranges {
            assert_eq!(text[range].to_lowercase(), "привет");
        }
        assert_eq!(
            find(
                text,
                "привет",
                Options {
                    match_case: true,
                    ..Options::default()
                }
            )
            .unwrap()
            .ranges
            .len(),
            1
        );
        assert_eq!(
            find(text, "ёж", Options::default()).unwrap().ranges.len(),
            2
        );
        assert_eq!(find(text, "σ", Options::default()).unwrap().ranges.len(), 3);
    }

    #[test]
    fn whole_words_use_unicode_boundaries() {
        let text = "кот котик скот кот_1 кот2 (КОТ) кот\u{301}";
        let matches = find(
            text,
            "кот",
            Options {
                whole_word: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(
            matches
                .ranges
                .iter()
                .map(|r| &text[r.clone()])
                .collect::<Vec<_>>(),
            ["кот", "КОТ"]
        );
    }

    #[test]
    fn literal_and_regex_replacements() {
        let options = Options::default();
        assert_eq!(
            replace("Кот кот", "кот", options, "$1", None).unwrap(),
            "$1 $1"
        );
        let options = Options {
            regex: true,
            ..options
        };
        assert_eq!(
            replace("Кот 12 кот 34", r"(кот) (\d+)", options, "${2}:$1", None).unwrap(),
            "12:Кот 34:кот"
        );
        assert!(find("text", "[", options).is_err());
        assert!(find("text", "", options).unwrap().ranges.is_empty());
    }

    #[test]
    fn zero_width_and_single_replacement() {
        let options = Options {
            regex: true,
            ..Options::default()
        };
        assert_eq!(
            replace("ёж\nкот", "(?m)^", options, ">", None).unwrap(),
            ">ёж\n>кот"
        );
        assert_eq!(
            replace("кот кот", "кот", options, "пёс", Some(7..13)).unwrap(),
            "кот пёс"
        );
        let ranges = find("😀я", "(?:)", options).unwrap().ranges;
        assert_eq!(ranges, [0..0, 4..4, 6..6]);
    }

    #[test]
    fn result_limit_never_partially_replaces_all() {
        let text = "я".repeat(MAX_MATCHES + 1);
        assert!(find(&text, "я", Options::default()).unwrap().limited);
        assert!(replace(&text, "я", Options::default(), "a", None).is_none());
    }
}
