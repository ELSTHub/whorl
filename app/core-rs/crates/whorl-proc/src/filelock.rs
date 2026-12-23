//! 跨进程排它文件锁（runtime.json 的 `.lock`）。Drop 时解锁并关闭句柄。
//!
//! 与 Go 一致：Windows 用 LockFileEx 锁 [0,1) 字节区间，Unix 用 flock(LOCK_EX)。

use std::fs::File;
use std::path::{Path, PathBuf};

use crate::error::ProcError;

/// 一把已持有的跨进程排它文件锁。`Drop` 时解锁并关闭文件句柄。
pub struct FileLock {
    file: Option<File>,
    path: PathBuf,
}

impl FileLock {
    /// 对 `path` 加阻塞排它锁（拿不到就等）。父目录不存在会自动以默认权限创建。
    pub fn acquire(path: impl AsRef<Path>) -> Result<Self, ProcError> {
        let path = path.as_ref().to_path_buf();
        let file = crate::filelock_platform::acquire_file_lock(&path)?;
        Ok(Self {
            file: Some(file),
            path,
        })
    }

    /// 被锁文件的路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 显式解锁（幂等）。Drop 时自动调用。
    pub fn release(&mut self) {
        if let Some(f) = self.file.take() {
            crate::filelock_platform::release_file_lock(&f);
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        self.release();
    }
}
