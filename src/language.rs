//! Highlighting languages: the syntaxes gpui-kit highlights with (bat's collection from `two-face`),
//! and picking one from a file name.

use std::path::Path;
use std::sync::LazyLock;

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    /// Identifies the language in sessions, `comment.rs` and `format.rs`; see `highlighter`.
    id: &'static str,
    label: &'static str,
}

/// Caddy's config is not in the collection. Nginx's grammar shares its `#` comments, directive
/// lines and brace blocks, so it highlights Caddyfiles.
const CADDYFILE: Language = Language {
    id: "caddyfile",
    label: "Caddyfile",
};

impl Language {
    pub const PLAIN: Language = Language {
        id: "text",
        label: "Plain text",
    };

    pub fn id(&self) -> &'static str {
        self.id
    }

    /// The token passed to `EditorState::language` / `set_highlighter`.
    pub fn highlighter(&self) -> &'static str {
        match self.id {
            "caddyfile" => "nginx",
            "hosts" | "known hosts" => "ini",
            "lean" => "lean 4",
            _ => self.id,
        }
    }

    /// Display name; every language but plain text is named the same in all interface languages.
    pub fn label(&self) -> &'static str {
        if self.id == Self::PLAIN.id {
            tr("language.plain_text")
        } else {
            self.label
        }
    }

    /// The language with this id, or the one an extension or a name stands for, so ids saved by
    /// earlier versions still restore.
    pub fn from_id(id: &str) -> Option<Language> {
        let menu = &CATALOG.menu;
        menu.iter()
            .copied()
            .find(|language| language.id == id)
            .or_else(|| legacy_language(id))
            .or_else(|| by_extension(&id.to_lowercase()))
            .or_else(|| {
                menu.iter()
                    .copied()
                    .find(|language| language.label.eq_ignore_ascii_case(id))
            })
            // Keep session entries and comment styles from older syntax packs readable when a
            // grammar was renamed or removed from the bundled two-face collection.
            .or_else(|| {
                (!id.is_empty()).then(|| Language {
                    id: leak(id.to_owned()),
                    label: leak(id.to_owned()),
                })
            })
    }

    /// Plain text, then every language sorted by name.
    pub fn all() -> &'static [Language] {
        &CATALOG.menu
    }
}

fn legacy_language(id: &str) -> Option<Language> {
    let (legacy_id, label) = match id {
        "hosts" => ("hosts", "Hosts"),
        "known hosts" => ("known hosts", "Known Hosts"),
        "lean" => ("lean", "Lean"),
        _ => return None,
    };
    Some(Language {
        id: legacy_id,
        label,
    })
}

/// Short ids of the earlier hand-written list. Sessions store them and `comment.rs` / `format.rs` match
/// on them; every other language is identified by its lowercased name. `csharp` and `make` are not syntect
/// tokens, gpui-kit maps them to `cs` and `Makefile` itself.
const SHORT_IDS: &[(&str, &str)] = &[
    ("Batch File", "bat"),
    ("Bourne Again Shell (bash)", "bash"),
    ("C#", "csharp"),
    ("C++", "cpp"),
    ("Makefile", "make"),
    ("TypeScriptReact", "tsx"),
];

/// Extensions that open as a language other than the collection picks, or that it does not claim.
const PREFERRED: &[(&str, &str)] = &[
    ("cjs", "javascript"),
    ("conf", "ini"),
    ("csproj", "xml"),
    ("slnx", "xml"),
    ("geojson", "json"),
    ("h", "c"),
    ("jsonc", "json"),
    ("jsx", "javascript"),
    ("mjs", "javascript"),
    ("plist", "xml"),
    ("xsl", "xml"),
];

struct Catalog {
    menu: Vec<Language>,
    /// Lowercased extensions and whole file names (`makefile`) of each language, in the order of the
    /// syntax set: as in syntect, a later syntax wins.
    extensions: Vec<(Language, Vec<String>)>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(load_catalog);

/// Reads names and extensions out of the syntax set. The set is a second copy of the one gpui-kit
/// highlights with, so it is dropped as soon as they are copied.
fn load_catalog() -> Catalog {
    let set = two_face::syntax::extra_newlines();
    let mut extensions = Vec::new();
    for syntax in set.syntaxes() {
        if syntax.hidden || syntax.name == "Plain Text" {
            continue;
        }
        let short = SHORT_IDS
            .iter()
            .find(|(name, _)| *name == syntax.name)
            .map(|(_, id)| id.to_string());
        let lowercased: Vec<String> = syntax
            .file_extensions
            .iter()
            .map(|extension| extension.to_lowercase())
            .collect();
        // The highlighter looks the id up as a token first, so it has to lead back to this syntax.
        let id = short.or_else(|| {
            std::iter::once(syntax.name.to_lowercase())
                .chain(lowercased.iter().cloned())
                .find(|token| {
                    set.find_syntax_by_token(token)
                        .is_some_and(|found| std::ptr::eq(found, syntax))
                })
        });
        let Some(id) = id else {
            continue;
        };
        let language = Language {
            id: leak(id),
            label: leak(syntax.name.clone()),
        };
        extensions.push((language, lowercased));
    }
    extensions.push((CADDYFILE, vec!["caddyfile".to_string()]));

    let mut menu: Vec<Language> = extensions.iter().map(|(language, _)| *language).collect();
    menu.sort_by_cached_key(|language| language.label.to_lowercase());
    menu.insert(0, Language::PLAIN);
    Catalog { menu, extensions }
}

/// Catalog strings live as long as the program; leaking them keeps `Language` a `Copy` value.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn by_extension(extension: &str) -> Option<Language> {
    if extension.is_empty() {
        return None;
    }
    let preferred = PREFERRED
        .iter()
        .find(|(known, _)| *known == extension)
        .and_then(|(_, id)| {
            CATALOG
                .menu
                .iter()
                .copied()
                .find(|language| language.id == *id)
        });
    preferred.or_else(|| {
        CATALOG
            .extensions
            .iter()
            .rev()
            .find(|(_, extensions)| extensions.iter().any(|known| known == extension))
            .map(|(language, _)| *language)
    })
}

/// Pick a language from the file name, then from its extension; unknown files are plain text.
pub fn detect(path: &Path) -> Language {
    let lowercase = |part: Option<&std::ffi::OsStr>| {
        part.and_then(|part| part.to_str())
            .unwrap_or_default()
            .to_lowercase()
    };
    let name = lowercase(path.file_name());
    by_extension(&name)
        .or_else(|| {
            // The collection names only some variants; `.env.staging.local` and the like are env files too.
            name.starts_with(".env.")
                .then(|| Language::from_id("dotenv"))
                .flatten()
        })
        .or_else(|| by_extension(&lowercase(path.extension())))
        // Caddy reads `Caddyfile.dev` and the like as Caddyfiles too.
        .or_else(|| name.starts_with("caddyfile.").then_some(CADDYFILE))
        .unwrap_or(Language::PLAIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_by_extension_case_insensitively() {
        assert_eq!(detect(Path::new("C:/x/Main.RS")).id(), "rust");
        assert_eq!(detect(Path::new("a.py")).id(), "python");
        assert_eq!(detect(Path::new("a.unknown")), Language::PLAIN);
        assert_eq!(detect(Path::new("noext")), Language::PLAIN);
    }

    #[test]
    fn detects_well_known_names() {
        assert_eq!(detect(Path::new("Makefile")).id(), "make");
        assert_eq!(detect(Path::new("Dockerfile")).id(), "dockerfile");
        assert_eq!(detect(Path::new("CMakeLists.txt")).id(), "cmake");
        assert_eq!(detect(Path::new(".bashrc")).id(), "bash");
        assert_eq!(detect(Path::new("Cargo.lock")).id(), "toml");
    }

    #[test]
    fn detects_env_files_and_their_variants() {
        for name in [
            ".env",
            ".ENV.Local",
            ".env.production",
            ".env.staging.local",
            ".env.ci",
            "prod.env",
            ".envrc",
        ] {
            assert_eq!(detect(Path::new(name)).id(), "dotenv", "{name}");
        }
        assert_eq!(detect(Path::new("environment.ts")).id(), "typescript");
    }

    #[test]
    fn preferred_extensions_override_the_collection() {
        assert_eq!(detect(Path::new("a.h")).id(), "c");
        assert_eq!(detect(Path::new("a.jsx")).id(), "javascript");
        assert_eq!(detect(Path::new("a.csproj")).id(), "xml");
        assert_eq!(detect(Path::new("a.hpp")).id(), "cpp");
    }

    #[test]
    fn ids_of_the_earlier_list_still_resolve() {
        for id in [
            "bat",
            "bash",
            "c",
            "cpp",
            "csharp",
            "css",
            "diff",
            "dockerfile",
            "go",
            "html",
            "ini",
            "java",
            "javascript",
            "json",
            "kotlin",
            "lua",
            "make",
            "markdown",
            "php",
            "python",
            "ruby",
            "rust",
            "sql",
            "swift",
            "toml",
            "tsx",
            "typescript",
            "xml",
            "yaml",
        ] {
            assert_eq!(
                Language::from_id(id).map(|language| language.id()),
                Some(id)
            );
        }
        for (_, id) in PREFERRED {
            assert!(
                Language::all().iter().any(|language| language.id() == *id),
                "{id}"
            );
        }
    }

    #[test]
    fn every_id_leads_the_highlighter_to_its_syntax() {
        let set = two_face::syntax::extra_newlines();
        for language in &Language::all()[1..] {
            let token = match language.highlighter() {
                "csharp" => "cs",
                "make" => "Makefile",
                token => token,
            };
            let found = set
                .find_syntax_by_token(token)
                .map(|syntax| syntax.name.as_str());
            let expected = Language::from_id(language.highlighter()).map(|language| language.label);
            assert_eq!(found, expected, "{}", language.id());
        }
    }

    #[test]
    fn detects_caddyfiles() {
        for name in ["Caddyfile", "caddyfile", "Caddyfile.dev", "site.caddyfile"] {
            assert_eq!(detect(Path::new(name)).id(), "caddyfile", "{name}");
        }
        assert_eq!(detect(Path::new("Caddyfile.json")).id(), "json");
        assert_eq!(
            Language::from_id("caddyfile").map(|language| language.label()),
            Some("Caddyfile")
        );
        assert_eq!(CADDYFILE.highlighter(), "nginx");
    }

    #[test]
    fn menu_starts_with_plain_text_and_lists_the_collection() {
        let all = Language::all();
        assert_eq!(all[0], Language::PLAIN);
        assert!(all.len() > 150, "{} languages", all.len());
    }
}
