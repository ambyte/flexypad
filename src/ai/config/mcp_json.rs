//! MCP JSON parsing, normalization, migration and persistence.

use std::path::{Path, PathBuf};

use super::{AiSettings, McpServer, McpTransport};
use crate::files;

/// An imported server and the secrets to store for it, as `(secret key, value)`.
pub type ImportedServer = (McpServer, Vec<(String, String)>);

/// Parse `mcpServers` JSON as Cursor, Claude Desktop and VS Code write it: either the object
/// with that key or the map itself. Returns the servers with the secret values to store.
pub fn parse_mcp_json(
    text: &str,
    settings: &mut AiSettings,
) -> Result<Vec<ImportedServer>, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    parse_mcp_value(&value, settings)
}

fn server_map(
    value: &serde_json::Value,
) -> Result<&serde_json::Map<String, serde_json::Value>, String> {
    value
        .get("mcpServers")
        .or_else(|| value.get("servers"))
        .unwrap_or(value)
        .as_object()
        .ok_or_else(|| "expected an object of servers".to_string())
}

fn parse_mcp_value(
    value: &serde_json::Value,
    settings: &mut AiSettings,
) -> Result<Vec<ImportedServer>, String> {
    let map = server_map(value)?;
    let mut servers = Vec::new();
    for (name, entry) in map {
        if name.trim().is_empty() || !entry.is_object() {
            return Err(format!("invalid server \"{name}\""));
        }
        for field in ["command", "url"] {
            if entry.get(field).is_some_and(|v| !v.is_string()) {
                return Err(format!("{name}.{field} must be a string"));
            }
        }
        if entry.get("command").is_some() && entry.get("url").is_some() {
            return Err(format!(
                "{name} must specify either command or url, not both"
            ));
        }
        let id = settings
            .mcp_servers
            .iter()
            .find(|s| s.name == *name)
            .map(|s| s.id.clone())
            .unwrap_or_else(|| settings.allocate_id("m"));
        let strings = |field: &str| -> Result<Vec<(String, String)>, String> {
            let Some(value) = entry.get(field) else {
                return Ok(Vec::new());
            };
            let object = value
                .as_object()
                .ok_or_else(|| format!("{name}.{field} must be an object"))?;
            object
                .iter()
                .map(|(key, value)| {
                    value
                        .as_str()
                        .map(|value| (key.clone(), value.to_string()))
                        .ok_or_else(|| format!("{name}.{field}.{key} must be a string"))
                })
                .collect()
        };
        let (transport, values) = if let Some(url) = entry.get("url").and_then(|url| url.as_str()) {
            if url.trim().is_empty() {
                return Err(format!("{name}.url must not be empty"));
            }
            let headers = strings("headers")?;
            (
                McpTransport::Http {
                    url: url.to_string(),
                    headers: headers.iter().map(|(name, _)| name.clone()).collect(),
                },
                headers,
            )
        } else if let Some(command) = entry.get("command").and_then(|c| c.as_str()) {
            if command.trim().is_empty() {
                return Err(format!("{name}.command must not be empty"));
            }
            let args = match entry.get("args") {
                None => Vec::new(),
                Some(value) => value
                    .as_array()
                    .ok_or_else(|| format!("{name}.args must be an array"))?
                    .iter()
                    .map(|arg| {
                        arg.as_str()
                            .map(str::to_string)
                            .ok_or_else(|| format!("{name}.args must contain only strings"))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            };
            let env = strings("env")?;
            (
                McpTransport::Stdio {
                    command: command.to_string(),
                    args,
                    env: env.iter().map(|(name, _)| name.clone()).collect(),
                },
                env,
            )
        } else {
            return Err(format!(
                "server \"{name}\" has neither \"command\" nor \"url\""
            ));
        };
        if entry.get("disabled").is_some_and(|v| !v.is_boolean()) {
            return Err(format!("{name}.disabled must be a boolean"));
        }
        let enabled = !entry
            .get("disabled")
            .and_then(|disabled| disabled.as_bool())
            .unwrap_or(false);
        let server = McpServer {
            id,
            name: name.clone(),
            enabled,
            transport,
            values,
        };
        let secret_pairs = server
            .values
            .iter()
            .map(|(name, value)| {
                let key = match &server.transport {
                    McpTransport::Stdio { .. } => server.env_secret_key(name),
                    McpTransport::Http { .. } => server.header_secret_key(name),
                };
                (key, value.clone())
            })
            .collect();
        servers.push((server, secret_pairs));
    }
    Ok(servers)
}

pub fn mcp_path() -> PathBuf {
    files::config_dir().join("mcp.json")
}

/// The editor always retains the outer configuration structure, without sample servers.
pub const MCP_TEMPLATE: &str = r#"{
  "mcpServers": {

  }
}"#;

pub fn mcp_editor_text(text: &str) -> String {
    let value = serde_json::from_str::<serde_json::Value>(text).ok();
    if text.trim().is_empty()
        || value.as_ref() == Some(&serde_json::json!({}))
        || value.as_ref() == Some(&serde_json::json!({"mcpServers": {}}))
    {
        MCP_TEMPLATE.to_string()
    } else {
        text.to_string()
    }
}

/// Export legacy servers, resolving credentials off the UI thread.
pub fn export_mcp_json(servers: &[McpServer]) -> Result<String, String> {
    let mut map = serde_json::Map::new();
    for server in servers {
        let resolved = crate::ai::mcp::ResolvedServer::resolve(server)?;
        let values: serde_json::Map<String, serde_json::Value> = resolved
            .secrets
            .into_iter()
            .map(|(name, value)| (name, value.into()))
            .collect();
        let mut entry = match &server.transport {
            McpTransport::Stdio { command, args, .. } => {
                serde_json::json!({"command": command, "args": args})
            }
            McpTransport::Http { url, .. } => serde_json::json!({"url": url}),
        };
        if !values.is_empty() {
            let field = match &server.transport {
                McpTransport::Stdio { .. } => "env",
                McpTransport::Http { .. } => "headers",
            };
            entry[field] = values.into();
        }
        if !server.enabled {
            entry["disabled"] = true.into();
        }
        if map.insert(server.name.clone(), entry).is_some() {
            return Err(format!("duplicate MCP server name: {}", server.name));
        }
    }
    serde_json::to_string_pretty(&serde_json::json!({"mcpServers": map})).map_err(|e| e.to_string())
}

static MCP_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Read the authoritative file, or migrate old servers once. Never overwrite an existing file.
/// Called on a background thread; failures preserve both the old settings and credentials.
pub fn read_or_migrate_mcp(servers: &[McpServer]) -> Result<String, String> {
    read_or_migrate_mcp_at(&mcp_path(), servers)
}

fn read_or_migrate_mcp_at(path: &Path, servers: &[McpServer]) -> Result<String, String> {
    let _guard = MCP_WRITE.lock().unwrap_or_else(|p| p.into_inner());
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if servers.is_empty() {
                return Ok(MCP_TEMPLATE.to_string());
            }
            let text = export_mcp_json(servers)?;
            files::write_atomic(path, text.as_bytes()).map_err(|e| e.to_string())?;
            Ok(text)
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Validate before touching disk, preserve extension fields, and always write mcpServers.
/// Returns the normalized text and runtime settings only after the atomic write succeeds.
pub fn save_mcp_json(text: &str, settings: AiSettings) -> Result<(String, AiSettings), String> {
    save_mcp_json_at(&mcp_path(), text, settings)
}

fn save_mcp_json_at(
    path: &Path,
    text: &str,
    mut settings: AiSettings,
) -> Result<(String, AiSettings), String> {
    let text = mcp_editor_text(text);
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let servers = parse_mcp_value(&value, &mut settings)?;
    let map = server_map(&value)?;
    let normalized = serde_json::to_string_pretty(&serde_json::json!({"mcpServers": map}))
        .map_err(|e| e.to_string())?;
    let normalized = mcp_editor_text(&normalized);
    let _guard = MCP_WRITE.lock().unwrap_or_else(|p| p.into_inner());
    files::write_atomic(path, normalized.as_bytes()).map_err(|e| e.to_string())?;
    settings.mcp_servers = servers.into_iter().map(|(server, _)| server).collect();
    Ok((normalized, settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MCP_CONFIG: &str =
        r#"{"mcpServers":{"ddg-search":{"command":"uvx","args":["duckduckgo-mcp-server"]}}}"#;

    #[core::prelude::v1::test]
    fn mcp_wrappers_preserve_precedence_ids_and_values() {
        for wrapper in ["mcpServers", "servers"] {
            let text = format!(
                r#"{{"{wrapper}":{{"local":{{"command":"uvx","env":{{"TOKEN":"secrettoken"}}}}}}}}"#
            );
            let mut settings = AiSettings::default();
            let (server, secrets) = parse_mcp_json(&text, &mut settings).unwrap().remove(0);
            assert_eq!(server.values, [("TOKEN".into(), "secrettoken".into())]);
            assert_eq!(
                secrets,
                [(server.env_secret_key("TOKEN"), "secrettoken".into())]
            );
            settings.mcp_servers.push(server.clone());
            let next_id = settings.next_id;
            let reparsed = parse_mcp_json(&text, &mut settings).unwrap();
            assert_eq!(reparsed[0].0, server);
            assert_eq!(settings.next_id, next_id);
        }
        let text = r#"{"mcpServers":{},"servers":{"ignored":{"command":"uvx"}}}"#;
        assert!(
            parse_mcp_json(text, &mut AiSettings::default())
                .unwrap()
                .is_empty()
        );
        let text = r#"{"mcpServers":null,"servers":{}}"#;
        assert_eq!(
            parse_mcp_json(text, &mut AiSettings::default()).unwrap_err(),
            "expected an object of servers"
        );
    }

    #[core::prelude::v1::test]
    fn mcp_invalid_fields_keep_error_order_and_id_allocation() {
        let mut settings = AiSettings::default();
        let text = r#"{"x":{"command":"uvx","env":{"TOKEN":1},"disabled":"yes"}}"#;
        assert_eq!(
            parse_mcp_json(text, &mut settings).unwrap_err(),
            "x.env.TOKEN must be a string"
        );
        assert_eq!(settings.next_id, 1);
        let text = r#"{"x":{"command":"uvx","url":"https://example.com"}}"#;
        assert_eq!(
            parse_mcp_json(text, &mut settings).unwrap_err(),
            "x must specify either command or url, not both"
        );
        assert_eq!(settings.next_id, 1);
    }

    #[core::prelude::v1::test]
    fn parses_mcp_servers_json_with_secrets() {
        let mut settings = AiSettings::default();
        let json = r#"{"mcpServers": {
            "files": {"command": "npx", "args": ["-y", "server"], "env": {"TOKEN": "t"}},
            "remote": {"url": "https://example.com/mcp", "headers": {"Authorization": "Bearer x"}}
        }}"#;
        let servers = parse_mcp_json(json, &mut settings).unwrap();
        assert_eq!(servers.len(), 2);
        let (files, secrets) = servers.iter().find(|(s, _)| s.name == "files").unwrap();
        assert!(
            matches!(&files.transport, McpTransport::Stdio { command, args, env }
            if command == "npx" && args.len() == 2 && env == &["TOKEN".to_string()])
        );
        assert_eq!(secrets[0].0, files.env_secret_key("TOKEN"));
        assert_eq!(secrets[0].1, "t");
        let (remote, secrets) = servers.iter().find(|(s, _)| s.name == "remote").unwrap();
        assert_eq!(secrets[0].0, remote.header_secret_key("Authorization"));
    }

    #[core::prelude::v1::test]
    fn mcp_template_contains_no_servers_and_survives_clearing() {
        let mut settings = AiSettings::default();
        let servers = parse_mcp_json(MCP_TEMPLATE, &mut settings).unwrap();
        assert!(servers.is_empty());
        assert!(settings.mcp_servers.is_empty());
        for cleared in ["", "  \n", "{}", r#"{"mcpServers":{}}"#] {
            assert_eq!(mcp_editor_text(cleared), MCP_TEMPLATE);
        }
        assert_eq!(mcp_editor_text(MCP_CONFIG), MCP_CONFIG);
    }

    #[core::prelude::v1::test]
    fn mcp_json_round_trip_preserves_values_and_disabled_servers() {
        let mut settings = AiSettings::default();
        let text = r#"{"mcpServers":{"local":{"command":"uvx","args":["server"],"env":{"TOKEN":"secrettoken"},"disabled":true},"remote":{"url":"https://example.com/mcp","headers":{"Authorization":"Bearer x"}}}}"#;
        settings.mcp_servers = parse_mcp_json(text, &mut settings)
            .unwrap()
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        let exported = export_mcp_json(&settings.mcp_servers).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&exported).unwrap(),
            serde_json::from_str::<serde_json::Value>(text).unwrap()
        );
        let ids: Vec<_> = settings.mcp_servers.iter().map(|s| s.id.clone()).collect();
        let reparsed = parse_mcp_json(&exported, &mut settings).unwrap();
        assert_eq!(
            ids,
            reparsed
                .iter()
                .map(|(s, _)| s.id.clone())
                .collect::<Vec<_>>()
        );
        assert!(
            !String::from_utf8(settings.to_bytes().unwrap())
                .unwrap()
                .contains("secrettoken")
        );
    }

    #[core::prelude::v1::test]
    fn mcp_json_rejects_malformed_fields() {
        for text in [
            r#"{"mcpServers":[]}"#,
            r#"{"mcpServers":{"x":{"command":""}}}"#,
            r#"{"mcpServers":{"x":{"command":"uvx","args":[1]}}}"#,
            r#"{"mcpServers":{"x":{"command":"uvx","env":{"A":1}}}}"#,
            r#"{"mcpServers":{"x":{"url":"https://example.com","disabled":"true"}}}"#,
            r#"{"mcpServers":{"x":{"url":42,"command":"uvx"}}}"#,
            r#"{"mcpServers":{"x":{"url":"https://example.com","command":"uvx"}}}"#,
        ] {
            assert!(
                parse_mcp_json(text, &mut AiSettings::default()).is_err(),
                "{text}"
            );
        }
        assert!(
            parse_mcp_json(r#"{"mcpServers":{}}"#, &mut AiSettings::default())
                .unwrap()
                .is_empty()
        );
    }

    struct McpTestDir(PathBuf);

    impl McpTestDir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nonce = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "flexypad-mcp-{}-{nonce}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self) -> PathBuf {
            self.0.join("mcp.json")
        }
    }

    impl Drop for McpTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[core::prelude::v1::test]
    fn mcp_save_reload_replace_and_invalid_save_preserve_disk() {
        let dir = McpTestDir::new();
        let path = dir.file();
        assert_eq!(read_or_migrate_mcp_at(&path, &[]).unwrap(), MCP_TEMPLATE);
        assert!(!path.exists());
        let (text, settings) = save_mcp_json_at(&path, MCP_CONFIG, AiSettings::default()).unwrap();
        assert_eq!(read_or_migrate_mcp_at(&path, &[]).unwrap(), text);
        assert_eq!(settings.mcp_servers.len(), 1);
        let (_, settings) = save_mcp_json_at(&path, &text, settings).unwrap();
        assert_eq!(settings.mcp_servers.len(), 1);
        let before = std::fs::read(&path).unwrap();
        assert!(save_mcp_json_at(&path, "{bad", settings.clone()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let (_, empty) = save_mcp_json_at(&path, "", settings).unwrap();
        assert!(empty.mcp_servers.is_empty());
        let loaded = read_or_migrate_mcp_at(&path, &[]).unwrap();
        assert_eq!(loaded, MCP_TEMPLATE);
        assert!(
            parse_mcp_json(&loaded, &mut AiSettings::default())
                .unwrap()
                .is_empty()
        );
    }

    #[core::prelude::v1::test]
    fn mcp_migration_never_overwrites_existing_configuration() {
        let dir = McpTestDir::new();
        let path = dir.file();
        let servers: Vec<_> = parse_mcp_json(MCP_CONFIG, &mut AiSettings::default())
            .unwrap()
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        let migrated = read_or_migrate_mcp_at(&path, &servers).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), migrated);
        std::fs::write(&path, "invalid but user-owned JSON").unwrap();
        assert_eq!(
            read_or_migrate_mcp_at(&path, &servers).unwrap(),
            "invalid but user-owned JSON"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "invalid but user-owned JSON"
        );
    }

    #[core::prelude::v1::test]
    fn mcp_save_keeps_extension_fields_and_reports_io_errors() {
        let dir = McpTestDir::new();
        let text = r#"{"custom":{"command":"uvx","customOption":{"enabled":true}}}"#;
        let (saved, _) = save_mcp_json_at(&dir.file(), text, AiSettings::default()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            value["mcpServers"]["custom"]["customOption"]["enabled"],
            true
        );
        assert!(save_mcp_json_at(&dir.0, text, AiSettings::default()).is_err());
    }
}
