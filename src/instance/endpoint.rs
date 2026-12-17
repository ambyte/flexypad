use std::io;

use interprocess::local_socket::{Listener, ListenerNonblockingMode, ListenerOptions, Name};

const APP_ID: &str = "flexypad-2e6c9163-0242-4c33-9ef8-9d529a43a4b7";

pub(super) struct Server {
    listener: Listener,
    #[cfg(unix)]
    _lock: std::fs::File,
}

impl Server {
    pub(super) fn run(self, sender: std::sync::mpsc::SyncSender<Vec<std::path::PathBuf>>) {
        use interprocess::local_socket::traits::Listener as _;

        loop {
            match self.listener.accept() {
                Ok(stream) => {
                    let _ = super::protocol::receive(stream, &sender);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
}

impl Endpoint {
    pub(super) fn new() -> io::Result<Self> {
        Self::with_id(APP_ID)
    }

    fn options(&self) -> io::Result<ListenerOptions<'_>> {
        Ok(ListenerOptions::new()
            .name(self.name()?)
            .nonblocking(ListenerNonblockingMode::Stream))
    }
}

#[cfg(unix)]
pub(super) use unix::Endpoint;
#[cfg(windows)]
pub(super) use windows::Endpoint;

#[cfg(unix)]
mod unix {
    use super::*;
    use interprocess::local_socket::{GenericFilePath, ToFsName as _};
    use interprocess::os::unix::local_socket::ListenerOptionsExt as _;
    use std::fs::{self, DirBuilder, OpenOptions, TryLockError};
    use std::os::unix::fs::{
        DirBuilderExt as _, FileTypeExt as _, MetadataExt as _, OpenOptionsExt as _,
    };
    use std::path::PathBuf;

    pub(in crate::instance) struct Endpoint {
        directory: PathBuf,
        socket: PathBuf,
    }

    impl Endpoint {
        pub(in crate::instance) fn with_id(id: &str) -> io::Result<Self> {
            // SAFETY: geteuid has no preconditions.
            let uid = unsafe { libc::geteuid() };
            // A short, fixed base keeps the path within sockaddr_un's limit on macOS too.
            let directory = PathBuf::from(format!("/tmp/{id}-{uid}"));
            match DirBuilder::new().mode(0o700).create(&directory) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
            let metadata = fs::symlink_metadata(&directory)?;
            if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "IPC directory is not private",
                ));
            }
            let socket = directory.join("instance.sock");
            Ok(Self { directory, socket })
        }

        pub(in crate::instance) fn name(&self) -> io::Result<Name<'_>> {
            self.socket.as_os_str().to_fs_name::<GenericFilePath>()
        }

        pub(in crate::instance) fn listen(&self) -> io::Result<Server> {
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(self.directory.join("instance.lock"))?;
            lock.try_lock().map_err(|error| match error {
                TryLockError::WouldBlock => io::Error::from(io::ErrorKind::AddrInUse),
                TryLockError::Error(error) => error,
            })?;
            // Only the lock holder may remove the socket left by a previous process.
            match fs::symlink_metadata(&self.socket) {
                Ok(metadata) if metadata.file_type().is_socket() => fs::remove_file(&self.socket)?,
                Ok(_) => return Err(io::Error::from(io::ErrorKind::AlreadyExists)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let listener = self.options()?.mode(0o600).create_sync()?;
            Ok(Server {
                listener,
                _lock: lock,
            })
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use interprocess::local_socket::{GenericNamespaced, ToNsName as _};
    use interprocess::os::windows::{
        local_socket::ListenerOptionsExt as _, security_descriptor::SecurityDescriptor,
    };
    use std::mem::size_of_val;
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use std::ptr;
    use widestring::{U16CStr, U16CString};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_QUERY, TOKEN_USER,
            TokenUser,
        },
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    pub(in crate::instance) struct Endpoint {
        name: String,
        sid: String,
    }

    impl Endpoint {
        pub(in crate::instance) fn with_id(id: &str) -> io::Result<Self> {
            let sid = current_user_sid()?;
            let mut session = 0;
            // SAFETY: session points to writable storage for the returned session ID.
            if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let name = format!("{id}-{sid}-{session}");
            Ok(Self { name, sid })
        }

        pub(in crate::instance) fn name(&self) -> io::Result<Name<'_>> {
            self.name.as_str().to_ns_name::<GenericNamespaced>()
        }

        pub(in crate::instance) fn listen(&self) -> io::Result<Server> {
            // The local-socket backend rejects remote clients. The DACL admits only this user.
            let sddl = U16CString::from_str(format!("D:P(A;;GA;;;{})", self.sid))
                .map_err(io::Error::other)?;
            let security = SecurityDescriptor::deserialize(&sddl)?;
            let listener = self
                .options()?
                .security_descriptor(security)
                .create_sync()?;
            Ok(Server { listener })
        }
    }

    fn current_user_sid() -> io::Result<String> {
        let mut token = ptr::null_mut();
        // SAFETY: the pseudo-handle is valid and token points to writable handle storage.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: OpenProcessToken returned an owned handle on success.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        // Aligned storage for TOKEN_USER and the SID (up to 68 bytes).
        let mut buffer = [0usize; 32];
        let mut written = 0;
        // SAFETY: buffer is writable, suitably aligned, and its length is passed in bytes.
        if unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size_of_val(&buffer) as u32,
                &mut written,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut text = ptr::null_mut();
        // SAFETY: the successful call initialized TOKEN_USER and its SID within buffer.
        let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the API returned a NUL-terminated string allocated with LocalAlloc.
        let result = unsafe { U16CStr::from_ptr_str(text) }.to_string();
        unsafe { LocalFree(text.cast()) };
        result.map_err(io::Error::other)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::protocol;
    use super::*;
    use interprocess::local_socket::{ConnectOptions, traits::Listener as _};
    use std::{io::Write as _, path::PathBuf, sync::mpsc, thread, time::Duration};

    #[test]
    fn named_pipe_rejects_foreign_data_and_acknowledges_valid_launches() {
        let endpoint = Endpoint::with_id(&format!("{APP_ID}-test-{}", std::process::id())).unwrap();
        let server = endpoint.listen().unwrap();
        assert!(endpoint.listen().is_err());
        let (sender, receiver) = mpsc::sync_channel(2);
        let worker = thread::spawn(move || {
            assert!(protocol::receive(server.listener.accept().unwrap(), &sender).is_err());
            for _ in 0..2 {
                protocol::receive(server.listener.accept().unwrap(), &sender).unwrap();
            }
        });
        let connect = || {
            ConnectOptions::new()
                .name(endpoint.name().unwrap())
                .wait_mode(interprocess::ConnectWaitMode::Timeout(Duration::from_secs(
                    2,
                )))
                .connect_sync()
                .unwrap()
        };

        let mut foreign = connect();
        foreign
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost:47613\r\n\r\n")
            .unwrap();
        protocol::forward(connect(), &[]).unwrap();
        let path = std::path::absolute("file with spaces.txt").unwrap();
        protocol::forward(connect(), std::slice::from_ref(&path)).unwrap();
        worker.join().unwrap();
        assert_eq!(receiver.try_recv().unwrap(), Vec::<PathBuf>::new());
        assert_eq!(receiver.try_recv().unwrap(), vec![path]);
        assert!(receiver.try_recv().is_err());
    }
}
