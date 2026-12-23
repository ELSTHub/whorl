//! 目录锁的 Unix 实现：对目录本身（`<dir>/.`）加 flock(LOCK_EX)。Go 参照：extlock_unix.go。

use std::fs::File;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

use crate::error::ProcError;

pub(crate) fn acquire_dir_lock(dir: &Path) -> Result<File, ProcError> {
    let path = dir.join(".");
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(&path)
        .map_err(|e| ProcError::DirOpen {
            detail: e.to_string(),
        })?;
    // SAFETY: f 是有效打开的目录 fd；flock 只设置该 fd 的锁状态。
    // 被信号打断（EINTR）时重试。
    loop {
        let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
        if r == 0 {
            return Ok(f);
        }
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return Err(ProcError::DirFlock {
            detail: e.to_string(),
        });
    }
}

#[must_use]
pub fn dir_lock_path(dir: &Path) -> PathBuf {
    dir.join(".")
}

pub(crate) fn release_dir_lock(f: &File) {
    // SAFETY: f 有效；解除该 fd 持有的 flock。
    unsafe {
        let _ = libc::flock(f.as_raw_fd(), libc::LOCK_UN);
    }
}
