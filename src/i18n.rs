//! Interface languages, switchable at runtime.
//!
//! All texts live in `locales/<lang>.json` (flat `key -> text` maps embedded in the binary).
//! Code refers to a text only by its key: `tr("menu.save")` for plain texts and
//! `t!("opening.binary", name = name)` for texts with `{name}` placeholders. A key missing
//! in the current language falls back to English, then to the key itself.
//!
//! The current language is a process-wide setting because it is read from places without
//! access to the view (labels of enums, error messages built on background threads).
//! To add a language: add a `locales/<code>.json`, a `Lang` variant and a `UiLanguage` choice.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

type Table = HashMap<String, String>;

const LOCALES: [&str; 12] = [
    include_str!("../locales/en.json"),
    include_str!("../locales/ru.json"),
    include_str!("../locales/it.json"),
    include_str!("../locales/es.json"),
    include_str!("../locales/fr.json"),
    include_str!("../locales/de.json"),
    include_str!("../locales/pt-BR.json"),
    include_str!("../locales/uk.json"),
    include_str!("../locales/pl.json"),
    include_str!("../locales/ja.json"),
    include_str!("../locales/zh-CN.json"),
    include_str!("../locales/ko.json"),    
];

/// A concrete interface language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    En,
    Ru,
    It,
    Es,
    Fr,
    De,
    PtBr,
    Uk,
    Pl,
    Ja,
    ZhCn,
    Ko,    
}

impl Lang {
    fn from_locale(locale: &str) -> Self {
        let primary = locale.split(['-', '_', '.', '@']).next().unwrap_or("");
        match primary.to_ascii_lowercase().as_str() {
            "ru" => Self::Ru,
            "it" => Self::It,
            "es" => Self::Es,
            "fr" => Self::Fr,
            "de" => Self::De,
            "pt" => Self::PtBr,
            "uk" => Self::Uk,
            "pl" => Self::Pl,
            "ja" => Self::Ja,
            "zh" => Self::ZhCn,
            "ko" => Self::Ko,            
            _ => Self::En,
        }
    }

    /// Locale code understood by the gpui-kit components (search panel and the like).
    fn component_locale(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::It => "it",
            Lang::PtBr => "pt-BR",
            Lang::Ja => "ja",
            Lang::ZhCn => "zh-CN",
            // gpui-component 0.10 does not ship these translations yet.
            Lang::En | Lang::Fr | Lang::De | Lang::Uk | Lang::Pl | Lang::Ko | Lang::Es => "en",
        }
    }

    fn table(self) -> &'static Table {
        table(self as usize)
    }
}

/// The user's choice in the settings; `System` follows the operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UiLanguage {
    #[default]
    System,
    English,
    Russian,
    Italian,
    Spanish,
    French,
    German,
    Portuguese,
    Ukrainian,
    Polish,
    Japanese,
    Chinese,
    Korean,    
}

impl UiLanguage {
    pub const ALL: [UiLanguage; 13] = [
        Self::System,
        Self::English,
        Self::Russian,
        Self::Italian,
        Self::Spanish,
        Self::French,
        Self::German,
        Self::Portuguese,
        Self::Ukrainian,
        Self::Polish,
        Self::Japanese,
        Self::Chinese,
        Self::Korean,        
    ];

    /// Language names are not translated: each one is written in its own language,
    /// so that it can always be found.
    pub fn label(self) -> &'static str {
        match self {
            UiLanguage::System => tr("settings.system_default"),
            UiLanguage::English => "English",
            UiLanguage::Russian => "Русский",
            UiLanguage::Italian => "Italiano",
            UiLanguage::Spanish => "Español",
            UiLanguage::French => "Français",
            UiLanguage::German => "Deutsch",
            UiLanguage::Portuguese => "Português (Brasil)",
            UiLanguage::Ukrainian => "Українська",
            UiLanguage::Polish => "Polski",
            UiLanguage::Japanese => "日本語",
            UiLanguage::Chinese => "简体中文",
            UiLanguage::Korean => "한국어",            
        }
    }

    pub fn resolve(self) -> Lang {
        match self {
            UiLanguage::English => Lang::En,
            UiLanguage::Russian => Lang::Ru,
            UiLanguage::Italian => Lang::It,
            UiLanguage::Spanish => Lang::Es,
            UiLanguage::French => Lang::Fr,
            UiLanguage::German => Lang::De,
            UiLanguage::Portuguese => Lang::PtBr,
            UiLanguage::Ukrainian => Lang::Uk,
            UiLanguage::Polish => Lang::Pl,
            UiLanguage::Japanese => Lang::Ja,
            UiLanguage::Chinese => Lang::ZhCn,
            UiLanguage::Korean => Lang::Ko,            
            UiLanguage::System => {
                sys_locale::get_locale().map_or(Lang::En, |locale| Lang::from_locale(&locale))
            }
        }
    }
}

const EN: u8 = 0;

static CURRENT: AtomicU8 = AtomicU8::new(EN);
// Parse only languages actually used, rather than allocating all translations at startup.
static TABLES: [OnceLock<Table>; LOCALES.len()] = [const { OnceLock::new() }; LOCALES.len()];

fn parse(json: &str) -> Table {
    serde_json::from_str(json).expect("locale file is a flat JSON object of strings")
}

fn table(index: usize) -> &'static Table {
    TABLES[index].get_or_init(|| parse(LOCALES[index]))
}

/// Make `choice` the interface language of the whole process, components included.
pub fn apply(choice: UiLanguage) {
    let lang = choice.resolve();
    CURRENT.store(lang as u8, Ordering::Relaxed);
    gpui_kit::component::set_locale(lang.component_locale());
}

/// The text for `key` in the current language.
pub fn tr(key: &'static str) -> &'static str {
    let current = table(CURRENT.load(Ordering::Relaxed) as usize);
    current
        .get(key)
        .or_else(|| Lang::En.table().get(key))
        .map_or(key, String::as_str)
}

/// The text for `key` with every `{name}` replaced by the matching argument.
/// Unknown placeholders stay as written; values are never searched for placeholders.
pub fn format(key: &'static str, args: &[(&str, &dyn Display)]) -> String {
    let template = tr(key);
    let mut result = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let name = &after[..end];
                match args.iter().find(|(arg, _)| *arg == name) {
                    Some((_, value)) => result.push_str(&value.to_string()),
                    None => result.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            None => {
                result.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    result.push_str(rest);
    result
}

/// `t!("key", name = value, ...)`: a text with placeholders, as a `String`.
macro_rules! t {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::format($key, &[$((stringify!($name), &($value) as &dyn ::std::fmt::Display)),*])
    };
}
pub(crate) use t;

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(text: &str) -> Vec<String> {
        let mut found: Vec<String> = text
            .split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}').map(|(name, _)| name.to_string()))
            .collect();
        found.sort();
        found
    }

    #[core::prelude::v1::test]
    fn languages_have_the_same_keys_and_placeholders() {
        let en = Lang::En.table();
        for choice in UiLanguage::ALL.into_iter().skip(1) {
            let other = choice.resolve().table();
            assert_eq!(en.len(), other.len(), "key count for {choice:?}");
            for (key, text) in en {
                let translated = other.get(key).unwrap_or_else(|| {
                    panic!("key {key} is missing for {choice:?}");
                });
                assert!(!translated.trim().is_empty(), "empty {key} for {choice:?}");
                assert_eq!(
                    placeholders(text),
                    placeholders(translated),
                    "placeholders of {key} for {choice:?}"
                );
            }
        }
    }

    #[core::prelude::v1::test]
    fn every_key_used_in_the_sources_exists() {
        fn visit(dir: &std::path::Path, keys: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    visit(&path, keys);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for marker in ["tr(\"", "t!(\""] {
                        for (index, _) in text.match_indices(marker) {
                            // `str(` and friends: the marker must start a word.
                            let word_start = text[..index]
                                .chars()
                                .next_back()
                                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
                            if !word_start || path.ends_with("i18n.rs") {
                                continue;
                            }
                            let tail = &text[index + marker.len()..];
                            keys.push(tail[..tail.find('"').unwrap()].to_string());
                        }
                    }
                }
            }
        }
        let mut keys = Vec::new();
        visit(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut keys,
        );
        assert!(!keys.is_empty());
        let en = Lang::En.table();
        for key in keys {
            assert!(en.contains_key(&key), "key {key} is used but not defined");
        }
    }

    #[core::prelude::v1::test]
    fn placeholders_are_replaced_in_one_pass() {
        CURRENT.store(EN, Ordering::Relaxed);
        let text = t!("saving.saved_name", name = "{name} {x}");
        assert_eq!(text, "Saved: {name} {x}");
    }

    #[core::prelude::v1::test]
    fn explicit_choice_does_not_depend_on_the_system() {
        for (index, choice) in UiLanguage::ALL.into_iter().skip(1).enumerate() {
            assert_eq!(choice.resolve() as usize, index, "{choice:?}");
            assert!(!choice.label().is_empty());
        }
    }

    #[core::prelude::v1::test]
    fn system_locales_resolve_by_primary_language() {
        for (locale, expected) in [
            ("en-US", Lang::En),
            ("ru_RU.UTF-8", Lang::Ru),
            ("it-IT", Lang::It),
            ("fr-CA", Lang::Fr),
            ("DE_de", Lang::De),
            ("pt-BR", Lang::PtBr),
            ("pt_PT.UTF-8", Lang::PtBr),
            ("uk-UA", Lang::Uk),
            ("pl_PL", Lang::Pl),
            ("ja-JP", Lang::Ja),
            ("zh-Hans-CN", Lang::ZhCn),
            ("zh_TW", Lang::ZhCn),
            ("ko-KR", Lang::Ko),
            ("fr_FR@euro", Lang::Fr),
            ("es-ES", Lang::Es),
            ("es-MX", Lang::Es),
            ("ES_ar.UTF-8", Lang::Es),
            ("nl-NL", Lang::En),
            ("rubbish", Lang::En),
            ("", Lang::En),
        ] {
            assert_eq!(Lang::from_locale(locale), expected, "{locale}");
        }
    }

    #[core::prelude::v1::test]
    fn language_choices_round_trip_in_settings() {
        for choice in UiLanguage::ALL {
            let settings = crate::settings::Settings {
                ui_language: choice,
                ..Default::default()
            };
            let json = serde_json::to_string(&settings).unwrap();
            let restored: crate::settings::Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(restored.ui_language, choice);
        }
        assert_eq!(
            serde_json::to_string(&UiLanguage::English).unwrap(),
            "\"English\""
        );
        assert_eq!(
            serde_json::to_string(&UiLanguage::Russian).unwrap(),
            "\"Russian\""
        );
    }

    #[core::prelude::v1::test]
    fn component_locales_match_shipped_translations() {
        for (lang, locale) in [
            (Lang::En, "en"),
            (Lang::Ru, "ru"),
            (Lang::It, "it"),
            (Lang::Es, "en"),
            (Lang::PtBr, "pt-BR"),
            (Lang::Ja, "ja"),
            (Lang::ZhCn, "zh-CN"),
            (Lang::Fr, "en"),
            (Lang::De, "en"),
            (Lang::Uk, "en"),
            (Lang::Pl, "en"),
            (Lang::Ko, "en"),            
        ] {
            assert_eq!(lang.component_locale(), locale);
        }
    }

    #[core::prelude::v1::test]
    fn missing_field_defaults_to_system() {
        let settings: crate::settings::Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.ui_language, UiLanguage::System);
    }
}
