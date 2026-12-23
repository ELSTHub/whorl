//! Windows Job Object：KILL_ON_JOB_CLOSE 让"关掉 Job 句柄 = 树里所有进程一起被杀"。
//! Go 参照：job_windows.go。

use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};
use windows::core::PCWSTR;

/// 用 usize 保存原生句柄，使 JobHandle 自动满足 Send + Sync（句柄值跨线程使用是安全的）。
pub(crate) struct JobHandle {
    raw: usize,
}

impl JobHandle {
    /// 对应 Go `(*jobHandle).Terminate`：立刻终止 Job 里的所有进程（含子孙）。幂等。
    pub(crate) fn terminate(&self) {
        if self.raw == 0 {
            return;
        }
        // SAFETY: raw 来自 CreateJobObjectW 成功返回的 Job 句柄；terminate 不转移所有权，
        // 句柄在 close 前一直有效；TerminateJobObject 接受任意有效 Job 句柄。
        let _ = unsafe { TerminateJobObject(HANDLE(self.raw as *mut _), 1) };
    }

    /// 对应 Go `(*jobHandle).Close`：关掉 Job 句柄。KILL_ON_JOB_CLOSE 会带走树里全部进程。
    pub(crate) fn close(&mut self) {
        if self.raw == 0 {
            return;
        }
        // SAFETY: raw 是本结构唯一持有的有效 Job 句柄；CloseHandle 之后立刻清零，避免重复关闭。
        let _ = unsafe { CloseHandle(HANDLE(self.raw as *mut _)) };
        self.raw = 0;
    }
}

impl Drop for JobHandle {
    fn drop(&mut self) {
        self.close();
    }
}

/// 对应 Go `attachJob`：创建一个 kill-on-close 的 Job 并把 pid 加入。失败返回 None（不致命）。
pub(crate) fn attach_job(pid: u32) -> Option<JobHandle> {
    if pid == 0 {
        return None;
    }
    // SAFETY: 无名称匿名 Job，传空安全属性/空名指针是 CreateJobObjectW 允许的用法。
    let job = match unsafe { CreateJobObjectW(None, PCWSTR::null()) } {
        Ok(h) => h,
        Err(_) => return None,
    };
    // SAFETY: JOBOBJECT_EXTENDED_LIMIT_INFORMATION 是 POD 结构，全零初始化合法；
    // 只设置 LimitFlags，其余字段为零表示不限制。
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: info 是有效的 JOBOBJECT_EXTENDED_LIMIT_INFORMATION，长度与类型匹配；
    // job 为刚创建的有效句柄。
    let set = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if set.is_err() {
        // SAFETY: job 有效且尚未交给其它所有者，此处释放避免泄漏。
        let _ = unsafe { CloseHandle(job) };
        return None;
    }
    // 加入 Job 需要 PROCESS_SET_QUOTA | PROCESS_TERMINATE（与 Go 一致）。
    // SAFETY: pid 来自刚 spawn 的子进程；OpenProcess 只取句柄，不转移进程所有权。
    let ph = match unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) } {
        Ok(h) => h,
        Err(_) => {
            // SAFETY: job 有效且尚未交给其它所有者，失败分支释放。
            let _ = unsafe { CloseHandle(job) };
            return None;
        }
    };
    // SAFETY: job 与 ph 都是有效句柄；ph 打开时已带所需权限集合。
    let assigned = unsafe { AssignProcessToJobObject(job, ph) };
    // SAFETY: ph 是本函数打开的进程句柄，使用后关闭，不影响 Job 内的进程。
    let _ = unsafe { CloseHandle(ph) };
    if assigned.is_err() {
        // SAFETY: job 有效且尚未交给其它所有者，失败分支释放。
        let _ = unsafe { CloseHandle(job) };
        return None;
    }
    Some(JobHandle {
        raw: job.0 as usize,
    })
}
