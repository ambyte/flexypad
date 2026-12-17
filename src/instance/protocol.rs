use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, Instant};

use interprocess::local_socket::{Stream, traits::Stream as _};

// One request per connection. The server confirms the protocol before the client sends paths.
const HELLO: &[u8] = b"FlexyPad\0\x01";
const READY: &[u8] = b"FlexyPad\0\x01READY";
const ACCEPTED: &[u8] = b"FlexyPad\0\x01ACCEPTED";
const ACTIVATE: u8 = 0;
const OPEN: u8 = 1;
const MAX_PAYLOAD: usize = 1024 * 1024;
const MAX_PATHS: usize = 4096;
const TIMEOUT: Duration = Duration::from_secs(2);

pub(super) fn forward(mut stream: Stream, paths: &[PathBuf]) -> io::Result<()> {
    let payload = encode(paths)?;
    stream.set_nonblocking(true)?;
    let deadline = Instant::now() + TIMEOUT;
    write_all(&mut stream, HELLO, deadline)?;
    expect(&mut stream, READY, deadline)?;
    write_all(&mut stream, &(payload.len() as u32).to_le_bytes(), deadline)?;
    write_all(&mut stream, &payload, deadline)?;
    expect(&mut stream, ACCEPTED, deadline)
}

pub(super) fn receive(mut stream: Stream, sender: &SyncSender<Vec<PathBuf>>) -> io::Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    expect(&mut stream, HELLO, deadline)?;
    write_all(&mut stream, READY, deadline)?;
    let mut length = [0; 4];
    read_exact(&mut stream, &mut length, deadline)?;
    let length = u32::from_le_bytes(length) as usize;
    if !(1..=MAX_PAYLOAD).contains(&length) {
        return Err(invalid_message());
    }
    let mut payload = vec![0; length];
    read_exact(&mut stream, &mut payload, deadline)?;
    let paths = decode(&payload)?;
    sender.try_send(paths).map_err(|error| match error {
        std::sync::mpsc::TrySendError::Full(_) => io::Error::from(io::ErrorKind::WouldBlock),
        std::sync::mpsc::TrySendError::Disconnected(_) => {
            io::Error::from(io::ErrorKind::BrokenPipe)
        }
    })?;
    write_all(&mut stream, ACCEPTED, deadline)
}

fn expect(stream: &mut Stream, expected: &[u8], deadline: Instant) -> io::Result<()> {
    let mut actual = [0; ACCEPTED.len()];
    let actual = &mut actual[..expected.len()];
    read_exact(stream, actual, deadline)?;
    if actual != expected {
        return Err(invalid_message());
    }
    Ok(())
}

fn read_exact(stream: &mut Stream, mut bytes: &mut [u8], deadline: Instant) -> io::Result<()> {
    while !bytes.is_empty() {
        let count = until_ready(deadline, || match stream.read(bytes) {
            // The Windows backend translates an empty nonblocking pipe read to zero.
            #[cfg(windows)]
            Ok(0) => Err(io::Error::from(io::ErrorKind::WouldBlock)),
            #[cfg(unix)]
            Ok(0) => Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
            result => result,
        })?;
        bytes = &mut bytes[count..];
    }
    Ok(())
}

fn write_all(stream: &mut Stream, mut bytes: &[u8], deadline: Instant) -> io::Result<()> {
    while !bytes.is_empty() {
        let count = until_ready(deadline, || match stream.write(bytes) {
            // A nonblocking Windows byte pipe can report a successful zero-byte write.
            Ok(0) => Err(io::Error::from(io::ErrorKind::WouldBlock)),
            result => result,
        })?;
        bytes = &bytes[count..];
    }
    Ok(())
}

fn until_ready(
    deadline: Instant,
    mut operation: impl FnMut() -> io::Result<usize>,
) -> io::Result<usize> {
    loop {
        if Instant::now() >= deadline {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        match operation() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5))
            }
            result => return result,
        }
    }
}

fn encode(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    if paths.is_empty() {
        return Ok(vec![ACTIVATE]);
    }
    if paths.len() > MAX_PATHS {
        return Err(invalid_message());
    }
    let mut payload = vec![OPEN];
    payload.extend_from_slice(&(paths.len() as u32).to_le_bytes());
    for path in paths {
        let bytes = path_bytes(path);
        if payload.len() + 4 + bytes.len() > MAX_PAYLOAD {
            return Err(invalid_message());
        }
        payload.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        payload.extend_from_slice(&bytes);
    }
    Ok(payload)
}

fn decode(payload: &[u8]) -> io::Result<Vec<PathBuf>> {
    match payload {
        [ACTIVATE] => Ok(Vec::new()),
        [OPEN, rest @ ..] => {
            let mut rest = rest;
            let count = take_length(&mut rest)?;
            if !(1..=MAX_PATHS).contains(&count) || count > rest.len() / 4 {
                return Err(invalid_message());
            }
            let mut paths = Vec::with_capacity(count);
            for _ in 0..count {
                let length = take_length(&mut rest)?;
                let (bytes, remaining) =
                    rest.split_at_checked(length).ok_or_else(invalid_message)?;
                let path = path_from_bytes(bytes)?;
                if !path.is_absolute() {
                    return Err(invalid_message());
                }
                paths.push(path);
                rest = remaining;
            }
            if !rest.is_empty() {
                return Err(invalid_message());
            }
            Ok(paths)
        }
        _ => Err(invalid_message()),
    }
}

fn take_length(bytes: &mut &[u8]) -> io::Result<usize> {
    let (length, rest) = bytes.split_first_chunk().ok_or_else(invalid_message)?;
    *bytes = rest;
    Ok(u32::from_le_bytes(*length) as usize)
}

fn invalid_message() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid FlexyPad IPC message")
}

#[cfg(unix)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt as _;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    if bytes.contains(&0) {
        return Err(invalid_message());
    }
    Ok(std::ffi::OsStr::from_bytes(bytes).into())
}

#[cfg(windows)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt as _;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn path_from_bytes(bytes: &[u8]) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;
    let (units, remainder) = bytes.as_chunks();
    if !remainder.is_empty() || units.contains(&[0, 0]) {
        return Err(invalid_message());
    }
    let wide: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
    Ok(std::ffi::OsString::from_wide(&wide).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_requests_preserve_native_paths_and_are_validated_as_a_whole() {
        #[cfg(unix)]
        let unusual = path_from_bytes(b"/test/\xff\nfile").unwrap();
        #[cfg(windows)]
        let unusual = {
            use std::os::windows::ffi::OsStringExt as _;
            let mut units: Vec<_> = "C:\\test\\".encode_utf16().collect();
            units.push(0xd800);
            PathBuf::from(std::ffi::OsString::from_wide(&units))
        };
        let paths = [
            std::path::absolute("file with spaces.txt").unwrap(),
            unusual,
        ];
        let mut payload = encode(&paths).unwrap();
        assert_eq!(decode(&payload).unwrap(), paths);
        assert!(decode(&payload[..payload.len() - 1]).is_err());
        payload.push(0);
        assert!(decode(&payload).is_err());
        assert!(decode(&encode(&[PathBuf::from("relative.txt")]).unwrap()).is_err());
        assert_eq!(decode(&[ACTIVATE]).unwrap(), Vec::<PathBuf>::new());
        assert!(decode(&[ACTIVATE, 0]).is_err());
        assert!(decode(b"host: localhost:47613").is_err());
    }
}
