//! Caddyfile re-indentation in the style of `caddy fmt`.

use crate::i18n::{t, tr};

/// A token of a Caddyfile: an argument (quoted, backticked and heredoc ones whole) or a comment.
struct Word<'a> {
    text: &'a str,
    comment: bool,
    /// Line breaks between the previous token and this one.
    breaks: usize,
}

/// Splits like Caddy's lexer: quotes and `#` count only at the start of a token.
fn caddy_words(text: &str) -> Result<Vec<Word<'_>>, String> {
    let bytes = text.as_bytes();
    let mut words = Vec::new();
    let mut index = 0;
    let mut breaks = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() {
            breaks += usize::from(byte == b'\n');
            index += 1;
            continue;
        }
        let start = index;
        let comment = byte == b'#';
        index = if comment {
            text[start..]
                .find('\n')
                .map_or(text.len(), |end| start + end)
        } else if let Some(end) = heredoc_end(text, start)? {
            end
        } else {
            word_end(text, start)?
        };
        words.push(Word {
            text: text[start..index].trim_end(),
            comment,
            breaks,
        });
        breaks = 0;
    }
    Ok(words)
}

fn word_end(text: &str, start: usize) -> Result<usize, String> {
    let bytes = text.as_bytes();
    let quote = matches!(bytes[start], b'"' | b'`').then_some(bytes[start]);
    let mut index = start + usize::from(quote.is_some());
    while index < bytes.len() {
        match (quote, bytes[index]) {
            (Some(b'"') | None, b'\\') => index += 1,
            (Some(open), byte) if byte == open => return Ok(index + 1),
            (None, byte) if byte.is_ascii_whitespace() => return Ok(index),
            _ => {}
        }
        index += 1;
    }
    if quote.is_some() {
        return Err(t!(
            "format.unclosed_element",
            what = tr("format.quoted_string")
        ));
    }
    Ok(bytes.len())
}

/// The end of the closing marker of a heredoc (`<<MARKER` and a line break) starting at `start`.
fn heredoc_end(text: &str, start: usize) -> Result<Option<usize>, String> {
    let Some(rest) = text[start..].strip_prefix("<<") else {
        return Ok(None);
    };
    let length = rest
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
        .unwrap_or(rest.len());
    let marker = &rest[..length];
    let after = &rest[length..];
    if marker.is_empty() || !(after.starts_with('\n') || after.starts_with("\r\n")) {
        return Ok(None);
    }
    let mut position = start + 2 + length + after.find('\n').unwrap_or(0) + 1;
    while position < text.len() {
        let end = text[position..]
            .find('\n')
            .map_or(text.len(), |index| position + index);
        let line = text[position..end].trim_start_matches([' ', '\t']);
        if let Some(tail) = line.strip_prefix(marker)
            && tail.chars().next().is_none_or(char::is_whitespace)
        {
            return Ok(Some(end - tail.len()));
        }
        position = end + 1;
    }
    Err(t!("format.unclosed_element", what = tr("format.heredoc")))
}

/// Re-indents with tabs and one space between tokens, as `caddy fmt` does; blocks open and close
/// on their own lines, top-level blocks are separated by a blank line.
pub(super) fn format(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    let mut after_open = false;
    let mut after_close = false;
    for word in caddy_words(text)? {
        let opens = !word.comment && word.text == "{";
        let closes = !word.comment && word.text == "}";
        if closes {
            depth = depth.saturating_sub(1);
        }
        let new_line = word.breaks > 0 || closes || ((after_open || after_close) && !word.comment);
        if !out.is_empty() {
            if new_line {
                let blank =
                    !closes && ((word.breaks > 1 && !after_open) || (after_close && depth == 0));
                out.push('\n');
                if blank {
                    out.push('\n');
                }
                for _ in 0..depth {
                    out.push('\t');
                }
            } else {
                out.push(' ');
            }
        }
        out.push_str(word.text);
        if opens {
            depth += 1;
        }
        // A comment after a brace on its line leaves the line ending with that brace.
        if !word.comment || new_line {
            after_open = opens;
            after_close = closes;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::format::pretty_print;

    #[test]
    fn caddyfile_is_indented_with_tabs_and_blocks_are_separated() {
        let source = "{\nemail a@b.c\n}\nexample.com {\n  root * /srv\n     file_server\n\n\n\n  reverse_proxy /api/*   localhost:8080 {\n\n header_up Host {host}\n\n  }\n}\nwww.example.com {\nredir https://example.com{uri}\n}\n";
        assert_eq!(
            pretty_print("caddyfile", source).unwrap(),
            "{\n\temail a@b.c\n}\n\nexample.com {\n\troot * /srv\n\tfile_server\n\n\treverse_proxy /api/* localhost:8080 {\n\t\theader_up Host {host}\n\t}\n}\n\nwww.example.com {\n\tredir https://example.com{uri}\n}\n"
        );
    }

    #[test]
    fn caddyfile_keeps_quotes_and_comments() {
        assert_eq!(
            pretty_print(
                "caddyfile",
                "a {   # site\n  respond   \"x   {y}\"   200  # note  \n  header X a\"b   `c  d`\n}  # end\n# tail"
            )
            .unwrap(),
            "a { # site\n\trespond \"x   {y}\" 200 # note\n\theader X a\"b `c  d`\n} # end\n\n# tail"
        );
    }

    #[test]
    fn caddyfile_splits_one_line_blocks() {
        assert_eq!(
            pretty_print("caddyfile", "a {\nhandle /x { respond \"hi\" }\n}").unwrap(),
            "a {\n\thandle /x {\n\t\trespond \"hi\"\n\t}\n}"
        );
    }

    #[test]
    fn caddyfile_heredoc_is_kept_verbatim() {
        let source = "a {\n  respond <<HTML\n    <p>  { hi</p>\n    HTML   200\n}";
        assert_eq!(
            pretty_print("caddyfile", source).unwrap(),
            "a {\n\trespond <<HTML\n    <p>  { hi</p>\n    HTML 200\n}"
        );
    }

    #[test]
    fn caddyfile_unclosed_strings_are_errors() {
        assert!(pretty_print("caddyfile", "respond \"x").is_err());
        assert!(pretty_print("caddyfile", "respond `x").is_err());
        assert!(pretty_print("caddyfile", "respond <<EOF\nx\n").is_err());
    }
}
