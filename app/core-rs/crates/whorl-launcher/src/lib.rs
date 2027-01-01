//! 启动器：PlanLaunch → 起内核 → CDP 握手 → 注入自检 → 预热栅栏 → runtime.json；verify 比对；adoptOrOpen
//!
//! 第一轮只含**规划层**（不需要 CDP / 不需要真实内核）：
//! - [`launchargs`]：`PlanLaunch` 的逐字移植（`/args` 端点与真启动共用的构造路径）
//! - [`kernelpath`]：`ResolveKernel` 目录扫描、`WHORL_KERNEL` 环境变量、版本排序
//! - [`cleanup`]：启动清理三开关（cache / cookie / storage）
//! - [`prefs`]：往 profile 写 `Default/Preferences`
//! - [`cmdline`]：`/proc/<pid>/cmdline` 形态无关解析
//! - [`runtime`]：runtime.json / `Session` 的序列化字段
//! - [`targetlock`]：按 windowId 的 CDP target 互斥
//! - [`openmode`]：`resolveOpenMode`
//! - [`graceful`]：关闭顺序（CDP Browser.close → 超时强杀）
//!
//! 第二轮：Open 主流程、verify、adopt、selfcheck、extinject、proxyauth。
//!
//! 与 Go 的对应关系：每个模块头标注了源文件；逻辑、常量、字符串（错误消息、日志键、
//! 路径名）逐字对应，不"顺手改进"行为。

pub mod adopt;
pub mod cleanup;
pub mod cmdline;
pub(crate) mod deps;
pub mod extinject;
pub mod graceful;
pub mod handover;
pub mod kernelpath;
pub mod launchargs;
pub mod open;
pub mod openmode;
pub(crate) mod paths;
pub mod prefs;
pub mod profile_archive;
pub mod proxyauth;
pub(crate) mod proxybridge;
pub mod risk;
pub mod runtime;
pub mod selfcheck;
pub mod store_guard;
pub mod targetlock;
pub mod verify;
pub mod window_patch;
pub mod zerocdp;

use std::path::PathBuf;

pub use adopt::{RecordOwnership, adopt_or_open};
pub use handover::{HandoverState, handover_to_headful, handover_to_headless};
pub use launchargs::{
    LaunchOpts, LaunchPlan, plan_launch, resolve_fingerprint_noise, resolve_swiftshader,
};
pub use open::{Manager, OpenOptions, Session};
pub use openmode::{OpenMode, resolve_open_mode};
pub use runtime::{
    RuntimeRecord, list_runtime, read_runtime, record_of, remove_runtime, write_runtime,
};
pub use selfcheck::{InjectionMode, InjectionUnavailable};
pub use verify::{
    Actual, HardFields, Row, Summary, compare, compare_with_proxy, count_fail, count_hard,
    hard_total, is_port_owner_mismatch, summarize, verify, verify_session, verify_window,
};

// ---- 运行态相关文件名（Go launcher.go 的 const 块） ----

/// `runtime.json`：磁盘上的运行态记录。
pub const FILE_RUNTIME: &str = "runtime.json";
/// `profiles/`：每个窗口一个数据目录。
pub const DIR_PROFILES: &str = "profiles";
/// `logs/`：内核日志。
pub const DIR_LOGS: &str = "logs";
/// `plugins/`：本地插件库 `<home>/plugins/<id>/manifest.json`。
pub const DIR_PLUGINS: &str = "plugins";
/// `whorl-inject-ext/`：临时 MV3 注入扩展目录（profile 内）。
pub const DIR_INJECT_EXT: &str = "whorl-inject-ext";

/// 环境变量名（Go kernelpath.go）。
pub const ENV_KERNEL: &str = "WHORL_KERNEL";
/// 显式内核目录。
pub const ENV_KERNEL_DIR: &str = "WHORL_KERNEL_DIR";
/// 数据目录。
pub const ENV_HOME: &str = "WHORL_HOME";

/// launcher 的错误类型（本 crate 唯一错误枚举）。
#[derive(Debug, thiserror::Error)]
pub enum LauncherError {
    /// 启动清理：profile 路径无法绝对化。
    #[error("启动清理: 解析 profile 路径失败: {0}")]
    CleanAbs(String),
    /// 启动清理：目标越界（整体放弃，一个都不删）。
    #[error("启动清理: 目标越界 {target} 不在 {root} 之内")]
    CleanEscape {
        /// 越界的目标。
        target: String,
        /// 允许的根。
        root: String,
    },
    /// 文件系统错误：`op` 是动作名，`path` 是对象。
    #[error("{op} {path}: {source}")]
    Io {
        /// 动作名（如"写 runtime.json"）。
        op: &'static str,
        /// 对象路径。
        path: PathBuf,
        /// 底层错误。
        #[source]
        source: std::io::Error,
    },
    /// JSON 序列化 / 反序列化错误。
    #[error("{op} {path}: {source}")]
    Json {
        /// 动作名。
        op: &'static str,
        /// 对象路径。
        path: PathBuf,
        /// 底层错误。
        #[source]
        source: serde_json::Error,
    },
    /// /proc/<pid>/cmdline 里的端口不是数字。
    #[error("内核参数里的端口不是数字: {0:?}")]
    PortNotNumeric(String),
    /// /proc/<pid>/cmdline 形态异常（su/PAM 会话把 argv 拼成单串）。
    #[error(
        "pid {pid} 的 cmdline 形态异常（{len} 字节，未按 NUL 分隔 argv，疑似 su/PAM 会话整合），其中也找不到 {flag}: {cmdline}"
    )]
    CmdlineCollapsed {
        /// 进程 id。
        pid: i64,
        /// 原始字节数。
        len: usize,
        /// 要找的 flag。
        flag: &'static str,
        /// 截断后的 cmdline。
        cmdline: String,
    },
    /// /proc/<pid>/cmdline 里没有端口 flag。
    #[error("pid {pid} 的 cmdline 里没有 {flag}")]
    CmdlineNoPort {
        /// 进程 id。
        pid: i64,
        /// 要找的 flag。
        flag: &'static str,
    },
    /// 注入没落地：与 Go `*InjectionUnavailable` 对应（server 映射 500 injection_unavailable）。
    #[error("{0}")]
    InjectionUnavailable(String),
    /// 内核活着但注入链已断（Go `*InjectionLost`）。
    #[error("窗口 {window_id}（pid {pid}, port {port}）注入链已断: {reason}")]
    InjectionLost {
        /// 窗口 id。
        window_id: String,
        /// 内核 pid。
        pid: i64,
        /// CDP 端口。
        port: i64,
        /// 原因。
        reason: String,
    },
    /// 端口监听者不是本环境的进程（Go `*PortOwnerMismatch`）。
    #[error(
        "port_owner_mismatch: 端口 {port} 的监听者是 pid {actual}，不是本环境记录的 pid {expected}（拒绝读回/写页面，避免跨环境串台）"
    )]
    PortOwnerMismatch {
        /// CDP 端口。
        port: i64,
        /// 期望 pid。
        expected: i64,
        /// 实际监听者。
        actual: i64,
    },
    /// 窗口当前没有运行中的实例。
    #[error("窗口 {0} 未在运行")]
    WindowNotRunning(String),
    /// 严格一致性门禁阻断启动（`strict_consistency_gate=true` 且存在 `Error` 级自洽问题）。
    #[error("{0}")]
    ConsistencyGate(String),
    /// 其他启动器错误（文案与 Go 对齐）。
    #[error("{0}")]
    Other(String),
}

impl LauncherError {
    /// 是否是 [`LauncherError::PortOwnerMismatch`]（Go `IsPortOwnerMismatch`）。
    #[must_use]
    pub fn is_port_owner_mismatch(&self) -> bool {
        matches!(self, Self::PortOwnerMismatch { .. })
    }

    /// 是否是 [`LauncherError::InjectionUnavailable`]（Go `IsInjectionUnavailable`）。
    #[must_use]
    pub fn is_injection_unavailable(&self) -> bool {
        matches!(self, Self::InjectionUnavailable(_))
    }

    /// 是否是 [`LauncherError::ConsistencyGate`]。
    #[must_use]
    pub fn is_consistency_gate(&self) -> bool {
        matches!(self, Self::ConsistencyGate(_))
    }
}

/// 接管失败清单里的一条（Go `*InjectionLost`）：窗口还在跑，但注入链没恢复。
///
/// [`Manager::reattach_all`] 的 `lost` 返回值。调用方必须把它显式报出来
/// （API 字段 + 日志），不能静默降级：这些窗口后续导航会读到真实指纹。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InjectionLost {
    /// 窗口 id。
    pub window_id: String,
    /// 内核 pid。
    pub pid: i64,
    /// CDP 端口。
    pub port: i64,
    /// 原因。
    pub reason: String,
}

/// Go `launcher.safeName`：只保留 `[A-Za-z0-9_-]`，其余替换成 `_`；空串返回 `unknown`。
#[must_use]
pub fn safe_name(s: &str) -> String {
    if s.is_empty() {
        return String::from("unknown");
    }
    s.chars()
        .map(|r| {
            if r.is_ascii_lowercase()
                || r.is_ascii_uppercase()
                || r.is_ascii_digit()
                || r == '-'
                || r == '_'
            {
                r
            } else {
                '_'
            }
        })
        .collect()
}

/// Windows 默认不区分大小写。只折叠比较键，保留实际目录和窗口 ID。
#[must_use]
pub fn profile_key(id: &str) -> String {
    let mut key = safe_name(id);
    if cfg!(windows) {
        key.make_ascii_lowercase();
    }
    key
}

/// 检查旧版导入的窗口是否共用同一数据目录。
///
/// # Errors
/// 发现其他窗口映射到该目录时返回冲突说明。
pub fn check_profile(windows: &[whorl_model::Window], id: &str) -> Result<(), String> {
    let key = profile_key(id);
    if let Some(other) = windows
        .iter()
        .find(|w| w.id != id && profile_key(&w.id) == key)
    {
        return Err(format!(
            "窗口 {id} 与 {} 共用 Profile 目录，请先解决窗口 ID 冲突",
            other.id
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_conflicts_follow_platform_directory_names() {
        let windows = [whorl_model::Window {
            id: "Account01".into(),
            ..Default::default()
        }];
        assert!(check_profile(&windows, "Account01").is_ok());
        assert_eq!(check_profile(&windows, "account01").is_err(), cfg!(windows));
        assert!(check_profile(&windows, "Account02").is_ok());
    }

    #[test]
    fn safe_name_matches_go() {
        assert_eq!(safe_name(""), "unknown");
        assert_eq!(safe_name("win_abc-01"), "win_abc-01");
        // Go safeName 只保留 [A-Za-z0-9_-]，`.` 也替换成 `_`。
        assert_eq!(safe_name("a/b c.txt"), "a_b_c_txt");
        assert_eq!(safe_name("中文"), "__");
    }
}
