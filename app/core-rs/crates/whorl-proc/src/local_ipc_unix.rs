use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use tokio::net::UnixListener;

pub use tokio::net::UnixStream as Stream;
pub type AcceptedStream = Stream;

fn uid() -> u32 {
    // SAFETY: geteuid has no input and no exceptional return value.
    unsafe { libc::geteuid() }
}

/// Resolve an endpoint in a short, per-user directory so Unix socket path limits
/// do not constrain the application's data directory.
pub fn endpoint(name: &str) -> PathBuf {
    PathBuf::from(format!("/tmp/whorl-{}", uid())).join(format!("{name}.sock"))
}

fn private_parent(path: &Path, create: bool) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| path.is_absolute() && parent != &Path::new("/"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected an absolute socket path in a private directory",
            )
        })?;
    if create {
        match DirBuilder::new().mode(0o700).create(parent) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    let meta = fs::symlink_metadata(parent)?;
    if !meta.is_dir() || meta.uid() != uid() || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "socket directory must be private and owned by the current user",
        ));
    }
    Ok(())
}

/// Connect and verify the peer's OS identity before sending credentials.
pub async fn connect(path: &Path) -> io::Result<Stream> {
    private_parent(path, false)?;
    let stream = Stream::connect(path).await?;
    if stream.peer_cred()?.uid() != uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unexpected socket peer",
        ));
    }
    Ok(stream)
}

pub struct Listener {
    socket: UnixListener,
    path: PathBuf,
    _lock: File,
}

impl Listener {
    /// Bind a private socket, recovering a stale socket from a stopped sidecar.
    pub fn bind(path: &Path) -> io::Result<Self> {
        private_parent(path, true)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path.with_extension("lock"))?;
        // SAFETY: lock owns this descriptor. The lock is held until the listener drops.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                io::Error::last_os_error(),
            ));
        }
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_socket() && meta.uid() == uid() => {
                match std::os::unix::net::UnixStream::connect(path) {
                    Ok(_) => return Err(io::Error::from(io::ErrorKind::AddrInUse)),
                    Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                        fs::remove_file(path)?
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok(_) => return Err(io::Error::from(io::ErrorKind::AddrInUse)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let socket = UnixListener::bind(path)?;
        Ok(Self {
            socket,
            path: path.to_path_buf(),
            _lock: lock,
        })
    }

    pub async fn accept(&mut self) -> io::Result<Stream> {
        loop {
            let (stream, _) = self.socket.accept().await?;
            if stream.peer_cred()?.uid() == uid() {
                return Ok(stream);
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // The lock is still held while the endpoint is removed.
        let _ = fs::remove_file(&self.path);
    }
}
