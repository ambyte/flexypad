//! XML and HTML re-indentation: one element per line, short text inlined into its element.

use super::INDENT;
use crate::i18n::{t, tr};

/// HTML elements that never have content or a closing tag.
const HTML_VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
/// HTML elements whose content is not markup and must be kept as written.
const HTML_RAW: &[&str] = &["script", "style", "pre", "textarea"];

#[derive(Debug, PartialEq)]
enum Token<'a> {
    /// `<name ...>`; `name` is lower-cased in HTML.
    Open {
        name: String,
        raw: &'a str,
    },
    Close {
        name: String,
        raw: &'a str,
    },
    SelfClosing(&'a str),
    /// Comments, CDATA, processing instructions and declarations.
    Standalone(&'a str),
    Text(&'a str),
    /// Verbatim content of `script`, `style`, `pre`, `textarea`.
    Raw(&'a str),
}

fn tag_name(raw: &str, html: bool) -> String {
    let body = raw.trim_start_matches('<').trim_start_matches('/');
    let end = body
        .find(|ch: char| ch.is_whitespace() || ch == '/' || ch == '>')
        .unwrap_or(body.len());
    let name = &body[..end];
    if html {
        name.to_ascii_lowercase()
    } else {
        name.to_string()
    }
}

/// Length of the tag starting at the beginning of `source`, honouring quoted attribute values.
fn tag_length(source: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (index, ch) in source.char_indices() {
        match (quote, ch) {
            (Some(open), ch) if ch == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '>') => return Some(index + 1),
            _ => {}
        }
    }
    None
}

fn tokenize(text: &str, html: bool) -> Result<Vec<Token<'_>>, String> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if !rest.starts_with('<') {
            let end = rest.find('<').unwrap_or(rest.len());
            tokens.push(Token::Text(&rest[..end]));
            rest = &rest[end..];
            continue;
        }
        let standalone_end = if rest.starts_with("<!--") {
            Some(("-->", tr("format.comment")))
        } else if rest.starts_with("<![CDATA[") {
            Some(("]]>", tr("format.cdata_section")))
        } else if rest.starts_with("<?") {
            Some(("?>", tr("format.processing_instruction")))
        } else {
            None
        };
        if let Some((terminator, what)) = standalone_end {
            let Some(index) = rest.find(terminator) else {
                return Err(t!("format.unclosed_element", what = what));
            };
            let end = index + terminator.len();
            tokens.push(Token::Standalone(&rest[..end]));
            rest = &rest[end..];
            continue;
        }
        let Some(length) = tag_length(rest) else {
            return Err(tr("format.unclosed_tag_missing").into());
        };
        let raw = &rest[..length];
        rest = &rest[length..];
        if raw.starts_with("<!") {
            tokens.push(Token::Standalone(raw));
        } else if raw.starts_with("</") {
            tokens.push(Token::Close {
                name: tag_name(raw, html),
                raw,
            });
        } else if raw.ends_with("/>") {
            tokens.push(Token::SelfClosing(raw));
        } else {
            let name = tag_name(raw, html);
            let is_raw = html && HTML_RAW.contains(&name.as_str());
            tokens.push(Token::Open {
                name: name.clone(),
                raw,
            });
            if is_raw {
                let needle = format!("</{name}");
                let end = rest
                    .to_ascii_lowercase()
                    .find(&needle)
                    .unwrap_or(rest.len());
                if end > 0 {
                    tokens.push(Token::Raw(&rest[..end]));
                }
                rest = &rest[end..];
            }
        }
    }
    Ok(tokens)
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Remove the common leading indentation of the non-empty lines.
fn dedent(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let common = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut result: Vec<String> = lines
        .iter()
        .map(|line| {
            line.get(common..)
                .unwrap_or(line.trim_start())
                .trim_end()
                .to_string()
        })
        .collect();
    while result.first().is_some_and(|line| line.is_empty()) {
        result.remove(0);
    }
    while result.last().is_some_and(|line| line.is_empty()) {
        result.pop();
    }
    result
}

/// Re-indents XML, or HTML when `html` is set (void elements, verbatim `script`, `style`, `pre`).
pub(super) fn format(text: &str, html: bool) -> Result<String, String> {
    let tokens = tokenize(text, html)?;
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    let mut depth = 0usize;
    let line = |out: &mut String, depth: usize, content: &str| {
        if !out.is_empty() {
            out.push('\n');
        }
        if !content.is_empty() {
            for _ in 0..depth {
                out.push_str(INDENT);
            }
        }
        out.push_str(content);
    };

    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index] {
            Token::Open { name, raw } => {
                let void = html && HTML_VOID.contains(&name.as_str());
                let next = tokens.get(index + 1);
                let after = tokens.get(index + 2);
                match (next, after) {
                    _ if void => line(&mut out, depth, raw),
                    // `<a></a>`
                    (
                        Some(Token::Close {
                            name: close,
                            raw: close_raw,
                        }),
                        _,
                    ) if close == name => {
                        line(&mut out, depth, &format!("{raw}{close_raw}"));
                        index += 1;
                    }
                    // `<a>text</a>`
                    (
                        Some(Token::Text(content)),
                        Some(Token::Close {
                            name: close,
                            raw: close_raw,
                        }),
                    ) if close == name => {
                        let content = collapse_spaces(content);
                        line(&mut out, depth, &format!("{raw}{content}{close_raw}"));
                        index += 2;
                    }
                    // `<pre>verbatim</pre>`
                    (
                        Some(Token::Raw(content)),
                        Some(Token::Close {
                            name: close,
                            raw: close_raw,
                        }),
                    ) if close == name && matches!(name.as_str(), "pre" | "textarea") => {
                        line(&mut out, depth, &format!("{raw}{content}{close_raw}"));
                        index += 2;
                    }
                    // `<script>` / `<style>`: re-indent the body one level deeper.
                    (
                        Some(Token::Raw(content)),
                        Some(Token::Close {
                            name: close,
                            raw: close_raw,
                        }),
                    ) if close == name => {
                        line(&mut out, depth, raw);
                        for body in dedent(content) {
                            line(&mut out, depth + 1, &body);
                        }
                        line(&mut out, depth, close_raw);
                        index += 2;
                    }
                    _ => {
                        line(&mut out, depth, raw);
                        depth += 1;
                    }
                }
            }
            Token::Close { raw, .. } => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth, raw);
            }
            Token::SelfClosing(raw) | Token::Standalone(raw) => line(&mut out, depth, raw),
            Token::Text(content) => {
                let content = collapse_spaces(content);
                if !content.is_empty() {
                    line(&mut out, depth, &content);
                }
            }
            Token::Raw(content) => {
                for body in dedent(content) {
                    line(&mut out, depth, &body);
                }
            }
        }
        index += 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::format::pretty_print;

    #[test]
    fn xml_is_nested_and_inlines_text() {
        let formatted = pretty_print(
            "xml",
            "<?xml version=\"1.0\"?><a x=\"1>2\"><b>hi</b><c/><d></d></a>",
        )
        .unwrap();
        assert_eq!(
            formatted,
            "<?xml version=\"1.0\"?>\n<a x=\"1>2\">\n    <b>hi</b>\n    <c/>\n    <d></d>\n</a>"
        );
    }

    #[test]
    fn html_void_and_raw_elements() {
        let formatted = pretty_print(
            "html",
            "<div><br><pre>  a\n b</pre><script>\n  let x = 1;\n  if (x) {}\n</script></div>",
        )
        .unwrap();
        assert_eq!(
            formatted,
            "<div>\n    <br>\n    <pre>  a\n b</pre>\n    <script>\n        let x = 1;\n        if (x) {}\n    </script>\n</div>"
        );
    }

    #[test]
    fn unclosed_tag_is_an_error() {
        assert!(pretty_print("xml", "<a").is_err());
        assert!(pretty_print("xml", "<!-- x").is_err());
    }
}
