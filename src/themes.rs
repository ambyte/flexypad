//! Color themes: the gpui-kit theme collection downloaded into the config directory.
//!
//! The files live in `<config>/themes`; `ThemeRegistry::watch_dir` loads them and reloads on change,
//! so a finished download shows up in the menu without a restart.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode, ThemeRegistry};
use gpui_kit::*;
use serde::Deserialize;

use crate::files;

/// GitHub listing of the themes folder (the link the collection is published at:
/// <https://github.com/longbridge/gpui-kit/tree/main/themes>).
const LISTING_URL: &str = "https://api.github.com/repos/longbridge/gpui-kit/contents/themes";
const RAW_PREFIX: &str = "https://raw.githubusercontent.com/longbridge/gpui-kit/";
const TIMEOUT: Duration = Duration::from_secs(20);
/// One theme file is far smaller than this.
const MAX_FILE: u64 = 4 * 1024 * 1024;

fn themes_dir() -> PathBuf {
    files::config_dir().join("themes")
}

#[derive(Deserialize)]
struct ListingEntry {
    name: String,
    download_url: Option<String>,
}

/// Download every `*.json` theme of the collection. Returns how many files were saved.
/// Blocking: call from a background task.
fn download_collection() -> Result<usize, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("FlexyPad/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();

    let listing = agent
        .get(LISTING_URL)
        .call()
        .map_err(|error| error.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|error| error.to_string())?;
    let entries: Vec<ListingEntry> = serde_json::from_str(&listing)
        .map_err(|error| format!("unexpected GitHub response: {error}"))?;

    let dir = themes_dir();
    let mut saved = 0;
    for entry in entries {
        let Some(url) = entry.download_url else {
            continue;
        };
        if !is_theme_file_name(&entry.name) || !url.starts_with(RAW_PREFIX) {
            continue;
        }
        let Ok(mut response) = agent.get(&url).call() else {
            continue;
        };
        let Ok(bytes) = response
            .body_mut()
            .with_config()
            .limit(MAX_FILE)
            .read_to_vec()
        else {
            continue;
        };
        // Never write something the registry would reject later.
        if serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .is_none_or(|value| !value["themes"].is_array())
        {
            continue;
        }
        if files::write_atomic(&dir.join(&entry.name), &bytes).is_ok() {
            saved += 1;
        }
    }
    if saved == 0 {
        return Err("the listing contains no theme files".to_string());
    }
    Ok(saved)
}

fn has_theme_files() -> bool {
    std::fs::read_dir(themes_dir()).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
    })
}

/// Plain file names only: no separators, no traversal.
fn is_theme_file_name(name: &str) -> bool {
    name.ends_with(".json")
        && name.len() > ".json".len()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        && !name.contains("..")
}

/// Start loading and watching the themes directory; `name` is applied once the files are read.
///
/// When the directory holds no themes yet, the collection is downloaded in the background;
/// the watcher picks the files up as they appear. A failed attempt is retried on the next start.
pub fn watch(name: Option<String>, cx: &mut App) {
    if !has_theme_files() {
        cx.background_spawn(async {
            if let Err(error) = download_collection() {
                eprintln!("flexypad: cannot download themes: {error}");
            }
        })
        .detach();
    }
    let result = ThemeRegistry::watch_dir(themes_dir(), cx, move |cx| {
        if let Some(name) = &name {
            apply(name, cx);
        }
    });
    if let Err(error) = result {
        eprintln!("flexypad: cannot watch themes: {error}");
    }
}

/// Apply the registered theme `name`; its mode becomes the active mode. False if it is unknown.
pub fn apply(name: &str, cx: &mut App) -> bool {
    let Some(config) = ThemeRegistry::global(cx)
        .themes()
        .get(&SharedString::from(name.to_string()))
        .cloned()
    else {
        return false;
    };
    Theme::update(cx, |theme| theme.apply_config(&config));
    cx.refresh_windows();
    true
}

/// Put the built-in light and dark themes back into the mode slots, which `apply` overwrites;
/// the next `Theme::change` then loads a default theme instead of the last applied one.
pub fn reset_to_defaults(cx: &mut App) {
    let registry = ThemeRegistry::global(cx);
    let light = registry.default_light_theme().clone();
    let dark = registry.default_dark_theme().clone();
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
}

/// Registered themes of one mode, built-in defaults excluded, sorted by name.
pub fn names(mode: ThemeMode, cx: &App) -> Vec<SharedString> {
    ThemeRegistry::global(cx)
        .sorted_themes()
        .into_iter()
        .filter(|config| !config.is_default && config.mode == mode)
        .map(|config: &std::rc::Rc<ThemeConfig>| config.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn accepts_only_plain_json_names() {
        assert!(is_theme_file_name("ayu.json"));
        assert!(is_theme_file_name("macos-classic.json"));
        assert!(!is_theme_file_name("../ayu.json"));
        assert!(!is_theme_file_name("a/b.json"));
        assert!(!is_theme_file_name("README.md"));
        assert!(!is_theme_file_name(".json"));
    }
}
