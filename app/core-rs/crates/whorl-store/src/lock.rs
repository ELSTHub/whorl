//! `main-store.json` 跨进程排它文件锁（`<home>/main-store.json.lock`）。
//!
//! - Windows：`kernel32.dll` 的 `LockFileEx` / `UnlockFileEx` 锁字节区间 `[0, 1)`（阻塞等待）；
//! - Unix：`flock(fd, LOCK_EX)` / `flock(fd, LOCK_UN)`（遇到 `EINTR` 自动重试）。
//!
//! 刻意不引入额外第三方依赖（保持 `whorl-store` 纯同步、零 `tokio` 依赖且兼容 MSRV 1.88）。

#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

/// 持有期间独占 `<home>/main-store.json.lock`；Drop 自动解锁并关闭句柄。
pub(crate) struct StoreFileLock {
    file: File,
}

impl StoreFileLock {
    pub(crate) fn acquire(dir: &Path) -> io::Result<Self> {
        let lock_path = dir.join(crate::FILE_LOCK);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)?;
        lock_exclusive(&file)?;
        Ok(Self { file })
    }
}

impl Drop for StoreFileLock {
    fn drop(&mut self) {
        unlock_exclusive(&self.file);
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;

    #[repr(C)]
    #[derive(Default)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LockFileEx(
            h_file: *mut c_void,
            dw_flags: u32,
            dw_reserved: u32,
            n_number_of_bytes_to_lock_low: u32,
            n_number_of_bytes_to_lock_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;

        fn UnlockFileEx(
            h_file: *mut c_void,
            dw_reserved: u32,
            n_number_of_bytes_to_unlock_low: u32,
            n_number_of_bytes_to_unlock_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
    }

    pub(super) fn lock_exclusive(file: &File) -> io::Result<()> {
        let mut ol = Overlapped::default();
        // SAFETY: file 持有有效 Win32 文件句柄；ol 为全零有效 OVERLAPPED。
        let ok = unsafe {
            LockFileEx(
                file.as_raw_handle(),
                LOCKFILE_EXCLUSIVE_LOCK,
                0,
                1,
                0,
                &raw mut ol,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(super) fn unlock_exclusive(file: &File) {
        let mut ol = Overlapped::default();
        // SAFETY: file 持有有效句柄；对同一区间 [0, 1) 幂等解锁。
        let _ = unsafe { UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &raw mut ol) };
    }
}

#[cfg(not(windows))]
mod platform {
    use std::fs::File;
    use std::io;
    use std::os::unix::io::AsRawFd;

    const LOCK_EX: i32 = 2;
    const LOCK_UN: i32 = 8;

    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }

    pub(super) fn lock_exclusive(file: &File) -> io::Result<()> {
        loop {
            // SAFETY: file 持有有效 fd；flock 仅操作该 fd 对应的文件锁。
            let r = unsafe { flock(file.as_raw_fd(), LOCK_EX) };
            if r == 0 {
                return Ok(());
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
    }

    pub(super) fn unlock_exclusive(file: &File) {
        // SAFETY: file 持有有效 fd；幂等解锁。
        let _ = unsafe { flock(file.as_raw_fd(), LOCK_UN) };
    }
}

use platform::{lock_exclusive, unlock_exclusive};
