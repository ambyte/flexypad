//! Providers and models in `ai.json` (no secrets); MCP configuration in `mcp.json`.
//! Legacy MCP metadata and credential-store references are migrated without data loss.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod mcp_json;

pub use mcp_json::*;

use super::secrets;
use crate::files;

/// The two ways the agent works with its file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentMode {
    /// Answers questions; can read the file but not change it.
    #[default]
    Ask,
    /// Edits a working copy of the file; the user reviews the diff before it is saved.
    Agent,
}

/// Where a credential comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeySource {
    /// No credential (a local server).
    #[default]
    None,
    /// In the secret store under the owner's [`secret_key`](ProviderEntry::secret_key).
    Stored,
    /// A ChatGPT OAuth record in the secret store, not an API key.
    OAuth,
    /// Read from this environment variable when needed.
    Env(String),
}

impl KeySource {
    /// `env:NAME` typed into a key field means the environment variable `NAME`.
    pub fn env_reference(typed: &str) -> Option<String> {
        typed
            .trim()
            .strip_prefix("env:")
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
    }

    /// The credential's value. Blocks on the secret store; call off the UI thread.
    pub fn resolve(&self, secret_key: &str) -> Result<Option<String>, String> {
        match self {
            KeySource::None | KeySource::OAuth => Ok(None),
            KeySource::Stored => secrets::get(secret_key),
            KeySource::Env(name) => Ok(std::env::var(name).ok().filter(|value| !value.is_empty())),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderEntry {
    /// Stable id, the key of its models and of its secret.
    pub id: String,
    /// A rig vendor name (`openai`, `anthropic`, `ollama`, ...) or [`CUSTOM_VENDOR`].
    pub vendor: String,
    /// Overrides the vendor's address (a proxy, a local server); required for a custom one.
    pub base_url: Option<String>,
    pub key: KeySource,
}

/// An OpenAI-compatible server rig has no preset for (vLLM, LM Studio, a gateway).
pub const CUSTOM_VENDOR: &str = "openai-compatible";

impl ProviderEntry {
    pub fn secret_key(&self) -> String {
        format!("provider/{}", self.id)
    }

    /// Name shown in lists: the vendor, with the address for a custom server.
    pub fn label(&self) -> String {
        match &self.base_url {
            Some(url) if self.vendor == CUSTOM_VENDOR => url.clone(),
            Some(url) => format!("{} ({url})", self.vendor),
            None if self.vendor == "chatgpt" => "ChatGPT (Codex)".into(),
            None => self.vendor.clone(),
        }
    }
}

/// A model offered in the chat's model menu.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelEntry {
    /// The [`ProviderEntry::id`] serving it.
    pub provider: String,
    /// The model id as the provider names it.
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub transport: McpTransport,
    /// Values from mcp.json; never copied into ai.json.
    #[serde(skip)]
    pub values: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpTransport {
    /// A local process speaking MCP over stdin/stdout.
    Stdio {
        command: String,
        args: Vec<String>,
        /// Names of environment variables; their values are secrets.
        env: Vec<String>,
    },
    /// A remote server (streamable HTTP).
    Http {
        url: String,
        /// Names of HTTP headers; their values are secrets.
        headers: Vec<String>,
    },
}

impl McpServer {
    pub fn env_secret_key(&self, name: &str) -> String {
        format!("mcp/{}/env/{name}", self.id)
    }

    pub fn header_secret_key(&self, name: &str) -> String {
        format!("mcp/{}/header/{name}", self.id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub providers: Vec<ProviderEntry>,
    pub models: Vec<ModelEntry>,
    pub default_model: Option<ModelEntry>,
    pub default_mode: AgentMode,
    pub mcp_servers: Vec<McpServer>,
    /// The user agreed to keep secrets in `secrets.json` when the system store is unavailable.
    pub file_secrets: bool,
    /// Counter behind generated ids.
    pub next_id: u64,
}

impl AiSettings {
    fn path() -> PathBuf {
        files::config_dir().join("ai.json")
    }

    /// Load the settings; a missing or unreadable file yields the defaults.
    pub fn load() -> AiSettings {
        let mut settings = std::fs::read(Self::path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<AiSettings>(&bytes).ok())
            .unwrap_or_default();
        secrets::allow_file(settings.file_secrets);
        match std::fs::read_to_string(mcp_path()) {
            Ok(text) => match parse_mcp_json(&text, &mut settings) {
                Ok(servers) => settings.mcp_servers = servers.into_iter().map(|(s, _)| s).collect(),
                Err(error) => {
                    eprintln!("flexypad: cannot load MCP configuration: {error}");
                    settings.mcp_servers.clear();
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                eprintln!("flexypad: cannot read MCP configuration: {error}");
                settings.mcp_servers.clear();
            }
        }
        settings
    }

    /// The bytes [`write`](Self::write) stores; serialized on the UI thread, written elsewhere.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        serde_json::to_vec_pretty(self).ok()
    }

    /// Write settings serialized as `version`; a write that lost the race to a newer version
    /// is skipped, so the file never goes back to older settings.
    pub fn write(version: u64, bytes: &[u8]) {
        static WRITTEN: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
        let mut written = WRITTEN.lock().unwrap_or_else(|poison| poison.into_inner());
        if version < *written {
            return;
        }
        *written = version;
        if let Err(error) = files::write_atomic(&Self::path(), bytes) {
            eprintln!("flexypad: cannot save AI settings: {error}");
        }
    }

    /// Whether the chat can run: at least one model is chosen.
    pub fn is_configured(&self) -> bool {
        !self.models.is_empty()
    }

    pub fn allocate_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderEntry> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    /// The model a new chat starts with: the default if it is still offered, else the first.
    pub fn initial_model(&self) -> Option<ModelEntry> {
        self.default_model
            .as_ref()
            .filter(|model| self.models.contains(model))
            .or_else(|| self.models.first())
            .cloned()
    }

    /// Remove a provider and the models it served.
    pub fn remove_provider(&mut self, id: &str) -> Option<ProviderEntry> {
        let index = self.providers.iter().position(|p| p.id == id)?;
        self.models.retain(|model| model.provider != id);
        if self
            .default_model
            .as_ref()
            .is_some_and(|model| model.provider == id)
        {
            self.default_model = None;
        }
        Some(self.providers.remove(index))
    }

    pub fn toggle_model(&mut self, model: ModelEntry) {
        if let Some(index) = self.models.iter().position(|m| *m == model) {
            self.models.remove(index);
            if self.default_model.as_ref() == Some(&model) {
                self.default_model = None;
            }
        } else {
            self.models.push(model);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn missing_fields_fall_back_to_defaults() {
        let settings: AiSettings = serde_json::from_str(r#"{"models": []}"#).unwrap();
        assert!(!settings.is_configured());
        assert_eq!(settings.default_mode, AgentMode::Ask);
    }

    #[core::prelude::v1::test]
    fn env_reference_is_recognized() {
        assert_eq!(
            KeySource::env_reference(" env:OPENAI_API_KEY "),
            Some("OPENAI_API_KEY".to_string())
        );
        assert_eq!(KeySource::env_reference("sk-123"), None);
        assert_eq!(KeySource::env_reference("env:"), None);
    }

    #[core::prelude::v1::test]
    fn removing_a_provider_drops_its_models() {
        let mut settings = AiSettings::default();
        for id in ["p1", "p2"] {
            settings.providers.push(ProviderEntry {
                id: id.into(),
                vendor: "openai".into(),
                base_url: None,
                key: KeySource::Stored,
            });
            settings.models.push(ModelEntry {
                provider: id.into(),
                model: "m".into(),
            });
        }
        settings.default_model = settings.models.first().cloned();
        settings.remove_provider("p1");
        assert_eq!(settings.models.len(), 1);
        assert_eq!(settings.default_model, None);
        assert_eq!(settings.initial_model().unwrap().provider, "p2");
    }

    #[core::prelude::v1::test]
    fn initial_model_uses_only_an_offered_default() {
        let first = ModelEntry {
            provider: "p1".into(),
            model: "first".into(),
        };
        let preferred = ModelEntry {
            provider: "p1".into(),
            model: "preferred".into(),
        };
        let mut settings = AiSettings {
            models: vec![first.clone(), preferred.clone()],
            default_model: Some(preferred.clone()),
            ..AiSettings::default()
        };
        assert_eq!(settings.initial_model(), Some(preferred));
        settings.models.pop();
        assert_eq!(settings.initial_model(), Some(first));
        settings.models.clear();
        assert_eq!(settings.initial_model(), None);
    }
}
