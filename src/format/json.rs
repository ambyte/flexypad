//! JSON re-indentation that keeps key order, numbers and string escapes as written.

use super::INDENT;
use crate::i18n::t;

/// Re-indents valid JSON without touching keys order, numbers or string escapes.
pub(super) fn format(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    serde_json::from_str::<serde::de::IgnoredAny>(text).map_err(|error| {
        t!(
            "format.invalid_json_line_column",
            line = error.line(),
            column = error.column()
        )
    })?;

    let mut out = String::with_capacity(text.len() + text.len() / 4);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = text.chars().peekable();
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        for _ in 0..depth {
            out.push_str(INDENT);
        }
    };
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            '{' | '[' => {
                out.push(ch);
                let closer = if ch == '{' { '}' } else { ']' };
                while chars.peek().is_some_and(|next| next.is_whitespace()) {
                    chars.next();
                }
                if chars.peek() == Some(&closer) {
                    out.push(closer);
                    chars.next();
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(ch);
            }
            ',' => {
                out.push(',');
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            ch if ch.is_whitespace() => {}
            ch => out.push(ch),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::format::pretty_print;

    #[test]
    fn json_is_indented_and_keeps_key_order() {
        let formatted = pretty_print("json", r#"{"b":1,"a":[1,2,{}],"s":"x, y: {z}"}"#).unwrap();
        assert_eq!(
            formatted,
            "{\n    \"b\": 1,\n    \"a\": [\n        1,\n        2,\n        {}\n    ],\n    \"s\": \"x, y: {z}\"\n}"
        );
    }

    #[test]
    fn json_keeps_number_text_and_trailing_newline() {
        let formatted = pretty_print("json", "[1.0, 1e10, 12345678901234567890]\n").unwrap();
        assert!(formatted.contains("1.0"));
        assert!(formatted.contains("1e10"));
        assert!(formatted.contains("12345678901234567890"));
        assert!(formatted.ends_with('\n'));
    }

    #[test]
    fn invalid_json_is_reported() {
        let error = pretty_print("json", "{\"a\": }").unwrap_err();
        assert!(error.contains("JSON"));
    }
}
