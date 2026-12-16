//! MCP servers: connections shared by every chat, kept open between runs and reopened when a
//! server's settings change. Everything here runs on the AI runtime: rmcp's child processes
//! must be created and dropped inside it.
//!
//! Platform details handled here: on Windows a command such as `npx` is a `.cmd` file found
//! through `PATHEXT`, and servers start without a console window inside a job object that
//! ends their whole process tree; on macOS and Linux an app started from the desktop does not
//! see the PATH of the user's shell, so it is read once from a login shell, and servers run in
//! their own process group.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use rig::tool::DynamicTool;
use rig::tool::rmcp::McpConnection;
use rmcp::ServiceExt as _;
use tokio::sync::Mutex;

use super::config::{McpServer, McpTransport};

/// Starting a server (an `npx` download included) and listing its tools.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);

/// A server with its secrets read from the store.
#[derive(Clone)]
pub struct ResolvedServer {
    pub server: McpServer,
    pub secrets: Vec<(String, String)>,
}

impl ResolvedServer {
    /// Read the server's secrets. Blocks on the secret store.
    pub fn resolve(server: &McpServer) -> Result<Self, String> {
        let names = match &server.transport {
            McpTransport::Stdio { env, .. } => env
                .iter()
                .map(|name| (name.clone(), server.env_secret_key(name)))
                .collect::<Vec<_>>(),
            McpTransport::Http { headers, .. } => headers
                .iter()
                .map(|name| (name.clone(), server.header_secret_key(name)))
                .collect(),
        };
        let mut secrets = Vec::with_capacity(names.len());
        for (name, key) in names {
            let value = match server.values.iter().find(|(n, _)| *n == name) {
                Some((_, value)) => value.clone(),
                None => super::secrets::get(&key)?.unwrap_or_default(),
            };
            secrets.push((name, value));
        }
        Ok(Self {
            server: server.clone(),
            secrets,
        })
    }

    /// Identifies what the connection was made with; a change reconnects.
    fn fingerprint(&self) -> String {
        format!(
            "{:?}|{:?}",
            self.server.transport,
            self.secrets
                .iter()
                .map(|(name, value)| (name, crate::document::text_hash(value)))
                .collect::<Vec<_>>()
        )
    }
}

struct Live {
    fingerprint: String,
    connection: McpConnection,
}

fn hub() -> &'static Mutex<HashMap<String, Live>> {
    static HUB: OnceLock<Mutex<HashMap<String, Live>>> = OnceLock::new();
    HUB.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The tools of every enabled server, connecting as needed; a server that fails is reported
/// by name and skipped. Connections of servers no longer listed are closed.
pub async fn tools(servers: Vec<ResolvedServer>) -> (Vec<DynamicTool>, Vec<(String, String)>) {
    let mut hub = hub().lock().await;
    let enabled: Vec<&ResolvedServer> = servers.iter().filter(|s| s.server.enabled).collect();
    let stale: Vec<String> = hub
        .iter()
        .filter(|(id, live)| {
            !enabled
                .iter()
                .any(|s| &s.server.id == *id && s.fingerprint() == live.fingerprint)
                || live.connection.is_closed()
        })
        .map(|(id, _)| id.clone())
        .collect();
    for id in stale {
        if let Some(live) = hub.remove(&id) {
            live.connection.close().await;
        }
    }

    let mut tools = Vec::new();
    let mut failures = Vec::new();
    for server in enabled {
        if let Err(error) = ensure_connection(&mut hub, server).await {
            failures.push((server.server.name.clone(), error));
            continue;
        }
        let connection = &hub[&server.server.id].connection;
        match connection.tools().await {
            Ok(list) => {
                for tool in list {
                    match DynamicTool::try_from(tool) {
                        Ok(tool) => tools.push(tool),
                        Err(error) => {
                            failures.push((server.server.name.clone(), error.to_string()))
                        }
                    }
                }
            }
            Err(error) => failures.push((server.server.name.clone(), error.to_string())),
        }
    }
    (tools, failures)
}

/// Verify the real shared connection, keeping it available for subsequent chat runs.
pub async fn check(server: ResolvedServer) -> Result<usize, String> {
    let mut hub = hub().lock().await;
    ensure_connection(&mut hub, &server).await?;
    let connection = &hub[&server.server.id].connection;
    let result = tokio::time::timeout(CONNECT_TIMEOUT, connection.tools())
        .await
        .map_err(|_| "MCP tools request timed out".to_string())
        .and_then(|result| {
            result
                .map(|tools| tools.len())
                .map_err(|error| error.to_string())
        });
    if result.is_err()
        && let Some(live) = hub.remove(&server.server.id)
    {
        live.connection.close().await;
    }
    result
}

async fn ensure_connection(
    hub: &mut HashMap<String, Live>,
    server: &ResolvedServer,
) -> Result<(), String> {
    let id = &server.server.id;
    if hub
        .get(id)
        .is_some_and(|live| live.connection.is_closed() || live.fingerprint != server.fingerprint())
        && let Some(live) = hub.remove(id)
    {
        live.connection.close().await;
    }
    if !hub.contains_key(id) {
        let connection = connect(server).await?;
        hub.insert(
            id.clone(),
            Live {
                fingerprint: server.fingerprint(),
                connection,
            },
        );
    }
    Ok(())
}

async fn connect(server: &ResolvedServer) -> Result<McpConnection, String> {
    let connecting = async {
        match &server.server.transport {
            McpTransport::Stdio { command, args, .. } => {
                let path = shell_path().await;
                let wrap = command_wrap(command, args, &server.secrets, path);
                let (transport, _) = rmcp::transport::TokioChildProcess::builder(wrap)
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|error| format!("{command}: {error}"))?;
                let client = rmcp::model::ClientConfig::default()
                    .serve(transport)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(McpConnection::new(client))
            }
            McpTransport::Http { url, .. } => {
                let mut config =
                    rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig::with_uri(
                        url.as_str(),
                    );
                for (name, value) in &server.secrets {
                    let name = http::HeaderName::from_bytes(name.as_bytes())
                        .map_err(|error| format!("{name}: {error}"))?;
                    let value = http::HeaderValue::from_str(value)
                        .map_err(|error| format!("{name}: {error}"))?;
                    config.custom_headers.insert(name, value);
                }
                let transport = rmcp::transport::StreamableHttpClientTransport::from_config(config);
                let client = rmcp::model::ClientConfig::default()
                    .serve(transport)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(McpConnection::new(client))
            }
        }
    };
    tokio::time::timeout(CONNECT_TIMEOUT, connecting)
        .await
        .map_err(|_| "the server did not answer in time".to_string())?
}

fn command_wrap(
    command: &str,
    args: &[String],
    env: &[(String, String)],
    path: Option<&str>,
) -> process_wrap::tokio::CommandWrap {
    use process_wrap::tokio::{CommandWrap, KillOnDrop};

    let mut inner = tokio::process::Command::new(resolve_program(command, path));
    inner.args(args);
    if let Some(path) = path {
        inner.env("PATH", path);
    }
    inner.envs(env.iter().map(|(name, value)| (name, value)));
    let mut wrap = CommandWrap::from(inner);
    #[cfg(windows)]
    {
        use process_wrap::tokio::{CreationFlags, JobObject};
        wrap.wrap(CreationFlags(
            windows::Win32::System::Threading::CREATE_NO_WINDOW.0,
        ));
        wrap.wrap(JobObject);
    }
    #[cfg(unix)]
    {
        use process_wrap::tokio::ProcessGroup;
        wrap.wrap(ProcessGroup::leader());
    }
    wrap.wrap(KillOnDrop);
    wrap
}

/// The program to run for `command`. On Windows a bare name is looked up in `PATH` with every
/// `PATHEXT` extension, so `npx` finds `npx.cmd`; elsewhere the OS search is enough.
fn resolve_program(command: &str, path: Option<&str>) -> PathBuf {
    let given = PathBuf::from(command);
    if !cfg!(windows) || given.components().count() > 1 || given.extension().is_some() {
        return given;
    }
    let path = path
        .map(std::ffi::OsString::from)
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    std::env::split_paths(&path)
        .flat_map(|dir| {
            extensions
                .split(';')
                .filter(|ext| !ext.is_empty())
                .map(move |ext| dir.join(format!("{command}{}", ext.to_ascii_lowercase())))
        })
        .find(|candidate| candidate.is_file())
        .unwrap_or(given)
}

/// The PATH of the user's login shell, read once; `None` on Windows or when it cannot be read.
async fn shell_path() -> Option<&'static str> {
    #[cfg(unix)]
    {
        static PATH: tokio::sync::OnceCell<Option<String>> = tokio::sync::OnceCell::const_new();
        PATH.get_or_init(|| async {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            let output = tokio::process::Command::new(shell)
                .args(["-l", "-c", "printf %s \"$PATH\""])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .output();
            let output = tokio::time::timeout(Duration::from_secs(5), output)
                .await
                .ok()?
                .ok()?;
            let path = String::from_utf8(output.stdout).ok()?;
            (!path.trim().is_empty()).then(|| path.trim().to_string())
        })
        .await
        .as_deref()
    }
    #[cfg(not(unix))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn programs_with_a_path_or_extension_are_used_as_given() {
        assert_eq!(resolve_program("node.exe", None), PathBuf::from("node.exe"));
        assert_eq!(
            resolve_program("./bin/server", None),
            PathBuf::from("./bin/server")
        );
    }

    #[cfg(windows)]
    #[core::prelude::v1::test]
    fn bare_names_are_found_with_pathext_on_windows() {
        let dir = std::env::temp_dir().join(format!("flexypad-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tool.cmd"), "@echo off").unwrap();
        let found = resolve_program("tool", dir.to_str());
        assert_eq!(found, dir.join("tool.cmd"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
