//! 非 Windows 平台的空实现：unix 靠进程组（setpgid + kill(-pid)）杀整棵树。

/// 对应 Go `jobHandle`（非 Windows 空类型）。
pub(crate) struct JobHandle;

impl JobHandle {
    /// 对应 Go `(*jobHandle).Terminate`：非 Windows 无操作。
    pub(crate) fn terminate(&self) {}

    /// 对应 Go `(*jobHandle).Close`：非 Windows 无操作。
    pub(crate) fn close(&mut self) {}
}

/// 对应 Go `attachJob`：非 Windows 返回 None。
pub(crate) fn attach_job(_pid: u32) -> Option<JobHandle> {
    None
}
