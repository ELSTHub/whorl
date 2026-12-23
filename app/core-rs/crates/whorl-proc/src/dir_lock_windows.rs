//! 目录锁的 Windows 实现：对同级文件 `<dir>.lock` 加 LockFileEx 排它字节区间锁。
//! Go 参照：extlock_windows.go。
//!
//! 锁文件放在目录**旁边**（`<dir>.lock`），不能放进被锁目录里——否则 Chromium 会把
//! 多出来的 `.lock` 当成未知资源、扩展被静默丢弃。

use std::path::Path;

use crate::error::ProcError;

/// Go：`dirLockSuffix = ".lock"`
pub const DIR_LOCK_SUFFIX: &str = ".lock";

/// 对 `<dir>.lock` 加阻塞排它锁，返回持有锁的文件（Drop 时由 `release_dir_lock` 解锁）。
pub(crate) fn acquire_dir_lock(dir: &Path) -> Result<std::fs::File, ProcError> {
    let lock_path = dir_lock_path(dir);
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| ProcError::DirLockOpen {
            path: lock_path.display().to_string(),
            detail: e.to_string(),
        })?;
    // 复用 FileLock 的底层 LockFileEx 逻辑：同一区间 [0,1)。
    crate::filelock_platform::lock_exclusive_once(&f).map_err(|detail| ProcError::LockFileEx {
        path: lock_path.display().to_string(),
        detail,
    })?;
    Ok(f)
}

/// Go：`lockPath := filepath.Join(filepath.Dir(dir), filepath.Base(dir)+dirLockSuffix)`
#[must_use]
pub fn dir_lock_path(dir: &Path) -> std::path::PathBuf {
    let parent = dir.parent().filter(|p| !p.as_os_str().is_empty());
    let base = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = format!("{base}{DIR_LOCK_SUFFIX}");
    match parent {
        Some(p) => p.join(name),
        None => std::path::PathBuf::from(name),
    }
}

pub(crate) fn release_dir_lock(f: &std::fs::File) {
    crate::filelock_platform::release_file_lock(f);
}
