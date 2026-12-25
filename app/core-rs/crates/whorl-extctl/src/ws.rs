//! 双向 WebSocket 控制通道（`GET /v1/control/ws?token=`）中心与升级处理。
//!
//! 仅允许合法会话 token（`X-Whorl-Session` 请求头或 `?token=` 查询参数，恒定时间比对）
//! 且来源缺失（本机原生测试/工具）或为 `chrome-extension://` 的连接升级为 WebSocket。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::MissedTickBehavior;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;

use crate::protocol::{ControlRequest, ControlResponse};
use crate::{ControlCommand, ControlError};

pub(crate) const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const PING_INTERVAL: Duration = Duration::from_secs(20);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const CLOSE_FLUSH_TIMEOUT: Duration = Duration::from_millis(300);
const OUTBOUND_CAPACITY: usize = 64;

type PendingResponder = oneshot::Sender<Result<Value, ControlError>>;

struct HubInner {
    closed: bool,
    active_conn_id: u64,
    outbound: Option<mpsc::Sender<Message>>,
    pending: HashMap<String, PendingResponder>,
}

/// 双向 WS 控制通道中心：维护当前扩展连接、保活与请求-响应关联表。
pub(crate) struct WsHub {
    inner: Mutex<HubInner>,
    connected_tx: watch::Sender<bool>,
    connected_rx: watch::Receiver<bool>,
    next_conn_id: AtomicU64,
    next_req_id: AtomicU64,
}

impl WsHub {
    pub(crate) fn new() -> Self {
        let (connected_tx, connected_rx) = watch::channel(false);
        Self {
            inner: Mutex::new(HubInner {
                closed: false,
                active_conn_id: 0,
                outbound: None,
                pending: HashMap::new(),
            }),
            connected_tx,
            connected_rx,
            next_conn_id: AtomicU64::new(0),
            next_req_id: AtomicU64::new(0),
        }
    }

    pub(crate) fn is_connected(&self) -> bool {
        *self.connected_rx.borrow()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.inner.lock().map(|g| g.closed).unwrap_or(true)
    }

    pub(crate) async fn wait_connected(&self, timeout: Duration) -> Result<(), ControlError> {
        let mut rx = self.connected_rx.clone();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self.is_closed() {
                return Err(ControlError::Closed);
            }
            if *rx.borrow_and_update() {
                return Ok(());
            }
            let sleep = tokio::time::sleep_until(deadline);
            tokio::pin!(sleep);
            tokio::select! {
                changed = rx.changed() => {
                    if changed.is_err() {
                        return Err(ControlError::Closed);
                    }
                }
                () = &mut sleep => {
                    if self.is_closed() {
                        return Err(ControlError::Closed);
                    }
                    if *rx.borrow() {
                        return Ok(());
                    }
                    return Err(ControlError::Timeout {
                        timeout_ms: duration_to_ms(timeout),
                    });
                }
            }
        }
    }

    pub(crate) async fn send(&self, command: ControlCommand) -> Result<Value, ControlError> {
        self.send_with_timeout(command, DEFAULT_COMMAND_TIMEOUT)
            .await
    }

    pub(crate) async fn send_with_timeout(
        &self,
        command: ControlCommand,
        timeout: Duration,
    ) -> Result<Value, ControlError> {
        let id = (self.next_req_id.fetch_add(1, Ordering::Relaxed) + 1).to_string();
        let payload = serde_json::to_string(&ControlRequest::new(id.clone(), command))
            .map_err(|e| ControlError::protocol(e.to_string()))?;

        let (outbound, rx) = {
            let Ok(mut inner) = self.inner.lock() else {
                return Err(ControlError::Closed);
            };
            if inner.closed {
                return Err(ControlError::Closed);
            }
            let Some(tx) = inner.outbound.clone() else {
                return Err(ControlError::NotConnected);
            };
            let (resp_tx, resp_rx) = oneshot::channel();
            inner.pending.insert(id.clone(), resp_tx);
            (tx, resp_rx)
        };

        let mut guard = PendingGuard {
            hub: self,
            id: Some(id),
        };
        let timeout_ms = duration_to_ms(timeout);
        let deadline = tokio::time::Instant::now() + timeout;

        match tokio::time::timeout_at(deadline, outbound.send(Message::Text(payload.into()))).await
        {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Err(ControlError::Closed),
            Err(_) => return Err(ControlError::Timeout { timeout_ms }),
        }

        match tokio::time::timeout_at(deadline, rx).await {
            Ok(Ok(result)) => {
                guard.disarm();
                result
            }
            Ok(Err(_)) => {
                guard.disarm();
                Err(ControlError::Closed)
            }
            Err(_) => Err(ControlError::Timeout { timeout_ms }),
        }
    }

    pub(crate) fn close(&self) {
        let old_outbound = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            inner.closed = true;
            let old = inner.outbound.take();
            fail_all_pending(&mut inner.pending);
            let _ = self.connected_tx.send(false);
            old
        };
        if let Some(tx) = old_outbound {
            let _ = tx.try_send(Message::Close(None));
        }
    }

    fn install_connection(self: &Arc<Self>, ws_stream: WebSocketStream<TcpStream>) -> bool {
        let conn_id = self.next_conn_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (out_tx, out_rx) = mpsc::channel(OUTBOUND_CAPACITY);

        let old_outbound = {
            let Ok(mut inner) = self.inner.lock() else {
                return false;
            };
            if inner.closed {
                return false;
            }
            let old = inner.outbound.replace(out_tx);
            inner.active_conn_id = conn_id;
            fail_all_pending(&mut inner.pending);
            let _ = self.connected_tx.send(true);
            old
        };

        if let Some(tx) = old_outbound {
            let _ = tx.try_send(Message::Close(None));
        }

        let hub = Arc::clone(self);
        tokio::spawn(async move {
            run_connection(hub, conn_id, ws_stream, out_rx).await;
        });
        true
    }

    fn on_connection_ended(&self, conn_id: u64) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        if inner.active_conn_id != conn_id {
            return;
        }
        inner.outbound = None;
        fail_all_pending(&mut inner.pending);
        let _ = self.connected_tx.send(false);
    }

    fn handle_text_frame(&self, conn_id: u64, text: &str) {
        let Some((id, result)) = parse_response_frame(text) else {
            return;
        };
        let responder = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            if inner.active_conn_id != conn_id {
                return;
            }
            inner.pending.remove(&id)
        };
        if let Some(tx) = responder {
            let _ = tx.send(result);
        }
    }

    #[cfg(test)]
    fn pending_len(&self) -> usize {
        self.inner.lock().map(|g| g.pending.len()).unwrap_or(0)
    }
}

struct PendingGuard<'a> {
    hub: &'a WsHub,
    id: Option<String>,
}

impl PendingGuard<'_> {
    fn disarm(&mut self) {
        self.id = None;
    }
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take()
            && let Ok(mut inner) = self.hub.inner.lock()
        {
            inner.pending.remove(&id);
        }
    }
}

fn fail_all_pending(pending: &mut HashMap<String, PendingResponder>) {
    for (_, tx) in pending.drain() {
        let _ = tx.send(Err(ControlError::Closed));
    }
}

fn duration_to_ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn parse_response_frame(text: &str) -> Option<(String, Result<Value, ControlError>)> {
    if let Ok(resp) = serde_json::from_str::<ControlResponse>(text) {
        let id = resp.id.clone();
        return Some((id, resp.into_result()));
    }
    let val: Value = serde_json::from_str(text).ok()?;
    let id = val.get("id")?.as_str()?.to_string();
    let ok = val.get("ok")?.as_bool()?;
    if ok {
        let result = val.get("result").cloned().unwrap_or(Value::Null);
        return Some((id, Ok(result)));
    }
    let message = match val.get("error") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(map)) => map
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| Value::Object(map.clone()).to_string()),
        Some(other) if !other.is_null() => other.to_string(),
        _ => "扩展返回未知错误".to_string(),
    };
    Some((id, Err(ControlError::Execution { message })))
}

async fn send_frame_bounded(
    sink: &mut futures_util::stream::SplitSink<WebSocketStream<TcpStream>, Message>,
    msg: Message,
    timeout: Duration,
) -> bool {
    matches!(
        tokio::time::timeout(timeout, sink.send(msg)).await,
        Ok(Ok(()))
    )
}

async fn run_connection(
    hub: Arc<WsHub>,
    conn_id: u64,
    ws_stream: WebSocketStream<TcpStream>,
    mut out_rx: mpsc::Receiver<Message>,
) {
    let (mut sink, mut stream) = ws_stream.split();
    let mut ping_ticker = tokio::time::interval(PING_INTERVAL);
    ping_ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // 消费立即可用的首个 tick，使首次心跳在 20s 后触发。
    ping_ticker.tick().await;

    loop {
        tokio::select! {
            biased;
            out = out_rx.recv() => {
                match out {
                    Some(msg) => {
                        let is_close = matches!(msg, Message::Close(_));
                        let ok = send_frame_bounded(&mut sink, msg, WRITE_TIMEOUT).await;
                        if !ok || is_close {
                            break;
                        }
                    }
                    None => {
                        let _ = send_frame_bounded(&mut sink, Message::Close(None), CLOSE_FLUSH_TIMEOUT).await;
                        break;
                    }
                }
            }
            _ = ping_ticker.tick() => {
                if !send_frame_bounded(&mut sink, Message::Ping(Vec::new().into()), WRITE_TIMEOUT).await {
                    break;
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        hub.handle_text_frame(conn_id, &text);
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if !send_frame_bounded(&mut sink, Message::Pong(payload), WRITE_TIMEOUT).await {
                            break;
                        }
                    }
                    Some(Ok(Message::Pong(_))) => {}
                    Some(Ok(Message::Close(_))) | None => {
                        let _ = send_frame_bounded(&mut sink, Message::Close(None), CLOSE_FLUSH_TIMEOUT).await;
                        break;
                    }
                    Some(Ok(Message::Binary(_) | Message::Frame(_))) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }

    hub.on_connection_ended(conn_id);
}

/// 处理 `/v1/control/ws` 升级请求；接管 `TcpStream`（拒绝时内部写回 HTTP 错误并关闭）。
pub(crate) async fn handle_ws_upgrade(
    mut stream: TcpStream,
    path_and_query: &str,
    headers: &[(String, String)],
    expected_token: &str,
    hub: Arc<WsHub>,
) -> std::io::Result<bool> {
    if !verify_token(path_and_query, headers, expected_token) || !verify_origin(headers) {
        let _ = crate::write_response(&mut stream, 403, "text/plain", "forbidden", &[]).await;
        return Ok(false);
    }

    let Some(ws_key) = extract_ws_key(headers) else {
        let _ = crate::write_response(&mut stream, 400, "text/plain", "bad request", &[]).await;
        return Ok(false);
    };

    if hub.is_closed() {
        let _ = crate::write_response(
            &mut stream,
            503,
            "text/plain",
            "control ws unavailable",
            &[],
        )
        .await;
        return Ok(false);
    }

    let accept = derive_accept_key(ws_key.as_bytes());
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await?;

    let ws_stream = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
    Ok(hub.install_connection(ws_stream))
}

fn verify_token(target: &str, headers: &[(String, String)], expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    let header_tokens: Vec<&str> = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("x-whorl-session"))
        .map(|(_, v)| v.as_str())
        .collect();
    let candidate = match header_tokens.as_slice() {
        [] => extract_query_param(target, "token"),
        [single] => Some(*single),
        _ => return false,
    };
    candidate.is_some_and(|got| crate::constant_time_eq(got.as_bytes(), expected.as_bytes()))
}

fn extract_query_param<'a>(target: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = target.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            return Some(v);
        }
    }
    None
}

fn verify_origin(headers: &[(String, String)]) -> bool {
    let origins: Vec<&str> = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("origin"))
        .map(|(_, v)| v.as_str())
        .collect();
    match origins.as_slice() {
        [] => true,
        [origin] => is_allowed_extension_origin(origin),
        _ => false,
    }
}

fn is_allowed_extension_origin(origin: &str) -> bool {
    const PREFIX: &str = "chrome-extension://";
    let bytes = origin.as_bytes();
    if bytes.len() <= PREFIX.len() || !bytes[..PREFIX.len()].eq_ignore_ascii_case(PREFIX.as_bytes())
    {
        return false;
    }
    let rest = &origin[PREFIX.len()..];
    !rest.contains('/') && !rest.chars().any(char::is_whitespace)
}

fn extract_ws_key(headers: &[(String, String)]) -> Option<&str> {
    let has_upgrade = headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("upgrade") && v.eq_ignore_ascii_case("websocket"));
    if !has_upgrade {
        return None;
    }
    let has_conn_upgrade = headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("connection")
            && v.split(',')
                .any(|tok| tok.trim().eq_ignore_ascii_case("upgrade"))
    });
    if !has_conn_upgrade {
        return None;
    }
    if let Some((_, ver)) = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("sec-websocket-version"))
        && ver != "13"
    {
        return None;
    }
    let key = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("sec-websocket-key"))
        .map(|(_, v)| v.as_str())?;
    (!key.is_empty()).then_some(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn origin_validation_allows_only_absent_or_chrome_extension() {
        assert!(verify_origin(&[]));
        assert!(verify_origin(&[(
            "Origin".to_string(),
            "chrome-extension://abcdefghijklmnop".to_string()
        )]));
        assert!(!verify_origin(&[(
            "Origin".to_string(),
            "https://evil.example".to_string()
        )]));
        assert!(!verify_origin(&[(
            "Origin".to_string(),
            "http://127.0.0.1".to_string()
        )]));
        assert!(!verify_origin(&[(
            "Origin".to_string(),
            "chrome-extension://".to_string()
        )]));
        // 多字节 UTF-8 Origin（字节 19 落在多字节字符中间）不得 panic，必须返回 false。
        assert!(!verify_origin(&[(
            "Origin".to_string(),
            "恶意中文来源站点测试".to_string()
        )]));
    }

    #[tokio::test]
    async fn timeout_cleans_up_pending_entry() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client_fut = TcpStream::connect(addr);
        let (client_tcp, server_res) = tokio::join!(client_fut, listener.accept());
        let client_tcp = client_tcp.unwrap();
        let (server_tcp, _) = server_res.unwrap();

        let _client_ws = WebSocketStream::from_raw_socket(client_tcp, Role::Client, None).await;
        let server_ws = WebSocketStream::from_raw_socket(server_tcp, Role::Server, None).await;

        let hub = Arc::new(WsHub::new());
        assert!(hub.install_connection(server_ws));
        assert!(hub.is_connected());

        let err = hub
            .send_with_timeout(ControlCommand::TabsList, Duration::from_millis(80))
            .await
            .unwrap_err();
        assert!(matches!(err, ControlError::Timeout { .. }), "{err:?}");
        assert_eq!(hub.pending_len(), 0, "超时后必须清除 pending 防止内存泄漏");
        hub.close();
    }
}
