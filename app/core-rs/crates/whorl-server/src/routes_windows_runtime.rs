//! 运行时类路由：`POST /windows/{id}/open|close`、`GET /windows/{id}/args|verify`。
//!
//! 逐条对应 Go `server.go` 的 `handleOpen` / `handleClose` / `handleArgs` / `handleVerify`，
//! 以及 `openmode.go`（档位解析与回落）、`portguard.go`（端口归属闸门）。
//! 运行时能力走 [`crate::runtime::WindowRuntime`]（默认实现 `LauncherRuntime` → `whorl-launcher`）。

use std::path::Path;
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use whorl_model::{Proxy, Window};

use crate::app::{App, SharedApp};
use crate::error::{AppError, codes};
use crate::runtime::{
    self, AdoptRequest, OpenRequest, PlanRequest, RuntimeError, RuntimeOwnership, SessionView,
};
use crate::util::{decode_struct, ok, path_segment, query_get, read_body};
use crate::wire::proxy_of_window;

fn consistency_block(
    win: &Window,
    proxy: Option<&Proxy>,
    audit_ctx: &whorl_consistency::AuditContext,
) -> Option<Response> {
    let report = whorl_consistency::audit_window(win, proxy, audit_ctx);
    if report.has_errors() {
        let mut err = AppError::new(
            StatusCode::CONFLICT,
            codes::CONSISTENCY_GATE_BLOCKED,
            report.format_blocking_error(),
        );
        err.extra.insert("audit".into(), json!(report));
        return Some(err.into_response());
    }
    None
}

/// open 请求体：只认 `display`（per-window 覆盖）、`ignoreRisk`（出口归属地闸门确认重试）
/// 与 `swiftshader`（无 GPU 服务器显式开启软渲染）；未知字段拒绝（Go `DisallowUnknownFields`）。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct OpenInput {
    display: Option<String>,
    #[serde(rename = "ignoreRisk")]
    ignore_risk: bool,
    /// 用户已在二次确认框确认当前出口变更：重新探测、按出口强制对齐时区语言后再开窗。
    #[serde(rename = "confirmExitChange")]
    confirm_exit_change: bool,
    swiftshader: Option<bool>,
    /// 可选 fail-closed 启动前一致性门禁（覆盖 `App::strict_consistency_gate`）。
    #[serde(rename = "strictConsistencyGate")]
    strict_consistency_gate: Option<bool>,
}

impl OpenInput {
    const JSON_KEYS: &'static [&'static str] = &[
        "display",
        "ignoreRisk",
        "confirmExitChange",
        "swiftshader",
        "strictConsistencyGate",
    ];
}

fn parse_query_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

// ---- 宿主 display 探测（Go displaygeom_windows.go / displaygeom_other.go） ----

/// Go `displayAvailable`：这个 display 现在还能不能连上。
///
/// Windows 宿主用原生窗口，不读 DISPLAY —— 与 Go 一样直接 `true`（不做预判）。
#[cfg(windows)]
async fn display_available(_display: &str) -> bool {
    true
}

/// 非 Windows：`xdpyinfo -display <d>` 3s 超时，退出码 0 即可用。
#[cfg(not(windows))]
async fn display_available(display: &str) -> bool {
    if display.is_empty() {
        return false;
    }
    run_with_timeout("xdpyinfo", &["-display", display], Duration::from_secs(3))
        .await
        .is_some_and(|(success, _)| success)
}

/// Go `displayGeometry`：主显示器 / X display 的物理像素几何；读不到 `known=false`。
#[cfg(windows)]
async fn display_geometry(_display: &str) -> (i64, i64, bool) {
    match whorl_proc::primary_display_geometry() {
        Some((w, h)) if w > 0 && h > 0 => (w, h, true),
        _ => (0, 0, false),
    }
}

/// 非 Windows：`xdpyinfo -display <d>` 4s 超时，解析 `dimensions: WxH pixels`。
#[cfg(not(windows))]
async fn display_geometry(display: &str) -> (i64, i64, bool) {
    if display.is_empty() {
        return (0, 0, false);
    }
    let Some((true, stdout)) =
        run_with_timeout("xdpyinfo", &["-display", display], Duration::from_secs(4)).await
    else {
        return (0, 0, false);
    };
    match whorl_kernel::parse_xdpyinfo_dimensions(&stdout) {
        Some((w, h)) => (w, h, true),
        None => (0, 0, false),
    }
}

/// 带超时异步跑一个子进程：`Some((success, stdout))`；起不来或超时 `None`（超时/取消时由 `kill_on_drop(true)` 清理）。
#[cfg(not(windows))]
async fn run_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Option<(bool, String)> {
    use std::process::Stdio;
    let child = tokio::process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let output = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    Some((output.status.success(), out))
}

/// 毫秒耗时（Go `.Milliseconds()`）。
fn elapsed_ms(start: Instant) -> i64 {
    i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX)
}

/// 显示模式优先级：请求体 display > 会话级 `WHORL_WINDOWS_HEADFUL` > 窗口自身 `headless` > 全局 `settings.headless`。
fn resolve_mode_with(
    settings: &whorl_model::Settings,
    win_headless: Option<bool>,
    req_display: &str,
    getenv: &dyn Fn(&str) -> String,
    probe: &dyn Fn(&str) -> bool,
) -> whorl_launcher::OpenMode {
    let mut effective = settings.clone();
    if let Some(h) = win_headless {
        effective.headless = h;
    }
    whorl_launcher::resolve_open_mode(&effective, req_display, getenv, Some(probe))
}

async fn resolve_mode(
    settings: &whorl_model::Settings,
    win_headless: Option<bool>,
    req_display: &str,
) -> whorl_launcher::OpenMode {
    let getenv = |k: &str| std::env::var(k).unwrap_or_default();
    let mut effective = settings.clone();
    if let Some(h) = win_headless {
        effective.headless = h;
    }
    // 先做纯内存档位解析（不触发同步探针）；仅在 Linux 有头且指定 display 时异步探测可用性。
    let preliminary = whorl_launcher::resolve_open_mode(&effective, req_display, &getenv, None);
    if preliminary.headless || !cfg!(target_os = "linux") || preliminary.display.is_empty() {
        return preliminary;
    }
    let available = display_available(&preliminary.display).await;
    let probe = |_: &str| available;
    resolve_mode_with(settings, win_headless, req_display, &getenv, &probe)
}

/// 网络链路生效视图（`res.Effective()`，失败时追加 `error`）。
fn net_view(res: &whorl_net::Resolution, net_err: Option<&str>) -> Map<String, Value> {
    let mut v = res.effective();
    if let Some(e) = net_err {
        v.insert("error".into(), json!(e));
    }
    v
}

/// 有头模式的 CSS 真实分辨率风险文案：泄漏 / 几何未知都必须是显式告警。
fn headful_css_warning(leaks: bool, known: bool) -> Option<&'static str> {
    if leaks {
        Some("有头模式屏幕几何与伪装值不一致：CSS @media 可读出真实分辨率")
    } else if !known {
        Some("有头模式 display 几何未知，无法确认 CSS @media 是否泄漏真实分辨率")
    } else {
        None
    }
}

// ---- POST /windows/{id}/open ----

/// Go `handleOpen`：启动内核实例并完成注入自检。
pub async fn open_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let _profile_guard = crate::bundle_routes::window_lock(app.home(), &id)
        .lock_owned()
        .await;
    let mut win = match runtime::profile_window(&app, &id) {
        Ok(win) => win,
        Err(e) => return e.into_response(),
    };
    if runtime::live_session(&app, &id).await.is_some() {
        return AppError::new(StatusCode::CONFLICT, codes::ALREADY_RUNNING, "窗口已在运行")
            .into_response();
    }
    let px = proxy_of_window(&app.store, &win);
    if !win.proxy_id.is_empty() && px.is_none() {
        return AppError::new(
            StatusCode::BAD_REQUEST,
            codes::INVALID_PROXY,
            format!(
                "窗口绑定的代理不存在: {}，拒绝无代理启动以防泄露真实 IP",
                win.proxy_id
            ),
        )
        .into_response();
    }

    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let input: OpenInput = match decode_struct(&body, OpenInput::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let req_display = input.display.unwrap_or_default();

    // 档位解析：窗口自身 headless（非 null 时）覆盖全局 settings.headless，再交给 resolve_open_mode。
    let mode = resolve_mode(&app.store.settings(), win.headless, &req_display).await;
    let headless = mode.headless;
    let display = if headless {
        String::new()
    } else {
        mode.display.clone()
    };

    // 网络链路：必须在 Open 之前 Ensure（relay 的本地 listener 要先就绪）。
    let net_state = app.store.network_state();
    let (res, net_err) = runtime::ensure_network_for(net_state.clone(), px.clone()).await;
    if let Some(err) = &net_err
        && (net_state.mode == whorl_model::network::RELAY || px.is_some())
    {
        return open_failure(
            &app,
            &id,
            &RuntimeError::Failed(format!("网络链路未就绪，拒绝启动以防泄露真实 IP: {err}")),
        )
        .await;
    }

    // 出口与上次使用不一致的二次确认：覆盖直连/TUN 或 ipLocationPauseSwitch 关闭但有历史出口记录的窗口。
    let mut pending_baseline = None;
    if !input.ignore_risk && !input.confirm_exit_change {
        let need_probe = !(win.ip_location_pause_switch && px.is_some());
        if need_probe {
            let probe_res =
                crate::risk::risk_detect_for_route(&app, &win, px.as_ref(), Some(&res), true).await;
            if probe_res.error.is_empty() && !probe_res.exit_ip.is_empty() {
                pending_baseline = probe_res.pending_baseline;
                let last_ip = probe_res.prev_exit_ip;
                if crate::risk::detect_exit_ip_change(&last_ip, &probe_res.exit_ip) {
                    let country_code = crate::risk::normalize_country(&probe_res.country);
                    return AppError::new(
                        StatusCode::CONFLICT,
                        crate::error::codes::EXIT_CHANGE_CONFIRM,
                        format!(
                            "当前网络出口（{last_ip} → {}）与上次使用不一致，已暂停打开；确认后将先按出口对齐时区与语言",
                            probe_res.exit_ip
                        ),
                    )
                    .with(
                        "exitChange",
                        json!({
                            "type": "exit_ip_changed",
                            "fromIp": last_ip,
                            "toIp": probe_res.exit_ip,
                            "country": country_code,
                            "timezone": probe_res.exit_timezone,
                        }),
                    )
                    .into_response();
                }
            }
        }
    }

    // 出口 IP 归属地保护：开关开启且绑代理时同时判「国家变化」与「同国 IP 变化」，未确认一律 409。
    let mut risk_warning: Option<Value> = None;
    let mut reused_probe: Option<crate::risk::ExitProbe> = None;
    if win.ip_location_pause_switch
        && !input.ignore_risk
        && !input.confirm_exit_change
        && px.is_some()
    {
        let risk_res =
            crate::risk::risk_detect_for_route(&app, &win, px.as_ref(), Some(&res), false).await;
        if !risk_res.error.is_empty() {
            return open_failure(
                &app,
                &id,
                &RuntimeError::Failed(format!(
                    "出口归属地探测失败，已暂停打开以防泄露真实 IP: {}",
                    risk_res.error
                )),
            )
            .await;
        }
        if !risk_res.baseline
            && let Some(warning) = &risk_res.warning
        {
            let (from, to, reason, kind) = if risk_res.from != risk_res.to {
                (
                    risk_res.from.clone(),
                    risk_res.to.clone(),
                    "出口国家发生变化",
                    "ip_country_changed",
                )
            } else {
                (
                    risk_res.prev_exit_ip.clone(),
                    risk_res.exit_ip.clone(),
                    "出口 IP 发生变化",
                    "ip_exit_changed",
                )
            };
            return AppError::new(
                StatusCode::CONFLICT,
                codes::EXIT_CHANGE_CONFIRM,
                format!("{reason}（{from} → {to}），已暂停打开；确认后请先按出口对齐时区与语言"),
            )
            .with("warning", warning.clone())
            .with(
                "exitChange",
                json!({
                    "type": kind,
                    "from": risk_res.from,
                    "to": risk_res.to,
                    "fromIp": risk_res.prev_exit_ip,
                    "exitIp": risk_res.exit_ip,
                    "country": crate::risk::normalize_country(&risk_res.country),
                    "timezone": risk_res.exit_timezone,
                    "message": format!("{reason}（{from} → {to}）"),
                }),
            )
            .into_response();
        }
        pending_baseline = risk_res.pending_baseline;
        risk_warning = risk_res.warning;
        if !risk_res.exit_timezone.trim().is_empty() || risk_res.error.is_empty() {
            reused_probe = Some(crate::risk::ExitProbe {
                country: risk_res.country,
                exit_ip: risk_res.exit_ip,
                city: risk_res.city,
                timezone: risk_res.exit_timezone,
                latitude: risk_res.exit_latitude,
                longitude: risk_res.exit_longitude,
                isp: risk_res.isp,
                error: if risk_res.error.is_empty() {
                    None
                } else {
                    Some(risk_res.error.clone())
                },
            });
        }
    }

    // 确认路径：先按当前出口强制更新窗口时区与语言（含解除 manual 锁定）并落盘，再启动内核。
    let aligned_win = if input.confirm_exit_change {
        match crate::risk::align_after_exit_confirmed_for_route(&app, &win, px.as_ref(), Some(&res))
            .await
        {
            Ok((w, _probe)) => w,
            Err(e) => {
                return AppError::new(StatusCode::CONFLICT, codes::EXIT_CHANGE_CONFIRM, e)
                    .into_response();
            }
        }
    } else {
        match crate::risk::align_for_launch_checked(
            &app,
            &win,
            px.as_ref(),
            Some(&res),
            reused_probe.as_ref(),
        )
        .await
        {
            Ok(w) => w,
            Err(msg) => {
                return open_failure(&app, &id, &RuntimeError::Failed(msg)).await;
            }
        }
    };
    if aligned_win.timezone != win.timezone || aligned_win.language_view != win.language_view {
        tracing::info!(
            target: "consistency",
            "[open] 窗口 {id}: 按出口 IP 对齐时区 {}→{}、语言 {}→{}",
            win.timezone,
            aligned_win.timezone,
            win.language_view,
            aligned_win.language_view
        );
    }
    win = aligned_win;

    let strict_gate = input
        .strict_consistency_gate
        .unwrap_or(app.strict_consistency_gate);
    if strict_gate {
        let headful_display = if !headless {
            Some(display_geometry(&display).await)
        } else {
            None
        };
        let audit_ctx = whorl_consistency::AuditContext {
            headful_display,
            ..whorl_consistency::AuditContext::default()
        };
        if let Some(response) = consistency_block(&win, px.as_ref(), &audit_ctx) {
            return response;
        }
    }

    let start = Instant::now();
    let oreq = OpenRequest {
        window: win.clone(),
        proxy: px.clone(),
        headless,
        display: display.clone(),
        start_port: app.store.settings().start_port,
        route: Some(res.kernel_route()),
        debug_cdp: app.debug_cdp,
        enable_control: false,
        suppress_cleanup: false,
        no_activate: false,
        swiftshader: whorl_launcher::resolve_swiftshader(input.swiftshader),
        strict_consistency_gate: strict_gate,
    };
    let open_fut = app.runtime().open(oreq);
    let sess: SessionView = match open_with_budget(&app, &id, Duration::from_secs(32), open_fut)
        .await
    {
        Ok(s) => s,
        Err(err) => {
            let e = err
                .unwrap_or_else(|| RuntimeError::Failed("context deadline exceeded".to_string()));
            return open_failure(&app, &id, &e).await;
        }
    };

    // 兜底闸门：绝不允许 injectionMode=none/空的会话被报成 running。
    if sess.injection_mode.is_empty() || sess.injection_mode == "none" {
        if let Err(e) = app.runtime().close(&id).await {
            tracing::warn!("[whorl] 窗口 {id}: 兜底关闭失败: {e}");
        }
        let _ = app
            .store
            .patch_window(&id, |w| w.status = whorl_model::status::IDLE.to_string());
        let msg = format!(
            "注入不可用，拒绝启动裸指纹浏览器（injectionMode=\"{}\"）",
            sess.injection_mode
        );
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::INJECTION_UNAVAILABLE,
            msg,
        )
        .into_response();
    }

    if let Some(baseline) = pending_baseline {
        baseline.commit();
    }
    let _ = app.store.patch_window(&id, |w| {
        w.status = whorl_model::status::RUNNING.to_string();
        w.last_open_at = whorl_model::now_millis();
    });

    let mut resp = Map::new();
    resp.insert("windowId".into(), json!(sess.window_id));
    resp.insert("pid".into(), json!(sess.pid));
    resp.insert("port".into(), json!(sess.port));
    resp.insert("version".into(), json!(sess.version));
    resp.insert("elapsedMs".into(), json!(elapsed_ms(start)));
    resp.insert("userDataDir".into(), json!(sess.user_data_dir));
    resp.insert("logPath".into(), json!(sess.log_path));
    resp.insert("headless".into(), json!(headless));
    resp.insert(
        "network".into(),
        Value::Object(net_view(&res, net_err.as_deref())),
    );
    resp.insert(
        "consistency".into(),
        json!(whorl_consistency::summarize(&win, px.as_ref())),
    );
    // 出口归属地提示（首次基线 warning）：只有启动干净时才放进 200 响应。
    if let Some(w) = risk_warning {
        resp.insert("warning".into(), w);
    }
    // 回落是显式降级：机器可读短码 + 原请求侧配置。
    if !mode.fallback_reason.is_empty() {
        resp.insert("fallbackReason".into(), json!(mode.fallback_reason));
        resp.insert("requestedHeadless".into(), json!(mode.requested_headless));
        resp.insert("requestedDisplay".into(), json!(mode.requested_display));
        tracing::info!(
            "[whorl] 窗口 {id}: 回落 headless（{}，原 display={:?}）",
            mode.fallback_reason,
            mode.requested_display
        );
    }
    // 有头模式：把"CSS 会不会漏真实分辨率"当成可判定事实返回。
    if !headless {
        let (aw, ah, known) = display_geometry(&display).await;
        let leak = whorl_kernel::evaluate_headful_screen(
            &win,
            &whorl_fpgen::from_window(&win),
            aw,
            ah,
            known,
        );
        if leak.leaks {
            resp.insert("cssLeak".into(), json!(true));
            tracing::warn!("[WARN] 窗口 {id}: {leak}");
        } else if !leak.known {
            resp.insert("cssLeak".into(), json!("unknown"));
            tracing::warn!("[WARN] 窗口 {id}: {leak}");
        }
        if let Some(warn) = headful_css_warning(leak.leaks, leak.known) {
            resp.insert("cssLeakWarning".into(), json!(warn));
        }
        let mut leak_v = serde_json::to_value(&leak).unwrap_or(Value::Null);
        // `devicePixelRatio` 是 f64：按 Go 口径归一（整值不带 `.0`）。
        crate::wire::go_numbers(&mut leak_v);
        resp.insert("screenConsistency".into(), leak_v);
    }
    ok(&Value::Object(resp))
}

/// Runs `open_fut` with a request budget that fits inside the 50s client timeout.
///
/// When a window session was already registered, returns it (avoids killing a window that
/// actually finished opening). On timeout, reclaims any in-flight kernel via `pending_ownership`
/// and falls back to `close` only when `close_owned` did not already reclaim it.
async fn open_with_budget<F>(
    app: &SharedApp,
    id: &str,
    budget: Duration,
    open_fut: F,
) -> Result<SessionView, Option<RuntimeError>>
where
    F: std::future::Future<Output = Result<SessionView, RuntimeError>>,
{
    match tokio::time::timeout(budget, open_fut).await {
        Ok(Ok(sess)) => Ok(sess),
        Ok(Err(e)) => Err(Some(e)),
        Err(_) => {
            if let Some(sess) = runtime::live_session(app, id).await {
                return Ok(sess);
            }
            let mut reclaimed = false;
            if let Some(own) = app.runtime().pending_ownership(id)
                && own.owned
            {
                reclaimed = true;
                if let Err(e) = app.runtime().close_owned(id, own).await {
                    tracing::warn!("[whorl] open {id}: 超时后回收起核中断实例失败: {e}");
                }
            }
            if !reclaimed {
                let _ = app.runtime().close(id).await;
            }
            Err(None)
        }
    }
}

/// open 失败的统一映射：注入不可用 → 500 `injection_unavailable` + status=idle；
/// 内核缺失/不可用 → 500 `kernel_not_found` + status=error；
/// 其余（含 45s 超时）→ 500 `open_failed` + status=error。
async fn open_failure(app: &SharedApp, id: &str, e: &RuntimeError) -> Response {
    if e.is_consistency_gate() {
        let _ = app
            .store
            .patch_window(id, |w| w.status = whorl_model::status::IDLE.to_string());
        AppError::new(
            StatusCode::CONFLICT,
            codes::CONSISTENCY_GATE_BLOCKED,
            e.message(),
        )
        .into_response()
    } else if e.is_injection_unavailable() {
        let _ = app
            .store
            .patch_window(id, |w| w.status = whorl_model::status::IDLE.to_string());
        AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::INJECTION_UNAVAILABLE,
            e.message(),
        )
        .into_response()
    } else {
        let _ = app
            .store
            .patch_window(id, |w| w.status = whorl_model::status::ERROR.to_string());
        let msg = e.message();
        let code = if msg.contains("未找到指纹内核") || msg.contains("内核不可用:") {
            codes::KERNEL_NOT_FOUND
        } else {
            codes::OPEN_FAILED
        };
        AppError::new(StatusCode::INTERNAL_SERVER_ERROR, code, msg).into_response()
    }
}

// ---- POST /windows/{id}/close ----

/// Go `handleClose`：幂等关闭。进程早就没了也回 200（不回 404 not_running）。
pub async fn close_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let _profile_guard = crate::bundle_routes::window_lock(app.home(), &id)
        .lock_owned()
        .await;
    let start = Instant::now();
    if app.store.get_window(&id).is_none() {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    }
    // liveSession 先把"内存挂着但 pid 已死"的记录回收掉；返回值即 wasRunning。
    let was_running = runtime::live_session(&app, &id).await.is_some();
    // 即便内存里没有，也按 runtime.json 清一次（CLI 分进程场景只有磁盘记录）。
    let close_err = app.runtime().close(&id).await.err();
    if let Some(e) = &close_err
        && !matches!(e, RuntimeError::WindowNotRunning(_))
    {
        return AppError::new(StatusCode::CONFLICT, "close_failed", e.message()).into_response();
    }
    let _ = app
        .store
        .patch_window(&id, |w| w.status = whorl_model::status::IDLE.to_string());

    let mut resp = Map::new();
    resp.insert("closed".into(), json!(id));
    resp.insert("status".into(), json!(whorl_model::status::IDLE));
    resp.insert("elapsedMs".into(), json!(elapsed_ms(start)));
    resp.insert("running".into(), json!(was_running));
    if let Some(e) = close_err {
        // "未在运行"是正常路径（重复关闭 / 进程已死），不是错误。
        resp.insert("note".into(), json!(e.message()));
    }
    ok(&Value::Object(resp))
}

// ---- POST /windows/{id}/position ----

/// position 请求体：`left`/`top` 可与 `x`/`y` 互为别名；未知字段拒绝。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct PositionInput {
    left: Option<i64>,
    top: Option<i64>,
    width: Option<i64>,
    height: Option<i64>,
    x: Option<i64>,
    y: Option<i64>,
}

impl PositionInput {
    const JSON_KEYS: &'static [&'static str] = &["left", "top", "width", "height", "x", "y"];
}

/// 归一后的目标矩形：缺的字段沿用窗口当前值。
#[derive(Debug, Clone, Copy)]
struct PositionTarget {
    left: Option<i64>,
    top: Option<i64>,
    width: Option<i64>,
    height: Option<i64>,
}

impl PositionTarget {
    fn from_input(input: &PositionInput) -> Result<Self, String> {
        let left = input.left.or(input.x);
        let top = input.top.or(input.y);
        let width = input.width;
        let height = input.height;
        if left.is_none() && top.is_none() && width.is_none() && height.is_none() {
            return Err("至少给出 left/top/width/height 之一（x/y 为 left/top 别名）".to_string());
        }
        if let Some(w) = width
            && w <= 0
        {
            return Err(format!("width 必须 > 0，实际 {w}"));
        }
        if let Some(h) = height
            && h <= 0
        {
            return Err(format!("height 必须 > 0，实际 {h}"));
        }
        for (name, v) in [
            ("left", left),
            ("top", top),
            ("width", width),
            ("height", height),
        ] {
            if let Some(n) = v
                && i32::try_from(n).is_err()
            {
                return Err(format!("{name} 超出 i32 范围: {n}"));
            }
        }
        Ok(Self {
            left,
            top,
            width,
            height,
        })
    }

    fn cdp_bounds(&self) -> Value {
        let mut m = Map::new();
        if let Some(v) = self.left {
            m.insert("left".into(), json!(v));
        }
        if let Some(v) = self.top {
            m.insert("top".into(), json!(v));
        }
        if let Some(v) = self.width {
            m.insert("width".into(), json!(v));
        }
        if let Some(v) = self.height {
            m.insert("height".into(), json!(v));
        }
        m.insert("windowState".into(), json!("normal"));
        Value::Object(m)
    }

    fn resolve_against(
        self,
        cur: whorl_proc::window::WindowRect,
    ) -> whorl_proc::window::WindowRect {
        let pick = |v: Option<i64>, fallback: i32| {
            v.and_then(|n| i32::try_from(n).ok()).unwrap_or(fallback)
        };
        whorl_proc::window::WindowRect {
            left: pick(self.left, cur.left),
            top: pick(self.top, cur.top),
            width: pick(self.width, cur.width),
            height: pick(self.height, cur.height),
        }
    }
}

/// CDP 读回的窗口信息：`(windowId, left, top, width, height, windowState)`。
fn cdp_bounds_of(v: &Value) -> (i64, i64, i64, i64, i64, String) {
    let wid = v.get("windowId").and_then(Value::as_i64).unwrap_or(0);
    let b = v.get("bounds").cloned().unwrap_or(Value::Null);
    let g = |k: &str| b.get(k).and_then(Value::as_i64).unwrap_or(0);
    let state = b
        .get("windowState")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    (wid, g("left"), g("top"), g("width"), g("height"), state)
}

/// 调试 CDP 会话：Browser.getWindowForTarget → setWindowBounds → 读回。
async fn position_via_cdp(id: &str, port: u16, target: &PositionTarget) -> Result<Value, String> {
    let vi = whorl_cdp::http_json_version(port)
        .await
        .map_err(|e| format!("读 :{port} 的 /json/version 失败: {e}"))?;
    if vi.web_socket_debugger_url.is_empty() {
        return Err(format!(
            ":{port} 的 /json/version 没给 webSocketDebuggerUrl"
        ));
    }
    let client = whorl_cdp::Client::connect(&vi.web_socket_debugger_url)
        .await
        .map_err(|e| e.to_string())?;
    let out = position_on_cdp(id, &client, target).await;
    client.close();
    out
}

async fn position_on_cdp(
    id: &str,
    client: &whorl_cdp::Client,
    target: &PositionTarget,
) -> Result<Value, String> {
    let _guard = whorl_launcher::targetlock::target_lock(id).await;
    let page = tokio::time::timeout(Duration::from_secs(8), client.first_page())
        .await
        .map_err(|_| "没有 page target: 操作超时".to_string())?
        .map_err(|e| format!("没有 page target: {e}"))?;
    let info = client
        .send_with_timeout(
            None,
            "Browser.getWindowForTarget",
            json!({"targetId": page.target_id}),
            Duration::from_secs(8),
        )
        .await
        .map_err(|e| format!("get_window_failed: {e}"))?;
    let (cdp_window_id, _, _, _, _, state) = cdp_bounds_of(&info);
    if state == "minimized" || state == "maximized" {
        let _ = client
            .send_with_timeout(
                None,
                "Browser.setWindowBounds",
                json!({"windowId": cdp_window_id, "bounds": {"windowState": "normal"}}),
                Duration::from_secs(8),
            )
            .await;
    }
    client
        .send_with_timeout(
            None,
            "Browser.setWindowBounds",
            json!({"windowId": cdp_window_id, "bounds": target.cdp_bounds()}),
            Duration::from_secs(8),
        )
        .await
        .map_err(|e| format!("set_window_failed: {e}"))?;
    let rb = client
        .send_with_timeout(
            None,
            "Browser.getWindowForTarget",
            json!({"targetId": page.target_id}),
            Duration::from_secs(8),
        )
        .await
        .map_err(|e| format!("readback_failed: {e}"))?;
    let (_, left, top, width, height, window_state) = cdp_bounds_of(&rb);
    Ok(json!({
        "ok": true,
        "windowId": id,
        "engine": "cdp",
        "cdpWindowId": cdp_window_id,
        "left": left,
        "top": top,
        "width": width,
        "height": height,
        "windowState": window_state,
        "readBack": {
            "left": left, "top": top, "width": width, "height": height,
            "windowState": window_state,
        },
    }))
}

enum OsPositionError {
    /// 找不到该 pid 的可见顶层窗口（无头 / 无 DISPLAY / 假 pid）。
    NoWindow,
    /// 枚举或 SetWindowPos 失败。
    Failed(String),
}

/// 零 CDP 或 CDP 失败回退：按内核 pid 找真实可见顶层窗口，再 set_window_bounds。
async fn position_via_os(
    id: &str,
    pid: u32,
    target: &PositionTarget,
) -> Result<Value, OsPositionError> {
    if pid <= 2 {
        return Err(OsPositionError::NoWindow);
    }
    let listed = tokio::task::spawn_blocking(move || {
        whorl_proc::window::find_top_level_windows_for_pid(pid)
    })
    .await
    .map_err(|e| OsPositionError::Failed(format!("枚举窗口任务失败: {e}")))?
    .map_err(OsPositionError::Failed)?;
    let Some(info) = listed.into_iter().next() else {
        return Err(OsPositionError::NoWindow);
    };
    let rect = target.resolve_against(info.rect);
    let handle = info.handle;
    let rb =
        tokio::task::spawn_blocking(move || whorl_proc::window::set_window_bounds(handle, rect))
            .await
            .map_err(|e| OsPositionError::Failed(format!("设置窗口位置任务失败: {e}")))?
            .map_err(OsPositionError::Failed)?;
    Ok(json!({
        "ok": true,
        "windowId": id,
        "engine": "os",
        "osWindowHandle": info.handle,
        "left": rb.left,
        "top": rb.top,
        "width": rb.width,
        "height": rb.height,
        "windowState": "normal",
        "readBack": {
            "left": rb.left, "top": rb.top, "width": rb.width, "height": rb.height,
            "windowState": "normal",
        },
    }))
}

/// `POST /windows/{id}/position`：定位 / 缩放单个运行中的环境窗口。
///
/// 调试 CDP 会话优先走 `Browser.getWindowForTarget` + `setWindowBounds` 并读回；
/// CDP 失败或零 CDP 生产会话回退 OS 顶层窗口（[`whorl_proc::window`]）。
/// 零 CDP 且找不到真实可见顶层窗口 → 409 `cdp_unavailable`。
pub async fn position_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_window(&id).is_none() {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    }
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let input: PositionInput = match decode_struct(&body, PositionInput::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let target = match PositionTarget::from_input(&input) {
        Ok(t) => t,
        Err(e) => return AppError::invalid(e).into_response(),
    };
    let Some(sess) = runtime::live_session(&app, &id).await else {
        return AppError::new(
            StatusCode::CONFLICT,
            codes::WINDOW_NOT_RUNNING,
            format!("环境未在运行: {id}"),
        )
        .into_response();
    };
    if sess.port > 0 {
        match position_via_cdp(&id, sess.port, &target).await {
            Ok(v) => return ok(&v),
            Err(e) => tracing::warn!("[whorl] position {id}: CDP 定位失败，回退 OS 窗口: {e}"),
        }
    }
    match position_via_os(&id, sess.pid, &target).await {
        Ok(v) => ok(&v),
        Err(OsPositionError::NoWindow) => AppError::new(
            StatusCode::CONFLICT,
            codes::CDP_UNAVAILABLE,
            runtime::cdp_unavailable_message("窗口定位"),
        )
        .into_response(),
        Err(OsPositionError::Failed(m)) => {
            AppError::new(StatusCode::BAD_GATEWAY, codes::PAGE_ERROR, m).into_response()
        }
    }
}

// ---- POST /windows/stop-all ----

/// stop-all 请求体：`windowIds` 省略或空 = 停当前工作空间全部运行中的窗口。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StopAllInput {
    #[serde(rename = "windowIds")]
    window_ids: Option<Vec<String>>,
}

impl StopAllInput {
    const JSON_KEYS: &'static [&'static str] = &["windowIds"];
}

const STOP_ALL_CONCURRENCY: usize = 8;

enum StopOutcome {
    Closed(Value),
    Failed(Value),
    Skipped,
}

async fn stop_one(app: &SharedApp, id: &str) -> StopOutcome {
    match app.runtime().close(id).await {
        // WindowNotRunning：live_session 刚判活但进程已退，按已关闭收尾。
        Ok(()) | Err(RuntimeError::WindowNotRunning(_)) => {
            let _ = app
                .store
                .patch_window(id, |w| w.status = whorl_model::status::IDLE.to_string());
            StopOutcome::Closed(json!(id))
        }
        Err(e) => StopOutcome::Failed(json!({"id": id, "error": e.message()})),
    }
}

/// `POST /windows/stop-all`：批量停止运行中的环境窗口。
///
/// 返回 `{ ok: true, closed: [id...], failed: [{id, error}], total }`；
/// `total = closed.len() + failed.len()`。
pub async fn stop_all_windows(State(app): State<SharedApp>, req: Request) -> Response {
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let input: StopAllInput = match decode_struct(&body, StopAllInput::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let requested: Vec<String> = input
        .window_ids
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect();
    let mut closed: Vec<Value> = Vec::new();
    let mut failed: Vec<Value> = Vec::new();
    let mut results: Vec<Option<StopOutcome>>;
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(STOP_ALL_CONCURRENCY));
    let mut set = tokio::task::JoinSet::new();
    if requested.is_empty() {
        let windows = app.store.list_windows();
        results = (0..windows.len()).map(|_| None).collect();
        for (idx, w) in windows.into_iter().enumerate() {
            let Ok(permit) = std::sync::Arc::clone(&sem).acquire_owned().await else {
                break;
            };
            let app = std::sync::Arc::clone(&app);
            let id = w.id;
            set.spawn(async move {
                let _permit = permit;
                if runtime::live_session(&app, &id).await.is_some() {
                    (idx, stop_one(&app, &id).await)
                } else {
                    (idx, StopOutcome::Skipped)
                }
            });
        }
    } else {
        let mut seen = std::collections::HashSet::new();
        let unique: Vec<String> = requested
            .into_iter()
            .filter(|id| seen.insert(id.clone()))
            .collect();
        results = (0..unique.len()).map(|_| None).collect();
        for (idx, id) in unique.into_iter().enumerate() {
            if app.store.get_window(&id).is_none() {
                results[idx] = Some(StopOutcome::Failed(
                    json!({"id": id, "error": format!("窗口不存在: {id}")}),
                ));
                continue;
            }
            let Ok(permit) = std::sync::Arc::clone(&sem).acquire_owned().await else {
                break;
            };
            let app = std::sync::Arc::clone(&app);
            set.spawn(async move {
                let _permit = permit;
                if runtime::live_session(&app, &id).await.is_some() {
                    (idx, stop_one(&app, &id).await)
                } else {
                    (idx, StopOutcome::Skipped)
                }
            });
        }
    }
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((idx, outcome)) => results[idx] = Some(outcome),
            Err(e) => tracing::warn!("[whorl] stop-all: task join failed: {e}"),
        }
    }
    for outcome in results.into_iter().flatten() {
        match outcome {
            StopOutcome::Closed(v) => closed.push(v),
            StopOutcome::Failed(v) => failed.push(v),
            StopOutcome::Skipped => {}
        }
    }
    let total = closed.len() + failed.len();
    ok(&json!({
        "ok": true,
        "closed": closed,
        "failed": failed,
        "total": total,
    }))
}

// ---- GET /windows/{id}/args ----

/// Go `handleArgs`：打印参数 + 无代理对照 + 中文说明（`compat` 保留为等价结构兼容旧客户端）。
///
/// 与真启动共用 `plan_launch`（`LaunchOpts`），不另拼 `kernel::Opts`。
pub async fn args_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(win) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    let px = proxy_of_window(&app.store, &win);
    let query = req.uri().query().unwrap_or("").to_string();
    // Go `strconv.Atoi(q.Get("port"))`：缺省 / 非数字 → 0（不输出 --remote-debugging-port）。
    let port: i64 = query_get(&query, "port").trim().parse().unwrap_or(0);
    let headless = query_get(&query, "headless") != "false";
    let swiftshader =
        whorl_launcher::resolve_swiftshader(parse_query_bool(&query_get(&query, "swiftshader")));

    let (res, net_err) = runtime::ensure_network_for(app.store.network_state(), px.clone()).await;

    let route = res.kernel_route();

    let core_req = PlanRequest {
        window: win.clone(),
        proxy: px.clone(),
        port,
        headless,
        display: String::new(),
        route: Some(route.clone()),
        debug_cdp: app.debug_cdp,
        swiftshader,
    };
    let plan = match app.runtime().plan_launch(core_req.clone()) {
        Ok(p) => p,
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::OPEN_FAILED,
                e.message(),
            )
            .into_response();
        }
    };
    let compat_v = plan.to_go_json();
    // 无代理对照：Proxy 与 Route 一起清掉。
    let no_proxy_v = match app.runtime().plan_launch(PlanRequest {
        proxy: None,
        route: None,
        ..core_req
    }) {
        Ok(n) => n.to_go_json(),
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::OPEN_FAILED,
                e.message(),
            )
            .into_response();
        }
    };
    let core = plan.args;
    let kp = app.effective_kernel_path();
    let plan_flavor = whorl_kernel::detect_flavor_from_path(Path::new(&kp));
    let explain = whorl_kernel::explain_for(plan_flavor, &core);
    let proxy_v = match &px {
        Some(p) => Value::Object(crate::wire::new_proxy_view(p)),
        None => Value::Null,
    };
    let mut payload = json!({
        "windowId": id,
        "core": core,
        "compat": compat_v,
        "coreNoProxy": no_proxy_v,
        "explain": explain,
        "env": plan.env,
        "proxy": proxy_v,
        "network": Value::Object(net_view(&res, net_err.as_deref())),
    });
    if plan_flavor == whorl_kernel::KernelFlavor::AliasModeChromium {
        let drift_warnings = whorl_kernel::kernel_drift_warnings(&win, None);
        if !drift_warnings.is_empty()
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert("kernelDriftWarnings".into(), json!(drift_warnings));
        }
    }
    ok(&payload)
}

// ---- GET /windows/{id}/verify ----

/// verify 的总预算（Go `context.WithTimeout(r.Context(), 90*time.Second)`）。
const VERIFY_BUDGET: Duration = Duration::from_secs(90);

/// Go `handleVerify`：读回运行中实例的指纹；没在跑就临时起一个，读完关掉（不留进程）。
pub async fn verify_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    // 同一环境的 verify 按 windowId 串行化：拿不到锁 → 409 + Retry-After: 1，不排队。
    let Some(_guard) = app.verify_locks().try_lock(&id) else {
        let mut r = AppError::new(
            StatusCode::CONFLICT,
            codes::VERIFY_IN_PROGRESS,
            "这个环境的 verify 正在进行，请等前一个返回后再试（并发 verify 会争抢同一台临时内核）",
        )
        .into_response();
        r.headers_mut()
            .insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
        return r;
    };
    let _profile_guard = crate::bundle_routes::window_lock(app.home(), &id)
        .lock_owned()
        .await;
    let win = match runtime::profile_window(&app, &id) {
        Ok(win) => win,
        Err(e) => return e.into_response(),
    };
    verify_with_budget(&app, &id, &win, VERIFY_BUDGET).await
}

/// 预算罩住**整个** verify（Go `context.WithTimeout(r.Context(), 90*time.Second)`）：
/// adopt / open、verify_session、收尾全部在内。原来只把 90s 罩在 verify_session 上，
/// `Manager::open` 之后的 connect_port / probe / inject / self-check / warm-up 串起来
/// 没有总上限 —— 一旦挂住，`_guard` 持有的 verify 锁就永远不释放，该窗口后续所有
/// verify 一直回 409 verify_in_progress，直到进程重启。
///
/// 超时分支要收两类临时内核，两类都不收就会留下占死 profile 的孤儿：
/// 1. 所有权**已经返回**的（`ephemeral_slot`）；
/// 2. 起核**进行中**就被超时打断、所有权没返回的（`WindowRuntime::pending_ownership`）。
async fn verify_with_budget(app: &SharedApp, id: &str, win: &Window, budget: Duration) -> Response {
    let ephemeral_slot: std::sync::Mutex<Option<RuntimeOwnership>> = std::sync::Mutex::new(None);
    let fut = verify_inner(app, id, win, &ephemeral_slot);
    match tokio::time::timeout(budget, fut).await {
        Ok(resp) => resp,
        Err(_) => {
            // (1) 所有权已返回的：只关自己写的记录。
            let own = {
                let mut g = ephemeral_slot
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                g.take()
            };
            if let Some(o) = own
                && o.owned
                && let Err(e) = app.runtime().close_owned(id, o).await
            {
                tracing::warn!("[whorl] verify {id}: 超时后回收临时内核返回: {e}");
            }
            // (2) 起核进行中就被超时打断的：所有权没返回，靠运行时的登记反查"这台是我这次起的"。
            if let Some(o) = app.runtime().pending_ownership(id)
                && o.owned
                && let Err(e) = app.runtime().close_owned(id, o).await
            {
                tracing::warn!("[whorl] verify {id}: 超时后回收起核中断的内核返回: {e}");
            }
            AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::VERIFY_FAILED,
                "context deadline exceeded",
            )
            .into_response()
        }
    }
}

/// 记下"本轮我起的临时内核"的所有权，供外层 90s 超时分支收尾。
fn record_ephemeral(slot: &std::sync::Mutex<Option<RuntimeOwnership>>, own: RuntimeOwnership) {
    let mut g = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *g = Some(own);
}

async fn verify_inner(
    app: &SharedApp,
    id: &str,
    win: &Window,
    ephemeral_slot: &std::sync::Mutex<Option<RuntimeOwnership>>,
) -> Response {
    let px = proxy_of_window(&app.store, win);
    if win.core_type == whorl_model::core_type::MINIBLINK {
        return AppError::new(
            StatusCode::CONFLICT,
            codes::CDP_UNAVAILABLE,
            "MiniBlink 无 CDP 读回通道，HTTP verify 无法做指纹读回比对；请在窗口内用检测页人工核对",
        )
        .into_response();
    }
    if !win.proxy_id.is_empty() && px.is_none() {
        return AppError::new(
            StatusCode::BAD_REQUEST,
            codes::INVALID_PROXY,
            format!(
                "窗口绑定的代理不存在: {}，拒绝无代理启动以防泄露真实 IP",
                win.proxy_id
            ),
        )
        .into_response();
    }
    let live = runtime::live_session(app, id).await;
    // 非调试模式下未运行窗口不允许临时起核：直接 409，不冷启动一个零 CDP 内核再关掉。
    if live.is_none() && !app.debug_cdp {
        return verify_cdp_unavailable();
    }
    // 运行中的生产零 CDP 会话没有调试端口：直接 409，不读回、不拨端口、不关别人的会话。
    if let Some(s) = &live
        && s.port == 0
    {
        return verify_cdp_unavailable();
    }
    if live.is_none()
        && app.strict_consistency_gate
        && let Some(response) = consistency_block(
            win,
            px.as_ref(),
            &whorl_consistency::AuditContext::default(),
        )
    {
        return response;
    }
    // verify 同样是"核对实际出口"：走和真 open 同一条网络链路。
    let net_state = app.store.network_state();
    let (res, net_err) = runtime::ensure_network_for(net_state.clone(), px.clone()).await;
    if let Some(err) = &net_err
        && (net_state.mode == whorl_model::network::RELAY || px.is_some())
    {
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::OPEN_FAILED,
            format!("网络链路未就绪，拒绝启动以防泄露真实 IP: {err}"),
        )
        .into_response();
    }

    // 允许新建临时内核时，起核前执行与 open_window 一致的归属地闸门（verify 无 ignoreRisk 参数）。
    let mut pending_baseline = None;
    if live.is_none() && win.ip_location_pause_switch && px.is_some() {
        let risk_res = crate::risk::risk_detect_with_timeout(app, win, px.as_ref()).await;
        if !risk_res.error.is_empty() {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::OPEN_FAILED,
                format!(
                    "出口归属地探测失败，已暂停打开以防泄露真实 IP: {}",
                    risk_res.error
                ),
            )
            .into_response();
        }
        pending_baseline = risk_res.pending_baseline;
        if !risk_res.baseline
            && let Some(w) = &risk_res.warning
        {
            return AppError::new(
                StatusCode::CONFLICT,
                codes::INVALID_PROXY,
                "出口归属地发生变化，已暂停打开",
            )
            .with("warning", w.clone())
            .into_response();
        }
    }

    let route = res.kernel_route();

    let mut ephemeral: Option<RuntimeOwnership> = None;
    let sess: SessionView = if let Some(s) = live {
        s
    } else if runtime::record_of(app, id).is_some() {
        // 先认领、再新建：有记录但接管不了 → 409，不新建第二个内核去撞 SingletonLock。
        let areq = AdoptRequest {
            window: win.clone(),
            proxy: px.clone(),
            headless: true,
            start_port: app.store.settings().start_port,
            route: Some(route.clone()),
            debug_cdp: app.debug_cdp,
        };
        match app.runtime().adopt_or_open(areq).await {
            Ok((s, own, _warn)) => {
                if own.owned {
                    record_ephemeral(ephemeral_slot, own);
                    ephemeral = Some(own);
                }
                s
            }
            Err(e) => {
                let code = if e.is_port_owner_mismatch() {
                    codes::PORT_OWNER_MISMATCH
                } else {
                    codes::ALREADY_RUNNING
                };
                return AppError::new(StatusCode::CONFLICT, code, e.message()).into_response();
            }
        }
    } else {
        let oreq = OpenRequest {
            window: win.clone(),
            proxy: px.clone(),
            headless: true,
            display: String::new(),
            start_port: app.store.settings().start_port,
            route: Some(route.clone()),
            debug_cdp: app.debug_cdp,
            enable_control: false,
            suppress_cleanup: false,
            no_activate: false,
            swiftshader: whorl_launcher::resolve_swiftshader(None),
            strict_consistency_gate: app.strict_consistency_gate,
        };
        match app.runtime().open(oreq).await {
            Ok(s) => {
                let own = RuntimeOwnership {
                    owned: true,
                    pid: s.pid,
                };
                record_ephemeral(ephemeral_slot, own);
                ephemeral = Some(own);
                s
            }
            Err(e) => {
                return AppError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    codes::OPEN_FAILED,
                    e.message(),
                )
                .into_response();
            }
        }
    };

    if let Some(baseline) = pending_baseline {
        baseline.commit();
    }
    // 认领/新建出来的会话同样是零 CDP（端口 0）：只回收本轮拥有的临时内核，再 409。
    if sess.port == 0 {
        let ephemeral_flag = ephemeral.is_some_and(|o| o.owned);
        if ephemeral_flag && let Err(e) = app.runtime().close(id).await {
            tracing::warn!("[whorl] verify {id}: 关闭零 CDP 临时内核返回: {e}");
        }
        if ephemeral_flag {
            let mut g = ephemeral_slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *g = None;
        }
        return verify_cdp_unavailable();
    }

    // 90s 上限（Go `context.WithTimeout(r.Context(), 90*time.Second)`）：只罩读回，收尾必走到。
    let actual_res =
        match tokio::time::timeout(Duration::from_secs(90), app.runtime().verify_session(id)).await
        {
            Ok(r) => r,
            Err(_) => Err(RuntimeError::Failed(
                "context deadline exceeded".to_string(),
            )),
        };

    // 只有"我新建的临时内核"才收尾关闭；复用别人的会话 / 已在本进程运行的实例绝不关。
    let ephemeral_flag = ephemeral.is_some_and(|o| o.owned);
    if ephemeral_flag && let Err(e) = app.runtime().close(id).await {
        tracing::warn!("[whorl] verify {id}: 关闭临时内核返回: {e}");
    }
    if ephemeral_flag {
        // 正常收尾已关掉临时内核：清空槽位，外层超时分支不会再重复关一次。
        let mut g = ephemeral_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *g = None;
    }

    let actual = match actual_res {
        Ok(a) => a,
        Err(e) => {
            let code = if e.is_port_owner_mismatch() {
                codes::PORT_OWNER_MISMATCH
            } else {
                codes::VERIFY_FAILED
            };
            let status = if e.is_port_owner_mismatch() {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            return AppError::new(status, code, e.message()).into_response();
        }
    };

    // Compare 内部走 fpgen.ExpectedOf(win, fp, …)：fp 只提供派生回落值。
    let fp = whorl_fpgen::from_window(win);
    // 出口时区取自当前代理记录（不是 open 时的快照）：verify 的意义是"现在这个环境对不对"。
    let cur_px = proxy_of_window(&app.store, win);
    let proxy_tz = cur_px.as_ref().map(|p| p.timezone.as_str()).unwrap_or("");
    let rows = whorl_launcher::compare_with_proxy(win, &fp, &actual, proxy_tz);
    let (pass, total) = whorl_launcher::count_hard(&rows);
    let fail = total.saturating_sub(pass);
    let sum = whorl_launcher::summarize(&rows);
    // 屏幕声明自洽性提醒：只提示、不进 fail、不改状态码；空数组而非 null。
    let warnings = whorl_fpgen::screen_warnings(win, &fp);
    let drift_warnings = whorl_kernel::kernel_drift_warnings(win, actual.native_persona.as_ref());
    let elapsed = whorl_model::now_millis().saturating_sub(sess.started_at);
    let _ = &px;
    let mut payload = json!({
        "windowId": id,
        "port": sess.port,
        "pid": sess.pid,
        "elapsed": elapsed,
        "rows": rows,
        "fail": fail,
        "hardFail": fail,
        "total": total,
        "summary": Value::Object(sum.map()),
        "warnings": warnings,
        "actual": actual,
        "ephemeral": ephemeral_flag,
        "network": Value::Object(net_view(&res, net_err.as_deref())),
    });
    if !drift_warnings.is_empty()
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert("kernelDriftWarnings".into(), json!(drift_warnings));
    }
    ok(&payload)
}

fn verify_cdp_unavailable() -> Response {
    AppError::new(
        StatusCode::CONFLICT,
        codes::CDP_UNAVAILABLE,
        format!(
            "{}HTTP verify 需要 CDP 读回指纹，需以调试模式（--debug-cdp）重新启动后再试，或改用 CLI `whorl verify`（自动以调试 CDP 起临时内核）",
            runtime::CDP_UNAVAILABLE_PREFIX
        ),
    )
    .into_response()
}

/// 让 `App` 在本模块内可见（仅类型引用；避免未使用导入告警）。
#[allow(dead_code)]
fn _app_marker(_: &App) {}

/// 让 `Proxy` 类型链接到文档（`PlanRequest::proxy`）。
#[allow(dead_code)]
fn _proxy_marker(_: Option<&Proxy>) {}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};

    use whorl_store::Store;

    use super::*;
    use crate::app::Config;
    use crate::runtime::{AdoptOk, BoxFuture, NoopRuntime, PlanView, WindowRuntime};

    const WINDOW_ID: &str = "w-verify";

    fn session_view(id: &str, pid: u32) -> SessionView {
        SessionView {
            window_id: id.to_string(),
            pid,
            port: 9399,
            version: "Chrome/1".to_string(),
            browser: "UA".to_string(),
            user_data_dir: String::new(),
            log_path: String::new(),
            args: Vec::new(),
            started_at: whorl_model::now_millis(),
            headless: true,
            injection_mode: "native".to_string(),
        }
    }

    fn app_with(rt: Arc<dyn WindowRuntime>) -> (tempfile::TempDir, SharedApp) {
        app_with_debug(rt, true)
    }

    fn app_with_debug(
        rt: Arc<dyn WindowRuntime>,
        debug_cdp: bool,
    ) -> (tempfile::TempDir, SharedApp) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store open");
        let key = store.ensure_api_key().expect("api key");
        let mut cfg = Config::new(store, key);
        cfg.kernel_path = "/x/chrome".to_string();
        cfg.runtime = Some(rt);
        cfg.debug_cdp = debug_cdp;
        cfg.preopen_locale_align = false;
        (dir, Arc::new(App::new(cfg)))
    }

    fn window_of(app: &App, id: &str) -> Window {
        let w = Window {
            id: id.to_string(),
            name: "verify".to_string(),
            ..Window::default()
        };
        app.store.add_window(w).expect("add_window")
    }

    /// 替身 A：内核**已经起了**、但所有权还没返回（等价于 90s 正好打在 `Manager::open` 里）。
    /// 起核登记在 `pending_ownership` 里，等超时分支来收。
    #[derive(Default)]
    struct StartCutOff {
        pending: Mutex<Option<RuntimeOwnership>>,
        closed: Mutex<Vec<(String, u32)>>,
        starts: AtomicUsize,
    }

    impl StartCutOff {
        fn note_start(&self) {
            self.starts.fetch_add(1, Ordering::SeqCst);
            let mut g = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            *g = Some(RuntimeOwnership {
                owned: true,
                pid: 4242,
            });
        }
    }

    impl WindowRuntime for StartCutOff {
        fn name(&self) -> &'static str {
            "start-cut-off"
        }
        fn session(&self, _window_id: &str) -> Option<SessionView> {
            None
        }
        fn list(&self) -> Vec<SessionView> {
            Vec::new()
        }
        fn open<'a>(
            &'a self,
            _req: OpenRequest,
        ) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
            self.note_start();
            Box::pin(std::future::pending::<Result<SessionView, RuntimeError>>())
        }
        fn adopt_or_open<'a>(
            &'a self,
            _req: AdoptRequest,
        ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
            self.note_start();
            Box::pin(std::future::pending::<Result<AdoptOk, RuntimeError>>())
        }
        fn close<'a>(&'a self, window_id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
            Box::pin(async move { Err(RuntimeError::WindowNotRunning(window_id.to_string())) })
        }
        fn close_owned<'a>(
            &'a self,
            window_id: &'a str,
            own: RuntimeOwnership,
        ) -> BoxFuture<'a, Result<(), RuntimeError>> {
            let mut g = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
            g.push((window_id.to_string(), own.pid));
            Box::pin(async { Ok(()) })
        }
        fn verify_session<'a>(
            &'a self,
            _window_id: &'a str,
        ) -> BoxFuture<'a, Result<whorl_launcher::Actual, RuntimeError>> {
            Box::pin(std::future::pending::<
                Result<whorl_launcher::Actual, RuntimeError>,
            >())
        }
        fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
            Err(RuntimeError::Failed("测试替身不规划".to_string()))
        }
        fn pending_ownership(&self, window_id: &str) -> Option<RuntimeOwnership> {
            if window_id != WINDOW_ID {
                return None;
            }
            let mut g = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            g.take()
        }
    }

    /// 替身 B：起核**已完成**、所有权已返回，但读回（`verify_session`）挂住。
    #[derive(Default)]
    struct OwnedThenHang {
        closed: Mutex<Vec<(String, u32)>>,
    }

    impl WindowRuntime for OwnedThenHang {
        fn name(&self) -> &'static str {
            "owned-then-hang"
        }
        fn session(&self, _window_id: &str) -> Option<SessionView> {
            None
        }
        fn list(&self) -> Vec<SessionView> {
            Vec::new()
        }
        fn open<'a>(
            &'a self,
            req: OpenRequest,
        ) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
            Box::pin(async move { Ok(session_view(&req.window.id, 5150)) })
        }
        fn adopt_or_open<'a>(
            &'a self,
            req: AdoptRequest,
        ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
            Box::pin(async move {
                let s = session_view(&req.window.id, 5150);
                Ok((
                    s,
                    RuntimeOwnership {
                        owned: true,
                        pid: 5150,
                    },
                    None,
                ))
            })
        }
        fn close<'a>(&'a self, window_id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
            Box::pin(async move { Err(RuntimeError::WindowNotRunning(window_id.to_string())) })
        }
        fn close_owned<'a>(
            &'a self,
            window_id: &'a str,
            own: RuntimeOwnership,
        ) -> BoxFuture<'a, Result<(), RuntimeError>> {
            let mut g = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
            g.push((window_id.to_string(), own.pid));
            Box::pin(async { Ok(()) })
        }
        fn verify_session<'a>(
            &'a self,
            _window_id: &'a str,
        ) -> BoxFuture<'a, Result<whorl_launcher::Actual, RuntimeError>> {
            Box::pin(std::future::pending::<
                Result<whorl_launcher::Actual, RuntimeError>,
            >())
        }
        fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
            Err(RuntimeError::Failed("测试替身不规划".to_string()))
        }
    }

    async fn body_json(resp: Response) -> Value {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("body");
        serde_json::from_slice(&bytes).expect("json")
    }

    /// verify 超时打在起核**进行中**：所有权没返回，但登记查得到 →
    /// 超时分支必须把这一台 `close_owned` 掉，不留孤儿。
    #[tokio::test]
    async fn verify_timeout_reclaims_kernel_whose_start_was_cut_off() {
        let rt = Arc::new(StartCutOff::default());
        let (_dir, app) = app_with(rt.clone());
        let win = window_of(&app, WINDOW_ID);

        let resp = verify_with_budget(&app, WINDOW_ID, &win, Duration::from_millis(200)).await;
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let v = body_json(resp).await;
        assert_eq!(v["error"]["code"], codes::VERIFY_FAILED);
        assert_eq!(v["error"]["message"], "context deadline exceeded");

        assert_eq!(rt.starts.load(Ordering::SeqCst), 1, "起核确实被调用过");
        let closed = rt.closed.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            *closed,
            vec![(WINDOW_ID.to_string(), 4242)],
            "起核中断的那台必须被 close_owned 收掉"
        );
        assert!(
            rt.pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_none(),
            "登记取走即摘表：不会重复回收"
        );
    }

    /// verify 超时打在读回阶段：所有权已返回 → 槽位那条路径照旧收掉临时内核。
    #[tokio::test]
    async fn verify_timeout_reclaims_kernel_whose_ownership_was_returned() {
        let rt = Arc::new(OwnedThenHang::default());
        let (_dir, app) = app_with(rt.clone());
        let win = window_of(&app, WINDOW_ID);

        let resp = verify_with_budget(&app, WINDOW_ID, &win, Duration::from_millis(200)).await;
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let v = body_json(resp).await;
        assert_eq!(v["error"]["code"], codes::VERIFY_FAILED);

        let closed = rt.closed.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            *closed,
            vec![(WINDOW_ID.to_string(), 5150)],
            "所有权已返回的那台由槽位路径收掉，且只收一次"
        );
    }

    #[tokio::test]
    async fn verify_stopped_window_without_debug_cdp_returns_409_without_start() {
        let rt = Arc::new(StartCutOff::default());
        let (_dir, app) = app_with_debug(rt.clone(), false);
        let win = window_of(&app, WINDOW_ID);

        let resp = verify_with_budget(&app, WINDOW_ID, &win, Duration::from_secs(5)).await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        let v = body_json(resp).await;
        assert_eq!(v["error"]["code"], codes::CDP_UNAVAILABLE);
        assert_eq!(
            rt.starts.load(Ordering::SeqCst),
            0,
            "零 CDP 不得冷启动临时内核"
        );
    }

    /// 没接运行时就没有可回收的登记（超时分支的第二条路径是空转）。
    #[tokio::test]
    async fn open_budget_timeout_reclaims_in_flight_kernel_via_close_owned() {
        let rt = Arc::new(StartCutOff::default());
        let (_dir, app) = app_with(rt.clone());
        let id = WINDOW_ID.to_string();
        let fut = app.runtime().open(OpenRequest {
            window: window_of(&app, &id),
            proxy: None,
            headless: true,
            display: String::new(),
            start_port: 9300,
            route: None,
            debug_cdp: false,
            enable_control: false,
            suppress_cleanup: false,
            no_activate: false,
            swiftshader: false,
            strict_consistency_gate: false,
        });
        let out = open_with_budget(&app, &id, Duration::from_millis(200), fut).await;
        assert!(out.is_err());
        let closed = rt.closed.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(*closed, vec![(id.clone(), 4242)]);
    }

    #[test]
    fn noop_runtime_reports_no_pending_ownership() {
        assert!(NoopRuntime.pending_ownership(WINDOW_ID).is_none());
    }

    #[test]
    fn headful_css_warning_is_explicit_for_leak_and_unknown() {
        assert_eq!(
            headful_css_warning(true, true),
            Some("有头模式屏幕几何与伪装值不一致：CSS @media 可读出真实分辨率")
        );
        assert_eq!(
            headful_css_warning(false, false),
            Some("有头模式 display 几何未知，无法确认 CSS @media 是否泄漏真实分辨率")
        );
        assert_eq!(headful_css_warning(false, true), None);
    }

    #[test]
    fn window_headless_overrides_global_but_follows_when_null() {
        let no_env = |_: &str| String::new();
        let ok_probe = |_: &str| true;
        let mut st = whorl_model::Settings {
            headless: true,
            display: ":101".to_string(),
            ..whorl_model::Settings::default()
        };

        assert!(resolve_mode_with(&st, None, "", &no_env, &ok_probe).headless);
        assert!(!resolve_mode_with(&st, Some(false), "", &no_env, &ok_probe).headless);

        st.headless = false;
        assert!(!resolve_mode_with(&st, None, "", &no_env, &ok_probe).headless);
        assert!(resolve_mode_with(&st, Some(true), "", &no_env, &ok_probe).headless);

        assert!(
            !resolve_mode_with(&st, Some(true), "DISPLAY_NATIVE", &no_env, &ok_probe).headless,
            "请求体显式 display 优先级最高"
        );

        let env_headful = |k: &str| match k {
            "WHORL_WINDOWS_HEADFUL" => "1".into(),
            "DISPLAY" => ":101".into(),
            _ => String::new(),
        };
        assert!(
            !resolve_mode_with(&st, Some(true), "", &env_headful, &ok_probe).headless,
            "会话级 WHORL_WINDOWS_HEADFUL=1 优先于窗口与全局设置"
        );
    }

    #[cfg(not(windows))]
    #[tokio::test(flavor = "current_thread")]
    async fn run_with_timeout_returns_stdout_on_success() {
        let res = run_with_timeout(
            "sh",
            &["-c", "printf 'dimensions: 1920x1080 pixels\\n'"],
            Duration::from_secs(2),
        )
        .await;
        assert_eq!(res, Some((true, "dimensions: 1920x1080 pixels\n".into())));
    }

    #[cfg(not(windows))]
    #[tokio::test(flavor = "current_thread")]
    async fn run_with_timeout_does_not_block_current_thread_and_kills_on_timeout() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let tmp = tempfile::tempdir().expect("tempdir");
        let pid_file = tmp.path().join("child.pid");
        let script = format!("echo $$ > '{}'; exec sleep 30", pid_file.display());

        let done = Arc::new(AtomicBool::new(false));
        let done_clone = Arc::clone(&done);
        let ticks = Arc::new(AtomicUsize::new(0));
        let ticks_clone = Arc::clone(&ticks);

        let ticker = tokio::spawn(async move {
            while !done_clone.load(Ordering::SeqCst) {
                ticks_clone.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });

        let res = run_with_timeout("sh", &["-c", &script], Duration::from_millis(120)).await;
        done.store(true, Ordering::SeqCst);
        let _ = ticker.await;

        assert_eq!(res, None, "超时子进程必须返回 None");
        assert!(
            ticks.load(Ordering::SeqCst) >= 4,
            "run_with_timeout 在单线程 Tokio 运行时上不应阻塞并发任务，实际 ticks={}",
            ticks.load(Ordering::SeqCst)
        );

        if let Ok(pid_str) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = pid_str.trim().parse::<i64>()
        {
            // 等待 tokio 后台回收被 kill_on_drop 终止的子进程。
            let mut alive = true;
            for _ in 0..20 {
                if !whorl_launcher::runtime::pid_alive(pid) {
                    alive = false;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(
                !alive,
                "超时的子进程 pid={pid} 必须被 kill_on_drop 终止并回收"
            );
        }
    }
}
