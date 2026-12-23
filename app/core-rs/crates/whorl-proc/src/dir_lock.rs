//! 扩展目录的目录级互斥（Go extlock.go 的 lockDir）。
//!
//! Unix 对目录本身 flock；Windows 对同级 `<dir>.lock` 加 LockFileEx。语义一致：
//! 阻塞直到拿到排它锁，返回的 guard Drop 时释放。

use std::fs::File;
use std::path::{Path, PathBuf};

use crate::error::ProcError;

/// 一把已持有的目录排它锁。
pub struct DirLock {
    file: Option<File>,
    path: PathBuf,
}

impl DirLock {
    /// 对应 Go `lockDir(dir)`。
    pub fn acquire(dir: impl AsRef<Path>) -> Result<Self, ProcError> {
        let dir = dir.as_ref();
        let file = crate::dir_lock_platform::acquire_dir_lock(dir)?;
        let path = crate::dir_lock_platform::dir_lock_path(dir);
        Ok(Self {
            file: Some(file),
            path,
        })
    }

    /// 被锁对象：Unix 是目录本身，Windows 是同级 `<dir>.lock` 文件。
    #[must_use]
    pub fn lock_path(&self) -> &Path {
        &self.path
    }

    /// 显式释放（幂等）。Drop 时自动调用。
    pub fn release(&mut self) {
        if let Some(file) = self.file.take() {
            crate::dir_lock_platform::release_dir_lock(&file);
        }
    }
}

impl Drop for DirLock {
    fn drop(&mut self) {
        self.release();
    }
}
