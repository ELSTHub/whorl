//! 多窗口同步运行时控制器（1 主 N 从）：CDP 事件录制 + Input.dispatch* 广播。
//!
//! 行为对齐桌面壳 `app/desktop/src/sync.js` 的 `SyncManager`，但常驻在 `whorl-server`
//! 进程内，由 HTTP API（`POST /sync/start`、`POST /sync/stop`、`GET /sync/status`）驱动：
//!   - 主窗口：`Runtime.enable` + `Runtime.addBinding("__whorlSyncEmit")` + 注入录制脚本
//!     （同时 `Page.addScriptToEvaluateOnNewDocument` 保证导航后仍生效）；
//!   - 从窗口：attach 到各自 `first_page()`，记录视口宽高；
//!   - 后台任务监听主窗口的 `Runtime.bindingCalled` 事件，解析 `click` / `wheel` / `key`
//!     载荷并按主从视口比例缩放坐标，再经 `Input.dispatchMouseEvent` /
//!     `Input.dispatchKeyEvent` 转发给每个从窗口。
//!
//! 限制（同 sync.js）：DOM 结构 / 滚动容器 / iframe 差异会让命中点偏移；跨域 iframe
//! 无法录制；只转发 click / wheel / key 三类事件。

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use whorl_cdp::{CdpError, Client};
use whorl_model::workspace::permission;
use whorl_store::Store;

use crate::app::{App, SharedApp, scope_of};
use crate::error::{AppError, codes};
use crate::runtime::cdp_unavailable_message;
use crate::util::{decode_struct, ok, read_body};

/// 录制脚本调用 / `Runtime.addBinding` 注册的全局函数名。
pub const BINDING_NAME: &str = "__whorlSyncEmit";

/// 注入主窗口页面的事件录制脚本（与 `app/desktop/src/sync.js` 的 `RECORDER_SOURCE` 逐字一致）。
pub const RECORDER_SOURCE: &str = r#"(() => {
  if (window.__whorlSyncInstalled) { return 'already'; }
  window.__whorlSyncInstalled = true;
  const send = (payload) => {
    if (typeof window.__whorlSyncEmit === 'function') {
      try { window.__whorlSyncEmit(JSON.stringify(payload)); } catch (e) {}
    }
  };
  const xy = (e) => ({
    x: e.clientX,
    y: e.clientY,
    w: document.documentElement.clientWidth || window.innerWidth,
    h: document.documentElement.clientHeight || window.innerHeight,
  });
  window.addEventListener('mouseup', (e) => {
    if (e.button !== 0 && e.button !== 2) return;
    send({ type: 'click', ...xy(e), button: e.button, detail: e.detail });
  }, true);
  window.addEventListener('wheel', (e) => {
    send({ type: 'wheel', ...xy(e), dx: e.deltaX, dy: e.deltaY, mode: e.deltaMode });
  }, { capture: true, passive: true });
  window.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    send({ type: 'key', key: e.key, code: e.code, keyCode: e.keyCode, which: e.which,
           ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, meta: e.metaKey, repeat: e.repeat });
  }, true);
  return 'installed';
})()"#;

/// 主窗口清理时执行的表达式：停用录制脚本的全局回调。
const CLEANUP_SOURCE: &str =
    "(() => { window.__whorlSyncInstalled = false; window.__whorlSyncEmit = null; return true; })()";

/// 读取视口宽高的表达式（主 / 从窗口共用）。
const GEOMETRY_SOURCE: &str = "({w: document.documentElement.clientWidth || window.innerWidth, h: document.documentElement.clientHeight || window.innerHeight})";

/// 单条 CDP 命令的等待上限（转发路径不能因单个从窗口卡死拖住整条事件流）。
const CMD_TIMEOUT: Duration = Duration::from_secs(5);
/// 连接 / 找 page target / attach 的等待上限。
const ATTACH_TIMEOUT: Duration = Duration::from_secs(8);

/// 同步转发选项（对应 sync.js 的 `DEFAULTS`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncOpts {
    /// 是否按主 / 从视口比例缩放坐标（默认 true）。
    pub scale: bool,
    /// 是否转发点击（默认 true）。
    pub forward_click: bool,
    /// 是否转发滚轮（默认 true）。
    pub forward_wheel: bool,
    /// 是否转发键盘（默认 true）。
    pub forward_key: bool,
}

impl Default for SyncOpts {
    fn default() -> Self {
        Self {
            scale: true,
            forward_click: true,
            forward_wheel: true,
            forward_key: true,
        }
    }
}

impl SyncOpts {
    fn to_json(self) -> Value {
        json!({
            "scale": self.scale,
            "forwardClick": self.forward_click,
            "forwardWheel": self.forward_wheel,
            "forwardKey": self.forward_key,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SyncOptsIn {
    scale: bool,
    forward_click: bool,
    forward_wheel: bool,
    forward_key: bool,
}

impl Default for SyncOptsIn {
    fn default() -> Self {
        Self {
            scale: true,
            forward_click: true,
            forward_wheel: true,
            forward_key: true,
        }
    }
}

impl From<SyncOptsIn> for SyncOpts {
    fn from(v: SyncOptsIn) -> Self {
        Self {
            scale: v.scale,
            forward_click: v.forward_click,
            forward_wheel: v.forward_wheel,
            forward_key: v.forward_key,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StartInput {
    #[serde(rename = "masterId")]
    master_id: Option<String>,
    #[serde(rename = "slaveIds")]
    slave_ids: Option<Vec<String>>,
    opts: Option<SyncOptsIn>,
}

const START_KEYS: &[&str] = &["masterId", "slaveIds", "opts"];

/// 转发计数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Forwarded {
    click: u64,
    wheel: u64,
    key: u64,
}

#[derive(Debug, Default)]
struct SyncState {
    running: bool,
    master_id: Option<String>,
    slave_ids: Vec<String>,
    opts: SyncOpts,
    forwarded: Forwarded,
    connected_slaves: usize,
    last_error: String,
    started_at: Option<i64>,
}

struct Active {
    cancel: watch::Sender<bool>,
    handle: JoinHandle<()>,
}

/// 进程内唯一的同步控制器（挂在 [`App::sync_ctrl`]）。
pub struct SyncController {
    state: Arc<Mutex<SyncState>>,
    active: tokio::sync::Mutex<Option<Active>>,
}

impl Default for SyncController {
    fn default() -> Self {
        Self::new()
    }
}

fn lock_state(state: &Mutex<SyncState>) -> MutexGuard<'_, SyncState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_last_error(state: &Mutex<SyncState>, msg: String) {
    tracing::warn!("[whorl] sync: {msg}");
    let mut g = lock_state(state);
    g.last_error = msg;
}

/// 把运行标志写回 `store` 的 `sync.running`，保证 `GET /sync` 与 `/sync/status` 一致。
fn set_store_running(store: &Store, running: bool) {
    let mut st = store.sync_state();
    if st.running == running {
        return;
    }
    st.running = running;
    if let Err(e) = store.put_sync(st) {
        tracing::warn!("[whorl] sync: 更新 sync.running 失败: {e}");
    }
}

#[derive(Debug, Clone, Copy)]
struct Geom {
    w: f64,
    h: f64,
}

impl Default for Geom {
    fn default() -> Self {
        Self {
            w: 1280.0,
            h: 800.0,
        }
    }
}

struct MasterConn {
    client: Client,
    session_id: String,
    geom: Geom,
}

struct SlaveConn {
    window_id: String,
    client: Client,
    session_id: String,
    geom: Geom,
}

impl SyncController {
    /// 新建未启动的控制器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(SyncState::default())),
            active: tokio::sync::Mutex::new(None),
        }
    }

    /// 当前运行态（`GET /sync/status`）。
    #[must_use]
    pub fn status(&self) -> Value {
        let g = lock_state(&self.state);
        json!({
            "running": g.running,
            "masterId": g.master_id.clone().map_or(Value::Null, Value::String),
            "slaveIds": g.slave_ids.clone(),
            "opts": g.opts.to_json(),
            "forwarded": {
                "click": g.forwarded.click,
                "wheel": g.forwarded.wheel,
                "key": g.forwarded.key,
            },
            "connectedSlaves": g.connected_slaves,
            "lastError": g.last_error.clone(),
            "startedAt": g.started_at.map_or(Value::Null, |v| json!(v)),
        })
    }

    /// 停止运行中的转发任务、关闭全部主从连接并回写 `running = false`；幂等。
    pub async fn stop(&self, store: &Store) -> Value {
        let active = self.active.lock().await.take();
        if let Some(a) = active {
            let _ = a.cancel.send(true);
            let _ = a.handle.await;
        }
        {
            let mut g = lock_state(&self.state);
            g.running = false;
            g.master_id = None;
            g.slave_ids.clear();
            g.connected_slaves = 0;
        }
        set_store_running(store, false);
        self.status()
    }

    /// 启动 1 主 N 从同步。参数校验、零 CDP 守卫、CDP 连接与录制脚本注入都在这里完成，
    /// 转发由后台 tokio 任务驱动。
    ///
    /// # Errors
    /// - 400 `invalid`：缺 `masterId` / 没有有效从窗口 / 窗口不存在；
    /// - 409 `window_not_running`：主窗口或从窗口未在运行；
    /// - 409 `cdp_unavailable`：主窗口或任意从窗口是零 CDP 会话（绝不拨端口 0）；
    /// - 502 `page_error`：连 CDP / 找 page target / attach / 注入失败。
    pub async fn start(
        &self,
        app: &App,
        master_id: &str,
        slave_ids: &[String],
        opts: SyncOpts,
    ) -> Result<Value, AppError> {
        let mut active_guard = self.active.lock().await;
        if let Some(a) = active_guard.take() {
            let _ = a.cancel.send(true);
            let _ = a.handle.await;
        }

        let master_id = master_id.trim();
        if master_id.is_empty() {
            return Err(AppError::invalid("缺 masterId"));
        }
        let mut slaves: Vec<String> = Vec::new();
        for raw in slave_ids {
            let id = raw.trim();
            if id.is_empty() || id == master_id {
                continue;
            }
            if !slaves.iter().any(|x| x == id) {
                slaves.push(id.to_string());
            }
        }
        if slaves.is_empty() {
            return Err(AppError::invalid(
                "至少需要一个与主窗口不同的从窗口（slaveIds）",
            ));
        }
        if app.store.get_window(master_id).is_none() {
            return Err(AppError::invalid(format!(
                "masterId 指向不存在的窗口: {master_id}"
            )));
        }
        for id in &slaves {
            if app.store.get_window(id).is_none() {
                return Err(AppError::invalid(format!("slaveIds 含不存在的窗口: {id}")));
            }
        }

        // 先校验全部会话（运行中 + 非零 CDP），再拨任何端口。
        let master_sess = require_live(app, master_id).await?;
        let mut slave_ports: Vec<(String, u16)> = Vec::with_capacity(slaves.len());
        for id in &slaves {
            let sess = require_live(app, id).await?;
            slave_ports.push((id.clone(), sess.port));
        }

        let master_client = match Client::connect_port(master_sess.port).await {
            Ok(c) => c,
            Err(e) => {
                return Err(page_error(format!("连主窗口 {master_id} 的 CDP 失败: {e}")));
            }
        };
        let master_sid = match attach_first_page(&master_client).await {
            Ok(sid) => sid,
            Err(msg) => {
                master_client.close();
                return Err(page_error(format!("主窗口 {master_id}: {msg}")));
            }
        };
        if let Err(e) = master_client
            .send(Some(&master_sid), "Runtime.enable", json!({}))
            .await
        {
            master_client.close();
            return Err(page_error(format!("Runtime.enable 失败: {e}")));
        }
        if let Err(e) = master_client
            .send(
                Some(&master_sid),
                "Runtime.addBinding",
                json!({ "name": BINDING_NAME }),
            )
            .await
        {
            master_client.close();
            return Err(page_error(format!("Runtime.addBinding 失败: {e}")));
        }

        let master_geom = geometry(&master_client, &master_sid).await;

        let mut last_error = String::new();
        match master_client
            .send(
                Some(&master_sid),
                "Runtime.evaluate",
                json!({
                    "expression": RECORDER_SOURCE,
                    "returnByValue": true,
                    "awaitPromise": false,
                }),
            )
            .await
        {
            Ok(v) => {
                if let Some(exc) = v.get("exceptionDetails").filter(|x| !x.is_null()) {
                    let text = exc
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("exception");
                    last_error = format!("recorder injection failed: {text}");
                }
            }
            Err(e) => last_error = format!("recorder injection failed: {e}"),
        }
        if let Err(e) = master_client
            .add_script_on_new_document(&master_sid, RECORDER_SOURCE)
            .await
            && last_error.is_empty()
        {
            last_error = format!("addScriptToEvaluateOnNewDocument failed: {e}");
        }

        let mut slave_conns: Vec<SlaveConn> = Vec::with_capacity(slave_ports.len());
        for (id, port) in &slave_ports {
            let client = match Client::connect_port(*port).await {
                Ok(c) => c,
                Err(e) => {
                    last_error = format!("attach slave {id} failed: 连 CDP 失败: {e}");
                    continue;
                }
            };
            let sid = match attach_first_page(&client).await {
                Ok(s) => s,
                Err(msg) => {
                    last_error = format!("attach slave {id} failed: {msg}");
                    client.close();
                    continue;
                }
            };
            let geom = geometry(&client, &sid).await;
            slave_conns.push(SlaveConn {
                window_id: id.clone(),
                client,
                session_id: sid,
                geom,
            });
        }
        if slave_conns.is_empty() {
            master_client.close();
            return Err(page_error(format!("没有从窗口可以附加: {last_error}")));
        }

        let connected = slave_conns.len();
        let started_at = whorl_model::now_millis();
        let attached_ids: Vec<String> = slave_conns.iter().map(|s| s.window_id.clone()).collect();
        {
            let mut g = lock_state(&self.state);
            g.running = true;
            g.master_id = Some(master_id.to_string());
            g.slave_ids = attached_ids;
            g.opts = opts;
            g.forwarded = Forwarded::default();
            g.connected_slaves = connected;
            g.last_error = last_error;
            g.started_at = Some(started_at);
        }
        set_store_running(&app.store, true);

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let handle = tokio::spawn(run_forwarder(
            app.store.clone(),
            Arc::clone(&self.state),
            MasterConn {
                client: master_client,
                session_id: master_sid,
                geom: master_geom,
            },
            slave_conns,
            opts,
            cancel_rx,
        ));
        *active_guard = Some(Active {
            cancel: cancel_tx,
            handle,
        });
        Ok(self.status())
    }
}

fn page_error(msg: String) -> AppError {
    AppError::new(StatusCode::BAD_GATEWAY, codes::PAGE_ERROR, msg)
}

/// 运行中 + 非零 CDP 校验（零 CDP 会话直接 409，绝不向端口 0 发起连接）。
async fn require_live(app: &App, id: &str) -> Result<crate::runtime::SessionView, AppError> {
    let Some(sess) = crate::runtime::live_session(app, id).await else {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            codes::WINDOW_NOT_RUNNING,
            format!("环境未在运行: {id}"),
        ));
    };
    if sess.port == 0 {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            codes::CDP_UNAVAILABLE,
            cdp_unavailable_message("多窗口同步"),
        ));
    }
    Ok(sess)
}

/// 找到第一个 page target 并 attach（flatten），返回 sessionId。
async fn attach_first_page(client: &Client) -> Result<String, String> {
    let target = match tokio::time::timeout(ATTACH_TIMEOUT, client.first_page()).await {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => return Err(format!("没有 page target: {e}")),
        Err(_) => return Err("没有 page target: 操作超时".to_string()),
    };
    match tokio::time::timeout(ATTACH_TIMEOUT, client.attach(&target.target_id)).await {
        Ok(Ok(sid)) => Ok(sid),
        Ok(Err(e)) => Err(format!("attach 失败: {e}")),
        Err(_) => Err("attach 超时".to_string()),
    }
}

/// 读取某 session 的视口宽高；失败回落 1280×800（同 sync.js）。
async fn geometry(client: &Client, sid: &str) -> Geom {
    match tokio::time::timeout(CMD_TIMEOUT, client.eval(sid, GEOMETRY_SOURCE)).await {
        Ok(Ok(Value::Object(m))) => {
            let w = m
                .get("w")
                .and_then(Value::as_f64)
                .filter(|v| *v > 0.0)
                .unwrap_or(1280.0);
            let h = m
                .get("h")
                .and_then(Value::as_f64)
                .filter(|v| *v > 0.0)
                .unwrap_or(800.0);
            Geom { w, h }
        }
        _ => Geom::default(),
    }
}

/// 录制脚本上报的事件载荷。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SyncEvent {
    #[serde(rename = "type")]
    kind: String,
    x: f64,
    y: f64,
    button: i64,
    detail: i64,
    dx: f64,
    dy: f64,
    key: String,
    code: String,
    #[serde(rename = "keyCode")]
    key_code: i64,
    ctrl: bool,
    alt: bool,
    shift: bool,
    meta: bool,
    repeat: bool,
}

async fn run_forwarder(
    store: Store,
    state: Arc<Mutex<SyncState>>,
    master: MasterConn,
    slaves: Vec<SlaveConn>,
    opts: SyncOpts,
    mut stop_rx: watch::Receiver<bool>,
) {
    let mut ev_rx = master.client.events();
    loop {
        tokio::select! {
            changed = stop_rx.changed() => {
                if changed.is_err() || *stop_rx.borrow() {
                    break;
                }
            }
            () = master.client.done() => {
                set_last_error(&state, "主窗口 CDP 连接已断开".to_string());
                break;
            }
            ev = ev_rx.recv() => match ev {
                Ok(e) => {
                    if e.method != "Runtime.bindingCalled" || e.session_id != master.session_id {
                        continue;
                    }
                    handle_binding_event(&e.params, master.geom, &slaves, opts, &state).await;
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            },
        }
    }

    // 清理：先摘主窗口录制回调（尽力而为），再关全部连接与状态。
    let _ = tokio::time::timeout(
        Duration::from_secs(1),
        master.client.eval(&master.session_id, CLEANUP_SOURCE),
    )
    .await;
    for s in &slaves {
        s.client.close();
    }
    master.client.close();
    {
        let mut g = lock_state(&state);
        g.running = false;
        g.master_id = None;
        g.slave_ids.clear();
        g.connected_slaves = 0;
    }
    set_store_running(&store, false);
}

async fn handle_binding_event(
    params: &Value,
    master_geom: Geom,
    slaves: &[SlaveConn],
    opts: SyncOpts,
    state: &Mutex<SyncState>,
) {
    if params.get("name").and_then(Value::as_str) != Some(BINDING_NAME) {
        return;
    }
    let Some(payload) = params.get("payload").and_then(Value::as_str) else {
        return;
    };
    let Ok(ev) = serde_json::from_str::<SyncEvent>(payload) else {
        return;
    };
    forward_event(&ev, opts, master_geom, slaves, state).await;
}

fn scale_xy(x: f64, y: f64, master: Geom, slave: Geom, scale: bool) -> (i64, i64) {
    if !scale {
        return (x.round() as i64, y.round() as i64);
    }
    let mw = if master.w > 0.0 { master.w } else { 1.0 };
    let mh = if master.h > 0.0 { master.h } else { 1.0 };
    let sx = slave.w / mw;
    let sy = slave.h / mh;
    ((x * sx).round() as i64, (y * sy).round() as i64)
}

async fn cmd(client: &Client, sid: &str, method: &str, params: Value) -> Result<(), CdpError> {
    match tokio::time::timeout(CMD_TIMEOUT, client.send(Some(sid), method, params)).await {
        Ok(r) => r.map(|_| ()),
        Err(_) => Err(CdpError::SendTimeout),
    }
}

async fn forward_event(
    ev: &SyncEvent,
    opts: SyncOpts,
    master_geom: Geom,
    slaves: &[SlaveConn],
    state: &Mutex<SyncState>,
) {
    for s in slaves {
        let (x, y) = scale_xy(ev.x, ev.y, master_geom, s.geom, opts.scale);
        let res: Result<bool, CdpError> = match ev.kind.as_str() {
            "click" if opts.forward_click => forward_click(&s.client, &s.session_id, ev, x, y)
                .await
                .map(|()| true),
            "wheel" if opts.forward_wheel => forward_wheel(&s.client, &s.session_id, ev, x, y)
                .await
                .map(|()| true),
            "key" if opts.forward_key => {
                if ev.repeat {
                    continue;
                }
                forward_key(&s.client, &s.session_id, ev)
                    .await
                    .map(|()| true)
            }
            _ => Ok(false),
        };
        match res {
            Ok(true) => {
                let mut g = lock_state(state);
                match ev.kind.as_str() {
                    "click" => g.forwarded.click += 1,
                    "wheel" => g.forwarded.wheel += 1,
                    "key" => g.forwarded.key += 1,
                    _ => {}
                }
            }
            Ok(false) => {}
            Err(e) => set_last_error(state, format!("forward to {} failed: {e}", s.window_id)),
        }
    }
}

async fn forward_click(
    client: &Client,
    sid: &str,
    ev: &SyncEvent,
    x: i64,
    y: i64,
) -> Result<(), CdpError> {
    let button = if ev.button == 2 { "right" } else { "left" };
    let buttons = if ev.button == 2 { 2 } else { 1 };
    let click_count = if ev.detail > 0 { ev.detail } else { 1 };
    cmd(
        client,
        sid,
        "Input.dispatchMouseEvent",
        json!({ "type": "mouseMoved", "x": x, "y": y, "buttons": 0 }),
    )
    .await?;
    let base = || {
        json!({
            "x": x,
            "y": y,
            "button": button,
            "clickCount": click_count,
            "buttons": buttons,
        })
    };
    let mut pressed = base();
    pressed["type"] = json!("mousePressed");
    cmd(client, sid, "Input.dispatchMouseEvent", pressed).await?;
    let mut released = base();
    released["type"] = json!("mouseReleased");
    cmd(client, sid, "Input.dispatchMouseEvent", released).await
}

async fn forward_wheel(
    client: &Client,
    sid: &str,
    ev: &SyncEvent,
    x: i64,
    y: i64,
) -> Result<(), CdpError> {
    cmd(
        client,
        sid,
        "Input.dispatchMouseEvent",
        json!({
            "type": "mouseWheel",
            "x": x,
            "y": y,
            "deltaX": ev.dx,
            "deltaY": ev.dy,
        }),
    )
    .await
}

async fn forward_key(client: &Client, sid: &str, ev: &SyncEvent) -> Result<(), CdpError> {
    let modifiers = i64::from(ev.alt)
        | (i64::from(ev.ctrl) << 1)
        | (i64::from(ev.meta) << 2)
        | (i64::from(ev.shift) << 3);
    let mut base = Map::new();
    base.insert("key".into(), json!(ev.key));
    base.insert("code".into(), json!(ev.code));
    base.insert("windowsVirtualKeyCode".into(), json!(ev.key_code));
    base.insert("nativeVirtualKeyCode".into(), json!(ev.key_code));
    base.insert("modifiers".into(), json!(modifiers));
    if ev.key.chars().count() == 1 && !ev.ctrl && !ev.meta && !ev.alt {
        base.insert("text".into(), json!(ev.key));
    }
    let mut down = base.clone();
    down.insert("type".into(), json!("keyDown"));
    cmd(client, sid, "Input.dispatchKeyEvent", Value::Object(down)).await?;
    let mut up = base;
    up.insert("type".into(), json!("keyUp"));
    cmd(client, sid, "Input.dispatchKeyEvent", Value::Object(up)).await
}

// ---- HTTP handlers ----

/// `GET /sync/status`：同步运行时状态（未启动时 `running=false`）。
pub async fn sync_status(State(app): State<SharedApp>, _req: Request) -> Response {
    ok(&app.sync_ctrl.status())
}

/// `POST /sync/start`：启动 1 主 N 从同步（body: `{masterId, slaveIds, opts?}`）。
pub async fn sync_start(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::SETTINGS_WRITE) {
        return e.into_response();
    }
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let input: StartInput = match decode_struct(&body, START_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let master_id = input.master_id.unwrap_or_default();
    let slave_ids = input.slave_ids.unwrap_or_default();
    let opts = input.opts.map(SyncOpts::from).unwrap_or_default();
    match app
        .sync_ctrl
        .start(app.as_ref(), &master_id, &slave_ids, opts)
        .await
    {
        Ok(st) => ok(&st),
        Err(e) => e.into_response(),
    }
}

/// `POST /sync/stop`：停止同步并返回当前状态（幂等）。
pub async fn sync_stop(State(app): State<SharedApp>, req: Request) -> Response {
    let sc = scope_of(&req);
    if let Err(e) = app.gate(&sc, permission::SETTINGS_WRITE) {
        return e.into_response();
    }
    let st = app.sync_ctrl.stop(&app.store).await;
    ok(&st)
}
