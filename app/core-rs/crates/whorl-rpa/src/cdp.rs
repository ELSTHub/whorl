//! 最小 CDP over WebSocket 客户端：每次运行一条独立连接，attach 到页面 target 后发扁平会话命令。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

type PendingMap = HashMap<u64, oneshot::Sender<Result<Value, CdpError>>>;

#[derive(Debug, Error)]
pub enum CdpError {
    #[error("环境没有 CDP 端口（未启动？）")]
    NoPort,
    #[error("端口 {port} 上没有可用的 CDP: {detail}")]
    VersionRequest { port: i32, detail: String },
    #[error("端口 {port} 的 /json/version 不是合法 CDP 响应")]
    VersionResponse { port: i32 },
    #[error("连 CDP 失败: {0}")]
    Connect(String),
    #[error("CDP 连接已关闭")]
    Closed,
    #[error("写 CDP 失败: {0}")]
    Write(String),
    #[error("cdp error {code}: {message}")]
    Rpc { code: i64, message: String },
    #[error("打开页面失败: {0}")]
    NewPage(Box<CdpError>),
    #[error("attach 页面失败: {0}")]
    Attach(Box<CdpError>),
    #[error("没有找到 page target")]
    NoPage,
    #[error("JS 异常: {0}")]
    JsException(String),
    #[error("URL 不合法（需要 scheme）: {0:?}")]
    InvalidUrl(String),
    #[error("Page.navigate 失败: {0}")]
    Navigate(Box<CdpError>),
    #[error("等待页面加载超时（{0}）")]
    LoadTimeout(String),
}

enum Outbound {
    Text(String),
    Close,
}

struct Inner {
    next_id: AtomicU64,
    pending: Arc<Mutex<PendingMap>>,
    outbound: mpsc::UnboundedSender<Outbound>,
    closed: watch::Sender<bool>,
    reader: Mutex<Option<JoinHandle<()>>>,
    writer: Mutex<Option<JoinHandle<()>>>,
}

impl Inner {
    fn shutdown(&self) {
        self.closed.send_replace(true);
        let _ = self.outbound.send(Outbound::Close);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shutdown();
        if let Ok(mut slot) = self.reader.lock()
            && let Some(handle) = slot.take()
        {
            handle.abort();
        }
        if let Ok(mut slot) = self.writer.lock()
            && let Some(handle) = slot.take()
        {
            handle.abort();
        }
    }
}

#[derive(Clone)]
pub struct CdpClient {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for CdpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CdpClient").finish_non_exhaustive()
    }
}

struct PendingGuard<'a> {
    pending: &'a Mutex<PendingMap>,
    id: u64,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.pending.lock() {
            map.remove(&self.id);
        }
    }
}

impl CdpClient {
    pub async fn connect(ws_url: &str) -> Result<Self, CdpError> {
        let handshake = tokio::time::timeout(Duration::from_secs(10), connect_async(ws_url))
            .await
            .map_err(|_| CdpError::Connect("WebSocket 握手超时".to_string()))?
            .map_err(|e| CdpError::Connect(e.to_string()))?;
        let (stream, _) = handshake;
        let (mut sink, mut source) = stream.split();
        let (outbound, mut rx) = mpsc::unbounded_channel::<Outbound>();
        let (closed, _) = watch::channel(false);
        let pending: Arc<Mutex<PendingMap>> = Arc::new(Mutex::new(HashMap::new()));

        let writer_closed = closed.clone();
        let writer = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                match msg {
                    Outbound::Text(raw) => {
                        if let Err(e) = sink.send(Message::Text(raw.into())).await {
                            let _ = e;
                            break;
                        }
                    }
                    Outbound::Close => {
                        let _ = sink.send(Message::Close(None)).await;
                        break;
                    }
                }
            }
            writer_closed.send_replace(true);
        });

        let reader_pending = Arc::clone(&pending);
        let reader_closed = closed.clone();
        let reader = tokio::spawn(async move {
            loop {
                let msg = match source.next().await {
                    Some(Ok(msg)) => msg,
                    Some(Err(e)) => {
                        let _ = e;
                        break;
                    }
                    None => break,
                };
                let raw = match msg {
                    Message::Text(text) => text.to_string(),
                    Message::Binary(bytes) => match String::from_utf8(bytes.to_vec()) {
                        Ok(s) => s,
                        Err(_) => break,
                    },
                    Message::Ping(_) | Message::Pong(_) => continue,
                    Message::Close(_) => break,
                    Message::Frame(_) => continue,
                };
                let value: Value = match serde_json::from_str(&raw) {
                    Ok(v) => v,
                    Err(_) => break,
                };
                let id = value.get("id").and_then(Value::as_u64).unwrap_or(0);
                if id != 0 {
                    let sender = match reader_pending.lock() {
                        Ok(mut map) => map.remove(&id),
                        Err(_) => None,
                    };
                    if let Some(sender) = sender {
                        let reply = if let Some(err) = value.get("error").filter(|e| !e.is_null()) {
                            Err(CdpError::Rpc {
                                code: err.get("code").and_then(Value::as_i64).unwrap_or(0),
                                message: err
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                            })
                        } else {
                            Ok(value.get("result").cloned().unwrap_or(Value::Null))
                        };
                        let _ = sender.send(reply);
                    }
                }
            }
            reader_closed.send_replace(true);
        });

        Ok(Self {
            inner: Arc::new(Inner {
                next_id: AtomicU64::new(0),
                pending,
                outbound,
                closed,
                reader: Mutex::new(Some(reader)),
                writer: Mutex::new(Some(writer)),
            }),
        })
    }

    pub fn close(&self) {
        self.inner.shutdown();
    }

    pub async fn is_closed(&self) -> bool {
        let mut rx = self.inner.closed.subscribe();
        *rx.borrow_and_update() || rx.changed().await.is_err()
    }

    pub async fn call(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: &str,
    ) -> Result<Value, CdpError> {
        let mut closed = self.inner.closed.subscribe();
        if *closed.borrow_and_update() {
            return Err(CdpError::Closed);
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let mut frame = json!({"id": id, "method": method});
        if let Some(params) = params {
            frame["params"] = params;
        }
        if !session_id.is_empty() {
            frame["sessionId"] = Value::String(session_id.to_string());
        }
        let raw = serde_json::to_string(&frame).map_err(|e| CdpError::Write(e.to_string()))?;
        let (tx, rx) = oneshot::channel();
        match self.inner.pending.lock() {
            Ok(mut map) => {
                map.insert(id, tx);
            }
            Err(_) => return Err(CdpError::Closed),
        }
        let _guard = PendingGuard {
            pending: self.inner.pending.as_ref(),
            id,
        };
        if self.inner.outbound.send(Outbound::Text(raw)).is_err() {
            return Err(CdpError::Closed);
        }
        tokio::select! {
            reply = rx => reply.unwrap_or(Err(CdpError::Closed)),
            _ = closed.wait_for(|closed| *closed) => Err(CdpError::Closed),
        }
    }
}

pub async fn ws_url_of(port: i32) -> Result<String, CdpError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        // 对环回 CDP 端口直连，不被系统/环境代理接管（Go 的 http.Client 默认绕过 localhost）。
        .no_proxy()
        .build()
        .map_err(|e| CdpError::VersionRequest {
            port,
            detail: e.to_string(),
        })?;
    let url = format!("http://127.0.0.1:{port}/json/version");
    let mut resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| CdpError::VersionRequest {
            port,
            detail: error_chain(&e),
        })?;
    let mut buf: Vec<u8> = Vec::new();
    while buf.len() < 8192 {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let room = 8192 - buf.len();
                buf.extend_from_slice(&chunk[..chunk.len().min(room)]);
            }
            Ok(None) | Err(_) => break,
        }
    }
    let valid = serde_json::from_slice::<Value>(&buf)
        .ok()
        .and_then(|v| v.get("webSocketDebuggerUrl")?.as_str().map(str::to_string))
        .filter(|s| !s.is_empty());
    valid.ok_or(CdpError::VersionResponse { port })
}

fn error_chain(err: &dyn std::error::Error) -> String {
    let mut out = err.to_string();
    let mut cur = err.source();
    while let Some(src) = cur {
        out.push_str(": ");
        out.push_str(&src.to_string());
        cur = src.source();
    }
    out
}

#[derive(Debug, Clone, Default)]
pub struct TargetInfo {
    pub target_id: String,
    pub kind: String,
    pub title: String,
    pub url: String,
}

impl TargetInfo {
    fn from_value(v: &Value) -> Self {
        let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        Self {
            target_id: text("targetId"),
            kind: text("type"),
            title: text("title"),
            url: text("url"),
        }
    }
}

#[derive(Clone)]
pub struct Target {
    pub(crate) client: CdpClient,
    pub(crate) sid: String,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("sid", &self.sid)
            .finish_non_exhaustive()
    }
}

/// 显式关闭连接；可重复调用，Drop 也会关闭。
pub struct Cleanup {
    client: CdpClient,
}

impl Cleanup {
    pub fn close(&self) {
        self.client.close();
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        self.client.close();
    }
}

pub async fn dial_window(port: i32) -> Result<(Target, Cleanup), CdpError> {
    if port <= 0 {
        return Err(CdpError::NoPort);
    }
    let ws = ws_url_of(port).await?;
    let client = CdpClient::connect(&ws).await?;
    let cleanup = Cleanup {
        client: client.clone(),
    };
    let mut tid = String::new();
    if let Ok(page) = first_page(&client).await {
        tid = page.target_id;
    }
    if tid.is_empty() {
        let id = new_page(&client, "about:blank")
            .await
            .map_err(|e| CdpError::NewPage(Box::new(e)))?;
        tid = id;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if attach(&client, &tid).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    let sid = attach(&client, &tid)
        .await
        .map_err(|e| CdpError::Attach(Box::new(e)))?;
    Ok((Target { client, sid }, cleanup))
}

pub(crate) async fn first_page(client: &CdpClient) -> Result<TargetInfo, CdpError> {
    let result = client.call("Target.getTargets", None, "").await?;
    let infos = result
        .get("targetInfos")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(TargetInfo::from_value)
                .filter(|t| t.kind == "page" && t.title != "whorl-probe")
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if let Some(page) = infos
        .iter()
        .find(|t| !t.url.is_empty() && t.url != "about:blank")
    {
        return Ok(page.clone());
    }
    infos.first().cloned().ok_or(CdpError::NoPage)
}

pub(crate) async fn attach(client: &CdpClient, target_id: &str) -> Result<String, CdpError> {
    let result = client
        .call(
            "Target.attachToTarget",
            Some(json!({"targetId": target_id, "flatten": true})),
            "",
        )
        .await?;
    Ok(result
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string())
}

async fn new_page(client: &CdpClient, url: &str) -> Result<String, CdpError> {
    let url = if url.is_empty() { "about:blank" } else { url };
    let result = client
        .call("Target.createTarget", Some(json!({"url": url})), "")
        .await?;
    Ok(result
        .get("targetId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string())
}

impl Target {
    /// Runtime.evaluate 的 result.value；JS 返回 undefined 时保留 None。
    async fn eval_raw(&self, expr: &str) -> Result<Option<Value>, CdpError> {
        let params = json!({
            "expression": expr,
            "returnByValue": true,
            "awaitPromise": true,
            "userGesture": true,
        });
        let reply = self
            .client
            .call("Runtime.evaluate", Some(params), &self.sid)
            .await?;
        if let Some(details) = reply.get("exceptionDetails").filter(|v| !v.is_null()) {
            let description = details
                .get("exception")
                .and_then(|e| e.get("description"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let text = if let Some(d) = description {
                d
            } else {
                details.get("text").and_then(Value::as_str).unwrap_or("")
            };
            return Err(CdpError::JsException(text.to_string()));
        }
        Ok(reply.get("result").and_then(|r| r.get("value")).cloned())
    }

    /// 在页面主世界求值，返回 result.value（缺失为 null）。
    pub async fn eval(&self, expr: &str) -> Result<Value, CdpError> {
        Ok(self.eval_raw(expr).await?.unwrap_or(Value::Null))
    }

    /// 求值并把结果转成字符串（JSON null / undefined → ""）。
    pub async fn eval_str(&self, expr: &str) -> Result<String, CdpError> {
        match self.eval_raw(expr).await? {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(s)) => Ok(s),
            Some(other) => Ok(serde_json::to_string(&other)
                .unwrap_or_else(|_| other.to_string())
                .trim()
                .to_string()),
        }
    }

    /// 求值并转 bool（只认 JSON true / false；其余原样作为第二返回值）。
    pub async fn eval_bool(&self, expr: &str) -> Result<(bool, String), CdpError> {
        let raw = match self.eval_raw(expr).await? {
            None => String::new(),
            Some(Value::Bool(true)) => "true".to_string(),
            Some(Value::Bool(false)) => "false".to_string(),
            Some(Value::Null) => "null".to_string(),
            Some(other) => serde_json::to_string(&other)
                .unwrap_or_else(|_| other.to_string())
                .trim()
                .to_string(),
        };
        Ok((raw == "true", raw))
    }

    /// 导航并等到 readyState=interactive 以上（或超时）。
    pub async fn navigate(&self, url: &str, timeout: Duration) -> Result<(), CdpError> {
        if !url.contains("://") && !url.starts_with("file:") && !url.starts_with("about:") {
            return Err(CdpError::InvalidUrl(url.to_string()));
        }
        let _ = self
            .client
            .call("Page.enable", Some(json!({})), &self.sid)
            .await;
        self.client
            .call("Page.navigate", Some(json!({"url": url})), &self.sid)
            .await
            .map_err(|e| CdpError::Navigate(Box::new(e)))?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Ok(s) = self.eval_str("document.readyState").await
                && (s == "interactive" || s == "complete")
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        Err(CdpError::LoadTimeout(go_duration(timeout)))
    }
}

/// Go `time.Duration.String()` 的常用输出，用于「等待页面加载超时（…）」原文。
pub(crate) fn go_duration(d: Duration) -> String {
    const NANOS_PER_SECOND: u128 = 1_000_000_000;
    let mut nanos = d.as_nanos();
    if nanos == 0 {
        return "0s".to_string();
    }
    let sign = "";
    let _ = sign;
    let mut out = String::new();
    if nanos >= 3600 * NANOS_PER_SECOND {
        let hours = nanos / (3600 * NANOS_PER_SECOND);
        out.push_str(&format!("{hours}h"));
        nanos %= 3600 * NANOS_PER_SECOND;
    }
    if nanos >= 60 * NANOS_PER_SECOND || !out.is_empty() {
        let mins = nanos / (60 * NANOS_PER_SECOND);
        out.push_str(&format!("{mins}m"));
        nanos %= 60 * NANOS_PER_SECOND;
    }
    if nanos >= NANOS_PER_SECOND || !out.is_empty() {
        let secs = nanos / NANOS_PER_SECOND;
        let frac = nanos % NANOS_PER_SECOND;
        if frac == 0 {
            out.push_str(&format!("{secs}s"));
        } else {
            let digits = format!("{frac:09}");
            out.push_str(&format!("{secs}.{}s", digits.trim_end_matches('0')));
        }
        return out;
    }
    if nanos >= 1_000_000 {
        let ms = nanos / 1_000_000;
        let frac = nanos % 1_000_000;
        if frac == 0 {
            return format!("{ms}ms");
        }
        let digits = format!("{frac:06}");
        return format!("{ms}.{}ms", digits.trim_end_matches('0'));
    }
    if nanos >= 1_000 {
        let us = nanos / 1_000;
        let frac = nanos % 1_000;
        if frac == 0 {
            return format!("{us}µs");
        }
        let digits = format!("{frac:03}");
        return format!("{us}.{}µs", digits.trim_end_matches('0'));
    }
    format!("{nanos}ns")
}
