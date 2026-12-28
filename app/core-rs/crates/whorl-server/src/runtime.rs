//! 运行时接线：把 `whorl-launcher` 的 Open / Close / Verify / PlanLaunch 接到 HTTP 层。
//!
//! 对应 Go `server` 里对 `s.cfg.Manager` 的全部调用点：
//! - `withRuntime` / `liveSession` / `injectionLost`（wire.go / server.go:1293）
//! - `handleOpen` / `handleClose` / `handleArgs` / `handleVerify` / `openAsync`
//! - `guardPort`（portguard.go）
//!
//! 分层：
//! - [`WindowRuntime`]：server 需要的运行时能力（trait，object-safe，boxed future）；
//! - [`LauncherRuntime`]：默认实现，持有 `whorl_launcher::Manager` 与 `Store`（扩展绑定钩子）；
//! - [`NoopRuntime`]：显式注入的"未接运行时"桩（测试 / 首轮回归用），open 一律报未接入。
//!
//! `risk.go` 的出口归属地比对由同 crate 的 `risk` 模块提供；这里只在 `with_runtime`
//! 里挂摘要、在 open 成功后取 warning。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde_json::{Map, Value, json};
use whorl_launcher::open::WindowExtensionHook;
use whorl_launcher::{
    LaunchOpts, LauncherError, Manager, OpenOptions, RecordOwnership, RuntimeRecord, Session,
};
use whorl_model::{Proxy, Window};
use whorl_store::Store;

use crate::app::App;

/// object-safe trait 用的 boxed future。
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// 内核进程 pid 是否存活（`pid <= 2` 一律不存活，Go `PIDAlive`）。
#[must_use]
pub fn pid_alive(pid: u32) -> bool {
    pid > 2 && whorl_proc::is_alive(pid)
}

/// 运行时错误（Go 侧是一组具名错误类型 + `IsInjectionUnavailable` / `IsPortOwnerMismatch`）。
#[derive(Debug, Clone)]
pub enum RuntimeError {
    /// 注入不可用（Go `*launcher.InjectionUnavailable`）：server 映射 500 `injection_unavailable` + status=idle。
    InjectionUnavailable(String),
    /// 端口监听者不是本环境的 pid（Go `*launcher.PortOwnerMismatch`）：409 `port_owner_mismatch`。
    PortOwnerMismatch {
        /// CDP 端口。
        port: i64,
        /// 期望 pid。
        expected: i64,
        /// 实际监听者。
        actual: i64,
    },
    /// 窗口未在运行（Go `WindowNotRunning` / 重复 close）。
    WindowNotRunning(String),
    /// 其余失败（文案取底层错误 Display）。
    Failed(String),
}

impl RuntimeError {
    /// 是否属于"注入不可用"。
    #[must_use]
    pub fn is_injection_unavailable(&self) -> bool {
        matches!(self, Self::InjectionUnavailable(_))
    }

    /// 是否属于"端口归属不符"。
    #[must_use]
    pub fn is_port_owner_mismatch(&self) -> bool {
        matches!(self, Self::PortOwnerMismatch { .. })
    }

    /// 错误文案（进 `error.message`）。
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::InjectionUnavailable(m) | Self::WindowNotRunning(m) | Self::Failed(m) => {
                m.clone()
            }
            Self::PortOwnerMismatch {
                port,
                expected,
                actual,
            } => port_owner_mismatch_message(*port, *expected, *actual),
        }
    }
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for RuntimeError {}

/// Go `PortOwnerMismatch.Error()` 的逐字文案。
#[must_use]
pub fn port_owner_mismatch_message(port: i64, expected: i64, actual: i64) -> String {
    format!(
        "port_owner_mismatch: 端口 {port} 的监听者是 pid {actual}，不是本环境记录的 pid {expected}（拒绝读回/写页面，避免跨环境串台）"
    )
}

impl From<LauncherError> for RuntimeError {
    fn from(e: LauncherError) -> Self {
        match e {
            LauncherError::InjectionUnavailable(m) => Self::InjectionUnavailable(m),
            LauncherError::PortOwnerMismatch {
                port,
                expected,
                actual,
            } => Self::PortOwnerMismatch {
                port,
                expected,
                actual,
            },
            LauncherError::WindowNotRunning(id) => {
                Self::WindowNotRunning(format!("窗口 {id} 未在运行"))
            }
            other => Self::Failed(other.to_string()),
        }
    }
}

/// 运行中实例的快照（Go `*launcher.Session` 的公开字段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionView {
    /// 窗口 id。
    pub window_id: String,
    /// 内核 pid。
    pub pid: u32,
    /// CDP 端口。
    pub port: u16,
    /// 内核版本（`Browser`）。
    pub version: String,
    /// `User-Agent`。
    pub browser: String,
    /// profile 目录。
    pub user_data_dir: String,
    /// 内核日志路径。
    pub log_path: String,
    /// 内核 argv。
    pub args: Vec<String>,
    /// 启动时刻（unix 毫秒）。
    pub started_at: i64,
    /// 是否无头。
    pub headless: bool,
    /// 启动自检结论：extension / fallback / none（Go `string(sess.InjectMode())`）。
    pub injection_mode: String,
}

impl From<&Session> for SessionView {
    fn from(s: &Session) -> Self {
        Self {
            window_id: s.window_id.clone(),
            pid: s.pid,
            port: s.port,
            version: s.version.clone(),
            browser: s.browser.clone(),
            user_data_dir: s.user_data_dir.clone(),
            log_path: s.log_path.clone(),
            args: s.args.clone(),
            started_at: s.started_at,
            headless: s.headless,
            injection_mode: s.inject_mode().as_str().to_string(),
        }
    }
}

/// runtime 记录所有权（Go `RecordOwnership`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RuntimeOwnership {
    /// 记录是否本会话所写。
    pub owned: bool,
    /// 本会话启动时的 pid。
    pub pid: u32,
}

impl From<RecordOwnership> for RuntimeOwnership {
    fn from(o: RecordOwnership) -> Self {
        Self {
            owned: o.owned,
            pid: o.pid,
        }
    }
}

/// 一次 open 的输入（Go `handleOpen` 传给 `Manager.Open` 的选项）。
#[derive(Debug, Clone)]
pub struct OpenRequest {
    /// 窗口记录。
    pub window: Window,
    /// 绑定的代理（未绑定 / 查不到为 None）。
    pub proxy: Option<Proxy>,
    /// 是否无头（`resolve_open_mode` 的结论）。
    pub headless: bool,
    /// 有头时的 display（无头时为空）。
    pub display: String,
    /// `settings.startPort` 原始值（越界由 `port_range_for` 兜回 9300）。
    pub start_port: i64,
    /// 网络链路结论（`netroute.Resolution.kernel_route()`）。
    pub route: Option<whorl_kernel::Route>,
    /// 显式打开 CDP 调试端口（验收/排障/RPA）。生产默认 false（零 CDP）。
    pub debug_cdp: bool,
    /// 按需启用增强型零 CDP 控制面扩展（Cookie 读写等）。默认 false。
    pub enable_control: bool,
    /// 跳过启动时的 profile 清理（临时 Cookie 会话用）。默认 false。
    pub suppress_cleanup: bool,
    /// 有头窗口启动后不抢桌面焦点。默认 false。
    pub no_activate: bool,
    /// 显式允许 `--enable-unsafe-swiftshader`（无 GPU 服务器软渲染）。默认 false。
    pub swiftshader: bool,
}

/// verify 的"先认领、再新建"输入（Go `AdoptOrOpen`）。
#[derive(Debug, Clone)]
pub struct AdoptRequest {
    /// 窗口记录。
    pub window: Window,
    /// 绑定的代理。
    pub proxy: Option<Proxy>,
    /// 是否无头（verify 恒 true）。
    pub headless: bool,
    /// `settings.startPort` 原始值。
    pub start_port: i64,
    /// 网络链路结论。
    pub route: Option<whorl_kernel::Route>,
    /// 显式打开 CDP 调试端口。生产默认 false（零 CDP）。
    pub debug_cdp: bool,
}

/// `/args` 规划输入（Go `LaunchRequest`）。
#[derive(Debug, Clone)]
pub struct PlanRequest {
    /// 窗口记录。
    pub window: Window,
    /// 绑定的代理。
    pub proxy: Option<Proxy>,
    /// `--remote-debugging-port`（0 = 不输出）。
    pub port: i64,
    /// 是否 `--headless=new`。
    pub headless: bool,
    /// 有头时的 display。
    pub display: String,
    /// 网络链路结论。
    pub route: Option<whorl_kernel::Route>,
    /// 显式打开 CDP 调试端口（/args?debug=1 或服务 DebugCDP）。生产默认零 CDP。
    pub debug_cdp: bool,
    /// 显式允许 `--enable-unsafe-swiftshader`（无 GPU 服务器软渲染）。默认 false。
    pub swiftshader: bool,
}

/// `kernel.Route` 在 `kernel.Opts` 里的 Go JSON 形态（字段无 tag → 原名大写）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRoute {
    /// direct | system | relay。
    pub mode: String,
    /// `--proxy-server` 值。
    pub proxy_server: String,
    /// 结论来源。
    pub source: String,
    /// 是否 `--no-proxy-server`。
    pub no_proxy: bool,
}

/// `kernel.Opts` 的 Go JSON 形态（`LaunchPlan.Opts` 的字段，无 json tag → Go 字段名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanOpts {
    /// `--user-data-dir`。
    pub user_data_dir: String,
    /// `--remote-debugging-port`。
    pub port: i64,
    /// 是否无头。
    pub headless: bool,
    /// headful display。
    pub display: String,
    /// 宿主平台（空 = 编译目标）。
    pub host_platform: String,
    /// fontconfig 配置路径。
    pub font_config_file: String,
    /// 临时 MV3 注入扩展目录。
    pub extension_dir: String,
    /// 用户扩展目录。
    pub user_extension_dirs: Vec<String>,
    /// 追加参数（Go nil slice → null）。
    pub extra_args: Option<Vec<String>>,
    /// 网络链路结论（Go nil 指针 → null）。
    pub route: Option<PlanRoute>,
}

impl PlanOpts {
    fn to_go_json(&self) -> Value {
        let route = match &self.route {
            Some(r) => json!({
                "Mode": r.mode,
                "ProxyServer": r.proxy_server,
                "Source": r.source,
                "NoProxy": r.no_proxy,
            }),
            None => Value::Null,
        };
        let extra = match &self.extra_args {
            Some(v) => json!(v),
            None => Value::Null,
        };
        json!({
            "UserDataDir": self.user_data_dir,
            "Port": self.port,
            "Headless": self.headless,
            "Display": self.display,
            "HostPlatform": self.host_platform,
            "FontConfigFile": self.font_config_file,
            "ExtensionDir": self.extension_dir,
            "UserExtensionDirs": self.user_extension_dirs,
            "ExtraArgs": extra,
            "Route": route,
        })
    }
}

/// `LaunchPlan` 的 server 视图（Go `launcher.LaunchPlan`：Args/Env/Opts/Profile/ExtDir/Script）。
#[derive(Debug, Clone)]
pub struct PlanView {
    /// 内核 argv。
    pub args: Vec<String>,
    /// 内核环境变量（`K=V`）。
    pub env: Vec<String>,
    /// 构造这套参数用的 Opts。
    pub opts: PlanOpts,
    /// profile 目录。
    pub profile: String,
    /// 实际采用的注入扩展目录。
    pub ext_dir: String,
}

impl PlanView {
    /// Go `json.Marshal(LaunchPlan)` 的字段名形态（兼容 `compat` / `coreNoProxy` 栏）。
    #[must_use]
    pub fn to_go_json(&self) -> Value {
        json!({
            "Args": self.args,
            "Env": self.env,
            "Opts": self.opts.to_go_json(),
            "Profile": self.profile,
            "ExtDir": self.ext_dir,
        })
    }
}

/// `adopt_or_open` 的成功形态：(会话, 记录所有权, 可选 warning)。
pub type AdoptOk = (SessionView, RuntimeOwnership, Option<String>);

/// server 需要的运行时能力（Go `*launcher.Manager` + 包级函数的 server 侧投影）。
///
/// 同步方法只在内存上取快照；会碰进程 / 网络的都是返回 boxed future 的异步方法。
pub trait WindowRuntime: Send + Sync {
    /// 热更新运行时使用的内核路径（默认空实现，便于测试替身无需关心）。
    fn set_kernel_path(&self, _path: &str) {}

    /// 实现名（"launcher" / "noop" / 测试替身）。
    fn name(&self) -> &'static str;

    /// 注册窗口内用户添加或移除扩展的事件钩子。
    fn add_extension_event_hook(&self, _f: WindowExtensionHook) {}

    /// 向本进程管理的窗口请求卸载扩展。
    fn request_extension_uninstall(&self, _window_id: &str, _ids: &[String]) {}

    /// 取本进程为该窗口持有的浏览器级 CDP（管道或调试 WebSocket；非本进程启动为 None）。
    fn store_cdp(&self, _window_id: &str) -> Option<whorl_launcher::store_guard::StoreCdp> {
        None
    }

    /// 本进程内存里的实例快照（Go `Manager.Session(id)`；不验活）。
    fn session(&self, window_id: &str) -> Option<SessionView>;

    /// 本进程内存里的全部实例（Go `Manager.List()`，按 startedAt 升序）。
    fn list(&self) -> Vec<SessionView>;

    /// 启动内核并完成注入（Go `Manager.Open`）。
    fn open<'a>(&'a self, req: OpenRequest) -> BoxFuture<'a, Result<SessionView, RuntimeError>>;

    /// 先认领已有实例、认领不到再新建（Go `Manager.AdoptOrOpen`）。
    fn adopt_or_open<'a>(
        &'a self,
        req: AdoptRequest,
    ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>>;

    /// 关掉一个实例并清运行态（Go `Manager.Close`）；未运行 → `WindowNotRunning`。
    fn close<'a>(&'a self, window_id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>>;

    /// 只关自己的临时实例（Go `Manager.CloseOwned`）。
    fn close_owned<'a>(
        &'a self,
        window_id: &'a str,
        own: RuntimeOwnership,
    ) -> BoxFuture<'a, Result<(), RuntimeError>>;

    /// 本进程为该窗口起过、但所有权还没交到调用方手里的内核（verify 90s 超时兜底）。
    ///
    /// `open` / `adopt_or_open` 的 future 被调用方丢弃（超时）时返回值拿不到，调用方
    /// 因此不知道自己起过一台内核。实现方要让"是我这次起的"保持可查询，查到后由调用方
    /// 走 [`WindowRuntime::close_owned`] 收尾；**仍在飞**的启动必须返回 `None`
    /// （不归调用方管）。默认实现 = 没有可查询的登记。
    fn pending_ownership(&self, _window_id: &str) -> Option<RuntimeOwnership> {
        None
    }

    /// 读回运行中实例的指纹实际值（Go `launcher.VerifySession`）。
    fn verify_session<'a>(
        &'a self,
        window_id: &'a str,
    ) -> BoxFuture<'a, Result<whorl_launcher::Actual, RuntimeError>>;

    /// 规划启动参数（Go `Manager.PlanLaunch`）；与真启动共用同一条构造路径。
    fn plan_launch(&self, req: PlanRequest) -> Result<PlanView, RuntimeError>;

    /// Wait until the session's zero-CDP WS control channel is ready.
    fn wait_control_ready<'a>(
        &'a self,
        _window_id: &'a str,
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("control_unavailable".into())) })
    }

    /// Read plaintext cookies via the session's zero-CDP WS control channel.
    fn cookies_get<'a>(
        &'a self,
        _window_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<whorl_extctl::CookieItem>, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("control_unavailable".into())) })
    }

    /// Write one plaintext cookie via the session's zero-CDP WS control channel.
    fn cookies_set<'a>(
        &'a self,
        _window_id: &'a str,
        _cookie: whorl_extctl::CookieItem,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("control_unavailable".into())) })
    }
}

// ---- LauncherRuntime ----

/// 默认实现：直接包 `whorl_launcher::Manager`。
///
/// `Store` 的副本用于两件事：
/// 1. `Manager::set_bound_extensions` 的钩子（Go `wireExtensions`：扩展市场里启用且绑定到该环境的扩展目录）；
/// 2. `/args` 的 `plan_launch` 需要同一个钩子（`LaunchOpts::bound_extensions`）。
pub struct LauncherRuntime {
    manager: Manager,
    store: Store,
}

/// Go `wireExtensions` 的钩子体：该窗口绑定的、启用的、带可读 `manifest.json` 的扩展目录。
fn bound_extension_dirs(home: &Path, store: &Store, window_id: &str) -> Vec<String> {
    let Some(win) = store.get_window(window_id) else {
        return Vec::new();
    };
    let profile_ext_root = whorl_launcher::launchargs::profile_dir(home, window_id)
        .join("Default")
        .join("Extensions");
    let bound: HashSet<&str> = win.plugin_id.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for e in store.list_extensions() {
        if !e.enabled || e.path.is_empty() {
            continue;
        }
        if !win.plugin_all && !bound.contains(e.id.as_str()) && !bound.contains(e.path.as_str()) {
            continue;
        }
        // 用户在窗口内商店安装并自动入库的扩展已落在该 profile 的 Default/Extensions/<crx_id>，
        // Chromium 会自己加载；再用 --load-extension 加载一份相同 ID 的目录会造成同 ID 重复挂载。
        let crx_id = if e.crx_id.is_empty() {
            e.id.as_str()
        } else {
            e.crx_id.as_str()
        };
        if !crx_id.is_empty() && profile_ext_root.join(crx_id).is_dir() {
            continue;
        }
        let manifest = Path::new(&e.path).join("manifest.json");
        match std::fs::metadata(&manifest) {
            Ok(st) if !st.is_dir() => out.push(e.path.clone()),
            _ => tracing::info!(
                target: "ext",
                "[ext] 跳过 {}（{} 下没有 manifest.json）",
                e.id,
                e.path
            ),
        }
    }
    out
}

struct WindowBindListener {
    store: Store,
    window_id: String,
}
impl whorl_launcher::store_guard::StoreInstallListener for WindowBindListener {
    fn on_store_installed(&self, _window_id: &str, _store_id: &str, ext: &whorl_model::Extension) {
        whorl_launcher::store_guard::bind_extension_to_window(&self.store, &self.window_id, ext);
    }
}

fn spawn_store_hook_on_manager(manager: &Manager, store: Store) {
    let store_p = store.clone();
    manager.add_pipe_cdp_hook(Arc::new(move |window_id: &str, pc: &whorl_cdp::PipeCdp| {
        whorl_launcher::store_guard::spawn_crx_interceptor(
            pc.clone(),
            store_p.clone(),
            window_id.to_string(),
            Arc::new(WindowBindListener {
                store: store_p.clone(),
                window_id: window_id.to_string(),
            }),
        );
    }));
}

fn spawn_crx_for_ws_session(s: &whorl_launcher::Session, store: &Store) {
    let Some(cdp) = s.cdp() else { return };
    whorl_launcher::store_guard::spawn_crx_interceptor(
        cdp,
        store.clone(),
        s.window_id.clone(),
        Arc::new(WindowBindListener {
            store: store.clone(),
            window_id: s.window_id.clone(),
        }),
    );
}

impl LauncherRuntime {
    /// 以数据目录 + 内核路径构造（`kernel_path` 空串 → `resolve_kernel`）。
    #[must_use]
    pub fn new(home: &Path, kernel_path: &str, store: Store) -> Self {
        let manager = Manager::new(home, kernel_path);
        let sc = store.clone();
        let home_for_bound = Path::new(manager.home()).to_path_buf();
        manager.set_bound_extensions(Arc::new(move |id: &str| {
            bound_extension_dirs(&home_for_bound, &sc, id)
        }));
        let home_before = Path::new(manager.home()).to_path_buf();
        let store_before = store.clone();
        manager.add_before_spawn_hook(Arc::new(move |window_id: &str, profile_dir: &str| {
            crate::extdata::sync_for_window(
                &home_before,
                &store_before,
                window_id,
                Path::new(profile_dir),
                false,
            );
        }));
        let home_after = Path::new(manager.home()).to_path_buf();
        let store_after = store.clone();
        manager.add_after_exit_hook(Arc::new(move |profile_dir: &str| {
            let path = Path::new(profile_dir);
            let owners: Vec<String> = store_after
                .list_windows()
                .into_iter()
                .filter(|w| {
                    whorl_launcher::launchargs::profile_dir(&home_after, &w.id).as_path() == path
                })
                .map(|w| w.id)
                .collect();
            for wid in owners {
                crate::extdata::sync_for_window(&home_after, &store_after, &wid, path, true);
            }
        }));
        spawn_store_hook_on_manager(&manager, store.clone());
        Self { manager, store }
    }

    /// 底层 Manager（诊断用）。
    #[must_use]
    pub fn manager(&self) -> &Manager {
        &self.manager
    }

    fn open_options(&self, headless: bool, display: &str, start_port: i64) -> OpenOptions {
        let (ps, pe) = whorl_launcher::open::port_range_for(start_port);
        OpenOptions::default()
            .with_headless(headless)
            .with_display(display)
            .with_port_range(ps, pe)
    }
}

impl WindowRuntime for LauncherRuntime {
    fn add_extension_event_hook(&self, f: WindowExtensionHook) {
        self.manager.add_extension_event_hook(f);
    }

    fn request_extension_uninstall(&self, window_id: &str, ids: &[String]) {
        if let Some(ctl) = self.manager.session_ext_ctl(window_id) {
            ctl.request_uninstall(ids);
        }
    }

    fn set_kernel_path(&self, path: &str) {
        self.manager.set_kernel_path(path);
    }

    fn store_cdp(&self, window_id: &str) -> Option<whorl_launcher::store_guard::StoreCdp> {
        self.manager.session(window_id).and_then(|s| {
            if let Some(pc) = s.pipe_cdp() {
                Some(whorl_launcher::store_guard::StoreCdp::Pipe(pc))
            } else {
                s.cdp().map(whorl_launcher::store_guard::StoreCdp::Ws)
            }
        })
    }

    fn name(&self) -> &'static str {
        "launcher"
    }

    fn session(&self, window_id: &str) -> Option<SessionView> {
        self.manager
            .session(window_id)
            .map(|s| SessionView::from(&s))
    }

    fn list(&self) -> Vec<SessionView> {
        self.manager.list().iter().map(SessionView::from).collect()
    }

    fn open<'a>(&'a self, req: OpenRequest) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
        Box::pin(async move {
            let mut opts = self
                .open_options(req.headless, &req.display, req.start_port)
                .with_debug_cdp(req.debug_cdp)
                .with_control(req.enable_control)
                .with_suppress_cleanup(req.suppress_cleanup)
                .with_no_activate(req.no_activate)
                .with_swiftshader(req.swiftshader);
            opts.route = req.route.clone();
            let s = self
                .manager
                .open(&req.window, req.proxy.as_ref(), opts)
                .await?;
            spawn_crx_for_ws_session(&s, &self.store);
            Ok(SessionView::from(&s))
        })
    }

    fn adopt_or_open<'a>(
        &'a self,
        req: AdoptRequest,
    ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
        Box::pin(async move {
            let opts = self
                .open_options(req.headless, "", req.start_port)
                .with_debug_cdp(req.debug_cdp);
            // route 在 OpenOptions 里留可变字段（builder 未覆盖它）。
            let mut opts = opts;
            opts.route = req.route.clone();
            let (s, own, warn) = self
                .manager
                .adopt_or_open(&req.window, req.proxy.as_ref(), opts)
                .await?;
            spawn_crx_for_ws_session(&s, &self.store);
            Ok((SessionView::from(&s), RuntimeOwnership::from(own), warn))
        })
    }

    fn close<'a>(&'a self, window_id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            self.manager
                .close(window_id)
                .await
                .map_err(RuntimeError::from)
        })
    }

    fn close_owned<'a>(
        &'a self,
        window_id: &'a str,
        own: RuntimeOwnership,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            self.manager
                .close_owned(
                    window_id,
                    RecordOwnership {
                        owned: own.owned,
                        pid: own.pid,
                    },
                )
                .await
                .map_err(RuntimeError::from)
        })
    }

    fn pending_ownership(&self, window_id: &str) -> Option<RuntimeOwnership> {
        let own = self.manager.pending_ownership(window_id)?;
        // 登记的 pid 已经没了（future 被丢弃时 ChildGuard 的 Drop 已经杀过一遍）：
        // 不必再 close_owned，也免得刷一条误导性的 warn。
        if !own.owned || !pid_alive(own.pid) {
            return None;
        }
        Some(RuntimeOwnership::from(own))
    }

    fn verify_session<'a>(
        &'a self,
        window_id: &'a str,
    ) -> BoxFuture<'a, Result<whorl_launcher::Actual, RuntimeError>> {
        Box::pin(async move {
            let sess = self
                .manager
                .session(window_id)
                .filter(Session::pid_alive)
                .ok_or_else(|| {
                    RuntimeError::WindowNotRunning(format!("窗口 {window_id} 未在运行"))
                })?;
            whorl_launcher::verify_session(&sess)
                .await
                .map_err(RuntimeError::from)
        })
    }

    fn plan_launch(&self, req: PlanRequest) -> Result<PlanView, RuntimeError> {
        let sc = self.store.clone();
        let home_b = Path::new(self.manager.home()).to_path_buf();
        let hook = move |id: &str| bound_extension_dirs(&home_b, &sc, id);
        let opts = LaunchOpts {
            proxy: req.proxy.as_ref(),
            port: req.port,
            headless: req.headless,
            display: req.display.clone(),
            extra_args: Vec::new(),
            no_extension: false,
            ext_dir: None,
            route: req.route.clone(),
            font_shield: String::new(),
            bound_extensions: Some(&hook),
            bin: Some(self.manager.kernel_path()),
            debug_cdp: req.debug_cdp,
            swiftshader: req.swiftshader,
            host_cpu_cores: whorl_proc::host_cpu_cores(),
            host_memory_bytes: whorl_proc::host_memory_bytes(),
            ..LaunchOpts::default()
        };
        let plan = whorl_launcher::plan_launch(Path::new(self.manager.home()), &req.window, &opts)
            .map_err(RuntimeError::from)?;
        let route = plan_route_of(req.route.as_ref());
        Ok(PlanView {
            args: plan.args,
            env: plan.env,
            opts: PlanOpts {
                user_data_dir: plan.user_data_dir.to_string_lossy().into_owned(),
                port: req.port,
                headless: req.headless,
                display: req.display.clone(),
                host_platform: String::new(),
                font_config_file: String::new(),
                extension_dir: plan.ext_dir.to_string_lossy().into_owned(),
                user_extension_dirs: plan
                    .user_extension_dirs
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
                extra_args: None,
                route,
            },
            profile: plan.profile_dir.to_string_lossy().into_owned(),
            ext_dir: plan.ext_dir.to_string_lossy().into_owned(),
        })
    }

    fn wait_control_ready<'a>(
        &'a self,
        window_id: &'a str,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let s = self.manager.session(window_id).ok_or_else(|| {
                RuntimeError::WindowNotRunning(format!("窗口 {window_id} 未在运行"))
            })?;
            let ctl = s
                .ext_ctl()
                .ok_or_else(|| RuntimeError::Failed("control_unavailable".into()))?;
            ctl.wait_control_ready(timeout)
                .await
                .map_err(|e| RuntimeError::Failed(e.to_string()))
        })
    }

    fn cookies_get<'a>(
        &'a self,
        window_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<whorl_extctl::CookieItem>, RuntimeError>> {
        Box::pin(async move {
            let s = self.manager.session(window_id).ok_or_else(|| {
                RuntimeError::WindowNotRunning(format!("窗口 {window_id} 未在运行"))
            })?;
            let ctl = s
                .ext_ctl()
                .ok_or_else(|| RuntimeError::Failed("control_unavailable".into()))?;
            ctl.cookies_get(None)
                .await
                .map_err(|e| RuntimeError::Failed(e.to_string()))
        })
    }

    fn cookies_set<'a>(
        &'a self,
        window_id: &'a str,
        cookie: whorl_extctl::CookieItem,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let s = self.manager.session(window_id).ok_or_else(|| {
                RuntimeError::WindowNotRunning(format!("窗口 {window_id} 未在运行"))
            })?;
            let ctl = s
                .ext_ctl()
                .ok_or_else(|| RuntimeError::Failed("control_unavailable".into()))?;
            ctl.cookies_set(cookie)
                .await
                .map_err(|e| RuntimeError::Failed(e.to_string()))
        })
    }
}

fn plan_route_of(r: Option<&whorl_kernel::Route>) -> Option<PlanRoute> {
    r.map(|r| PlanRoute {
        mode: r.mode.clone(),
        proxy_server: r.proxy_server.clone(),
        source: r.source.clone(),
        no_proxy: r.no_proxy,
    })
}

// ---- NoopRuntime ----

/// 未接运行时的桩：没有任何实例，open / verify / plan 一律报"未接入"。
///
/// 只在显式 `cfg.runtime = Some(Arc::new(NoopRuntime))` 时使用（测试首轮行为 / 回归）。
pub struct NoopRuntime;

const NOOP_MSG: &str = "运行时未接入（NoopRuntime）";

impl WindowRuntime for NoopRuntime {
    fn name(&self) -> &'static str {
        "noop"
    }

    fn session(&self, _window_id: &str) -> Option<SessionView> {
        None
    }

    fn list(&self) -> Vec<SessionView> {
        Vec::new()
    }

    fn open<'a>(&'a self, _req: OpenRequest) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed(NOOP_MSG.to_string())) })
    }

    fn adopt_or_open<'a>(
        &'a self,
        _req: AdoptRequest,
    ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed(NOOP_MSG.to_string())) })
    }

    fn close<'a>(&'a self, window_id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            Err(RuntimeError::WindowNotRunning(format!(
                "窗口 {window_id} 未在运行（{NOOP_MSG}）"
            )))
        })
    }

    fn close_owned<'a>(
        &'a self,
        window_id: &'a str,
        _own: RuntimeOwnership,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            Err(RuntimeError::WindowNotRunning(format!(
                "窗口 {window_id} 未在运行（{NOOP_MSG}）"
            )))
        })
    }

    fn pending_ownership(&self, _window_id: &str) -> Option<RuntimeOwnership> {
        None
    }

    fn verify_session<'a>(
        &'a self,
        _window_id: &'a str,
    ) -> BoxFuture<'a, Result<whorl_launcher::Actual, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed(NOOP_MSG.to_string())) })
    }

    fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
        Err(RuntimeError::Failed(format!(
            "{NOOP_MSG}，无法计算启动参数"
        )))
    }
}

// ---- Go server 的运行时判定（withRuntime / liveSession / guardPort） ----

fn home_string(app: &App) -> String {
    app.home().to_string_lossy().into_owned()
}

/// Go `s.withRuntime(v)`：补运行态（risk 摘要 / 端口 / 是否真活着 / 注入链 / 生效窗口尺寸）。
///
/// 口径：
/// - 内存 Session 的 pid 存活 → running，端口取 Session；
/// - 否则读 `runtime.json`：记录 pid 存活 → running，端口取记录（CLI `--detach` / 重启接管前）；
/// - 记录说 running/starting 但进程不在 → 回退 idle；
/// - 只有 running 才报 `port` / `injectionLost` / `injectionMode`（后两者按 Go omitempty）。
#[must_use]
pub fn with_runtime(app: &App, mut v: Map<String, Value>, w: &Window) -> Map<String, Value> {
    if let Some(risk) = crate::risk::risk_summary(app, &w.id) {
        v.insert("risk".into(), risk);
    }
    let mem = app.runtime().session(&w.id);
    let rec = whorl_launcher::record_of(&home_string(app), &w.id);
    let lost = app.injection_lost(&w.id);
    project_runtime(&mut v, w, mem.as_ref(), rec.as_ref(), lost);
    v
}

/// 列表请求专用的运行态索引：整次请求只做一次内存会话快照、一次 `runtime.json`
/// 批量读取、一次内存 `injectionLost` 集合读取与一次 `risk-events` 汇总，
/// 随后 200 个窗口各自查表，杜绝逐窗口 `record_of` / `injection_lost` 造成的
/// 200 次文件锁 + 200 次读盘（每次 `injection_lost` 内部还会再触发一次 `record_of`）。
pub struct ListRuntimeIndex {
    sessions: HashMap<String, SessionView>,
    records: HashMap<String, RuntimeRecord>,
    inject_lost: HashSet<String>,
    risks: HashMap<String, Value>,
}

impl ListRuntimeIndex {
    #[must_use]
    pub fn new(app: &App) -> Self {
        let mut sessions = HashMap::new();
        for s in app.runtime().list() {
            sessions.entry(s.window_id.clone()).or_insert(s);
        }
        let mut records = HashMap::new();
        for r in whorl_launcher::runtime::list_runtime(&home_string(app)) {
            records.insert(r.window_id.clone(), r);
        }
        let mut inject_lost = app.in_memory_injection_lost_ids();
        for (id, r) in &records {
            if r.injection_lost {
                inject_lost.insert(id.clone());
            }
        }
        Self {
            sessions,
            records,
            inject_lost,
            risks: crate::risk::risk_summaries(app),
        }
    }

    /// 给单个窗口的 wire 对象补运行态，字段与 [`with_runtime`] 完全一致。
    pub fn apply(&self, mut v: Map<String, Value>, w: &Window) -> Map<String, Value> {
        if let Some(risk) = self.risks.get(&w.id) {
            v.insert("risk".into(), risk.clone());
        }
        project_runtime(
            &mut v,
            w,
            self.sessions.get(&w.id),
            self.records.get(&w.id),
            self.inject_lost.contains(&w.id),
        );
        v
    }
}

fn project_runtime(
    v: &mut Map<String, Value>,
    w: &Window,
    mem: Option<&SessionView>,
    rec: Option<&RuntimeRecord>,
    injection_lost: bool,
) {
    let mut running = false;
    let mut port: i64 = 0;
    if let Some(s) = mem
        && pid_alive(s.pid)
    {
        port = i64::from(s.port);
        running = true;
    }
    if !running
        && let Some(r) = rec
        && whorl_launcher::runtime::pid_alive(r.pid)
    {
        port = r.port;
        running = true;
    }
    let cur_status = v
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let status = if running {
        whorl_model::status::RUNNING.to_string()
    } else if cur_status.is_empty()
        || cur_status == whorl_model::status::RUNNING
        || cur_status == whorl_model::status::STARTING
    {
        whorl_model::status::IDLE.to_string()
    } else {
        cur_status
    };
    v.insert("status".into(), json!(status));
    v.insert("running".into(), json!(running));
    if running {
        v.insert("port".into(), json!(port));
        if injection_lost {
            v.insert("injectionLost".into(), json!(true));
        }
        let mode = match mem {
            Some(s) => s.injection_mode.clone(),
            None => rec.map(|r| r.injection_mode.clone()).unwrap_or_default(),
        };
        if !mode.is_empty() {
            v.insert("injectionMode".into(), json!(mode));
        }
    }
    // 屏幕几何只取决于 `(os_type, seed)`，而 `from_window` 每次会完整派生整套指纹
    // （字体/语音/GPU/重采样校验）。按 `(os_type, seed)` 缓存屏幕三元组，再交给同一个
    // `model_ext::window_size`，输出（含缩放日志分支）与逐次 `from_window` 完全一致。
    let fp = screen_fingerprint(w);
    let (ew, eh) = crate::model_ext::window_size(w, &fp);
    v.insert("effectiveWindowWidth".into(), json!(ew));
    v.insert("effectiveWindowHeight".into(), json!(eh));
}

fn screen_fingerprint(w: &Window) -> whorl_fpgen::Fingerprint {
    use std::cell::RefCell;
    // 槽位 0 = windows（含未知 os 回落）/ 1 = macos / 2 = linux，与 `from_window` 的 OS 归一一致。
    type ScreenDims = (i64, i64, i64);
    type ScreenCache = HashMap<i64, [ScreenDims; 3]>;
    thread_local! {
        static SCREENS: RefCell<ScreenCache> = RefCell::new(HashMap::new());
    }
    let slot = match w.os_type.as_str() {
        "macos" => 1,
        "linux" => 2,
        _ => 0,
    };
    let dims = SCREENS.with(|c| c.borrow().get(&w.seed).map(|row| row[slot]));
    let (sw, sh, ah) = match dims {
        Some(d) => d,
        None => {
            let full = whorl_fpgen::from_window(w);
            let d = (full.screen_width, full.screen_height, full.avail_height);
            SCREENS.with(|c| {
                let mut g = c.borrow_mut();
                if g.len() >= 4096 {
                    g.clear();
                }
                g.entry(w.seed).or_insert([d; 3])[slot] = d;
            });
            d
        }
    };
    whorl_fpgen::Fingerprint {
        screen_width: sw,
        screen_height: sh,
        avail_width: sw,
        avail_height: ah,
        ..whorl_fpgen::Fingerprint::default()
    }
}

/// Go `s.liveSession(id)`：唯一"真的在跑吗"口径。
///
/// 内存里挂着但 pid 已死的记录就地回收：`Close`（清内存 map + runtime.json；Close 内部对死 pid
/// 不会误杀）+ store 的 status 打回 idle。返回 `None`。
pub async fn live_session(app: &App, id: &str) -> Option<SessionView> {
    let sess = app.runtime().session(id)?;
    if pid_alive(sess.pid) {
        return Some(sess);
    }
    if let Err(e) = app.runtime().close(id).await {
        tracing::warn!(
            "[whorl] 回收死会话 {id} (pid {}) 时 Close 返回: {e}",
            sess.pid
        );
    }
    let _ = app
        .store
        .patch_window(id, |w| w.status = whorl_model::status::IDLE.to_string());
    tracing::info!(
        "[whorl] 窗口 {id} 的运行记录已死（pid {} 不存在），已回收并置 idle",
        sess.pid
    );
    None
}

/// Go `launcher.CheckPortOwner`：端口监听者必须是本环境记录的 pid。
///
/// 零 CDP 会话（`port == 0`）没有可拨的调试端口，直接 409 `cdp_unavailable`；
/// 查不到监听者（非 Windows 权限受限 / 端口无效）时放行，由 CDP 探活兜底。
///
/// # Errors
/// 零 CDP 会话 → 409 `cdp_unavailable`；监听者是别的进程 → 409 `port_owner_mismatch`。
pub fn check_port_owner(sess: &SessionView) -> Result<(), crate::error::AppError> {
    check_port_owner_for(sess, "该操作")
}

/// 零 CDP 会话的统一错误文案前缀。
pub const CDP_UNAVAILABLE_PREFIX: &str = "该环境以生产零 CDP 模式运行（未开调试端口）；";

/// 零 CDP 会话下某个 CDP 动作的统一错误文案。
#[must_use]
pub fn cdp_unavailable_message(action: &str) -> String {
    format!("{CDP_UNAVAILABLE_PREFIX}{action} 需要以调试模式（--debug-cdp）启动")
}

/// 零 CDP 会话下某个 CDP 动作的统一 409 错误。
#[must_use]
pub fn cdp_unavailable(action: &str) -> crate::error::AppError {
    crate::error::AppError::new(
        axum::http::StatusCode::CONFLICT,
        crate::error::codes::CDP_UNAVAILABLE,
        cdp_unavailable_message(action),
    )
}

/// 带动作名的端口归属检查：零 CDP 直接拒绝，其余与 [`check_port_owner`] 相同。
///
/// # Errors
/// 零 CDP 会话 → 409 `cdp_unavailable`；监听者是别的进程 → 409 `port_owner_mismatch`。
pub fn check_port_owner_for(
    sess: &SessionView,
    action: &str,
) -> Result<(), crate::error::AppError> {
    if sess.port == 0 {
        return Err(cdp_unavailable(action));
    }
    if sess.pid <= 2 {
        return Ok(());
    }
    if let Some(owner) = whorl_proc::port_owner_pid(sess.port)
        && owner != sess.pid
    {
        return Err(crate::error::AppError::new(
            axum::http::StatusCode::CONFLICT,
            crate::error::codes::PORT_OWNER_MISMATCH,
            port_owner_mismatch_message(
                i64::from(sess.port),
                i64::from(sess.pid),
                i64::from(owner),
            ),
        ));
    }
    Ok(())
}

/// Go `s.guardPort(w, sess)` 的 server 侧形态：先判运行态，再核端口归属。
///
/// 供 fill / RPA / 截图等"只拿端口去拨 CDP"的入口使用：
/// - 未运行 → 409 `window_not_running`（"环境未在运行"）；
/// - 零 CDP 会话 → 409 `cdp_unavailable`；
/// - 端口被别的进程监听 → 409 `port_owner_mismatch`。
///
/// # Errors
/// 见上；`liveSession` 判死后的回收副作用已发生。
pub async fn guard_port(app: &App, id: &str) -> Result<SessionView, crate::error::AppError> {
    let Some(sess) = live_session(app, id).await else {
        return Err(crate::error::AppError::new(
            axum::http::StatusCode::CONFLICT,
            crate::error::codes::WINDOW_NOT_RUNNING,
            "环境未在运行",
        ));
    };
    check_port_owner(&sess)?;
    Ok(sess)
}

/// 运行中的实例数（Go `len(s.cfg.Manager.List())`，`/health.running` 用）。
#[must_use]
pub fn running_count(app: &App) -> usize {
    app.runtime().list().len()
}

/// Go `openAsync(id)`：autoOpen 的后台任务。
///
/// 60s 超时；走与 `handleOpen` 同一条链路（`netroute.Ensure` → `Manager.Open(WithMode(Core), WithHeadless(true), 端口区间, WithRoute)`）；
/// 成功才把 store 的 status 置 running 并写 `lastOpenAt`；失败只记日志（autoOpen 是"顺手替你点一下"）。
pub fn spawn_auto_open(app: &crate::app::SharedApp, id: String) {
    let app = Arc::clone(app);
    // `netroute::Registry::ensure` 的 future 捕获 `&dyn Fn`（非 Sync → 非 Send），
    // 不能直接进 `tokio::spawn`。这里放到 blocking 线程上的独立 current-thread runtime 里跑：
    // 与 Go 的 `go s.openAsync(id)` 同为后台任务，60s 超时在任务内部计。
    let _handle = tokio::task::spawn_blocking(move || {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                tracing::warn!("[whorl] autoOpen {id} 失败: 建后台 runtime 失败: {e}");
                return;
            }
        };
        rt.block_on(async move {
            match tokio::time::timeout(
                std::time::Duration::from_secs(60),
                auto_open_inner(&app, &id),
            )
            .await
            {
                Ok(()) => {}
                Err(_) => tracing::warn!("[whorl] autoOpen {id} 失败: context deadline exceeded"),
            }
        });
    });
}

async fn auto_open_inner(app: &App, id: &str) {
    let _profile_guard = crate::bundle_routes::window_lock(app.home(), id)
        .lock_owned()
        .await;
    let mut win = match profile_window(app, id) {
        Ok(win) => win,
        Err(e) => {
            tracing::warn!("[whorl] autoOpen {id} 拒绝启动：{}", e.message);
            return;
        }
    };
    let px = app
        .store
        .get_proxy(&win.proxy_id)
        .filter(|_| !win.proxy_id.is_empty());
    if !win.proxy_id.is_empty() && px.is_none() {
        tracing::warn!(
            "[whorl] autoOpen {id} 拒绝启动：窗口绑定的代理不存在（{}），拒绝无代理启动以防泄露真实 IP",
            win.proxy_id
        );
        return;
    }
    let net_state = app.store.network_state();
    let (res, net_err) = ensure_network_for(net_state.clone(), px.clone()).await;
    if let Some(err) = &net_err
        && (net_state.mode == whorl_model::network::RELAY || px.is_some())
    {
        tracing::warn!(
            "[whorl] autoOpen {id} 拒绝启动：网络链路未就绪，拒绝启动以防泄露真实 IP: {err}"
        );
        return;
    }
    if win.ip_location_pause_switch && px.is_some() {
        let risk_res = crate::risk::risk_detect_with_timeout(app, &win, px.as_ref()).await;
        if !risk_res.error.is_empty() || (!risk_res.baseline && risk_res.warning.is_some()) {
            tracing::warn!(
                "[whorl] autoOpen {id} 暂停打开：出口归属地保护拦截（error={}，from={}，to={}）",
                risk_res.error,
                risk_res.from,
                risk_res.to
            );
            return;
        }
    }

    let aligned_win = crate::risk::align_for_launch(
        app,
        &win,
        px.as_ref(),
        px.is_none() && net_state.mode == whorl_model::network::DIRECT,
    )
    .await;
    win = aligned_win;

    let route = res.kernel_route();
    let req = OpenRequest {
        window: win,
        proxy: px,
        headless: true,
        display: String::new(),
        start_port: app.store.settings().start_port,
        route: Some(route),
        debug_cdp: app.debug_cdp,
        enable_control: false,
        suppress_cleanup: false,
        no_activate: false,
        swiftshader: whorl_launcher::resolve_swiftshader(None),
    };
    match app.runtime().open(req).await {
        Ok(_) => {
            let _ = app.store.patch_window(id, |w| {
                w.status = whorl_model::status::RUNNING.to_string();
                w.last_open_at = whorl_model::now_millis();
            });
        }
        Err(e) => {
            tracing::warn!("[whorl] autoOpen {id} 失败: {e}");
        }
    }
}

#[tokio::test]
async fn auto_open_waits_for_bundle_lock_before_reading_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let store = whorl_store::Store::open(dir.path()).unwrap();
    let app = App::new(crate::Config::new(store, "test-key"));
    let guard = crate::bundle_routes::window_lock(app.home(), "missing")
        .lock_owned()
        .await;
    // 缺失的窗口在拿锁后会立刻返回，不会实际启动内核。
    let open = auto_open_inner(&app, "missing");
    tokio::pin!(open);
    tokio::select! {
        biased;
        () = &mut open => panic!("autoOpen 未等待导出释放 Profile 锁"),
        () = std::future::ready(()) => {}
    }
    drop(guard);
    open.await;
}

// ---- 网络链路：netroute.Ensure 的 Send 包装 ----

/// `netroute.Default().Ensure(store.Network(), px, os.Getenv)` 的 server 侧入口。
///
/// 返回 `(Resolution, Option<err>)`：`Err((res, err))` 时 `res` 是回落结论，调用方照样使用
/// （Go 的双返回值语义）。
///
/// 为什么走专用线程：`whorl_net::Registry::ensure` 的 future 捕获 `&dyn Fn`（非 `Sync`
/// → 非 `Send`），直接 `.await` 会把整个 axum handler future 变成非 Send。这里起一条
/// 常驻 `whorl-netroute` 线程持有自己的 current-thread runtime，所有 `ensure` 调用经
/// 无界 channel 投递并在该 runtime 上执行；relay 模式起的本地 listener 任务因此持续
/// 被驱动（进程级单例注册表 + 常驻 runtime），不会随单次调用结束而丢失。
type NetJob = (
    whorl_model::NetworkState,
    Option<Proxy>,
    tokio::sync::oneshot::Sender<Result<whorl_net::Resolution, (whorl_net::Resolution, String)>>,
);

fn net_worker() -> Option<&'static tokio::sync::mpsc::UnboundedSender<NetJob>> {
    static WORKER: std::sync::OnceLock<Option<tokio::sync::mpsc::UnboundedSender<NetJob>>> =
        std::sync::OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<NetJob>();
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            let spawned = std::thread::Builder::new()
                .name("whorl-netroute".to_string())
                .spawn(move || {
                    rt.block_on(async move {
                        while let Some((state, px, reply)) = rx.recv().await {
                            let out = match whorl_net::default_registry()
                                .ensure(state, px.as_ref(), None)
                                .await
                            {
                                Ok(r) => Ok(r),
                                Err((r, e)) => Err((r, e.to_string())),
                            };
                            let _ = reply.send(out);
                        }
                    });
                });
            if spawned.is_err() {
                return None;
            }
            Some(tx)
        })
        .as_ref()
}

/// 窗口绑了有效代理时优先走窗口代理：旧版遗留或误设的 `network.mode=direct` 不得把
/// 已绑定代理的窗口强行走 `--no-proxy-server` 直连而泄露真实 IP。只有未绑定代理的
/// 窗口才受全局 `direct` 直连模式约束。
fn network_state_for_window(
    state: whorl_model::NetworkState,
    px: Option<&Proxy>,
) -> whorl_model::NetworkState {
    if state.mode == whorl_model::network::DIRECT
        && px.is_some_and(|p| !p.host.trim().is_empty() && p.port > 0)
    {
        return whorl_model::NetworkState {
            mode: whorl_model::network::SYSTEM.to_string(),
            ..state
        };
    }
    state
}

pub async fn ensure_network_for(
    state: whorl_model::NetworkState,
    px: Option<Proxy>,
) -> (whorl_net::Resolution, Option<String>) {
    let state = network_state_for_window(state, px.as_ref());
    ensure_network(state, px).await
}

/// `netroute.Default().Ensure(store.Network(), px, os.Getenv)` 的 server 侧入口。
///
/// 返回 `(Resolution, Option<err>)`：`Err((res, err))` 时 `res` 是回落结论，调用方照样使用
/// （Go 的双返回值语义）。
pub async fn ensure_network(
    state: whorl_model::NetworkState,
    px: Option<Proxy>,
) -> (whorl_net::Resolution, Option<String>) {
    let Some(tx) = net_worker() else {
        return (
            whorl_net::Resolution::default(),
            Some("网络链路线程未能启动".to_string()),
        );
    };
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel::<
        Result<whorl_net::Resolution, (whorl_net::Resolution, String)>,
    >();
    if tx.send((state, px, reply_tx)).is_err() {
        return (
            whorl_net::Resolution::default(),
            Some("网络链路线程已退出".to_string()),
        );
    }
    match reply_rx.await {
        Ok(Ok(r)) => (r, None),
        Ok(Err((r, e))) => (r, Some(e)),
        Err(_) => (
            whorl_net::Resolution::default(),
            Some("网络链路任务失败".to_string()),
        ),
    }
}

// ---- 小型公开辅助（handler 与测试共用） ----

/// 当前 `runtime.json` 里某窗口的记录（不存在 None）。
#[must_use]
pub fn record_of(app: &App, id: &str) -> Option<RuntimeRecord> {
    whorl_launcher::record_of(&home_string(app), id)
}

pub(crate) use whorl_launcher::profile_key;

/// 老版本可导入共享目录的窗口，在同一份快照中确认目录只属于目标窗口。
pub(crate) fn profile_window(app: &App, id: &str) -> Result<Window, crate::error::AppError> {
    use crate::error::AppError;
    app.store.with_data(|data| {
        let win = data
            .windows
            .iter()
            .find(|w| w.id == id)
            .ok_or_else(|| AppError::not_found(format!("窗口不存在: {id}")))?;
        whorl_launcher::check_profile(&data.windows, id).map_err(|msg| {
            AppError::new(axum::http::StatusCode::CONFLICT, "profile_conflict", msg)
        })?;
        Ok(win.clone())
    })
}

/// 某窗口 profile 目录（与 launcher 同源）：`<home>/profiles/<safeName(id)>`。
#[must_use]
pub fn profile_dir(app: &App, id: &str) -> PathBuf {
    whorl_launcher::launchargs::profile_dir(app.home(), id)
}

/// 把 `RuntimeError` 映射成 open 失败信封所需的 `(code, message)` 与 status 副作用。
#[must_use]
pub fn open_error_parts(e: &RuntimeError, id: &str, app: &App) -> (bool, &'static str, String) {
    if e.is_injection_unavailable() {
        let _ = app
            .store
            .patch_window(id, |w| w.status = whorl_model::status::IDLE.to_string());
        (
            true,
            crate::error::codes::INJECTION_UNAVAILABLE,
            e.message(),
        )
    } else {
        let _ = app
            .store
            .patch_window(id, |w| w.status = whorl_model::status::ERROR.to_string());
        let msg = e.message();
        let code = if msg.contains("未找到指纹内核") || msg.contains("内核不可用:") {
            crate::error::codes::KERNEL_NOT_FOUND
        } else {
            crate::error::codes::OPEN_FAILED
        };
        (false, code, msg)
    }
}

/// 出口归属地 warning 的形状参考：与 `risk.Warning` 同键（只用于文档/类型提示）。
#[derive(Debug, Clone, Default)]
pub struct RiskWarnKeys {
    /// 固定键集合（前端按 `type` 分支）。
    pub keys: BTreeMap<&'static str, &'static str>,
}

/// `riskWarning` 的固定键集合（`type/from/to/at/exitIp/message/notice/baseline`）。
#[must_use]
pub fn risk_warning_keys() -> BTreeMap<&'static str, &'static str> {
    let mut m = BTreeMap::new();
    m.insert("type", "ip_country_changed | ip_location_baseline");
    m.insert("from", "上次国家码");
    m.insert("to", "本次国家码");
    m.insert("at", "unix 毫秒");
    m.insert("exitIp", "本次出口 IP（可缺省）");
    m.insert("message", "人类可读文案");
    m.insert("notice", "= win.ipChangeNoticeSwitch");
    m.insert("baseline", "首次采样（可缺省）");
    m
}

/// 校验锁表：按 windowId 懒建（Go `Server.verifyLocks`）。
#[derive(Default)]
pub struct VerifyLocks {
    map: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl VerifyLocks {
    /// 尝试拿某窗口的 verify 互斥；已有 verify 在跑 → `None`（调用方回 409）。
    ///
    /// 条目永不回收（每个窗口几十字节；回收反而引入生命周期问题）。
    #[must_use]
    pub fn try_lock(&self, id: &str) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        let mu: Arc<tokio::sync::Mutex<()>> = {
            let mut g = match self.map.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            Arc::clone(
                g.entry(id.to_string())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        mu.try_lock_owned().ok()
    }
}

/// "注入链已断"记录（Go `launcher.InjectionLost`）。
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

/// 追加型注入链断链清单（Go `Server.injectLost` + `SetInjectionLost`）。
#[derive(Default)]
pub struct InjectionLostList {
    inner: RwLock<Vec<InjectionLost>>,
}

impl InjectionLostList {
    /// 由初始清单构造。
    #[must_use]
    pub fn new(initial: Vec<InjectionLost>) -> Self {
        Self {
            inner: RwLock::new(initial),
        }
    }

    /// Go `SetInjectionLost`：追加（空清单 no-op）。
    pub fn append(&self, list: Vec<InjectionLost>) {
        if list.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.write() {
            g.extend(list);
        }
    }

    /// 某窗口是否在清单里。
    #[must_use]
    pub fn contains(&self, window_id: &str) -> bool {
        self.inner
            .read()
            .map(|g| g.iter().any(|il| il.window_id == window_id))
            .unwrap_or(false)
    }

    /// 清单里全部窗口 id 集合。
    #[must_use]
    pub fn ids(&self) -> HashSet<String> {
        self.inner
            .read()
            .map(|g| g.iter().map(|il| il.window_id.clone()).collect())
            .unwrap_or_default()
    }
}
