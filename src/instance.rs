//! Single-instance guard: the first process listens on a loopback port, later
//! launches forward their file arguments to it and exit.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// Fixed loopback port used as the instance lock.
const PORT: u16 = 47613;

pub enum Instance {
    /// This process is the primary one; paths from other launches arrive here.
    Primary(Receiver<Vec<PathBuf>>),
    /// Another instance is running and has been handed our paths.
    Forwarded,
}

fn address() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, PORT))
}

/// Becomes the primary instance or forwards `paths` to the running one.
pub fn acquire(paths: &[PathBuf]) -> Instance {
    match TcpListener::bind(address()) {
        Ok(listener) => {
            let (sender, receiver) = channel();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let paths: Vec<PathBuf> = BufReader::new(stream)
                        .lines()
                        .map_while(Result::ok)
                        .filter(|line| !line.is_empty())
                        .map(PathBuf::from)
                        .collect();
                    if sender.send(paths).is_err() {
                        break;
                    }
                }
            });
            Instance::Primary(receiver)
        }
        Err(_) => match forward(paths) {
            true => Instance::Forwarded,
            // Port is taken by something else: run as a normal instance.
            false => Instance::Primary(channel().1),
        },
    }
}

fn forward(paths: &[PathBuf]) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&address(), Duration::from_secs(1)) else {
        return false;
    };
    let mut message = String::new();
    for path in paths {
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        let text = absolute.to_string_lossy();
        // A path cannot contain a newline in practice; skip it if it does.
        if !text.contains('\n') {
            message.push_str(&text);
            message.push('\n');
        }
    }
    stream.write_all(message.as_bytes()).is_ok()
}
