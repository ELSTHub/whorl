//! `FileLock` 的 Unix 实现：flock(LOCK_EX) 阻塞排它锁。Go 参照：filelock_unix.go。

use std::fs::{File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::Path;

use crate::error::ProcError;

pub(crate) fn acquire_file_lock(path: &Path) -> Result<File, ProcError> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir).map_err(|e| ProcError::LockDir {
                path: path.display().to_string(),
                detail: e.to_string(),
            })?;
        }
    }
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| ProcError::LockOpen {
            path: path.display().to_string(),
            detail: e.to_string(),
        })?;
    // SAFETY: f 是有效打开的 fd；flock 只操作该 fd 上的锁状态。
    // 被信号打断（EINTR）时重试：Go 侧 flock 同样只在真错误时返回。
    loop {
        let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
        if r == 0 {
            return Ok(f);
        }
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return Err(ProcError::Flock {
            path: path.display().to_string(),
            detail: e.to_string(),
        });
    }
}

pub(crate) fn release_file_lock(f: &File) {
    // SAFETY: f 有效；LOCK_UN 解除本 fd 持有的 flock。
    unsafe {
        let _ = libc::flock(f.as_raw_fd(), libc::LOCK_UN);
    }
}

pub(crate) fn lock_exclusive_once(_f: &File) -> Result<(), String> {
    Ok(())
}
