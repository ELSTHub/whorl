//! 主流程：Open / Close / Wait / Reattach（Go `launcher.go`）。
//!
//! 注入未落地的任何路径都走销毁性失败：杀进程树、释放端口、不注册 session、只删本进程写的记录。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, Semaphore, watch};
use whorl_cdp::{Client, PipeCdp, VersionInfo, error_text, http_json_version, ws_url_port};
use whorl_model::{Proxy, Window};
use whorl_proc::{ChildGuard, ChildSpec, PipeSpawned, PortGuard, alloc_port, spawn_pipe_child};

use crate::selfcheck::InjectionMode;
use crate::{InjectionLost, LauncherError, RecordOwnership, deps, paths};

/// 端口区间默认起点（Go `DefaultStartPort`）。
pub const DEFAULT_START_PORT: i64 = 9300;
/// 单个内核可用端口跨度（含起点，Go `DefaultPortSpan`）。
pub const DEFAULT_PORT_SPAN: i64 = 100;
/// TCP 端口上限。
pub const MAX_PORT: i64 = 65535;

/// 接管并发上限（Go `reattachConcurrency`）：4 = 8 核机器留一半给系统。
pub const REATTACH_CONCURRENCY: usize = 4;
/// 单条接管超时（Go `reattachTimeout`）：**只罩 `waitReady`**，即 [`Manager::reattach`]
/// 里的 CDP 探活；连接、注入、自检不套这个上限（对齐 Go）。
pub const REATTACH_TIMEOUT: Duration = Duration::from_secs(3);
/// 整批接管总预算（Go `reattachBudget`）：超预算的记录直接标 injectionLost，不再等。
pub const REATTACH_BUDGET: Duration = Duration::from_secs(8);

/// 把 settings.startPort 折成合法区间（Go `PortRangeFor`）。
#[must_use]
pub fn port_range_for(start: i64) -> (i64, i64) {
    let mut start = start;
    if !(1..=MAX_PORT).contains(&start) {
        start = DEFAULT_START_PORT;
    }
    let mut end = start + DEFAULT_PORT_SPAN - 1;
    if end > MAX_PORT {
        end = MAX_PORT;
    }
    (start, end)
}

/// 是否使用浏览器级 `--remote-debugging-pipe`：仅 `!debug_cdp && !detach && (enable_control || enable_pipe)`。
pub(crate) fn should_use_pipe_cdp(cfg: &OpenOptions) -> bool {
    !cfg.debug_cdp && !cfg.detach && (cfg.enable_control || cfg.enable_pipe)
}

/// 受限启动页判定：浏览器内部页、扩展页、应用商店等页面不允许注入扩展内容脚本，
/// `chrome.scripting.executeScript` 也无法在 MAIN world 执行，零 CDP 路径必然失败。
/// 返回原因（用于拒绝文案）；普通 http/https/file 页面返回 `None`。
#[must_use]
pub fn restricted_page_reason(href: &str) -> Option<&'static str> {
    let lower = href.trim().to_ascii_lowercase();
    if lower.starts_with("chrome://") {
        return Some("chrome:// 浏览器内部页");
    }
    if lower.starts_with("chrome-untrusted://") {
        return Some("chrome-untrusted:// 内部页");
    }
    if lower.starts_with("chrome-extension://") || lower.starts_with("moz-extension://") {
        return Some("扩展页面");
    }
    if lower.starts_with("devtools://") {
        return Some("DevTools 内部页");
    }
    if lower.starts_with("edge://") {
        return Some("edge:// 浏览器内部页");
    }
    if lower.starts_with("about:") {
        return Some("about: 内部页");
    }
    if lower.starts_with("view-source:") {
        return Some("view-source: 内部视图");
    }
    if lower.starts_with("https://chromewebstore.google.com")
        || lower.starts_with("https://chrome.google.com/webstore")
    {
        return Some("Chrome 应用商店页面（禁止扩展脚本注入）");
    }
    None
}

/// 生产零 CDP 路径的就绪判定：必须同时证明主注入已落地，且注入前原生
/// `navigator.webdriver` 严格为布尔 `false`。缺失/`null`/字符串等一律拒绝。
/// 上报 `mainApplied=false` 且 `href` 是受限页面时，附带可操作的启动页提示。
///
/// # Errors
/// 返回拒绝启动的原因；调用方将其映射为 [`LauncherError::InjectionUnavailable`]。
pub fn zero_cdp_ready_decision(rep: &whorl_extctl::Report) -> Result<(), String> {
    if !rep.main_applied {
        let base = "注入不可用，拒绝启动裸指纹浏览器: 注入扩展上报 mainApplied=false";
        if let Some(reason) = restricted_page_reason(&rep.href) {
            let src = if rep.source.is_empty() {
                "unknown".to_string()
            } else {
                rep.source.clone()
            };
            return Err(format!(
                "{base}（source={src} href={}；启动页属于受限页面：{reason}，扩展无法注入/无法在 MAIN world 验证；请把 startupUrl 改为普通 http/https 启动页，或加 --debug-cdp 走 CDP 注入）",
                rep.href
            ));
        }
        return Err(base.to_string());
    }
    if rep.pre_webdriver != serde_json::json!(false) {
        return Err(format!(
            "注入前原生 navigator.webdriver 不是 false（preWebdriver={}），拒绝启动",
            rep.pre_webdriver
        ));
    }
    Ok(())
}

/// 一次 open 的开关（Go `Option` + `launchConfig`）。
#[derive(Debug, Clone)]
pub struct OpenOptions {
    /// 是否无头（默认 true）。
    pub headless: bool,
    /// headful 用的 DISPLAY。
    pub display: String,
    /// 追加参数。
    pub extra_args: Vec<String>,
    /// 关掉 CDP 代理认证拦截。
    pub no_proxy_auth: bool,
    /// 等待 CDP 就绪的超时（默认 30s）。
    pub ready_timeout: Duration,
    /// 首选端口区间起点（None 用默认 9300）。
    pub start_port: Option<i64>,
    /// 首选端口区间终点（None 用起点+99）。
    pub end_port: Option<i64>,
    /// 保留字段（与 Go launchConfig 对齐）。
    pub capture_stderr: bool,
    /// 关掉注入扩展（原生路径排障用）。
    pub no_extension: bool,
    /// 网络链路结论。
    pub route: Option<deps::kernel::Route>,
    /// 已写好的 fontconfig 配置路径；空 = 不启用字体屏蔽。
    pub font_shield: String,
    /// 后台运行（`whorl open --detach`）：内核不挂 Job、调用方退出后继续存活。
    ///
    /// 注入由扩展维持（`--load-extension` 的 MV3 content script 不依赖 CDP 连接），
    /// 所以 CLI 退出后新开的页面仍然带补丁；CDP 兜底注入在连接断开后失效，
    /// 与 Go `open --detach` 的语义一致。
    pub detach: bool,
    /// 显式打开 CDP 调试端口（验收/排障/自动化测试）。生产默认 false：零 CDP，
    /// 注入扩展通过本机 extctl 通道上报就绪，命令行不含 --enable-automation/--remote-debugging-port。
    pub debug_cdp: bool,
    /// 显式允许 --no-sandbox（无沙箱容器应急）。生产默认 false。
    pub no_sandbox: bool,
    /// 显式允许 --enable-unsafe-swiftshader（无 GPU 测试机）。生产默认 false。
    pub swiftshader: bool,
    /// 按需启用增强型零 CDP 控制面扩展（`tabs/cookies/downloads/alarms` + 本地 WS 保活）。
    /// 默认 false：保持现行极薄单次握手扩展（仅 `scripting`），不改变日常窗口特征。
    pub enable_control: bool,
    /// 显式启用浏览器级 `--remote-debugging-pipe`（无 TCP 端口；日常浏览窗口默认关闭以保持真零 CDP，自动化控制面或显式按需场景才开启）。
    pub enable_pipe: bool,
    /// 有头窗口启动后不抢桌面焦点（默认 false）。
    pub no_activate: bool,
    /// 一次性临时 profile 目录覆盖（`Some` 时使用该目录并在会话关闭时彻底清理；默认 `None`）。
    pub ephemeral_profile_dir: Option<PathBuf>,
    /// 可选：MiniBlink 宿主可执行文件路径（默认取 `WHORL_MINIBLINK_HOST` 或当前可执行文件）。
    /// 供测试或非 `whorl` 主二进制调用方显式指定能识别 `__miniblink-host` 的子命令宿主。
    pub miniblink_host_bin: Option<PathBuf>,
    /// 跳过启动时的 profile 清理（导出/恢复 Cookie 的临时会话用；默认 false）。
    pub suppress_cleanup: bool,
    /// 可选 fail-closed 启动前一致性门禁：开启时若存在 `Error` 级自洽问题则拒绝启动（默认 false）。
    pub strict_consistency_gate: bool,
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            headless: true,
            display: String::new(),
            extra_args: Vec::new(),
            no_proxy_auth: false,
            ready_timeout: Duration::from_secs(30),
            start_port: None,
            end_port: None,
            capture_stderr: false,
            no_extension: false,
            route: None,
            font_shield: String::new(),
            detach: false,
            debug_cdp: false,
            no_sandbox: false,
            swiftshader: false,
            enable_control: false,
            enable_pipe: false,
            no_activate: false,
            ephemeral_profile_dir: None,
            miniblink_host_bin: None,
            suppress_cleanup: false,
            strict_consistency_gate: false,
        }
    }
}

impl OpenOptions {
    /// 设置 headless。
    #[must_use]
    pub fn with_headless(mut self, v: bool) -> Self {
        self.headless = v;
        self
    }
    /// 设置 DISPLAY。
    #[must_use]
    pub fn with_display(mut self, d: impl Into<String>) -> Self {
        self.display = d.into();
        self
    }
    /// 设置端口区间（起点越界由 [`port_range_for`] 兜底）。
    #[must_use]
    pub fn with_port_range(mut self, start: i64, end: i64) -> Self {
        self.start_port = Some(start);
        self.end_port = Some(end);
        self
    }
    /// 只给起点，终点用默认跨度。
    #[must_use]
    pub fn with_start_port(mut self, start: i64) -> Self {
        let (s, e) = port_range_for(start);
        self.start_port = Some(s);
        self.end_port = Some(e);
        self
    }
    /// 关掉扩展注入。
    #[must_use]
    pub fn without_extension(mut self) -> Self {
        self.no_extension = true;
        self
    }
    /// 设置就绪超时。
    #[must_use]
    pub fn with_ready_timeout(mut self, d: Duration) -> Self {
        self.ready_timeout = d;
        self
    }
    /// 显式打开 CDP 调试端口（验收/排障；生产默认零 CDP）。
    #[must_use]
    pub fn with_debug_cdp(mut self, v: bool) -> Self {
        self.debug_cdp = v;
        self
    }
    /// 显式允许 --no-sandbox（容器/root 应急）。
    #[must_use]
    pub fn with_no_sandbox(mut self, v: bool) -> Self {
        self.no_sandbox = v;
        self
    }
    /// 显式允许 --enable-unsafe-swiftshader（无 GPU 测试机）。
    #[must_use]
    pub fn with_swiftshader(mut self, v: bool) -> Self {
        self.swiftshader = v;
        self
    }
    /// 后台运行：内核不挂 Job、调用方退出后继续存活（`open --detach`）。
    #[must_use]
    pub fn with_detach(mut self, v: bool) -> Self {
        self.detach = v;
        self
    }
    /// 按需启用增强型双向控制面扩展（默认 false，保持极薄握手扩展）。
    #[must_use]
    pub fn with_control(mut self, v: bool) -> Self {
        self.enable_control = v;
        self
    }
    /// 显式启用浏览器级 `--remote-debugging-pipe`（默认 false，日常窗口保持真零 CDP）。
    #[must_use]
    pub fn with_pipe(mut self, v: bool) -> Self {
        self.enable_pipe = v;
        self
    }
    /// 有头模式下不抢桌面焦点启动（默认 false）。
    #[must_use]
    pub fn with_no_activate(mut self, v: bool) -> Self {
        self.no_activate = v;
        self
    }
    /// 指定一次性临时 profile 目录，会话关闭时由启动器清理。
    #[must_use]
    pub fn with_ephemeral_profile_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.ephemeral_profile_dir = Some(dir.into());
        self
    }
    /// 跳过启动时的 profile 清理（默认 false）。
    #[must_use]
    pub fn with_suppress_cleanup(mut self, v: bool) -> Self {
        self.suppress_cleanup = v;
        self
    }
    /// 开启或关闭 fail-closed 启动前一致性门禁（默认 false）。
    #[must_use]
    pub fn with_strict_consistency_gate(mut self, v: bool) -> Self {
        self.strict_consistency_gate = v;
        self
    }
}

/// 一个跑起来的内核实例（Go `Session`）。可 Clone（共享同一连接/子进程句柄）。
#[derive(Clone, Serialize)]
pub struct Session {
    /// 窗口 id。
    #[serde(rename = "windowId")]
    pub window_id: String,
    /// 内核 pid。
    pub pid: u32,
    /// CDP 端口。
    pub port: u16,
    /// `Browser` 字段。
    #[serde(default)]
    pub version: String,
    /// `User-Agent` 字段。
    #[serde(default)]
    pub browser: String,
    /// profile 目录。
    #[serde(rename = "userDataDir")]
    pub user_data_dir: String,
    /// 内核日志路径。
    #[serde(rename = "logPath")]
    pub log_path: String,
    /// 内核 argv。
    pub args: Vec<String>,
    /// 启动时刻（unix 毫秒）。
    #[serde(rename = "startedAt")]
    pub started_at: i64,
    /// 是否无头。
    pub headless: bool,
    /// 启动自检结论：native / none。
    #[serde(rename = "injectionMode")]
    pub injection_mode: String,
    /// 非致命警告（代理认证挂载失败等）。
    #[serde(skip)]
    pub warnings: Vec<String>,
    #[serde(skip)]
    pub(crate) cdp: Option<Client>,
    /// 零端口浏览器级管道 CDP（仅 `enable_control` 或 `enable_pipe` 且非 `debug_cdp`/`detach` 时持有；不写入 runtime.json 或 JSON 导出）。
    #[serde(skip)]
    pub(crate) pipe_cdp: Option<PipeCdp>,
    #[serde(skip)]
    pub(crate) ext_dir: String,
    #[serde(skip)]
    pub(crate) ext_active: bool,
    #[serde(skip)]
    pub(crate) inject_mode: InjectionMode,
    #[serde(skip)]
    pub(crate) owns_record: bool,
    #[serde(skip)]
    pub(crate) claim: Option<Arc<PortGuard>>,
    #[serde(skip)]
    pub(crate) child: Option<Arc<AsyncMutex<ChildGuard>>>,
    #[serde(skip)]
    pub(crate) proxy_auth: Option<Arc<crate::proxyauth::ProxyAuth>>,
    #[serde(skip)]
    pub(crate) done_tx: Arc<watch::Sender<bool>>,
    /// 生产零 CDP 路径的本机就绪通道（调试路径为 None）；关闭时必须释放。
    #[serde(skip)]
    pub(crate) ext_ctl: Option<Arc<whorl_extctl::Server>>,
    /// 生产零 CDP 路径的本地代理认证桥（带凭据的 http/https/socks5/socks5h 上游才起；调试路径为 None）。
    #[serde(skip)]
    pub(crate) proxy_bridge: Option<Arc<whorl_proxybridge::Bridge>>,
    /// 实际启动的内核二进制（verify 查询 native persona 用）。
    #[serde(skip)]
    pub(crate) kernel_bin: PathBuf,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("window_id", &self.window_id)
            .field("pid", &self.pid)
            .field("port", &self.port)
            .field("injection_mode", &self.injection_mode)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// 取 CDP 连接（可能为 None）。
    #[must_use]
    pub fn cdp(&self) -> Option<Client> {
        self.cdp.clone()
    }

    /// 取浏览器级管道 CDP（`enable_control` 或 `enable_pipe` 且非 `debug_cdp`/`detach` 启动且未随 serve 重启时存在）。
    #[must_use]
    pub fn pipe_cdp(&self) -> Option<PipeCdp> {
        self.pipe_cdp.clone()
    }
    /// 取零 CDP 本机控制面通道（无扩展/调试 CDP/已 reattach 路径为 None）。
    #[must_use]
    pub fn ext_ctl(&self) -> Option<Arc<whorl_extctl::Server>> {
        self.ext_ctl.clone()
    }
    /// 扩展是否实测生效。
    #[must_use]
    pub fn ext_active(&self) -> bool {
        self.ext_active
    }
    /// 当前生效的主注入机制（"native" / "none"）。
    #[must_use]
    pub fn inject_via(&self) -> &str {
        if self.inject_mode != InjectionMode::None {
            return self.inject_mode.as_str();
        }
        ""
    }
    /// 注入模式。
    #[must_use]
    pub fn inject_mode(&self) -> InjectionMode {
        self.inject_mode
    }
    /// runtime 记录是否本进程写的。
    #[must_use]
    pub fn owns_record(&self) -> bool {
        self.owns_record
    }
    /// 本次启动的临时注入扩展目录（空 = 未启用扩展注入）。
    #[must_use]
    pub fn ext_dir(&self) -> &str {
        &self.ext_dir
    }
    /// 内核 argv。
    #[must_use]
    pub fn args(&self) -> &[String] {
        &self.args
    }
    /// 实际启动的内核二进制路径。
    #[must_use]
    pub fn kernel_bin(&self) -> &Path {
        &self.kernel_bin
    }
    /// 代理认证计数：(enable, required, answered, ignoredServer)。
    #[must_use]
    pub fn proxy_auth_stats(&self) -> (i64, i64, i64, i64) {
        let Some(pa) = &self.proxy_auth else {
            return (0, 0, 0, 0);
        };
        pa.stats()
    }
    /// 等本实例退出。
    pub async fn wait_exit(&self) {
        let mut rx = self.done_tx.subscribe();
        if *rx.borrow() {
            return;
        }
        while rx.changed().await.is_ok() {
            if *rx.borrow() {
                return;
            }
        }
    }
    /// 进程是否还活着。
    #[must_use]
    pub fn pid_alive(&self) -> bool {
        i64::from(self.pid) > 2 && deps::proc_::is_alive(self.pid)
    }
}

/// 线程安全的"环境 → 用户扩展目录"钩子。
type BoundExtensionsHook = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

pub type BeforeSpawnHook = Arc<dyn Fn(&str, &str) + Send + Sync>;
pub type AfterExitHook = Arc<dyn Fn(&str) + Send + Sync>;
pub type PipeCdpHook = Arc<dyn Fn(&str, &PipeCdp) + Send + Sync>;

pub use whorl_extctl::ExtensionEvent;
pub type WindowExtensionHook =
    Arc<dyn Fn(&str, &str, &str, ExtensionEvent) -> Result<(), String> + Send + Sync>;

struct Inner {
    home: String,
    kernel_path: RwLock<PathBuf>,
    sessions: Mutex<HashMap<String, Session>>,
    profile_locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    bound_extensions: Mutex<Option<BoundExtensionsHook>>,
    before_spawn_hooks: Mutex<Vec<BeforeSpawnHook>>,
    after_exit_hooks: Mutex<Vec<AfterExitHook>>,
    extension_event_hooks: Mutex<Vec<WindowExtensionHook>>,
    pipe_cdp_hooks: Mutex<Vec<PipeCdpHook>>,
    /// 起核登记：window_id → "已 spawn、所有权还没交到调用方手里"的那一次启动。
    ///
    /// 只在 [`Manager::open`] 里进程 spawn 之后写入；正常交付时由 [`StartTicket::finish`]
    /// 摘掉。调用方把 `open` 的 future 丢掉（server verify 的 90s 超时）时条目留在表里，
    /// 由 [`Manager::pending_ownership`] 交给调用方收尾 —— 这台内核"是我这次起的"因此
    /// 是可查询的事实，而不是靠 future 析构的副作用。
    starting: Mutex<HashMap<String, Starting>>,
    ephemeral_profiles: Mutex<HashMap<String, PathBuf>>,
    /// 可选：MiniBlink 宿主可执行文件（`with_miniblink_host_bin` 设置；优先于 `WHORL_MINIBLINK_HOST`，
    /// 但低于 `OpenOptions::miniblink_host_bin`）。供嵌入方/测试在不改进程环境变量时指定宿主。
    miniblink_host_bin: Mutex<Option<PathBuf>>,
}

/// 一次"已 spawn、尚未交付"的启动登记。
#[derive(Clone)]
struct Starting {
    /// 本次 spawn 出来的内核 pid。
    pid: u32,
    /// 这次启动是否还在飞；`Arc` 与 [`StartTicket`] 共享。
    in_flight: Arc<AtomicBool>,
}

/// `open` 里的起核票据（RAII）：
/// - 正常交付（[`StartTicket::finish`]）→ 摘表，所有权归调用方；
/// - future 被丢弃 / 失败返回（Drop）→ 只把 `in_flight` 置 false，条目留着让
///   [`Manager::pending_ownership`] 查得到，调用方据此 `close_owned`。
struct StartTicket {
    inner: Arc<Inner>,
    window_id: String,
    in_flight: Arc<AtomicBool>,
}

impl StartTicket {
    fn register(inner: &Arc<Inner>, window_id: &str, pid: u32) -> Self {
        let in_flight = Arc::new(AtomicBool::new(true));
        if let Ok(mut g) = inner.starting.lock() {
            g.insert(
                window_id.to_string(),
                Starting {
                    pid,
                    in_flight: Arc::clone(&in_flight),
                },
            );
        }
        Self {
            inner: Arc::clone(inner),
            window_id: window_id.to_string(),
            in_flight,
        }
    }

    /// 所有权已交到调用方手里（或本次启动已自行销毁）：摘掉登记。
    fn finish(self) {
        if let Ok(mut g) = self.inner.starting.lock() {
            g.remove(&self.window_id);
        }
        self.in_flight.store(false, Ordering::SeqCst);
    }
}

impl Drop for StartTicket {
    fn drop(&mut self) {
        // 走到 Drop = 这次启动已经不再在飞（失败返回 / 被调用方丢弃）。
        // 条目留着：调用方（server verify 超时分支）据此收掉自己起的这台。
        self.in_flight.store(false, Ordering::SeqCst);
    }
}

/// 管理本进程启动的实例 + 磁盘上的运行态记录（Go `Manager`）。Clone 共享同一状态。
#[derive(Clone)]
pub struct Manager {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Manager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Manager")
            .field("home", &self.inner.home)
            .field("kernel_path", &self.kernel_path())
            .finish_non_exhaustive()
    }
}

fn mutex_get<T: Clone>(m: &Mutex<HashMap<String, T>>, key: &str) -> Option<T> {
    m.lock().ok().and_then(|g| g.get(key).cloned())
}

/// [`Manager::adopt_existing`] 的内部结果：把"死记录已清理"从普通错误里分开，
/// 供 [`Manager::open`] 自动重试一次；公开 API 仍映射成原来的错误文案。
enum AdoptState {
    Adopted(Box<Session>),
    NoRecord,
    DeadRecord { pid: i64 },
}

tokio::task_local! {
    static PROFILE_IO: Arc<whorl_proc::FileLock>;
}

/// 仅在恢复 Cookie 的当前任务中复用外层持有的 Profile 锁，避免启动临时会话时自锁。
pub async fn with_profile_io<F: Future>(guard: &Arc<whorl_proc::FileLock>, f: F) -> F::Output {
    PROFILE_IO.scope(Arc::clone(guard), f).await
}

/// 串行化同一窗口的跨进程启动和离线备份。锁文件放在 Profile 外，避免随备份迁移。
pub async fn lock_profile_io(
    home: &Path,
    id: &str,
) -> Result<Arc<whorl_proc::FileLock>, LauncherError> {
    let home =
        paths::abs(&home.to_string_lossy()).map_err(|e| LauncherError::Other(e.to_string()))?;
    let path = Path::new(&home)
        .join("profile-locks")
        .join(format!("{}.lock", crate::safe_name(id)));
    if let Ok(held) = PROFILE_IO.try_with(Arc::clone)
        && held.path() == path
    {
        return Ok(held);
    }
    tokio::task::spawn_blocking(move || whorl_proc::FileLock::acquire(path))
        .await
        .map_err(|e| LauncherError::Other(e.to_string()))?
        .map(Arc::new)
        .map_err(|e| LauncherError::Other(format!("锁定窗口数据失败: {e}")))
}

impl Manager {
    /// 建 Manager；home 为空走 WHORL_HOME / 默认路径并绝对化，kernel_path 为空时按传入的 `home` 热发现（[`crate::kernelpath::resolve_kernel_for_home`]）。
    #[must_use]
    pub fn new(home: impl AsRef<Path>, kernel_path: impl AsRef<Path>) -> Self {
        let mut h = home.as_ref().to_string_lossy().into_owned();
        if h.is_empty() {
            h = crate::kernelpath::default_home();
        }
        if let Ok(abs) = paths::abs(&h) {
            h = abs;
        }
        let mut kp = kernel_path.as_ref().to_path_buf();
        if kp.as_os_str().is_empty() {
            kp = crate::kernelpath::resolve_kernel_for_home(&h);
        }
        Self {
            inner: Arc::new(Inner {
                home: h,
                kernel_path: RwLock::new(kp),
                sessions: Mutex::new(HashMap::new()),
                profile_locks: Mutex::new(HashMap::new()),
                bound_extensions: Mutex::new(None),
                before_spawn_hooks: Mutex::new(Vec::new()),
                after_exit_hooks: Mutex::new(Vec::new()),
                extension_event_hooks: Mutex::new(Vec::new()),
                pipe_cdp_hooks: Mutex::new(Vec::new()),
                starting: Mutex::new(HashMap::new()),
                ephemeral_profiles: Mutex::new(HashMap::new()),
                miniblink_host_bin: Mutex::new(None),
            }),
        }
    }

    /// 设置 MiniBlink 宿主可执行文件路径（返回 `self` 以便链式构造）。
    ///
    /// 优先级：`OpenOptions::miniblink_host_bin` > 本设置 > `WHORL_MINIBLINK_HOST` 环境变量 >
    /// 当前可执行文件（要求其能识别隐藏子命令 `__miniblink-host`）。
    #[must_use]
    pub fn with_miniblink_host_bin(self, path: impl Into<PathBuf>) -> Self {
        if let Ok(mut g) = self.inner.miniblink_host_bin.lock() {
            *g = Some(path.into());
        }
        self
    }

    /// `home`（绝对化后的数据目录）。
    #[must_use]
    pub fn home(&self) -> &str {
        &self.inner.home
    }

    /// 某个窗口的 profile 目录（与 Open 同源，Go `ProfileDir`）。
    #[must_use]
    pub fn profile_dir(&self, window_id: &str) -> String {
        paths::join(&[
            &self.inner.home,
            crate::DIR_PROFILES,
            &crate::safe_name(window_id),
        ])
    }

    /// 构造一次启动参数（与 Open 同源，不启动进程；Go `PlanLaunch` / `/args`）。
    ///
    /// # Errors
    /// 同 [`crate::launchargs::plan_launch`]。
    pub fn plan_launch(
        &self,
        w: &Window,
        opts: &crate::LaunchOpts<'_>,
    ) -> Result<crate::LaunchPlan, LauncherError> {
        crate::launchargs::plan_launch(Path::new(&self.inner.home), w, opts)
    }
    /// 内核可执行文件路径（当前缓存值）。
    #[must_use]
    pub fn kernel_path(&self) -> PathBuf {
        self.inner
            .kernel_path
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// 热更新内核可执行文件路径（空路径会在下次启动时重新热发现）。
    pub fn set_kernel_path(&self, path: impl Into<PathBuf>) {
        if let Ok(mut g) = self.inner.kernel_path.write() {
            *g = path.into();
        }
    }

    /// 生效的内核可执行文件路径：缓存为空或对应文件不存在时，按 `home` 自动热发现并写回缓存。
    #[must_use]
    pub fn effective_kernel_path(&self) -> PathBuf {
        let cur = self.kernel_path();
        if !cur.as_os_str().is_empty() && cur.is_file() {
            return cur;
        }
        let found = crate::kernelpath::resolve_kernel_for_home(&self.inner.home);
        if !found.as_os_str().is_empty() && found.is_file() {
            self.set_kernel_path(found.clone());
            return found;
        }
        cur
    }
    /// 安装"环境 → 用户扩展目录"钩子（server 注入）。
    pub fn set_bound_extensions(&self, f: BoundExtensionsHook) {
        if let Ok(mut g) = self.inner.bound_extensions.lock() {
            *g = Some(f);
        }
    }
    /// 清掉用户扩展钩子。
    pub fn clear_bound_extensions(&self) {
        if let Ok(mut g) = self.inner.bound_extensions.lock() {
            *g = None;
        }
    }
    /// 新内核 spawn 前回调（window_id, profile_dir），用于把共享扩展数据同步进 profile。
    pub fn add_before_spawn_hook(&self, f: BeforeSpawnHook) {
        if let Ok(mut g) = self.inner.before_spawn_hooks.lock() {
            g.push(f);
        }
    }
    /// 内核确认退出且 profile 无其他存活进程时回调（profile_dir）。
    pub fn add_after_exit_hook(&self, f: AfterExitHook) {
        if let Ok(mut g) = self.inner.after_exit_hooks.lock() {
            g.push(f);
        }
    }
    /// 取窗口当前会话的本地控制通道（用于下发卸载扩展指令）。
    #[must_use]
    pub fn session_ext_ctl(&self, window_id: &str) -> Option<Arc<whorl_extctl::Server>> {
        self.session(window_id).and_then(|s| s.ext_ctl.clone())
    }

    /// 注册窗口内扩展安装和移除事件回调。
    pub fn add_extension_event_hook(&self, f: WindowExtensionHook) {
        if let Ok(mut g) = self.inner.extension_event_hooks.lock() {
            g.push(f);
        }
    }

    /// 注册浏览器级管道 CDP 就绪钩子（用于零 TCP 端口的扩展拦截等内部控制）。
    pub fn add_pipe_cdp_hook(&self, f: PipeCdpHook) {
        if let Ok(mut g) = self.inner.pipe_cdp_hooks.lock() {
            g.push(f);
        }
    }

    /// 取指定窗口的浏览器级管道 CDP（本进程内存句柄）。
    #[must_use]
    pub fn session_pipe_cdp(&self, window_id: &str) -> Option<PipeCdp> {
        self.session(window_id).and_then(|s| s.pipe_cdp.clone())
    }

    fn bound_snapshot(&self) -> Option<BoundExtensionsHook> {
        self.inner
            .bound_extensions
            .lock()
            .ok()
            .and_then(|g| g.clone())
    }
    pub(crate) fn register_ephemeral_profile(&self, window_id: &str, dir: PathBuf) {
        if let Ok(mut g) = self.inner.ephemeral_profiles.lock() {
            g.insert(window_id.to_string(), dir);
        }
    }
    pub(crate) fn take_ephemeral_profile(&self, window_id: &str) -> Option<PathBuf> {
        self.inner
            .ephemeral_profiles
            .lock()
            .ok()
            .and_then(|mut g| g.remove(window_id))
    }
    fn session_snapshot(&self, id: &str) -> Option<Session> {
        mutex_get(&self.inner.sessions, id)
    }

    async fn lock_profile(&self, profile_dir: &str) -> OwnedMutexGuard<()> {
        let m = {
            let mut table = match self.inner.profile_locks.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            Arc::clone(
                table
                    .entry(profile_dir.to_string())
                    .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
            )
        };
        m.lock_owned().await
    }

    /// 非阻塞版 profile 锁：某个 open/close 正在操作同一 profile 时返回 None。
    /// 退出清理用它避免在 `open` 持锁失败路径里自锁死，也避免删掉正在重建的扩展目录。
    fn try_lock_profile(&self, profile_dir: &str) -> Option<OwnedMutexGuard<()>> {
        let m = {
            let mut table = match self.inner.profile_locks.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            Arc::clone(
                table
                    .entry(profile_dir.to_string())
                    .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
            )
        };
        m.try_lock_owned().ok()
    }

    /// 按 id 取本进程内实例（Go `Session`）。
    #[must_use]
    pub fn session(&self, window_id: &str) -> Option<Session> {
        self.session_snapshot(window_id)
    }

    /// 只认内存里且 pid 仍存活的实例（Go server `liveSession` 的判活部分）。
    #[must_use]
    pub fn live_session(&self, window_id: &str) -> Option<Session> {
        let s = self.session_snapshot(window_id)?;
        if s.pid_alive() { Some(s) } else { None }
    }

    /// 返回本进程内实例（按 StartedAt 升序）。
    #[must_use]
    pub fn list(&self) -> Vec<Session> {
        let mut out: Vec<Session> = self
            .inner
            .sessions
            .lock()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();
        out.sort_by_key(|s| s.started_at);
        out
    }

    /// 统计真正活着（pid 有效）的实例数。
    #[must_use]
    pub fn count_alive(&self) -> usize {
        self.list().into_iter().filter(Session::pid_alive).count()
    }

    async fn adopt_existing_state(&self, w: &Window) -> Result<AdoptState, LauncherError> {
        if let Some(s) = self.session_snapshot(&w.id)
            && s.pid_alive()
        {
            return Ok(AdoptState::Adopted(Box::new(s)));
        }
        let Some(rec) = crate::runtime::checked_record(&self.inner.home, &w.id)? else {
            return Ok(AdoptState::NoRecord);
        };
        let want_profile = if rec.user_data_dir.is_empty() {
            paths::join(&[
                &self.inner.home,
                crate::DIR_PROFILES,
                &crate::safe_name(&w.id),
            ])
        } else {
            rec.user_data_dir.clone()
        };
        let host_record = rec.injection_mode == InjectionMode::Host.as_str();
        let valid_owner = if host_record {
            pid_is_miniblink_host(rec.pid, &rec.args)
        } else {
            pid_is_chrome_for(rec.pid, &want_profile)
        };
        if !crate::runtime::pid_alive(rec.pid) || !valid_owner {
            tracing::info!(
                target: "launcher",
                "[adopt] 清理无效记录 {}（pid {}：进程不存在或不是该 profile 的内核宿主）",
                w.id,
                rec.pid
            );
            crate::runtime::remove_current(&self.inner.home, &w.id, rec.pid, Some(rec.started_at))?;
            return Ok(AdoptState::DeadRecord { pid: rec.pid });
        }
        if let Some(owner) = port_owner(rec.port)
            && i64::from(owner) != rec.pid
        {
            tracing::warn!(
                target: "launcher",
                "[adopt] 拒绝复用 {}：记录端口 {} 由 pid {} 监听（记录 pid {}）",
                w.id,
                rec.port,
                owner,
                rec.pid
            );
            return Err(LauncherError::PortOwnerMismatch {
                port: rec.port,
                expected: rec.pid,
                actual: i64::from(owner),
            });
        }
        match self.reattach(rec.clone()).await {
            Ok(s) => {
                tracing::info!(
                    target: "launcher",
                    "[adopt] 窗口 {} 复用既有实例（pid {}, port {}），未新建内核",
                    w.id,
                    s.pid,
                    s.port
                );
                Ok(AdoptState::Adopted(Box::new(s)))
            }
            Err(e) => Err(LauncherError::Other(format!(
                "窗口 {} 已在运行（pid {}, port {}），接管失败: {e}",
                w.id, rec.pid, rec.port
            ))),
        }
    }

    /// 尝试认领已有实例；None = 无记录可接管（调用方可新建），Err = 记录不可用。
    pub async fn adopt_existing(&self, w: &Window) -> Result<Option<Session>, LauncherError> {
        match self.adopt_existing_state(w).await? {
            AdoptState::Adopted(s) => Ok(Some(*s)),
            AdoptState::NoRecord => Ok(None),
            AdoptState::DeadRecord { pid } => Err(LauncherError::Other(format!(
                "窗口 {} 的旧记录 pid {} 已不存在（记录已清理），可重新打开",
                w.id, pid
            ))),
        }
    }

    /// [`Manager::open`] 的认领步骤：死记录被清掉后自动重试一次，让强杀内核后的
    /// 第一次 open 直接走新建；其它错误（端口归属不符、接管失败）原样返回。
    async fn adopt_existing_for_open(&self, w: &Window) -> Result<Option<Session>, LauncherError> {
        let mut retried_dead_record = false;
        loop {
            match self.adopt_existing_state(w).await? {
                AdoptState::Adopted(s) => return Ok(Some(*s)),
                AdoptState::NoRecord => return Ok(None),
                AdoptState::DeadRecord { pid } if !retried_dead_record => {
                    retried_dead_record = true;
                    tracing::info!(
                        target: "launcher",
                        "[open] 窗口 {}: 旧记录 pid {} 已失效并清理，自动重试一次",
                        w.id,
                        pid
                    );
                }
                AdoptState::DeadRecord { pid } => {
                    return Err(LauncherError::Other(format!(
                        "窗口 {} 的旧记录 pid {} 已不存在（记录已清理），可重新打开",
                        w.id, pid
                    )));
                }
            }
        }
    }

    /// 启动一个内核实例并完成注入（Go `Manager.Open`）。
    ///
    /// # Errors
    /// 内核不可用、端口耗尽、就绪超时、端口归属校验失败，或注入未落地（[`LauncherError::InjectionUnavailable`]）。
    pub async fn open(
        &self,
        w: &Window,
        p: Option<&Proxy>,
        opts: OpenOptions,
    ) -> Result<Session, LauncherError> {
        let cfg = opts;
        if cfg.strict_consistency_gate {
            crate::risk::check_strict_consistency_gate(
                w,
                p,
                &whorl_consistency::AuditContext::default(),
            )?;
        }
        let mut display = cfg.display.clone();
        if cfg.headless && display.is_empty() {
            display = std::env::var("DISPLAY").unwrap_or_default();
        }
        if crate::openmode::host_needs_display() && !cfg.headless && display.is_empty() {
            return Err(LauncherError::Other(
                "headful 模式需要 DISPLAY（可用 xvfb-run，或改用 headless）".to_string(),
            ));
        }
        let effective_kernel = self.effective_kernel_path();
        let kp = &effective_kernel;
        if kp.as_os_str().is_empty() {
            return Err(LauncherError::Other(
                crate::kernelpath::kernel_search_help_with_home(&self.inner.home),
            ));
        }
        // MiniBlink：内核是 Windows 嵌入式 DLL，不是 Chromium 命令行；走独立宿主分支。
        let flavor = deps::kernel::detect_flavor_from_path(kp);
        if flavor == deps::kernel::KernelFlavor::MiniBlink
            || w.core_type == whorl_model::core_type::MINIBLINK
        {
            return self.open_miniblink(w, p, &cfg).await;
        }
        match std::fs::metadata(kp) {
            Ok(st) if !st.is_dir() => {}
            _ => {
                return Err(LauncherError::Other(format!(
                    "内核不可用: {}\n{}",
                    kp.display(),
                    crate::kernelpath::kernel_search_help_with_home(&self.inner.home)
                )));
            }
        }
        let (mut ps, mut pe) = port_range_for(cfg.start_port.unwrap_or(DEFAULT_START_PORT));
        if let Some(end) = cfg.end_port
            && end >= ps
            && end <= MAX_PORT
        {
            pe = end;
        }
        ps = ps.clamp(1, MAX_PORT);
        pe = pe.clamp(ps, MAX_PORT);
        let (ps, pe) = (ps as u16, pe as u16);
        // 端口只在显式调试模式分配。生产默认零 CDP：不拿端口、不写锁文件。
        let claim_opt = if cfg.debug_cdp {
            Some(
                alloc_port(&self.inner.home, &w.id, Some(ps), Some(pe))
                    .map_err(|e| LauncherError::Other(e.to_string()))?,
            )
        } else {
            None
        };
        let port: u16 = claim_opt.as_ref().map_or(0, |c| c.port());
        let ephemeral_dir = cfg
            .ephemeral_profile_dir
            .clone()
            .filter(|d| !d.as_os_str().is_empty());
        let profile_dir_s = match &ephemeral_dir {
            Some(d) => d.to_string_lossy().into_owned(),
            None => paths::join(&[
                &self.inner.home,
                crate::DIR_PROFILES,
                &crate::safe_name(&w.id),
            ]),
        };
        let _io_guard = lock_profile_io(Path::new(&self.inner.home), &w.id).await?;
        let log_dir = paths::join(&[&self.inner.home, crate::DIR_LOGS]);
        for d in [&profile_dir_s, &log_dir] {
            std::fs::create_dir_all(d)
                .map_err(|e| LauncherError::Other(format!("建目录失败 {d}: {e}")))?;
        }
        // 中途失败（startup_clean / proxybridge / plan_launch / spawn 或 future 取消）时
        // 自动关闭已启动的 ext_ctl 并清理临时 profile 目录，防止句柄与磁盘泄漏。
        struct OpenCleanupGuard {
            ephemeral_dir: Option<PathBuf>,
            ext_ctl: Option<Arc<whorl_extctl::Server>>,
        }
        impl Drop for OpenCleanupGuard {
            fn drop(&mut self) {
                if let Some(ctl) = self.ext_ctl.take() {
                    ctl.close();
                }
                if let Some(dir) = self.ephemeral_dir.take() {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
        }
        let mut cleanup_guard = OpenCleanupGuard {
            ephemeral_dir: ephemeral_dir.clone(),
            ext_ctl: None,
        };
        let log_path_s = paths::join(&[&log_dir, &format!("{}.log", crate::safe_name(&w.id))]);

        let profile_guard = self.lock_profile(&profile_dir_s).await;

        if let Some(existing) = self.session_snapshot(&w.id)
            && existing.pid_alive()
        {
            cleanup_guard.ephemeral_dir = None;
            tracing::info!(
                target: "launcher",
                "[open] 窗口 {} 已有存活实例（pid={} port={}），复用",
                w.id,
                existing.pid,
                existing.port
            );
            if !cfg.headless && !cfg.no_activate {
                crate::handover::bring_windows_to_front(existing.pid).await;
            }
            return Ok(existing);
        }
        if let Some(s) = self.adopt_existing_for_open(w).await? {
            cleanup_guard.ephemeral_dir = None;
            if !cfg.headless && !cfg.no_activate {
                crate::handover::bring_windows_to_front(s.pid).await;
            }
            return Ok(s);
        }
        // 品牌补丁兜底：已安装的旧内核或安装时因占用漏打的场景，在 spawn 新进程前补打一次。
        // 复用/接管已有实例的分支上面已提前 return，不会改动运行中进程的 pak。
        if let Some(cfg) = whorl_kernel::BrandPatchConfig::from_env() {
            let root = whorl_kernel::kernel_root_dir_from_exec(kp);
            if root.join("locales").is_dir() && whorl_kernel::needs_brand_patch(&root, &cfg) {
                let root_for_task = root.clone();
                let joined = tokio::task::spawn_blocking(move || {
                    whorl_kernel::apply_brand_patch(&root_for_task, &cfg)
                })
                .await;
                match joined {
                    Ok(Ok(rep)) if !rep.skipped => {
                        tracing::info!(
                            dir = %root.display(),
                            files = rep.patched_files.len(),
                            "启动前品牌补丁补打完成"
                        );
                    }
                    Ok(Err(e)) => {
                        tracing::warn!(dir = %root.display(), error = %e, "启动前品牌补丁失败（忽略并继续启动）");
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "启动前品牌补丁任务异常（忽略并继续启动）");
                    }
                    Ok(Ok(_)) => {}
                }
            }
        }

        // 上次 launcher 被强杀/崩溃时退出清理不会跑：此时已确认本窗口没有复用/接管现有
        // 实例且持有 profile_guard；若 runtime.json 也没有同 profile 的存活 pid，先清掉
        // 陈旧扩展痕迹（目录/锁/偏好条目），紧接着的正常流程会重新写入扩展。
        if crate::extinject::cleanup_stale_traces_if_no_live(&self.inner.home, &profile_dir_s) {
            tracing::info!(target: "inject", "[inject] 窗口 {}: 已清理陈旧注入扩展残留", w.id);
        }

        if let Ok(hooks) = self.inner.before_spawn_hooks.lock() {
            for h in hooks.iter() {
                h(&w.id, &profile_dir_s);
            }
        }
        crate::prefs::sync_profile_prefs(&profile_dir_s, w);
        let clean_res = if cfg.suppress_cleanup {
            crate::cleanup::CleanResult::default()
        } else {
            let clean_profile = profile_dir_s.clone();
            let clean_window = w.clone();
            tokio::task::spawn_blocking(move || {
                crate::cleanup::startup_clean(&clean_profile, &clean_window)
            })
            .await
            .map_err(|e| LauncherError::Other(format!("启动清理任务异常中止: {e}")))??
        };
        crate::cleanup::log_clean_result(&w.id, w, &clean_res);

        let mut ext_dir = String::new();
        // 生产零 CDP 路径：扩展是唯一注入通道，必须带控制面（bridge.js 直接 fetch 本机 extctl）。
        let mut ext_ctl: Option<Arc<whorl_extctl::Server>> = None;
        if !cfg.no_extension {
            // AliasModeChromium：只写薄握手扩展（no-op inject.js + native bridge/sw），
            // 不注入任何 JS monkey-patch。
            if cfg.debug_cdp {
                match whorl_inject::write_native_extension(&profile_dir_s) {
                    Ok(d) => ext_dir = d,
                    Err(e) => tracing::warn!(
                        target: "inject",
                        "[inject] 窗口 {}: 生成 native 握手扩展失败（调试模式不注入 JS）: {e}",
                        w.id
                    ),
                }
            } else {
                match whorl_extctl::Server::start().await {
                    Ok(ctl) => {
                        {
                            let hooks_inner = Arc::downgrade(&self.inner);
                            let wid = w.id.clone();
                            ctl.on_extension_event(Arc::new(move |ext_id, ext_type, event| {
                                let cbs = hooks_inner
                                    .upgrade()
                                    .and_then(|inner| {
                                        inner
                                            .extension_event_hooks
                                            .lock()
                                            .ok()
                                            .map(|hooks| hooks.clone())
                                    })
                                    .unwrap_or_default();
                                for cb in cbs {
                                    cb(&wid, ext_id, ext_type, event)?;
                                }
                                Ok(())
                            }));
                        }
                        let written = if cfg.enable_control {
                            whorl_inject::write_native_control_extension(
                                &profile_dir_s,
                                &ctl.url(),
                                ctl.token(),
                            )
                            .map(|p| p.to_string_lossy().into_owned())
                        } else {
                            whorl_inject::write_native_handshake_extension(
                                &profile_dir_s,
                                &ctl.url(),
                                ctl.token(),
                            )
                        };
                        match written {
                            Ok(d) => {
                                ext_dir = d;
                                cleanup_guard.ext_ctl = Some(Arc::clone(&ctl));
                                ext_ctl = Some(ctl);
                            }
                            Err(e) => {
                                tracing::warn!(
                                    target: "inject",
                                    "[inject] 窗口 {}: native 扩展写入失败: {e}",
                                    w.id
                                );
                                ctl.close();
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!(target: "inject", "[inject] 窗口 {}: extctl 启动失败: {e}", w.id);
                    }
                }
            }
        }
        // 无启动页时把本机探针页作为首标签，借此唤醒扩展（第二次启动同一 profile 时
        // 仅安装扩展不足以自动唤醒；headless 不支持多个位置 URL，所以只给一个）。
        let mut launch_w = w.clone();
        if !cfg.debug_cdp
            && ext_ctl.is_some()
            && (launch_w.startup_url.is_empty() || launch_w.startup_url == "about:blank")
            && let Some(ctl) = &ext_ctl
        {
            launch_w.startup_url = format!("{}/probe", ctl.url());
        }
        let font_shield = if cfg!(windows) {
            if !cfg.font_shield.is_empty() {
                cfg.font_shield.clone()
            } else {
                tracing::info!(target: "fcshield", "[fcshield] 窗口 {}: Windows 宿主无 fontconfig 消费者（跳过字体屏蔽）", w.id);
                String::new()
            }
        } else {
            cfg.font_shield.clone()
        };
        // 生产零 CDP：带认证的 http/https/socks5/socks5h 上游起本机认证桥，内核只看到本地回环入口
        //（http/https 上游为 http://127.0.0.1:<port>，socks5/socks5h 上游为 socks5://127.0.0.1:<port>）。
        // 调试路径保留旧的 CDP Fetch 407 拦截。
        let mut launch_route = cfg.route.clone();
        let mut proxy_bridge: Option<Arc<whorl_proxybridge::Bridge>> = None;
        match crate::proxybridge::plan_for(
            p,
            cfg.route.as_ref(),
            cfg.debug_cdp,
            cfg.no_proxy_auth,
            cfg.detach,
        ) {
            Ok(Some(bp)) => {
                match whorl_proxybridge::Bridge::start_with_scheme(
                    &bp.scheme,
                    &bp.host,
                    bp.port,
                    &bp.username,
                    &bp.password,
                )
                .await
                {
                    Ok(b) => {
                        let url = b.url();
                        let b = Arc::new(b);
                        proxy_bridge = Some(Arc::clone(&b));
                        match launch_route.as_mut() {
                            Some(r) => {
                                r.proxy_server = url;
                                r.source = "proxybridge-local".into();
                            }
                            None => {
                                launch_route = Some(whorl_kernel::Route {
                                    mode: "system".into(),
                                    proxy_server: url,
                                    source: "proxybridge-local".into(),
                                    no_proxy: false,
                                });
                            }
                        }
                        tracing::info!(
                            target: "launcher",
                            "[open] 窗口 {}: 已起本地代理认证桥 {}（上游 {}:{}，user={}）",
                            w.id,
                            b.url(),
                            bp.host,
                            bp.port,
                            crate::proxyauth::mask_cred(&bp.username)
                        );
                    }
                    Err(e) => {
                        return Err(LauncherError::Other(format!("代理认证桥启动失败: {e}")));
                    }
                }
            }
            Ok(None) => {}
            Err(e) => return Err(LauncherError::Other(e)),
        }
        // 注意：`bound_arc` 的非 Send 借用不能跨过上面的 `await`，所以在桥起好之后再取快照。
        let bound_arc = self.bound_snapshot();
        let bound_dyn: Option<crate::launchargs::BoundExtensionsFn<'_>> = bound_arc
            .as_ref()
            .map(|a| &**a as crate::launchargs::BoundExtensionsFn<'_>);
        let plan = crate::launchargs::plan_launch(
            Path::new(&self.inner.home),
            &launch_w,
            &crate::LaunchOpts {
                proxy: p,
                port: i64::from(port),
                headless: cfg.headless,
                display: display.clone(),
                extra_args: cfg.extra_args.clone(),
                no_extension: cfg.no_extension,
                ext_dir: if ext_dir.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(&ext_dir))
                },
                route: launch_route,
                font_shield,
                bound_extensions: bound_dyn,
                bin: Some(effective_kernel.clone()),
                debug_cdp: cfg.debug_cdp,
                no_sandbox: cfg.no_sandbox,
                swiftshader: cfg.swiftshader,
                no_activate: cfg.no_activate,
                ephemeral_profile_dir: ephemeral_dir.clone(),
                extctl_port: ext_ctl.as_ref().map_or(0, |c| c.port()),
                host_cpu_cores: whorl_proc::host_cpu_cores(),
                host_memory_bytes: whorl_proc::host_memory_bytes(),
            },
        )?;
        ext_dir = plan.ext_dir.to_string_lossy().into_owned();
        let args = plan.args.clone();
        let spec = ChildSpec::new(
            effective_kernel.to_string_lossy().into_owned(),
            args.clone(),
        )
        .env(spawn_env(&host_env(), &plan.env))
        .cwd(plan.cwd.clone())
        .stdout(PathBuf::from(&log_path_s))
        .stderr(PathBuf::from(&log_path_s))
        .detach(cfg.detach);
        let mut pipe_cdp: Option<PipeCdp> = None;
        // 日常浏览窗口（默认）与 debug_cdp / detach 都不附带 --remote-debugging-pipe；
        // detach 时 CLI 立即退出并关闭管道，Chromium 会因 --remote-debugging-pipe 断开而退出。
        let guard = if should_use_pipe_cdp(&cfg) {
            match spawn_pipe_child(spec.clone(), args.clone(), Duration::from_secs(5)).await {
                Ok(ps) => {
                    let PipeSpawned {
                        to_browser,
                        from_browser,
                        guard,
                    } = ps;
                    pipe_cdp = Some(PipeCdp::new(from_browser, to_browser));
                    guard
                }
                Err(e) => {
                    if let Some(c) = &claim_opt {
                        c.release();
                    }
                    return Err(LauncherError::Other(format!("启动内核失败: {e}")));
                }
            }
        } else {
            match ChildGuard::spawn(spec, Duration::from_secs(5)).await {
                Ok(g) => g,
                Err(e) => {
                    if let Some(c) = &claim_opt {
                        c.release();
                    }
                    return Err(LauncherError::Other(format!("启动内核失败: {e}")));
                }
            }
        };
        let s_args: Vec<String> = if pipe_cdp.is_none() {
            args.clone()
        } else {
            let mut a = args.clone();
            a.push("--remote-debugging-pipe".to_string());
            a
        };
        let Some(pid) = guard.pid() else {
            if let Some(c) = &claim_opt {
                c.release();
            }
            return Err(LauncherError::Other("启动内核失败: 无 pid".to_string()));
        };
        if let Some(c) = &claim_opt {
            c.set_pid(pid);
        }
        // 起核登记：从这里到 `Ok(s)` 之间的任何一次取消（调用方超时丢弃 future），
        // 都会留下一条"不再在飞"的记录，供 `pending_ownership` → `close_owned` 收尾。
        // 此时交由 Session / Manager 接管 ext_ctl 与 ephemeral_dir 的清理所有权。
        cleanup_guard.ext_ctl = None;
        cleanup_guard.ephemeral_dir = None;
        if let Some(d) = ephemeral_dir {
            self.register_ephemeral_profile(&w.id, d);
        }
        let start_ticket = StartTicket::register(&self.inner, &w.id, pid);
        // 立刻抢在 Chromium ShowWindow 之前开始设置自定义任务栏图标，避免先闪出原生 Chromium 图标再切换。
        if !cfg.headless {
            spawn_browser_window_icon_applier(&self.inner.home, pid);
        }
        let (done_tx, _) = watch::channel(false);
        let started_at = whorl_model::now_millis();
        let session = Session {
            window_id: w.id.clone(),
            pid,
            port,
            version: String::new(),
            browser: String::new(),
            user_data_dir: profile_dir_s.clone(),
            log_path: log_path_s.clone(),
            args: s_args.clone(),
            started_at,
            headless: cfg.headless,
            injection_mode: InjectionMode::None.as_str().to_string(),
            warnings: Vec::new(),
            cdp: None,
            pipe_cdp: pipe_cdp.clone(),
            ext_dir: ext_dir.clone(),
            ext_active: false,
            inject_mode: InjectionMode::None,
            owns_record: true,
            claim: claim_opt.map(Arc::new),
            child: None,
            proxy_auth: None,
            ext_ctl: ext_ctl.clone(),
            proxy_bridge: proxy_bridge.clone(),
            kernel_bin: effective_kernel.clone(),
            done_tx: Arc::new(done_tx),
        };
        let guard_arc = Arc::new(AsyncMutex::new(guard));
        let mut s = session;
        s.child = Some(Arc::clone(&guard_arc));

        let mut vi: Option<VersionInfo> = None;
        if cfg.debug_cdp {
            match wait_ready(port, cfg.ready_timeout).await {
                Ok(v) => vi = Some(v),
                Err(e) => {
                    drop(profile_guard);
                    self.kill_session(&s).await?;
                    let tail = tail_file(&log_path_s, 20);
                    return Err(LauncherError::Other(format!("{e}\n内核日志尾部:\n{tail}")));
                }
            }
        }
        if cfg.debug_cdp
            && let Err(verr) = verify_kernel_port(i64::from(pid), i64::from(port)).await
        {
            drop(profile_guard);
            self.kill_session(&s).await?;
            let tail = tail_file(&log_path_s, 20);
            tracing::warn!(
                target: "launcher",
                "[open] 窗口 {}: 端口绑定校验失败（pid {}, port {}）: {verr}",
                w.id,
                pid,
                port
            );
            return Err(LauncherError::InjectionUnavailable(format!(
                "注入不可用，拒绝启动裸指纹浏览器: 端口绑定校验失败（pid {pid}, port {port}），拒绝把这条 CDP 当成本环境的: {verr}\n内核日志尾部:\n{tail}"
            )));
        }
        if let Some(v) = &vi {
            s.version = v.browser.clone();
            s.browser = v.user_agent.clone();
        } else {
            // 生产零 CDP：版本读内核元数据（kernel.json / 目录名），不运行 --version。
            s.version = crate::zerocdp::zero_cdp_version(&effective_kernel);
        }

        let mut pa_warn: Option<String> = None;
        let mut fatal: Option<LauncherError> = None;
        if cfg.debug_cdp {
            match Client::connect_port(port).await {
                Ok(cdp) => {
                    s.cdp = Some(cdp.clone());
                    // AliasModeChromium debug-cdp 路径同样只验证 C++ 原生 persona，不注入 JS。
                    s.ext_active = !ext_dir.is_empty();
                    if fatal.is_none()
                        && !cfg.no_proxy_auth
                        && let Some(px) = p
                        && !px.username.is_empty()
                    {
                        match crate::proxyauth::start_proxy_auth(
                            &cdp,
                            &w.id,
                            &px.username,
                            &px.password,
                        )
                        .await
                        {
                            Ok(pa) => s.proxy_auth = Some(pa),
                            Err(e) => {
                                let wmsg = format!(
                                    "代理认证未生效（user={}）: {e}",
                                    crate::proxyauth::mask_cred(&px.username)
                                );
                                tracing::warn!("窗口 {}: {wmsg}", w.id);
                                pa_warn = Some(wmsg);
                            }
                        }
                    }
                    if fatal.is_none() {
                        let res = crate::selfcheck::run_native_self_check(&cdp).await;
                        if res.patched {
                            s.inject_mode = InjectionMode::Native;
                            s.injection_mode = InjectionMode::Native.as_str().to_string();
                            if let Err(werr) =
                                crate::selfcheck::warm_up_native_about_blank(&cdp).await
                            {
                                fatal = Some(LauncherError::InjectionUnavailable(format!(
                                    "原生 persona 预热失败: {werr}"
                                )));
                            }
                        } else {
                            fatal = Some(LauncherError::InjectionUnavailable(format!(
                                "原生 persona 未就绪: {}",
                                res.detail
                            )));
                        }
                    }
                }
                Err(e) => {
                    s.inject_mode = InjectionMode::None;
                    s.injection_mode = InjectionMode::None.as_str().to_string();
                    fatal = Some(LauncherError::InjectionUnavailable(format!(
                        "注入不可用，拒绝启动裸指纹浏览器: 连 CDP 失败，注入无法建立: {}",
                        error_text(&e)
                    )));
                    tracing::warn!(target: "inject", "[inject] 窗口 {}: {}", w.id, fatal.as_ref().map(ToString::to_string).unwrap_or_default());
                }
            }
        } else {
            // ---- 生产零 CDP 路径 ----
            // 不连 CDP、不做 CDP 自检；扩展必须通过 extctl 上报 mainApplied=true。
            // 任何环节缺失都是销毁性失败，绝不交出没有补丁的窗口。
            match (&ext_ctl, ext_dir.is_empty()) {
                (None, _) | (_, true) => {
                    fatal = Some(LauncherError::InjectionUnavailable(
                        "注入不可用，拒绝启动裸指纹浏览器: 生产注入扩展或本地控制通道未建立"
                            .to_string(),
                    ));
                }
                (Some(ctl), false) => {
                    match ctl.wait_ready(cfg.ready_timeout).await {
                        Ok(rep) => match zero_cdp_ready_decision(&rep) {
                            Ok(()) => {
                                s.inject_mode = InjectionMode::Native;
                                s.injection_mode = s.inject_mode.as_str().to_string();
                                s.ext_active = false;
                                tracing::info!(
                                    target: "inject",
                                    "[inject] 窗口 {}: native 握手生效（生产零 CDP，extctl 上报 mainApplied=true preWebdriver={}）",
                                    w.id, rep.pre_webdriver
                                );
                            }
                            Err(msg) => {
                                fatal = Some(LauncherError::InjectionUnavailable(msg));
                            }
                        },
                        Err(e) => {
                            // 超时/关闭时若已收到扩展的失败上报，或配置的启动页本身就是
                            // 扩展无法注入的受限页面，把原因和可操作提示写进错误。
                            let latest = ctl.latest();
                            if let Some(ref r) = latest {
                                tracing::warn!(
                                    target: "inject",
                                    "[inject] 窗口 {}: extctl wait_ready 失败 ({e}); latest=(mainApplied={}, preWebdriver={}, source={}, href={})",
                                    w.id,
                                    r.main_applied,
                                    r.pre_webdriver,
                                    r.source,
                                    r.href
                                );
                            }
                            let base = format!(
                                "注入不可用，拒绝启动裸指纹浏览器: 等待注入扩展就绪失败（生产零 CDP 模式）: {e}"
                            );
                            let restricted = match &latest {
                                Some(r) if !r.main_applied && !r.href.is_empty() => {
                                    restricted_page_reason(&r.href)
                                        .map(|reason| (r.href.clone(), reason))
                                }
                                _ => None,
                            }
                            .or_else(|| {
                                restricted_page_reason(&launch_w.startup_url)
                                    .map(|reason| (launch_w.startup_url.clone(), reason))
                            });
                            fatal = Some(LauncherError::InjectionUnavailable(match restricted {
                                Some((href, reason)) => format!(
                                    "{base}（href={href}；启动页属于受限页面：{reason}，扩展无法注入/无法在 MAIN world 验证；请把 startupUrl 改为普通 http/https 启动页，或加 --debug-cdp 走 CDP 注入）"
                                ),
                                None => base,
                            }));
                        }
                    }
                }
            }
        }
        if fatal.is_none() && (s.inject_mode == InjectionMode::None || s.injection_mode.is_empty())
        {
            fatal = Some(LauncherError::InjectionUnavailable(format!(
                "注入不可用，拒绝启动裸指纹浏览器: 注入模式未落地（injectionMode={:?}），拒绝交出裸指纹浏览器",
                s.injection_mode
            )));
            tracing::warn!(target: "inject", "[inject] 窗口 {}: {}", w.id, fatal.as_ref().map(ToString::to_string).unwrap_or_default());
        }
        if let Some(err) = fatal {
            drop(profile_guard);
            self.kill_session(&s).await?;
            return Err(err);
        }
        if let Some(wmsg) = pa_warn {
            s.warnings.push(wmsg);
        }
        let rec = crate::runtime::RuntimeRecord {
            window_id: w.id.clone(),
            pid: i64::from(pid),
            port: i64::from(port),
            version: s.version.clone(),
            user_data_dir: profile_dir_s.clone(),
            log_path: log_path_s.clone(),
            headless: cfg.headless,
            started_at,
            args: s_args.clone(),
            injection_lost: false,
            injection_mode: s.injection_mode.clone(),
        };
        self.register_child(&s, guard_arc, &rec).await?;
        if let Some(pc) = &s.pipe_cdp
            && let Ok(hooks) = self.inner.pipe_cdp_hooks.lock()
        {
            for h in hooks.iter() {
                h(&w.id, pc);
            }
        }
        if !cfg.headless && cfg.no_activate {
            crate::handover::background_windows_for_pid(pid).await;
        } else if !cfg.headless {
            crate::handover::bring_windows_to_front(pid).await;
        }
        // session 已注册、runtime.json 已写：所有权交到调用方手里，摘掉起核登记。
        start_ticket.finish();
        Ok(s)
    }

    /// MiniBlink 分支：加载 `mb132_x64.dll` 的宿主进程由当前 `whorl` 可执行文件的隐藏子命令
    /// `__miniblink-host --config <json>` 承担。无 CDP、无 Chromium 扩展；配置写入 profile。
    async fn open_miniblink(
        &self,
        w: &Window,
        p: Option<&Proxy>,
        cfg: &OpenOptions,
    ) -> Result<Session, LauncherError> {
        let home = &self.inner.home;
        let _io_guard = lock_profile_io(Path::new(home), &w.id).await?;
        let profile_dir_s = paths::join(&[home, crate::DIR_PROFILES, &crate::safe_name(&w.id)]);
        let log_dir = paths::join(&[home, crate::DIR_LOGS]);
        for d in [&profile_dir_s, &log_dir] {
            std::fs::create_dir_all(d)
                .map_err(|e| LauncherError::Other(format!("建目录失败 {d}: {e}")))?;
        }
        let log_path_s = paths::join(&[&log_dir, &format!("{}.log", crate::safe_name(&w.id))]);
        let _profile_guard = self.lock_profile(&profile_dir_s).await;
        if let Some(existing) = self.session_snapshot(&w.id)
            && existing.pid_alive()
        {
            return Ok(existing);
        }
        if let Some(s) = self.adopt_existing_for_open(w).await? {
            return Ok(s);
        }

        let explicit = std::env::var("WHORL_MINIBLINK_DLL").unwrap_or_default();
        let dll = whorl_miniblink::find_dll(&explicit, &self.kernel_path(), Path::new(home))
            .ok_or_else(|| {
                LauncherError::Other(format!(
                    "未找到 MiniBlink DLL（mb132_x64.dll）。请从 https://github.com/weolar/miniblink49/releases 下载 SDK 放到 <home>/kernel/<目录>/ 或设置 WHORL_MINIBLINK_DLL；当前内核路径: {}",
                    self.kernel_path().display()
                ))
            })?;
        let exp = whorl_fpgen::expected_for(w);
        let host_cfg = whorl_miniblink::HostConfig {
            dll_path: dll.to_string_lossy().into_owned(),
            user_agent: exp.user_agent.clone(),
            language: exp.locale.clone(),
            languages: if exp.languages.is_empty() {
                vec![exp.locale.clone()]
            } else {
                exp.languages.clone()
            },
            timezone: exp.timezone.clone(),
            platform: exp.platform.clone(),
            hardware_concurrency: exp.cpu_cores,
            device_memory: exp.device_memory,
            screen_width: exp.screen_width,
            screen_height: exp.screen_height,
            device_pixel_ratio: exp.device_pixel_ratio,
            start_url: if w.startup_url.trim().is_empty() {
                "about:blank".to_string()
            } else {
                w.startup_url.clone()
            },
            title: w.name.clone(),
            profile_dir: profile_dir_s.clone(),
            width: i32::try_from(w.window_width).unwrap_or(1280).max(320),
            height: i32::try_from(w.window_height).unwrap_or(800).max(200),
            x: 60,
            y: 60,
            proxy: p.map(|px| whorl_miniblink::ProxyConfig {
                protocol: px.protocol.clone(),
                host: px.host.clone(),
                port: u16::try_from(px.port).unwrap_or(0),
                username: px.username.clone(),
                password: px.password.clone(),
            }),
            headless: cfg.headless,
            apply_bootstrap: true,
            bootstrap_path: String::new(),
            ready_path: String::new(),
        };
        let bootstrap = whorl_miniblink::bootstrap_script(&host_cfg, Some(exp.tz_offset));
        let bootstrap_path = PathBuf::from(&profile_dir_s).join("miniblink-bootstrap.js");
        std::fs::write(&bootstrap_path, bootstrap)
            .map_err(|e| LauncherError::Other(format!("写 MiniBlink 引导脚本失败: {e}")))?;
        let ready_path = PathBuf::from(&profile_dir_s).join("miniblink-ready.json");
        let _ = std::fs::remove_file(&ready_path);
        let mut host_cfg = host_cfg;
        host_cfg.bootstrap_path = bootstrap_path.to_string_lossy().into_owned();
        host_cfg.ready_path = ready_path.to_string_lossy().into_owned();
        let cfg_path = PathBuf::from(&profile_dir_s).join("miniblink-host.json");
        let cfg_json = serde_json::to_string_pretty(&host_cfg)
            .map_err(|e| LauncherError::Other(format!("序列化 MiniBlink 宿主配置失败: {e}")))?;
        std::fs::write(&cfg_path, cfg_json)
            .map_err(|e| LauncherError::Other(format!("写 MiniBlink 宿主配置失败: {e}")))?;

        let host_exe = cfg
            .miniblink_host_bin
            .as_ref()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| {
                self.inner
                    .miniblink_host_bin
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .map(|p| p.to_string_lossy().into_owned())
            })
            .or_else(|| {
                std::env::var("WHORL_MINIBLINK_HOST")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| {
                std::env::current_exe()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| "whorl".to_string())
            });
        let args = vec![
            "__miniblink-host".to_string(),
            "--config".to_string(),
            cfg_path.to_string_lossy().into_owned(),
        ];
        let spec = ChildSpec::new(host_exe, args.clone())
            .cwd(PathBuf::from(&profile_dir_s))
            .stdout(PathBuf::from(&log_path_s))
            .stderr(PathBuf::from(&log_path_s))
            .detach(cfg.detach);
        let guard = ChildGuard::spawn(spec, Duration::from_secs(5))
            .await
            .map_err(|e| LauncherError::Other(format!("启动 MiniBlink 宿主失败: {e}")))?;
        let Some(pid) = guard.pid() else {
            return Err(LauncherError::Other(
                "启动 MiniBlink 宿主失败: 无 pid".to_string(),
            ));
        };
        let start_ticket = StartTicket::register(&self.inner, &w.id, pid);
        if !cfg.headless {
            spawn_browser_window_icon_applier(home, pid);
        }
        // 等宿主报告引导脚本已在文档就绪后执行；超时/早退则杀掉宿主并带日志尾部。
        let deadline = Instant::now() + cfg.ready_timeout.max(Duration::from_secs(5));
        let guard_arc = Arc::new(AsyncMutex::new(guard));
        let ready_content: Option<String> = loop {
            if let Ok(text) = std::fs::read_to_string(&ready_path) {
                break Some(text);
            }
            if !crate::runtime::pid_alive(i64::from(pid)) {
                start_ticket.finish();
                drop(guard_arc);
                return Err(LauncherError::InjectionUnavailable(format!(
                    "MiniBlink 宿主提前退出，引导脚本未确认落地（pid {pid}）\n宿主日志尾部:\n{}",
                    tail_file(&log_path_s, 20)
                )));
            }
            if Instant::now() >= deadline {
                start_ticket.finish();
                {
                    let mut g = guard_arc.lock().await;
                    g.kill();
                    let _ = g.wait_timeout(Duration::from_secs(2)).await;
                }
                return Err(LauncherError::InjectionUnavailable(format!(
                    "MiniBlink 宿主就绪超时（{:?}），拒绝交出未确认注入的窗口\n宿主日志尾部:\n{}",
                    cfg.ready_timeout,
                    tail_file(&log_path_s, 20)
                )));
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        };
        let (done_tx, _) = watch::channel(false);
        let started_at = whorl_model::now_millis();
        let mut s = Session {
            window_id: w.id.clone(),
            pid,
            port: 0,
            version: whorl_miniblink::MINIBLINK_VERSION.to_string(),
            browser: host_cfg.user_agent.clone(),
            user_data_dir: profile_dir_s.clone(),
            log_path: log_path_s.clone(),
            args: args.clone(),
            started_at,
            headless: cfg.headless,
            injection_mode: InjectionMode::Host.as_str().to_string(),
            warnings: Vec::new(),
            cdp: None,
            pipe_cdp: None,
            ext_dir: String::new(),
            ext_active: false,
            inject_mode: InjectionMode::Host,
            owns_record: true,
            claim: None,
            child: None,
            proxy_auth: None,
            ext_ctl: None,
            proxy_bridge: None,
            kernel_bin: dll,
            done_tx: Arc::new(done_tx),
        };
        if !ready_content
            .as_deref()
            .is_some_and(|t| t.contains("\"ok\":true"))
        {
            s.warnings.push(
                "MiniBlink 回读未确认注入成功（ready 标记缺少 ok=true），请查看宿主日志"
                    .to_string(),
            );
        }
        s.child = Some(Arc::clone(&guard_arc));
        let rec = crate::runtime::RuntimeRecord {
            window_id: w.id.clone(),
            pid: i64::from(pid),
            port: 0,
            version: s.version.clone(),
            user_data_dir: profile_dir_s.clone(),
            log_path: log_path_s.clone(),
            headless: cfg.headless,
            started_at,
            args: args.clone(),
            injection_lost: false,
            injection_mode: InjectionMode::Host.as_str().to_string(),
        };
        self.register_child(&s, guard_arc, &rec).await?;
        start_ticket.finish();
        Ok(s)
    }

    async fn register_child(
        &self,
        s: &Session,
        guard: Arc<AsyncMutex<ChildGuard>>,
        rec: &crate::runtime::RuntimeRecord,
    ) -> Result<(), LauncherError> {
        let saved = crate::runtime::put_runtime(&self.inner.home, rec);
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(s.window_id.clone(), s.clone());
        self.spawn_child_monitor(s, guard);
        if let Err(err) = saved {
            // 回滚期间继续跟踪进程，避免关闭超时后丢失句柄。
            self.kill_session(s)
                .await
                .map_err(|close| LauncherError::Other(format!("{err}；启动回滚失败：{close}")))?;
            return Err(err);
        }
        Ok(())
    }

    fn forget_session(&self, s: &Session) {
        if let Ok(mut map) = self.inner.sessions.lock()
            && map
                .get(&s.window_id)
                .is_some_and(|cur| cur.pid == s.pid && cur.started_at == s.started_at)
        {
            map.remove(&s.window_id);
        }
    }

    fn spawn_child_monitor(&self, s: &Session, guard: Arc<AsyncMutex<ChildGuard>>) {
        let inner = Arc::clone(&self.inner);
        let session = s.clone();
        let id = s.window_id.clone();
        tokio::spawn(async move {
            loop {
                let exited = {
                    let mut g = guard.lock().await;
                    g.wait_timeout(Duration::from_millis(500)).await
                };
                if exited {
                    break;
                }
            }
            session.done_tx.send_replace(true);
            if let Some(b) = &session.proxy_bridge {
                b.close().await;
            }
            let mgr = Manager { inner };
            mgr.forget_session(&session);
            if let Some(c) = &session.claim {
                c.release();
            }
            // 只删"仍属于本会话"的记录：本进程起的内核退出后 ≤500ms 内，另一进程可能
            // 已经对同一窗口 open 并写下新记录；无条件删会让那个新内核变成孤儿。
            if session.owns_record {
                mgr.remove_session_record(&session);
            }
            mgr.cleanup_extinject_after_exit(&session.user_data_dir, i64::from(session.pid));
            mgr.cleanup_ephemeral_after_exit(&id, &session.user_data_dir, i64::from(session.pid));
        });
    }

    async fn kill_session(&self, s: &Session) -> Result<(), LauncherError> {
        if let Some(pa) = &s.proxy_auth {
            pa.stop();
        }
        let host_mode = s.inject_mode == InjectionMode::Host;
        // 零 CDP 控制面会话无调试端口，先经 WS 请求扩展优雅关闭全部窗口，
        // 避免直接强杀导致 Chromium 尚未刷盘的 Cookies / LocalStorage 丢失。
        // MiniBlink 宿主没有扩展控制面，跳过这一步。
        let mut graceful_ok = false;
        if !host_mode
            && s.port == 0
            && let Some(ctl) = &s.ext_ctl
            && ctl.is_control_connected()
        {
            graceful_ok = tokio::time::timeout(Duration::from_secs(2), ctl.browser_close())
                .await
                .is_ok_and(|r| matches!(r, Ok(true)));
        }
        let mut cdp_closed = false;
        let mut wm_closed = false;
        if !graceful_ok {
            if let Some(ctl) = &s.ext_ctl {
                ctl.close();
            }
            if let Some(b) = &s.proxy_bridge {
                b.close().await;
            }
            if s.port > 0 && port_owner(i64::from(s.port)) == Some(s.pid) {
                cdp_closed =
                    crate::graceful::graceful_cdp_close(i64::from(s.port), Duration::from_secs(2))
                        .await;
            } else if s.port == 0 && !host_mode && !s.headless {
                // 零 CDP 有头窗口无调试端口且非控制模式：向顶层窗口投递 WM_CLOSE 让 Chromium
                // 走原生优雅退出（刷盘 Cookies / LocalStorage，通常 200ms 内完成）。
                let pid_u32 = s.pid;
                wm_closed = tokio::task::spawn_blocking(move || {
                    whorl_proc::window::post_close_windows_for_pid(pid_u32) > 0
                })
                .await
                .unwrap_or(false);
            }
        }
        if let Some(c) = &s.cdp {
            c.close();
        }
        if let Some(pc) = &s.pipe_cdp {
            pc.close();
        }
        if let Some(guard) = &s.child {
            if host_mode {
                // 宿主没有 CDP Browser.close：直接终止宿主进程。不能走 `ChildGuard::kill()` —
                // 那条路径有 5s 软终止宽限，而 MiniBlink 宿主是 GUI 消息循环、不吃控制台
                // CTRL_BREAK，每次 close 都会白等满宽限期。短宽限 + taskkill /T /F 秒级收尾。
                let pid = i64::from(s.pid);
                let _ = tokio::task::spawn_blocking(move || {
                    kill_external(pid, Duration::from_millis(300))
                })
                .await;
            } else {
                let pid = i64::from(s.pid);
                let wait_dur = if graceful_ok {
                    Some(Duration::from_secs(3))
                } else if cdp_closed || wm_closed {
                    Some(Duration::from_secs(2))
                } else {
                    None
                };
                let gone = match wait_dur {
                    Some(d) => {
                        tokio::task::spawn_blocking(move || crate::graceful::wait_gone(pid, d))
                            .await
                            .unwrap_or(false)
                    }
                    None => !crate::runtime::pid_alive(pid),
                };
                if !gone {
                    // Windows GUI Chromium 不吃控制台 CTRL_BREAK，直接短宽限终止进程树避免白等 5s。
                    #[cfg(windows)]
                    {
                        let _ = tokio::task::spawn_blocking(move || {
                            kill_external(pid, Duration::from_millis(200))
                        })
                        .await;
                    }
                    #[cfg(not(windows))]
                    {
                        let guard_owned = Arc::clone(guard);
                        let _ = tokio::task::spawn_blocking(move || {
                            let mut g = guard_owned.blocking_lock();
                            g.kill();
                        })
                        .await;
                    }
                }
            }
            Self::confirm_exit(guard, s.pid, Duration::from_secs(2)).await?;
        }
        self.forget_session(s);
        if graceful_ok {
            if let Some(ctl) = &s.ext_ctl {
                ctl.close();
            }
            if let Some(b) = &s.proxy_bridge {
                b.close().await;
            }
        }
        self.cleanup_extinject_after_exit(&s.user_data_dir, i64::from(s.pid));
        self.cleanup_ephemeral_after_exit(&s.window_id, &s.user_data_dir, i64::from(s.pid));
        if let Some(c) = &s.claim {
            c.release();
        }
        if s.owns_record {
            self.remove_session_record(s);
        }
        s.done_tx.send_replace(true);
        Ok(())
    }

    async fn confirm_exit(
        guard: &AsyncMutex<ChildGuard>,
        pid: u32,
        timeout: Duration,
    ) -> Result<(), LauncherError> {
        if guard.lock().await.wait_timeout(timeout).await {
            return Ok(());
        }
        Err(LauncherError::Other(format!(
            "pid {pid} 未退出，保留运行记录"
        )))
    }

    /// 只在"记录仍属于我"时删除（Go `removeRuntimeIf`）。
    #[must_use]
    pub fn remove_runtime_if(&self, id: &str, own: RecordOwnership) -> bool {
        own.owned
            && own.pid > 0
            && crate::runtime::remove_current(&self.inner.home, id, i64::from(own.pid), None)
                .unwrap_or(false)
    }

    fn remove_session_record(&self, s: &Session) {
        if let Err(e) = crate::runtime::remove_current(
            &self.inner.home,
            &s.window_id,
            i64::from(s.pid),
            Some(s.started_at),
        ) {
            tracing::warn!(target: "runtime", "清理窗口 {} 的记录失败: {e}", s.window_id);
        }
    }

    /// 关掉一个实例（Go `Manager.Close`）：先优雅关，再强杀，最后清运行态。
    ///
    /// # Errors
    /// 窗口未在运行时返回 [`LauncherError::WindowNotRunning`]。
    pub async fn close(&self, window_id: &str) -> Result<(), LauncherError> {
        let mem = self.session_snapshot(window_id);
        self.close_instance(window_id, mem.as_ref()).await
    }

    async fn close_instance(
        &self,
        window_id: &str,
        session: Option<&Session>,
    ) -> Result<(), LauncherError> {
        if let Some(s) = session
            && s.child.is_some()
        {
            // 关闭过程中同窗口可能已经重开，不能继续读盘并关闭新实例。
            return self.kill_session(s).await;
        }
        // 接管来的实例没有 ChildGuard，与跨进程 CLI close 一样需要重新核对身份。
        let home = &self.inner.home;
        let rec = crate::runtime::checked_record(home, window_id)?
            .filter(|r| {
                session.is_none_or(|s| i64::from(s.pid) == r.pid && s.started_at == r.started_at)
            })
            .ok_or_else(|| LauncherError::WindowNotRunning(window_id.to_string()))?;
        let pid = rec.pid;
        if crate::runtime::pid_alive(pid) {
            let profile = if rec.user_data_dir.is_empty() {
                self.profile_dir(window_id)
            } else {
                rec.user_data_dir.clone()
            };
            let host = rec.injection_mode == InjectionMode::Host.as_str();
            let verify = move || {
                let valid = if host {
                    pid_is_miniblink_host(pid, &rec.args)
                } else {
                    pid_is_chrome_for(pid, &profile)
                };
                if valid {
                    Ok(())
                } else {
                    Err(LauncherError::Other(format!(
                        "无法确认 pid {pid} 属于该窗口，拒绝关闭"
                    )))
                }
            };
            verify()?;
            let closed = if host {
                false
            } else if rec.port != 0 {
                if port_owner(rec.port).map(i64::from) != Some(pid) {
                    return Err(LauncherError::Other(format!(
                        "无法确认端口 {} 属于 pid {pid}，拒绝关闭",
                        rec.port
                    )));
                }
                crate::graceful::graceful_cdp_close(rec.port, Duration::from_secs(2)).await
            } else if !rec.headless {
                let verify = verify.clone();
                tokio::task::spawn_blocking(move || {
                    verify()?;
                    Ok::<_, LauncherError>(
                        whorl_proc::window::post_close_windows_for_pid(
                            u32::try_from(pid).unwrap_or(0),
                        ) > 0,
                    )
                })
                .await
                .map_err(|e| LauncherError::Other(e.to_string()))??
            } else {
                false
            };
            tokio::task::spawn_blocking(move || {
                if closed && crate::graceful::wait_gone(pid, Duration::from_secs(2)) {
                    return Ok(());
                }
                if crate::runtime::pid_alive(pid) {
                    let grace = if cfg!(windows) {
                        Duration::from_millis(200)
                    } else {
                        Duration::from_secs(2)
                    };
                    kill_external_checked(pid, grace, verify)?;
                    if crate::runtime::pid_alive(pid) {
                        return Err(LauncherError::Other(format!(
                            "pid {pid} 未退出，保留运行记录"
                        )));
                    }
                }
                Ok::<_, LauncherError>(())
            })
            .await
            .map_err(|e| LauncherError::Other(e.to_string()))??;
        }
        if let Some(s) = session {
            self.forget_session(s);
            if let Some(c) = &s.cdp {
                c.close();
            }
            s.done_tx.send_replace(true);
        }
        crate::runtime::remove_current(home, window_id, pid, Some(rec.started_at))?;
        self.cleanup_extinject_after_exit(&rec.user_data_dir, pid);
        self.cleanup_ephemeral_after_exit(window_id, &rec.user_data_dir, pid);
        Ok(())
    }

    /// 关掉一个实例，但只清自己写的 runtime 记录（Go `CloseOwned`）。
    ///
    /// # Errors
    /// 不是本会话的实例且记录未删时返回 [`LauncherError::WindowNotRunning`]。
    pub async fn close_owned(
        &self,
        window_id: &str,
        own: RecordOwnership,
    ) -> Result<(), LauncherError> {
        if let Some(s) = self.session_snapshot(window_id)
            && own.owned
            && s.owns_record
            && s.pid == own.pid
        {
            return self.close_instance(window_id, Some(&s)).await;
        }
        if self.remove_runtime_if(window_id, own) {
            return Ok(());
        }
        Err(LauncherError::WindowNotRunning(window_id.to_string()))
    }

    /// 起核过程中"已 spawn、所有权还没交到调用方手里"的那台（Go 侧没有）。
    ///
    /// server `verify` 的 90s 超时分支用：`open` / `adopt_or_open` 的 future 被丢弃后，
    /// 调用方拿不到返回值，也就不知道自己起过一台内核；这里把"是我这次起的"变成可查询
    /// 的事实，返回后由调用方走 [`Manager::close_owned`] 收尾。
    ///
    /// 只返回**已经不再在飞**的启动；仍在飞的启动返回 `None`（不归调用方管）。取走即摘表，
    /// 重复调用返回 `None`。
    #[must_use]
    pub fn pending_ownership(&self, window_id: &str) -> Option<RecordOwnership> {
        let mut g = self.inner.starting.lock().ok()?;
        let cur = g.get(window_id)?;
        if cur.in_flight.load(Ordering::SeqCst) {
            return None;
        }
        let pid = cur.pid;
        g.remove(window_id);
        Some(RecordOwnership { owned: true, pid })
    }

    /// 等实例退出并清理运行态（Go `Manager.Wait`）。
    pub async fn wait(&self, s: &Session) {
        s.wait_exit().await;
        if let Some(c) = &s.claim {
            c.release();
        }
        self.remove_session_record(s);
    }

    /// 关掉本进程内所有实例（serve 退出时调）。
    pub async fn close_all(&self) {
        const CLOSE_ALL_CONCURRENCY: usize = 8;
        let sessions = self.list();
        if sessions.is_empty() {
            return;
        }
        let sem = Arc::new(Semaphore::new(CLOSE_ALL_CONCURRENCY));
        let mut set = tokio::task::JoinSet::new();
        for s in sessions {
            let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                break;
            };
            let mgr = self.clone();
            set.spawn(async move {
                let _permit = permit;
                if let Err(e) = mgr.close_instance(&s.window_id, Some(&s)).await {
                    tracing::warn!(target: "launcher", "关闭窗口 {} 失败: {e}", s.window_id);
                }
            });
        }
        while let Some(joined) = set.join_next().await {
            if let Err(e) = joined {
                tracing::warn!(target: "launcher", "关闭窗口任务异常结束: {e}");
            }
        }
    }

    /// 接管一个不是本进程启动的内核（Go `Manager.Reattach`）。
    ///
    /// # Errors
    /// pid/命令行/端口归属校验失败或 CDP 重挂注入失败；后者返回 [`LauncherError::InjectionLost`]。
    pub async fn reattach(
        &self,
        rec: crate::runtime::RuntimeRecord,
    ) -> Result<Session, LauncherError> {
        if !crate::runtime::pid_alive(rec.pid) {
            return Err(LauncherError::Other(format!(
                "窗口 {} 的进程 {} 已不存在",
                rec.window_id, rec.pid
            )));
        }
        let want_profile = if rec.user_data_dir.is_empty() {
            paths::join(&[
                &self.inner.home,
                crate::DIR_PROFILES,
                &crate::safe_name(&rec.window_id),
            ])
        } else {
            rec.user_data_dir.clone()
        };
        let host_record = rec.injection_mode == InjectionMode::Host.as_str();
        let valid_owner = if host_record {
            pid_is_miniblink_host(rec.pid, &rec.args)
        } else {
            pid_is_chrome_for(rec.pid, &want_profile)
        };
        if !valid_owner {
            return Err(LauncherError::Other(format!(
                "窗口 {} 的 pid {} 不是该 profile 的内核宿主进程（pid 复用或假记录）",
                rec.window_id, rec.pid
            )));
        }
        if let Some(owner) = port_owner(rec.port)
            && i64::from(owner) != rec.pid
        {
            tracing::warn!(target: "launcher", "[reattach] 拒绝接管 {}：记录端口 {} 实际由 pid {} 监听（记录里的 pid 是 {}，属另一个窗口）", rec.window_id, rec.port, owner, rec.pid);
            return Err(LauncherError::Other(format!(
                "窗口 {} 的记录端口 {} 实际由 pid {} 监听（不是记录里的 pid {}）",
                rec.window_id, rec.port, owner, rec.pid
            )));
        }
        let fail = |reason: String| -> LauncherError {
            let mut r2 = rec.clone();
            r2.injection_lost = true;
            let _ = crate::runtime::update_current(&self.inner.home, &r2);
            tracing::warn!(target: "launcher", "[reattach] 窗口 {} 接管失败: {}（injectionLost=true，后续导航会泄漏真实指纹）", rec.window_id, reason);
            LauncherError::InjectionLost {
                window_id: rec.window_id.clone(),
                pid: rec.pid,
                port: rec.port,
                reason,
            }
        };
        if rec.port == 0 {
            if rec.injection_mode == InjectionMode::Host.as_str() {
                // MiniBlink 宿主记录：无 CDP，进程存活即保持宿主注入；新 serve 直接认领并从
                // `miniblink-ready.json` 读取就绪结论。
                let (done_tx, _) = watch::channel(false);
                let ready_ok = std::fs::read_to_string(
                    Path::new(&rec.user_data_dir).join("miniblink-ready.json"),
                )
                .is_ok_and(|t| t.contains("\"ok\":true"));
                let s = Session {
                    window_id: rec.window_id.clone(),
                    pid: u32::try_from(rec.pid).unwrap_or(0),
                    port: 0,
                    version: rec.version.clone(),
                    browser: String::new(),
                    user_data_dir: rec.user_data_dir.clone(),
                    log_path: rec.log_path.clone(),
                    args: rec.args.clone(),
                    started_at: rec.started_at,
                    headless: rec.headless,
                    injection_mode: InjectionMode::Host.as_str().to_string(),
                    warnings: if ready_ok {
                        Vec::new()
                    } else {
                        vec![
                            "MiniBlink 引导脚本未确认成功（ready 标记缺失或 ok=false）".to_string(),
                        ]
                    },
                    cdp: None,
                    pipe_cdp: None,
                    ext_dir: String::new(),
                    ext_active: false,
                    inject_mode: InjectionMode::Host,
                    owns_record: false,
                    claim: None,
                    child: None,
                    proxy_auth: None,
                    ext_ctl: None,
                    proxy_bridge: None,
                    kernel_bin: self.kernel_path(),
                    done_tx: Arc::new(done_tx),
                };
                if let Ok(mut map) = self.inner.sessions.lock() {
                    map.insert(rec.window_id.clone(), s.clone());
                }
                self.spawn_reattach_monitor(&s);
                let mut r2 = rec.clone();
                r2.injection_lost = !ready_ok;
                r2.injection_mode = InjectionMode::Host.as_str().to_string();
                let _ = crate::runtime::update_current(&self.inner.home, &r2);
                tracing::info!(
                    target: "launcher",
                    "[reattach] 窗口 {}（pid {}, MiniBlink 宿主）已认领",
                    rec.window_id,
                    rec.pid
                );
                return Ok(s);
            }
            // 生产零 CDP 记录：没有调试端口可重挂 CDP。扩展是主注入机制，进程存活期间
            // 已加载的 content script 继续生效；新 serve 无法重建旧 token 的 extctl，
            // 因此直接认领为 extension 模式（记录里的注入结论来自启动时 extctl 实测）。
            // 兼容认领旧记录里仍写 extension 的零 CDP 会话（统一按 Native 维护，不注入 JS）。
            if rec.injection_mode != InjectionMode::Native.as_str()
                && rec.injection_mode != "extension"
            {
                return Err(fail(format!(
                    "零 CDP 记录的注入模式不是 native（{:?}），无法认领",
                    rec.injection_mode
                )));
            }
            let mode = InjectionMode::Native;
            let (done_tx, _) = watch::channel(false);
            let s = Session {
                window_id: rec.window_id.clone(),
                pid: u32::try_from(rec.pid).unwrap_or(0),
                port: 0,
                version: rec.version.clone(),
                browser: String::new(),
                user_data_dir: rec.user_data_dir.clone(),
                log_path: rec.log_path.clone(),
                args: rec.args.clone(),
                started_at: rec.started_at,
                headless: rec.headless,
                injection_mode: mode.as_str().to_string(),
                warnings: Vec::new(),
                cdp: None,
                pipe_cdp: None,
                ext_dir: String::new(),
                ext_active: false,
                inject_mode: mode,
                owns_record: false,
                claim: None,
                child: None,
                proxy_auth: None,
                ext_ctl: None,
                proxy_bridge: None,
                kernel_bin: self.kernel_path(),
                done_tx: Arc::new(done_tx),
            };
            if let Ok(mut map) = self.inner.sessions.lock() {
                map.insert(rec.window_id.clone(), s.clone());
            }
            self.spawn_reattach_monitor(&s);
            let mut r2 = rec.clone();
            r2.injection_lost = false;
            r2.injection_mode = mode.as_str().to_string();
            let _ = crate::runtime::update_current(&self.inner.home, &r2);
            tracing::info!(target: "launcher", "[reattach] 窗口 {}（pid {}, 零 CDP）已认领，保持扩展/原生注入", rec.window_id, rec.pid);
            return Ok(s);
        }
        let port_u16 = u16::try_from(rec.port)
            .ok()
            .filter(|p| *p != 0)
            .ok_or_else(|| fail(format!("CDP 不可达: 端口 {} 无效", rec.port)))?;
        if let Err(e) = wait_ready(port_u16, REATTACH_TIMEOUT).await {
            return Err(fail(format!("CDP 不可达: {e}")));
        }
        let c = match Client::connect_port(port_u16).await {
            Ok(c) => c,
            Err(e) => return Err(fail(format!("连 CDP 失败: {}", error_text(&e)))),
        };
        let res = crate::selfcheck::run_native_self_check(&c).await;
        if !res.patched {
            c.close();
            return Err(fail(format!("接管后原生 persona 未就绪: {}", res.detail)));
        }
        let mode = InjectionMode::Native;
        let (done_tx, _) = watch::channel(false);
        let s = Session {
            window_id: rec.window_id.clone(),
            pid: u32::try_from(rec.pid).unwrap_or(0),
            port: port_u16,
            version: rec.version.clone(),
            browser: String::new(),
            user_data_dir: rec.user_data_dir.clone(),
            log_path: rec.log_path.clone(),
            args: rec.args.clone(),
            started_at: rec.started_at,
            headless: rec.headless,
            injection_mode: mode.as_str().to_string(),
            warnings: Vec::new(),
            cdp: Some(c),
            pipe_cdp: None,
            ext_dir: String::new(),
            ext_active: false,
            inject_mode: mode,
            owns_record: false,
            claim: None,
            child: None,
            proxy_auth: None,
            ext_ctl: None,
            proxy_bridge: None,
            kernel_bin: self.kernel_path(),
            done_tx: Arc::new(done_tx),
        };
        if let Ok(mut map) = self.inner.sessions.lock() {
            map.insert(rec.window_id.clone(), s.clone());
        }
        self.spawn_reattach_monitor(&s);
        if !rec.headless {
            spawn_browser_window_icon_applier(&self.inner.home, s.pid);
        }
        let mut r2 = rec.clone();
        r2.injection_lost = false;
        r2.injection_mode = mode.as_str().to_string();
        let _ = crate::runtime::update_current(&self.inner.home, &r2);
        tracing::info!(target: "launcher", "[reattach] 窗口 {}（pid {}, port {}）已接管，注入链恢复", rec.window_id, rec.pid, rec.port);
        Ok(s)
    }

    /// 接管磁盘上所有存活记录（Go `Manager.ReattachAll`）：serve 启动时的收尾。
    ///
    /// - 最多 [`REATTACH_CONCURRENCY`] 个并发；
    /// - 单条 [`REATTACH_TIMEOUT`]，由 `reattach` 内部的 `wait_ready` 承担（Go `reattachTimeout`
    ///   只罩 `waitReady`）；整条接管不再套外层超时 —— 自检要 >3s 才能读到补丁的慢但健康窗口
    ///   不能被误标成 lost；
    /// - 总预算 [`REATTACH_BUDGET`]：排队等到名额时预算已用完的记录直接标 lost，不再尝试；
    /// - pid 不活 / 不是该 profile 的 chrome 的记录就地清掉（既不进 ok 也不进 lost）；
    /// - 本进程已有 `session(id)` 的记录跳过；
    /// - 失败一律落盘 `injectionLost=true` 并以 [`InjectionLost`] 返回（调用方必须显式报出来）。
    ///
    pub async fn reattach_all(&self) -> (Vec<String>, Vec<InjectionLost>) {
        let recs = crate::runtime::list_runtime(&self.inner.home);
        if recs.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let deadline = Instant::now() + REATTACH_BUDGET;
        let sem = Arc::new(Semaphore::new(REATTACH_CONCURRENCY));
        let mut set = tokio::task::JoinSet::new();
        let mut ok: Vec<String> = Vec::new();
        let mut lost: Vec<InjectionLost> = Vec::new();

        for rec in recs {
            if self.session(&rec.window_id).is_some() {
                continue;
            }
            // 死记录 / 假记录：不占并发名额，直接就地清掉。
            let want_profile = if rec.user_data_dir.is_empty() {
                paths::join(&[
                    &self.inner.home,
                    crate::DIR_PROFILES,
                    &crate::safe_name(&rec.window_id),
                ])
            } else {
                rec.user_data_dir.clone()
            };
            let host_record = rec.injection_mode == InjectionMode::Host.as_str();
            let valid_owner = if host_record {
                pid_is_miniblink_host(rec.pid, &rec.args)
            } else {
                pid_is_chrome_for(rec.pid, &want_profile)
            };
            if !crate::runtime::pid_alive(rec.pid) || !valid_owner {
                tracing::info!(
                    target: "launcher",
                    "[reattach] 清理无效记录 {}（pid {}：进程不存在或不是该 profile 的内核宿主）",
                    rec.window_id,
                    rec.pid
                );
                if let Err(e) = crate::runtime::remove_current(
                    &self.inner.home,
                    &rec.window_id,
                    rec.pid,
                    Some(rec.started_at),
                ) {
                    tracing::warn!(target: "runtime", "清理窗口 {} 的记录失败: {e}", rec.window_id);
                }
                continue;
            }
            // 并发名额先拿到再判预算：排队的记录超预算就直接标 lost，不再等它连 CDP。
            let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                break;
            };
            if Instant::now() > deadline {
                lost.push(mark_injection_lost(
                    &self.inner.home,
                    &rec,
                    "接管总预算（8s）已用完，未尝试连接".to_string(),
                ));
                continue;
            }
            let mgr = self.clone();
            set.spawn(async move {
                let _permit = permit;
                let home = mgr.home().to_string();
                // serve 已开始监听，可能与同一 profile 的 API open 同时接管。
                let _guard = mgr.lock_profile(&want_profile).await;
                if mgr.live_session(&rec.window_id).is_some() {
                    return Ok(rec.window_id);
                }
                match mgr.reattach(rec.clone()).await {
                    Ok(_) => Ok(rec.window_id.clone()),
                    // reattach 的 fail() 已经把 injectionLost 落盘了，不再重复写。
                    Err(LauncherError::InjectionLost {
                        window_id,
                        pid,
                        port,
                        reason,
                    }) => Err(InjectionLost {
                        window_id,
                        pid,
                        port,
                        reason,
                    }),
                    // 校验类失败（pid 复用 / 端口张冠李戴 / 进程已死）不走 fail()，
                    // 这里必须自己补一条 lost —— 否则 API 会报 running + 一个假端口。
                    Err(e) => Err(mark_injection_lost(&home, &rec, e.to_string())),
                }
            });
        }

        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(Ok(id)) => ok.push(id),
                Ok(Err(il)) => lost.push(il),
                Err(e) => tracing::warn!(target: "launcher", "[reattach] 接管任务异常结束: {e}"),
            }
        }
        ok.sort();
        (ok, lost)
    }

    fn spawn_reattach_monitor(&self, s: &Session) {
        let mgr = self.clone();
        let inner = Arc::clone(&self.inner);
        let session = s.clone();
        let id = s.window_id.clone();
        let pid = i64::from(s.pid);
        let done = Arc::clone(&s.done_tx);
        tokio::spawn(async move {
            loop {
                if *done.borrow() {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                if *done.borrow() {
                    return;
                }
                if !crate::runtime::pid_alive(pid) {
                    done.send_replace(true);
                    if let Ok(mut map) = inner.sessions.lock()
                        && map.get(&id).is_some_and(|cur| {
                            cur.pid == session.pid && cur.started_at == session.started_at
                        })
                    {
                        map.remove(&id);
                    }
                    mgr.remove_session_record(&session);
                    mgr.cleanup_extinject_after_exit(
                        &session.user_data_dir,
                        i64::from(session.pid),
                    );
                    return;
                }
            }
        });
    }

    /// 内核退出后的注入扩展收尾：仅当该 pid 已不在、同一 profile 没有别的存活运行记录，
    /// 且当前没有别的 open/close/cleanup 持有该 profile 锁时，清掉 WhorlInject 的扩展目录、
    /// 锁文件和 Chromium 偏好里的扩展记录。best-effort。
    fn cleanup_extinject_after_exit(&self, profile_dir: &str, exited_pid: i64) {
        if profile_dir.is_empty() || exited_pid <= 0 {
            return;
        }
        let Some(_guard) = self.try_lock_profile(profile_dir) else {
            return;
        };
        // 强杀返回后进程可能还要几十毫秒才被内核回收；给它一个短窗口再判定，
        // 否则清理会被"看起来还活着"的 pid 误跳过。正常情况下立即返回。
        if !crate::graceful::wait_gone(exited_pid, Duration::from_millis(800)) {
            return;
        }
        let profile_in_use = crate::runtime::list_runtime(&self.inner.home)
            .into_iter()
            .any(|rec| {
                rec.pid != exited_pid
                    && rec.user_data_dir == profile_dir
                    && crate::runtime::pid_alive(rec.pid)
            });
        if !profile_in_use {
            crate::extinject::cleanup_after_close(profile_dir);
            if let Ok(hooks) = self.inner.after_exit_hooks.lock() {
                for h in hooks.iter() {
                    h(profile_dir);
                }
            }
        }
    }

    pub(crate) fn cleanup_ephemeral_after_exit(
        &self,
        window_id: &str,
        profile_dir: &str,
        exited_pid: i64,
    ) {
        if let Some(dir) = self.inner.ephemeral_profiles.lock().ok().and_then(|mut g| {
            g.get(window_id)
                .is_some_and(|p| p == Path::new(profile_dir))
                .then(|| g.remove(window_id))
                .flatten()
        }) {
            crate::handover::remove_ephemeral_dir_if_unused(&self.inner.home, &dir, exited_pid);
        }
    }
}

/// 端口监听者 pid（0 = 查不到）。
#[must_use]
pub fn port_owner(port: i64) -> Option<u32> {
    let p = u16::try_from(port).ok().filter(|p| *p > 0)?;
    deps::proc_::port_owner_pid(p)
}

/// 确认 pid 是这个 profile 的 chrome（Go `PIDIsChromeFor`）。
#[must_use]
pub fn pid_is_chrome_for(pid: i64, want_profile: &str) -> bool {
    if !crate::runtime::pid_alive(pid) {
        return false;
    }
    let Ok(pid_u) = u32::try_from(pid) else {
        return false;
    };
    // 第一道判据「是不是 chrome」用**进程镜像名**（Go runtime_windows.go 的
    // QueryFullProcessImageNameW / unix 的 /proc/<pid>/exe）：镜像名由内核给出，
    // argv[0] 伪造不了（CreateProcessW 的 lpApplicationName 与 lpCommandLine 可以不一致），
    // 这一步不依赖命令行，足以挡掉绝大多数 pid 复用。
    let image = deps::proc_::process_image_name(pid_u);
    let image_is_chrome = image
        .as_deref()
        .is_some_and(|img| paths::base(img).to_ascii_lowercase().contains("chrom"));
    if image.is_some() && !image_is_chrome {
        return false; // 镜像名不含 chrom：不是 chrome，与命令行无关
    }
    if image_is_chrome && want_profile.is_empty() {
        return true; // 镜像名已经确认是 chrome，不需要命令行
    }

    let Some(args) = deps::proc_::cmdline(pid_u) else {
        return false; // 无法核对 profile，不能据此向进程发送关闭信号。
    };
    // 镜像名拿不到（权限 / 进程刚起）时退回 argv[0] 判据：不比改动前更弱。
    if !image_is_chrome {
        let Some(first) = args.first() else {
            return false; // 命令行可读但切不出 token：与 Go 一致判否（不是"读不到"那条分支）
        };
        if !paths::base(first).to_ascii_lowercase().contains("chrom") {
            return false;
        }
    }
    if want_profile.is_empty() {
        return true;
    }
    let want = paths::clean(want_profile);
    for a in &args {
        let a = a.trim_matches('"');
        if let Some(v) = crate::cmdline::flag_value(a, "--user-data-dir") {
            let got = paths::clean(v.trim_matches('"'));
            let eq = if cfg!(windows) {
                got.eq_ignore_ascii_case(&want)
            } else {
                got == want
            };
            if eq {
                return true;
            }
        }
    }
    false
}

/// 确认 pid 是本 launcher 起的 MiniBlink 宿主（`whorl __miniblink-host --config <path>`）。
///
/// 镜像名必须是 `whorl`（或测试替身 `whorl-miniblink-host`），且命令行带
/// `__miniblink-host` 与本次记录的 `--config <path>`；不依赖端口（MiniBlink 无 CDP）。
#[must_use]
pub fn pid_is_miniblink_host(pid: i64, recorded_args: &[String]) -> bool {
    if !crate::runtime::pid_alive(pid) {
        return false;
    }
    let Ok(pid_u) = u32::try_from(pid) else {
        return false;
    };
    let image = deps::proc_::process_image_name(pid_u).unwrap_or_default();
    let img_l = paths::base(&image).to_ascii_lowercase();
    if !image.is_empty() && !img_l.contains("whorl") {
        return false;
    }
    let Some(args) = deps::proc_::cmdline(pid_u) else {
        return false;
    };
    if !args.iter().any(|a| a == "__miniblink-host") {
        return false;
    }
    let want_cfg = recorded_args
        .iter()
        .position(|a| a == "--config")
        .and_then(|i| recorded_args.get(i + 1));
    let Some(want) = want_cfg else {
        return false;
    };
    let want_norm = paths::clean(want);
    args.iter().any(|a| {
        let got = paths::clean(a.trim_matches('"'));
        if cfg!(windows) {
            got.eq_ignore_ascii_case(&want_norm)
        } else {
            got == want_norm
        }
    })
}

/// 把记录标成 `injectionLost=true` 落盘，并返回给调用方的 lost 条目
/// （Go `ReattachAll` 的 `rec.InjectionLost = true; putRuntime(...)`）。
fn mark_injection_lost(
    home: &str,
    rec: &crate::runtime::RuntimeRecord,
    reason: String,
) -> InjectionLost {
    let mut r2 = rec.clone();
    r2.injection_lost = true;
    let _ = crate::runtime::update_current(home, &r2);
    InjectionLost {
        window_id: rec.window_id.clone(),
        pid: rec.pid,
        port: rec.port,
        reason,
    }
}

/// 宿主环境快照（Go `os.Environ()`）：`KEY=VALUE` 列表。
///
/// 用 `vars_os` 而不是 `vars`：`vars` 遇到非 UTF-8 的键/值会 panic，库代码不能赌宿主环境。
fn host_env() -> Vec<String> {
    std::env::vars_os()
        .map(|(k, v)| format!("{}={}", k.to_string_lossy(), v.to_string_lossy()))
        .collect()
}

/// 真启动用的完整环境（Go `cmd.Env = kernel.OverrideEnv(os.Environ(), kernel.Env(w, o))`）。
///
/// `plan.env` 只是"要覆写的键"；必须先从宿主环境里剔掉同名键（7 个 LOCALE_* + 3 个字体键
/// 是无条件剔），再整体交给子进程。否则宿主 `LC_MESSAGES=zh_CN` / `XDG_CACHE_HOME` 会活下来，
/// glibc/ICU 取到宿主语系 —— Go 注释里点名的 P0-1「设了 de-DE 但 ICU 恒为 zh-CN」原地复发。
fn spawn_env(host: &[String], plan: &[String]) -> Vec<String> {
    deps::kernel::override_env(host, plan)
}

/// 轮询 `/json/version` 直到 CDP 就绪（Go `waitReady`）。
pub async fn wait_ready(port: u16, timeout: Duration) -> Result<VersionInfo, String> {
    let timeout = if timeout.is_zero() {
        Duration::from_secs(30)
    } else {
        timeout
    };
    let deadline = Instant::now() + timeout;
    let mut last = String::new();
    loop {
        if Instant::now() >= deadline {
            break;
        }
        match tokio::time::timeout(Duration::from_secs(2), http_json_version(port)).await {
            Ok(Ok(v)) if !v.web_socket_debugger_url.is_empty() => return Ok(v),
            Ok(Ok(_)) => last = "/json/version 返回异常: webSocketDebuggerUrl 为空".to_string(),
            Ok(Err(e)) => last = e.to_string(),
            Err(_) => last = "请求超时".to_string(),
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    if last.is_empty() {
        last = "超时".to_string();
    }
    Err(format!("等 CDP 就绪超时（{timeout:?}）: {last}"))
}

/// 三层端口绑定校验（Go `verifyKernelPort`）。
pub async fn verify_kernel_port(pid: i64, port: i64) -> Result<(), String> {
    if pid <= 2 {
        return Err(format!("内核 pid 非法: {pid}"));
    }
    let pid_u = u32::try_from(pid).map_err(|_| format!("内核 pid 非法: {pid}"))?;
    let raw = deps::proc_::cmdline_raw_vec(pid_u)
        .ok_or_else(|| format!("读 pid {pid} 的 cmdline 失败（无法确认端口归属）"))?;
    if raw.is_empty() {
        return Err(format!(
            "pid {pid} 的 cmdline 为空（进程刚 exec 或已是僵尸），无法确认端口归属"
        ));
    }
    let arg_port = crate::cmdline::parse_debug_port(pid, &raw).map_err(|e| e.to_string())?;
    if arg_port != port {
        return Err(format!(
            "内核实际使用 --remote-debugging-port={arg_port}，不是分配给它的 {port}（内核自己改端口或 pid 已复用）"
        ));
    }
    let port_u16 = u16::try_from(port).map_err(|_| format!("端口 {port} 无效"))?;
    let vi = tokio::time::timeout(Duration::from_secs(3), http_json_version(port_u16))
        .await
        .map_err(|_| format!("端口 {port} 的 /json/version 不可达: 超时"))?
        .map_err(|e| format!("端口 {port} 的 /json/version 不可达: {e}"))?;
    let ws_port = ws_url_port(&vi.web_socket_debugger_url);
    if ws_port != 0 && i64::from(ws_port) != port {
        return Err(format!(
            "端口 {port} 的 CDP webSocketDebuggerUrl 指向端口 {ws_port}（不是我们起的那个内核）"
        ));
    }
    let owner = wait_port_owner(port, pid, Duration::from_secs(3)).await;
    if owner != u32::try_from(pid).unwrap_or(0) {
        return Err(format!(
            "端口 {port} 的监听者是 pid {owner}，不是刚起的内核 pid {pid}"
        ));
    }
    Ok(())
}

async fn wait_port_owner(port: i64, want: i64, timeout: Duration) -> u32 {
    let deadline = Instant::now() + timeout;
    let mut last = 0u32;
    loop {
        if let Some(owner) = port_owner(port) {
            if i64::from(owner) == want {
                return owner;
            }
            last = owner;
        }
        if Instant::now() >= deadline {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
}

/// 读文件尾部最多 n 行，滤掉 dbus 噪声（Go `tailFile`）。
#[must_use]
pub fn tail_file(path: &str, n: usize) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let trimmed = text.trim_end_matches('\n');
    let mut lines: Vec<&str> = trimmed.split('\n').collect();
    if lines.len() > n {
        lines = lines[lines.len() - n..].to_vec();
    }
    lines
        .into_iter()
        .filter(|l| !l.contains("dbus") && !l.contains("Failed to connect to the bus"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn kill_external(pid: i64, grace: Duration) {
    // 仅用于本进程仍持有 ChildGuard 的子进程。
    let _ = kill_external_checked(pid, grace, || Ok(()));
}

fn kill_external_checked(
    pid: i64,
    grace: Duration,
    verify: impl Fn() -> Result<(), LauncherError>,
) -> Result<(), LauncherError> {
    if pid <= 2 {
        return Ok(());
    }
    verify()?;
    #[cfg(windows)]
    {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let tk = format!(r"{root}\System32\taskkill.exe");
        let _ = std::process::Command::new(&tk)
            .creation_flags(CREATE_NO_WINDOW)
            .args(["/PID", &pid.to_string(), "/T"])
            .output();
        if !crate::graceful::wait_gone(pid, grace) {
            verify()?;
            let _ = std::process::Command::new(&tk)
                .creation_flags(CREATE_NO_WINDOW)
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .output();
            // taskkill /F 返回时进程可能还在收尾；不等它退出就做 pid_alive 判断，
            // 紧随其后的扩展痕迹清理会以为内核还活着而跳过。
            let _ = crate::graceful::wait_gone(pid, grace);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .output();
        if !crate::graceful::wait_gone(pid, grace) {
            verify()?;
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .output();
            let _ = crate::graceful::wait_gone(pid, grace);
        }
    }
    Ok(())
}

/// 读磁盘上某窗口的运行端口（Go `PortFromRecord`）。
#[must_use]
pub fn port_from_record(home: &str, window_id: &str) -> Option<i64> {
    crate::runtime::get_runtime(home, window_id).map(|r| r.port)
}

/// 打开的指纹浏览器窗口任务栏图标（内置多尺寸 ICO，避免依赖外部文件路径）。
const BROWSER_WINDOW_ICO: &[u8] = include_bytes!("../assets/browser-window.ico");
const BROWSER_WINDOW_ICO_NAME: &str = "browser-window.ico";

/// 将内置浏览器窗口任务栏图标按需落盘到 `<home>/browser-window.ico`（内容相同不重复写）。
fn ensure_browser_window_ico(home: &str) -> Option<PathBuf> {
    if home.trim().is_empty() {
        return None;
    }
    let dir = Path::new(home);
    if std::fs::create_dir_all(dir).is_err() {
        return None;
    }
    let path = dir.join(BROWSER_WINDOW_ICO_NAME);
    let already_synced = std::fs::read(&path)
        .map(|cur| cur == BROWSER_WINDOW_ICO)
        .unwrap_or(false);
    if !already_synced && std::fs::write(&path, BROWSER_WINDOW_ICO).is_err() {
        return None;
    }
    Some(path)
}

/// 为有头启动的浏览器窗口应用自定义底部任务栏图标（Windows 走 `WM_SETICON`，非 Windows 为空操作）。
///
/// 在进程刚 spawn 后立即以 15ms 频率扫描含隐藏顶层窗的 HWND，抢在 `ShowWindow` 触发任务栏按钮创建前写入图标，
/// 窗口可见后再按节拍补写防止 Chromium 首帧重置。
#[cfg(windows)]
fn spawn_browser_window_icon_applier(home: &str, pid: u32) {
    if pid <= 2 {
        return;
    }
    let Some(ico_path) = ensure_browser_window_ico(home) else {
        return;
    };
    tokio::spawn(async move {
        let mut seen_visible = false;
        // 前 6 秒高频 15ms 轮询（400 次）：在窗口隐藏创建期就先写 WM_SETICON，杜绝闪烁。
        for _ in 0..400 {
            if !deps::proc_::is_alive(pid) {
                return;
            }
            let (_total, visible) =
                whorl_proc::window::set_all_top_level_windows_icon_for_pid(pid, &ico_path);
            if visible > 0 {
                seen_visible = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        if !seen_visible {
            return;
        }
        // 窗口显示后分阶段补设，防止 Chromium 首帧渲染与标题更新重设图标。
        for wait_ms in [150u64, 500u64, 1_200u64, 2_500u64] {
            tokio::time::sleep(Duration::from_millis(wait_ms)).await;
            if !deps::proc_::is_alive(pid) {
                return;
            }
            let _ = whorl_proc::window::set_all_top_level_windows_icon_for_pid(pid, &ico_path);
        }
    });
}

#[cfg(not(windows))]
fn spawn_browser_window_icon_applier(_home: &str, _pid: u32) {
    let _ = ensure_browser_window_ico;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[tokio::test]
    async fn restore_reuses_only_the_held_profile_lock_in_this_task() {
        let home = tempfile::tempdir().unwrap();
        let guard = lock_profile_io(home.path(), "one").await.unwrap();
        let kernel = home.path().join("chrome.exe");
        std::fs::write(&kernel, b"stub").unwrap();
        let manager = Manager::new(home.path(), kernel);
        let window = Window {
            id: "one".into(),
            ..Window::default()
        };
        manager.inner.sessions.lock().unwrap().insert(
            window.id.clone(),
            session_stub(&window.id, std::process::id()),
        );
        with_profile_io(&guard, async {
            let session = tokio::time::timeout(
                Duration::from_secs(2),
                manager.open(&window, None, OpenOptions::default()),
            )
            .await
            .expect("临时会话不能等待自己已持有的锁")
            .unwrap();
            assert_eq!(session.window_id, window.id);
            let other = lock_profile_io(home.path(), "two").await.unwrap();
            assert_ne!(guard.path(), other.path());
            assert!(
                tokio::spawn(async { PROFILE_IO.try_with(|_| ()).is_err() })
                    .await
                    .unwrap()
            );
        })
        .await;
        assert!(PROFILE_IO.try_with(|_| ()).is_err());
    }

    #[test]
    fn browser_window_ico_materializes_valid_ico_idempotently() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let p1 = ensure_browser_window_ico(h).expect("ico path");
        let bytes = std::fs::read(&p1).expect("read ico");
        assert!(bytes.len() > 22, "ico should not be empty");
        assert_eq!(&bytes[0..4], &[0x00, 0x00, 0x01, 0x00], "valid ICO header");
        let p2 = ensure_browser_window_ico(h).expect("ico path second call");
        assert_eq!(p1, p2);
    }

    fn rec(id: &str, pid: i64) -> crate::runtime::RuntimeRecord {
        crate::runtime::RuntimeRecord {
            window_id: id.to_string(),
            pid,
            port: 9399,
            ..crate::runtime::RuntimeRecord::default()
        }
    }

    #[test]
    fn zero_cdp_ready_decision_requires_exact_false_pre_webdriver() {
        use serde_json::json;
        let report = |pre: Value| whorl_extctl::Report {
            main_applied: true,
            pre_webdriver: pre,
            ..whorl_extctl::Report::default()
        };

        assert_eq!(zero_cdp_ready_decision(&report(json!(false))), Ok(()));

        for wrong in [json!(true), Value::Null, json!("false"), json!(0)] {
            let err = zero_cdp_ready_decision(&report(wrong.clone()))
                .expect_err("preWebdriver 不是严格 false 必须拒绝");
            assert!(
                err.contains("注入前原生 navigator.webdriver 不是 false（preWebdriver="),
                "unexpected error: {err}"
            );
            assert!(err.contains(&format!("preWebdriver={wrong}")), "{err}");
        }

        // 字段缺失（上报只带 mainApplied）反序列化为 null，同样必须拒绝。
        let missing: whorl_extctl::Report =
            serde_json::from_str(r#"{"mainApplied":true}"#).expect("valid report json");
        assert_eq!(missing.pre_webdriver, Value::Null);
        let err = zero_cdp_ready_decision(&missing).expect_err("缺失 preWebdriver 必须拒绝");
        assert!(err.contains("preWebdriver=null"), "{err}");

        // mainApplied=false 保留原有拒绝文案，与 preWebdriver 无关。
        let not_applied = whorl_extctl::Report {
            main_applied: false,
            pre_webdriver: json!(false),
            ..whorl_extctl::Report::default()
        };
        assert_eq!(
            zero_cdp_ready_decision(&not_applied).unwrap_err(),
            "注入不可用，拒绝启动裸指纹浏览器: 注入扩展上报 mainApplied=false"
        );
    }

    #[test]
    fn restricted_startup_pages_are_named_in_failure_decision() {
        use serde_json::json;
        // 普通可注入页面/本地文件不受影响（保持原拒绝文案，不误报受限）。
        assert_eq!(restricted_page_reason(""), None);
        assert_eq!(restricted_page_reason("http://127.0.0.1:63518/probe"), None);
        assert_eq!(restricted_page_reason("https://example.com/start"), None);
        assert_eq!(restricted_page_reason("file:///C:/temp/page.html"), None);
        assert_eq!(
            restricted_page_reason("https://chromewebstore.google.com/detail/abc"),
            Some("Chrome 应用商店页面（禁止扩展脚本注入）")
        );
        for href in [
            "chrome://version/",
            "CHROME://settings/",
            "chrome-extension://abcdef/x.html",
            "devtools://devtools/bundled/inspector.html",
            "about:srcdoc",
            "about:blank#frag",
            "view-source:https://example.com/",
            "https://chrome.google.com/webstore/category/extensions",
        ] {
            assert!(
                restricted_page_reason(href).is_some(),
                "{href} 应判定为受限启动页"
            );
        }

        // 扩展上报失败 + 受限 href：文案包含原因、source、href 与可操作提示。
        let rep = whorl_extctl::Report {
            main_applied: false,
            pre_webdriver: json!(false),
            href: "chrome://version/".into(),
            source: "sw".into(),
            ..whorl_extctl::Report::default()
        };
        let err = zero_cdp_ready_decision(&rep).expect_err("受限页必须拒绝");
        for needle in [
            "mainApplied=false",
            "source=sw",
            "href=chrome://version/",
            "chrome:// 浏览器内部页",
            "startupUrl",
            "普通 http/https 启动页",
            "--debug-cdp",
        ] {
            assert!(err.contains(needle), "缺 {needle}: {err}");
        }

        // 普通页面失败：不附加受限提示，但保留 source/href 之外的原行为。
        let rep = whorl_extctl::Report {
            main_applied: false,
            pre_webdriver: json!(false),
            href: "https://example.com/".into(),
            source: "sw".into(),
            ..whorl_extctl::Report::default()
        };
        assert_eq!(
            zero_cdp_ready_decision(&rep).unwrap_err(),
            "注入不可用，拒绝启动裸指纹浏览器: 注入扩展上报 mainApplied=false"
        );

        // mainApplied=true 时不受 href 影响（占位 href 也可通过）。
        let rep = whorl_extctl::Report {
            main_applied: true,
            pre_webdriver: json!(false),
            href: "chrome://version/".into(),
            source: "sw".into(),
            ..whorl_extctl::Report::default()
        };
        assert_eq!(zero_cdp_ready_decision(&rep), Ok(()));
    }

    #[test]
    fn open_options_default_disables_control_and_pipe() {
        let opts = OpenOptions::default();
        assert!(!opts.enable_pipe);
        assert!(!opts.enable_control);
        assert!(!should_use_pipe_cdp(&opts));
        assert!(OpenOptions::default().with_pipe(true).enable_pipe);
        assert!(
            !OpenOptions::default()
                .with_pipe(true)
                .with_pipe(false)
                .enable_pipe
        );
        assert!(OpenOptions::default().with_control(true).enable_control);
    }

    #[test]
    fn should_use_pipe_cdp_truth_table() {
        // 日常默认 false
        assert!(!should_use_pipe_cdp(&OpenOptions::default()));
        // detach false（即使显式 enable_pipe）
        assert!(!should_use_pipe_cdp(
            &OpenOptions::default().with_detach(true).with_pipe(true)
        ));
        // debug_cdp false（即使显式 enable_pipe）
        assert!(!should_use_pipe_cdp(
            &OpenOptions::default().with_debug_cdp(true).with_pipe(true)
        ));
        // enable_control true
        assert!(should_use_pipe_cdp(
            &OpenOptions::default().with_control(true)
        ));
        // enable_pipe true
        assert!(should_use_pipe_cdp(&OpenOptions::default().with_pipe(true)));
        // debug_cdp + enable_control false
        assert!(!should_use_pipe_cdp(
            &OpenOptions::default()
                .with_debug_cdp(true)
                .with_control(true)
        ));
        // detach + enable_control false
        assert!(!should_use_pipe_cdp(
            &OpenOptions::default().with_detach(true).with_control(true)
        ));
    }

    #[tokio::test]
    async fn authenticated_socks5_bridge_keeps_socks5_scheme_in_launch_args() {
        for upstream_scheme in ["socks5", "socks5h"] {
            let px = Proxy {
                protocol: upstream_scheme.to_string(),
                host: "upstream-socks.internal.example".to_string(),
                port: 11080,
                username: "socks-user-secret".to_string(),
                password: "socks-pass-secret".to_string(),
                ..Proxy::default()
            };
            let bp = crate::proxybridge::plan_for(Some(&px), None, false, false, false)
                .expect("plan_for")
                .expect("authenticated socks5 needs bridge");
            assert_eq!(bp.scheme, upstream_scheme);
            let bridge = whorl_proxybridge::Bridge::start_with_scheme(
                &bp.scheme,
                &bp.host,
                bp.port,
                &bp.username,
                &bp.password,
            )
            .await
            .expect("start socks bridge");
            let bridge_url = bridge.url();
            assert!(
                bridge_url.starts_with("socks5://127.0.0.1:"),
                "{upstream_scheme} 本地桥入口必须是 socks5://127.0.0.1:<port>: {bridge_url}"
            );
            assert_ne!(bridge_url, px.url());

            let mut route = whorl_kernel::Route {
                mode: "system".to_string(),
                proxy_server: bridge_url.clone(),
                source: "proxybridge-local".to_string(),
                no_proxy: false,
            };
            assert_eq!(route.proxy_server, bridge_url);
            route.source = "proxybridge-local".to_string();

            let w = Window {
                id: format!("win_socks_bridge_{upstream_scheme}"),
                ..Window::default()
            };
            let home = tempfile::tempdir().expect("home");
            let plan = crate::launchargs::plan_launch(
                home.path(),
                &w,
                &crate::LaunchOpts {
                    proxy: Some(&px),
                    port: 0,
                    headless: true,
                    route: Some(route),
                    bin: Some(home.path().join("chrome")),
                    extctl_port: 54321,
                    debug_cdp: false,
                    ..crate::LaunchOpts::default()
                },
            )
            .expect("plan_launch");

            let expected_proxy = format!("--proxy-server={bridge_url}");
            assert!(plan.args.contains(&expected_proxy), "args: {:?}", plan.args);
            assert!(
                plan.args
                    .iter()
                    .any(|a| a.starts_with("--host-resolver-rules=MAP * ~NOTFOUND"))
            );
            assert!(
                plan.args
                    .iter()
                    .any(|a| a == "--proxy-bypass-list=<-loopback>;127.0.0.1:54321")
            );
            assert!(
                plan.args
                    .iter()
                    .any(|a| a == "--proxy-server" || a.starts_with("--proxy-server="))
                    && !plan.args.iter().any(|a| a.contains("proxy-server=http://")),
                "不得把本地 socks5 入口改写成 http://"
            );
            for a in &plan.args {
                assert!(
                    !a.contains("upstream-socks.internal.example"),
                    "泄漏上游主机: {a}"
                );
                assert!(!a.contains("11080"), "泄漏上游端口: {a}");
                assert!(!a.contains("socks-user-secret"), "泄漏用户名: {a}");
                assert!(!a.contains("socks-pass-secret"), "泄漏密码: {a}");
            }
            // 直连参数路径（未经桥）仍是上游原始 scheme，但带凭据零 CDP 生产路径一定走桥。
            assert_eq!(
                whorl_kernel::host_resolver_rules(&bridge_url),
                "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1"
            );
            bridge.close().await;
        }
    }

    #[test]
    fn port_range_defaults_and_clamps() {
        assert_eq!(port_range_for(9400), (9400, 9499));
        assert_eq!(port_range_for(0), (9300, 9399));
        assert_eq!(port_range_for(-5), (9300, 9399));
        assert_eq!(port_range_for(70000), (9300, 9399));
        assert_eq!(port_range_for(65500), (65500, 65535));
    }

    #[test]
    fn legacy_daily_profile_plan_uses_aliasmode_kernel() {
        let d = tempfile::tempdir().unwrap();
        let w: whorl_model::Window = serde_json::from_value(serde_json::json!({
            "id": "win_legacy_daily",
            "name": "legacy",
            "osType": "windows",
            "profileMode": "daily"
        }))
        .unwrap();
        w.validate().unwrap();
        let bin = d
            .path()
            .join("aliasmode-chromium-159.0.8154.34-windows-x64")
            .join("chrome.exe");
        let m = Manager::new(d.path(), &bin);
        let plan = m
            .plan_launch(
                &w,
                &crate::LaunchOpts {
                    bin: Some(bin.clone()),
                    headless: true,
                    ..crate::LaunchOpts::default()
                },
            )
            .expect("plan");
        assert_eq!(plan.bin, bin);
        assert!(plan.args.iter().any(|a| a.starts_with("--fingerprint=")));
    }

    /// 起核登记的三态：没起过 → None；仍在飞 → None（不归调用方管）；
    /// 已不再在飞（future 被丢弃 / 失败返回）→ 返回"是我这次起的"，且取走即摘表。
    #[test]
    fn pending_ownership_only_reports_starts_that_are_no_longer_in_flight() {
        let d = tempfile::tempdir().unwrap();
        let m = Manager::new(d.path().to_str().unwrap(), "no-such-kernel");
        assert!(
            m.pending_ownership("w1").is_none(),
            "没起过内核就没有待回收的所有权"
        );

        // 已 spawn、仍在飞：调用方（verify 还没超时）不能碰它。
        let in_flight = StartTicket::register(&m.inner, "w1", 4242);
        assert!(m.pending_ownership("w1").is_none(), "仍在飞的启动不返回");
        // future 被丢弃（verify 的 90s 超时）→ 条目留着，调用方查得到。
        drop(in_flight);
        let own = m.pending_ownership("w1").expect("被取消的启动必须查得到");
        assert_eq!(
            own,
            RecordOwnership {
                owned: true,
                pid: 4242
            }
        );
        assert!(
            m.pending_ownership("w1").is_none(),
            "取走即摘表，不重复回收"
        );

        // 正常交付：登记摘掉，之后任何人都查不到。
        let delivered = StartTicket::register(&m.inner, "w2", 77);
        delivered.finish();
        assert!(m.pending_ownership("w2").is_none(), "已交付的启动不留登记");

        // 同一窗口的后续启动覆盖旧条目（不会把上一台当成"待回收"）。
        let first = StartTicket::register(&m.inner, "w3", 1);
        drop(first);
        let second = StartTicket::register(&m.inner, "w3", 2);
        drop(second);
        let own = m.pending_ownership("w3").expect("最新一次启动");
        assert_eq!(own.pid, 2);
    }

    #[test]
    fn remove_runtime_if_respects_ownership() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        crate::runtime::put_runtime(h, &rec("w1", 4242)).unwrap();
        assert!(!m.remove_runtime_if(
            "w1",
            RecordOwnership {
                owned: false,
                pid: 4242
            }
        ));
        assert!(crate::runtime::get_runtime(h, "w1").is_some());
        assert!(!m.remove_runtime_if(
            "w1",
            RecordOwnership {
                owned: true,
                pid: 9999
            }
        ));
        assert!(crate::runtime::get_runtime(h, "w1").is_some());
        assert!(m.remove_runtime_if(
            "w1",
            RecordOwnership {
                owned: true,
                pid: 4242
            }
        ));
        assert!(crate::runtime::get_runtime(h, "w1").is_none());
    }

    #[tokio::test]
    async fn adopt_or_open_refuses_unusable_record_without_spawning() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, d.path().join("no-such-kernel"));
        // 当前进程活着，但 cmdline 不是 chrome → PIDIsChromeFor 判否。
        let pid = i64::from(std::process::id());
        let mut r = rec("w2", pid);
        r.user_data_dir = crate::paths::join(&[h, crate::DIR_PROFILES, "w2"]);
        crate::runtime::put_runtime(h, &r).unwrap();
        let w = whorl_model::Window {
            id: "w2".to_string(),
            ..whorl_model::Window::default()
        };
        let res = m.adopt_or_open(&w, None, OpenOptions::default()).await;
        let err = match res {
            Ok(_) => panic!("有不可用记录时必须报错，不得新建"),
            Err(e) => e,
        };
        assert!(err.to_string().contains("已不存在"), "{err}");
        assert!(m.session("w2").is_none());
        assert!(
            crate::runtime::get_runtime(h, "w2").is_none(),
            "无效记录应被清理"
        );
    }

    /// `open` 的认领步骤遇到死记录：清掉后自动重试一次并返回 None（继续新建），
    /// 不再让第一次 open 失败；公开的 `adopt_existing` 仍保留原来的报错语义。
    #[tokio::test]
    async fn open_adopt_step_retries_once_after_cleaning_dead_record() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, d.path().join("no-such-kernel"));
        let mut r = rec("w_dead", 0);
        r.user_data_dir = crate::paths::join(&[h, crate::DIR_PROFILES, "w_dead"]);
        crate::runtime::put_runtime(h, &r).unwrap();
        let w = whorl_model::Window {
            id: "w_dead".to_string(),
            ..whorl_model::Window::default()
        };

        let got = m
            .adopt_existing_for_open(&w)
            .await
            .expect("死记录不应阻止 open 的认领步骤");
        assert!(got.is_none(), "死记录清理后应返回 None，让 open 继续新建");
        assert!(
            crate::runtime::get_runtime(h, "w_dead").is_none(),
            "死记录应已被清理"
        );

        // 公开 API 的旧语义不变：直接调 adopt_existing 仍报"已不存在"。
        crate::runtime::put_runtime(h, &r).unwrap();
        let err = match m.adopt_existing(&w).await {
            Ok(_) => panic!("直接认领死记录仍应报错"),
            Err(e) => e,
        };
        assert!(err.to_string().contains("已不存在"), "{err}");
        assert!(crate::runtime::get_runtime(h, "w_dead").is_none());
    }

    #[tokio::test]
    async fn close_missing_window_reports_not_running() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        let err = m.close("win_none").await.unwrap_err();
        assert!(matches!(err, LauncherError::WindowNotRunning(_)), "{err}");
        assert!(m.live_session("win_none").is_none());
        assert!(m.list().is_empty());
    }

    #[tokio::test]
    async fn close_owned_foreign_record_is_not_removed() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        crate::runtime::put_runtime(h, &rec("w3", 4242)).unwrap();
        let err = m
            .close_owned(
                "w3",
                RecordOwnership {
                    owned: false,
                    pid: 4242,
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, LauncherError::WindowNotRunning(_)));
        assert!(
            crate::runtime::get_runtime(h, "w3").is_some(),
            "foreign 记录不许删"
        );
    }

    #[tokio::test]
    async fn wait_ready_fails_fast_on_dead_port() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let started = Instant::now();
        let err = wait_ready(port, Duration::from_millis(250))
            .await
            .unwrap_err();
        assert!(err.contains("等 CDP 就绪超时"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    async fn long_running_child() -> ChildGuard {
        // 起一个长命进程当"内核"，验证销毁路径：杀树 + 只删本进程记录。
        let program = if cfg!(windows) { "ping" } else { "sleep" };
        let args = if cfg!(windows) {
            vec!["-n".to_string(), "60".to_string(), "127.0.0.1".to_string()]
        } else {
            vec!["60".to_string()]
        };
        ChildGuard::spawn(ChildSpec::new(program, args), Duration::from_secs(1))
            .await
            .expect("spawn helper")
    }

    #[tokio::test]
    async fn failed_runtime_registration_rolls_back_child() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        std::fs::create_dir(crate::runtime::runtime_path(h)).unwrap();
        let child = long_running_child().await;
        let pid = child.pid().unwrap();
        let guard = Arc::new(AsyncMutex::new(child));
        let mut s = session_stub("w", pid);
        s.child = Some(Arc::clone(&guard));
        let err = m
            .register_child(&s, guard, &rec("w", i64::from(pid)))
            .await
            .unwrap_err();
        assert!(matches!(err, LauncherError::Io { .. }), "{err}");
        assert!(m.session("w").is_none());
        assert!(!deps::proc_::is_alive(pid));
    }

    #[tokio::test]
    async fn destroy_path_kills_process_releases_port_and_removes_own_record() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        let guard = long_running_child().await;
        let pid = guard.pid().expect("pid");
        assert!(deps::proc_::is_alive(pid));
        let (done_tx, _) = watch::channel(false);
        let s = Session {
            window_id: "w_destroy".to_string(),
            pid,
            port: 0,
            version: String::new(),
            browser: String::new(),
            user_data_dir: String::new(),
            log_path: String::new(),
            args: Vec::new(),
            started_at: 0,
            headless: true,
            injection_mode: "none".to_string(),
            warnings: Vec::new(),
            cdp: None,
            pipe_cdp: None,
            ext_dir: String::new(),
            ext_active: false,
            inject_mode: InjectionMode::None,
            owns_record: true,
            claim: None,
            child: Some(Arc::new(AsyncMutex::new(guard))),
            proxy_auth: None,
            ext_ctl: None,
            proxy_bridge: None,
            kernel_bin: PathBuf::new(),
            done_tx: Arc::new(done_tx),
        };
        crate::runtime::put_runtime(h, &rec("w_destroy", i64::from(pid))).unwrap();
        m.inner
            .sessions
            .lock()
            .unwrap()
            .insert(s.window_id.clone(), s.clone());
        assert!(
            Manager::confirm_exit(s.child.as_ref().unwrap(), pid, Duration::ZERO)
                .await
                .is_err()
        );
        assert!(m.session("w_destroy").is_some());
        assert!(crate::runtime::get_runtime(h, "w_destroy").is_some());
        assert!(!*s.done_tx.borrow());
        m.close("w_destroy").await.unwrap();
        assert!(m.session("w_destroy").is_none());
        assert!(crate::runtime::get_runtime(h, "w_destroy").is_none());
        assert!(!deps::proc_::is_alive(pid), "进程树应已被杀");
    }

    fn session_stub(id: &str, pid: u32) -> Session {
        let (done_tx, _) = watch::channel(false);
        Session {
            window_id: id.to_string(),
            pid,
            port: 0,
            version: String::new(),
            browser: String::new(),
            user_data_dir: String::new(),
            log_path: String::new(),
            args: Vec::new(),
            started_at: 0,
            headless: true,
            injection_mode: "none".to_string(),
            warnings: Vec::new(),
            cdp: None,
            pipe_cdp: None,
            ext_dir: String::new(),
            ext_active: false,
            inject_mode: InjectionMode::None,
            owns_record: true,
            claim: None,
            child: None,
            proxy_auth: None,
            ext_ctl: None,
            proxy_bridge: None,
            kernel_bin: PathBuf::new(),
            done_tx: Arc::new(done_tx),
        }
    }

    #[test]
    fn spawn_env_drops_host_locale_and_font_keys() {
        let host = vec![
            "PATH=/usr/bin".to_string(),
            "LANG=zh_CN.UTF-8".to_string(),
            "LC_MESSAGES=zh_CN.UTF-8".to_string(),
            "LC_TIME=zh_CN.UTF-8".to_string(),
            "LC_NUMERIC=de_DE.UTF-8".to_string(),
            "LC_MONETARY=de_DE.UTF-8".to_string(),
            "XDG_CACHE_HOME=/root/.cache".to_string(),
            "FONTCONFIG_FILE=/etc/fonts/fonts.conf".to_string(),
        ];
        let plan = vec![
            "TZ=Europe/Berlin".to_string(),
            "LANG=de-DE".to_string(),
            "LANGUAGE=de-DE".to_string(),
            "LC_ALL=de-DE".to_string(),
        ];
        let out = spawn_env(&host, &plan);
        assert!(out.contains(&"PATH=/usr/bin".to_string()), "{out:?}");
        for k in [
            "LC_MESSAGES",
            "LC_TIME",
            "LC_NUMERIC",
            "LC_MONETARY",
            "XDG_CACHE_HOME",
            "FONTCONFIG_FILE",
        ] {
            assert!(
                !out.iter().any(|e| e.starts_with(&format!("{k}="))),
                "宿主 {k} 必须被剔除: {out:?}"
            );
        }
        let lang: Vec<&str> = out.iter().filter_map(|e| e.strip_prefix("LANG=")).collect();
        assert_eq!(lang, vec!["de-DE"], "LANG 只能剩 plan 里那一条: {out:?}");
    }

    #[test]
    fn host_env_entries_are_key_value_pairs() {
        let env = host_env();
        assert!(!env.is_empty());
        assert!(
            env.iter().all(|e| e.contains('=')),
            "宿主环境项必须都是 KEY=VALUE: {env:?}"
        );
    }

    #[tokio::test]
    async fn close_disk_only_record_rejects_unrelated_process() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        // 另一个进程起的内核：内存里没有 session，只有磁盘记录。
        let (program, args) = if cfg!(windows) {
            (
                "ping",
                vec!["-n".to_string(), "60".to_string(), "127.0.0.1".to_string()],
            )
        } else {
            ("sleep", vec!["60".to_string()])
        };
        let guard = ChildGuard::spawn(ChildSpec::new(program, args), Duration::from_secs(1))
            .await
            .expect("spawn helper");
        let pid = guard.pid().expect("pid");
        assert!(deps::proc_::is_alive(pid));
        let mut r = rec("w_disk", i64::from(pid));
        r.port = 0;
        r.headless = true;
        crate::runtime::put_runtime(h, &r).unwrap();
        assert!(m.close("w_disk").await.is_err());
        assert!(deps::proc_::is_alive(pid), "不得终止无关的进程");
        assert_eq!(crate::runtime::get_runtime(h, "w_disk"), Some(r));
    }

    #[tokio::test]
    async fn reattach_all_cleans_dead_and_fake_records() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        // 死记录：起一个立刻退出的进程，用它的 pid。
        let mut child = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/c", "exit"])
                .spawn()
        } else {
            std::process::Command::new("sh")
                .args(["-c", "exit"])
                .spawn()
        }
        .unwrap();
        let dead_pid = i64::from(child.id());
        child.wait().unwrap();
        assert!(!crate::runtime::pid_alive(dead_pid));
        crate::runtime::put_runtime(h, &rec("w_dead", dead_pid)).unwrap();
        // 假记录：pid 活着（本进程），但 cmdline 不是 chrome。
        let mut fake = rec("w_fake", i64::from(std::process::id()));
        fake.user_data_dir = crate::paths::join(&[h, crate::DIR_PROFILES, "w_fake"]);
        crate::runtime::put_runtime(h, &fake).unwrap();

        let (ok, lost) = m.reattach_all().await;
        assert!(ok.is_empty(), "{ok:?}");
        assert!(lost.is_empty(), "{lost:?}");
        assert!(crate::runtime::get_runtime(h, "w_dead").is_none());
        assert!(crate::runtime::get_runtime(h, "w_fake").is_none());
    }

    #[tokio::test]
    async fn reattach_all_skips_records_with_live_session() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        m.inner.sessions.lock().unwrap().insert(
            "w_live".to_string(),
            session_stub("w_live", std::process::id()),
        );
        crate::runtime::put_runtime(h, &rec("w_live", 4242)).unwrap();

        let (ok, lost) = m.reattach_all().await;
        assert!(ok.is_empty(), "{ok:?}");
        assert!(lost.is_empty(), "{lost:?}");
        assert!(
            crate::runtime::get_runtime(h, "w_live").is_some(),
            "已有 session 的记录不许动"
        );
    }

    #[test]
    fn mark_injection_lost_persists_flag() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        crate::runtime::put_runtime(h, &rec("w_lost", 4242)).unwrap();
        let il = mark_injection_lost(h, &rec("w_lost", 4242), "boom".to_string());
        assert_eq!(il.window_id, "w_lost");
        assert_eq!(il.pid, 4242);
        assert_eq!(il.port, 9399);
        assert_eq!(il.reason, "boom");
        assert!(
            crate::runtime::get_runtime(h, "w_lost")
                .unwrap()
                .injection_lost
        );
    }

    /// Go TestReattachAllNoRecords：没有记录时立即返回空（不占并发、不等超时）。
    #[tokio::test]
    async fn reattach_all_no_records_returns_empty() {
        let d = tempfile::tempdir().unwrap();
        let m = Manager::new(d.path().to_str().unwrap(), "no-such-kernel");
        let start = std::time::Instant::now();
        let (ok, lost) = m.reattach_all().await;
        assert!(ok.is_empty(), "{ok:?}");
        assert!(lost.is_empty(), "{lost:?}");
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "空记录不该等超时: {:?}",
            start.elapsed()
        );
    }

    /// Go TestPortOwnerPID：端口归属反查（误接管防护的底层）。
    #[test]
    fn port_owner_pid_matches_listener() {
        let ln = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = i64::from(ln.local_addr().unwrap().port());
        assert_eq!(
            port_owner(port),
            Some(std::process::id()),
            "端口 {port} 的 owner 应为当前进程"
        );
        assert_eq!(port_owner(1), None, "端口 1 不该有 owner");
    }

    /// Go TestPIDAliveRejectsInit 的另一半：当前进程必须判成存活。
    #[test]
    fn pid_alive_current_process_is_alive() {
        assert!(crate::runtime::pid_alive(i64::from(std::process::id())));
    }

    // ---- 假 chrome 进程（examples/fake-chrome.rs）与其驱动的 Go 用例 ----

    /// 找 `examples/fake-chrome` 的可执行文件。
    ///
    /// 产物布局随 cargo 版本而变（经典布局是 `target/<profile>/deps/` + `examples/`，
    /// 本仓当前工具链把产物放在 `target/<profile>/build/<pkg>/<hash>/out/`），
    /// 所以不猜固定路径：从测试二进制往根走，每层扫 `examples/`、本层、`build/*/out/`，
    /// 同一层里有多个候选时取 mtime 最新的那个。
    /// 不依赖 `CARGO_BIN_EXE_*`：那个只在集成测试里注入，单元测试里没有。
    fn fake_chrome_exe() -> std::path::PathBuf {
        let cur = std::env::current_exe().expect("current_exe");
        let names: [&str; 2] = if cfg!(windows) {
            ["fake-chrome.exe", "fake_chrome.exe"]
        } else {
            ["fake-chrome", "fake_chrome"]
        };
        for anc in cur.ancestors().skip(1) {
            let mut dirs = vec![anc.join("examples"), anc.to_path_buf()];
            if let Ok(rd) = std::fs::read_dir(anc.join("build")) {
                for e in rd.flatten() {
                    let out = e.path().join("out");
                    if out.is_dir() {
                        dirs.push(out);
                    }
                }
            }
            let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
            for dir in &dirs {
                for n in names {
                    let p = dir.join(n);
                    if let Ok(md) = std::fs::metadata(&p) {
                        let t = md.modified().unwrap_or(std::time::UNIX_EPOCH);
                        if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                            best = Some((t, p));
                        }
                    }
                }
            }
            if let Some((_, p)) = best {
                return p;
            }
        }
        panic!(
            "找不到假 chrome 可执行文件（{names:?}）：用 `cargo test -p whorl-launcher` 跑（会编译 examples/），不要加 `--lib`；当前测试二进制 = {}",
            cur.display()
        );
    }

    /// 假 chrome：`pid_is_chrome_for` 两条判据（镜像名含 `chrom` + cmdline 带
    /// `--user-data-dir=<profile>`）都满足的活进程。
    ///
    /// 用 `ChildGuard` 托管（Windows Job Object / unix 进程组）：收尾杀整棵树，
    /// 测试二进制被强杀时 Job 句柄关闭也会连带回收，不留孤儿。
    struct FakeChrome {
        guard: ChildGuard,
        pid: i64,
    }

    impl FakeChrome {
        async fn start(profile: &str) -> Self {
            let exe = fake_chrome_exe();
            let spec = ChildSpec::new(
                exe.to_string_lossy().into_owned(),
                vec![
                    format!("--user-data-dir={profile}"),
                    "--remote-debugging-port=0".to_string(),
                ],
            );
            let guard = ChildGuard::spawn(spec, Duration::from_secs(1))
                .await
                .expect("起假 chrome 失败");
            let pid = i64::from(guard.pid().expect("假 chrome 必须有 pid"));
            // fork/exec 之间 cmdline 可能还是父进程的甚至为空（Go 的 waitCmdline 同）：
            // 等判据真的成立，不靠 sleep 碰运气。
            let deadline = Instant::now() + Duration::from_secs(5);
            while !pid_is_chrome_for(pid, profile) {
                assert!(
                    Instant::now() < deadline,
                    "假 chrome（pid {pid}）5s 内没满足 pid_is_chrome_for；cmdline={:?}",
                    deps::proc_::cmdline(u32::try_from(pid).unwrap_or(0))
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Self { guard, pid }
        }

        async fn start_with_slow_cdp(profile: &str, delay_ms: u64) -> (Self, u16) {
            let exe = fake_chrome_exe();
            let port = {
                let ln = std::net::TcpListener::bind("127.0.0.1:0").expect("bind free port");
                ln.local_addr().unwrap().port()
            };
            let spec = ChildSpec::new(
                exe.to_string_lossy().into_owned(),
                vec![
                    format!("--user-data-dir={profile}"),
                    format!("--remote-debugging-port={port}"),
                    format!("--fake-cdp-delay-ms={delay_ms}"),
                ],
            );
            let guard = ChildGuard::spawn(spec, Duration::from_secs(1))
                .await
                .expect("起假 chrome 失败");
            let pid = i64::from(guard.pid().expect("假 chrome 必须有 pid"));
            let deadline = Instant::now() + Duration::from_secs(5);
            while !pid_is_chrome_for(pid, profile)
                || port_owner(i64::from(port)).map(i64::from) != Some(pid)
            {
                assert!(
                    Instant::now() < deadline,
                    "假 chrome（pid {pid} port {port}）5s 内未就绪"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            (Self { guard, pid }, port)
        }
    }

    impl Drop for FakeChrome {
        fn drop(&mut self) {
            // 幂等：ChildGuard 自己的 Drop 还会再兜一层（关 Job 句柄 → 整棵树）。
            self.guard.kill();
        }
    }

    /// Go TestPIDIsChromeForRejectsWrongProfile：在真实进程上验 cmdline 判据
    /// （镜像名含 `chrom` + `--user-data-dir` 归属）。
    ///
    /// profile 路径带非 ASCII —— 这是 `split_windows_command_line` 改成 `Vec<u8>` +
    /// `from_utf8_lossy` 那条修复的回归护栏：按字节切完再整体解码，`--user-data-dir=C:\…\配置-profA`
    /// 必须原样回到 argv 里。
    #[tokio::test]
    async fn pid_is_chrome_for_matches_profile_and_rejects_wrong_profile() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().to_str().unwrap();
        let prof_a = crate::paths::join(&[root, "配置-profA"]);
        std::fs::create_dir_all(&prof_a).unwrap();
        let fake = FakeChrome::start(&prof_a).await;

        assert!(crate::runtime::pid_alive(fake.pid), "刚起的进程应判成存活");
        // 非 ASCII 路径必须逐字节回到 argv（不是被替换成 U+FFFD）。
        let args = deps::proc_::cmdline(u32::try_from(fake.pid).unwrap()).expect("读 cmdline");
        assert!(
            args.iter()
                .any(|a| a == &format!("--user-data-dir={prof_a}")),
            "非 ASCII profile 没原样解析出来: {args:?}"
        );
        assert!(
            pid_is_chrome_for(fake.pid, &prof_a),
            "镜像名含 chrom 且 profile 匹配时应通过"
        );
        let prof_b = crate::paths::join(&[root, "配置-profB"]);
        assert!(
            !pid_is_chrome_for(fake.pid, &prof_b),
            "profile 不匹配的 chrome 不该被判成这个窗口的"
        );
        assert!(
            !pid_is_chrome_for(i64::from(std::process::id()), ""),
            "非 chrome 进程（本测试二进制）不该通过 PIDIsChromeFor"
        );
    }

    /// Go TestAdoptExistingKeepsRecordAndPID：已有活实例 → 接管失败（port=0 没有 CDP）
    /// 也必须把记录原样留着、pid 不变。
    ///
    /// 删掉这条记录就是 P0-1（孤儿 chrome + 无记录）。Go 的 `fail()` 同样会把
    /// `injectionLost` 置 true 写回，所以这里连那个标志一起钉住。
    #[tokio::test]
    async fn adopt_existing_keeps_record_and_pid() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, d.path().join("chrome"));
        let profile = crate::paths::join(&[h, crate::DIR_PROFILES, "win_adopt"]);
        std::fs::create_dir_all(&profile).unwrap();
        let fake = FakeChrome::start(&profile).await;

        // 记录里的 pid 必须真活着，且 cmdline 是这个 profile 的 chrome。
        let mut r = rec("win_adopt", fake.pid);
        r.port = 0;
        r.user_data_dir = profile.clone();
        r.started_at = whorl_model::now_millis();
        crate::runtime::put_runtime(h, &r).unwrap();

        let w = whorl_model::Window {
            id: "win_adopt".to_string(),
            ..Default::default()
        };
        let err = match m.adopt_existing(&w).await {
            Ok(Some(_)) => panic!("port=0 不可能接管成功"),
            Ok(None) => panic!("有记录时不该返回 None —— 那会让调用方新建第二个内核"),
            Err(e) => e,
        };
        assert!(err.to_string().contains("接管失败"), "{err}");

        let got = crate::runtime::get_runtime(h, "win_adopt")
            .expect("接管失败后 runtime 记录被删了 —— 这正是 P0-1（孤儿 chrome + 无记录）");
        assert_eq!(got.pid, r.pid, "记录 pid 被改写: {} → {}", r.pid, got.pid);
        assert_eq!(got.user_data_dir, profile);
        assert!(
            got.injection_lost,
            "CDP 不可达走 fail()：记录应标 injectionLost（内核还活着、注入链已断）"
        );
        assert!(m.session("win_adopt").is_none(), "没接管成功就不该有会话");
    }

    /// 生产零 CDP 记录（port=0，injection_mode=extension）必须能认领。接管后 cdp 为 None，
    /// 扩展在主机制里继续生效；端口 0 不会触发 CDP 端口校验，也不会标 injectionLost。
    #[tokio::test]
    async fn adopt_existing_zero_cdp_extension_record_succeeds() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, d.path().join("chrome"));
        let profile = crate::paths::join(&[h, crate::DIR_PROFILES, "win_zero_adopt"]);
        std::fs::create_dir_all(&profile).unwrap();
        let fake = FakeChrome::start(&profile).await;

        let mut r = rec("win_zero_adopt", fake.pid);
        r.port = 0;
        r.user_data_dir = profile;
        r.started_at = whorl_model::now_millis();
        r.injection_mode = "extension".to_string();
        crate::runtime::put_runtime(h, &r).unwrap();

        let w = whorl_model::Window {
            id: "win_zero_adopt".to_string(),
            ..Default::default()
        };
        let s = m
            .adopt_existing(&w)
            .await
            .expect("zero-cdp adopt")
            .expect("must adopt existing");
        assert_eq!(s.port, 0);
        assert!(!s.ext_active);
        assert_eq!(s.inject_mode, InjectionMode::Native);
        assert!(s.cdp.is_none());
        let got = crate::runtime::get_runtime(h, "win_zero_adopt").expect("记录应保留");
        assert!(!got.injection_lost);
        assert_eq!(got.injection_mode, "native");
        assert!(m.session("win_zero_adopt").is_some());
    }

    #[tokio::test]
    async fn shutdown_closes_reattached_browser_and_removes_only_its_record() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let mgr = Manager::new(h, "no-such-kernel");
        let profile = mgr.profile_dir("attached");
        std::fs::create_dir_all(&profile).unwrap();
        let mut fake = FakeChrome::start(&profile).await;
        let mut r = rec("attached", fake.pid);
        r.port = 0;
        r.headless = true;
        r.user_data_dir = profile;
        r.injection_mode = "native".into();
        crate::runtime::put_runtime(h, &r).unwrap();
        let (attached, lost) = mgr.reattach_all().await;
        assert_eq!(attached, ["attached"]);
        assert!(lost.is_empty());
        // Unix 下并发回收子进程，避免僵尸状态影响探活。
        let (_, exited) = tokio::join!(
            mgr.close_all(),
            fake.guard.wait_timeout(Duration::from_secs(6))
        );
        assert!(exited);
        assert!(mgr.session("attached").is_none());
        assert!(crate::runtime::get_runtime(h, "attached").is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn close_all_closes_sessions_concurrently_without_orphans() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let mgr = Manager::new(h, "no-such-kernel");
        let n = 8usize;
        let delay_ms = 1_000u64;
        let mut fakes = Vec::with_capacity(n);
        let mut ids = Vec::with_capacity(n);
        for i in 0..n {
            let id = format!("close_all_conc_{i}");
            let profile = mgr.profile_dir(&id);
            std::fs::create_dir_all(&profile).unwrap();
            let (fake, port) = FakeChrome::start_with_slow_cdp(&profile, delay_ms).await;
            let mut r = rec(&id, fake.pid);
            r.port = i64::from(port);
            r.headless = true;
            r.user_data_dir = profile;
            r.injection_mode = "native".into();
            crate::runtime::put_runtime(h, &r).unwrap();
            let mut s = session_stub(&id, u32::try_from(fake.pid).unwrap());
            s.port = port;
            s.started_at = r.started_at;
            s.user_data_dir = r.user_data_dir.clone();
            mgr.inner.sessions.lock().unwrap().insert(id.clone(), s);
            fakes.push(fake);
            ids.push(id);
        }

        let started = Instant::now();
        // 并发回收子进程，避免 Unix 僵尸进程阻塞 pid_alive 探活。
        let wait_all = async {
            let mut set = tokio::task::JoinSet::new();
            for mut fake in fakes {
                set.spawn(async move { fake.guard.wait_timeout(Duration::from_secs(6)).await });
            }
            let mut all_exited = true;
            while let Some(res) = set.join_next().await {
                all_exited &= res.unwrap_or(false);
            }
            all_exited
        };
        let (_, all_exited) = tokio::join!(mgr.close_all(), wait_all);
        let elapsed = started.elapsed();

        assert!(all_exited, "所有假 chrome 子进程应已退出");
        assert!(mgr.list().is_empty(), "close_all 后不得残留内存会话");
        for id in &ids {
            assert!(
                crate::runtime::get_runtime(h, id).is_none(),
                "close_all 后不得残留运行记录 {id}"
            );
        }
        // 计入 Windows 上 HTTP 失败后的进程回收时间，仍要求总耗时低于串行 CDP 延迟的三分之一。
        assert!(
            elapsed < Duration::from_millis(delay_ms * n as u64 / 3),
            "Manager::close_all 应并发关闭 8 个慢会话，实际耗时 {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn late_wait_preserves_reopened_session() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        let s = session_stub("reopened", 42);
        let mut newer = rec("reopened", 42);
        newer.started_at = s.started_at + 1;
        crate::runtime::put_runtime(h, &newer).unwrap();
        s.done_tx.send_replace(true);
        m.wait(&s).await;
        assert_eq!(crate::runtime::get_runtime(h, "reopened"), Some(newer));
    }

    /// Go TestReattachRejectsPortMismatch：记录端口被别人（本测试进程）占着时必须拒绝接管。
    ///
    /// 误接管防护的主用例：旧实现会连上那个端口、把注入打到别人窗口上，日志还写"注入链恢复"。
    /// 校验类拒绝不走 `fail()`：磁盘记录不许被标 injectionLost。
    #[tokio::test]
    async fn reattach_rejects_port_mismatch() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        let prof = crate::paths::join(&[h, crate::DIR_PROFILES, "win_mismatch"]);
        std::fs::create_dir_all(&prof).unwrap();
        let fake = FakeChrome::start(&prof).await;

        // 端口由本测试进程监听（不是那个假 chrome）。
        let ln = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = i64::from(ln.local_addr().unwrap().port());

        let mut r = rec("win_mismatch", fake.pid);
        r.port = port;
        r.user_data_dir = prof;
        r.started_at = 1;
        crate::runtime::put_runtime(h, &r).unwrap();

        let err = m.reattach(r.clone()).await.unwrap_err();
        assert!(
            err.to_string().contains("监听"),
            "错误信息应指出端口归属不符，实际: {err}"
        );
        assert!(
            !matches!(err, LauncherError::InjectionLost { .. }),
            "端口张冠李戴是校验类拒绝，不是注入链已断: {err}"
        );
        assert!(
            !crate::runtime::get_runtime(h, "win_mismatch")
                .unwrap()
                .injection_lost,
            "校验类拒绝不该改写记录"
        );
        assert!(m.session("win_mismatch").is_none());
        assert!(m.close("win_mismatch").await.is_err());
        assert!(crate::runtime::pid_alive(fake.pid));
        ln.set_nonblocking(true).unwrap();
        assert_eq!(
            ln.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(crate::runtime::get_runtime(h, "win_mismatch"), Some(r));
    }

    /// Go TestReattachAllConcurrent：10 条不可达记录不能串行拖死（串行 = 10 × 3s = 30s）。
    ///
    /// 4 并发 + 单条 3s + 总预算 8s：只断言"远小于串行代价"，并且 10 条全部标 injectionLost
    /// （不能静默）。端口用 1（特权端口，必然不可达）→ 每条都要等满超时。
    #[tokio::test]
    async fn reattach_all_concurrent_unreachable_ports() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        let mut fakes = Vec::with_capacity(10);
        for i in 0..10u8 {
            let id = format!("win_{}", (b'a' + i) as char);
            let prof = crate::paths::join(&[h, crate::DIR_PROFILES, &id]);
            std::fs::create_dir_all(&prof).unwrap();
            let fake = FakeChrome::start(&prof).await;
            let mut r = rec(&id, fake.pid);
            r.port = 1;
            r.user_data_dir = prof;
            r.started_at = 1;
            crate::runtime::put_runtime(h, &r).unwrap();
            fakes.push(fake);
        }

        let start = Instant::now();
        let (ok, lost) = m.reattach_all().await;
        let elapsed = start.elapsed();

        assert!(ok.is_empty(), "不可达端口不该接管成功: {ok:?}");
        assert_eq!(lost.len(), 10, "10 条都应标 injectionLost: {lost:?}");
        // 串行是 30s；预算 8s + 调度余量，给 12s 的宽容上限。
        assert!(
            elapsed < Duration::from_secs(12),
            "ReattachAll 太慢（{elapsed:?}）：说明没并发或没总预算"
        );
        let left = crate::runtime::list_runtime(h);
        assert_eq!(left.len(), 10, "记录不该被清掉（内核还活着）");
        for r in &left {
            assert!(r.injection_lost, "记录 {} 没写 injectionLost", r.window_id);
        }
        drop(fakes);
    }

    /// Go TestReattachAllCleansFakePIDs：pid 1/2 的脏记录既不算成功也不算 lost，
    /// 必须当场清掉，且不许等超时。
    #[tokio::test]
    async fn reattach_all_cleans_fake_pids_without_waiting() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        let m = Manager::new(h, "no-such-kernel");
        for (id, pid, port) in [("zz_dead1", 1, 9301), ("zz_dead2", 2, 9302)] {
            let mut r = rec(id, pid);
            r.port = port;
            r.started_at = 1;
            crate::runtime::put_runtime(h, &r).unwrap();
        }

        let start = Instant::now();
        let (ok, lost) = m.reattach_all().await;
        assert!(
            ok.is_empty() && lost.is_empty(),
            "假 pid 记录既不该成功也不该算 lost（它们是脏数据，要清掉）: ok={ok:?} lost={lost:?}"
        );
        assert!(
            crate::runtime::list_runtime(h).is_empty(),
            "假 pid 记录没被清掉"
        );
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "清理死记录不该等超时: {:?}",
            start.elapsed()
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn open_startup_clean_offloads_off_current_thread_worker() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let d = tempfile::tempdir().unwrap();
        let h = d.path().to_str().unwrap();
        // 占位假内核文件（非可执行），确保 open() 走到 startup_clean 之后才在 spawn 阶段返回错误。
        let fake_kernel = d.path().join("fake-kernel-bin");
        std::fs::write(&fake_kernel, b"not-an-executable").unwrap();
        let m = Arc::new(Manager::new(h, fake_kernel.to_str().unwrap()));

        let w = Window {
            id: "win_startup_clean".into(),
            startup_cache_clean_switch: true,
            ..Window::default()
        };
        let cache_dir = crate::paths::join(&[h, crate::DIR_PROFILES, &w.id, "Default", "Cache"]);
        for sub in 0..8 {
            let sub_dir = std::path::Path::new(&cache_dir).join(format!("bucket_{sub}"));
            std::fs::create_dir_all(&sub_dir).unwrap();
            for i in 0..16 {
                std::fs::write(sub_dir.join(format!("entry_{i}.bin")), vec![0xCCu8; 4096]).unwrap();
            }
        }

        let heavy_done = Arc::new(AtomicBool::new(false));
        let heavy_done_flag = Arc::clone(&heavy_done);
        let m_heavy = Arc::clone(&m);
        let w_heavy = w.clone();
        let heavy = tokio::spawn(async move {
            let opts = OpenOptions {
                no_extension: true,
                headless: true,
                ..OpenOptions::default()
            };
            let _ = m_heavy.open(&w_heavy, None, opts).await;
            heavy_done_flag.store(true, Ordering::SeqCst);
        });

        let probe_done = Arc::clone(&heavy_done);
        let probe = tokio::spawn(async move { !probe_done.load(Ordering::SeqCst) });

        let (heavy_res, probe_res) = tokio::join!(heavy, probe);
        heavy_res.expect("open task");
        assert!(
            probe_res.expect("probe task"),
            "Manager::open 中的 startup_clean 在单线程 Tokio 运行时上应让出 worker 线程"
        );
        assert!(
            !std::path::Path::new(&cache_dir).exists(),
            "startup_clean 应已清理 Default/Cache 目录"
        );
    }
}
