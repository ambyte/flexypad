//! File-system helpers: the config directory, atomic writes, and reading or writing documents.
//!
//! `load_file` and `save_file` block; the UI calls them from background tasks
//! (and synchronously only while restoring the session at startup).

use crate::i18n::tr;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use crate::encoding::{self, DecodeError, Decoded, LineEnding, TextEncoding};
use crate::language::{self, Language};

/// Above this size opening asks for confirmation.
const SMALL_FILE_LIMIT: u64 = 64 * 1024 * 1024;
/// Above this size a file is never opened.
const REFUSED_FILE_LIMIT: u64 = 512 * 1024 * 1024;
/// Most files a dropped folder opens at once: every document keeps its own editor.
pub const FOLDER_OPEN_LIMIT: usize = 200;
/// Plain text extensions no syntax claims, yet a text editor opens them.
const PLAIN_TEXT_EXTENSIONS: &[&str] = &["txt", "text", "log", "csv", "tsv"];
/// Folders a dropped folder is not searched in: tool data, not documents.
const SKIPPED_FOLDERS: &[&str] = &["node_modules"];

pub enum LoadOutcome {
    Loaded {
        decoded: Decoded,
        modified: Option<SystemTime>,
    },
    Binary,
    TooLarge,
    NeedsConfirmation,
    Failed(String),
}

/// Paths dropped onto the window: files open as they are, folders are searched for supported files.
pub struct DroppedPaths {
    pub files: Vec<PathBuf>,
    pub folders: Vec<DroppedFolder>,
}

#[derive(Clone)]
pub struct DroppedFolder {
    pub path: PathBuf,
    /// Supported files inside the folder and its subfolders, sorted by path. A file found in
    /// several dropped folders belongs to the first of them.
    pub found: Vec<PathBuf>,
}

pub enum SaveOutcome {
    Saved { modified: Option<SystemTime> },
    ChangedOnDisk,
    Unrepresentable(TextEncoding),
    Failed(String),
}

/// Directory holding `settings.json`, `session.json` and `backups/`.
#[cfg(not(test))]
pub fn config_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let base = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
        base.join("FlexyPad")
    })
    .clone()
}

/// Headless application tests must never touch the user's settings/session/backups.
#[cfg(test)]
pub fn config_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        std::env::temp_dir().join(format!(
            "flexypad-tests-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    })
    .clone()
}

/// The user's documents folder, if it exists.
pub fn documents_dir() -> Option<PathBuf> {
    dirs::document_dir().filter(|path| path.is_dir())
}

/// The last component of `path`, or the whole path when it has none.
pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Write `bytes` to `path` without ever leaving a half-written file behind.
///
/// The data goes to a temporary sibling that is flushed to disk and then renamed over the
/// target. If the rename is refused (a locked file, for example) it falls back to a direct write.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));

    let written = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok::<(), io::Error>(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }

    if let Ok(metadata) = fs::metadata(path) {
        let _ = fs::set_permissions(&temp, metadata.permissions());
    }
    match fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            let _ = fs::remove_file(&temp);
            let mut file = fs::File::create(path)?;
            file.write_all(bytes)?;
            file.sync_all()
        }
    }
}

/// Overwrite the contents of an existing file in place; a missing file is created atomically.
///
/// The file is never replaced, so its creation time, attributes, ACL, alternate data streams,
/// hard links and symbolic links stay as they were. Growing the file before writing reserves
/// the space, so a full disk fails the save before any old byte is overwritten.
pub fn write_in_place(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = match fs::OpenOptions::new().write(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return write_atomic(path, bytes);
        }
        Err(error) => return Err(error),
    };
    let new_len = bytes.len() as u64;
    if new_len > file.metadata()?.len() {
        file.set_len(new_len)?;
    }
    file.write_all(bytes)?;
    file.set_len(new_len)?;
    file.sync_all()
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// Read and decode a file; `confirmed` lifts the large-file confirmation.
pub fn load_file(path: &Path, confirmed: bool) -> LoadOutcome {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => return LoadOutcome::Failed(describe_io_error(&error)),
    };
    if metadata.len() > REFUSED_FILE_LIMIT {
        return LoadOutcome::TooLarge;
    }
    if metadata.len() > SMALL_FILE_LIMIT && !confirmed {
        return LoadOutcome::NeedsConfirmation;
    }
    match fs::read(path) {
        Ok(bytes) => match encoding::detect_and_decode(bytes) {
            Ok(decoded) => LoadOutcome::Loaded {
                decoded,
                modified: metadata.modified().ok(),
            },
            Err(DecodeError::Binary) => LoadOutcome::Binary,
        },
        Err(error) => LoadOutcome::Failed(describe_io_error(&error)),
    }
}

pub fn expand_dropped(paths: Vec<PathBuf>) -> DroppedPaths {
    let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|path| path.is_dir());
    let mut seen = HashSet::new();
    let folders = folders
        .into_iter()
        .map(|path| {
            let mut found = supported_files_in(&path);
            found.retain(|file| seen.insert(file.clone()));
            DroppedFolder { path, found }
        })
        .collect();
    DroppedPaths { files, folders }
}

/// Supported files under `folder` and its subfolders, sorted by path. Hidden folders (`.git`),
/// `node_modules` and symbolic links are not followed; files that would ask for the large-file
/// confirmation are left out.
pub fn supported_files_in(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if file_type.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if !name.starts_with('.') && !SKIPPED_FOLDERS.contains(&name.as_ref()) {
                    pending.push(path);
                }
            } else if file_type.is_file()
                && is_supported(&path)
                && entry
                    .metadata()
                    .is_ok_and(|metadata| metadata.len() <= SMALL_FILE_LIMIT)
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// A file with a highlighting language or a plain text extension.
fn is_supported(path: &Path) -> bool {
    language::detect(path) != Language::PLAIN
        || path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                PLAIN_TEXT_EXTENSIONS.contains(&extension.to_lowercase().as_str())
            })
}

/// Re-read a file as `encoding`, together with its modification time.
pub fn read_as(path: &Path, encoding: TextEncoding) -> io::Result<(Decoded, Option<SystemTime>)> {
    let bytes = fs::read(path)?;
    Ok((encoding::decode_with(bytes, encoding), modified_time(path)))
}

/// Read a stable, bounded on-disk snapshot for live line markers. Unlike an explicit
/// open, this is best-effort: a missing, changing, or oversized file has no markers.
pub(crate) fn read_for_live_diff(
    path: &Path,
    encoding: Option<TextEncoding>,
    byte_limit: u64,
) -> Option<Decoded> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let before = file.metadata().ok()?;
    if !before.is_file() || before.len() > byte_limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&mut file)
        .take(byte_limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let after = fs::metadata(path).ok()?;
    if bytes.len() as u64 != before.len()
        || after.len() != before.len()
        || after.modified().ok()? != before.modified().ok()?
    {
        return None;
    }
    match encoding {
        Some(encoding) => Some(encoding::decode_with(bytes, encoding)),
        None => encoding::detect_and_decode(bytes).ok(),
    }
}

/// Encode `text` and write it into the file in place. With `check_external`, a file whose modification time
/// differs from `expected_modified` is left alone and reported as changed on disk.
pub fn save_file(
    path: &Path,
    text: &str,
    encoding: TextEncoding,
    line_ending: LineEnding,
    check_external: bool,
    expected_modified: Option<SystemTime>,
) -> SaveOutcome {
    if check_external
        && let (Some(expected), Some(current)) = (expected_modified, modified_time(path))
        && expected != current
    {
        return SaveOutcome::ChangedOnDisk;
    }
    let text = encoding::apply_line_ending(text, line_ending);
    let bytes = match encoding::encode(&text, encoding) {
        Ok(bytes) => bytes,
        Err(error) => return SaveOutcome::Unrepresentable(error.encoding),
    };
    drop(text);
    match write_in_place(path, &bytes) {
        Ok(()) => SaveOutcome::Saved {
            modified: modified_time(path),
        },
        Err(error) => SaveOutcome::Failed(describe_io_error(&error)),
    }
}

pub fn describe_io_error(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => tr("files.file_not_found").into(),
        io::ErrorKind::PermissionDenied => tr("files.access_to_the_file_is_denied").into(),
        _ => format!("{error}."),
    }
}

/// Show `path` selected in the system file manager.
pub fn reveal_path(path: &Path) -> io::Result<()> {
    use std::process::Command;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        let mut command = Command::new("explorer.exe");
        command.raw_arg(format!("/select,\"{}\"", path.display()));
        command.spawn().map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg("-R").arg(path).spawn().map(|_| ())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let folder = path.parent().unwrap_or(path);
        Command::new("xdg-open").arg(folder).spawn().map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each test gets its own directory: the atomic-write test counts the files in it.
    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flexypad-{test}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp_file() {
        let dir = temp_dir("atomic");
        let path = dir.join("a.txt");
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        let leftovers = fs::read_dir(&dir).unwrap().count();
        assert_eq!(leftovers, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn in_place_write_modifies_the_same_file() {
        let dir = temp_dir("in-place");
        let path = dir.join("a.txt");
        write_in_place(&path, b"a longer first version").unwrap();
        let link = dir.join("link.txt");
        fs::hard_link(&path, &link).unwrap();

        write_in_place(&path, b"short").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"short");
        assert_eq!(fs::read(&link).unwrap(), b"short");
        write_in_place(&path, b"grown back to a longer text").unwrap();
        assert_eq!(fs::read(&link).unwrap(), b"grown back to a longer text");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_then_load_keeps_encoding_and_line_endings() {
        let path = temp_dir("io").join("cp1251.txt");
        let text = "Привет\nмир\n";
        let saved = save_file(
            &path,
            text,
            TextEncoding::Windows1251,
            LineEnding::CrLf,
            false,
            None,
        );
        assert!(matches!(saved, SaveOutcome::Saved { .. }));
        assert_eq!(
            fs::read(&path).unwrap()[..6],
            [0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]
        );

        let LoadOutcome::Loaded { decoded, .. } = load_file(&path, false) else {
            panic!("expected the file to load");
        };
        assert_eq!(decoded.text, text);
        assert_eq!(decoded.encoding, TextEncoding::Windows1251);
        assert_eq!(decoded.line_ending, LineEnding::CrLf);
    }

    #[test]
    fn unrepresentable_text_does_not_touch_the_file() {
        let path = temp_dir("io").join("keep.txt");
        fs::write(&path, "original").unwrap();
        let outcome = save_file(
            &path,
            "😀",
            TextEncoding::Windows1251,
            LineEnding::Lf,
            false,
            None,
        );
        assert!(matches!(
            outcome,
            SaveOutcome::Unrepresentable(TextEncoding::Windows1251)
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    }

    #[test]
    fn external_change_is_reported_before_overwriting() {
        let path = temp_dir("io").join("external.txt");
        fs::write(&path, "v1").unwrap();
        let stale = Some(SystemTime::UNIX_EPOCH);
        let outcome = save_file(&path, "v2", TextEncoding::Utf8, LineEnding::Lf, true, stale);
        assert!(matches!(outcome, SaveOutcome::ChangedOnDisk));
        assert_eq!(fs::read_to_string(&path).unwrap(), "v1");
    }

    #[test]
    fn dropped_folder_lists_supported_files_recursively() {
        let dir = temp_dir("dropped");
        let _ = fs::remove_dir_all(&dir);
        for name in [
            "notes.TXT",
            "main.rs",
            "image.png",
            "no-extension",
            "src/lib.rs",
            "src/deep/data.json",
            ".git/config.toml",
            "node_modules/pkg/index.js",
        ] {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "x").unwrap();
        }
        let single = dir.join("single.md");
        fs::write(&single, "x").unwrap();

        let dropped = expand_dropped(vec![dir.join("src"), single.clone(), dir.clone()]);
        assert_eq!(dropped.files, std::slice::from_ref(&single));
        let [src, root] = &dropped.folders[..] else {
            panic!("expected two folders");
        };
        assert_eq!(src.path, dir.join("src"));
        assert_eq!(
            src.found,
            [
                dir.join("src").join("deep").join("data.json"),
                dir.join("src").join("lib.rs"),
            ]
        );
        assert_eq!(root.path, dir);
        let mut expected = vec![dir.join("main.rs"), dir.join("notes.TXT"), single];
        expected.sort();
        assert_eq!(root.found, expected);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn binary_and_missing_files_are_rejected() {
        let dir = temp_dir("io");
        let binary = dir.join("blob.bin");
        fs::write(&binary, [0u8, 1, 2, 3, 0, 0]).unwrap();
        assert!(matches!(load_file(&binary, false), LoadOutcome::Binary));
        assert!(matches!(
            load_file(&dir.join("missing.txt"), false),
            LoadOutcome::Failed(_)
        ));
    }
}
