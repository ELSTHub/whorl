//! `ChildGuard`：包装 tokio 子进程；Windows 用 kill-on-close 的 Job Object，
//! Unix 用独立进程组（setpgid）；Drop 时杀整棵树。Go 参照：job_*.go / sysproc_*.go。
//!
//! 签名说明：对应 Go launcher.go 的 exec.Command + configureSysProcAttr + Start +
//! attachJob + killPID。这里用一个显式参数结构 `ChildSpec` 承接 Go 各处拼装的部分。

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, Command};

use crate::error::ProcError;
use crate::proc_platform::{attach_job_platform, kill_pid};

/// 拉起子进程的参数（对应 Go `exec.Command(name, args...)` + Env/Dir + SysProcAttr）。
#[derive(Debug, Clone)]
pub struct ChildSpec {
    /// 可执行文件路径或名字（Go `exec.Command` 的 name）。
    pub program: String,
    /// 参数列表（Go `exec.Command` 的 args...）。
    pub args: Vec<String>,
    /// 子进程环境，每项 `KEY=VALUE`。**非空即全量覆盖**：先 `env_clear` 再逐条写入，
    /// 宿主环境里没被这里覆盖的键不会进子进程（对应 Go `cmd.Env = kernel.OverrideEnv(os.Environ(), ...)`）。
    /// 空 = 完全继承宿主环境。
    pub env: Vec<String>,
    /// 工作目录（Go `cmd.Dir`）。
    pub cwd: Option<PathBuf>,
    /// 子进程 stdout 落盘路径（None 时丢弃，对应 Go 里 `cmd.Stdout = logFile`）。
    pub stdout: Option<PathBuf>,
    /// 子进程 stderr 落盘路径（None 时丢弃）。
    pub stderr: Option<PathBuf>,
    /// 后台运行（`whorl open --detach`）：**不挂 Job、Drop 时不杀进程树**，
    /// 让子进程在本进程退出后继续存活。
    ///
    /// 默认 false：普通路径必须挂 Job（Windows `KILL_ON_JOB_CLOSE` / Unix 进程组），
    /// 否则父进程退出后内核会成为孤儿，且无人回收 runtime 记录。
    pub detach: bool,
}

impl ChildSpec {
    /// 只给程序名与参数，继承父环境、默认 cwd。
    #[must_use]
    pub fn new(
        program: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            env: Vec::new(),
            cwd: None,
            stdout: None,
            stderr: None,
            detach: false,
        }
    }
    /// 设置子进程环境（非空即全量覆盖，见 [`ChildSpec::env`]）。
    #[must_use]
    pub fn env(mut self, env: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.env = env.into_iter().map(Into::into).collect();
        self
    }
    /// 设置工作目录。
    #[must_use]
    pub fn cwd(mut self, cwd: impl Into<PathBuf>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }
    /// 把 stdout 重定向到文件（追加不存在则创建）。
    #[must_use]
    pub fn stdout(mut self, path: impl Into<PathBuf>) -> Self {
        self.stdout = Some(path.into());
        self
    }
    /// 把 stderr 重定向到文件。
    #[must_use]
    pub fn stderr(mut self, path: impl Into<PathBuf>) -> Self {
        self.stderr = Some(path.into());
        self
    }
    /// 后台运行：不挂 Job、Drop 不杀进程树（`open --detach`）。
    #[must_use]
    pub fn detach(mut self, detach: bool) -> Self {
        self.detach = detach;
        self
    }
}

/// 被托管的子进程：持有 tokio Child 与平台级的"整棵树"句柄（Windows Job / Unix 进程组）。
pub struct ChildGuard {
    child: Option<Child>,
    /// 非 `Child::spawn` 拉起的进程（如 CreateProcessW 句柄继承）：按 pid 探活与回收。
    external_pid: Option<u32>,
    pid: Option<u32>,
    #[cfg(windows)]
    job: Option<crate::job_windows::JobHandle>,
    #[cfg(not(windows))]
    job: Option<crate::job_other::JobHandle>,
    /// 强杀前等待软终止的宽限（对应 Go `killPID(pid, grace)` 的 grace）。
    grace: Duration,
    reaped: bool,
    /// 后台运行：Drop 时不杀进程树（见 [`ChildSpec::detach`]）。
    detached: bool,
}

impl ChildGuard {
    /// 对应 Go：exec.Command + configureSysProcAttr（Windows: CREATE_NEW_PROCESS_GROUP，
    /// Unix: Setsid）+ Start + attachJob(pid)。`grace=Duration::ZERO` 时用默认 5s。
    pub async fn spawn(spec: ChildSpec, grace: Duration) -> Result<ChildGuard, ProcError> {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args).stdin(Stdio::null());
        // Go launcher.go:585 用 `O_CREATE|O_TRUNC|O_WRONLY`：每次启动都是**全新**日志，
        // tail_file 与排障不能读到上一次运行的残留。
        let open_log_file = |path: &std::path::Path| -> Option<std::fs::File> {
            std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(path)
                .ok()
        };
        let open_log = |p: &Option<PathBuf>| -> Stdio {
            match p.as_deref().and_then(open_log_file) {
                Some(f) => Stdio::from(f),
                None => Stdio::null(),
            }
        };
        // stdout / stderr 常常是同一个路径（launcher 的 kernel.log）：只开一次并 dup，
        // 两个句柄共享同一个文件指针 —— 与 Go 把同一个 *os.File 给 Stdout/Stderr 一致。
        // 各开一次会得到两个独立偏移，子进程的 stdout/stderr 会互相覆盖。
        let (stdout, stderr) = match (&spec.stdout, &spec.stderr) {
            (Some(o), Some(e)) if o == e => match open_log_file(o) {
                Some(f) => match f.try_clone() {
                    Ok(clone) => (Stdio::from(f), Stdio::from(clone)),
                    Err(_) => (Stdio::from(f), Stdio::null()),
                },
                None => (Stdio::null(), Stdio::null()),
            },
            _ => (open_log(&spec.stdout), open_log(&spec.stderr)),
        };
        cmd.stdout(stdout);
        cmd.stderr(stderr);
        // 全量覆盖（Go launcher.go:576 `cmd.Env = kernel.OverrideEnv(os.Environ(), kernel.Env(...))`）：
        // 只用 `cmd.envs` 是叠加语义，宿主里被 launcher 刻意剔掉的 LC_MESSAGES / LC_TIME /
        // XDG_CACHE_HOME / FONTCONFIG_* 会活进子进程 —— P0-1「设了 --lang=de-DE 但 ICU 恒为 zh-CN」的复发路径。
        if !spec.env.is_empty() {
            cmd.env_clear();
            cmd.envs(spec.env.iter().filter_map(|kv| {
                kv.split_once('=')
                    .map(|(k, v)| (k.to_string(), v.to_string()))
            }));
        }
        if let Some(cwd) = &spec.cwd {
            cmd.current_dir(cwd);
        }
        #[cfg(unix)]
        {
            // SAFETY: pre_exec 闭包只调用 async-signal-safe 的 setpgid(0,0)。
            // 让子进程成为新进程组组长（pgid == pid），对应 Go 的 Setsid 语义。
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setpgid(0, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        #[cfg(windows)]
        {
            // Windows：CREATE_NEW_PROCESS_GROUP 只影响控制台事件分发（Rewind 依赖其语义）。
            // 进程树的连带清理靠 attach_job 的 KILL_ON_JOB_CLOSE。
            use windows::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP.0 | CREATE_NO_WINDOW.0);
        }
        // detach（`open --detach`）时调用方可能用管道/子进程捕获 stdout/stderr。
        // Windows 的 CreateProcess 会继承所有带 HANDLE_FLAG_INHERIT 的句柄：内核
        // 即使已把 stdout/stderr 重定向到日志文件，仍会继承调用方的管道写端，导致
        // 调用方（`whorl open --detach` 的父 shell / CI / Node spawnSync）在 whorl
        // 退出后继续阻塞到浏览器关闭。spawn 前临时清掉当前进程 std 句柄的继承位，
        // spawn 后恢复；日志文件自身的句柄由 std 标成可继承，不受影响。
        #[cfg(windows)]
        let _inherit_guard = if spec.detach {
            Some(StdInheritGuard::disable())
        } else {
            None
        };
        let child = cmd.spawn().map_err(|e| ProcError::Spawn(e.to_string()))?;
        let pid = child.id();
        let grace = if grace.is_zero() {
            Duration::from_secs(5)
        } else {
            grace
        };
        // detach 时**不能**挂 Job：Windows 的 KILL_ON_JOB_CLOSE 会在本进程退出
        // （句柄关闭）时连带杀掉整棵树，与"后台继续跑"直接矛盾。
        let job = if spec.detach {
            None
        } else {
            pid.and_then(attach_job_platform)
        };
        Ok(ChildGuard {
            child: Some(child),
            external_pid: None,
            pid,
            job,
            grace,
            reaped: false,
            detached: spec.detach,
        })
    }

    /// 包装已通过外部方式（如 CreateProcessW 句柄继承）拉起的进程，复用 Job 托管与回收语义。
    pub(crate) fn from_external_pid(pid: u32, detach: bool, grace: Duration) -> ChildGuard {
        let grace = if grace.is_zero() {
            Duration::from_secs(5)
        } else {
            grace
        };
        let job = if detach {
            None
        } else {
            attach_job_platform(pid)
        };
        ChildGuard {
            child: None,
            external_pid: Some(pid),
            pid: Some(pid),
            job,
            grace,
            reaped: false,
            detached: detach,
        }
    }

    /// 子进程 pid（尚未 spawn 成功则为 None）。
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// 是否成功挂上了 Job（Windows）；Unix/失败为 false。
    #[must_use]
    pub fn has_job(&self) -> bool {
        self.job.is_some()
    }

    /// 等待子进程退出并回收（async）。返回退出状态描述（成功/信号/错误）。
    pub async fn wait(&mut self) -> Result<std::process::ExitStatus, ProcError> {
        let Some(child) = self.child.as_mut() else {
            return Err(ProcError::Wait("子进程句柄已取出".to_string()));
        };
        let status = child
            .wait()
            .await
            .map_err(|e| ProcError::Wait(e.to_string()))?;
        self.reaped = true;
        Ok(status)
    }

    /// 等待子进程退出，最多 `timeout`；返回是否已退出（超时返回 false）。
    pub async fn wait_timeout(&mut self, timeout: Duration) -> bool {
        if let Some(pid) = self.external_pid {
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                if !crate::proc_platform::process_alive(pid) {
                    self.reaped = true;
                    return true;
                }
                if tokio::time::Instant::now() >= deadline {
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        let Some(child) = self.child.as_mut() else {
            return true;
        };
        match tokio::time::timeout(timeout, child.wait()).await {
            Ok(Ok(_)) => {
                self.reaped = true;
                true
            }
            _ => false,
        }
    }

    /// 对应 Go `killPID(pid, grace)`：软终止 → 等 grace → 强杀整棵树。
    /// 对 Job 托管的子进程，先 TerminateJobObject 连带子孙，再走直系兜底。
    pub fn kill(&mut self) {
        if let Some(job) = &self.job {
            job.terminate();
        }
        if let Some(pid) = self.pid {
            kill_pid(pid, self.grace);
        }
        // 立即 non-blocking 回收，避免僵尸。
        if let Some(child) = self.child.as_mut() {
            let _ = child.try_wait();
        }
    }

    /// 取回底层的 tokio Child（例如 launcher 需要自带 wait 循环；之后 ChildGuard 不再管理它）。
    pub fn take_child(&mut self) -> Option<Child> {
        self.child.take()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        // detach：子进程要活过本进程，一个字节都不动。
        if self.detached {
            return;
        }
        // Drop 时杀整棵树（对应 Go：调用方 killSession / Close 的清理语义）。
        // 若子进程已自然退出，这里幂等且无害。
        if !self.reaped {
            self.kill();
        }
        // 关闭 Job 句柄（KILL_ON_JOB_CLOSE → 树里残余进程一起走）。
        if let Some(mut job) = self.job.take() {
            job.close();
        }
    }
}

/// Windows：spawn 期间临时让当前进程的 stdin/stdout/stderr 句柄不可继承。
///
/// 仅用于 `detach` 子进程：调用方可能用管道捕获 whorl 的输出，若内核继承了这些
/// 管道写端，调用方会一直等到内核退出才读到 EOF（表现为 `open --detach` 卡死）。
/// Drop 时恢复原来的继承位，避免影响后续正常 spawn。
#[cfg(windows)]
struct StdInheritGuard {
    saved: Vec<(windows::Win32::Foundation::HANDLE, u32)>,
}

#[cfg(windows)]
impl StdInheritGuard {
    fn disable() -> Self {
        use windows::Win32::Foundation::{
            GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
        };
        use windows::Win32::System::Console::{
            GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        };
        let mut saved = Vec::new();
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: GetStdHandle 只查询当前进程标准句柄；失败返回 Err，跳过。
            let Ok(h): Result<HANDLE, _> = (unsafe { GetStdHandle(which) }) else {
                continue;
            };
            if h.is_invalid() {
                continue;
            }
            let mut flags: u32 = 0;
            // SAFETY: h 是刚取到的标准句柄，flags 是有效可写 u32。
            if unsafe { GetHandleInformation(h, &mut flags) }.is_ok()
                && (flags & HANDLE_FLAG_INHERIT.0) != 0
            {
                // SAFETY: h 有效且当前带继承位；只清继承位，不关闭句柄。
                if unsafe {
                    SetHandleInformation(
                        h,
                        HANDLE_FLAG_INHERIT.0,
                        windows::Win32::Foundation::HANDLE_FLAGS(0),
                    )
                }
                .is_ok()
                {
                    saved.push((h, flags));
                }
            }
        }
        Self { saved }
    }
}

#[cfg(windows)]
impl Drop for StdInheritGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        for (h, flags) in &self.saved {
            // SAFETY: h 来自 spawn 前的 GetStdHandle 且仍由进程持有；恢复原标志。
            let _ = unsafe {
                SetHandleInformation(
                    *h,
                    HANDLE_FLAG_INHERIT.0,
                    windows::Win32::Foundation::HANDLE_FLAGS(*flags),
                )
            };
        }
    }
}
