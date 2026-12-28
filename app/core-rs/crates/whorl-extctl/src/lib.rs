//! 本机回环注入就绪上报通道（生产零 CDP 路径）。
//!
//! 注入扩展的 ISOLATED world 内容脚本（bridge.js）在完成 MAIN world 补丁握手后直接
//! POST `/v1/injection/ready`，请求头 `X-Whorl-Session` 为一次性随机 token。
//! 服务只监听 `127.0.0.1:0`，只接受回环连接。`/probe` 返回极简 HTML，作为启动首标签
//! 唤醒扩展；它不落盘、不进 profile 偏好。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};

mod client;
mod protocol;
mod ws;

pub use protocol::{
    ControlCommand, ControlError, CookieItem, DownloadItem, ElementLocation, ElementRect,
    SnapshotNode, SnapshotResult, TabInfo, ViewportSize, WaitCondition,
};

const READ_REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const EXTENSION_SYNC_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_CONNS: usize = 64;

#[derive(Deserialize)]
struct ExtensionReq {
    id: String,
    #[serde(default = "default_ext_type", rename = "type")]
    ext_type: String,
    at: Option<i64>,
}

#[derive(Clone, Copy)]
pub enum ExtensionEvent {
    Installed { at: Option<i64> },
    Removed { at: Option<i64> },
}

pub type ExtensionCallback =
    Arc<dyn Fn(&str, &str, ExtensionEvent) -> Result<(), String> + Send + Sync>;

fn default_ext_type() -> String {
    "extension".to_string()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SyncReq {
    acknowledged: Vec<String>,
    wait: bool,
}

/// 扩展上报的就绪信息（字段名与 Go `extctl.Report` 对齐）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Report {
    #[serde(rename = "mainApplied")]
    pub main_applied: bool,
    #[serde(rename = "preWebdriver", default)]
    pub pre_webdriver: serde_json::Value,
    #[serde(default)]
    pub href: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub at: i64,
}

#[derive(Debug)]
struct State {
    latest: Option<Report>,
    first_applied: Option<Report>,
    closed: bool,
}

/// 运行中的本地控制通道。`Drop` 时关闭监听并唤醒等待者。
pub struct Server {
    port: u16,
    token: String,
    state: Arc<Mutex<State>>,
    applied_tx: watch::Sender<bool>,
    applied_rx: watch::Receiver<bool>,
    shutdown: watch::Sender<bool>,
    ws_hub: Arc<ws::WsHub>,
    extension_cb: Mutex<Option<ExtensionCallback>>,
    pending_uninstall: watch::Sender<Vec<String>>,
}

const PROBE_HTML: &str =
    "<!doctype html><meta charset=\"utf-8\"><title>whorl-probe</title><body>whorl probe</body>";

fn new_token() -> String {
    let mut raw = [0u8; 32];
    if getrandom::fill(&mut raw).is_err() {
        // 极端情况：用时间与地址混一个非零 token，绝不放空（空 token 等于免鉴权）。
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for (i, b) in raw.iter_mut().enumerate() {
            *b = (seed.wrapping_shr((i % 16) as u32 * 8) as u8) ^ (i as u8).wrapping_mul(31);
        }
        if raw.iter().all(|&b| b == 0) {
            raw[0] = 1;
        }
    }
    let mut s = String::with_capacity(64);
    for b in raw {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

impl Server {
    /// 在 127.0.0.1:0 起监听并生成 32 字节随机 token（64 位小写 hex）。
    ///
    /// # Errors
    /// 监听失败。
    pub async fn start() -> std::io::Result<Arc<Self>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let (applied_tx, applied_rx) = watch::channel(false);
        let (shutdown, mut shutdown_rx) = watch::channel(false);
        let srv = Arc::new(Self {
            port,
            token: new_token(),
            state: Arc::new(Mutex::new(State {
                latest: None,
                first_applied: None,
                closed: false,
            })),
            applied_tx,
            applied_rx,
            shutdown,
            ws_hub: Arc::new(ws::WsHub::new()),
            extension_cb: Mutex::new(None),
            pending_uninstall: watch::channel(Vec::new()).0,
        });
        let inner = Arc::clone(&srv);
        let permits = Arc::new(Semaphore::new(MAX_CONNS));
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    res = listener.accept() => {
                        match res {
                            Ok((stream, _peer)) => {
                                let Ok(permit) = Arc::clone(&permits).try_acquire_owned() else {
                                    // 并发连接已达上限：直接丢弃，不占监听循环也不堆积任务。
                                    drop(stream);
                                    continue;
                                };
                                let s = Arc::clone(&inner);
                                tokio::spawn(async move {
                                    let _permit = permit;
                                    s.serve_conn(stream).await;
                                });
                            }
                            Err(_) => break,
                        }
                    }
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() { break; }
                    }
                }
            }
            if let Ok(mut st) = inner.state.lock() {
                st.closed = true;
            }
        });
        Ok(srv)
    }

    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }
    /// 控制通道根地址 `http://127.0.0.1:<port>`。
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// 注册窗口内扩展事件回调。回调在阻塞线程执行。
    pub fn on_extension_event(&self, f: ExtensionCallback) {
        if let Ok(mut g) = self.extension_cb.lock() {
            *g = Some(f);
        }
    }

    /// 通知注入扩展卸载指定 ID 的扩展，收到卸载确认前保留请求。
    pub fn request_uninstall(&self, ids: &[String]) {
        self.pending_uninstall.send_if_modified(|pending| {
            let before = pending.len();
            for id in ids {
                if !pending.contains(id) {
                    pending.push(id.clone());
                }
            }
            pending.len() != before
        });
    }

    async fn sync_uninstall(&self, acknowledged: &[String], wait: bool) -> Vec<String> {
        self.pending_uninstall.send_if_modified(|pending| {
            let before = pending.len();
            pending.retain(|id| !acknowledged.contains(id));
            pending.len() != before
        });
        let mut updates = self.pending_uninstall.subscribe();
        let pending = updates.borrow_and_update().clone();
        let mut shutdown = self.shutdown.subscribe();
        if !pending.is_empty() || !wait || *shutdown.borrow() {
            return pending;
        }
        tokio::select! {
            _ = updates.wait_for(|ids| !ids.is_empty()) => {}
            _ = shutdown.changed() => {}
            _ = tokio::time::sleep(EXTENSION_SYNC_TIMEOUT) => {}
        }
        updates.borrow().clone()
    }

    /// 关闭监听并唤醒等待者。
    pub fn close(&self) {
        let _ = self.shutdown.send(true);
        self.ws_hub.close();
        if let Ok(mut st) = self.state.lock() {
            st.closed = true;
        }
        let _ = self.applied_tx.send(true);
    }

    /// 最近一次被接受的上报。
    #[must_use]
    pub fn latest(&self) -> Option<Report> {
        self.state.lock().ok().and_then(|s| s.latest.clone())
    }

    /// 等待首份 `mainApplied=true` 的上报；已收到则立即返回。
    ///
    /// # Errors
    /// 超时或通道已关闭。
    pub async fn wait_ready(&self, timeout: Duration) -> Result<Report, String> {
        if let Some(r) = self.state.lock().ok().and_then(|s| s.first_applied.clone()) {
            return Ok(r);
        }
        let mut rx = self.applied_rx.clone();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if let Some(r) = self.state.lock().ok().and_then(|s| s.first_applied.clone()) {
                return Ok(r);
            }
            if *rx.borrow() {
                return self
                    .state
                    .lock()
                    .ok()
                    .and_then(|s| s.first_applied.clone())
                    .ok_or_else(|| "extctl: server closed".to_string());
            }
            let sleep = tokio::time::sleep_until(deadline);
            tokio::pin!(sleep);
            tokio::select! {
                changed = rx.changed() => {
                    if changed.is_err() { return Err("extctl: server closed".to_string()); }
                }
                () = &mut sleep => {
                    return self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.first_applied.clone())
                        .ok_or_else(|| "等待注入扩展就绪超时".to_string());
                }
            }
        }
    }

    fn publish(&self, mut rep: Report) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        rep.at = now;
        let Ok(mut st) = self.state.lock() else {
            return;
        };
        if st.closed {
            return;
        }
        st.latest = Some(rep.clone());
        if rep.main_applied && st.first_applied.is_none() {
            st.first_applied = Some(rep);
            let _ = self.applied_tx.send(true);
        }
        let _ = Instant::now();
    }

    async fn serve_conn(self: &Arc<Self>, mut stream: TcpStream) {
        let Some((method, target, headers, body)) = read_http_request(&mut stream).await else {
            return;
        };
        let path = target.split('?').next().unwrap_or("");
        if path == "/healthz" {
            if method != "GET" {
                let _ = write_response(
                    &mut stream,
                    405,
                    "text/plain",
                    "method not allowed",
                    &[("Allow", "GET")],
                )
                .await;
            } else {
                let _ = write_response(&mut stream, 204, "text/plain", "", &[]).await;
            }
            return;
        }
        if path == "/probe" {
            if method != "GET" {
                let _ = write_response(
                    &mut stream,
                    405,
                    "text/plain",
                    "method not allowed",
                    &[("Allow", "GET")],
                )
                .await;
            } else {
                let _ = write_response(
                    &mut stream,
                    200,
                    "text/html; charset=utf-8",
                    PROBE_HTML,
                    &[("Cache-Control", "no-store")],
                )
                .await;
            }
            return;
        }
        if path == "/v1/control/ws" {
            if method != "GET" {
                let _ = write_response(
                    &mut stream,
                    405,
                    "text/plain",
                    "method not allowed",
                    &[("Allow", "GET")],
                )
                .await;
                return;
            }
            // 将完整 request target（含 query string）与 headers、token 交给 ws 升级处理。
            let _ = ws::handle_ws_upgrade(
                stream,
                &target,
                &headers,
                &self.token,
                Arc::clone(&self.ws_hub),
            )
            .await;
            return;
        }
        if matches!(
            path,
            "/v1/extensions/installed" | "/v1/extensions/removed" | "/v1/extensions/sync"
        ) {
            if method != "POST" {
                let _ = write_response(
                    &mut stream,
                    405,
                    "text/plain",
                    "method not allowed",
                    &[("Allow", "POST")],
                )
                .await;
                return;
            }
            let got = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("x-whorl-session"))
                .map(|(_, v)| v.as_str())
                .unwrap_or("");
            if !constant_time_eq(got.as_bytes(), self.token.as_bytes()) {
                let _ = write_response(&mut stream, 403, "text/plain", "forbidden", &[]).await;
                return;
            }
            if body.len() > 4096 {
                let _ =
                    write_response(&mut stream, 413, "text/plain", "payload too large", &[]).await;
                return;
            }
            let uninstall = if path != "/v1/extensions/sync" {
                let Ok(req) = serde_json::from_slice::<ExtensionReq>(&body) else {
                    let _ =
                        write_response(&mut stream, 400, "text/plain", "bad request", &[]).await;
                    return;
                };
                if req.id.is_empty() {
                    let _ =
                        write_response(&mut stream, 400, "text/plain", "bad request", &[]).await;
                    return;
                }
                let event = if path == "/v1/extensions/removed" {
                    ExtensionEvent::Removed { at: req.at }
                } else {
                    ExtensionEvent::Installed { at: req.at }
                };
                let cb = self.extension_cb.lock().ok().and_then(|g| g.clone());
                if let Some(cb) = cb
                    && !matches!(
                        tokio::task::spawn_blocking(move || cb(&req.id, &req.ext_type, event))
                            .await,
                        Ok(Ok(()))
                    )
                {
                    let _ = write_response(
                        &mut stream,
                        503,
                        "text/plain",
                        "extension event not saved",
                        &[],
                    )
                    .await;
                    return;
                }
                self.pending_uninstall.borrow().clone()
            } else {
                let input = if body.is_empty() {
                    SyncReq::default()
                } else if let Ok(req) = serde_json::from_slice(&body) {
                    req
                } else {
                    let _ =
                        write_response(&mut stream, 400, "text/plain", "bad request", &[]).await;
                    return;
                };
                self.sync_uninstall(&input.acknowledged, input.wait).await
            };
            let body_str = serde_json::json!({ "ok": true, "uninstall": uninstall }).to_string();
            let _ = write_response(&mut stream, 200, "application/json", &body_str, &[]).await;
            return;
        }
        if path != "/v1/injection/ready" {
            let _ = write_response(&mut stream, 404, "text/plain", "not found", &[]).await;
            return;
        }
        if method != "POST" {
            let _ = write_response(
                &mut stream,
                405,
                "text/plain",
                "method not allowed",
                &[("Allow", "POST")],
            )
            .await;
            return;
        }
        let got = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("x-whorl-session"))
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        if !constant_time_eq(got.as_bytes(), self.token.as_bytes()) {
            let _ = write_response(&mut stream, 403, "text/plain", "forbidden", &[]).await;
            return;
        }
        let ctype_ok = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.to_ascii_lowercase().starts_with("application/json"))
            .unwrap_or(false);
        if !ctype_ok {
            let _ = write_response(
                &mut stream,
                415,
                "text/plain",
                "unsupported media type",
                &[],
            )
            .await;
            return;
        }
        if body.len() > 16 * 1024 {
            let _ = write_response(&mut stream, 413, "text/plain", "payload too large", &[]).await;
            return;
        }
        let Ok(text) = std::str::from_utf8(&body) else {
            let _ = write_response(&mut stream, 400, "text/plain", "bad request", &[]).await;
            return;
        };
        match serde_json::from_str::<Report>(text) {
            Ok(rep) => {
                self.publish(rep);
                let _ = write_response(&mut stream, 200, "application/json", "{\"ok\":true}", &[])
                    .await;
            }
            Err(_) => {
                let _ = write_response(&mut stream, 400, "text/plain", "bad request", &[]).await;
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        self.ws_hub.close();
    }
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 读一个完整 HTTP/1.x 请求：请求行 + headers + Content-Length body。
/// 整体带 3 秒读超时，慢连接超时返回 `None` 由调用方关闭连接。
async fn read_http_request(
    stream: &mut TcpStream,
) -> Option<(String, String, Vec<(String, String)>, Vec<u8>)> {
    read_http_request_with_timeout(stream, READ_REQUEST_TIMEOUT).await
}

async fn read_http_request_with_timeout(
    stream: &mut TcpStream,
    timeout: Duration,
) -> Option<(String, String, Vec<(String, String)>, Vec<u8>)> {
    tokio::time::timeout(timeout, read_http_request_inner(stream))
        .await
        .ok()
        .flatten()
}

async fn read_http_request_inner(
    stream: &mut TcpStream,
) -> Option<(String, String, Vec<(String, String)>, Vec<u8>)> {
    let mut buf: Vec<u8> = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let head_end;
    loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.len() > 32 * 1024 {
            return None;
        }
        if let Some(pos) = find_headers_end(&buf) {
            head_end = pos;
            break;
        }
    }
    let head = std::str::from_utf8(&buf[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut content_len: usize = 0;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            if key.eq_ignore_ascii_case("content-length") {
                content_len = val.parse().unwrap_or(usize::MAX);
            }
            headers.push((key, val));
        }
    }
    if content_len > 16 * 1024 {
        return Some((method, target, headers, vec![0u8; 16 * 1024 + 1]));
    }
    let body_start = head_end + 4;
    let mut body = buf[body_start.min(buf.len())..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);
    Some((method, target, headers, body))
}

fn find_headers_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

pub(crate) async fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
    extra: &[(&str, &str)],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        503 => "Service Unavailable",
        _ => "Status",
    };
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    out.push_str(body);
    stream.write_all(out.as_bytes()).await?;
    let _ = stream.shutdown().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn post(port: u16, token: Option<&str>, body: &str) -> String {
        post_to(port, "/v1/injection/ready", token, body).await
    }

    async fn post_to(port: u16, path: &str, token: Option<&str>, body: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let auth = token
            .map(|t| format!("X-Whorl-Session: {t}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{auth}Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        String::from_utf8_lossy(&out).into_owned()
    }

    #[tokio::test]
    async fn uninstall_wakes_waiting_worker_and_is_retried_until_acknowledged() {
        let srv = Server::start().await.unwrap();
        let port = srv.port();
        let token = srv.token();
        let path = "/v1/extensions/sync";
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let waiting = post_to(port, path, Some(token), r#"{"wait":true}"#);
        let queue = async {
            tokio::time::sleep(Duration::from_millis(25)).await;
            srv.request_uninstall(&[id.to_owned()]);
        };
        let (first, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(waiting, queue)
        })
        .await
        .unwrap();
        assert!(first.starts_with("HTTP/1.1 200"));
        assert!(first.contains(id));
        assert!(post_to(port, path, Some(token), "{}").await.contains(id));
        let ack = format!(r#"{{"acknowledged":["{id}"]}}"#);
        assert!(
            post_to(port, path, None, &ack)
                .await
                .starts_with("HTTP/1.1 403")
        );
        assert!(
            post_to(port, path, Some(token), &ack)
                .await
                .ends_with(r#"{"ok":true,"uninstall":[]}"#)
        );
        srv.close();
    }

    #[tokio::test]
    async fn window_removal_requires_a_token_and_dispatches_removal_event() {
        let srv = Server::start().await.unwrap();
        let removed = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::clone(&removed);
        srv.on_extension_event(Arc::new(move |id, kind, event| {
            assert_eq!(kind, "extension");
            assert!(matches!(event, ExtensionEvent::Removed { at: None }));
            events.lock().unwrap().push(id.to_owned());
            Ok(())
        }));
        let path = "/v1/extensions/removed";
        let body = r#"{"id":"abcdefghijklmnopabcdefghijklmnop"}"#;
        assert!(
            post_to(srv.port(), path, None, body)
                .await
                .starts_with("HTTP/1.1 403")
        );
        assert!(removed.lock().unwrap().is_empty());
        assert!(
            post_to(srv.port(), path, Some(srv.token()), body)
                .await
                .starts_with("HTTP/1.1 200")
        );
        assert_eq!(
            *removed.lock().unwrap(),
            ["abcdefghijklmnopabcdefghijklmnop"]
        );
        srv.close();
    }

    #[tokio::test]
    async fn rejects_missing_and_wrong_token() {
        let srv = Server::start().await.unwrap();
        let missing = post(srv.port(), None, r#"{"mainApplied":true}"#).await;
        assert!(missing.starts_with("HTTP/1.1 403"), "{missing}");
        let wrong = post(srv.port(), Some("deadbeef"), r#"{"mainApplied":true}"#).await;
        assert!(wrong.starts_with("HTTP/1.1 403"), "{wrong}");
    }

    #[tokio::test]
    async fn accepts_report_and_wait_ready() {
        let srv = Server::start().await.unwrap();
        let token = srv.token().to_string();
        assert_eq!(token.len(), 64);
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
        let port = srv.port();
        let waiter = {
            let s = Arc::clone(&srv);
            tokio::spawn(async move { s.wait_ready(Duration::from_secs(3)).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        // mainApplied=false 不满足 wait_ready
        let r1 = post(
            port,
            Some(&token),
            r#"{"mainApplied":false,"preWebdriver":false}"#,
        )
        .await;
        assert!(r1.starts_with("HTTP/1.1 200"), "{r1}");
        assert!(srv.latest().is_some());
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(!waiter.is_finished());
        let good = r#"{"mainApplied":true,"preWebdriver":false,"href":"http://127.0.0.1/probe","source":"bridge"}"#;
        let r2 = post(port, Some(&token), good).await;
        assert!(r2.starts_with("HTTP/1.1 200"), "{r2}");
        let rep = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(rep.main_applied);
        assert_eq!(rep.pre_webdriver, serde_json::json!(false));
        assert!(rep.at > 0);
    }

    #[tokio::test]
    async fn probe_and_health_endpoints() {
        let srv = Server::start().await.unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", srv.port())).await.unwrap();
        s.write_all(b"GET /probe HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        let txt = String::from_utf8_lossy(&buf);
        assert!(txt.starts_with("HTTP/1.1 200 OK"), "{txt}");
        assert!(txt.to_ascii_lowercase().contains("content-type: text/html"));
        assert!(txt.contains("whorl probe"));
        let mut h = TcpStream::connect(("127.0.0.1", srv.port())).await.unwrap();
        h.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut hb = Vec::new();
        h.read_to_end(&mut hb).await.unwrap();
        assert!(String::from_utf8_lossy(&hb).starts_with("HTTP/1.1 204"));
    }

    #[tokio::test]
    async fn timeout_and_close_unblock_wait() {
        let srv = Server::start().await.unwrap();
        let err = srv
            .wait_ready(Duration::from_millis(120))
            .await
            .unwrap_err();
        assert!(err.contains("超时"), "{err}");
        let s = Arc::clone(&srv);
        let w = tokio::spawn(async move { s.wait_ready(Duration::from_secs(5)).await });
        tokio::time::sleep(Duration::from_millis(60)).await;
        srv.close();
        let res = tokio::time::timeout(Duration::from_secs(1), w)
            .await
            .unwrap()
            .unwrap();
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn idle_connection_times_out_and_does_not_block_others() {
        let srv = Server::start().await.unwrap();
        let mut idle = TcpStream::connect(("127.0.0.1", srv.port())).await.unwrap();
        // 空挂连接只发半个请求行：在短超时内未完成读取，返回 None（关闭连接）。
        idle.write_all(b"GET /probe HTTP/1.1\r\nHost: x\r\n")
            .await
            .unwrap();
        let got = tokio::time::timeout(
            Duration::from_secs(1),
            read_http_request_with_timeout(&mut idle, Duration::from_millis(120)),
        )
        .await
        .expect("读超时 helper 自身不应挂起");
        assert!(got.is_none(), "半开请求超时后应返回 None");

        // 空挂连接不占用全部并发额度也不阻塞正常请求。
        let health = tokio::time::timeout(Duration::from_secs(1), async {
            let mut h = TcpStream::connect(("127.0.0.1", srv.port())).await.unwrap();
            h.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut hb = Vec::new();
            h.read_to_end(&mut hb).await.unwrap();
            hb
        })
        .await
        .expect("正常连接不应被空挂连接阻塞");
        assert!(String::from_utf8_lossy(&health).starts_with("HTTP/1.1 204"));

        // 正常请求通过生产入口 read_http_request（3s 超时）不会被误杀。
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).await.unwrap();
        let (mut server_side, _) = listener.accept().await.unwrap();
        let mut client = client;
        client
            .write_all(b"GET /probe HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let parsed =
            tokio::time::timeout(Duration::from_secs(1), read_http_request(&mut server_side))
                .await
                .expect("正常请求不应触发超时")
                .expect("正常请求应解析成功");
        assert_eq!(parsed.0, "GET");
        assert_eq!(parsed.1, "/probe");
    }
}
