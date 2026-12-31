//! IP 归属地保护的 HTTP 侧适配层。
//!
//! 核心引擎（出口探测、风险基线、启动前对齐、风险评估）已整体下沉到
//! [`whorl_launcher::risk`]，只依赖 [`whorl_launcher::risk::RiskEnv`]（纯数据：`Store`、
//! 数据目录、探测端点配置），不再依赖 HTTP 层 `App`。这样 MCP（`whorl-mcp`）与 CLI
//! 可以直接复用同一套引擎，而不必反向依赖 `whorl-server`。
//!
//! 本模块保留既有 `&App` / `&SharedApp` 风格的入口（内部经 [`env_of`] 构造 `RiskEnv`），
//! 并重导出全部引擎类型与函数，原调用方与单测无需改动。

use std::sync::Arc;

use whorl_model::{Proxy, Window};

pub use whorl_launcher::risk::{
    DEFAULT_IP_CHECK_URL, ExitProbe, MAX_RISK_EVENTS, RiskCheckResult, RiskEnv, RiskEvent,
    RiskStore, RiskWait, align_fail_closed_enabled, check_exit, check_strict_consistency_gate,
    detect_exit_ip_change, detect_exit_risk, exit_change_warning_value, ip_check_endpoint,
    ip_check_endpoint_with, normalize_country, open_risk_store, probe_direct_exit, probe_exit,
};

use crate::app::{App, SharedApp};

/// 从 HTTP 层 `App` 构造风险引擎的纯数据视图（克隆 `Store` 句柄，不复制数据）。
#[must_use]
pub fn env_of(app: &App) -> RiskEnv {
    RiskEnv {
        store: app.store.clone(),
        home: app.home().to_path_buf(),
        preopen_locale_align: app.preopen_locale_align,
        preopen_align_endpoint: app.preopen_align_endpoint.clone(),
        risk_check_endpoint: app.risk_check_endpoint.clone(),
        strict_consistency_gate: app.strict_consistency_gate,
    }
}

/// Go `s.riskStore()`：home = `app.home()`。
#[must_use]
pub fn risk_store(app: &App) -> &'static RiskStore {
    whorl_launcher::risk::risk_store(&env_of(app))
}

/// Go `riskSummary`：`{"count":n,"last":event}`；无事件返回 None（omitempty 缺省）。
#[must_use]
pub fn risk_summary(app: &App, window_id: &str) -> Option<serde_json::Value> {
    whorl_launcher::risk::risk_summary(&env_of(app), window_id)
}

/// 批量 `riskSummary` 映射。
#[must_use]
pub fn risk_summaries(app: &App) -> std::collections::HashMap<String, serde_json::Value> {
    whorl_launcher::risk::risk_summaries(&env_of(app))
}

/// Go `riskDetect`：open 前 / 手动重检的核心。
pub async fn risk_detect(app: &App, win: &Window, px: Option<&Proxy>) -> RiskCheckResult {
    whorl_launcher::risk::risk_detect(&env_of(app), win, px).await
}

/// `risk_detect` 的可选忽略开关版本。
pub async fn risk_detect_with_options(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
    ignore_switch: bool,
) -> RiskCheckResult {
    whorl_launcher::risk::risk_detect_with_options(&env_of(app), win, px, ignore_switch).await
}

/// 路由一致的出口归属地检测。
pub async fn risk_detect_for_route(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
    route: Option<&whorl_net::Resolution>,
    ignore_switch: bool,
) -> RiskCheckResult {
    whorl_launcher::risk::risk_detect_for_route(&env_of(app), win, px, route, ignore_switch).await
}

/// `risk_detect` 带独立超时的版本（Go 的 goroutine 里 `context.WithTimeout(8.5s)`）。
pub async fn risk_detect_with_timeout(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
) -> RiskCheckResult {
    whorl_launcher::risk::risk_detect_with_timeout(&env_of(app), win, px).await
}

/// `risk_detect_with_options` 带 8500ms 独立超时的版本。
pub async fn risk_detect_with_options_timeout(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
    ignore_switch: bool,
) -> RiskCheckResult {
    whorl_launcher::risk::risk_detect_with_options_timeout(&env_of(app), win, px, ignore_switch)
        .await
}

/// Go `startRiskScan`：与内核启动并行跑一次 `risk_detect`（独立 8s+500ms 超时生命周期）。
#[must_use]
pub fn start_risk_scan(app: &SharedApp, win: &Window, px: Option<&Proxy>) -> RiskWait {
    whorl_launcher::risk::start_risk_scan(&Arc::new(env_of(app)), win, px)
}

/// 启动前出口探测对齐（best-effort，失败保留原值）。
pub async fn align_for_launch(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
    via_direct: bool,
) -> Window {
    whorl_launcher::risk::align_for_launch(&env_of(app), win, px, via_direct).await
}

/// 与 [`align_for_launch`] 相同，但允许复用已拿到的出口探测结果。
pub async fn align_for_launch_with_probe(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
    via_direct: bool,
    reused_probe: Option<&ExitProbe>,
) -> Window {
    whorl_launcher::risk::align_for_launch_with_probe(
        &env_of(app),
        win,
        px,
        via_direct,
        reused_probe,
    )
    .await
}

/// 路由一致的启动前对齐：按浏览器实际生效的 `route` 探测出口并对齐时区/语言/定位。
///
/// # Errors
/// 严格模式下无法确定时区、探测期间绑定或代理变更、写入失败时返回错误。
pub async fn align_for_launch_checked(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
    route: Option<&whorl_net::Resolution>,
    reused_probe: Option<&ExitProbe>,
) -> Result<Window, String> {
    whorl_launcher::risk::align_for_launch_checked(&env_of(app), win, px, route, reused_probe).await
}

/// 用户确认出口变更后：强制按当前出口探测结果更新代理缓存与窗口时区/语言。
pub async fn align_after_exit_confirmed(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
) -> Result<(Window, ExitProbe), String> {
    whorl_launcher::risk::align_after_exit_confirmed(&env_of(app), win, px).await
}

/// 路由一致的确认出口变更后对齐：严格按 `route` 探测出口并回写时区/语言。
pub async fn align_after_exit_confirmed_for_route(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
    route: Option<&whorl_net::Resolution>,
) -> Result<(Window, ExitProbe), String> {
    whorl_launcher::risk::align_after_exit_confirmed_for_route(&env_of(app), win, px, route).await
}

/// 计算当次启动的定位覆盖（供 CLI / MCP 等不走 HTTP open 的入口复用同一套规则）。
pub async fn resolve_launch_geolocation(
    app: &App,
    win: &Window,
    px: Option<&Proxy>,
) -> Option<[f64; 2]> {
    whorl_launcher::risk::resolve_launch_geolocation(&env_of(app), win, px).await
}

/// 供 open 路径使用的异步扫描（spawn + 10s 等待，语义同 [`start_risk_scan`]）。
#[must_use]
pub fn spawn_risk_scan(app: &SharedApp, win: &Window, px: Option<&Proxy>) -> RiskWait {
    whorl_launcher::risk::spawn_risk_scan(&Arc::new(env_of(app)), win, px)
}

/// 供 server-runtime 调用的默认入口：带独立超时、spawn 执行、10s 等待。
#[must_use]
pub fn risk_scan(app: &SharedApp, win: &Window, px: Option<&Proxy>) -> RiskWait {
    whorl_launcher::risk::risk_scan(&Arc::new(env_of(app)), win, px)
}
