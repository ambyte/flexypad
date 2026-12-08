//! Links in documents: the URL or path under the pointer in the editor, and where a link of the
//! editor or of the Markdown preview leads.

use std::path::{Path, PathBuf};

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// Opened by the system: a browser, a mail client.
    Web(String),
    /// Opened in a tab, unless it is a folder or a binary file.
    File(PathBuf),
}

/// Schemes recognized in plain text; anything else with a colon (`key:value`) is not a link.
const TEXT_SCHEMES: &[&str] = &["http://", "https://", "ftp://", "mailto:", "file://"];
/// Characters that end a link in plain text: quotes, brackets and Markdown/HTML syntax around it.
const STOP_CHARS: &[char] = &[
    '"', '\'', '`', '<', '>', '(', ')', '[', ']', '{', '}', '|', ',',
];
/// Sentence punctuation right after a link is not part of it.
const TRAILING_PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?'];

/// The link at byte `column` of `line`: a web address, a `file://` URL or something that looks
/// like a file path (has a folder separator or an extension). A `:line[:column]` suffix
/// (`src/main.rs:42`) is dropped.
pub fn link_at(line: &str, column: usize) -> Option<&str> {
    if column > line.len() || !line.is_char_boundary(column) {
        return None;
    }
    let is_part = |c: char| !c.is_whitespace() && !STOP_CHARS.contains(&c);
    let start = line[..column]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_part(*c))
        .last()
        .map_or(column, |(index, _)| index);
    let end = line[column..]
        .char_indices()
        .find(|(_, c)| !is_part(*c))
        .map_or(line.len(), |(index, _)| column + index);
    let token = strip_line_suffix(line[start..end].trim_end_matches(TRAILING_PUNCTUATION));
    if token.is_empty() {
        return None;
    }
    let lower = token.to_ascii_lowercase();
    if TEXT_SCHEMES.iter().any(|scheme| lower.starts_with(scheme)) || lower.starts_with("www.") {
        return Some(token);
    }
    if has_scheme(token) {
        return None;
    }
    let looks_like_path =
        token.contains(['/', '\\']) || Path::new(token).extension().is_some_and(|e| !e.is_empty());
    looks_like_path.then_some(token)
}

/// Where `url` leads; relative paths are resolved against `base`, the document folder.
/// In-page anchors (`#section`) and relative paths without a base lead nowhere.
pub fn resolve(url: &str, base: Option<&Path>) -> Option<LinkTarget> {
    let url = url.trim();
    if url.is_empty() || url.starts_with('#') {
        return None;
    }
    if url.to_ascii_lowercase().starts_with("www.") {
        return Some(LinkTarget::Web(format!("https://{url}")));
    }
    if has_scheme(url) && !url.to_ascii_lowercase().starts_with("file:") {
        return Some(LinkTarget::Web(url.to_string()));
    }
    local_path(url, base).map(LinkTarget::File)
}

/// Whether `url` is a relative path, which needs the document folder to resolve.
pub fn is_relative(url: &str) -> bool {
    let url = url.trim();
    !url.starts_with('#') && !has_scheme(url) && !Path::new(url).is_absolute()
}

/// `scheme:` of at least two characters, so a drive letter (`C:\`) is not a scheme.
fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

fn strip_line_suffix(mut token: &str) -> &str {
    for _ in 0..2 {
        match token.rsplit_once(':') {
            Some((head, tail))
                if head.len() > 1
                    && !tail.is_empty()
                    && tail.bytes().all(|b| b.is_ascii_digit()) =>
            {
                token = head;
            }
            _ => break,
        }
    }
    token
}

/// `file://` URLs, absolute paths, and paths relative to `base` (the document folder).
pub fn local_path(raw: &str, base: Option<&Path>) -> Option<PathBuf> {
    let (raw, is_file_url) = match raw.strip_prefix("file://") {
        // `file:///C:/x` on Windows, `file:///x` elsewhere.
        Some(rest) if cfg!(windows) => (rest.trim_start_matches('/'), true),
        Some(rest) => (rest, true),
        None => (raw, false),
    };
    let raw = raw.split(['?', '#']).next().unwrap_or_default();
    if raw.is_empty() {
        return None;
    }
    let path = PathBuf::from(percent_decode(raw));
    if path.is_absolute() || is_file_url {
        Some(path)
    } else {
        base.map(|base| base.join(path))
    }
}

/// Decode `%XX` escapes (e.g. `%20` in file names); invalid escapes are kept as is.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = text.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_addresses_are_found_inside_text() {
        let line = "see (https://example.com/a?b=1), then";
        assert_eq!(link_at(line, 10), Some("https://example.com/a?b=1"));
        assert_eq!(
            link_at("visit www.rust-lang.org.", 8),
            Some("www.rust-lang.org")
        );
    }

    #[test]
    fn paths_are_found_and_line_suffixes_dropped() {
        assert_eq!(
            link_at("error at src/main.rs:42:7 here", 12),
            Some("src/main.rs")
        );
        assert_eq!(link_at("[docs](docs/guide.md)", 10), Some("docs/guide.md"));
        assert_eq!(link_at(r"open C:\temp\a.txt", 8), Some(r"C:\temp\a.txt"));
    }

    #[test]
    fn plain_words_are_not_links() {
        assert_eq!(link_at("just words here", 6), None);
        assert_eq!(link_at("key:value", 2), None);
        assert_eq!(link_at("a  b", 2), None);
        assert_eq!(link_at("héllo", 2), None);
    }

    #[test]
    fn targets_resolve_against_the_document_folder() {
        let base = Path::new("project");
        assert_eq!(
            resolve("docs/my%20guide.md#intro", Some(base)),
            Some(LinkTarget::File(base.join("docs/my guide.md")))
        );
        assert_eq!(resolve("docs/a.md", None), None);
        assert_eq!(resolve("#intro", Some(base)), None);
        assert_eq!(
            resolve("www.example.com", None),
            Some(LinkTarget::Web("https://www.example.com".into()))
        );
        assert_eq!(
            resolve("mailto:a@b.c", None),
            Some(LinkTarget::Web("mailto:a@b.c".into()))
        );
        assert!(is_relative("docs/a.md"));
        assert!(!is_relative("https://example.com"));
    }

    #[test]
    fn relative_paths_resolve_against_the_document_folder() {
        let base = Path::new("project");
        assert_eq!(
            local_path("docs/my%20shot.png?raw=1", Some(base)),
            Some(base.join("docs/my shot.png"))
        );
        assert_eq!(local_path("docs/a.png", None), None);
    }

    #[test]
    fn file_urls_become_paths() {
        let expected = if cfg!(windows) {
            "C:/img/a.png"
        } else {
            "/img/a.png"
        };
        let url = if cfg!(windows) {
            "file:///C:/img/a.png"
        } else {
            "file:///img/a.png"
        };
        assert_eq!(local_path(url, None), Some(PathBuf::from(expected)));
        assert_eq!(resolve(url, None), Some(LinkTarget::File(expected.into())));
    }
}
