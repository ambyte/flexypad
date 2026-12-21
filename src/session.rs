//! Hot exit: the list of open documents plus backups of unsaved text.
//!
//! Layout inside the config directory: `session.json` and `backups/<id>.txt` (UTF-8, LF).

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::encoding::{LineEnding, TextEncoding};
use crate::files;
use crate::tab_groups::{GroupId, TabGroup};

pub mod dock;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionEntry {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub untitled_number: u32,
    pub encoding: TextEncoding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_encoding: Option<TextEncoding>,
    pub line_ending: LineEnding,
    pub language: String,
    /// Unsaved changes: the text lives in `backups/<id>.txt`.
    pub dirty: bool,
    /// Caret position as a UTF-8 byte offset.
    pub caret: usize,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub group: Option<GroupId>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionSnapshot {
    pub entries: Vec<SessionEntry>,
    pub active: usize,
    pub next_id: u64,
    pub groups: Vec<TabGroup>,
    pub next_group_id: u64,
    /// Kept opaque so a damaged or future layout cannot invalidate recoverable documents.
    pub dock_layout: Option<serde_json::Value>,
    pub focused_document: Option<u64>,
}

fn session_path() -> PathBuf {
    files::config_dir().join("session.json")
}

fn backups_dir() -> PathBuf {
    files::config_dir().join("backups")
}

fn backup_path(id: u64) -> PathBuf {
    backups_dir().join(format!("{id}.txt"))
}

/// Load the previous session. A corrupt file is set aside as `session.json.bad`.
pub fn load() -> SessionSnapshot {
    let path = session_path();
    let Ok(bytes) = fs::read(&path) else {
        return SessionSnapshot::default();
    };
    match serde_json::from_slice(&bytes) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            eprintln!("flexypad: ignoring corrupt session: {error}");
            let _ = fs::rename(&path, path.with_extension("json.bad"));
            SessionSnapshot::default()
        }
    }
}

pub fn save(snapshot: &SessionSnapshot) {
    if let Err(error) = save_checked(snapshot) {
        eprintln!("flexypad: cannot save session: {error}");
    }
}

pub fn save_checked(snapshot: &SessionSnapshot) -> anyhow::Result<()> {
    files::write_atomic(&session_path(), &serde_json::to_vec_pretty(snapshot)?)?;
    Ok(())
}

pub fn write_backup(id: u64, text: &str) {
    if let Err(error) = write_backup_checked(id, text) {
        eprintln!("flexypad: cannot write backup {id}: {error}");
    }
}

pub fn write_backup_checked(id: u64, text: &str) -> std::io::Result<()> {
    files::write_atomic(&backup_path(id), text.as_bytes())
}

pub fn read_backup(id: u64) -> Option<String> {
    fs::read_to_string(backup_path(id)).ok()
}

pub fn remove_backup(id: u64) {
    let _ = fs::remove_file(backup_path(id));
}

/// Delete backup files that no session entry refers to.
pub fn prune_backups(keep: &HashSet<u64>) {
    let Ok(entries) = fs::read_dir(backups_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse::<u64>().ok());
        if id.is_none_or(|id| !keep.contains(&id)) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab_groups::GroupColor;

    #[test]
    fn snapshot_round_trips_through_json() {
        let snapshot = SessionSnapshot {
            entries: vec![SessionEntry {
                id: 3,
                path: Some(PathBuf::from("C:/a.txt")),
                untitled_number: 0,
                encoding: TextEncoding::Windows1251,
                disk_encoding: Some(TextEncoding::Utf16Le),
                line_ending: LineEnding::CrLf,
                language: "rust".into(),
                dirty: true,
                caret: 12,
                pinned: true,
                group: Some(GroupId(2)),
            }],
            active: 0,
            next_id: 4,
            groups: vec![TabGroup {
                id: GroupId(2),
                name: "Docs".into(),
                color: GroupColor::Green,
                collapsed: true,
            }],
            next_group_id: 3,
            ..Default::default()
        };
        let json = serde_json::to_string(&snapshot).unwrap();
        let back: SessionSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back.entries.len(), 1);
        assert_eq!(back.entries[0].encoding, TextEncoding::Windows1251);
        assert_eq!(back.entries[0].disk_encoding, Some(TextEncoding::Utf16Le));
        assert_eq!(back.entries[0].group, Some(GroupId(2)));
        assert_eq!(back.next_id, 4);
        assert_eq!(back.groups[0].color, GroupColor::Green);
        assert!(back.groups[0].collapsed);
    }

    #[test]
    fn entry_without_group_fields_is_ungrouped() {
        let json = r#"{"id":1,"path":null,"untitled_number":1,"encoding":"Utf8",
            "line_ending":"Lf","language":"text","dirty":false,"caret":0}"#;
        let entry: SessionEntry = serde_json::from_str(json).unwrap();
        assert_eq!(entry.group, None);
        assert_eq!(entry.disk_encoding, None);
    }

    #[test]
    fn empty_json_object_is_an_empty_session() {
        let snapshot: SessionSnapshot = serde_json::from_str("{}").unwrap();
        assert!(snapshot.entries.is_empty());
    }
}
