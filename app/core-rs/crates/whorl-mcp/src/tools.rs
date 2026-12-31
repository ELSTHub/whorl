//! MCP 工具集定义与执行（`pub(crate)`）：覆盖会话池、导航标签、页面感知交互、
//! Cookie/下载、代理风控与人机协同接管，共 21 个高频工具。
//!
//! 所有返回内容与错误文案在返回前统一经 `crate::redact` 过滤。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use serde_json::{Map, Value, json};
#[cfg(windows)]
use whorl_cdp::FallbackInputBackend;
use whorl_cdp::{CdpInputBackend, InputBackend};
use whorl_extctl::{ControlCommand, CookieItem, SnapshotNode, SnapshotResult, WaitCondition};
use whorl_launcher::handover::handover_to_headful_in_background;
use whorl_launcher::{Session, handover_to_headful, handover_to_headless};
use whorl_model::defaults::default_window_fingerprint;
use whorl_pool::{AcquireRequest, ProxyHealth, RiskTrigger};

use crate::protocol::{ContentBlock, JsonRpcError, ToolCallResult, ToolDef};
use crate::redact::{
    SafeProxyView, SafeWindowView, redact_json_with_secrets, redact_text_with_secrets,
};
use crate::service::{ActiveLeaseEntry, McpService, build_human_input};

const CONTROL_READY_WAIT: Duration = Duration::from_secs(5);
const DEFAULT_WAIT_TIMEOUT_MS: u64 = 15_000;
static EPH_SEED_SEQ: AtomicI64 = AtomicI64::new(1);

/// 紧凑工具规格表：每行 `name\tsession(0|1)\tfields_dsl\tdescription`。
/// `fields_dsl`: `key[*]:type`（`s`=string, `b`=boolean, `i`=integer, `o`=object, `e:a|b`=enum）。
const TOOL_SPEC_LINES: &str = "\
browser_list_windows\t0\t\tList windows with live running and lease status (credentials stripped).
browser_open\t0\twindowId:s,ephemeral:b,direct:b,country:s,headless:b,noActivate:b,proxyId:s,url:s,seed:i,screenPreset:s,webRtc:s,lang:s,timezone:s,cpu:i,memory:i,noise:b\tAcquire and open a managed browser session from the crawler pool. Set direct=true to skip proxy selection (incompatible with proxyId, country and bound proxies).
browser_close\t1\t\tClose and release an active browser session by leaseId or windowId.
browser_pool_stats\t0\t\tReturn pool concurrency, proxy health summary, and risk-paused windows.
browser_navigate\t1\turl*:s,newTab:b\tNavigate active tab (or new tab) to a URL.
browser_tabs\t1\taction*:e:list|new|activate|close,url:s,tabId:i\tManage tabs: list, new, activate, or close.
browser_wait\t1\tkind:e:load|selector|text|urlContains|ref,value:s,selector:s,text:s,urlContains:s,ref:s,timeoutMs:i\tWait for load, selector, text, urlContains, or ref.
browser_snapshot\t1\tmaxNodes:i\tCapture Markdown + JSON A11y/DOM snapshot with node count, truncation, and eN refs.
browser_click\t1\tref*:s,inputBackend:e:cdp|os|auto\tClick a snapshot ref element (e.g. e1) via trusted input (inputBackend: cdp pipe, os SendInput, or auto fallback).
browser_type\t1\tref*:s,text*:s,submit:b,inputBackend:e:cdp|os|auto\tType text into a snapshot ref element (optional Enter submit) via trusted input (inputBackend: cdp, os, or auto).
browser_press_key\t1\tkey*:s,inputBackend:e:cdp|os|auto\tSend a keyboard key press (e.g. Enter, Tab, Escape) via trusted input (inputBackend: cdp, os, or auto).
browser_hover\t1\tref*:s,inputBackend:e:cdp|os|auto\tHover a snapshot ref element (e.g. e1) with human-like mouse trajectory (inputBackend: cdp, os, or auto).
browser_scroll\t1\tdeltaX:n,deltaY:n,x:n,y:n,ref:s,inputBackend:e:cdp|os|auto\tScroll by deltaX/deltaY CSS pixels via trusted wheel events (optional x,y, ref, inputBackend).
browser_mouse_move\t1\tx*:n,y*:n,inputBackend:e:cdp|os|auto\tMove cursor smoothly to viewport coordinates (x, y) via trusted input.
browser_screenshot\t1\tfullPage:b\tCapture a PNG screenshot of the active tab as a base64 image block.
browser_cookies\t1\taction*:e:get|set|delete,url:s,name:s,cookie:o\tRead, set, or delete browser cookies (get | set | delete).
browser_downloads\t1\t\tList recent browser downloads for the session.
proxy_list_health\t0\tcountry:s\tList configured proxies merged with live health (passwords stripped).
proxy_rotate\t1\ttrigger:e:captcha|httpStatus|proxyOffline|timeout|other,status:i,reason:s\tReport risk trigger on an active lease, cool down proxy, and rotate.
browser_handover_human\t1\tnoActivate:b\tSwitch to a visible window on the same profile. Set noActivate to true to start minimized.
browser_handover_resume\t1\t\tSwitch headful session back to headless mode on the same profile.";

fn build_schema(with_session: bool, dsl: &str) -> Value {
    let mut props = Map::new();
    let mut required: Vec<&str> = Vec::new();
    if with_session {
        props.insert("leaseId".into(), json!({ "type": "string" }));
        props.insert("windowId".into(), json!({ "type": "string" }));
    }
    for entry in dsl.split(',').filter(|s| !s.is_empty()) {
        let Some((raw_key, ty)) = entry.split_once(':') else {
            continue;
        };
        let (key, is_req) = raw_key
            .strip_suffix('*')
            .map_or((raw_key, false), |k| (k, true));
        if is_req {
            required.push(key);
        }
        let field = if let Some(variants) = ty.strip_prefix("e:") {
            json!({ "type": "string", "enum": variants.split('|').collect::<Vec<_>>() })
        } else {
            let t = match ty {
                "b" => "boolean",
                "i" => "integer",
                "n" => "number",
                "o" => "object",
                _ => "string",
            };
            json!({ "type": t })
        };
        props.insert(key.to_string(), field);
    }
    let mut schema = Map::new();
    schema.insert("type".into(), json!("object"));
    schema.insert("properties".into(), Value::Object(props));
    if !required.is_empty() {
        schema.insert("required".into(), json!(required));
    }
    Value::Object(schema)
}

/// 返回全部已注册的 21 个 MCP 工具定义。
pub(crate) fn tool_definitions() -> Vec<ToolDef> {
    TOOL_SPEC_LINES
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let name = parts.next()?;
            let with_session = parts.next()? == "1";
            let dsl = parts.next()?;
            let desc = parts.next()?;
            Some(ToolDef {
                name: name.into(),
                description: desc.into(),
                input_schema: build_schema(with_session, dsl),
            })
        })
        .collect()
}

/// 执行指定的 MCP 工具并对输出与错误统一脱敏。
pub(crate) async fn call_tool(
    service: &McpService,
    name: &str,
    args: &Value,
    secrets: &[String],
) -> Result<ToolCallResult, JsonRpcError> {
    let outcome: Result<ToolCallResult, String> = match name {
        "browser_list_windows" => Ok(exec_list_windows(service, secrets)),
        "browser_open" => exec_open(service, args).await,
        "browser_close" => exec_close(service, args).await,
        "browser_pool_stats" => Ok(exec_pool_stats(service)),
        "browser_navigate" => exec_navigate(service, args).await,
        "browser_tabs" => exec_tabs(service, args).await,
        "browser_wait" => exec_wait(service, args).await,
        "browser_snapshot" => exec_snapshot(service, args, secrets).await,
        "browser_click" => exec_click(service, args).await,
        "browser_type" => exec_type(service, args).await,
        "browser_press_key" => exec_press_key(service, args).await,
        "browser_hover" => exec_hover(service, args).await,
        "browser_scroll" => exec_scroll(service, args).await,
        "browser_mouse_move" => exec_mouse_move(service, args).await,
        "browser_screenshot" => exec_screenshot(service, args).await,
        "browser_cookies" => exec_cookies(service, args).await,
        "browser_downloads" => exec_downloads(service, args).await,
        "proxy_list_health" => Ok(exec_proxy_list_health(service, args, secrets)),
        "proxy_rotate" => exec_proxy_rotate(service, args).await,
        "browser_handover_human" => exec_handover(service, args, false).await,
        "browser_handover_resume" => exec_handover(service, args, true).await,
        _ => {
            return Err(JsonRpcError::invalid_params(redact_text_with_secrets(
                &format!("unknown tool: {name}"),
                secrets,
            )));
        }
    };
    let mut res = match outcome {
        Ok(r) => r,
        Err(msg) => ToolCallResult::error_text(redact_text_with_secrets(&msg, secrets)),
    };
    for block in &mut res.content {
        if let ContentBlock::Text { text } = block {
            if let Ok(mut parsed) = serde_json::from_str::<Value>(text) {
                redact_json_with_secrets(&mut parsed, secrets);
                if let Ok(s) = serde_json::to_string_pretty(&parsed) {
                    *text = s;
                    continue;
                }
            }
            *text = redact_text_with_secrets(text, secrets);
        }
    }
    Ok(res)
}

fn ok_json(v: Value) -> ToolCallResult {
    ToolCallResult::ok_text(serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into()))
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn arg_bool(args: &Value, key: &str) -> Option<bool> {
    args.get(key).and_then(Value::as_bool)
}

fn resolve_session(
    service: &McpService,
    args: &Value,
) -> Result<(Option<String>, Session), String> {
    let leases = service.lock_leases();
    if let Some(lid) = arg_str(args, "leaseId") {
        let entry = leases
            .get(lid)
            .ok_or_else(|| format!("lease not found: {lid}"))?;
        return Ok((Some(lid.to_string()), entry.pooled.session.clone()));
    }
    if let Some(wid) = arg_str(args, "windowId") {
        if let Some((lid, entry)) = leases.iter().find(|(_, e)| e.pooled.window_id == wid) {
            return Ok((Some(lid.clone()), entry.pooled.session.clone()));
        }
        drop(leases);
        return service
            .manager
            .live_session(wid)
            .map(|s| (None, s))
            .ok_or_else(|| format!("window is not running: {wid}"));
    }
    Err("missing required parameter: leaseId or windowId".into())
}

async fn resolve_ctl(
    service: &McpService,
    args: &Value,
) -> Result<Arc<whorl_extctl::Server>, String> {
    let (_, session) = resolve_session(service, args)?;
    let ctl = session
        .ext_ctl()
        .ok_or("control plane extension is not enabled for this session")?;
    if !ctl.is_control_connected() {
        ctl.wait_control_ready(CONTROL_READY_WAIT)
            .await
            .map_err(|e| format!("control plane not ready: {e}"))?;
    }
    Ok(ctl)
}

/// 尝试拿 `ext_ctl`（不等待其连接就绪；仅 `locate_ref` 等辅助调用使用）。
async fn resolve_ctl_optional(
    service: &McpService,
    args: &Value,
) -> Result<Option<Arc<whorl_extctl::Server>>, String> {
    let (_, session) = resolve_session(service, args)?;
    Ok(session.ext_ctl())
}

fn human_rect(rect: whorl_extctl::ElementRect) -> whorl_cdp::Rect {
    whorl_cdp::Rect {
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
    }
}

/// 解析当前调用对应的 `HumanInput`：优先复用租约中缓存的实例以保持光标位置连贯。
fn resolve_human_input(service: &McpService, args: &Value) -> Option<Arc<whorl_cdp::HumanInput>> {
    let leases = service.lock_leases();
    if let Some(lid) = arg_str(args, "leaseId") {
        if let Some(entry) = leases.get(lid) {
            if let Some(hi) = &entry.human_input {
                return Some(Arc::clone(hi));
            }
            let wid = entry.pooled.window_id.clone();
            drop(leases);
            return service
                .manager
                .session(&wid)
                .and_then(|s| build_human_input(&s));
        }
        return None;
    }
    if let Some(wid) = arg_str(args, "windowId") {
        if let Some((_, entry)) = leases.iter().find(|(_, e)| e.pooled.window_id == wid)
            && let Some(hi) = &entry.human_input
        {
            return Some(Arc::clone(hi));
        }
        drop(leases);
        return service
            .manager
            .session(wid)
            .and_then(|s| build_human_input(&s));
    }
    None
}

/// 解析 `inputBackend` 参数并构造对应输入后端（默认 `cdp`；`os` 走系统 SendInput；`auto` 优先 OS 失败回退 CDP）。
fn resolve_input_backend(
    service: &McpService,
    args: &Value,
) -> Result<Option<Arc<dyn InputBackend>>, String> {
    let mode = arg_str(args, "inputBackend").unwrap_or("cdp");
    if !matches!(mode, "cdp" | "os" | "auto") {
        return Err(format!(
            "invalid inputBackend: {mode} (expected cdp|os|auto)"
        ));
    }
    let Some(hi) = resolve_human_input(service, args) else {
        return Ok(None);
    };
    let cdp_backend: Arc<dyn InputBackend> = Arc::new(CdpInputBackend::new(hi));
    if mode == "cdp" {
        return Ok(Some(cdp_backend));
    }

    #[cfg(windows)]
    {
        let (_, session) = resolve_session(service, args)?;
        if session.headless {
            return Err("inputBackend=os requires a headful session".into());
        }
        let pid = session.pid;
        let origin_provider: whorl_cdp::ViewportOriginProvider = Arc::new(move || {
            Box::pin(async move {
                whorl_cdp::windows_render_viewport_origin(pid, 0.0).ok_or_else(|| {
                    format!("cannot resolve render viewport origin for browser pid {pid}")
                })
            })
        });
        let os_backend: Arc<dyn InputBackend> =
            Arc::new(whorl_cdp::OsInputBackend::new(pid, origin_provider));
        if mode == "os" {
            return Ok(Some(os_backend));
        }
        Ok(Some(Arc::new(FallbackInputBackend {
            primary: os_backend,
            fallback: cdp_backend,
        })))
    }
    #[cfg(not(windows))]
    {
        if mode == "os" {
            return Err("inputBackend=os is currently supported on Windows only".into());
        }
        Ok(Some(cdp_backend))
    }
}

fn exec_list_windows(service: &McpService, secrets: &[String]) -> ToolCallResult {
    let windows = service.store.list_windows();
    let leases = service.lock_leases();
    let by_win: HashMap<&str, &str> = leases
        .iter()
        .map(|(lid, e)| (e.pooled.window_id.as_str(), lid.as_str()))
        .collect();
    let items: Vec<SafeWindowView> = windows
        .iter()
        .map(|w| {
            let lid = by_win.get(w.id.as_str()).map(|s| (*s).to_string());
            let running = lid.is_some() || service.manager.live_session(&w.id).is_some();
            SafeWindowView::from_window(w, running, lid, secrets)
        })
        .collect();
    ok_json(json!({ "windows": items, "count": items.len() }))
}

async fn exec_open(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let mut window = if let Some(wid) = arg_str(args, "windowId") {
        service
            .store
            .get_window(wid)
            .ok_or_else(|| format!("window not found: {wid}"))?
    } else {
        let mut w = default_window_fingerprint("");
        let id = whorl_model::new_id("eph")
            .unwrap_or_else(|_| format!("eph_{}", whorl_model::now_millis()));
        w.id = id.clone();
        w.name = id;
        let seq = EPH_SEED_SEQ.fetch_add(1, Ordering::Relaxed);
        let seed = args
            .get("seed")
            .and_then(Value::as_i64)
            .filter(|&s| s != 0)
            .unwrap_or_else(|| {
                whorl_model::now_millis().wrapping_add(seq.wrapping_mul(1_000_003)) & 0x7fff_ffff
            })
            .max(1);
        let fp = whorl_fpgen::generate(&w.os_type, seed);
        whorl_fpgen::apply(&mut w, &fp);
        w.normalize_defaults();
        w
    };
    let direct = match args.get("direct") {
        None => false,
        Some(Value::Bool(value)) => *value,
        _ => return Err("direct must be a boolean".into()),
    };
    if direct
        && (!window.proxy_id.is_empty()
            || ["proxyId", "country", "countryCode"]
                .iter()
                .any(|key| arg_str(args, key).is_some()))
    {
        return Err("direct cannot be combined with a bound proxy, proxyId or country".into());
    }
    let locked_window = (arg_str(args, "windowId").is_some()
        && service.store.settings().lock_proxy_fingerprint())
    .then(|| window.clone());
    if let Some(sp) = arg_str(args, "screenPreset") {
        window.screen_preset = Some(sp.to_string());
    }
    if let Some(wr) = arg_str(args, "webRtc") {
        window.web_rtc = wr.to_string();
    }
    if let Some(lang) = arg_str(args, "lang") {
        window.language_view = lang.to_string();
        window.language_manual = true;
    }
    if let Some(tz) = arg_str(args, "timezone") {
        window.timezone = tz.to_string();
        window.timezone_manual = true;
    }
    if let Some(cpu) = args.get("cpu").and_then(Value::as_i64).filter(|&v| v > 0) {
        window.device_cpu = cpu;
    }
    if let Some(mem) = args
        .get("memory")
        .and_then(Value::as_i64)
        .filter(|&v| v > 0)
    {
        window.device_memory = mem;
    }
    if let Some(noise) = arg_bool(args, "noise") {
        window.fingerprint_noise = noise;
    }
    if let Some(url) = arg_str(args, "url") {
        window.startup_url = url.to_string();
    }
    if let Some(original) = locked_window.as_ref() {
        use whorl_model::lock as lock_guard;
        if arg_str(args, "proxyId").is_some_and(|id| id != original.proxy_id) {
            return Err(lock_guard::PROXY_LOCK_MESSAGE.to_string());
        }
        if lock_guard::fingerprint_changed(original, &window) {
            return Err(lock_guard::FINGERPRINT_LOCK_MESSAGE.to_string());
        }
    }
    if let Err(e) = window.validate() {
        return Err(format!("invalid window options: {e}"));
    }
    let window_snapshot = window.clone();
    let proxy = if let Some(pid) = arg_str(args, "proxyId") {
        Some(
            service
                .store
                .get_proxy(pid)
                .ok_or_else(|| format!("proxy not found: {pid}"))?,
        )
    } else if !window.proxy_id.is_empty() {
        service.store.get_proxy(&window.proxy_id)
    } else {
        None
    };
    let mut req = AcquireRequest::new(window);
    req.proxy = proxy;
    req.direct = direct;
    req.country_code = arg_str(args, "country")
        .or_else(|| arg_str(args, "countryCode"))
        .map(str::to_string);
    req.ephemeral =
        arg_bool(args, "ephemeral").or_else(|| arg_str(args, "windowId").is_none().then_some(true));
    req.headless = arg_bool(args, "headless");
    req.no_activate = arg_bool(args, "noActivate").unwrap_or(false);
    req.enable_control = true;

    let pooled = service
        .pool
        .acquire(req)
        .await
        .map_err(|e| format!("acquire browser session failed: {e}"))?;
    let summary = json!({
        "leaseId": pooled.lease_id,
        "windowId": pooled.window_id,
        "seed": window_snapshot.seed,
        "proxyId": pooled.proxy_id,
        "country": pooled.country,
        "headless": pooled.session.headless,
        "ephemeral": pooled.ephemeral_dir.is_some(),
        "pid": pooled.session.pid,
        "acquiredAt": pooled.acquired_at,
    });
    let hi = build_human_input(&pooled.session);
    let mut snap_win = window_snapshot;
    snap_win.id = pooled.window_id.clone();
    service.lock_leases().insert(
        pooled.lease_id.clone(),
        ActiveLeaseEntry {
            window: snap_win,
            pooled,
            human_input: hi,
        },
    );
    Ok(ok_json(summary))
}

async fn exec_close(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let target = {
        let mut leases = service.lock_leases();
        if let Some(lid) = arg_str(args, "leaseId") {
            leases
                .remove(lid)
                .map(|e| (lid.to_string(), e.pooled.window_id))
        } else if let Some(wid) = arg_str(args, "windowId") {
            let key = leases
                .iter()
                .find(|(_, e)| e.pooled.window_id == wid)
                .map(|(k, _)| k.clone());
            key.and_then(|k| leases.remove(&k).map(|e| (k, e.pooled.window_id)))
        } else {
            return Err("missing required parameter: leaseId or windowId".into());
        }
    };
    if let Some((lease_id, window_id)) = target {
        service
            .pool
            .release(&lease_id)
            .await
            .map_err(|e| format!("release lease failed: {e}"))?;
        return Ok(ok_json(
            json!({ "closed": true, "leaseId": lease_id, "windowId": window_id }),
        ));
    }
    if let Some(wid) = arg_str(args, "windowId") {
        service
            .manager
            .close(wid)
            .await
            .map_err(|e| format!("close window failed: {e}"))?;
        return Ok(ok_json(json!({ "closed": true, "windowId": wid })));
    }
    Err("lease or running window not found".into())
}

fn exec_pool_stats(service: &McpService) -> ToolCallResult {
    let paused: Vec<Value> = service
        .pool
        .paused_windows()
        .into_iter()
        .map(|(wid, trigger, at)| json!({ "windowId": wid, "trigger": trigger, "pausedAt": at }))
        .collect();
    ok_json(json!({
        "stats": service.pool.stats(),
        "activeLeases": service.lock_leases().len(),
        "pausedWindows": paused,
    }))
}

async fn exec_navigate(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let url = arg_str(args, "url").ok_or("missing required parameter: url")?;
    let new_tab = arg_bool(args, "newTab").unwrap_or(false);
    let ctl = resolve_ctl(service, args)
        .await
        .map_err(|e| format!("{e} (target url: {url})"))?;
    if new_tab {
        ctl.send_command(ControlCommand::Navigate {
            url: url.into(),
            new_tab: true,
        })
        .await
        .map_err(|e| format!("navigate failed for {url}: {e}"))?;
    } else {
        ctl.navigate(url)
            .await
            .map_err(|e| format!("navigate failed for {url}: {e}"))?;
    }
    Ok(ok_json(
        json!({ "ok": true, "url": url, "newTab": new_tab }),
    ))
}

async fn exec_tabs(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let action = arg_str(args, "action").ok_or("missing required parameter: action")?;
    let ctl = resolve_ctl(service, args).await?;
    match action {
        "list" => Ok(ok_json(
            json!({ "tabs": ctl.tabs_list().await.map_err(|e| e.to_string())? }),
        )),
        "new" => {
            let tab = ctl
                .tab_new(arg_str(args, "url").unwrap_or("about:blank"))
                .await
                .map_err(|e| e.to_string())?;
            Ok(ok_json(json!({ "tab": tab })))
        }
        "activate" | "close" => {
            let id = args
                .get("tabId")
                .and_then(Value::as_i64)
                .ok_or("missing required parameter: tabId")?;
            if action == "activate" {
                ctl.tab_activate(id).await.map_err(|e| e.to_string())?;
            } else {
                ctl.tab_close(id).await.map_err(|e| e.to_string())?;
            }
            Ok(ok_json(json!({ "ok": true, "tabId": id })))
        }
        other => Err(format!("unsupported tabs action: {other}")),
    }
}

async fn exec_wait(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let cond = parse_wait_condition(args)?;
    let timeout_ms = args
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_WAIT_TIMEOUT_MS);
    let ctl = resolve_ctl(service, args).await?;
    ctl.wait_for(cond.clone(), Duration::from_millis(timeout_ms))
        .await
        .map_err(|e| format!("wait failed: {e}"))?;
    Ok(ok_json(
        json!({ "ok": true, "condition": cond, "timeoutMs": timeout_ms }),
    ))
}

fn parse_wait_condition(args: &Value) -> Result<WaitCondition, String> {
    let pick = |k: &str| {
        arg_str(args, "value")
            .or_else(|| arg_str(args, k))
            .map(str::to_string)
            .ok_or_else(|| format!("missing {k}"))
    };
    match arg_str(args, "kind").or_else(|| arg_str(args, "type")) {
        Some("load") => Ok(WaitCondition::Load),
        Some("selector") => Ok(WaitCondition::Selector {
            selector: pick("selector")?,
        }),
        Some("text") => Ok(WaitCondition::Text {
            text: pick("text")?,
        }),
        Some("urlContains") => Ok(WaitCondition::UrlContains {
            pattern: pick("urlContains")?,
        }),
        Some("ref") => Ok(WaitCondition::Ref {
            ref_id: pick("ref")?,
        }),
        Some(other) => Err(format!("unsupported wait kind: {other}")),
        None => {
            if let Some(s) = arg_str(args, "selector") {
                return Ok(WaitCondition::Selector { selector: s.into() });
            }
            if let Some(t) = arg_str(args, "text") {
                return Ok(WaitCondition::Text { text: t.into() });
            }
            if let Some(u) = arg_str(args, "urlContains") {
                return Ok(WaitCondition::UrlContains { pattern: u.into() });
            }
            if let Some(r) = arg_str(args, "ref") {
                return Ok(WaitCondition::Ref { ref_id: r.into() });
            }
            Ok(WaitCondition::Load)
        }
    }
}

fn collect_snapshot_refs(nodes: &[SnapshotNode], out: &mut Map<String, Value>) {
    for n in nodes {
        if let Some(ref_id) = &n.r#ref {
            out.insert(
                ref_id.clone(),
                json!({ "role": n.role, "name": n.name, "tag": n.tag, "disabled": n.disabled }),
            );
        }
        collect_snapshot_refs(&n.children, out);
    }
}

async fn exec_snapshot(
    service: &McpService,
    args: &Value,
    secrets: &[String],
) -> Result<ToolCallResult, String> {
    let ctl = resolve_ctl(service, args).await?;
    let max_nodes = args
        .get("maxNodes")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let snap: SnapshotResult = if max_nodes.is_some() {
        let v = ctl
            .send_command(ControlCommand::Snapshot { max_nodes })
            .await
            .map_err(|e| format!("snapshot failed: {e}"))?;
        serde_json::from_value(v).map_err(|e| format!("decode snapshot failed: {e}"))?
    } else {
        ctl.snapshot()
            .await
            .map_err(|e| format!("snapshot failed: {e}"))?
    };
    let mut refs = Map::new();
    collect_snapshot_refs(&snap.tree, &mut refs);
    let md = if snap.markdown.starts_with("# ") {
        redact_text_with_secrets(&snap.markdown, secrets)
    } else {
        format!(
            "# {}\nURL: {}\n\n{}",
            redact_text_with_secrets(&snap.title, secrets),
            redact_text_with_secrets(&snap.url, secrets),
            redact_text_with_secrets(&snap.markdown, secrets)
        )
    };
    let meta = json!({
        "url": snap.url,
        "title": snap.title,
        "nodeCount": snap.node_count,
        "truncated": snap.truncated,
        "refs": Value::Object(refs),
    });
    let meta_text = serde_json::to_string_pretty(&meta).unwrap_or_else(|_| "{}".into());
    Ok(ToolCallResult::ok_blocks(vec![
        ContentBlock::text(md),
        ContentBlock::text(meta_text),
    ]))
}

async fn exec_click(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let ref_id = arg_str(args, "ref")
        .or_else(|| arg_str(args, "refId"))
        .ok_or("missing required parameter: ref")?;
    if let Some(backend) = resolve_input_backend(service, args)? {
        let ctl = resolve_ctl_optional(service, args)
            .await?
            .ok_or("control plane extension is not enabled for this session")?;
        let loc = ctl
            .locate_ref(ref_id)
            .await
            .map_err(|e| format!("locate_ref failed: {e}"))?;
        let pt = backend
            .click_rect(human_rect(loc.rect))
            .await
            .map_err(|e| format!("click failed: {e}"))?;
        return Ok(ok_json(
            json!({ "ok": true, "ref": ref_id, "trusted": true, "backend": backend.backend_name(), "x": pt.x, "y": pt.y }),
        ));
    }
    resolve_ctl(service, args)
        .await?
        .click_ref(ref_id)
        .await
        .map_err(|e| format!("click failed: {e}"))?;
    Ok(ok_json(
        json!({ "ok": true, "ref": ref_id, "trusted": false }),
    ))
}

async fn exec_type(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let ref_id = arg_str(args, "ref")
        .or_else(|| arg_str(args, "refId"))
        .ok_or("missing required parameter: ref")?;
    let text = args
        .get("text")
        .and_then(Value::as_str)
        .ok_or("missing required parameter: text")?;
    let submit = arg_bool(args, "submit").unwrap_or(false);
    if let Some(backend) = resolve_input_backend(service, args)? {
        let ctl = resolve_ctl_optional(service, args)
            .await?
            .ok_or("control plane extension is not enabled for this session")?;
        let loc = ctl
            .locate_ref(ref_id)
            .await
            .map_err(|e| format!("locate_ref failed: {e}"))?;
        backend
            .click_rect(human_rect(loc.rect))
            .await
            .map_err(|e| format!("focus click failed: {e}"))?;
        backend
            .type_text(text)
            .await
            .map_err(|e| format!("type failed: {e}"))?;
        if submit {
            backend
                .press_key("Enter")
                .await
                .map_err(|e| format!("submit Enter failed: {e}"))?;
        }
        return Ok(ok_json(
            json!({ "ok": true, "ref": ref_id, "submitted": submit, "trusted": true, "backend": backend.backend_name() }),
        ));
    }
    let ctl = resolve_ctl(service, args).await?;
    ctl.type_ref(ref_id, text)
        .await
        .map_err(|e| format!("type failed: {e}"))?;
    if submit {
        ctl.press_key("Enter")
            .await
            .map_err(|e| format!("submit Enter failed: {e}"))?;
    }
    Ok(ok_json(
        json!({ "ok": true, "ref": ref_id, "submitted": submit, "trusted": false }),
    ))
}

async fn exec_press_key(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let key = arg_str(args, "key").ok_or("missing required parameter: key")?;
    if let Some(backend) = resolve_input_backend(service, args)? {
        resolve_session(service, args)?;
        backend
            .press_key(key)
            .await
            .map_err(|e| format!("press_key failed: {e}"))?;
        return Ok(ok_json(
            json!({ "ok": true, "key": key, "trusted": true, "backend": backend.backend_name() }),
        ));
    }
    resolve_ctl(service, args)
        .await?
        .press_key(key)
        .await
        .map_err(|e| format!("press_key failed: {e}"))?;
    Ok(ok_json(json!({ "ok": true, "key": key, "trusted": false })))
}

async fn exec_hover(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let ref_id = arg_str(args, "ref")
        .or_else(|| arg_str(args, "refId"))
        .ok_or("missing required parameter: ref")?;
    if let Some(backend) = resolve_input_backend(service, args)? {
        let ctl = resolve_ctl_optional(service, args)
            .await?
            .ok_or("control plane extension is not enabled for this session")?;
        let loc = ctl
            .locate_ref(ref_id)
            .await
            .map_err(|e| format!("locate_ref failed: {e}"))?;
        let pt = backend
            .hover_rect(human_rect(loc.rect))
            .await
            .map_err(|e| format!("hover failed: {e}"))?;
        return Ok(ok_json(
            json!({ "ok": true, "ref": ref_id, "trusted": true, "backend": backend.backend_name(), "x": pt.x, "y": pt.y }),
        ));
    }
    resolve_ctl(service, args)
        .await?
        .hover_ref(ref_id)
        .await
        .map_err(|e| format!("hover failed: {e}"))?;
    Ok(ok_json(
        json!({ "ok": true, "ref": ref_id, "trusted": false }),
    ))
}

async fn exec_scroll(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let delta_x = args.get("deltaX").and_then(Value::as_f64).unwrap_or(0.0);
    let delta_y = args.get("deltaY").and_then(Value::as_f64).unwrap_or(0.0);
    if let Some(backend) = resolve_input_backend(service, args)? {
        let at = if let (Some(x), Some(y)) = (
            args.get("x").and_then(Value::as_f64),
            args.get("y").and_then(Value::as_f64),
        ) {
            Some(whorl_cdp::Point { x, y })
        } else if let Some(ref_id) = arg_str(args, "ref").or_else(|| arg_str(args, "refId")) {
            let ctl = resolve_ctl_optional(service, args)
                .await?
                .ok_or("control plane extension is not enabled for this session")?;
            let loc = ctl
                .locate_ref(ref_id)
                .await
                .map_err(|e| format!("locate_ref failed: {e}"))?;
            Some(whorl_cdp::Point {
                x: loc.rect.left + loc.rect.width * 0.5,
                y: loc.rect.top + loc.rect.height * 0.5,
            })
        } else {
            None
        };
        backend
            .scroll(delta_x, delta_y, at)
            .await
            .map_err(|e| format!("scroll failed: {e}"))?;
        return Ok(ok_json(
            json!({ "ok": true, "deltaX": delta_x, "deltaY": delta_y, "trusted": true, "backend": backend.backend_name() }),
        ));
    }
    resolve_ctl(service, args)
        .await?
        .scroll(delta_x, delta_y)
        .await
        .map_err(|e| format!("scroll failed: {e}"))?;
    Ok(ok_json(json!({
        "ok": true,
        "deltaX": delta_x,
        "deltaY": delta_y,
        "trusted": false,
    })))
}

async fn exec_mouse_move(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let x = args
        .get("x")
        .and_then(Value::as_f64)
        .ok_or("missing required parameter: x")?;
    let y = args
        .get("y")
        .and_then(Value::as_f64)
        .ok_or("missing required parameter: y")?;
    let backend = resolve_input_backend(service, args)?
        .ok_or("browser_mouse_move requires an active session with control pipe CDP (pipe_cdp) or an OS input session")?;
    resolve_session(service, args)?;
    let pt = backend
        .move_to(whorl_cdp::Point { x, y })
        .await
        .map_err(|e| format!("mouse_move failed: {e}"))?;
    Ok(ok_json(
        json!({ "ok": true, "x": pt.x, "y": pt.y, "trusted": true, "backend": backend.backend_name() }),
    ))
}

async fn exec_screenshot(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let ctl = resolve_ctl(service, args).await?;
    let raw = if arg_bool(args, "fullPage").unwrap_or(false) {
        let v = ctl
            .send_command(ControlCommand::Screenshot { full_page: true })
            .await
            .map_err(|e| format!("screenshot failed: {e}"))?;
        v.as_str()
            .or_else(|| v.get("data").and_then(Value::as_str))
            .or_else(|| v.get("base64").and_then(Value::as_str))
            .ok_or("invalid screenshot payload")?
            .to_string()
    } else {
        ctl.screenshot()
            .await
            .map_err(|e| format!("screenshot failed: {e}"))?
    };
    Ok(ToolCallResult::ok_image(
        raw.strip_prefix("data:image/png;base64,").unwrap_or(&raw),
        "image/png",
    ))
}

async fn exec_cookies(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let action = arg_str(args, "action").ok_or("missing required parameter: action")?;
    let ctl = resolve_ctl(service, args).await?;
    match action {
        "get" => Ok(ok_json(
            json!({ "cookies": ctl.cookies_get(arg_str(args, "url")).await.map_err(|e| e.to_string())? }),
        )),
        "set" => {
            let c: CookieItem =
                serde_json::from_value(args.get("cookie").cloned().unwrap_or_else(|| args.clone()))
                    .map_err(|e| format!("invalid cookie object: {e}"))?;
            ctl.cookies_set(c).await.map_err(|e| e.to_string())?;
            Ok(ok_json(json!({ "ok": true })))
        }
        "delete" => {
            let name = arg_str(args, "name").ok_or("missing required parameter: name")?;
            let url = arg_str(args, "url").ok_or("missing required parameter: url")?;
            ctl.cookies_delete(name, url)
                .await
                .map_err(|e| e.to_string())?;
            Ok(ok_json(json!({ "ok": true, "name": name, "url": url })))
        }
        other => Err(format!("unsupported cookies action: {other}")),
    }
}

async fn exec_downloads(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    let ctl = resolve_ctl(service, args).await?;
    Ok(ok_json(
        json!({ "downloads": ctl.downloads_list().await.map_err(|e| e.to_string())? }),
    ))
}

fn exec_proxy_list_health(
    service: &McpService,
    args: &Value,
    secrets: &[String],
) -> ToolCallResult {
    let country = arg_str(args, "country").map(str::to_ascii_uppercase);
    let proxies = service.store.list_proxies();
    let health = service.pool.proxy_health_list();
    let map: HashMap<&str, &ProxyHealth> =
        health.iter().map(|h| (h.proxy_id.as_str(), h)).collect();
    let items: Vec<SafeProxyView> = proxies
        .iter()
        .map(|p| SafeProxyView::from_proxy(p, map.get(p.id.as_str()).copied(), secrets))
        .filter(|v| {
            country
                .as_ref()
                .is_none_or(|c| v.country.eq_ignore_ascii_case(c))
        })
        .collect();
    ok_json(json!({ "proxies": items, "count": items.len() }))
}

async fn exec_proxy_rotate(service: &McpService, args: &Value) -> Result<ToolCallResult, String> {
    if service.store.settings().lock_proxy_fingerprint() {
        return Err(whorl_model::lock::PROXY_LOCK_MESSAGE.to_string());
    }
    let lease_id = {
        let leases = service.lock_leases();
        if let Some(lid) = arg_str(args, "leaseId") {
            lid.to_string()
        } else if let Some(wid) = arg_str(args, "windowId") {
            leases
                .iter()
                .find(|(_, e)| e.pooled.window_id == wid)
                .map(|(k, _)| k.clone())
                .ok_or_else(|| format!("active lease not found for window: {wid}"))?
        } else {
            return Err("missing required parameter: leaseId or windowId".into());
        }
    };
    let trigger = match arg_str(args, "trigger").unwrap_or("other") {
        "captcha" => RiskTrigger::Captcha,
        "httpStatus" => RiskTrigger::HttpStatus {
            status: u16::try_from(args.get("status").and_then(Value::as_u64).unwrap_or(403))
                .unwrap_or(403),
        },
        "proxyOffline" => RiskTrigger::ProxyOffline,
        "timeout" => RiskTrigger::Timeout,
        _ => RiskTrigger::Other {
            reason: arg_str(args, "reason").unwrap_or("manual rotation").into(),
        },
    };
    let new_p = service
        .pool
        .report_risk_and_rotate(&lease_id, trigger)
        .await
        .map_err(|e| format!("proxy rotate failed: {e}"))?;
    let summary = json!({
        "oldLeaseId": lease_id,
        "leaseId": new_p.lease_id,
        "windowId": new_p.window_id,
        "proxyId": new_p.proxy_id,
        "country": new_p.country,
    });
    let mut leases = service.lock_leases();
    let prev_win = leases
        .remove(&lease_id)
        .map(|e| e.window)
        .unwrap_or_else(|| {
            let mut w = default_window_fingerprint("");
            w.id = new_p.window_id.clone();
            w.name = new_p.window_id.clone();
            w
        });
    let hi = build_human_input(&new_p.session);
    leases.insert(
        new_p.lease_id.clone(),
        ActiveLeaseEntry {
            window: prev_win,
            pooled: new_p,
            human_input: hi,
        },
    );
    Ok(ok_json(summary))
}

async fn exec_handover(
    service: &McpService,
    args: &Value,
    to_headless: bool,
) -> Result<ToolCallResult, String> {
    let (lease_id, session) = resolve_session(service, args)?;
    let wid = session.window_id.clone();
    let saved_win = lease_id
        .as_deref()
        .and_then(|lid| service.lock_leases().get(lid).map(|e| e.window.clone()));
    let window = saved_win
        .or_else(|| service.store.get_window(&wid))
        .unwrap_or_else(|| {
            let mut w = default_window_fingerprint("");
            w.id = wid.clone();
            w.name = wid.clone();
            w
        });
    let proxy_id = lease_id
        .as_deref()
        .and_then(|lid| {
            service
                .lock_leases()
                .get(lid)
                .and_then(|e| e.pooled.proxy_id.clone())
        })
        .or_else(|| (!window.proxy_id.is_empty()).then(|| window.proxy_id.clone()));
    let proxy = proxy_id
        .as_deref()
        .and_then(|pid| service.store.get_proxy(pid));
    let state = if to_headless {
        handover_to_headless(&service.manager, &window, proxy.as_ref(), &session).await
    } else if arg_bool(args, "noActivate") == Some(true) {
        handover_to_headful_in_background(&service.manager, &window, proxy.as_ref(), &session).await
    } else {
        handover_to_headful(&service.manager, &window, proxy.as_ref(), &session).await
    }
    .map_err(|e| format!("handover failed: {e}"))?;
    if let Some(ref lid) = lease_id {
        if let Some(entry) = service.lock_leases().get_mut(lid) {
            entry.pooled.session = state.session.clone();
            entry.human_input = build_human_input(&state.session);
        }
        service.pool.replace_session(lid, state.session.clone());
    }
    Ok(ok_json(json!({
        "leaseId": lease_id,
        "windowId": state.window_id,
        "headless": state.headless,
        "tabs": state.tabs,
        "activeIndex": state.active_index,
        "proxyId": state.proxy_id,
        "at": state.at,
    })))
}
