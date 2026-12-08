//! YAML re-indentation: two spaces per nesting level, one space after `-`, `?` and `:` indicators,
//! no trailing spaces. Works line by line, so comments, key order, quoting, flow collections and
//! the text of block scalars stay exactly as written.

use crate::i18n::{t, tr};

const STEP: usize = 2;

/// An indentation level: its column in the source and the column it gets in the output.
#[derive(Clone, Copy)]
struct Level {
    source: usize,
    output: usize,
}

/// Moves `column` together with `anchor`, keeping the offset between them.
fn shift(column: usize, anchor: Level) -> usize {
    (column + anchor.output).saturating_sub(anchor.source)
}

/// A quoted scalar or flow collection (`[...]`, `{...}`) left open at the end of a line.
#[derive(Default)]
struct Flow {
    quote: Option<char>,
    depth: usize,
}

impl Flow {
    fn is_open(&self) -> bool {
        self.quote.is_some() || self.depth > 0
    }

    /// Follows quotes and brackets through `text`; returns where a comment starts.
    /// Outside brackets a quote or bracket opens only at the start of a value: `it's [x]` is plain text.
    fn scan(&mut self, text: &str) -> Option<usize> {
        let mut previous: Option<char> = None;
        let mut chars = text.char_indices().peekable();
        while let Some((index, ch)) = chars.next() {
            match self.quote {
                Some('\'') => {
                    if ch == '\'' {
                        if chars.peek().is_some_and(|&(_, next)| next == '\'') {
                            chars.next();
                        } else {
                            self.quote = None;
                        }
                    }
                }
                Some(_) => match ch {
                    '\\' => {
                        chars.next();
                    }
                    '"' => self.quote = None,
                    _ => {}
                },
                None => {
                    let after_space = previous.is_none_or(char::is_whitespace);
                    let opens = if self.depth > 0 {
                        after_space
                            || previous.is_some_and(|ch| matches!(ch, '[' | '{' | ',' | ':'))
                    } else {
                        after_space && starts_value(&text[..index])
                    };
                    match ch {
                        '#' if after_space => return Some(index),
                        '"' | '\'' if opens => self.quote = Some(ch),
                        '[' | '{' if opens => self.depth += 1,
                        ']' | '}' if self.depth > 0 => self.depth -= 1,
                        _ => {}
                    }
                }
            }
            previous = Some(ch);
        }
        None
    }
}

/// Whether a value may begin after `before`: at the start, after `key:`, a tag or an anchor.
fn starts_value(before: &str) -> bool {
    match before.split_whitespace().next_back() {
        None => true,
        Some(token) => token.ends_with(':') || token.starts_with(['!', '&']),
    }
}

/// The header of a block scalar ending `value`: whether it has an explicit indentation indicator
/// (`|2`) and whether it is the value of a key (`key: |`).
fn block_header(value: &str) -> Option<(bool, bool)> {
    let mut tokens = value.split_whitespace().rev();
    let indicator = tokens.next()?;
    let modifiers = indicator.strip_prefix(['|', '>'])?;
    let explicit = modifiers.chars().any(|ch| ('1'..='9').contains(&ch));
    let valid = modifiers.len() <= 2
        && modifiers.chars().filter(|ch| ch.is_ascii_digit()).count() <= usize::from(explicit)
        && modifiers
            .chars()
            .filter(|ch| matches!(ch, '+' | '-'))
            .count()
            <= 1
        && modifiers
            .chars()
            .all(|ch| matches!(ch, '+' | '-') || ('1'..='9').contains(&ch));
    if !valid {
        return None;
    }
    for token in tokens {
        if token.ends_with(':') {
            return Some((explicit, true));
        }
        if !token.starts_with(['!', '&']) {
            return None;
        }
    }
    Some((explicit, false))
}

/// The lines of a block scalar: everything deeper than `parent` (all lines when `None`).
struct Block {
    parent: Option<Level>,
    /// With an indentation indicator the text moves with `parent`, otherwise it is re-indented
    /// one step under it from its first line.
    explicit: bool,
    first: Option<Level>,
}

impl Block {
    fn contains(&self, indent: usize, content: &str) -> bool {
        content.is_empty() || self.parent.is_none_or(|parent| indent > parent.source)
    }

    fn anchor(&self) -> Option<Level> {
        match self.parent {
            None => Some(Level {
                source: 0,
                output: 0,
            }),
            Some(parent) if self.explicit => Some(parent),
            Some(_) => self.first,
        }
    }

    /// The output column of a line; `None` for a line of spaces that is not part of the text.
    fn place(&mut self, indent: usize, content: &str) -> Option<usize> {
        if content.is_empty() {
            return self
                .anchor()
                .filter(|anchor| indent > anchor.source)
                .map(|anchor| shift(indent, anchor));
        }
        if self.first.is_none() {
            let output = match self.parent {
                Some(parent) if !self.explicit => parent.output + STEP,
                _ => shift(indent, self.anchor()?),
            };
            self.first = Some(Level {
                source: indent,
                output,
            });
        }
        self.anchor().map(|anchor| shift(indent, anchor))
    }
}

fn is_document_marker(line: &str) -> bool {
    (line.starts_with("---") || line.starts_with("..."))
        && line[3..].chars().next().is_none_or(char::is_whitespace)
}

/// Where a comment line goes: with the level it is written at, or one step under the nearest one.
fn comment_column(levels: &[Level], indent: usize) -> usize {
    match levels.iter().rev().find(|level| level.source <= indent) {
        Some(level) if level.source == indent => level.output,
        Some(level) => level.output + STEP,
        None => 0,
    }
}

fn push_line(out: &mut String, column: usize, text: &str) {
    if !text.is_empty() {
        out.extend(std::iter::repeat_n(' ', column));
        out.push_str(text);
    }
    out.push('\n');
}

pub(super) fn format(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut levels: Vec<Level> = Vec::new();
    let mut flow = Flow::default();
    // The level of the line where the open quote or flow collection started.
    let mut continued: Option<Level> = None;
    let mut block: Option<Block> = None;

    for line in text.lines() {
        let indent = line.len() - line.trim_start_matches(' ').len();
        let content = &line[indent..];
        let marker = is_document_marker(line);

        if let Some(scalar) = &mut block {
            if !marker && scalar.contains(indent, content) {
                match scalar.place(indent, content) {
                    Some(column) => {
                        out.extend(std::iter::repeat_n(' ', column));
                        out.push_str(content);
                        out.push('\n');
                    }
                    None => out.push('\n'),
                }
                continue;
            }
            block = None;
        }

        if let Some(start) = continued {
            push_line(&mut out, shift(indent, start), content.trim_end());
            flow.scan(content);
            if !flow.is_open() {
                continued = None;
            }
            continue;
        }

        if content.trim().is_empty() {
            out.push('\n');
            continue;
        }

        if marker {
            levels.clear();
            push_line(&mut out, 0, line.trim_end());
            let rest = &line[3..];
            let comment = flow.scan(rest);
            if flow.is_open() {
                continued = Some(Level {
                    source: 0,
                    output: 0,
                });
            } else if block_header(&rest[..comment.unwrap_or(rest.len())]).is_some() {
                block = Some(Block {
                    parent: None,
                    explicit: true,
                    first: None,
                });
            }
            continue;
        }

        if content.starts_with('#') {
            push_line(
                &mut out,
                comment_column(&levels, indent),
                content.trim_end(),
            );
            continue;
        }

        while levels.last().is_some_and(|level| level.source > indent) {
            levels.pop();
        }
        let level = match levels.last() {
            Some(&level) if level.source == indent => level,
            top => {
                let level = Level {
                    source: indent,
                    output: top.map_or(0, |top| top.output + STEP),
                };
                levels.push(level);
                level
            }
        };

        out.extend(std::iter::repeat_n(' ', level.output));
        let mut node = level;
        let mut indicator: Option<Level> = None;
        let mut rest = content;
        while let Some(ch @ ('-' | '?' | ':')) = rest.chars().next()
            && rest[1..].starts_with(' ')
        {
            let after = rest[1..].trim_start_matches(' ');
            if after.is_empty() {
                break;
            }
            indicator = Some(node);
            node = Level {
                source: node.source + rest.len() - after.len(),
                output: node.output + STEP,
            };
            levels.push(node);
            out.push(ch);
            out.push(' ');
            rest = after;
        }
        push_line(&mut out, 0, rest.trim_end());

        let comment = flow.scan(rest);
        if flow.is_open() {
            continued = Some(level);
        } else if let Some((explicit, keyed)) = block_header(&rest[..comment.unwrap_or(rest.len())])
        {
            let parent = if keyed {
                Some(node)
            } else {
                indicator.or_else(|| {
                    levels
                        .iter()
                        .rev()
                        .find(|level| level.source < indent)
                        .copied()
                })
            };
            block = Some(Block {
                parent,
                explicit,
                first: None,
            });
        }
    }

    if flow.quote.is_some() {
        return Err(t!(
            "format.unclosed_element",
            what = tr("format.quoted_string")
        ));
    }
    if flow.depth > 0 {
        return Err(t!(
            "format.unclosed_element",
            what = tr("format.flow_collection")
        ));
    }
    out.pop();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn nesting_is_two_spaces_and_indicators_one() {
        let source = "a:\n    b: 1\n    c:\n        - x\n        -   y: 2\n            z: 3\n        - - p\n          - q\n";
        assert_eq!(
            format(source).unwrap(),
            "a:\n  b: 1\n  c:\n    - x\n    - y: 2\n      z: 3\n    - - p\n      - q"
        );
    }

    #[test]
    fn sequences_at_the_key_column_stay_there() {
        assert_eq!(
            format("list:\n- a\n-    b: 1\n     c: 2\nnext: 3").unwrap(),
            "list:\n- a\n- b: 1\n  c: 2\nnext: 3"
        );
    }

    #[test]
    fn comments_follow_their_level_and_trailing_spaces_go() {
        assert_eq!(
            format("a:   \n   # note\n   b: \"x # y\"  # c  \n\n# end").unwrap(),
            "a:\n  # note\n  b: \"x # y\"  # c\n\n# end"
        );
    }

    #[test]
    fn block_scalar_text_is_kept() {
        let source = "a:\n    text: |\n        line 1\n          indented  \n\n        line 3\n    folded: >-\n          x\n    next: 1\n";
        assert_eq!(
            format(source).unwrap(),
            "a:\n  text: |\n    line 1\n      indented  \n\n    line 3\n  folded: >-\n    x\n  next: 1"
        );
    }

    #[test]
    fn block_scalar_in_a_sequence_and_with_an_indicator() {
        assert_eq!(
            format("list:\n-   |\n    # not a comment\n- y").unwrap(),
            "list:\n- |\n  # not a comment\n- y"
        );
        assert_eq!(
            format("a:\n    b: |2\n         x\n").unwrap(),
            "a:\n  b: |2\n       x"
        );
    }

    #[test]
    fn multi_line_flow_and_quotes_move_with_their_line() {
        let source = "a:\n    b: [1,\n          2]\n    c: 'it''s\n       ok'\n    d: it's [x\n";
        assert_eq!(
            format(source).unwrap(),
            "a:\n  b: [1,\n        2]\n  c: 'it''s\n     ok'\n  d: it's [x"
        );
    }

    #[test]
    fn documents_restart_the_levels() {
        assert_eq!(
            format("---\n  a: 1\n...\n--- |\n  raw\n     text\n").unwrap(),
            "---\na: 1\n...\n--- |\n  raw\n     text"
        );
    }

    #[test]
    fn formatting_twice_changes_nothing() {
        let source = "a:\n    - b: |\n          x\n            y\n      c: [1,\n           2]\n    # d\n    - e\n";
        let once = format(source).unwrap();
        assert_eq!(format(&once).unwrap(), once);
    }

    #[test]
    fn unclosed_quotes_and_brackets_are_errors() {
        assert!(format("a: \"x").is_err());
        assert!(format("a: [1,\n  2").is_err());
    }
}
