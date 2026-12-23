//! whorl-proc 的错误类型。Go 侧的错误文案在这里逐字保留。

#[derive(Debug, thiserror::Error)]
pub enum ProcError {
    /// 拉起子进程失败（可执行文件不存在 / 权限等）
    #[error("起子进程失败: {0}")]
    Spawn(String),
    /// 等待子进程失败
    #[error("等待子进程失败: {0}")]
    Wait(String),
    /// Go：`errors.New("分配端口需要数据目录（锁文件落 <home>/ports）")`
    #[error("分配端口需要数据目录（锁文件落 <home>/ports）")]
    PortHomeRequired,
    /// Go：`fmt.Errorf("建端口目录失败: %w", err)`
    #[error("建端口目录失败: {detail}")]
    PortDir { detail: String },
    /// Go：`fmt.Errorf("占端口锁 %s 失败: %w", path, err)`
    #[error("占端口锁 {path} 失败: {detail}")]
    PortLock { path: String, detail: String },
    /// Go：`fmt.Errorf("清理残留锁 %s 失败: %w", path, err)`
    #[error("清理残留锁 {path} 失败: {detail}")]
    StaleLock { path: String, detail: String },
    /// Go：`fmt.Errorf("端口区间 %d-%d 全部被占用", start, end)`
    #[error("端口区间 {start}-{end} 全部被占用")]
    PortsExhausted { start: u16, end: u16 },
    /// Go：`errPortTaken`（内部扫描时跳过；对外不直接返回）
    #[error("端口已被预留")]
    PortTaken,
    /// Go：`fmt.Errorf("建锁文件目录失败（%s）: %w", path, err)`
    #[error("建锁文件目录失败（{path}）: {detail}")]
    LockDir { path: String, detail: String },
    /// Go：`fmt.Errorf("打开锁文件失败（%s）: %w", path, err)`
    #[error("打开锁文件失败（{path}）: {detail}")]
    LockOpen { path: String, detail: String },
    /// Go：`fmt.Errorf("LockFileEx 失败（%s）: %w", path, callErr)`
    #[error("LockFileEx 失败（{path}）: {detail}")]
    LockFileEx { path: String, detail: String },
    /// Go：`fmt.Errorf("flock 失败（%s）: %w", path, lerr)`
    #[error("flock 失败（{path}）: {detail}")]
    Flock { path: String, detail: String },
    /// Go：`fmt.Errorf("打开目录锁文件失败（%s）: %w", lockPath, err)`
    #[error("打开目录锁文件失败（{path}）: {detail}")]
    DirLockOpen { path: String, detail: String },
    /// Go：`fmt.Errorf("打开目录失败: %w", err)`
    #[error("打开目录失败: {detail}")]
    DirOpen { detail: String },
    /// Go：`fmt.Errorf("flock 失败: %w", lerr)`（目录锁）
    #[error("flock 失败: {detail}")]
    DirFlock { detail: String },
}
