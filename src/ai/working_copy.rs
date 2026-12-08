//! The agent's copy of the file and the operations its tools perform on it. Pure logic: the
//! editor is untouched until the user accepts the diff.
//!
//! Lines are numbered from 1. The text uses `\n` line endings (decoding normalizes them); the
//! document's own line ending is applied when it is saved.

use regex::RegexBuilder;

/// A single read returns at most this many lines...
pub const MAX_READ_LINES: usize = 2000;
/// ...or this many bytes, whichever comes first.
pub const MAX_READ_BYTES: usize = 100_000;
/// Search results beyond this are summarized by their count.
pub const MAX_MATCHES: usize = 200;
/// A matched line is cut to this many characters around nothing in particular.
const MAX_MATCH_LINE: usize = 300;

pub struct WorkingCopy {
    text: String,
    edited: bool,
}

impl WorkingCopy {
    pub fn new(text: String) -> Self {
        Self {
            text,
            edited: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether any edit tool ran; an edit that restores the text still counts.
    pub fn edited(&self) -> bool {
        self.edited
    }

    pub fn line_count(&self) -> usize {
        line_count(&self.text)
    }

    /// Lines `start..=end` with their numbers, cut to the read limits.
    pub fn read(&self, start: Option<usize>, end: Option<usize>) -> Result<String, String> {
        read_lines(&self.text, start, end)
    }

    pub fn search(&self, pattern: &str, regex: bool, ignore_case: bool) -> Result<String, String> {
        search(&self.text, pattern, regex, ignore_case)
    }

    /// Replace `old` with `new`; returns how many places changed.
    pub fn replace(&mut self, old: &str, new: &str, all: bool) -> Result<usize, String> {
        let (text, count) = replace(&self.text, old, new, all)?;
        self.set(text);
        Ok(count)
    }

    pub fn insert(&mut self, line: usize, content: &str) -> Result<(), String> {
        let text = insert_lines(&self.text, line, content)?;
        self.set(text);
        Ok(())
    }

    pub fn delete(&mut self, start: usize, end: usize) -> Result<usize, String> {
        let (text, removed) = delete_lines(&self.text, start, end)?;
        self.set(text);
        Ok(removed)
    }

    pub fn write(&mut self, content: &str) {
        self.set(content.replace("\r\n", "\n"));
    }

    fn set(&mut self, text: String) {
        self.text = text;
        self.edited = true;
    }
}

/// Lines in `text`; a final newline does not start another line, an empty text has none.
pub fn line_count(text: &str) -> usize {
    text.lines().count()
}

/// Byte ranges of each line without its `\n`.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(index, _)| index + 1))
        .filter(|&start| start < text.len() || start == 0)
        .collect()
}

pub fn read_lines(text: &str, start: Option<usize>, end: Option<usize>) -> Result<String, String> {
    let total = line_count(text);
    if total == 0 {
        return Ok("The file is empty.".to_string());
    }
    let start = start.unwrap_or(1).max(1);
    if start > total {
        return Err(format!(
            "Line {start} is past the end: the file has {total} lines."
        ));
    }
    let end = end.unwrap_or(total).clamp(start, total);
    let mut output = String::new();
    let mut last = start - 1;
    for (number, line) in text
        .lines()
        .enumerate()
        .skip(start - 1)
        .take(end - start + 1)
    {
        let number = number + 1;
        if number - start >= MAX_READ_LINES || output.len() + line.len() > MAX_READ_BYTES {
            break;
        }
        output.push_str(&format!("{number:>6}| {line}\n"));
        last = number;
    }
    if last == start - 1 {
        // A single line longer than the byte limit.
        let line = text.lines().nth(start - 1).unwrap_or_default();
        let cut = line.floor_char_boundary(MAX_READ_BYTES);
        output.push_str(&format!("{start:>6}| {}…\n", &line[..cut]));
        last = start;
    }
    let mut header = format!("Lines {start}-{last} of {total}.");
    if last < end {
        header.push_str(&format!(" Read from line {} for more.", last + 1));
    }
    Ok(format!("{header}\n{output}"))
}

pub fn search(text: &str, pattern: &str, regex: bool, ignore_case: bool) -> Result<String, String> {
    if pattern.is_empty() {
        return Err("The pattern is empty.".to_string());
    }
    let source = if regex {
        pattern.to_string()
    } else {
        regex::escape(pattern)
    };
    let matcher = RegexBuilder::new(&source)
        .case_insensitive(ignore_case)
        .build()
        .map_err(|error| format!("Invalid regular expression: {error}"))?;
    let mut output = String::new();
    let mut found = 0;
    for (number, line) in text.lines().enumerate() {
        if !matcher.is_match(line) {
            continue;
        }
        found += 1;
        if found <= MAX_MATCHES {
            let cut = line.floor_char_boundary(MAX_MATCH_LINE);
            let ellipsis = if cut < line.len() { "…" } else { "" };
            output.push_str(&format!("{:>6}| {}{ellipsis}\n", number + 1, &line[..cut]));
        }
    }
    Ok(match found {
        0 => "No matches.".to_string(),
        n if n > MAX_MATCHES => {
            format!("{n} matching lines, the first {MAX_MATCHES}:\n{output}")
        }
        n => format!("{n} matching lines:\n{output}"),
    })
}

pub fn replace(text: &str, old: &str, new: &str, all: bool) -> Result<(String, usize), String> {
    if old.is_empty() {
        return Err("old_text is empty; use insert_lines or write_file to add text.".to_string());
    }
    let (old, new) = (old.replace("\r\n", "\n"), new.replace("\r\n", "\n"));
    let count = text.matches(old.as_str()).count();
    match count {
        0 => Err(
            "old_text was not found. Read the file again and copy the text exactly, \
             including whitespace and indentation."
                .to_string(),
        ),
        n if n > 1 && !all => Err(format!(
            "old_text occurs {n} times. Include more surrounding lines to make it unique, \
             or set replace_all to change every occurrence."
        )),
        n => Ok((text.replace(old.as_str(), &new), n)),
    }
}

/// Insert `content` before line `line`; `line_count + 1` appends.
pub fn insert_lines(text: &str, line: usize, content: &str) -> Result<String, String> {
    let total = line_count(text);
    if line == 0 || line > total + 1 {
        return Err(format!(
            "Line must be between 1 and {} (the file has {total} lines).",
            total + 1
        ));
    }
    let mut content = content.replace("\r\n", "\n");
    if !content.ends_with('\n') {
        content.push('\n');
    }
    let starts = line_starts(text);
    let mut result = String::with_capacity(text.len() + content.len() + 1);
    if line <= total {
        let at = starts[line - 1];
        result.push_str(&text[..at]);
        result.push_str(&content);
        result.push_str(&text[at..]);
    } else {
        result.push_str(text);
        if !text.is_empty() && !text.ends_with('\n') {
            result.push('\n');
        }
        result.push_str(&content);
    }
    Ok(result)
}

/// Remove lines `start..=end`; returns the text and how many lines went.
pub fn delete_lines(text: &str, start: usize, end: usize) -> Result<(String, usize), String> {
    let total = line_count(text);
    if start == 0 || start > end || end > total {
        return Err(format!(
            "Invalid range {start}-{end}: the file has {total} lines."
        ));
    }
    let starts = line_starts(text);
    let from = starts[start - 1];
    let to = starts.get(end).copied().unwrap_or(text.len());
    let mut result = String::with_capacity(text.len());
    result.push_str(&text[..from]);
    result.push_str(&text[to..]);
    Ok((result, end - start + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "one\ntwo\nthree\n";

    #[core::prelude::v1::test]
    fn truncation_preserves_utf8_and_existing_byte_limits() {
        let line = format!("{}猫tail", "a".repeat(MAX_READ_BYTES - 1));
        let read = read_lines(&line, None, None).unwrap();
        assert_eq!(
            read,
            format!(
                "Lines 1-1 of 1.\n     1| {}…\n",
                "a".repeat(MAX_READ_BYTES - 1)
            )
        );
        let line = format!("{}猫tail", "a".repeat(MAX_MATCH_LINE - 1));
        assert_eq!(
            search(&line, "tail", false, false).unwrap(),
            format!(
                "1 matching lines:\n     1| {}…\n",
                "a".repeat(MAX_MATCH_LINE - 1)
            )
        );
    }

    #[core::prelude::v1::test]
    fn failed_edits_leave_the_copy_unchanged() {
        let mut copy = WorkingCopy::new(TEXT.into());
        assert!(copy.replace("missing", "new", false).is_err());
        assert!(copy.insert(0, "new").is_err());
        assert!(copy.delete(2, 1).is_err());
        assert_eq!(copy.text(), TEXT);
        assert!(!copy.edited());
    }

    #[core::prelude::v1::test]
    fn reads_numbered_ranges() {
        let all = read_lines(TEXT, None, None).unwrap();
        assert!(all.starts_with("Lines 1-3 of 3."));
        assert!(all.contains("     2| two\n"));
        let middle = read_lines(TEXT, Some(2), Some(2)).unwrap();
        assert!(middle.contains("two") && !middle.contains("one"));
        assert!(read_lines(TEXT, Some(9), None).is_err());
        assert_eq!(read_lines("", None, None).unwrap(), "The file is empty.");
    }

    #[core::prelude::v1::test]
    fn long_reads_point_to_the_rest() {
        let text: String = (1..=MAX_READ_LINES + 10)
            .map(|n| format!("{n}\n"))
            .collect();
        let read = read_lines(&text, None, None).unwrap();
        assert!(read.contains(&format!("Read from line {} for more.", MAX_READ_LINES + 1)));
    }

    #[core::prelude::v1::test]
    fn searches_plain_and_regex() {
        assert!(
            search(TEXT, "t", false, false)
                .unwrap()
                .starts_with("2 matching")
        );
        assert!(
            search(TEXT, "^T", true, true)
                .unwrap()
                .contains("     2| two")
        );
        assert_eq!(search(TEXT, "four", false, false).unwrap(), "No matches.");
        assert!(search(TEXT, "(", true, false).is_err());
        assert!(search(TEXT, "(", false, false).unwrap().starts_with("No"));
    }

    #[core::prelude::v1::test]
    fn replace_requires_a_unique_match() {
        assert_eq!(
            replace(TEXT, "two", "2", false).unwrap(),
            ("one\n2\nthree\n".to_string(), 1)
        );
        assert!(replace("a a", "a", "b", false).is_err());
        assert_eq!(replace("a a", "a", "b", true).unwrap().1, 2);
        assert!(replace(TEXT, "four", "4", false).is_err());
        assert!(replace(TEXT, "", "x", false).is_err());
        assert_eq!(
            replace(TEXT, "one\r\ntwo", "x", false).unwrap().0,
            "x\nthree\n"
        );
    }

    #[core::prelude::v1::test]
    fn inserts_before_a_line_or_at_the_end() {
        assert_eq!(
            insert_lines(TEXT, 1, "zero").unwrap(),
            "zero\none\ntwo\nthree\n"
        );
        assert_eq!(
            insert_lines(TEXT, 4, "four").unwrap(),
            "one\ntwo\nthree\nfour\n"
        );
        assert_eq!(insert_lines("a", 2, "b").unwrap(), "a\nb\n");
        assert_eq!(insert_lines("", 1, "a").unwrap(), "a\n");
        assert!(insert_lines(TEXT, 6, "x").is_err());
        assert!(insert_lines(TEXT, 0, "x").is_err());
    }

    #[core::prelude::v1::test]
    fn deletes_line_ranges() {
        assert_eq!(
            delete_lines(TEXT, 2, 2).unwrap(),
            ("one\nthree\n".to_string(), 1)
        );
        assert_eq!(delete_lines(TEXT, 2, 3).unwrap().0, "one\n");
        assert_eq!(delete_lines("a\nb", 2, 2).unwrap().0, "a\n");
        assert!(delete_lines(TEXT, 3, 4).is_err());
        assert!(delete_lines(TEXT, 2, 1).is_err());
    }

    #[core::prelude::v1::test]
    fn copy_tracks_edits() {
        let mut copy = WorkingCopy::new(TEXT.to_string());
        assert!(!copy.edited());
        copy.replace("two", "2", false).unwrap();
        assert!(copy.edited());
        copy.write("x\r\ny");
        assert_eq!(copy.text(), "x\ny");
    }
}
