//! Pretty printing for JSON, XML, HTML, Caddyfile and YAML, one module per format.
//! Pure functions, no UI.

mod caddyfile;
mod json;
mod markup;
mod yaml;

use crate::i18n::tr;

/// One nesting level in JSON, XML and HTML output.
const INDENT: &str = "    ";

/// Whether `language_id` (see `language.rs`) can be pretty printed.
pub fn supports(language_id: &str) -> bool {
    matches!(language_id, "json" | "xml" | "html" | "caddyfile" | "yaml")
}

/// Pretty print `text` written in `language_id`. The error is a short sentence in the interface language for the user.
pub fn pretty_print(language_id: &str, text: &str) -> Result<String, String> {
    let mut result = match language_id {
        "json" => json::format(text)?,
        "xml" => markup::format(text, false)?,
        "html" => markup::format(text, true)?,
        "caddyfile" => caddyfile::format(text)?,
        "yaml" => yaml::format(text)?,
        _ => {
            return Err(tr("format.formatting_is_not_supported_for").into());
        }
    };
    if text.ends_with('\n') && !result.ends_with('\n') {
        result.push('\n');
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_languages_are_supported() {
        assert!(supports("json") && supports("xml") && supports("html") && supports("caddyfile"));
        assert!(supports("yaml"));
        assert!(!supports("rust"));
    }
}
