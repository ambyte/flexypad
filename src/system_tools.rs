//! Blocking OS helpers; the caller must run these on a background executor.
//! Commands operate on the saved file, never on an editor's unsaved contents.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(any(windows, test))]
use std::ffi::OsStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileCommand {
    Terminal,
    OpenDefault,
    Run,
}

/// Whether the extension has a known interpreter (not an existence/permission check).
/// Batch files are recognized on every platform but can only be run on Windows.
pub fn is_runnable(path: &Path) -> bool {
    extension(path).is_some()
}

fn extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    matches!(extension.as_str(), "ps1" | "bat" | "cmd" | "py" | "js").then_some(extension)
}

/// Launch a command for an existing file, or a directory for Terminal/OpenDefault.
/// Success means that the OS accepted the launch, not that the script succeeded.
pub fn execute(command: FileCommand, path: &Path) -> io::Result<()> {
    let path = std::path::absolute(path)?;
    let metadata = path.metadata()?;
    if command == FileCommand::Run && !metadata.is_file() {
        return Err(invalid("A script must be a regular file"));
    }
    let folder = if metadata.is_dir() {
        path.as_path()
    } else {
        path.parent().ok_or_else(|| invalid("File has no parent"))?
    };
    platform::execute(command, &path, folder)
}

/// Return an absolute, user-copyable path, resolving Windows mapped drives to UNC.
/// Does not canonicalize symlinks or require that the final file exists.
pub fn unc_path(path: &Path) -> io::Result<PathBuf> {
    platform::unc_path(&std::path::absolute(path)?)
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn spawn(command: &mut Command) -> io::Result<()> {
    command.spawn().map(|_| ())
}

fn interpreter(path: &Path) -> io::Result<(&'static str, Vec<OsString>)> {
    let extension = extension(path).ok_or_else(|| invalid("Unsupported script extension"))?;
    let (program, arguments): (_, &[&str]) = match extension.as_str() {
        "ps1" if cfg!(windows) => ("powershell.exe", &["-NoLogo", "-NoExit", "-File"]),
        "ps1" => ("pwsh", &["-NoLogo", "-NoExit", "-File"]),
        "py" if cfg!(windows) => ("python.exe", &["-i"]),
        "py" => ("python3", &["-i"]),
        "js" if cfg!(windows) => ("node.exe", &["-i"]),
        "js" => ("node", &["-i"]),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Batch requires Windows",
            ));
        }
    };
    let mut arguments: Vec<OsString> = arguments.iter().map(OsString::from).collect();
    arguments.push(path.as_os_str().to_owned());
    Ok((program, arguments))
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ffi::c_void,
        os::windows::{ffi::OsStrExt, ffi::OsStringExt, process::CommandExt},
        ptr,
    };

    const CREATE_NEW_CONSOLE: u32 = 0x10;
    const SCRIPT_ENV: &str = "FLEXYPAD_SYSTEM_SCRIPT";
    const FOLDER_ENV: &str = "FLEXYPAD_SYSTEM_FOLDER";
    // Percent expansion is not recursive. Values stay inside fixed quotes;
    // delayed expansion is disabled so literal ! survives. Reject embedded quotes
    // before launching, and never use CALL (which would perform a second parse).
    const CHANGE_FOLDER: &str = "pushd \"%FLEXYPAD_SYSTEM_FOLDER%\"";
    const RUN_BATCH: &str = "pushd \"%FLEXYPAD_SYSTEM_FOLDER%\" && \"%FLEXYPAD_SYSTEM_SCRIPT%\"";

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: *mut c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    #[link(name = "mpr")]
    unsafe extern "system" {
        fn WNetGetUniversalNameW(
            path: *const u16,
            level: u32,
            buffer: *mut c_void,
            size: *mut u32,
        ) -> u32;
    }

    pub(super) fn execute(command: FileCommand, path: &Path, folder: &Path) -> io::Result<()> {
        let path = regular_path(path)?;
        let folder = regular_path(folder)?;
        if command == FileCommand::OpenDefault {
            let file = wide(path.as_os_str())?;
            let directory = wide(folder.as_os_str())?;
            let operation = wide(OsStr::new("open"))?;
            // SAFETY: all strings are NUL-terminated and live through this call;
            // no parameters or shell command string are passed to the association.
            let result = unsafe {
                ShellExecuteW(
                    ptr::null_mut(),
                    operation.as_ptr(),
                    file.as_ptr(),
                    ptr::null(),
                    directory.as_ptr(),
                    1,
                )
            };
            return if result > 32 {
                Ok(())
            } else {
                // ShellExecute's legacy codes are not all Win32 error codes.
                Err(io::Error::other(format!(
                    "ShellExecuteW failed (code {result})"
                )))
            };
        }
        validate_shell_path(&path)?;
        validate_shell_path(&folder)?;
        let batch = matches!(extension(&path).as_deref(), Some("bat" | "cmd"));
        let (program, arguments) = if command == FileCommand::Terminal || batch {
            (
                "cmd.exe",
                vec![
                    "/D".into(),
                    "/E:ON".into(),
                    "/V:OFF".into(),
                    "/S".into(),
                    "/K".into(),
                    if command == FileCommand::Run {
                        RUN_BATCH.into()
                    } else {
                        CHANGE_FOLDER.into()
                    },
                ],
            )
        } else {
            interpreter(&path)?
        };

        // WT has its own semicolon command parser, even without an outer shell.
        // Use a fresh console for those paths rather than inventing another escape.
        if wt_safe(&path) && wt_safe(&folder) {
            let mut terminal = Command::new("wt.exe");
            terminal
                .args(["-w", "new", "new-tab", "--inheritEnvironment", "-d"])
                .arg(&folder)
                .arg("--")
                .arg(program)
                .args(&arguments)
                .env(SCRIPT_ENV, &path)
                .env(FOLDER_ENV, &folder)
                .current_dir(&folder);
            match spawn(&mut terminal) {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let mut console = Command::new(program);
        console
            .current_dir(&folder)
            .creation_flags(CREATE_NEW_CONSOLE)
            .env(SCRIPT_ENV, &path)
            .env(FOLDER_ENV, &folder);
        if program == "cmd.exe" {
            // Rust's CRT argument quoting is not cmd's quoting. Only this fixed,
            // trusted template is emitted raw; no path enters the command line.
            console.raw_arg("/D /E:ON /V:OFF /S /K").raw_arg(format!(
                "\"{}\"",
                if command == FileCommand::Run {
                    RUN_BATCH
                } else {
                    CHANGE_FOLDER
                }
            ));
        } else {
            console.args(arguments);
        }
        spawn(&mut console)
    }

    fn wt_safe(path: &Path) -> bool {
        !path
            .as_os_str()
            .encode_wide()
            .any(|unit| unit == b';' as u16)
    }

    fn validate_shell_path(path: &Path) -> io::Result<()> {
        if path
            .as_os_str()
            .encode_wide()
            .any(|unit| unit < 32 || unit == b'"' as u16)
        {
            return Err(invalid(
                "Quotes and control characters are not valid command paths",
            ));
        }
        Ok(())
    }

    fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
        let mut value: Vec<u16> = value.encode_wide().collect();
        if value.contains(&0) {
            return Err(invalid("Path contains a NUL"));
        }
        value.push(0);
        Ok(value)
    }

    fn regular_path(path: &Path) -> io::Result<PathBuf> {
        let value: Vec<u16> = path.as_os_str().encode_wide().collect();
        let prefix: Vec<u16> = r"\\?\".encode_utf16().collect();
        let unc: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
        let stripped = if value.starts_with(&unc) {
            let mut result: Vec<u16> = r"\\".encode_utf16().collect();
            result.extend_from_slice(&value[unc.len()..]);
            result
        } else if value.starts_with(&prefix) {
            if value.len() < 7 || value[5] != b':' as u16 || value[6] != b'\\' as u16 {
                return Err(invalid("Unsupported Windows device path"));
            }
            value[prefix.len()..].to_vec()
        } else {
            value
        };
        if stripped.starts_with(&r"\\.\".encode_utf16().collect::<Vec<_>>()) {
            return Err(invalid("Windows device paths are not supported"));
        }
        let result = PathBuf::from(OsString::from_wide(&stripped));
        wide(result.as_os_str())?;
        Ok(result)
    }

    pub(super) fn unc_path(path: &Path) -> io::Result<PathBuf> {
        let path = regular_path(path)?;
        if path.as_os_str().encode_wide().take(2).eq([92, 92]) {
            return Ok(path);
        }
        let input = wide(path.as_os_str())?;
        universal_name(path, |buffer, size| {
            // SAFETY: input is terminated and remains alive; universal_name supplies
            // an aligned, writable, non-null buffer with the specified byte size.
            unsafe { WNetGetUniversalNameW(input.as_ptr(), 1, buffer, size) }
        })
    }

    fn universal_name(
        path: PathBuf,
        mut query: impl FnMut(*mut c_void, &mut u32) -> u32,
    ) -> io::Result<PathBuf> {
        // Unlike several other Win32 APIs, this API does not promise a null-buffer
        // size probe. Some network providers reject it with ERROR_INVALID_PARAMETER
        // (87). Always supply real storage, including on the first call.
        let mut size = 1024;
        for _ in 0..3 {
            if !(size_of::<usize>() as u32..=1024 * 1024).contains(&size) {
                return Err(io::Error::other("Invalid network path buffer size"));
            }
            // usize storage ensures alignment of UNIVERSAL_NAME_INFOW's pointer.
            let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
            let capacity = buffer.len() * size_of::<usize>();
            size = capacity as u32;
            let result = query(buffer.as_mut_ptr().cast(), &mut size);
            if result == 2250 {
                return Ok(path); // ERROR_NOT_CONNECTED: local drive.
            }
            if result == 234 {
                continue;
            }
            if result != 0 {
                return Err(io::Error::from_raw_os_error(result as i32));
            }
            let address = buffer[0];
            let start = buffer.as_ptr() as usize;
            let end = start + capacity;
            if address < start + size_of::<usize>() || address >= end || !address.is_multiple_of(2)
            {
                return Err(io::Error::other("Invalid network path pointer"));
            }
            // SAFETY: pointer and bounded length are inside our live allocation.
            let text =
                unsafe { std::slice::from_raw_parts(address as *const u16, (end - address) / 2) };
            let length = text
                .iter()
                .position(|unit| *unit == 0)
                .ok_or_else(|| io::Error::other("Unterminated network path"))?;
            return regular_path(Path::new(&OsString::from_wide(&text[..length])));
        }
        Err(io::Error::other("Network path size kept changing"))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn shell_paths_preserve_metacharacters_but_reject_quotes() {
            for path in [r"C:\space here\a.cmd", r"C:\%TEMP%\a!^&()=;.cmd"] {
                assert!(validate_shell_path(Path::new(path)).is_ok());
            }
            for path in ["C:\\a\" & echo injected.cmd", "C:\\a\n.cmd", "C:\\a\0.cmd"] {
                assert!(validate_shell_path(Path::new(path)).is_err());
            }
            assert!(!RUN_BATCH.contains("call"));
            assert!(RUN_BATCH.contains("\"%FLEXYPAD_SYSTEM_SCRIPT%\""));
        }

        #[test]
        fn terminal_parser_metacharacters_use_console() {
            assert!(!wt_safe(Path::new(r"C:\a;b.py")));
            assert!(wt_safe(Path::new(r"C:\a & %b%!^.py")));
        }

        #[test]
        fn cmd_executes_literal_batch_path_without_expanding_its_contents() {
            let folder = std::env::temp_dir().join(format!(
                "flexypad-system-tools-{}-%PATH%!^&()=;",
                std::process::id()
            ));
            std::fs::create_dir_all(&folder).unwrap();
            let script = folder.join("script%PATH%!^&()=;.cmd");
            std::fs::write(&script, b"@echo SYSTEM_TOOLS_OK\r\n").unwrap();
            let output = Command::new("cmd.exe")
                .raw_arg("/D /E:ON /V:OFF /S /C")
                .raw_arg(format!("\"{RUN_BATCH}\""))
                .env(SCRIPT_ENV, &script)
                .env(FOLDER_ENV, &folder)
                .output();
            std::fs::remove_file(&script).unwrap();
            std::fs::remove_dir(&folder).unwrap();
            let output = output.unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).trim(),
                "SYSTEM_TOOLS_OK"
            );
        }

        #[test]
        fn verbatim_paths_become_copyable() {
            for (input, expected) in [
                (r"\\?\C:\a b\file", r"C:\a b\file"),
                (r"\\?\UNC\server\share\a", r"\\server\share\a"),
                (r"\\server\share\a", r"\\server\share\a"),
            ] {
                assert_eq!(regular_path(Path::new(input)).unwrap(), Path::new(expected));
            }
            assert!(regular_path(Path::new(r"\\.\PhysicalDrive0")).is_err());
            assert!(regular_path(Path::new(r"\\?\GLOBALROOT\Device")).is_err());
        }

        #[test]
        fn unc_input_does_not_need_a_network_connection() {
            assert_eq!(
                super::unc_path(Path::new(r"\\server\share\a%!.txt")).unwrap(),
                Path::new(r"\\server\share\a%!.txt")
            );
        }

        // Simulate a provider that returns error 87 for the old null-buffer probe.
        // The returned structure points to a UTF-16 string inside the supplied buffer.
        fn write_universal_name(buffer: *mut c_void, size: &mut u32, name: &str) -> u32 {
            if buffer.is_null() {
                return 87;
            }
            let text: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let required = size_of::<usize>() + text.len() * size_of::<u16>();
            if (*size as usize) < required {
                *size = required as u32;
                return 234;
            }
            // SAFETY: universal_name supplies aligned storage of at least `required`
            // bytes. Both the header and the string fit inside that live allocation.
            unsafe {
                let string = buffer.cast::<u8>().add(size_of::<usize>()).cast::<u16>();
                std::ptr::copy_nonoverlapping(text.as_ptr(), string, text.len());
                buffer.cast::<*mut u16>().write(string);
            }
            *size = required as u32;
            0
        }

        #[test]
        fn mapped_drive_resolution_never_probes_with_a_null_buffer() {
            let expected = r"\\server\share\Folder\file.txt";
            let mut calls = 0;
            let result = universal_name(PathBuf::from(r"Z:\Folder\file.txt"), |buffer, size| {
                calls += 1;
                assert!(!buffer.is_null());
                write_universal_name(buffer, size, expected)
            });
            assert_eq!(result.unwrap(), Path::new(expected));
            assert_eq!(calls, 1);
        }

        #[test]
        fn mapped_drive_resolution_grows_the_buffer_for_long_unc_paths() {
            let expected = format!(r"\\server\share\{}\file.txt", "folder\\".repeat(300));
            let mut calls = 0;
            let result = universal_name(PathBuf::from(r"Z:\file.txt"), |buffer, size| {
                calls += 1;
                write_universal_name(buffer, size, &expected)
            });
            assert_eq!(result.unwrap(), Path::new(&expected));
            assert_eq!(calls, 2);
        }

        #[test]
        fn local_drive_resolution_keeps_the_path_and_network_errors_are_reported() {
            let path = PathBuf::from(r"C:\folder\file.txt");
            assert_eq!(universal_name(path.clone(), |_, _| 2250).unwrap(), path);
            assert_eq!(
                universal_name(path, |_, _| 5).unwrap_err().raw_os_error(),
                Some(5)
            );
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub(super) fn unc_path(path: &Path) -> io::Result<PathBuf> {
        Ok(path.to_owned())
    }

    pub(super) fn execute(command: FileCommand, path: &Path, folder: &Path) -> io::Result<()> {
        if command == FileCommand::OpenDefault {
            let mut opener = Command::new(if cfg!(target_os = "macos") {
                "open"
            } else {
                "xdg-open"
            });
            return spawn(opener.arg(path));
        }
        let (program, arguments) = if command == FileCommand::Run {
            interpreter(path)?
        } else {
            ("/bin/sh", vec!["-l".into()])
        };
        terminal(folder, program, &arguments)
    }

    #[cfg(target_os = "macos")]
    fn terminal(folder: &Path, program: &str, arguments: &[OsString]) -> io::Result<()> {
        // AppleScript receives data only as argv. `quoted form` performs POSIX
        // shell quoting, including apostrophes, rather than constructing literals.
        const SCRIPT: &str = r#"on run argv
set line to "cd -- " & quoted form of (item 1 of argv) & " && "
repeat with i from 2 to (count of argv)
set line to line & quoted form of (item i of argv) & " "
end repeat
tell application "Terminal"
activate
do script line
end tell
end run"#;
        let mut command = Command::new("osascript");
        command
            .args(["-e", SCRIPT, "--"])
            .arg(folder)
            .arg(program)
            .args(arguments);
        let status = command.status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "Terminal AppleScript failed: {status}"
            )))
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn terminal(folder: &Path, program: &str, arguments: &[OsString]) -> io::Result<()> {
        for terminal in ["x-terminal-emulator", "xterm"] {
            let mut command = Command::new(terminal);
            command
                .current_dir(folder)
                .arg("-e")
                .arg(program)
                .args(arguments);
            match spawn(&mut command) {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "No supported terminal emulator found",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runnable_extensions_are_case_insensitive() {
        for name in ["a.ps1", "a.PS1", "a.bAt", "a.CMD", "a.Py", "a.Js"] {
            assert!(is_runnable(Path::new(name)), "{name}");
        }
        for name in ["a", "a.txt", "a.sh", "a.exe", "a.py.txt", ".py", "a."] {
            assert!(!is_runnable(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn interpreter_receives_path_as_one_unchanged_argument() {
        for path in ["space here/a.py", "a%PATH%!^&();'\".js", "unicode-文.ps1"] {
            let path = Path::new(path);
            let (_, arguments) = interpreter(path).unwrap();
            assert_eq!(arguments.last().unwrap(), path.as_os_str());
            assert!(!arguments.iter().any(|arg| arg == "-ExecutionPolicy"));
        }
    }

    #[test]
    fn interpreter_arguments_are_interactive_and_not_shell_code() {
        for (extension, expected) in [
            ("py", vec!["-i"]),
            ("js", vec!["-i"]),
            ("ps1", vec!["-NoLogo", "-NoExit", "-File"]),
        ] {
            let path = PathBuf::from(format!("script.{extension}"));
            let (_, arguments) = interpreter(&path).unwrap();
            assert_eq!(&arguments[..arguments.len() - 1], expected);
        }
        assert!(interpreter(Path::new("script.txt")).is_err());
    }

    #[test]
    fn absolute_copy_path_does_not_require_an_existing_file() {
        let path = unc_path(Path::new("nonexistent-system-tools-test.txt")).unwrap();
        assert!(path.is_absolute());
        assert_eq!(
            path.file_name().unwrap(),
            OsStr::new("nonexistent-system-tools-test.txt")
        );
    }

    #[test]
    fn directory_cannot_run_as_a_script() {
        assert_eq!(
            execute(FileCommand::Run, &std::env::current_dir().unwrap())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
