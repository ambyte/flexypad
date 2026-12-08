//! Model providers through rig's registry: the vendor list for the settings, a completion model
//! for a chat, and the provider's own model list. Keys are passed explicitly, never read from
//! the environment behind the user's back.

use rig::DynModel;
use rig::catalog::Catalog;
use rig::operation::Completion;
use rig::providers::registry::{Format, ProviderConfig, ProviderId};

use super::config::{CUSTOM_VENDOR, ProviderEntry};

/// Vendors listed first in the settings; the rest follow alphabetically.
const POPULAR: [&str; 9] = [
    "openai",
    "chatgpt",
    "anthropic",
    "gemini",
    "openrouter",
    "deepseek",
    "mistral",
    "ollama",
    "llamacpp",
];
/// Vendors whose sign-in flow FlexyPad does not implement yet.
const SIGN_IN_ONLY: [&str; 1] = ["copilot"];

/// Every vendor the settings offer, popular ones first, then [`CUSTOM_VENDOR`].
pub fn vendors() -> Vec<&'static str> {
    let mut rest: Vec<&'static str> = ProviderId::all()
        .map(|id| id.vendor())
        .filter(|vendor| !POPULAR.contains(vendor) && !SIGN_IN_ONLY.contains(vendor))
        .collect();
    rest.sort_unstable();
    rest.dedup();
    POPULAR
        .into_iter()
        .filter(|vendor| ProviderId::catalog(vendor).is_some_and(|id| id.is_registered()))
        .chain(rest)
        .chain(std::iter::once(CUSTOM_VENDOR))
        .collect()
}

/// Whether the vendor works without a key (a local server).
pub fn key_optional(vendor: &str) -> bool {
    vendor == CUSTOM_VENDOR
        || ProviderId::catalog(vendor).is_some_and(|id| !id.requires_credential())
}

/// The provider's configuration with `key`, the base URL override applied.
fn configure(
    entry: &ProviderEntry,
    key: Option<String>,
) -> Result<(ProviderId, ProviderConfig), String> {
    let key = key.unwrap_or_default();
    let (id, config) = if entry.vendor == CUSTOM_VENDOR {
        let id = ProviderId::new("openai", Format::OpenAi)
            .ok_or_else(|| "the OpenAI format is not available".to_string())?;
        let config = match id.config(key) {
            // Other servers implement Chat Completions, not OpenAI's Responses API.
            Some(ProviderConfig::OpenAi(config)) => {
                ProviderConfig::OpenAi(config.with_route(rig::providers::openai::Route::Chat))
            }
            Some(config) => config,
            None => return Err("the OpenAI format is not available".to_string()),
        };
        (id, config)
    } else {
        let id = ProviderId::catalog(&entry.vendor)
            .ok_or_else(|| format!("unknown provider \"{}\"", entry.vendor))?;
        let config = id
            .config(key)
            .ok_or_else(|| format!("provider \"{}\" cannot be configured", entry.vendor))?;
        (id, config)
    };
    let config = match entry.base_url.as_deref().map(str::trim) {
        Some(url) if !url.is_empty() => config.with_base_url(url),
        _ if entry.vendor == CUSTOM_VENDOR => {
            return Err("an OpenAI-compatible server needs its address".to_string());
        }
        _ => config,
    };
    Ok((id, config))
}

/// The completion model `model` of the provider. Needs the AI runtime (it builds no
/// connection yet, but the shared HTTP client lives there).
pub fn connect(
    entry: &ProviderEntry,
    key: Option<String>,
    model: &str,
) -> Result<DynModel<Completion>, String> {
    if entry.vendor == "chatgpt" {
        let (id, config) = chatgpt_config(entry)?;
        return Ok(config.completion_model(
            model,
            super::chatgpt::transport(entry)?,
            Catalog::builtin().facts(id, model),
        ));
    }
    let (id, config) = configure(entry, key)?;
    let facts = Catalog::builtin().facts(id, model);
    Ok(config.completion_model(model, rig::rig_reqwest::shared(), facts))
}

/// The model ids the provider serves, sorted. Runs on the AI runtime.
pub async fn list_models(
    entry: &ProviderEntry,
    key: Option<String>,
) -> Result<Vec<String>, String> {
    if entry.vendor == "chatgpt" {
        chatgpt_config(entry)?;
        return super::chatgpt::list_models(entry).await;
    }
    let (_, config) = configure(entry, key)?;
    let list = match config {
        ProviderConfig::OpenAi(config) => config.client().list_models().await,
        ProviderConfig::Anthropic(config) => config.client().list_models().await,
        ProviderConfig::Gemini(config) => config.client().list_models().await,
    }
    .map_err(|error| error.to_string())?;
    let mut ids: Vec<String> = list.into_iter().map(|model| model.id).collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

fn chatgpt_config(entry: &ProviderEntry) -> Result<(ProviderId, ProviderConfig), String> {
    if entry.key != super::config::KeySource::OAuth || entry.base_url.is_some() {
        return Err("ChatGPT requires sign-in and its default endpoint".into());
    }
    // The transport replaces this non-secret placeholder before each request.
    configure(entry, Some("oauth".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::config::KeySource;

    #[core::prelude::v1::test]
    fn vendor_list_starts_with_popular_and_ends_with_custom() {
        let vendors = vendors();
        assert_eq!(vendors.first(), Some(&"openai"));
        assert_eq!(vendors.last(), Some(&CUSTOM_VENDOR));
        assert!(vendors.contains(&"anthropic"));
        assert!(vendors.contains(&"chatgpt"));
        assert!(!vendors.contains(&"copilot"));
    }

    #[core::prelude::v1::test]
    fn custom_server_needs_an_address() {
        let mut entry = ProviderEntry {
            id: "p1".into(),
            vendor: CUSTOM_VENDOR.into(),
            base_url: None,
            key: KeySource::None,
        };
        assert!(configure(&entry, None).is_err());
        entry.base_url = Some("http://localhost:8000/v1".into());
        let (_, config) = configure(&entry, None).unwrap();
        assert_eq!(config.base_url(), "http://localhost:8000/v1");
    }

    #[core::prelude::v1::test]
    fn known_vendors_configure_with_a_key() {
        let entry = ProviderEntry {
            id: "p1".into(),
            vendor: "anthropic".into(),
            base_url: None,
            key: KeySource::Stored,
        };
        let (_, config) = configure(&entry, Some("key".into())).unwrap();
        assert_eq!(config.format(), Format::Anthropic);
        assert!(!config.is_unauthenticated());
    }

    #[core::prelude::v1::test]
    fn chatgpt_requires_oauth_and_disallows_endpoint_overrides() {
        let mut entry = ProviderEntry {
            id: "p-oauth".into(),
            vendor: "chatgpt".into(),
            base_url: None,
            key: KeySource::OAuth,
        };
        let (_, config) = chatgpt_config(&entry).unwrap();
        assert_eq!(config.base_url(), "https://chatgpt.com/backend-api/codex");
        entry.base_url = Some("https://example.com".into());
        assert!(chatgpt_config(&entry).is_err());
        entry.base_url = None;
        entry.key = KeySource::Stored;
        assert!(chatgpt_config(&entry).is_err());
    }
}
