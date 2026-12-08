//! Toggle line / block comments depending on the language. Pure functions, no UI.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    /// `// text`; with `word` the marker must be followed by whitespace (`REM`).
    Line { marker: &'static str, word: bool },
    /// `<!-- text -->`
    Block {
        open: &'static str,
        close: &'static str,
    },
}

const fn line(marker: &'static str) -> Style {
    Style::Line {
        marker,
        word: false,
    }
}

const fn block(open: &'static str, close: &'static str) -> Style {
    Style::Block { open, close }
}

/// Comment syntax by language id (see `language.rs`). Languages without comments (JSON, Diff, CSV,
/// logs) and templates mixing several syntaxes (Haml, Slim, CFML) are left out.
const STYLES: &[(Style, &[&str])] = &[
    (
        line("//"),
        &[
            "actionscript",
            "asciidoc (asciidoctor)",
            "c",
            "cmake c header",
            "cmake c++ header",
            "cpp",
            "csharp",
            "d",
            "dart",
            "f#",
            "glsl",
            "go",
            "graphviz (dot)",
            "groovy",
            "java",
            "javascript",
            "javascript (rails)",
            "jsonnet",
            "kotlin",
            "objective-c",
            "objective-c++",
            "pascal",
            "php",
            "protocol buffer",
            "qml",
            "rust",
            "sass",
            "scala",
            "solidity",
            "stylus",
            "swift",
            "systemverilog",
            "tsx",
            "typescript",
            "verilog",
            "wgsl",
            "zig",
        ],
    ),
    (
        line("#"),
        &[
            "apache conf",
            "authorized keys",
            "awk",
            "bash",
            "caddyfile",
            "cmake",
            "cmakecache",
            "coffeescript",
            "crontab",
            "crystal",
            "dockerfile",
            "dockerfile (with bash)",
            "dotenv",
            "elixir",
            "fish",
            "fstab",
            "git attributes",
            "git commit",
            "git config",
            "git ignore",
            "git mailmap",
            "git rebase todo",
            "gnuplot",
            "graphql",
            "hosts",
            "java properties",
            "jq",
            "julia",
            "known hosts",
            "livescript",
            "make",
            "nginx",
            "nim",
            "ninja",
            "nix",
            "perl",
            "protocol buffer (text)",
            "puppet",
            "python",
            "r",
            "rego",
            "requirements.txt",
            "resolv",
            "robot framework",
            "ruby",
            "ruby on rails",
            "ssh config",
            "sshd config",
            "tcl",
            "terraform",
            "toml",
            "varlink",
            "vyper",
            "yaml",
        ],
    ),
    (
        line("--"),
        &[
            "ada",
            "applescript",
            "cabal",
            "elm",
            "haskell",
            "lean",
            "lua",
            "purescript",
            "sql",
            "sql (rails)",
        ],
    ),
    (
        line(";"),
        &[
            "assembly (x86_64)",
            "clojure",
            "ini",
            "lisp",
            "llvm",
            "nsis",
            "racket",
        ],
    ),
    (
        line("%"),
        &[
            "bibtex",
            "erlang",
            "latex",
            "matlab",
            "rd (r documentation)",
            "sty",
        ],
    ),
    (
        line("!"),
        &[
            "fortran (fixed form)",
            "fortran (modern)",
            "fortran namelist",
        ],
    ),
    (line("'"), &["asa"]),
    (line("\""), &["viml"]),
    (line(".\\\""), &["groff/troff", "manpage"]),
    (
        Style::Line {
            marker: "REM",
            word: true,
        },
        &["bat"],
    ),
    (
        Style::Line {
            marker: "#",
            word: true,
        },
        &["orgmode"],
    ),
    (
        block("<!--", "-->"),
        &[
            "html",
            "html (asp)",
            "html (eex)",
            "html (erlang)",
            "html (rails)",
            "html (tcl)",
            "markdown",
            "mediawiki",
            "multimarkdown",
            "nant build file",
            "svelte",
            "vue component",
            "xml",
        ],
    ),
    (block("/*", "*/"), &["css", "less", "scss"]),
    (
        block("{#", "#}"),
        &["html (jinja2)", "html (twig)", "jinja2"],
    ),
    (block("(*", "*)"), &["ocaml", "ocamllex", "sml"]),
    (block("<%--", "--%>"), &["java server page (jsp)"]),
];

fn style(language_id: &str) -> Option<Style> {
    STYLES
        .iter()
        .find(|(_, ids)| ids.contains(&language_id))
        .map(|(style, _)| *style)
}

/// Whether `language_id` (see `language.rs`) has a comment syntax.
pub fn supports(language_id: &str) -> bool {
    style(language_id).is_some()
}

/// Replace `range` of the old text with `text`, then select `selection` (offsets into the new text).
#[derive(Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// A replacement in the coordinates of the old text.
pub(crate) struct Change {
    pub position: usize,
    pub removed: usize,
    pub inserted: String,
}

/// Comment or uncomment the lines touched by `selection` (byte offsets into `text`).
/// `None` when the language has no comments or there is nothing to change.
pub fn toggle(language_id: &str, text: &str, selection: Range<usize>) -> Option<Edit> {
    let selection = selection.start.min(text.len())..selection.end.min(text.len());
    if !text.is_char_boundary(selection.start) || !text.is_char_boundary(selection.end) {
        return None;
    }
    let changes = match style(language_id)? {
        Style::Line { marker, word } => toggle_lines(text, &selection, marker, word),
        Style::Block { open, close } => toggle_block(text, &selection, open, close),
    }?;
    Some(apply(text, &changes, &selection))
}

pub(crate) fn line_start(text: &str, position: usize) -> usize {
    text[..position].rfind('\n').map_or(0, |index| index + 1)
}

pub(crate) fn line_end(text: &str, position: usize) -> usize {
    text[position..]
        .find('\n')
        .map_or(text.len(), |index| position + index)
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// The marker length at the start of `rest` if the line is commented.
fn comment_marker_len(rest: &str, marker: &str, word: bool) -> Option<usize> {
    let after = rest.strip_prefix(marker)?;
    if word && after.chars().next().is_some_and(|ch| !ch.is_whitespace()) {
        return None;
    }
    Some(marker.len())
}

fn toggle_lines(
    text: &str,
    selection: &Range<usize>,
    marker: &'static str,
    word: bool,
) -> Option<Vec<Change>> {
    let mut last = selection.end;
    // A selection that ends right after a line break does not touch the next line.
    if last > selection.start && text.as_bytes()[last - 1] == b'\n' {
        last -= 1;
    }
    let start = line_start(text, selection.start);
    let end = line_end(text, last);

    let mut lines = Vec::new();
    let mut position = start;
    for content in text[start..end].split('\n') {
        if !content.trim().is_empty() {
            lines.push((position, content));
        }
        position += content.len() + 1;
    }
    if lines.is_empty() {
        return None;
    }

    let all_commented = lines.iter().all(|(_, content)| {
        comment_marker_len(&content[indent_of(content)..], marker, word).is_some()
    });
    let mut changes = Vec::new();
    if all_commented {
        for (position, content) in &lines {
            let indent = indent_of(content);
            let rest = &content[indent..];
            let length = comment_marker_len(rest, marker, word)?;
            let space = usize::from(rest[length..].starts_with(' '));
            changes.push(Change {
                position: position + indent,
                removed: length + space,
                inserted: String::new(),
            });
        }
    } else {
        let indent = lines
            .iter()
            .map(|(_, content)| indent_of(content))
            .min()
            .unwrap_or(0);
        for (position, _) in &lines {
            changes.push(Change {
                position: position + indent,
                removed: 0,
                inserted: format!("{marker} "),
            });
        }
    }
    Some(changes)
}

fn toggle_block(
    text: &str,
    selection: &Range<usize>,
    open: &'static str,
    close: &'static str,
) -> Option<Vec<Change>> {
    // Without a selection the whole current line (without indentation) is wrapped.
    let (from, to) = if selection.is_empty() {
        (
            line_start(text, selection.start),
            line_end(text, selection.start),
        )
    } else {
        (selection.start, selection.end)
    };
    let slice = &text[from..to];
    let trimmed = slice.trim();
    if trimmed.is_empty() {
        return None;
    }
    let start = from + (slice.len() - slice.trim_start().len());
    let end = start + trimmed.len();

    let wrapped = trimmed.len() >= open.len() + close.len()
        && trimmed.starts_with(open)
        && trimmed.ends_with(close);
    let mut changes = Vec::new();
    if wrapped {
        let inner = &trimmed[open.len()..trimmed.len() - close.len()];
        let lead = usize::from(inner.starts_with(' '));
        let trail = usize::from(inner.len() > lead && inner.ends_with(' '));
        changes.push(Change {
            position: start,
            removed: open.len() + lead,
            inserted: String::new(),
        });
        changes.push(Change {
            position: end - close.len() - trail,
            removed: close.len() + trail,
            inserted: String::new(),
        });
    } else {
        changes.push(Change {
            position: start,
            removed: 0,
            inserted: format!("{open} "),
        });
        changes.push(Change {
            position: end,
            removed: 0,
            inserted: format!(" {close}"),
        });
    }
    Some(changes)
}

/// `changes` are sorted by position and do not overlap.
pub(crate) fn apply(text: &str, changes: &[Change], selection: &Range<usize>) -> Edit {
    let first = changes.first().map_or(0, |change| change.position);
    let last = changes
        .last()
        .map_or(first, |change| change.position + change.removed);
    let mut result = String::with_capacity(last - first + changes.len() * 5);
    let mut cursor = first;
    for change in changes {
        result.push_str(&text[cursor..change.position]);
        result.push_str(&change.inserted);
        cursor = change.position + change.removed;
    }
    result.push_str(&text[cursor..last]);

    let empty = selection.is_empty();
    let start = map_position(changes, selection.start, empty);
    let end = map_position(changes, selection.end, true);
    Edit {
        range: first..last,
        text: result,
        selection: start..end.max(start),
    }
}

/// Where `position` of the old text ends up; `inclusive` moves it past an insertion made exactly there.
fn map_position(changes: &[Change], position: usize, inclusive: bool) -> usize {
    let mut shifted = position as isize;
    for change in changes {
        let inserted = change.inserted.len() as isize;
        if change.removed > 0 {
            if position >= change.position + change.removed {
                shifted += inserted - change.removed as isize;
            } else if position > change.position {
                shifted += inserted - (position - change.position) as isize;
            }
        } else if position > change.position || (inclusive && position == change.position) {
            shifted += inserted;
        }
    }
    shifted.max(0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(language: &str, text: &str, selection: Range<usize>) -> String {
        let edit = toggle(language, text, selection).unwrap();
        let mut result = text.to_string();
        result.replace_range(edit.range, &edit.text);
        result
    }

    #[test]
    fn comments_and_uncomments_current_line() {
        let commented = run("rust", "fn a() {}\nlet x;\n", 12..12);
        assert_eq!(commented, "fn a() {}\n// let x;\n");
        assert_eq!(run("rust", &commented, 12..12), "fn a() {}\nlet x;\n");
    }

    #[test]
    fn multi_line_uses_minimum_indent_and_skips_blank_lines() {
        let text = "    a\n\n      b\n";
        let commented = run("python", text, 0..text.len());
        assert_eq!(commented, "    # a\n\n    #   b\n");
        assert_eq!(run("python", &commented, 0..commented.len()), text);
    }

    #[test]
    fn mixed_selection_comments_everything() {
        assert_eq!(run("rust", "// a\nb", 0..7), "// // a\n// b");
    }

    #[test]
    fn selection_ending_at_line_start_ignores_next_line() {
        assert_eq!(run("lua", "a\nb\n", 0..2), "-- a\nb\n");
    }

    #[test]
    fn caret_follows_the_insertion() {
        let edit = toggle("rust", "ab", 1..1).unwrap();
        assert_eq!(edit.range, 0..0);
        assert_eq!(edit.text, "// ");
        assert_eq!(edit.selection, 4..4);
    }

    #[test]
    fn only_the_touched_lines_are_replaced() {
        let text = "a\n  b\n  c\nd";
        let edit = toggle("rust", text, 3..8).unwrap();
        assert_eq!(edit.range, 4..8);
        assert_eq!(edit.text, "// b\n  // ");
        assert_eq!(edit.selection, 3..14);
    }

    #[test]
    fn bat_rem_needs_a_word_boundary() {
        assert_eq!(run("bat", "REMOVE x", 0..0), "REM REMOVE x");
        assert_eq!(run("bat", "REM echo", 0..0), "echo");
    }

    #[test]
    fn block_comments_wrap_selection_or_line() {
        assert_eq!(run("html", "  <p>a</p>", 0..0), "  <!-- <p>a</p> -->");
        assert_eq!(run("html", "  <!-- <p>a</p> -->", 0..0), "  <p>a</p>");
        assert_eq!(run("css", "a { b }", 4..5), "a { /* b */ }");
        assert_eq!(run("css", "/**/", 0..0), "");
    }

    #[test]
    fn markers_of_other_languages() {
        assert_eq!(run("haskell", "main = x", 0..0), "-- main = x");
        assert_eq!(run("dotenv", "KEY=1", 0..0), "# KEY=1");
        assert_eq!(
            run("caddyfile", "\tencode gzip\n", 0..0),
            "\t# encode gzip\n"
        );
        assert_eq!(run("latex", "% a", 0..0), "a");
        assert_eq!(run("viml", "set nu", 0..0), "\" set nu");
        assert_eq!(run("groff/troff", "text", 0..0), ".\\\" text");
        assert_eq!(run("jinja2", "{{ a }}", 0..0), "{# {{ a }} #}");
        assert_eq!(run("ocaml", "(* let x *)", 0..0), "let x");
    }

    #[test]
    fn org_comment_needs_a_space_after_the_hash() {
        assert_eq!(run("orgmode", "#+TITLE: a", 0..0), "# #+TITLE: a");
        assert_eq!(run("orgmode", "# note", 0..0), "note");
    }

    #[test]
    fn every_listed_language_exists() {
        let mut seen = std::collections::HashSet::new();
        for (_, ids) in STYLES {
            for id in *ids {
                assert!(seen.insert(*id), "{id} is listed twice");
                assert_eq!(
                    crate::language::Language::from_id(id).map(|language| language.id()),
                    Some(*id)
                );
            }
        }
    }

    #[test]
    fn unsupported_or_blank_does_nothing() {
        assert!(toggle("text", "a", 0..0).is_none());
        assert!(toggle("json", "a", 0..0).is_none());
        assert!(toggle("rust", "  \n", 0..0).is_none());
        assert!(supports("rust") && !supports("diff"));
    }
}
