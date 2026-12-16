//! Streaming checksums: file bytes are never decoded or loaded in their entirety.

use std::io::{self, Read};
use std::path::Path;

use md5::Md5;
use serde::Deserialize;
use sha1::Sha1;
use sha2::{Digest as _, Sha256};

fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Crc32,
}

impl Algorithm {
    pub const ALL: [Self; 4] = [Self::Md5, Self::Sha1, Self::Sha256, Self::Crc32];

    pub fn label(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Sha1 => "SHA-1",
            Self::Sha256 => "SHA-256",
            Self::Crc32 => "CRC32",
        }
    }
}

pub fn file(path: &Path, algorithm: Algorithm) -> io::Result<String> {
    reader(std::fs::File::open(path)?, algorithm)
}

pub fn reader(mut input: impl Read, algorithm: Algorithm) -> io::Result<String> {
    enum State {
        Md5(Md5),
        Sha1(Sha1),
        Sha256(Sha256),
        Crc32(crc32fast::Hasher),
    }
    let mut state = match algorithm {
        Algorithm::Md5 => State::Md5(Md5::new()),
        Algorithm::Sha1 => State::Sha1(Sha1::new()),
        Algorithm::Sha256 => State::Sha256(Sha256::new()),
        Algorithm::Crc32 => State::Crc32(crc32fast::Hasher::new()),
    };
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = match input.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            break;
        }
        let bytes = &buffer[..count];
        match &mut state {
            State::Md5(hash) => hash.update(bytes),
            State::Sha1(hash) => hash.update(bytes),
            State::Sha256(hash) => hash.update(bytes),
            State::Crc32(hash) => hash.update(bytes),
        }
    }
    Ok(match state {
        State::Md5(hash) => hex_digest(hash.finalize()),
        State::Sha1(hash) => hex_digest(hash.finalize()),
        State::Sha256(hash) => hex_digest(hash.finalize()),
        State::Crc32(hash) => format!("{:08x}", hash.finalize()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_vectors() {
        for (algorithm, empty, abc) in [
            (
                Algorithm::Md5,
                "d41d8cd98f00b204e9800998ecf8427e",
                "900150983cd24fb0d6963f7d28e17f72",
            ),
            (
                Algorithm::Sha1,
                "da39a3ee5e6b4b0d3255bfef95601890afd80709",
                "a9993e364706816aba3e25717850c26c9cd0d89d",
            ),
            (
                Algorithm::Sha256,
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (Algorithm::Crc32, "00000000", "352441c2"),
        ] {
            assert_eq!(reader(&b""[..], algorithm).unwrap(), empty);
            assert_eq!(reader(&b"abc"[..], algorithm).unwrap(), abc);
        }
    }

    #[test]
    fn reads_multiple_chunks_and_preserves_raw_bytes() {
        let bytes = vec![0xff; 200_000];
        assert_eq!(
            reader(&bytes[..], Algorithm::Sha256).unwrap(),
            hex_digest(Sha256::digest(&bytes))
        );
        assert_ne!(
            reader(&b"a\r\n"[..], Algorithm::Md5).unwrap(),
            reader(&b"a\n"[..], Algorithm::Md5).unwrap()
        );
        assert_ne!(
            reader(&b"\xef\xbb\xbfa"[..], Algorithm::Md5).unwrap(),
            reader(&b"a"[..], Algorithm::Md5).unwrap()
        );
    }

    #[test]
    fn read_errors_are_not_partial_successes() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "test"))
            }
        }
        assert!(reader(Broken, Algorithm::Crc32).is_err());
    }
}
