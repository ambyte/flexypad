//! Single-instance activation and file forwarding over local IPC.

mod endpoint;
mod protocol;

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use interprocess::ConnectWaitMode;
use interprocess::local_socket::ConnectOptions;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(3);

pub enum Instance {
    Primary(Receiver<Vec<PathBuf>>),
    Forwarded,
}

pub fn launch_paths(args: impl IntoIterator<Item = OsString>) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let mut options = true;
    for arg in args {
        if options && arg == "--" {
            options = false;
        } else if arg.is_empty() || (options && arg.as_encoded_bytes().starts_with(b"-")) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a file path (use -- before paths beginning with a dash)",
            ));
        } else {
            paths.push(std::path::absolute(arg)?);
        }
    }
    Ok(paths)
}

pub fn acquire(paths: &[PathBuf]) -> io::Result<Instance> {
    let endpoint = endpoint::Endpoint::new()?;
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        let listen_error = match endpoint.listen() {
            Ok(server) => {
                let (sender, receiver) = sync_channel(32);
                thread::Builder::new()
                    .name("flexypad-ipc".into())
                    .spawn(move || {
                        server.run(sender);
                    })?;
                return Ok(Instance::Primary(receiver));
            }
            Err(error) => error,
        };

        match ConnectOptions::new()
            .name(endpoint.name()?)
            .wait_mode(ConnectWaitMode::Timeout(Duration::from_millis(50)))
            .connect_sync()
        {
            Ok(stream) => {
                // Once connected, do not resend a request whose ACK might have been lost.
                protocol::forward(stream, paths)?;
                return Ok(Instance::Forwarded);
            }
            Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            Err(_) => return Err(listen_error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_paths_distinguish_options_from_files() {
        assert!(launch_paths(["--foreign-option".into(), "value".into()]).is_err());
        assert!(launch_paths([]).unwrap().is_empty());
        let paths =
            launch_paths(["two words.txt".into(), "--".into(), "-notes.txt".into()]).unwrap();
        assert!(paths.iter().all(|path| path.is_absolute()));
        assert!(paths[0].ends_with("two words.txt"));
        assert!(paths[1].ends_with("-notes.txt"));
    }
}
