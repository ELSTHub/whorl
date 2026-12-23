//! `FileLock`（runtime.json 跨进程文件锁）的 Windows 实现：LockFileEx 锁 [0,1)。
//! Go 参照：filelock_windows.go。

use std::fs::{File, OpenOptions};
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LockFileEx, UnlockFileEx};
use windows::Win32::System::IO::OVERLAPPED;

use crate::error::ProcError;

/// 对 path 文件加阻塞排它区间锁 [0,1)，返回持有锁的文件句柄（Drop 解锁）。
pub(crate) fn acquire_file_lock(path: &Path) -> Result<File, ProcError> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).map_err(|e| ProcError::LockDir {
            path: path.display().to_string(),
            detail: e.to_string(),
        })?;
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
    let h = HANDLE(f.as_raw_handle());
    // OVERLAPPED 全零：从偏移 0 开始；不带 FAIL_IMMEDIATELY 即阻塞等待。
    let mut ol = OVERLAPPED::default();
    // SAFETY: f 在本函数整个作用域内持有有效文件句柄；ol 是有效的 OVERLAPPED。
    let r = unsafe { LockFileEx(h, LOCKFILE_EXCLUSIVE_LOCK, None, 1, 0, &raw mut ol) };
    if let Err(e) = r {
        drop(f);
        return Err(ProcError::LockFileEx {
            path: path.display().to_string(),
            detail: e.to_string(),
        });
    }
    Ok(f)
}

/// 对已经锁住的文件解锁（幂等；失败忽略，与 Go 一致）。
pub(crate) fn release_file_lock(f: &File) {
    let h = HANDLE(f.as_raw_handle());
    let mut ol = OVERLAPPED::default();
    // SAFETY: f 仍然有效；对同一区域 [0,1) 解锁。
    let _ = unsafe { UnlockFileEx(h, None, 1, 0, &raw mut ol) };
}

/// 对已打开文件加排它区间锁 [0,1)（供目录锁复用）。
pub(crate) fn lock_exclusive_once(f: &File) -> Result<(), String> {
    let h = HANDLE(f.as_raw_handle());
    let mut ol = OVERLAPPED::default();
    // SAFETY: f 有效且在本调用期间存活；ol 有效。
    unsafe { LockFileEx(h, LOCKFILE_EXCLUSIVE_LOCK, None, 1, 0, &raw mut ol) }
        .map_err(|e| e.to_string())
}
