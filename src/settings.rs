//! User settings persisted as JSON in the config directory.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::files;
use crate::i18n::{UiLanguage, tr};

pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 40.0;
pub const DEFAULT_FONT_SIZE: f32 = 14.0;
const MAX_RECENT_FILES: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::System => tr("settings.system_default"),
            ThemeChoice::Light => tr("settings.light"),
            ThemeChoice::Dark => tr("settings.dark"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub ui_language: UiLanguage,
    /// Name of a color theme from the downloaded collection; `None` is the built-in pair.
    pub color_theme: Option<String>,
    pub word_wrap: bool,
    pub line_numbers: bool,
    pub show_whitespace: bool,
    pub show_sidebar: bool,
    /// Wrap tabs onto several rows instead of scrolling a single row.
    pub multiline_tabs: bool,
    pub font_size: f32,
    pub recent_files: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::System,
            ui_language: UiLanguage::System,
            color_theme: None,
            word_wrap: false,
            line_numbers: true,
            show_whitespace: false,
            show_sidebar: true,
            multiline_tabs: false,
            font_size: DEFAULT_FONT_SIZE,
            recent_files: Vec::new(),
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        files::config_dir().join("settings.json")
    }

    /// Load settings; a missing or unreadable file yields the defaults.
    pub fn load() -> Settings {
        std::fs::read(Self::path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
            .map(|mut settings| {
                settings.font_size = settings.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
                settings
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self)
            && let Err(error) = files::write_atomic(&Self::path(), &bytes)
        {
            eprintln!("flexypad: cannot save settings: {error}");
        }
    }

    /// Put `path` first in the recent list.
    pub fn remember_file(&mut self, path: PathBuf) {
        self.recent_files.retain(|recent| recent != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(MAX_RECENT_FILES);
    }

    pub fn set_font_size(&mut self, size: f32) {
        self.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"word_wrap": true}"#).unwrap();
        assert!(settings.word_wrap);
        assert!(settings.line_numbers);
        assert_eq!(settings.font_size, DEFAULT_FONT_SIZE);
    }

    #[test]
    fn recent_files_are_unique_and_bounded() {
        let mut settings = Settings::default();
        for index in 0..25 {
            settings.remember_file(PathBuf::from(format!("f{index}")));
        }
        settings.remember_file(PathBuf::from("f14"));
        assert_eq!(settings.recent_files.len(), 20);
        assert_eq!(settings.recent_files[0], PathBuf::from("f14"));
        assert_eq!(settings.recent_files[19], PathBuf::from("f5"));
        assert_eq!(
            settings
                .recent_files
                .iter()
                .filter(|p| p.as_path() == std::path::Path::new("f14"))
                .count(),
            1
        );
    }
}
