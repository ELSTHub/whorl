//! MCP 网络抓包（`network_capture` / `network_requests`）。
//!
//! 基于 CDP `Network` 域（只读事件流，不启用 `Fetch` 请求暂停）采集页面请求/响应元数据与响应体：
//! - 支持 `leaseId`（池化会话）与 `windowId`（租约或 `Manager` 运行中窗口，支持窗口 id/名称/seq）；
//! - 传输通道复用会话自带的 `pipe_cdp`（零端口 `--remote-debugging-pipe`）或 `debug_cdp` WebSocket；
//! - 显式指定 `tabId` 时精确绑定单个标签页（CDP `targetId`），否则对所有页面 target 开启
//!   `Network.enable` 并通过 `Target.setAutoAttach` 自动跟随新标签；
//! - 不调用 `Fetch.enable`，不会暂停页面请求，也不会与代理认证桥或商店 CRX 拦截冲突；
//! - 数据保存在进程内存环形缓冲中（有容量/字节上限），`stop` / `clear` 可清理；
//! - 所有出口统一经 `crate::redact` 脱敏（请求头 Authorization/Cookie、URL 凭据与敏感参数、正文敏感字段）。

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use whorl_cdp::{CdpEvent, Client, PipeCdp};

use crate::profile::resolve_window_ref;
use crate::protocol::{ToolCallResult, ToolDef};
use crate::redact::{redact_json_with_secrets, redact_text_with_secrets};
use crate::service::McpService;

const DEFAULT_MAX_ENTRIES: usize = 500;
const MIN_MAX_ENTRIES: usize = 10;
const MAX_MAX_ENTRIES: usize = 5_000;
const DEFAULT_MAX_BODY_BYTES: usize = 256 * 1024;
const MIN_BODY_LIMIT_BYTES: usize = 1_024;
const MAX_BODY_LIMIT_BYTES: usize = 5 * 1024 * 1024;
const DEFAULT_RETURN_BODY_CHARS: usize = 16_384;
const MAX_RETURN_BODY_CHARS: usize = 200_000;
const DEFAULT_LIST_LIMIT: usize = 50;
const MAX_LIST_LIMIT: usize = 500;
const HAR_MAX_ENTRIES: usize = 5_000;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const START_ATTACH_BUDGET: Duration = Duration::from_secs(10);
const DETAIL_FETCH_BUDGET: Duration = Duration::from_secs(8);
const MAX_WS_FRAMES_PER_ENTRY: usize = 100;

/// 内部网络通道：零端口浏览器级 pipe 或 debug WebSocket。
#[derive(Clone)]
pub(crate) enum CaptureTransport {
    Pipe(PipeCdp),
    Ws(Client),
}

impl std::fmt::Debug for CaptureTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pipe(_) => f.write_str("CaptureTransport::Pipe"),
            Self::Ws(_) => f.write_str("CaptureTransport::Ws"),
        }
    }
}

impl CaptureTransport {
    fn from_session(session: &whorl_launcher::Session) -> Option<Self> {
        if let Some(pc) = session.pipe_cdp() {
            return Some(Self::Pipe(pc));
        }
        session.cdp().map(Self::Ws)
    }

    async fn send(
        &self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let fut = async {
            match self {
                Self::Pipe(pc) => pc.send(method, params, session_id).await,
                Self::Ws(c) => {
                    c.send_with_timeout(session_id, method, params, timeout)
                        .await
                }
            }
        };
        match tokio::time::timeout(timeout, fut).await {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => Err(format!("{method}: {e}")),
            Err(_) => Err(format!("{method} timed out")),
        }
    }

    /// 只写出命令不等回包（保证同通道写序：enable 先于 runIfWaitingForDebugger 到达渲染进程）。
    async fn send_nowait(
        &self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<(), String> {
        match self {
            Self::Pipe(pc) => pc
                .send_nowait(method, params, session_id)
                .await
                .map_err(|e| format!("{method}: {e}")),
            Self::Ws(c) => c
                .send_nowait(session_id, method, params)
                .await
                .map(|_| ())
                .map_err(|e| format!("{method}: {e}")),
        }
    }

    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        match self {
            Self::Pipe(pc) => pc.events(),
            Self::Ws(c) => c.events(),
        }
    }

    async fn wait_closed(&self) {
        match self {
            Self::Pipe(pc) => pc.closed().await,
            Self::Ws(c) => c.done().await,
        }
    }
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

fn parse_usize(args: &Value, key: &str, default: usize, min: usize, max: usize) -> usize {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .map_or(default, |v| v.clamp(min, max))
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    // 非回溯贪心通配匹配（* 任意长度，? 单字符），大小写不敏感以匹配 URL。
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi].eq_ignore_ascii_case(&t[ti])) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// 查询过滤器：`urlPattern`（子串或 `*`/`?` 通配）+ `method` + `resourceType` + `status` 范围。
#[derive(Debug, Clone, Default)]
pub(crate) struct EntryFilter {
    url_pattern: Option<String>,
    method: Option<String>,
    resource_type: Option<String>,
    status_min: Option<u16>,
    status_max: Option<u16>,
    exclude_extensions: bool,
}

impl EntryFilter {
    fn from_args(args: &Value) -> Self {
        let smin = args.get("statusMin").and_then(Value::as_u64);
        let smax = args.get("statusMax").and_then(Value::as_u64);
        Self {
            url_pattern: arg_str(args, "urlPattern").map(str::to_string),
            method: arg_str(args, "method").map(|m| m.to_ascii_uppercase()),
            resource_type: arg_str(args, "resourceType")
                .or_else(|| arg_str(args, "type"))
                .map(|t| t.to_ascii_lowercase()),
            status_min: smin.map(|v| v.min(599) as u16),
            status_max: smax.map(|v| v.min(599) as u16),
            exclude_extensions: arg_bool(args, "excludeExtensions").unwrap_or(false),
        }
    }

    fn matches(&self, e: &CaptureEntry) -> bool {
        if self.exclude_extensions
            && (e.url.starts_with("chrome-extension://")
                || e.url.starts_with("chrome://")
                || e.url.starts_with("devtools://"))
        {
            return false;
        }
        if let Some(m) = &self.method
            && !e.method.eq_ignore_ascii_case(m)
        {
            return false;
        }
        if let Some(rt) = &self.resource_type
            && !e.resource_type.to_ascii_lowercase().contains(rt.as_str())
        {
            return false;
        }
        if let Some(min) = self.status_min
            && e.status.is_none_or(|s| s < min)
        {
            return false;
        }
        if let Some(max) = self.status_max
            && e.status.is_none_or(|s| s > max)
        {
            return false;
        }
        if let Some(pat) = &self.url_pattern {
            if pat.contains('*') || pat.contains('?') {
                if !wildcard_match(pat, &e.url) {
                    return false;
                }
            } else if !e.url.to_lowercase().contains(&pat.to_lowercase()) {
                return false;
            }
        }
        true
    }

    fn is_empty(&self) -> bool {
        self.url_pattern.is_none()
            && self.method.is_none()
            && self.resource_type.is_none()
            && self.status_min.is_none()
            && self.status_max.is_none()
    }

    fn merge_missing_from(&mut self, other: &Self) {
        if self.url_pattern.is_none() {
            self.url_pattern = other.url_pattern.clone();
        }
        if self.method.is_none() {
            self.method = other.method.clone();
        }
        if self.resource_type.is_none() {
            self.resource_type = other.resource_type.clone();
        }
        if self.status_min.is_none() && self.status_max.is_none() {
            self.status_min = other.status_min;
            self.status_max = other.status_max;
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "urlPattern": self.url_pattern,
            "method": self.method,
            "resourceType": self.resource_type,
            "statusMin": self.status_min,
            "statusMax": self.status_max,
            "excludeExtensions": self.exclude_extensions,
        })
    }
}

#[derive(Debug, Clone, Default)]
struct BodyRecord {
    text: String,
    base64_encoded: bool,
    size_bytes: usize,
    truncated: bool,
}

#[derive(Debug, Clone)]
struct WsFrame {
    at_ms: i64,
    direction: &'static str,
    opcode: i64,
    data: String,
    truncated: bool,
}

#[derive(Debug, Clone)]
struct CaptureEntry {
    seq: u64,
    request_id: String,
    session_id: String,
    target_id: String,
    loader_id: String,
    frame_id: String,
    initiator_type: String,
    url: String,
    method: String,
    resource_type: String,
    request_headers: Value,
    post_data: Option<String>,
    post_data_truncated: bool,
    started_at_ms: i64,
    response_received_at_ms: Option<i64>,
    finished_at_ms: Option<i64>,
    status: Option<u16>,
    status_text: String,
    mime_type: String,
    response_headers: Value,
    redirect_url: String,
    is_redirect_hop: bool,
    encoded_data_length: f64,
    from_cache: bool,
    protocol: String,
    remote_ip_address: String,
    remote_port: Option<i64>,
    failed: bool,
    error_text: String,
    canceled: bool,
    body: Option<BodyRecord>,
    ws_frames: VecDeque<WsFrame>,
}

impl Default for CaptureEntry {
    fn default() -> Self {
        Self {
            seq: 0,
            request_id: String::new(),
            session_id: String::new(),
            target_id: String::new(),
            loader_id: String::new(),
            frame_id: String::new(),
            initiator_type: String::new(),
            url: String::new(),
            method: String::new(),
            resource_type: String::new(),
            request_headers: Value::Object(Default::default()),
            post_data: None,
            post_data_truncated: false,
            started_at_ms: 0,
            response_received_at_ms: None,
            finished_at_ms: None,
            status: None,
            status_text: String::new(),
            mime_type: String::new(),
            response_headers: Value::Object(Default::default()),
            redirect_url: String::new(),
            is_redirect_hop: false,
            encoded_data_length: 0.0,
            from_cache: false,
            protocol: String::new(),
            remote_ip_address: String::new(),
            remote_port: None,
            failed: false,
            error_text: String::new(),
            canceled: false,
            body: None,
            ws_frames: VecDeque::new(),
        }
    }
}

struct SessionCapture {
    transport: CaptureTransport,
    capturing: bool,
    window_id: String,
    lease_id: Option<String>,
    tab_id: Option<String>,
    binding_key: String,
    started_at_ms: i64,
    max_entries: usize,
    max_body_bytes: usize,
    include_bodies: bool,
    filter: EntryFilter,
    entries: VecDeque<CaptureEntry>,
    head_offset: u64,
    by_request_id: HashMap<String, Vec<u64>>,
    attached_pages: HashMap<String, String>,
    known_page_sessions: HashMap<String, String>,
    seq_counter: u64,
    total_captured: u64,
    total_dropped: u64,
    bodies_bytes: usize,
}

impl SessionCapture {
    fn active_pos(&self, sid: &str, rid: &str) -> Option<usize> {
        let positions = self.by_request_id.get(rid)?;
        let mut fallback: Option<usize> = None;
        for &pos in positions.iter().rev() {
            let Some(idx) = pos
                .checked_sub(self.head_offset)
                .and_then(|d| usize::try_from(d).ok())
            else {
                continue;
            };
            let Some(e) = self.entries.get(idx) else {
                continue;
            };
            if e.is_redirect_hop {
                continue;
            }
            if e.session_id == sid || e.session_id.is_empty() || sid.is_empty() {
                return Some(idx);
            }
            if fallback.is_none() {
                fallback = Some(idx);
            }
        }
        fallback
    }

    fn entry_by_public_id(&self, id: &str) -> Option<&CaptureEntry> {
        let seq_idx = id
            .strip_prefix("req_")
            .unwrap_or(id)
            .parse::<u64>()
            .ok()
            .and_then(|n| self.entries.binary_search_by_key(&n, |e| e.seq).ok());
        let rid_idx = self.by_request_id.get(id).and_then(|positions| {
            positions
                .last()
                .and_then(|&pos| pos.checked_sub(self.head_offset))
                .and_then(|d| usize::try_from(d).ok())
                .filter(|&idx| idx < self.entries.len())
        });
        let best_idx = match (seq_idx, rid_idx) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }?;
        self.entries.get(best_idx)
    }

    fn push_entry(&mut self, entry: CaptureEntry) {
        let pos = self.head_offset + self.entries.len() as u64;
        self.by_request_id
            .entry(entry.request_id.clone())
            .or_default()
            .push(pos);
        self.entries.push_back(entry);
        self.total_captured += 1;
        self.enforce_capacity();
    }

    fn enforce_capacity(&mut self) {
        while self.entries.len() > self.max_entries {
            if let Some(removed) = self.entries.pop_front() {
                let evicted_pos = self.head_offset;
                self.head_offset += 1;
                if let Some(positions) = self.by_request_id.get_mut(&removed.request_id) {
                    if positions.first().copied() == Some(evicted_pos) {
                        positions.remove(0);
                    } else {
                        positions.retain(|&p| p != evicted_pos);
                    }
                    if positions.is_empty() {
                        self.by_request_id.remove(&removed.request_id);
                    }
                }
                if let Some(b) = &removed.body {
                    self.bodies_bytes = self.bodies_bytes.saturating_sub(b.size_bytes);
                }
                self.total_dropped += 1;
            } else {
                break;
            }
        }
    }

    fn rebuild_indexes(&mut self) {
        self.head_offset = 0;
        self.by_request_id.clear();
        for (i, entry) in self.entries.iter().enumerate() {
            self.by_request_id
                .entry(entry.request_id.clone())
                .or_default()
                .push(i as u64);
        }
    }
}

#[derive(Debug, Clone)]
struct BindingSpec {
    key: String,
    window_id: String,
    lease_id: Option<String>,
    tab_id: Option<String>,
    transport: CaptureTransport,
}

#[derive(Default)]
pub(crate) struct NetworkCaptureManager {
    sessions: Mutex<HashMap<String, Arc<Mutex<SessionCapture>>>>,
}

impl NetworkCaptureManager {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn lock_sessions(&self) -> MutexGuard<'_, HashMap<String, Arc<Mutex<SessionCapture>>>> {
        self.sessions.lock().unwrap_or_else(|p| p.into_inner())
    }
}

fn lock_capture(m: &Arc<Mutex<SessionCapture>>) -> MutexGuard<'_, SessionCapture> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn session_key_for(window_id: &str, lease_id: Option<&str>, tab_id: Option<&str>) -> String {
    let tab_part = tab_id.unwrap_or("");
    match lease_id {
        Some(lid) => format!("lease:{lid}|win:{window_id}|tab:{tab_part}"),
        None => format!("win:{window_id}|tab:{tab_part}"),
    }
}

fn transport_for_session(
    session: &whorl_launcher::Session,
    wid: &str,
) -> Result<CaptureTransport, String> {
    CaptureTransport::from_session(session).ok_or_else(|| {
        format!(
            "window {wid} session has no CDP transport (pipe_cdp/debug_cdp). For pool sessions use browser_open; for a persistent window restart it with open_window(debugCdp=true, detach=true) or open it with browser_open(windowId=...)."
        )
    })
}

async fn transport_for_debug_port(
    home: &std::path::Path,
    wid: &str,
    session: Option<&whorl_launcher::Session>,
) -> Result<Option<CaptureTransport>, String> {
    // 场景：窗口由另一个进程（whorl serve / CLI）以 --remote-debugging-port 启动，
    // 本进程的 Manager 表里没有它的 Session 或 Session 无 pipe_cdp；此时通过 runtime.json
    // 读取端口，并严格校验端口监听者 PID 与记录一致后再连本机回环 WebSocket。
    let home_str = home.to_string_lossy();
    let rec = whorl_launcher::runtime::checked_record(&home_str, wid)
        .ok()
        .flatten()
        .or_else(|| whorl_launcher::runtime::get_runtime(&home_str, wid));
    let Some(rec) = rec else { return Ok(None) };
    let port = if rec.port > 0 {
        rec.port
    } else {
        session.map_or(0, |s| i64::from(s.port))
    };
    if port <= 0 || port > 65535 {
        return Ok(None);
    }
    let pid = if rec.pid > 0 {
        rec.pid
    } else {
        session.map_or(0, |s| i64::from(s.pid))
    };
    if pid <= 0 || !whorl_launcher::runtime::pid_alive(pid) {
        return Ok(None);
    }
    if whorl_launcher::open::verify_kernel_port(pid, port)
        .await
        .is_err()
    {
        return Ok(None);
    }
    let c = Client::connect_port(port as u16)
        .await
        .map_err(|e| format!("connect CDP port {port} failed: {e}"))?;
    Ok(Some(CaptureTransport::Ws(c)))
}

async fn resolve_binding(service: &McpService, args: &Value) -> Result<BindingSpec, String> {
    let tab_id = arg_str(args, "tabId").map(str::to_string);
    if let Some(lid) = arg_str(args, "leaseId") {
        let entry = service
            .lock_leases()
            .get(lid)
            .map(|e| (e.pooled.window_id.clone(), e.pooled.session.clone()))
            .ok_or_else(|| format!("lease not found: {lid}"))?;
        let transport = transport_for_session(&entry.1, &entry.0)?;
        let key = session_key_for(&entry.0, Some(lid), tab_id.as_deref());
        return Ok(BindingSpec {
            key,
            window_id: entry.0,
            lease_id: Some(lid.to_string()),
            tab_id,
            transport,
        });
    }

    let wid_arg =
        arg_str(args, "windowId").ok_or("missing required parameter: leaseId or windowId")?;
    // 0) 显式绑定的外部 CDP 会话（供跨进程 CDP 或测试直接连接）。
    {
        let pipes = service
            .external_pipes
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if let Some(pc) = pipes.get(wid_arg)
            && !pc.is_closed()
        {
            let key = session_key_for(wid_arg, None, tab_id.as_deref());
            return Ok(BindingSpec {
                key,
                window_id: wid_arg.to_string(),
                lease_id: None,
                tab_id,
                transport: CaptureTransport::Pipe(pc.clone()),
            });
        }
        let ext = service
            .external_cdp
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if let Some(c) = ext.get(wid_arg)
            && !c.is_closed()
        {
            let key = session_key_for(wid_arg, None, tab_id.as_deref());
            return Ok(BindingSpec {
                key,
                window_id: wid_arg.to_string(),
                lease_id: None,
                tab_id,
                transport: CaptureTransport::Ws(c.clone()),
            });
        }
    }
    // 1) MCP 租约（池化会话自带 pipe_cdp）。
    {
        let leases = service.lock_leases();
        if let Some((lid, e)) = leases
            .iter()
            .find(|(_, e)| e.pooled.window_id == wid_arg || e.pooled.lease_id == wid_arg)
        {
            let transport = transport_for_session(&e.pooled.session, &e.pooled.window_id)?;
            let key = session_key_for(&e.pooled.window_id, Some(lid), tab_id.as_deref());
            return Ok(BindingSpec {
                key,
                window_id: e.pooled.window_id.clone(),
                lease_id: Some(lid.to_string()),
                tab_id,
                transport,
            });
        }
    }

    // 2) 本进程 Manager 的运行实例。
    let resolved_id = resolve_window_ref(&service.store, wid_arg)
        .map(|w| w.id)
        .unwrap_or_else(|_| wid_arg.to_string());
    if let Some(session) = service
        .manager
        .live_session(&resolved_id)
        .or_else(|| service.manager.live_session(wid_arg))
    {
        if let Some(t) = CaptureTransport::from_session(&session) {
            let key = session_key_for(&session.window_id, None, tab_id.as_deref());
            return Ok(BindingSpec {
                key,
                window_id: session.window_id.clone(),
                lease_id: None,
                tab_id,
                transport: t,
            });
        }
        if let Some(t) =
            transport_for_debug_port(&service.config.home, &session.window_id, Some(&session))
                .await?
        {
            let key = session_key_for(&session.window_id, None, tab_id.as_deref());
            return Ok(BindingSpec {
                key,
                window_id: session.window_id.clone(),
                lease_id: None,
                tab_id,
                transport: t,
            });
        }
        return Err(transport_for_session(&session, &session.window_id).unwrap_err());
    }

    // 3) 其他进程启动但写在 runtime.json 中的 debug_cdp 实例（严格校验端口归属 PID）。
    if let Some(t) = transport_for_debug_port(&service.config.home, &resolved_id, None).await? {
        let key = session_key_for(&resolved_id, None, tab_id.as_deref());
        return Ok(BindingSpec {
            key,
            window_id: resolved_id,
            lease_id: None,
            tab_id,
            transport: t,
        });
    }

    Err(format!(
        "window is not running (or not capturable in this process): {wid_arg}. Start it via browser_open or open_window(debugCdp=true, detach=true)."
    ))
}

fn find_existing_handle(
    manager: &NetworkCaptureManager,
    args: &Value,
    fallback_wid: Option<&str>,
) -> Option<Arc<Mutex<SessionCapture>>> {
    let map = manager.lock_sessions();
    let tab_part = arg_str(args, "tabId").unwrap_or("");
    let mut candidates: Vec<String> = Vec::new();
    if let Some(lid) = arg_str(args, "leaseId") {
        candidates.push(lid.to_string());
    }
    if let Some(wid) = arg_str(args, "windowId").or(fallback_wid) {
        candidates.push(wid.to_string());
    }
    for key in candidates {
        // 先精确 key 命中
        for (k, h) in map.iter() {
            let tab_matches = k.rsplit_once("|tab:").is_some_and(|(_, t)| t == tab_part);
            if tab_matches
                && (k.starts_with(&format!("lease:{key}|"))
                    || k.starts_with(&format!("win:{key}|")))
            {
                return Some(Arc::clone(h));
            }
        }
        // 再按句柄内部字段匹配（兼容 start 用 leaseId、后续查询用 windowId）
        for h in map.values() {
            let guard = lock_capture(h);
            let tab_matches = guard.tab_id.as_deref().unwrap_or("") == tab_part;
            if !tab_matches {
                continue;
            }
            if guard.lease_id.as_deref() == Some(key.as_str()) || guard.window_id == key {
                return Some(Arc::clone(h));
            }
        }
    }
    None
}

pub(crate) fn capture_tool_definitions() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "network_capture".into(),
            description: "Start, stop, clear, or check status of network packet capture for a browser session (leaseId or windowId). Uses CDP Network events over existing zero-port pipe_cdp (or debug_cdp) without Fetch interception or --remote-debugging-port.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "leaseId": { "type": "string", "description": "Pooled session lease id from browser_open; pass leaseId or windowId (required for start)" },
                    "windowId": { "type": "string", "description": "Window id, name, or seq of a running window (alternative to leaseId)" },
                    "tabId": { "type": "string", "description": "Optional CDP targetId to capture only one tab; omit to capture all page tabs including newly opened tabs" },
                    "action": { "type": "string", "enum": ["start", "stop", "clear", "status"], "description": "Default: start when leaseId/windowId is given, otherwise status" },
                    "urlPattern": { "type": "string", "description": "Record filter: URL substring or wildcard (* / ?), e.g. '*/api/*'" },
                    "method": { "type": "string", "description": "Record filter: HTTP method, e.g. GET or POST" },
                    "resourceType": { "type": "string", "description": "Record filter: resource type, e.g. XHR, Fetch, Document, Script, WebSocket" },
                    "statusMin": { "type": "integer", "minimum": 0, "maximum": 599, "description": "Minimum HTTP status to record" },
                    "statusMax": { "type": "integer", "minimum": 0, "maximum": 599, "description": "Maximum HTTP status to record" },
                    "includeBodies": { "type": "boolean", "description": "Auto-fetch response bodies when loadingFinished (default false; bodies can always be fetched later with network_requests action=getBody while the page lives)" },
                    "maxEntries": { "type": "integer", "minimum": 10, "maximum": 5000, "description": "Ring buffer capacity (default 500, max 5000)" },
                    "maxBodyBytes": { "type": "integer", "minimum": 1024, "maximum": 5242880, "description": "Max response body bytes stored per request (default 262144 = 256 KiB)" },
                    "excludeExtensions": { "type": "boolean", "description": "Exclude chrome-extension:// and browser internal URLs (default false)" }
                }
            }),
        },
        ToolDef {
            name: "network_requests".into(),
            description: "Query captured network packets: list summaries (paginated/filterable), get full detail by networkId (req_N) or CDP requestId, fetch response body on demand, export HAR 1.2, or clear buffer.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "leaseId": { "type": "string", "description": "Session lease id from browser_open (leaseId or windowId or captureId required)" },
                    "windowId": { "type": "string", "description": "Window id, name, or seq of the session" },
                    "captureId": { "type": "string", "description": "Capture id returned by network_capture start (useful to read buffered results after the browser closes)" },
                    "tabId": { "type": "string", "description": "Optional CDP targetId when capture was scoped to one tab" },
                    "action": { "type": "string", "enum": ["list", "get", "getBody", "har", "clear"], "description": "Default list; get returns full detail (set includeBody=true for body); getBody returns/fetches response body; har exports HAR 1.2 JSON; clear clears entries" },
                    "networkId": { "type": "string", "description": "Entry id like 'req_3' (or numeric '3'), or raw CDP requestId, for get/getBody/clear" },
                    "requestId": { "type": "string", "description": "Alias for networkId or raw CDP requestId" },
                    "urlPattern": { "type": "string", "description": "Query filter: URL substring or wildcard (* / ?)" },
                    "method": { "type": "string", "description": "Query filter: HTTP method (GET, POST, ...)" },
                    "resourceType": { "type": "string", "description": "Query filter: resource type (XHR, Fetch, Document, Script, WebSocket, ...)" },
                    "statusMin": { "type": "integer", "minimum": 0, "maximum": 599, "description": "Query filter: minimum HTTP status" },
                    "statusMax": { "type": "integer", "minimum": 0, "maximum": 599, "description": "Query filter: maximum HTTP status" },
                    "excludeExtensions": { "type": "boolean", "description": "Skip chrome-extension:// and browser internal URLs (default false)" },
                    "includeBody": { "type": "boolean", "description": "Include response body in list/get/har results (default: true for get/har, false for list)" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Max entries returned by list (default 50, newest first)" },
                    "offset": { "type": "integer", "minimum": 0, "description": "Offset into filtered newest-first list (default 0)" },
                    "maxBodyChars": { "type": "integer", "minimum": 1024, "maximum": 200000, "description": "Max characters of body text returned per entry (default 16384)" }
                }
            }),
        },
    ]
}

pub(crate) fn is_capture_tool(name: &str) -> bool {
    matches!(name, "network_capture" | "network_requests")
}

pub(crate) async fn call_capture_tool(
    service: &McpService,
    name: &str,
    args: &Value,
    secrets: &[String],
) -> Result<ToolCallResult, crate::protocol::JsonRpcError> {
    if !args.is_null() && !args.is_object() {
        return Ok(ToolCallResult::error_text(
            "arguments must be a JSON object",
        ));
    }
    let empty = json!({});
    let a = if args.is_null() { &empty } else { args };

    let outcome: Result<Value, String> = if name == "network_capture" {
        exec_network_capture(service, a).await
    } else {
        exec_network_requests(service, a).await
    };
    let mut value = match outcome {
        Ok(v) => v,
        Err(msg) => {
            return Ok(ToolCallResult::error_text(redact_text_with_secrets(
                &msg, secrets,
            )));
        }
    };
    redact_capture_value(&mut value, secrets);
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string());
    Ok(ToolCallResult::ok_text(text))
}

fn is_sensitive_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-whorl-session"
            | "x-api-key"
            | "x-auth-token"
            | "api-key"
    )
}

fn redact_headers_value(v: &mut Value, secrets: &[String]) {
    match v {
        Value::Object(map) => {
            for (hk, hv) in map.iter_mut() {
                if is_sensitive_header(hk) {
                    *hv = Value::String("[REDACTED]".to_string());
                } else if let Some(s) = hv.as_str() {
                    *hv = Value::String(redact_text_with_secrets(s, secrets));
                } else {
                    redact_json_with_secrets(hv, secrets);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(obj) = item.as_object_mut()
                    && let Some(name) = obj.get("name").and_then(Value::as_str)
                    && is_sensitive_header(name)
                    && let Some(val) = obj.get_mut("value")
                {
                    *val = Value::String("[REDACTED]".to_string());
                }
                redact_json_with_secrets(item, secrets);
            }
        }
        _ => {}
    }
}

fn redact_capture_value(value: &mut Value, secrets: &[String]) {
    match value {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let kl = k.to_ascii_lowercase();
                match kl.as_str() {
                    "headers" | "requestheaders" | "responseheaders" => {
                        redact_headers_value(v, secrets);
                    }
                    "postdata" => {
                        if let Some(s) = v.as_str() {
                            *v = Value::String(redact_body_text(s, secrets));
                        } else {
                            redact_capture_value(v, secrets);
                        }
                    }
                    "text" | "body" | "postdatapreview" => {
                        if let Some(s) = v.as_str() {
                            *v = Value::String(redact_body_text(s, secrets));
                        } else {
                            redact_capture_value(v, secrets);
                        }
                    }
                    "querystring" => {
                        redact_name_value_pairs(v, secrets);
                    }
                    "data" => {
                        // WebSocket 帧的 payload 字段名为 data
                        if let Some(s) = v.as_str() {
                            *v = Value::String(redact_body_text(s, secrets));
                        } else {
                            redact_capture_value(v, secrets);
                        }
                    }
                    _ => {
                        redact_capture_value(v, secrets);
                    }
                }
            }
            redact_json_with_secrets(value, secrets);
        }
        Value::Array(arr) => {
            for item in arr {
                redact_capture_value(item, secrets);
            }
        }
        Value::String(s) => {
            // 若字符串本身是序列化后的 JSON（如嵌套在表单/消息字段中的 JSON），解析后按字段脱敏。
            let trimmed = s.trim();
            if (trimmed.starts_with('{') || trimmed.starts_with('['))
                && let Ok(mut nested) = serde_json::from_str::<Value>(trimmed)
            {
                redact_capture_value(&mut nested, secrets);
                if let Ok(encoded) = serde_json::to_string(&nested) {
                    *s = encoded;
                    return;
                }
            }
            *s = redact_text_with_secrets(s, secrets);
        }
        _ => {}
    }
}

fn redact_name_value_pairs(v: &mut Value, secrets: &[String]) {
    match v {
        Value::Array(arr) => {
            for item in arr {
                redact_name_value_pairs(item, secrets);
            }
        }
        Value::Object(map) => {
            let is_sensitive_name = map
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| is_sensitive_header(n) || is_sensitive_param_name(n));
            for (k, val) in map.iter_mut() {
                if k == "value" {
                    if is_sensitive_name {
                        *val = Value::String("[REDACTED]".to_string());
                    } else {
                        redact_capture_value(val, secrets);
                    }
                } else {
                    redact_capture_value(val, secrets);
                }
            }
        }
        _ => {}
    }
}

fn redact_body_text(text: &str, secrets: &[String]) -> String {
    let trimmed = text.trim();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(mut v) = serde_json::from_str::<Value>(trimmed)
    {
        redact_capture_value(&mut v, secrets);
        if let Ok(s) = serde_json::to_string(&v) {
            return s;
        }
    }
    // 二次包裹的 JSON 字符串（例如 WebSocket 消息字符串里再编码了一层 JSON）：
    // 对字符串值再做一次 JSON 尝试解析脱敏。
    if text.contains('=') && !text.contains('\n') && !text.starts_with('{') {
        // URL query 或 x-www-form-urlencoded body：按段脱敏敏感参数名，保留 page 等非敏感参数。
        let mut out = String::with_capacity(text.len());
        for (idx, seg) in text.split('&').enumerate() {
            if idx > 0 {
                out.push('&');
            }
            if let Some((k, _)) = seg.split_once('=') {
                let key_clean = k.trim_start_matches(['?', ' ']);
                if is_sensitive_param_name(key_clean) {
                    out.push_str(key_clean);
                    out.push_str("=[REDACTED]");
                    continue;
                }
            }
            out.push_str(&redact_text_with_secrets(seg, secrets));
        }
        return out;
    }
    redact_text_with_secrets(text, secrets)
}

fn is_sensitive_param_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase().replace(['-', '_'], "");
    matches!(
        lower.as_str(),
        "password"
            | "passwd"
            | "pwd"
            | "token"
            | "accesstoken"
            | "refreshtoken"
            | "idtoken"
            | "apikey"
            | "secret"
            | "clientsecret"
            | "authorization"
            | "session"
            | "sessionid"
            | "cookie"
    )
}

async fn exec_network_capture(service: &McpService, args: &Value) -> Result<Value, String> {
    let default_action =
        if arg_str(args, "leaseId").is_some() || arg_str(args, "windowId").is_some() {
            "start"
        } else {
            "status"
        };
    match arg_str(args, "action").unwrap_or(default_action) {
        "start" => exec_capture_start(service, args).await,
        "stop" => exec_capture_stop(service, args).await,
        "clear" => {
            let handle = find_handle_for_query(service, args)?;
            let filter = EntryFilter::from_args(args);
            let removed = clear_handle(&handle, &filter, None);
            let capturing = lock_capture(&handle).capturing;
            Ok(json!({
                "ok": true,
                "action": "clear",
                "removed": removed,
                "capturing": capturing,
            }))
        }
        "status" => Ok(exec_capture_status(service, args)),
        other => Err(format!(
            "unsupported network_capture action: {other} (expected start|stop|clear|status)"
        )),
    }
}

async fn exec_capture_start(service: &McpService, args: &Value) -> Result<Value, String> {
    let binding = resolve_binding(service, args).await?;
    let existing = find_existing_handle(&service.captures, args, Some(&binding.window_id));

    if let Some(h) = &existing
        && lock_capture(h).capturing
    {
        // 已在抓包：增量更新参数并返回当前状态，同时把新增/遗漏的页面 target 一并纳入。
        {
            let mut guard = lock_capture(h);
            if arg_str(args, "maxEntries").is_some() {
                guard.max_entries = parse_usize(
                    args,
                    "maxEntries",
                    DEFAULT_MAX_ENTRIES,
                    MIN_MAX_ENTRIES,
                    MAX_MAX_ENTRIES,
                );
            }
            if arg_str(args, "maxBodyBytes").is_some() {
                guard.max_body_bytes = parse_usize(
                    args,
                    "maxBodyBytes",
                    DEFAULT_MAX_BODY_BYTES,
                    MIN_BODY_LIMIT_BYTES,
                    MAX_BODY_LIMIT_BYTES,
                );
            }
            if arg_bool(args, "includeBodies").is_some() {
                guard.include_bodies = arg_bool(args, "includeBodies").unwrap_or(false);
            }
            let mut f = EntryFilter::from_args(args);
            f.merge_missing_from(&guard.filter);
            guard.filter = f;
            guard.enforce_capacity();
        }
        // 若调用方这次显式指定了 tabId，而原句柄是全局抓包，直接复用全局缓冲即可。
        let attached = sync_page_targets(&binding.transport, h, binding.tab_id.as_deref()).await;
        let mut summary = capture_summary_json(&lock_capture(h));
        summary["ok"] = json!(true);
        summary["action"] = json!("start");
        summary["attachedTabs"] = json!(attached);
        summary["alreadyRunning"] = json!(true);
        return Ok(json!({
            "ok": true,
            "action": "start",
            "alreadyRunning": true,
            "captureId": summary["captureId"].clone(),
            "capture": summary,
        }));
    }

    let max_entries = parse_usize(
        args,
        "maxEntries",
        DEFAULT_MAX_ENTRIES,
        MIN_MAX_ENTRIES,
        MAX_MAX_ENTRIES,
    );
    let max_body_bytes = parse_usize(
        args,
        "maxBodyBytes",
        DEFAULT_MAX_BODY_BYTES,
        MIN_BODY_LIMIT_BYTES,
        MAX_BODY_LIMIT_BYTES,
    );
    let include_bodies = arg_bool(args, "includeBodies").unwrap_or(false);
    let filter = EntryFilter::from_args(args);

    let handle = Arc::new(Mutex::new(SessionCapture {
        transport: binding.transport.clone(),
        capturing: true,
        window_id: binding.window_id.clone(),
        lease_id: binding.lease_id.clone(),
        tab_id: binding.tab_id.clone(),
        binding_key: binding.key.clone(),
        started_at_ms: whorl_model::now_millis(),
        max_entries,
        max_body_bytes,
        include_bodies,
        filter,
        entries: VecDeque::new(),
        head_offset: 0,
        by_request_id: HashMap::new(),
        attached_pages: HashMap::new(),
        known_page_sessions: HashMap::new(),
        seq_counter: 0,
        total_captured: 0,
        total_dropped: 0,
        bodies_bytes: 0,
    }));

    // 在开启自动附加前订阅事件流，确保初始化窗口期内的 Target.attachedToTarget 不丢。
    let mut pre_events = binding.transport.events();
    let initial_attached = match tokio::time::timeout(
        START_ATTACH_BUDGET,
        attach_initial_pages(
            &binding.transport,
            &handle,
            &mut pre_events,
            binding.tab_id.as_deref(),
        ),
    )
    .await
    {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => {
            lock_capture(&handle).capturing = false;
            return Err(format!("启动网络抓包失败（附加标签页）：{e}"));
        }
        Err(_) => {
            lock_capture(&handle).capturing = false;
            return Err("启动网络抓包超时（附加标签页超时）".to_string());
        }
    };

    service
        .captures
        .lock_sessions()
        .insert(binding.key.clone(), Arc::clone(&handle));

    spawn_capture_loop(
        Arc::clone(&service.captures),
        binding.transport.clone(),
        Arc::clone(&handle),
        pre_events,
    );

    let summary = capture_summary_json(&lock_capture(&handle));
    let targets_info = {
        let g = lock_capture(&handle);
        attached_targets_list(&g)
    };
    Ok(json!({
        "ok": true,
        "action": "start",
        "alreadyRunning": false,
        "captureId": summary["captureId"].clone(),
        "capture": summary,
        "attachedCount": initial_attached,
        "targets": targets_info,
        "note": "Capturing CDP Network events (no Fetch interception, no extra debug port). Query with network_requests; stop with network_capture action=stop."
    }))
}

fn attached_targets_list(g: &SessionCapture) -> Vec<Value> {
    let mut list: Vec<Value> = g
        .attached_pages
        .iter()
        .map(|(sid, tid)| json!({ "sessionId": sid, "targetId": tid }))
        .collect();
    list.sort_by(|a, b| a["targetId"].as_str().cmp(&b["targetId"].as_str()));
    list
}

async fn attach_initial_pages(
    transport: &CaptureTransport,
    handle: &Arc<Mutex<SessionCapture>>,
    events: &mut broadcast::Receiver<CdpEvent>,
    tab_id: Option<&str>,
) -> Result<usize, String> {
    // Playwright 标准模式：Target.setAutoAttach(waitForDebuggerOnStart=true, flatten=true)。
    // - 新标签在首请求发出前先自动附加到当前 CDP 连接并推送 Target.attachedToTarget；
    // - 收到 attachedToTarget 后用 send_nowait 按同一管道写序连发
    //   Network.enable → Page.enable → Runtime.runIfWaitingForDebugger，
    //   既确保 Network 域在导航前开启（抓全首跳），又立即恢复 JS 线程执行；
    // - 单一 attach 机制，不再手动调用 Target.attachToTarget，避免同一 target 产生多个抓包 session。
    transport
        .send(
            None,
            "Target.setAutoAttach",
            json!({
                "autoAttach": true,
                "waitForDebuggerOnStart": true,
                "flatten": true,
            }),
            COMMAND_TIMEOUT,
        )
        .await?;

    // 排空 autoAttach 为当前已存在 target 推送的 attachedToTarget 并立即放行。
    let drain_deadline = tokio::time::Instant::now() + Duration::from_millis(600);
    loop {
        let now = tokio::time::Instant::now();
        if now >= drain_deadline {
            break;
        }
        let wait = (drain_deadline - now).min(Duration::from_millis(40));
        match tokio::time::timeout(wait, events.recv()).await {
            Ok(Ok(ev)) if ev.method == "Target.attachedToTarget" => {
                handle_attached_to_target(transport, handle, &ev, tab_id).await;
            }
            Ok(Ok(_)) | Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
            Err(_) => break,
            Ok(Err(_)) => break,
        }
    }

    let attached_count = lock_capture(handle).attached_pages.len();
    if let Some(want) = tab_id
        && attached_count == 0
    {
        return Err(format!(
            "tabId {want} not found or is not an attachable page target (omit tabId to capture all page tabs)"
        ));
    }

    if attached_count == 0 && tab_id.is_none() {
        let _ = transport
            .send(
                None,
                "Target.createTarget",
                json!({"url": "about:blank"}),
                COMMAND_TIMEOUT,
            )
            .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        drain_attached_events_once(transport, handle, events, tab_id).await;
    }

    // tabId 指定场景兜底：若 autoAttach 未返回该 tab（如它刚创建还未 attach），手动 attach 一次并放行。
    if let Some(want) = tab_id
        && !lock_capture(handle)
            .attached_pages
            .values()
            .any(|t| t == want)
        && let Ok(r) = transport
            .send(
                None,
                "Target.attachToTarget",
                json!({ "targetId": want, "flatten": true }),
                COMMAND_TIMEOUT,
            )
            .await
    {
        if let Some(sid) = r
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let already = lock_capture(handle).attached_pages.contains_key(sid);
            if !already {
                lock_capture(handle)
                    .attached_pages
                    .insert(sid.to_string(), want.to_string());
                let _ = transport
                    .send_nowait(
                        Some(sid),
                        "Network.enable",
                        json!({ "maxPostDataSize": 65536, "maxTotalBufferSize": 64 * 1024 * 1024 }),
                    )
                    .await;
                let _ = transport
                    .send_nowait(Some(sid), "Runtime.runIfWaitingForDebugger", json!({}))
                    .await;
            }
        }
        if !lock_capture(handle)
            .attached_pages
            .values()
            .any(|t| t == want)
        {
            return Err(format!("tabId {want} could not be attached for capture"));
        }
    }

    Ok(lock_capture(handle).attached_pages.len())
}

async fn drain_attached_events_once(
    transport: &CaptureTransport,
    handle: &Arc<Mutex<SessionCapture>>,
    events: &mut broadcast::Receiver<CdpEvent>,
    tab_id: Option<&str>,
) {
    while let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(10), events.recv()).await {
        if ev.method == "Target.attachedToTarget" {
            handle_attached_to_target(transport, handle, &ev, tab_id).await;
        }
    }
}

async fn sync_page_targets(
    transport: &CaptureTransport,
    handle: &Arc<Mutex<SessionCapture>>,
    _tab_filter: Option<&str>,
) -> usize {
    // 已存在页面均由 autoAttach 自动覆盖；若运行期间新开了窗口，可通过 Target.setAutoAttach 重新同步。
    let _ = transport
        .send(
            None,
            "Target.setAutoAttach",
            json!({
                "autoAttach": true,
                "waitForDebuggerOnStart": true,
                "flatten": true,
            }),
            COMMAND_TIMEOUT,
        )
        .await;
    lock_capture(handle).attached_pages.len()
}

async fn detach_own_session(transport: &CaptureTransport, sid: &str) {
    let _ = transport
        .send(
            None,
            "Target.detachFromTarget",
            json!({ "sessionId": sid }),
            Duration::from_secs(2),
        )
        .await;
}

async fn handle_attached_to_target(
    transport: &CaptureTransport,
    handle: &Arc<Mutex<SessionCapture>>,
    ev: &CdpEvent,
    tab_filter: Option<&str>,
) {
    let ty = ev
        .params
        .pointer("/targetInfo/type")
        .and_then(Value::as_str)
        .unwrap_or("");
    let sid = ev
        .params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let tid = ev
        .params
        .pointer("/targetInfo/targetId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if sid.is_empty() || tid.is_empty() {
        return;
    }

    let want_tab = tab_filter
        .map(str::to_string)
        .or_else(|| lock_capture(handle).tab_id.clone());
    let should_capture = ty == "page"
        && lock_capture(handle).capturing
        && want_tab.as_deref().is_none_or(|w| w == tid);

    if !should_capture {
        // 非抓包目标（service_worker/扩展页、非指定 tab、或抓包已停止）立即放行，绝不暂停页面。
        let _ = transport
            .send_nowait(Some(sid), "Runtime.runIfWaitingForDebugger", json!({}))
            .await;
        let transport_c = transport.clone();
        let sid_c = sid.to_string();
        tokio::spawn(async move {
            detach_own_session(&transport_c, &sid_c).await;
        });
        return;
    }

    {
        let mut guard = lock_capture(handle);
        guard
            .attached_pages
            .insert(sid.to_string(), tid.to_string());
        guard
            .known_page_sessions
            .insert(sid.to_string(), tid.to_string());
    }

    // 按同一通道写序连发 Network.enable / Page.enable / Runtime.runIfWaitingForDebugger（不等待回包），
    // 保证 Network 域开启后才恢复渲染进程，新标签与跨进程切换的首个请求 100% 被捕获。
    let _ = transport
        .send_nowait(
            Some(sid),
            "Network.enable",
            json!({ "maxPostDataSize": 65536, "maxTotalBufferSize": 64 * 1024 * 1024 }),
        )
        .await;
    let _ = transport
        .send_nowait(Some(sid), "Page.enable", json!({}))
        .await;
    let _ = transport
        .send_nowait(Some(sid), "Runtime.runIfWaitingForDebugger", json!({}))
        .await;
}
fn spawn_capture_loop(
    manager: Arc<NetworkCaptureManager>,
    transport: CaptureTransport,
    handle: Arc<Mutex<SessionCapture>>,
    mut events: broadcast::Receiver<CdpEvent>,
) {
    tokio::spawn(async move {
        loop {
            if !lock_capture(&handle).capturing {
                break;
            }
            tokio::select! {
                _ = transport.wait_closed() => break,
                ev = events.recv() => {
                    let ev = match ev {
                        Ok(e) => e,
                        Err(broadcast::error::RecvError::Lagged(n)) => {
                            tracing::warn!(lagged = n, "network capture event stream lagged");
                            continue;
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    };
                    let tab_filter = lock_capture(&handle).tab_id.clone();
                    dispatch_event(&transport, &handle, &ev, tab_filter.as_deref()).await;
                }
            }
        }
        // 若因 stop 退出循环，释放本模块附加的会话并关闭 Network 域。
        if !transport.is_closed_check() {
            // 仅当该句柄仍是当前注册的抓包句柄时才关闭连接级 Target.setAutoAttach，
            // 避免 stop 后立即重新 start 时旧循环把新抓包的 autoAttach 关掉。
            let still_current = {
                let key = lock_capture(&handle).binding_key.clone();
                manager
                    .lock_sessions()
                    .get(&key)
                    .is_some_and(|cur| Arc::ptr_eq(cur, &handle))
            };
            cleanup_capture_sessions(&transport, &handle, still_current).await;
        }
    });
}

/// 非阻塞清理抓包会话：用 `send_nowait` 顺序写出 disable / detach / setAutoAttach(false)，
/// 即使某个标签 session 已失效也不会卡住等待 2s 超时。
async fn cleanup_capture_sessions(
    transport: &CaptureTransport,
    handle: &Arc<Mutex<SessionCapture>>,
    close_auto_attach: bool,
) {
    let sessions: Vec<String> = {
        let mut guard = lock_capture(handle);
        guard.capturing = false;
        let sids: Vec<String> = guard.attached_pages.keys().cloned().collect();
        guard.attached_pages.clear();
        sids
    };
    if close_auto_attach {
        let _ = transport
            .send_nowait(
                None,
                "Target.setAutoAttach",
                json!({ "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true }),
            )
            .await;
    }
    for sid in sessions {
        let _ = transport
            .send_nowait(Some(&sid), "Network.disable", json!({}))
            .await;
        let _ = transport
            .send_nowait(None, "Target.detachFromTarget", json!({ "sessionId": sid }))
            .await;
    }
}

impl CaptureTransport {
    fn is_closed_check(&self) -> bool {
        match self {
            Self::Pipe(pc) => pc.is_closed(),
            Self::Ws(c) => c.is_closed(),
        }
    }
}

async fn dispatch_event(
    transport: &CaptureTransport,
    handle: &Arc<Mutex<SessionCapture>>,
    ev: &CdpEvent,
    tab_filter: Option<&str>,
) {
    match ev.method.as_str() {
        "Target.attachedToTarget" => {
            handle_attached_to_target(transport, handle, ev, tab_filter).await;
        }
        "Target.detachedFromTarget" => {
            let sid = ev
                .params
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut guard = lock_capture(handle);
            guard.attached_pages.remove(sid);
        }
        method if method.starts_with("Network.") => {
            if !lock_capture(handle).capturing {
                return;
            }
            // 只接收属于页面（非 service_worker / 扩展等）且符合 tabId 范围的 session 的网络事件。
            let should_handle = {
                let guard = lock_capture(handle);
                guard
                    .known_page_sessions
                    .get(&ev.session_id)
                    .is_some_and(|tid| guard.tab_id.as_deref().is_none_or(|want| want == tid))
            };
            if !should_handle {
                return;
            }
            dispatch_network_event(transport, handle, ev).await;
        }
        _ => {}
    }
}

async fn dispatch_network_event(
    transport: &CaptureTransport,
    handle: &Arc<Mutex<SessionCapture>>,
    ev: &CdpEvent,
) {
    match ev.method.as_str() {
        "Network.requestWillBeSent" => {
            on_request_will_be_sent(handle, ev);
        }
        "Network.requestWillBeSentExtraInfo" => {
            on_request_extra_info(handle, ev);
        }
        "Network.responseReceived" => {
            on_response_received(handle, ev);
        }
        "Network.responseReceivedExtraInfo" => {
            on_response_extra_info(handle, ev);
        }
        "Network.dataReceived" => {
            on_data_received(handle, ev);
        }
        "Network.loadingFinished" => {
            let need_body = mark_loading_finished(handle, ev);
            if need_body {
                let t = transport.clone();
                let h = Arc::clone(handle);
                let sid = ev.session_id.clone();
                let rid = ev
                    .params
                    .get("requestId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                // 异步并发获取响应体，不阻塞后续网络事件消费。
                tokio::spawn(async move {
                    let _ = fetch_body_into(&t, &h, &sid, &rid).await;
                });
            }
        }
        "Network.loadingFailed" => {
            on_loading_failed(handle, ev);
        }
        "Network.webSocketFrameSent" => {
            on_ws_frame(handle, ev, "sent");
        }
        "Network.webSocketFrameReceived" => {
            on_ws_frame(handle, ev, "received");
        }
        _ => {}
    }
}

fn on_request_will_be_sent(handle: &Arc<Mutex<SessionCapture>>, ev: &CdpEvent) {
    let rid = ev
        .params
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(req) = ev.params.get("request") else {
        return;
    };
    if rid.is_empty() {
        return;
    }
    let mut guard = lock_capture(handle);
    if !guard.capturing {
        return;
    }

    let redirect_resp = ev.params.get("redirectResponse").filter(|v| !v.is_null());
    let existing_active_idx = guard.active_pos(&ev.session_id, rid);

    if let (Some(idx), Some(rr)) = (existing_active_idx, redirect_resp) {
        // 重定向：先把 3xx 响应归档到上一跳，再把上一跳标记为 redirect_hop，为新一跳建立独立条目。
        let mut prev = guard.entries[idx].clone();
        apply_response_fields(&mut prev, rr);
        prev.finished_at_ms = Some(whorl_model::now_millis());
        prev.redirect_url = rr
            .get("headers")
            .and_then(|h| h.get("location").or_else(|| h.get("Location")))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        prev.is_redirect_hop = true;
        guard.entries[idx] = prev;
    } else if redirect_resp.is_none()
        && let Some(idx) = existing_active_idx
    {
        // 极个别重发场景（非重定向事件重复）直接更新原活跃条目，避免重复项。
        let url = req.get("url").and_then(Value::as_str).unwrap_or("");
        if guard.entries[idx].url == url && guard.entries[idx].finished_at_ms.is_none() {
            guard.entries[idx].request_headers = req.get("headers").cloned().unwrap_or(Value::Null);
            return;
        }
    }

    let url = req
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let method = req
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET")
        .to_string();
    let resource_type = ev
        .params
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("Other")
        .to_string();

    // 记录期过滤：非匹配项不占用环形缓冲（注意仍不拦截、不影响页面）。
    if !filter_matches_request(&guard.filter, &url, &method, &resource_type) {
        return;
    }

    let post_data = req
        .get("postData")
        .and_then(Value::as_str)
        .map(str::to_string);
    let has_post_data_entries = req
        .get("postDataEntries")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    let post_data_truncated = post_data.is_none() && has_post_data_entries;
    let wall_time = ev
        .params
        .get("wallTime")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let target_id = guard
        .attached_pages
        .get(&ev.session_id)
        .cloned()
        .unwrap_or_default();

    guard.seq_counter += 1;
    let seq = guard.seq_counter;
    let mut entry = CaptureEntry {
        seq,
        request_id: rid.to_string(),
        session_id: ev.session_id.clone(),
        target_id,
        loader_id: ev
            .params
            .get("loaderId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        frame_id: ev
            .params
            .get("frameId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        initiator_type: ev
            .params
            .pointer("/initiator/type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        url,
        method,
        resource_type,
        request_headers: req
            .get("headers")
            .cloned()
            .unwrap_or(Value::Object(Default::default())),
        post_data,
        post_data_truncated,
        started_at_ms: if wall_time > 0.0 {
            (wall_time * 1000.0).round() as i64
        } else {
            whorl_model::now_millis()
        },
        ..CaptureEntry::default()
    };
    entry.seq = seq;
    guard.push_entry(entry);
}

fn filter_matches_request(
    filter: &EntryFilter,
    url: &str,
    method: &str,
    resource_type: &str,
) -> bool {
    if filter.exclude_extensions
        && (url.starts_with("chrome-extension://")
            || url.starts_with("chrome://")
            || url.starts_with("devtools://"))
    {
        return false;
    }
    if let Some(m) = &filter.method
        && !method.eq_ignore_ascii_case(m)
    {
        return false;
    }
    if let Some(rt) = &filter.resource_type
        && !resource_type.to_ascii_lowercase().contains(rt.as_str())
    {
        return false;
    }
    if let Some(pat) = &filter.url_pattern {
        if pat.contains('*') || pat.contains('?') {
            if !wildcard_match(pat, url) {
                return false;
            }
        } else if !url.to_lowercase().contains(&pat.to_lowercase()) {
            return false;
        }
    }
    // statusMin/statusMax 只影响查询（在响应回来前无法预知状态），不在记录期丢弃未完成的请求。
    true
}

fn on_request_extra_info(handle: &Arc<Mutex<SessionCapture>>, ev: &CdpEvent) {
    let rid = ev
        .params
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if rid.is_empty() {
        return;
    }
    let mut guard = lock_capture(handle);
    if let Some(idx) = guard.active_pos(&ev.session_id, rid)
        && let Some(h) = ev.params.get("headers")
    {
        guard.entries[idx].request_headers = h.clone();
    }
}

fn apply_response_fields(entry: &mut CaptureEntry, resp: &Value) {
    entry.status = resp.get("status").and_then(Value::as_f64).map(|s| s as u16);
    entry.status_text = resp
        .get("statusText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    entry.mime_type = resp
        .get("mimeType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    entry.response_headers = resp
        .get("headers")
        .cloned()
        .unwrap_or(Value::Object(Default::default()));
    if let Some(len) = resp.get("encodedDataLength").and_then(Value::as_f64) {
        entry.encoded_data_length = entry.encoded_data_length.max(len);
    }
    entry.from_cache = resp
        .get("fromDiskCache")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || resp
            .get("fromServiceWorker")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    entry.protocol = resp
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if let Some(addr) = resp.get("remoteIPAddress").and_then(Value::as_str) {
        entry.remote_ip_address = addr.to_string();
    }
    if let Some(port) = resp.get("remotePort").and_then(Value::as_i64) {
        entry.remote_port = Some(port);
    }
}

fn on_response_received(handle: &Arc<Mutex<SessionCapture>>, ev: &CdpEvent) {
    let rid = ev
        .params
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(resp) = ev.params.get("response") else {
        return;
    };
    if rid.is_empty() {
        return;
    }
    let mut guard = lock_capture(handle);
    let status_filter_mismatch = {
        let filter = &guard.filter;
        if let Some(code) = resp.get("status").and_then(Value::as_u64).map(|s| s as u16) {
            filter.status_min.is_some_and(|min| code < min)
                || filter.status_max.is_some_and(|max| code > max)
        } else {
            false
        }
    };
    if status_filter_mismatch {
        return;
    }
    if let Some(idx) = guard.active_pos(&ev.session_id, rid) {
        apply_response_fields(&mut guard.entries[idx], resp);
        guard.entries[idx].session_id = ev.session_id.clone();
        guard.entries[idx].response_received_at_ms = Some(whorl_model::now_millis());
        if let Some(rt) = ev.params.get("type").and_then(Value::as_str)
            && (guard.entries[idx].resource_type.is_empty()
                || guard.entries[idx].resource_type == "Other")
        {
            guard.entries[idx].resource_type = rt.to_string();
        }
    } else {
        // 兜底：跨进程导航/冷启动首跳时，requestWillBeSent 可能发生在 attach 前的旧 session 上，
        // 这里按 response.url 补建一条响应记录，保证首跳请求不会从抓包结果里消失。
        let url = resp
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let method = ev
            .params
            .get("request")
            .and_then(|r| r.get("method"))
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .to_string();
        let resource_type = ev
            .params
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("Document")
            .to_string();
        if url.is_empty()
            || !guard.filter.matches(&CaptureEntry {
                url: url.clone(),
                method: method.clone(),
                resource_type: resource_type.clone(),
                status: resp.get("status").and_then(Value::as_f64).map(|s| s as u16),
                ..CaptureEntry::default()
            })
            || !filter_matches_request(&guard.filter, &url, &method, &resource_type)
        {
            return;
        }
        guard.seq_counter += 1;
        let seq = guard.seq_counter;
        let mut entry = CaptureEntry {
            seq,
            request_id: rid.to_string(),
            session_id: ev.session_id.clone(),
            target_id: guard
                .attached_pages
                .get(&ev.session_id)
                .cloned()
                .unwrap_or_default(),
            url: url.clone(),
            method,
            resource_type,
            started_at_ms: ev
                .params
                .get("response")
                .and_then(|r| r.get("responseTime"))
                .and_then(Value::as_f64)
                .map(|t| (t * 1000.0).round() as i64)
                .unwrap_or_else(whorl_model::now_millis),
            ..CaptureEntry::default()
        };
        apply_response_fields(&mut entry, resp);
        entry.response_received_at_ms = Some(whorl_model::now_millis());
        guard.push_entry(entry);
    }
}

fn on_response_extra_info(handle: &Arc<Mutex<SessionCapture>>, ev: &CdpEvent) {
    let rid = ev
        .params
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if rid.is_empty() {
        return;
    }
    let mut guard = lock_capture(handle);
    if let Some(idx) = guard.active_pos(&ev.session_id, rid) {
        if let Some(h) = ev.params.get("headers").and_then(Value::as_object)
            && let Some(existing) = guard.entries[idx].response_headers.as_object_mut()
        {
            for (k, v) in h {
                existing.insert(k.clone(), v.clone());
            }
        }
        if let Some(code) = ev.params.get("statusCode").and_then(Value::as_u64) {
            guard.entries[idx].status = Some(code as u16);
        }
    }
}

fn on_data_received(handle: &Arc<Mutex<SessionCapture>>, ev: &CdpEvent) {
    let rid = ev
        .params
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let len = ev
        .params
        .get("encodedDataLength")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if rid.is_empty() {
        return;
    }
    let mut guard = lock_capture(handle);
    if let Some(idx) = guard.active_pos(&ev.session_id, rid) {
        guard.entries[idx].encoded_data_length = guard.entries[idx].encoded_data_length.max(len);
    }
}

fn mark_loading_finished(handle: &Arc<Mutex<SessionCapture>>, ev: &CdpEvent) -> bool {
    let rid = ev
        .params
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if rid.is_empty() {
        return false;
    }
    let now_ms = whorl_model::now_millis();
    {
        let mut guard = lock_capture(handle);
        if let Some(idx) = guard.active_pos(&ev.session_id, rid) {
            guard.entries[idx].session_id = ev.session_id.clone();
            guard.entries[idx].finished_at_ms = Some(now_ms);
            if let Some(len) = ev.params.get("encodedDataLength").and_then(Value::as_f64) {
                guard.entries[idx].encoded_data_length =
                    guard.entries[idx].encoded_data_length.max(len);
            }
            let include = guard.include_bodies;
            include
                && guard.entries[idx].status != Some(204)
                && guard.entries[idx].status != Some(304)
        } else {
            false
        }
    }
}

fn on_loading_failed(handle: &Arc<Mutex<SessionCapture>>, ev: &CdpEvent) {
    let rid = ev
        .params
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if rid.is_empty() {
        return;
    }
    let mut guard = lock_capture(handle);
    if let Some(idx) = guard.active_pos(&ev.session_id, rid) {
        guard.entries[idx].failed = true;
        guard.entries[idx].finished_at_ms = Some(whorl_model::now_millis());
        guard.entries[idx].error_text = ev
            .params
            .get("errorText")
            .and_then(Value::as_str)
            .unwrap_or("request failed")
            .to_string();
        guard.entries[idx].canceled = ev
            .params
            .get("canceled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
}

fn on_ws_frame(handle: &Arc<Mutex<SessionCapture>>, ev: &CdpEvent, direction: &'static str) {
    let rid = ev
        .params
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if rid.is_empty() {
        return;
    }
    let resp = ev.params.get("response");
    let opcode = resp
        .and_then(|r| r.get("opcode"))
        .and_then(Value::as_i64)
        .unwrap_or(1);
    let raw = resp
        .and_then(|r| r.get("payloadData"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let truncated = raw.chars().count() > 8192;
    let data: String = raw.chars().take(8192).collect();
    let mut guard = lock_capture(handle);
    if let Some(idx) = guard.active_pos(&ev.session_id, rid) {
        let frames = &mut guard.entries[idx].ws_frames;
        if frames.len() >= MAX_WS_FRAMES_PER_ENTRY {
            frames.pop_front();
        }
        frames.push_back(WsFrame {
            at_ms: whorl_model::now_millis(),
            direction,
            opcode,
            data,
            truncated,
        });
    }
}

async fn fetch_body_into(
    transport: &CaptureTransport,
    handle: &Arc<Mutex<SessionCapture>>,
    sid: &str,
    rid: &str,
) -> Result<BodyRecord, String> {
    // 尝试条目当前记录的 session（跨进程导航后新 session 持有响应体），失败再回退传入 sid。
    let preferred_sid = {
        let guard = lock_capture(handle);
        if let Some(idx) = guard.active_pos(sid, rid) {
            if let Some(b) = &guard.entries[idx].body {
                return Ok(b.clone());
            }
            guard.entries[idx].session_id.clone()
        } else {
            sid.to_string()
        }
    };
    let mut res = transport
        .send(
            Some(&preferred_sid),
            "Network.getResponseBody",
            json!({ "requestId": rid }),
            Duration::from_secs(5),
        )
        .await;
    if res.is_err() && preferred_sid != sid {
        res = transport
            .send(
                Some(sid),
                "Network.getResponseBody",
                json!({ "requestId": rid }),
                Duration::from_secs(5),
            )
            .await;
    }
    let res = res?;
    let raw_text = res
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let base64_encoded = res
        .get("base64Encoded")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let max_bytes = lock_capture(handle).max_body_bytes;

    let (stored_text, size_bytes, truncated, is_b64) = if base64_encoded {
        match BASE64.decode(raw_text.as_bytes()) {
            Ok(bytes) => {
                let total = bytes.len();
                let take = total.min(max_bytes);
                let slice = &bytes[..take];
                if let Ok(s) = std::str::from_utf8(slice) {
                    (s.to_string(), total, total > max_bytes, false)
                } else {
                    (BASE64.encode(slice), slice.len(), total > max_bytes, true)
                }
            }
            Err(_) => {
                let len = raw_text.len();
                let slice: String = raw_text.chars().take(max_bytes).collect();
                (slice, len, len > max_bytes, true)
            }
        }
    } else {
        let bytes = raw_text.as_bytes();
        let total = bytes.len();
        if total > max_bytes {
            let mut end = max_bytes;
            while end > 0 && !raw_text.is_char_boundary(end) {
                end -= 1;
            }
            (raw_text[..end].to_string(), total, true, false)
        } else {
            (raw_text, total, false, false)
        }
    };

    let record = BodyRecord {
        text: stored_text,
        base64_encoded: is_b64,
        size_bytes,
        truncated,
    };
    let mut guard = lock_capture(handle);
    if let Some(idx) = guard.active_pos(sid, rid) {
        if let Some(prev) = &guard.entries[idx].body {
            guard.bodies_bytes = guard.bodies_bytes.saturating_sub(prev.size_bytes);
        }
        guard.bodies_bytes = guard.bodies_bytes.saturating_add(record.size_bytes);
        guard.entries[idx].body = Some(record.clone());
    }
    Ok(record)
}

fn format_entry_summary(e: &CaptureEntry) -> Value {
    let duration_ms = e
        .finished_at_ms
        .map(|end| (end - e.started_at_ms).max(0) as f64);
    let mut post_preview = e.post_data.as_deref().unwrap_or("").to_string();
    if post_preview.chars().count() > 512 {
        post_preview = post_preview.chars().take(512).collect::<String>() + "…";
    }
    json!({
        "networkId": format!("req_{}", e.seq),
        "requestId": e.request_id,
        "url": e.url,
        "method": e.method,
        "resourceType": e.resource_type,
        "status": e.status,
        "statusText": e.status_text,
        "mimeType": e.mime_type,
        "fromCache": e.from_cache,
        "encodedDataLength": e.encoded_data_length.round() as i64,
        "startTime": e.started_at_ms,
        "durationMs": duration_ms.map(|d| (d * 10.0).round() / 10.0),
        "finished": e.finished_at_ms.is_some(),
        "failed": e.failed,
        "canceled": e.canceled,
        "errorText": e.error_text,
        "targetId": e.target_id,
        "redirectUrl": e.redirect_url,
        "hasPostData": e.post_data.is_some() || e.post_data_truncated,
        "postDataPreview": post_preview,
        "hasBody": e.body.is_some(),
        "webSocketFrameCount": e.ws_frames.len(),
    })
}

fn ws_frames_json(e: &CaptureEntry) -> Vec<Value> {
    e.ws_frames
        .iter()
        .map(|f| {
            json!({
                "time": f.at_ms,
                "direction": f.direction,
                "opcode": f.opcode,
                "data": f.data,
                "truncated": f.truncated,
            })
        })
        .collect()
}

fn entry_detail_json(e: &CaptureEntry, include_body: bool, max_body_chars: usize) -> Value {
    let mut post_data = e.post_data.clone();
    if let Some(pd) = &post_data
        && pd.chars().count() > max_body_chars
    {
        post_data = Some(pd.chars().take(max_body_chars).collect::<String>() + "…[truncated]");
    }
    let body_json = if include_body {
        match &e.body {
            Some(b) => {
                let chars: Vec<char> = b.text.chars().collect();
                let total_chars = chars.len();
                let text = if chars.len() > max_body_chars {
                    chars.into_iter().take(max_body_chars).collect::<String>() + "…[truncated]"
                } else {
                    b.text.clone()
                };
                json!({
                    "text": text,
                    "base64Encoded": b.base64_encoded,
                    "sizeBytes": b.size_bytes,
                    "truncated": b.truncated || total_chars > max_body_chars,
                })
            }
            None => Value::Null,
        }
    } else {
        Value::Null
    };
    json!({
        "networkId": format!("req_{}", e.seq),
        "requestId": e.request_id,
        "sessionId": e.session_id,
        "targetId": e.target_id,
        "loaderId": e.loader_id,
        "frameId": e.frame_id,
        "initiatorType": e.initiator_type,
        "url": e.url,
        "method": e.method,
        "resourceType": e.resource_type,
        "requestHeaders": e.request_headers,
        "postData": post_data,
        "postDataTruncated": e.post_data_truncated,
        "startTime": e.started_at_ms,
        "responseReceivedAt": e.response_received_at_ms,
        "finishedAt": e.finished_at_ms,
        "status": e.status,
        "statusText": e.status_text,
        "mimeType": e.mime_type,
        "responseHeaders": e.response_headers,
        "redirectUrl": e.redirect_url,
        "encodedDataLength": e.encoded_data_length.round() as i64,
        "protocol": e.protocol,
        "remoteIPAddress": e.remote_ip_address,
        "remotePort": e.remote_port,
        "fromCache": e.from_cache,
        "failed": e.failed,
        "canceled": e.canceled,
        "errorText": e.error_text,
        "body": body_json,
        "webSocketFrames": ws_frames_json(e),
    })
}

fn find_handle_for_query(
    service: &McpService,
    args: &Value,
) -> Result<Arc<Mutex<SessionCapture>>, String> {
    if let Some(h) = find_existing_handle(&service.captures, args, arg_str(args, "windowId")) {
        return Ok(h);
    }
    // windowId 可能是窗口名称或 seq：解析成真实 id 后再找一次。
    if let Some(wid) = arg_str(args, "windowId")
        && let Ok(w) = resolve_window_ref(&service.store, wid)
        && let Some(h) = find_existing_handle(
            &service.captures,
            &json!({"windowId": w.id, "tabId": args.get("tabId")}),
            Some(&w.id),
        )
    {
        return Ok(h);
    }
    if let Some(cid) = arg_str(args, "captureId") {
        let map = service.captures.lock_sessions();
        if let Some(h) = map.get(cid) {
            return Ok(Arc::clone(h));
        }
        for h in map.values() {
            if lock_capture(h).binding_key == cid {
                return Ok(Arc::clone(h));
            }
        }
    }
    if arg_str(args, "leaseId").is_some()
        || arg_str(args, "windowId").is_some()
        || arg_str(args, "captureId").is_some()
    {
        return Err(
            "no network capture found for this session; call network_capture action=start first"
                .to_string(),
        );
    }
    Err("missing leaseId / windowId (or captureId) for network_requests".to_string())
}

async fn exec_network_requests(service: &McpService, args: &Value) -> Result<Value, String> {
    let action = arg_str(args, "action").unwrap_or("list");
    let filter = EntryFilter::from_args(args);

    if action == "clear" {
        if arg_bool(args, "all") == Some(true)
            && arg_str(args, "leaseId").is_none()
            && arg_str(args, "windowId").is_none()
            && arg_str(args, "captureId").is_none()
            && arg_str(args, "networkId").is_none()
            && arg_str(args, "requestId").is_none()
        {
            let handles: Vec<_> = service.captures.lock_sessions().values().cloned().collect();
            let mut removed = 0;
            for h in handles {
                removed += clear_handle(&h, &EntryFilter::default(), None);
            }
            return Ok(
                json!({ "ok": true, "action": "clear", "removed": removed, "scope": "all" }),
            );
        }
        let handle = find_handle_for_query(service, args)?;
        let nid = arg_str(args, "networkId").or_else(|| arg_str(args, "requestId"));
        let removed = clear_handle(&handle, &filter, nid);
        return Ok(json!({ "ok": true, "action": "clear", "removed": removed }));
    }

    let handle = find_handle_for_query(service, args)?;

    match action {
        "list" => {
            let limit = parse_usize(args, "limit", DEFAULT_LIST_LIMIT, 1, MAX_LIST_LIMIT);
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let include_body = arg_bool(args, "includeBody").unwrap_or(false);
            let max_chars = parse_usize(
                args,
                "maxBodyChars",
                DEFAULT_RETURN_BODY_CHARS,
                MIN_BODY_LIMIT_BYTES,
                MAX_RETURN_BODY_CHARS,
            );
            let guard = lock_capture(&handle);
            let matched: Vec<&CaptureEntry> = guard
                .entries
                .iter()
                .rev()
                .filter(|e| filter.matches(e))
                .collect();
            let total_matched = matched.len();
            let items: Vec<Value> = matched
                .into_iter()
                .skip(offset)
                .take(limit)
                .map(|e| {
                    if include_body {
                        let mut v = entry_detail_json(e, true, max_chars);
                        if let Some(obj) = v.as_object_mut() {
                            obj.remove("requestHeaders");
                            obj.remove("responseHeaders");
                            obj.remove("webSocketFrames");
                        }
                        v
                    } else {
                        format_entry_summary(e)
                    }
                })
                .collect();
            Ok(json!({
                "capturing": guard.capturing,
                "totalBuffered": guard.entries.len(),
                "totalMatched": total_matched,
                "offset": offset,
                "limit": limit,
                "count": items.len(),
                "requests": items,
            }))
        }
        "get" | "getBody" | "body" => {
            let nid = arg_str(args, "networkId")
                .or_else(|| arg_str(args, "requestId"))
                .ok_or("missing required parameter: networkId (or requestId)")?;
            let max_chars = parse_usize(
                args,
                "maxBodyChars",
                DEFAULT_RETURN_BODY_CHARS,
                MIN_BODY_LIMIT_BYTES,
                MAX_RETURN_BODY_CHARS,
            );
            let is_body_only = action == "getBody" || action == "body";
            let want_body = is_body_only
                || arg_bool(args, "includeBody").unwrap_or(arg_bool(args, "body").unwrap_or(true));

            let found = {
                let guard = lock_capture(&handle);
                guard.entry_by_public_id(nid).map(|e| {
                    (
                        e.session_id.clone(),
                        e.request_id.clone(),
                        e.body.clone(),
                        e.status != Some(204) && e.status != Some(304) && !e.failed,
                        e.resource_type.eq_ignore_ascii_case("websocket"),
                    )
                })
            };
            let Some((sid, rid, cached_body, can_fetch, is_ws)) = found else {
                return Err(format!("network entry not found: {nid}"));
            };

            let mut body_rec = cached_body;
            let mut body_error: Option<String> = None;
            if want_body && body_rec.is_none() && can_fetch && !is_ws {
                let transport = lock_capture(&handle).transport.clone();
                match tokio::time::timeout(
                    DETAIL_FETCH_BUDGET,
                    fetch_body_into(&transport, &handle, &sid, &rid),
                )
                .await
                {
                    Ok(Ok(b)) => body_rec = Some(b),
                    Ok(Err(e)) => body_error = Some(e),
                    Err(_) => body_error = Some("get response body timed out".to_string()),
                }
            }

            if is_body_only {
                return Ok(match body_rec {
                    Some(b) => {
                        let count = b.text.chars().count();
                        let text: String = b.text.chars().take(max_chars).collect();
                        json!({
                            "networkId": format!("req_{}", {
                                let guard = lock_capture(&handle);
                                guard.active_pos(&sid, &rid).map(|i| guard.entries[i].seq).unwrap_or(0)
                            }),
                            "requestId": rid,
                            "body": text,
                            "base64Encoded": b.base64_encoded,
                            "sizeBytes": b.size_bytes,
                            "truncated": b.truncated || count > max_chars,
                        })
                    }
                    None => json!({
                        "requestId": rid,
                        "body": null,
                        "error": body_error,
                        "note": "Response body is not available (request still pending, failed, WebSocket handshake, or evicted by Chromium)."
                    }),
                });
            }

            let guard = lock_capture(&handle);
            let detail = guard
                .active_pos("", &rid)
                .and_then(|idx| guard.entries.get(idx))
                .map(|e| entry_detail_json(e, body_rec.is_some(), max_chars))
                .unwrap_or_else(|| json!({ "requestId": rid }));
            drop(guard);
            let mut out = detail;
            if let Some(err) = body_error
                && let Some(obj) = out.as_object_mut()
            {
                obj.insert("bodyError".into(), json!(err));
            }
            Ok(json!({ "entry": out }))
        }
        "har" => {
            let limit = parse_usize(args, "limit", 500, 1, HAR_MAX_ENTRIES);
            let include_body = arg_bool(args, "includeBody").unwrap_or(true);
            let max_chars = parse_usize(
                args,
                "maxBodyChars",
                DEFAULT_RETURN_BODY_CHARS,
                MIN_BODY_LIMIT_BYTES,
                MAX_RETURN_BODY_CHARS,
            );
            let (entries, started, count) = {
                let guard = lock_capture(&handle);
                let filtered: Vec<&CaptureEntry> = guard
                    .entries
                    .iter()
                    .filter(|e| filter.matches(e))
                    .take(limit)
                    .collect();
                let count = filtered.len();
                let items = filtered
                    .into_iter()
                    .map(|e| har_entry(e, include_body, max_chars))
                    .collect::<Vec<_>>();
                (items, guard.started_at_ms, count)
            };
            let pages = build_har_pages(&handle);
            Ok(json!({
                "log": {
                    "version": "1.2",
                    "creator": { "name": "Whorl MCP Network Capture", "version": env!("CARGO_PKG_VERSION") },
                    "pages": pages,
                    "entries": entries,
                },
                "meta": {
                    "startedAt": started,
                    "count": count,
                }
            }))
        }
        other => Err(format!(
            "unsupported network_requests action: {other} (expected list|get|getBody|har|clear)"
        )),
    }
}

fn clear_handle(
    h: &Arc<Mutex<SessionCapture>>,
    filter: &EntryFilter,
    single_nid: Option<&str>,
) -> usize {
    let mut guard = lock_capture(h);
    let before = guard.entries.len();
    if let Some(nid) = single_nid {
        guard.entries.retain(|e| {
            let matches_id =
                e.request_id == nid || e.seq.to_string() == nid || format!("req_{}", e.seq) == nid;
            !matches_id
        });
    } else if filter.is_empty() {
        guard.entries.clear();
    } else {
        guard.entries.retain(|e| !filter.matches(e));
    }
    let removed = before - guard.entries.len();
    guard.bodies_bytes = guard
        .entries
        .iter()
        .filter_map(|e| e.body.as_ref().map(|b| b.size_bytes))
        .sum();
    guard.rebuild_indexes();
    removed
}

async fn exec_capture_stop(service: &McpService, args: &Value) -> Result<Value, String> {
    let handle = find_handle_for_query(service, args)?;
    let transport = lock_capture(&handle).transport.clone();
    cleanup_capture_sessions(&transport, &handle, true).await;
    let mut out = capture_summary_json(&lock_capture(&handle));
    out["ok"] = json!(true);
    out["action"] = json!("stop");
    Ok(out)
}

fn exec_capture_status(service: &McpService, args: &Value) -> Value {
    if let Some(h) = find_existing_handle(&service.captures, args, arg_str(args, "windowId")) {
        return json!({
            "ok": true,
            "action": "status",
            "capture": capture_summary_json(&lock_capture(&h)),
        });
    }
    if arg_str(args, "leaseId").is_none() && arg_str(args, "windowId").is_none() {
        let map = service.captures.lock_sessions();
        let list: Vec<Value> = map
            .values()
            .map(|h| capture_summary_json(&lock_capture(h)))
            .collect();
        return json!({ "ok": true, "action": "status", "captures": list, "count": list.len() });
    }
    json!({
        "ok": true,
        "action": "status",
        "capturing": false,
        "capture": null,
        "note": "No network capture for this session; call network_capture action=start to begin."
    })
}

fn capture_summary_json(g: &SessionCapture) -> Value {
    json!({
        "captureId": g.binding_key,
        "windowId": g.window_id,
        "leaseId": g.lease_id,
        "tabId": g.tab_id,
        "capturing": g.capturing,
        "startedAt": g.started_at_ms,
        "bufferedCount": g.entries.len(),
        "totalCaptured": g.total_captured,
        "totalDropped": g.total_dropped,
        "maxEntries": g.max_entries,
        "maxBodyBytes": g.max_body_bytes,
        "includeBodies": g.include_bodies,
        "attachedTargets": g.attached_pages.len(),
        "bodiesBytes": g.bodies_bytes,
        "filter": g.filter.to_json(),
    })
}

fn to_har_headers(headers: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(obj) = headers.as_object() {
        for (k, v) in obj {
            let val = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            out.push(json!({ "name": k, "value": val }));
        }
    }
    out
}

fn parse_query_string(url: &str) -> Vec<Value> {
    let Some((_, q)) = url.split_once('?') else {
        return Vec::new();
    };
    let q = q.split('#').next().unwrap_or("");
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            json!({ "name": k, "value": v })
        })
        .collect()
}

fn chrono_iso8601_from_millis(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Utc
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| "1970-01-01T00:00:00.000Z".to_string())
}

fn header_lookup_ci<'a>(headers: &'a Value, name: &str) -> Option<&'a str> {
    let obj = headers.as_object()?;
    obj.get(name)
        .or_else(|| {
            obj.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        })
        .and_then(Value::as_str)
}

fn har_entry(e: &CaptureEntry, include_body: bool, max_chars: usize) -> Value {
    let post_data = e.post_data.as_ref().map(|pd| {
        json!({
            "mimeType": header_lookup_ci(&e.request_headers, "Content-Type").unwrap_or("application/octet-stream"),
            "text": pd.chars().take(max_chars).collect::<String>(),
        })
    });
    let body_obj = e.body.as_ref();
    let mut content = json!({
        "size": body_obj.map_or(0, |b| b.size_bytes),
        "mimeType": e.mime_type,
    });
    if include_body && let Some(b) = body_obj {
        content["text"] = json!(b.text.chars().take(max_chars).collect::<String>());
        if b.base64_encoded {
            content["encoding"] = json!("base64");
        }
    }
    let time_ms = e
        .finished_at_ms
        .map(|end| (end - e.started_at_ms).max(0) as f64)
        .unwrap_or(0.0);
    json!({
        "startedDateTime": chrono_iso8601_from_millis(e.started_at_ms),
        "time": time_ms,
        "request": {
            "method": e.method,
            "url": e.url,
            "httpVersion": e.protocol,
            "headers": to_har_headers(&e.request_headers),
            "queryString": parse_query_string(&e.url),
            "cookies": [],
            "headersSize": -1,
            "bodySize": e.post_data.as_ref().map(|p| p.len()).unwrap_or(0),
            "postData": post_data,
        },
        "response": {
            "status": e.status.unwrap_or(0),
            "statusText": e.status_text,
            "httpVersion": e.protocol,
            "headers": to_har_headers(&e.response_headers),
            "cookies": [],
            "content": content,
            "redirectURL": header_lookup_ci(&e.response_headers, "location").unwrap_or(""),
            "headersSize": -1,
            "bodySize": e.encoded_data_length.round() as i64,
        },
        "cache": {},
        "timings": {
            "blocked": -1,
            "dns": -1,
            "connect": -1,
            "send": 0,
            "wait": time_ms,
            "receive": 0,
            "ssl": -1,
        },
        "comment": format!("networkId=req_{}", e.seq),
    })
}

fn build_har_pages(handle: &Arc<Mutex<SessionCapture>>) -> Vec<Value> {
    let g = lock_capture(handle);
    vec![json!({
        "startedDateTime": chrono_iso8601_from_millis(g.started_at_ms),
        "id": "page_1",
        "title": format!("Whorl window {}", g.window_id),
        "pageTimings": { "onContentLoad": -1, "onLoad": -1 },
    })]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matching_handles_star_and_question() {
        assert!(wildcard_match(
            "https://api.example.com/*",
            "https://api.example.com/v1/users?a=1"
        ));
        assert!(wildcard_match(
            "*/login?*",
            "https://example.com/login?next=/home"
        ));
        assert!(!wildcard_match("*.png", "https://example.com/a.js"));
        assert!(wildcard_match(
            "https://example.com/??",
            "https://example.com/ab"
        ));
    }

    #[test]
    fn redact_capture_scrubs_sensitive_headers_and_json_bodies() {
        let mut v = json!({
            "requestHeaders": {
                "Authorization": "Bearer super-secret-token",
                "Cookie": "session=abc123secret",
                "X-Custom": "ok"
            },
            "postData": "{\"username\":\"alice\",\"password\":\"p@ssw0rd\"}",
            "url": "https://user:pass@example.com/login?token=abcd1234&page=1",
            "networkId": "req_3"
        });
        redact_capture_value(&mut v, &[]);
        assert_eq!(v["requestHeaders"]["Authorization"], json!("[REDACTED]"));
        assert_eq!(v["requestHeaders"]["Cookie"], json!("[REDACTED]"));
        assert_eq!(v["requestHeaders"]["X-Custom"], json!("ok"));
        assert_eq!(v["networkId"], json!("req_3"));
        assert!(
            !v["postData"].as_str().unwrap_or("").contains("p@ssw0rd"),
            "{v}"
        );
        assert!(v["url"].as_str().unwrap_or("").contains("page=1"), "{v}");
        assert!(!v["url"].as_str().unwrap_or("").contains("abcd1234"), "{v}");
    }

    #[tokio::test]
    async fn redirect_chain_and_ring_buffer_indices_stay_consistent() {
        // 用真实事件处理函数驱动一次重定向：R1 的 301 -> R1 的 200。
        let handle = Arc::new(Mutex::new(SessionCapture {
            transport: {
                let tmp = tempfile::tempdir().unwrap();
                let rpath = tmp.path().join("r2.pipe");
                let wpath = tmp.path().join("w2.pipe");
                tokio::fs::write(&rpath, b"").await.unwrap();
                let reader = tokio::fs::File::open(&rpath).await.unwrap();
                let writer = tokio::fs::File::create(&wpath).await.unwrap();
                CaptureTransport::Pipe(PipeCdp::new(reader, writer))
            },
            capturing: true,
            window_id: "w".into(),
            lease_id: None,
            tab_id: None,
            binding_key: "win:w|tab:".into(),
            started_at_ms: 0,
            max_entries: 10,
            max_body_bytes: 1024,
            include_bodies: false,
            filter: EntryFilter::default(),
            entries: VecDeque::new(),
            head_offset: 0,
            by_request_id: HashMap::new(),
            attached_pages: HashMap::new(),
            known_page_sessions: HashMap::new(),
            seq_counter: 0,
            total_captured: 0,
            total_dropped: 0,
            bodies_bytes: 0,
        }));
        on_request_will_be_sent(
            &handle,
            &CdpEvent {
                method: "Network.requestWillBeSent".into(),
                session_id: "S1".into(),
                params: json!({
                    "requestId": "R1",
                    "type": "Document",
                    "wallTime": 1000.0,
                    "request": { "url": "https://a.test/old", "method": "GET", "headers": {} }
                }),
            },
        );
        on_request_will_be_sent(
            &handle,
            &CdpEvent {
                method: "Network.requestWillBeSent".into(),
                session_id: "S1".into(),
                params: json!({
                    "requestId": "R1",
                    "type": "Document",
                    "wallTime": 1000.1,
                    "redirectResponse": {
                        "url": "https://a.test/old", "status": 301, "statusText": "Moved",
                        "headers": { "Location": "https://a.test/new" }, "mimeType": ""
                    },
                    "request": { "url": "https://a.test/new", "method": "GET", "headers": {} }
                }),
            },
        );
        {
            let guard = lock_capture(&handle);
            assert_eq!(guard.entries.len(), 2);
            assert!(guard.entries[0].is_redirect_hop);
            assert_eq!(guard.entries[0].status, Some(301));
            assert_eq!(guard.entries[0].redirect_url, "https://a.test/new");
            assert_eq!(guard.active_pos("S1", "R1"), Some(1));
        }
        on_response_received(
            &handle,
            &CdpEvent {
                method: "Network.responseReceived".into(),
                session_id: "S1".into(),
                params: json!({
                    "requestId": "R1",
                    "response": { "url": "https://a.test/new", "status": 200, "statusText": "OK", "headers": {}, "mimeType": "text/html" }
                }),
            },
        );
        {
            let guard = lock_capture(&handle);
            assert_eq!(guard.entries[0].status, Some(301));
            assert_eq!(guard.entries[1].status, Some(200));
            assert_eq!(
                guard.entry_by_public_id("req_2").unwrap().url,
                "https://a.test/new"
            );
        }
    }

    #[test]
    fn har_querystring_headers_and_ws_data_are_redacted() {
        let mut har = json!({
            "log": {
                "entries": [{
                    "request": {
                        "queryString": [
                            { "name": "token", "value": "qs_secret_token" },
                            { "name": "page", "value": "3" }
                        ],
                        "headers": [
                            { "name": "Cookie", "value": "a=b; session=abc" },
                            { "name": "Accept", "value": "application/json" }
                        ],
                        "postData": { "mimeType": "application/json", "text": "{\"password\":\"nested_pw\"}" }
                    },
                    "response": {
                        "headers": [{ "name": "Set-Cookie", "value": "sid=set_cookie_secret; HttpOnly" }],
                        "content": { "text": "{\"access_token\":\"json_at_secret\",\"ok\":true}" }
                    }
                }]
            },
            "webSocketFrames": [{ "data": "{\"secret\":\"ws_secret_val\",\"msg\":\"hi\"}" }]
        });
        redact_capture_value(&mut har, &[]);
        let s = har.to_string();
        for secret in [
            "qs_secret_token",
            "session=abc",
            "nested_pw",
            "set_cookie_secret",
            "json_at_secret",
            "ws_secret_val",
        ] {
            assert!(!s.contains(secret), "leaked {secret}: {s}");
        }
        assert!(s.contains("\"page\"") && s.contains("\"3\""), "{s}");
        assert!(s.contains("application/json"), "{s}");
        assert!(s.contains("hi"), "{s}");
    }

    async fn make_test_capture(
        max_entries: usize,
    ) -> (tempfile::TempDir, Arc<Mutex<SessionCapture>>) {
        let tmp = tempfile::tempdir().unwrap();
        let rpath = tmp.path().join("r.pipe");
        let wpath = tmp.path().join("w.pipe");
        tokio::fs::write(&rpath, b"").await.unwrap();
        let reader = tokio::fs::File::open(&rpath).await.unwrap();
        let writer = tokio::fs::File::create(&wpath).await.unwrap();
        let handle = Arc::new(Mutex::new(SessionCapture {
            transport: CaptureTransport::Pipe(PipeCdp::new(reader, writer)),
            capturing: true,
            window_id: "w".into(),
            lease_id: None,
            tab_id: None,
            binding_key: "win:w|tab:".into(),
            started_at_ms: 0,
            max_entries,
            max_body_bytes: 1024,
            include_bodies: false,
            filter: EntryFilter::default(),
            entries: VecDeque::new(),
            head_offset: 0,
            by_request_id: HashMap::new(),
            attached_pages: HashMap::new(),
            known_page_sessions: HashMap::new(),
            seq_counter: 0,
            total_captured: 0,
            total_dropped: 0,
            bodies_bytes: 0,
        }));
        (tmp, handle)
    }

    fn make_entry(seq: u64, sid: &str, rid: &str, url: &str) -> CaptureEntry {
        CaptureEntry {
            seq,
            request_id: rid.into(),
            session_id: sid.into(),
            url: url.into(),
            method: "GET".into(),
            resource_type: "XHR".into(),
            ..Default::default()
        }
    }

    fn linear_active_pos(cap: &SessionCapture, sid: &str, rid: &str) -> Option<usize> {
        cap.entries
            .iter()
            .enumerate()
            .rev()
            .find(|(_, e)| {
                e.request_id == rid
                    && !e.is_redirect_hop
                    && (e.session_id == sid || e.session_id.is_empty() || sid.is_empty())
            })
            .or_else(|| {
                cap.entries
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, e)| e.request_id == rid && !e.is_redirect_hop)
            })
            .map(|(i, _)| i)
    }

    fn linear_entry_by_public_id<'a>(
        cap: &'a SessionCapture,
        id: &str,
    ) -> Option<&'a CaptureEntry> {
        let numeric: Option<u64> = id.strip_prefix("req_").unwrap_or(id).parse::<u64>().ok();
        cap.entries
            .iter()
            .rev()
            .find(|e| (numeric.is_some_and(|n| n == e.seq)) || e.request_id == id)
    }

    #[tokio::test]
    async fn active_pos_handles_session_match_fallback_cross_process_and_redirects() {
        let (_tmp, handle) = make_test_capture(20).await;
        {
            let mut g = lock_capture(&handle);
            // Duplicate requestId across two sessions + an empty-session entry + a redirect hop.
            let mut hop = make_entry(1, "S1", "R1", "https://a.test/hop");
            hop.is_redirect_hop = true;
            g.push_entry(hop);
            g.push_entry(make_entry(2, "S1", "R1", "https://a.test/s1"));
            g.push_entry(make_entry(3, "S2", "R1", "https://a.test/s2"));
            g.push_entry(make_entry(4, "", "R_EMPTY", "https://a.test/empty"));

            // Exact session match picks S1 even though S2 is newer.
            assert_eq!(g.active_pos("S1", "R1"), Some(1));
            // Exact session match picks S2.
            assert_eq!(g.active_pos("S2", "R1"), Some(2));
            // Empty query sid picks newest non-redirect entry (S2).
            assert_eq!(g.active_pos("", "R1"), Some(2));
            // Cross-session fallback picks newest non-redirect entry (S2).
            assert_eq!(g.active_pos("S_OTHER", "R1"), Some(2));
            // Entry with empty session_id matches any sid.
            assert_eq!(g.active_pos("S99", "R_EMPTY"), Some(3));
            // Missing requestId returns None immediately.
            assert_eq!(g.active_pos("S1", "NO_SUCH"), None);

            // Archived redirect hop is still reachable via entry_by_public_id.
            assert_eq!(
                g.entry_by_public_id("req_1").map(|e| e.url.as_str()),
                Some("https://a.test/hop")
            );
            // Raw requestId resolves to newest entry (including if it were a redirect hop).
            assert_eq!(g.entry_by_public_id("R1").map(|e| e.seq), Some(3));
        }

        // Cross-process navigation mutates session_id in place via on_response_received and mark_loading_finished.
        on_response_received(
            &handle,
            &CdpEvent {
                method: "Network.responseReceived".into(),
                session_id: "S3_NEW".into(),
                params: json!({
                    "requestId": "R1",
                    "response": { "url": "https://a.test/s2", "status": 200, "statusText": "OK", "headers": {}, "mimeType": "text/plain" }
                }),
            },
        );
        {
            let g = lock_capture(&handle);
            // Fallback matched idx 2 (S2) and updated its session_id in place to S3_NEW.
            assert_eq!(g.entries[2].session_id, "S3_NEW");
            assert_eq!(g.active_pos("S3_NEW", "R1"), Some(2));
            // S1 still matches idx 1.
            assert_eq!(g.active_pos("S1", "R1"), Some(1));
        }

        let should_fetch = mark_loading_finished(
            &handle,
            &CdpEvent {
                method: "Network.loadingFinished".into(),
                session_id: "S4_FINAL".into(),
                params: json!({ "requestId": "R1", "encodedDataLength": 42.0 }),
            },
        );
        assert!(!should_fetch);
        {
            let g = lock_capture(&handle);
            assert!(g.entries[2].finished_at_ms.is_some());
            assert_eq!(g.entries[2].session_id, "S4_FINAL");
            assert_eq!(g.active_pos("S4_FINAL", "R1"), Some(2));
        }
    }

    #[tokio::test]
    async fn ring_buffer_eviction_and_clear_handle_keep_indexes_consistent() {
        let (_tmp, handle) = make_test_capture(4).await;
        {
            let mut g = lock_capture(&handle);
            g.push_entry(make_entry(1, "S1", "DUP", "https://a.test/1"));
            g.push_entry(make_entry(2, "S1", "U2", "https://a.test/2"));
            g.push_entry(make_entry(3, "S1", "U3", "https://a.test/3"));
            g.push_entry(make_entry(4, "S1", "DUP", "https://a.test/4"));
            // Push 2 more to evict seq 1 ("DUP") and seq 2 ("U2").
            g.push_entry(make_entry(5, "S1", "U5", "https://b.test/5"));
            g.push_entry(make_entry(6, "S1", "U6", "https://b.test/6"));

            assert_eq!(g.entries.len(), 4);
            assert_eq!(g.head_offset, 2);
            // Evicted unique key U2 must be removed from by_request_id.
            assert!(!g.by_request_id.contains_key("U2"));
            // DUP still has its newer entry at deque index 1 (seq 4).
            assert_eq!(g.by_request_id.get("DUP").map(Vec::len), Some(1));
            assert_eq!(g.active_pos("S1", "DUP"), Some(1));
            assert_eq!(g.active_pos("S1", "U3"), Some(0));
            assert_eq!(g.active_pos("S1", "U6"), Some(3));
            assert!(g.entry_by_public_id("req_2").is_none());
            assert_eq!(g.entry_by_public_id("req_4").map(|e| e.seq), Some(4));
        }

        // Filtered clear removes b.test entries (seq 5 and 6), leaving seq 3 and 4.
        let filter = EntryFilter {
            url_pattern: Some("https://b.test/*".into()),
            ..Default::default()
        };
        let removed = clear_handle(&handle, &filter, None);
        assert_eq!(removed, 2);
        {
            let g = lock_capture(&handle);
            assert_eq!(g.head_offset, 0);
            assert_eq!(g.entries.len(), 2);
            assert!(!g.by_request_id.contains_key("U5"));
            assert!(!g.by_request_id.contains_key("U6"));
            assert_eq!(g.active_pos("S1", "U3"), Some(0));
            assert_eq!(g.active_pos("S1", "DUP"), Some(1));
            assert_eq!(g.entry_by_public_id("req_3").map(|e| e.seq), Some(3));
            assert_eq!(g.entry_by_public_id("DUP").map(|e| e.seq), Some(4));
        }

        // Single-entry clear removes req_3, leaving a gap if another entry is pushed.
        let removed_one = clear_handle(&handle, &EntryFilter::default(), Some("req_3"));
        assert_eq!(removed_one, 1);
        {
            let mut g = lock_capture(&handle);
            g.push_entry(make_entry(10, "S1", "U10", "https://c.test/10"));
            assert!(g.entry_by_public_id("req_3").is_none());
            assert_eq!(g.entry_by_public_id("req_4").map(|e| e.seq), Some(4));
            assert_eq!(g.entry_by_public_id("req_10").map(|e| e.seq), Some(10));
            assert_eq!(g.active_pos("S1", "U10"), Some(1));
        }

        // Full clear empties entries and index.
        let removed_all = clear_handle(&handle, &EntryFilter::default(), None);
        assert_eq!(removed_all, 2);
        {
            let g = lock_capture(&handle);
            assert!(g.entries.is_empty());
            assert!(g.by_request_id.is_empty());
            assert_eq!(g.head_offset, 0);
            assert_eq!(g.active_pos("S1", "U10"), None);
        }
    }

    #[tokio::test]
    async fn entry_by_public_id_resolves_seq_raw_request_id_and_tie_breaks_by_newest() {
        let (_tmp, handle) = make_test_capture(10).await;
        let mut g = lock_capture(&handle);
        // Entry at idx 0 has seq=1, rid="2"
        g.push_entry(make_entry(1, "S1", "2", "https://a.test/first"));
        // Entry at idx 1 has seq=2, rid="req_3"
        g.push_entry(make_entry(2, "S1", "req_3", "https://a.test/second"));
        // Entry at idx 2 has seq=3, rid="1"
        g.push_entry(make_entry(3, "S1", "1", "https://a.test/third"));

        // "2" matches idx 0 by request_id and idx 1 by seq -> higher idx (1) wins.
        assert_eq!(g.entry_by_public_id("2").map(|e| e.seq), Some(2));
        // "1" matches idx 0 by seq and idx 2 by request_id -> higher idx (2) wins.
        assert_eq!(g.entry_by_public_id("1").map(|e| e.seq), Some(3));
        // "req_3" matches idx 1 by request_id and idx 2 by seq -> higher idx (2) wins.
        assert_eq!(g.entry_by_public_id("req_3").map(|e| e.seq), Some(3));
        assert_eq!(g.entry_by_public_id("req_1").map(|e| e.seq), Some(1));
        assert!(g.entry_by_public_id("req_999").is_none());
    }

    #[tokio::test]
    async fn indexed_lookups_match_linear_reference_and_stay_fast_at_max_entries() {
        // Part 1: Differential equivalence against naive linear scan across mixed mutations.
        let (_tmp, handle) = make_test_capture(32).await;
        let sids = ["", "S1", "S2", "S3"];
        let rids = ["R0", "R1", "R2", "R3", "R4", "10", "MISSING"];
        let pub_ids = ["req_1", "req_10", "req_45", "10", "R0", "R2", "MISSING"];

        for step in 1..=80u64 {
            {
                let mut g = lock_capture(&handle);
                let rid = format!("R{}", step % 5);
                let sid = sids[(step as usize) % sids.len()];
                if step % 7 == 0
                    && let Some(prev) = g.active_pos(sid, &rid)
                {
                    g.entries[prev].is_redirect_hop = true;
                }
                if step % 11 == 0
                    && let Some(prev) = g.active_pos("", &rid)
                {
                    g.entries[prev].session_id = "S3".into();
                }
                let entry_rid = if step % 13 == 0 {
                    "10".to_string()
                } else {
                    rid
                };
                g.push_entry(make_entry(
                    step,
                    sid,
                    &entry_rid,
                    &format!("https://host{}.test/{step}", step % 3),
                ));
            }
            if step == 50 {
                let filter = EntryFilter {
                    url_pattern: Some("https://host1.test/*".into()),
                    ..Default::default()
                };
                clear_handle(&handle, &filter, None);
            } else if step == 65 {
                clear_handle(&handle, &EntryFilter::default(), None);
            }

            let g = lock_capture(&handle);
            for sid in sids {
                for rid in rids {
                    assert_eq!(
                        g.active_pos(sid, rid),
                        linear_active_pos(&g, sid, rid),
                        "active_pos mismatch at step={step} sid={sid:?} rid={rid:?}"
                    );
                }
            }
            for pid in pub_ids {
                assert_eq!(
                    g.entry_by_public_id(pid).map(|e| e.seq),
                    linear_entry_by_public_id(&g, pid).map(|e| e.seq),
                    "entry_by_public_id mismatch at step={step} pid={pid:?}"
                );
            }
        }

        // Part 2: Performance regression check at N = MAX_MAX_ENTRIES (5_000) with non-zero head_offset.
        let (_tmp2, perf_handle) = make_test_capture(MAX_MAX_ENTRIES).await;
        {
            let mut g = lock_capture(&perf_handle);
            for i in 1..=(MAX_MAX_ENTRIES as u64 + 250) {
                g.push_entry(make_entry(
                    i,
                    "S1",
                    &format!("rid_{i}"),
                    "https://perf.example.com/item",
                ));
            }
            assert_eq!(g.entries.len(), MAX_MAX_ENTRIES);
            assert_eq!(g.head_offset, 250);
            assert_eq!(g.active_pos("S1", "rid_251"), Some(0));
            assert_eq!(g.active_pos("S1", "rid_missing"), None);

            let iters = 2_000u32;
            let t_miss = std::time::Instant::now();
            for _ in 0..iters {
                std::hint::black_box(g.active_pos(
                    std::hint::black_box("S1"),
                    std::hint::black_box("rid_missing"),
                ));
            }
            let miss_elapsed = t_miss.elapsed();

            let t_hit = std::time::Instant::now();
            for _ in 0..iters {
                std::hint::black_box(
                    g.active_pos(std::hint::black_box("S1"), std::hint::black_box("rid_251")),
                );
            }
            let hit_elapsed = t_hit.elapsed();

            let t_linear = std::time::Instant::now();
            for _ in 0..200u32 {
                std::hint::black_box(linear_active_pos(
                    &g,
                    std::hint::black_box("S1"),
                    std::hint::black_box("rid_missing"),
                ));
            }
            let linear_per_op_ns = t_linear.elapsed().as_nanos() / 200;
            let miss_per_op_ns = miss_elapsed.as_nanos() / u128::from(iters);
            let hit_per_op_ns = hit_elapsed.as_nanos() / u128::from(iters);

            // Indexed lookups must be dramatically faster than linear scans even in debug builds.
            assert!(
                miss_per_op_ns * 10 < linear_per_op_ns,
                "expected indexed miss ({miss_per_op_ns} ns) to be >10x faster than linear ({linear_per_op_ns} ns)"
            );
            assert!(
                hit_per_op_ns * 10 < linear_per_op_ns,
                "expected indexed oldest-entry hit ({hit_per_op_ns} ns) to be >10x faster than linear ({linear_per_op_ns} ns)"
            );
            #[cfg(not(debug_assertions))]
            {
                assert!(
                    miss_per_op_ns < 1_000,
                    "expected sub-microsecond miss latency in release, got {miss_per_op_ns} ns"
                );
                assert!(
                    hit_per_op_ns < 1_000,
                    "expected sub-microsecond oldest-entry hit latency in release, got {hit_per_op_ns} ns"
                );
            }
        }
    }
}
