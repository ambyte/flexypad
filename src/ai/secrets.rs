//! API keys and MCP tokens: kept in the operating system's credential store (Windows
//! Credential Manager, macOS Keychain, the Secret Service on Linux and BSD), never in `ai.json`.
//!
//! When no store is reachable (a Linux session without a keyring daemon, WSL), secrets can go
//! to `secrets.json` in the config folder instead, readable only by the user, but only after
//! the user agreed to it in the settings. Every call may block on a system prompt (unlocking
//! the keyring, allowing Keychain access), so callers run it off the UI thread.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::files;

/// The application name every entry is filed under.
const SERVICE: &str = "FlexyPad";
/// An entry that never exists, read once to learn whether the store answers at all.
const PROBE_USER: &str = "flexypad-probe";

/// Where secrets are kept right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Backend {
    /// The operating system's credential store.
    System,
    /// `secrets.json`, chosen by the user because the system store is unavailable.
    File,
    /// Neither: the system store failed with this reason and the file was not allowed.
    Unavailable(String),
}

static SYSTEM_STORE: OnceLock<Result<(), String>> = OnceLock::new();
static FILE_ALLOWED: AtomicBool = AtomicBool::new(false);
/// Serializes read-modify-write of `secrets.json` within the process.
static FILE_LOCK: Mutex<()> = Mutex::new(());

/// Allow or forbid the `secrets.json` fallback (the user's choice in the settings).
pub fn allow_file(allowed: bool) {
    FILE_ALLOWED.store(allowed, Ordering::Relaxed);
}

/// Where secrets go; connects to the system store on the first call.
pub fn backend() -> Backend {
    match system_store() {
        Ok(()) => Backend::System,
        Err(_) if FILE_ALLOWED.load(Ordering::Relaxed) => Backend::File,
        Err(reason) => Backend::Unavailable(reason),
    }
}

pub fn get(key: &str) -> Result<Option<String>, String> {
    match backend() {
        Backend::System => match entry(key)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        },
        Backend::File => Ok(read_file(&file_path())?.remove(key)),
        Backend::Unavailable(reason) => Err(reason),
    }
}

pub fn set(key: &str, value: &str) -> Result<(), String> {
    match backend() {
        Backend::System => entry(key)?
            .set_password(value)
            .map_err(|error| error.to_string()),
        Backend::File => update_file(&file_path(), |map| {
            map.insert(key.to_string(), value.to_string());
        }),
        Backend::Unavailable(reason) => Err(reason),
    }
}

/// Remove a secret; a missing one is not an error.
pub fn delete(key: &str) -> Result<(), String> {
    match backend() {
        Backend::System => match entry(key)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        },
        Backend::File => update_file(&file_path(), |map| {
            map.remove(key);
        }),
        Backend::Unavailable(reason) => Err(reason),
    }
}

fn entry(key: &str) -> Result<keyring_core::Entry, String> {
    keyring_core::Entry::new(SERVICE, key).map_err(|error| error.to_string())
}

fn system_store() -> Result<(), String> {
    SYSTEM_STORE
        .get_or_init(|| {
            keyring_core::set_default_store(platform_store()?);
            // Building a store can succeed without a daemon behind it; a read tells.
            match entry(PROBE_USER)?.get_password() {
                Ok(_) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        })
        .clone()
}

#[cfg(target_os = "windows")]
fn platform_store() -> Result<std::sync::Arc<keyring_core::CredentialStore>, String> {
    windows_native_keyring_store::Store::new()
        .map(|store| store as std::sync::Arc<keyring_core::CredentialStore>)
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
fn platform_store() -> Result<std::sync::Arc<keyring_core::CredentialStore>, String> {
    apple_native_keyring_store::keychain::Store::new()
        .map(|store| store as std::sync::Arc<keyring_core::CredentialStore>)
        .map_err(|error| error.to_string())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_store() -> Result<std::sync::Arc<keyring_core::CredentialStore>, String> {
    zbus_secret_service_keyring_store::Store::new()
        .map(|store| store as std::sync::Arc<keyring_core::CredentialStore>)
        .map_err(|error| error.to_string())
}

#[cfg(not(any(unix, target_os = "windows")))]
fn platform_store() -> Result<std::sync::Arc<keyring_core::CredentialStore>, String> {
    Err("no credential store on this platform".to_string())
}

fn file_path() -> PathBuf {
    files::config_dir().join("secrets.json")
}

fn read_file(path: &Path) -> Result<BTreeMap<String, String>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error.to_string()),
    }
}

fn update_file(
    path: &Path,
    change: impl FnOnce(&mut BTreeMap<String, String>),
) -> Result<(), String> {
    let _guard = FILE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let mut map = read_file(path)?;
    change(&mut map);
    let bytes = serde_json::to_vec_pretty(&map).map_err(|error| error.to_string())?;
    write_private(path, &bytes).map_err(|error| error.to_string())
}

/// `write_atomic` for a file only its owner may read: the temporary file is created with
/// owner-only permissions before any secret is written to it.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let written = (|| {
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    if let Err(error) = written.and_then(|()| std::fs::rename(&temp, path)) {
        std::fs::remove_file(&temp).ok();
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn use_mock_store() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());
        SYSTEM_STORE.set(Ok(())).ok();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn system_store_round_trip_with_the_mock_store() {
        use_mock_store();
        assert_eq!(backend(), Backend::System);
        set("test/key", "secret").unwrap();
        assert_eq!(get("test/key").unwrap().as_deref(), Some("secret"));
        delete("test/key").unwrap();
        delete("test/key").unwrap();
    }

    #[core::prelude::v1::test]
    fn file_fallback_keeps_other_entries() {
        let dir = std::env::temp_dir().join(format!("flexypad-secrets-{}", std::process::id()));
        let path = dir.join("secrets.json");
        update_file(&path, |map| {
            map.insert("a".into(), "1".into());
            map.insert("b".into(), "2".into());
        })
        .unwrap();
        update_file(&path, |map| {
            map.remove("a");
        })
        .unwrap();
        let map = read_file(&path).unwrap();
        assert_eq!(map.get("b").map(String::as_str), Some("2"));
        assert!(!map.contains_key("a"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
