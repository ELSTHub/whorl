//! 最小 CDP 客户端（Go `internal/detectprobe/cdp.go` 的逐字翻译）。
//!
//! 只实现本探针需要的部分：一次 `call` 等一个回包，忽略所有事件。
//! 不复用 `whorl-cdp`：这里保持独立，避免把注入层依赖带进检测自评。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

/// Go `websocket.Dialer{HandshakeTimeout: 10 * time.Second}`。
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Go `cl := &http.Client{Timeout: 5 * time.Second}`（`/json/version` 探测）。
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(5);
/// Go `conn.SetReadLimit(32 << 20)`。
pub const READ_LIMIT: usize = 32 << 20;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// CDP 错误对象：`cdp error %d: %s`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CdpError {
    pub code: i64,
    pub message: String,
}

impl std::fmt::Display for CdpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cdp error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for CdpError {}

/// 客户端错误。`Display` 文案与 Go 的 `fmt.Errorf` 对应。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    InvalidPort {
        port: i32,
    },
    NoCdp {
        port: i32,
        detail: String,
    },
    HttpStatus {
        port: i32,
        status: u16,
    },
    BadVersion {
        port: i32,
    },
    Dial {
        code: u16,
        detail: String,
    },
    Write {
        detail: String,
    },
    Closed,
    /// Go `context.DeadlineExceeded` 的文案。
    DeadlineExceeded,
    Cdp(CdpError),
    MissingTargetId,
    MissingSessionId,
    JsException(String),
    Decode(String),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPort { port } => write!(f, "无效的 CDP 端口: {port}"),
            Self::NoCdp { port, detail } => write!(f, "端口 {port} 上没有 CDP: {detail}"),
            Self::HttpStatus { port, status } => {
                write!(f, "端口 {port} 的 /json/version 返回 HTTP {status}")
            }
            Self::BadVersion { port } => {
                write!(f, "端口 {port} 的 /json/version 不是合法 CDP 响应")
            }
            Self::Dial { code, detail } => {
                write!(f, "连 CDP WebSocket 失败 (HTTP {code}): {detail}")
            }
            Self::Write { detail } => write!(f, "写 CDP 失败: {detail}"),
            Self::Closed => f.write_str("CDP 连接已关闭"),
            Self::DeadlineExceeded => f.write_str("context deadline exceeded"),
            Self::Cdp(e) => e.fmt(f),
            Self::MissingTargetId => f.write_str("Target.createTarget 未返回 targetId"),
            Self::MissingSessionId => f.write_str("Target.attachToTarget 未返回 sessionId"),
            Self::JsException(d) => write!(f, "JS 异常: {d}"),
            Self::Decode(d) => f.write_str(d),
        }
    }
}

impl std::error::Error for ClientError {}

type Reply = Result<Value, CdpError>;

struct Inner {
    /// 发送半边受异步锁保护，保证同一 WebSocket 的写序。
    sink: tokio::sync::Mutex<futures_util::stream::SplitSink<Ws, Message>>,
    next_id: Mutex<i64>,
    pending: Mutex<HashMap<i64, mpsc::Sender<Reply>>>,
    closed_tx: watch::Sender<bool>,
    closed_notify: Notify,
}

impl Inner {
    fn mark_closed(&self) {
        // Go `closeOnce.Do`；watch::send 替换值，重复调用无害。
        let _ = self.closed_tx.send_replace(true);
        self.closed_notify.notify_waiters();
    }
}

/// 一条浏览器级 CDP WebSocket 连接。
pub struct Client {
    inner: Arc<Inner>,
}

/// 对应 Go `wsURLFromPort`：GET `http://127.0.0.1:<port>/json/version` 取 webSocketDebuggerUrl。
pub async fn ws_url_from_port(port: i32) -> Result<String, ClientError> {
    if !(1..=65535).contains(&port) {
        return Err(ClientError::InvalidPort { port });
    }
    let url = format!("http://127.0.0.1:{port}/json/version");
    let cl = reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .no_proxy()
        .build()
        .map_err(|e| ClientError::NoCdp {
            port,
            detail: e.to_string(),
        })?;
    let resp = cl.get(&url).send().await.map_err(|e| ClientError::NoCdp {
        port,
        detail: e.to_string(),
    })?;
    let status = resp.status().as_u16();
    // Go：`body, _ := io.ReadAll(io.LimitReader(resp.Body, 8192))`，先读完再判状态码。
    let body = resp.bytes().await.unwrap_or_default();
    let body = &body[..body.len().min(8192)];
    if status != 200 {
        return Err(ClientError::HttpStatus { port, status });
    }
    #[derive(Deserialize)]
    struct Version {
        #[serde(default, rename = "webSocketDebuggerUrl")]
        ws: String,
    }
    match serde_json::from_slice::<Version>(body) {
        Ok(v) if !v.ws.is_empty() => Ok(v.ws),
        _ => Err(ClientError::BadVersion { port }),
    }
}

impl Client {
    /// 连到 `127.0.0.1:port` 的浏览器级 CDP WebSocket 端点。
    pub async fn dial(port: i32) -> Result<Client, ClientError> {
        let ws_url = ws_url_from_port(port).await?;
        let req = ws_url
            .as_str()
            .into_client_request()
            .map_err(|e| ClientError::Dial {
                code: 0,
                detail: e.to_string(),
            })?;
        // 读上限：Go 用 conn.SetReadLimit(32 << 20)。
        let cfg = WebSocketConfig::default()
            .max_message_size(Some(READ_LIMIT))
            .max_frame_size(Some(READ_LIMIT));
        // 对应 Go `websocket.Dialer{HandshakeTimeout: 10s, Proxy: nil}`：不走环境代理。
        let dial = tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            tokio_tungstenite::connect_async_with_config(req, Some(cfg), true),
        )
        .await;
        let stream = match dial {
            Err(_) => {
                return Err(ClientError::Dial {
                    code: 0,
                    detail: "websocket: the handshake timed out".to_string(),
                });
            }
            Ok(Err(e)) => {
                let code = match &e {
                    tokio_tungstenite::tungstenite::Error::Http(r) => r.status().as_u16(),
                    _ => 0,
                };
                return Err(ClientError::Dial {
                    code,
                    detail: e.to_string(),
                });
            }
            Ok(Ok((stream, _resp))) => stream,
        };
        let (sink, mut reader) = stream.split();
        let (closed_tx, _) = watch::channel(false);
        let inner = Arc::new(Inner {
            sink: tokio::sync::Mutex::new(sink),
            next_id: Mutex::new(0),
            pending: Mutex::new(HashMap::new()),
            closed_tx,
            closed_notify: Notify::new(),
        });
        let weak = Arc::downgrade(&inner);
        tokio::spawn(async move {
            // readLoop：defer c.Close()
            let _guard = CloseOnDrop(weak.clone());
            while let Some(item) = reader.next().await {
                let Ok(msg) = item else { return };
                let text = match msg {
                    Message::Text(t) => t.to_string(),
                    Message::Binary(b) => match String::from_utf8(b.to_vec()) {
                        Ok(t) => t,
                        Err(_) => return,
                    },
                    // 读超限等由 tungstenite 以 Err 形式给出；ping/pong/close 忽略。
                    _ => continue,
                };
                // Go `ReadJSON(&msg)` 失败 → return（并关闭）。
                let Ok(v) = serde_json::from_str::<Value>(&text) else {
                    return;
                };
                // Go 的 ID 为 int：缺失 / 0 都当事件丢弃。
                let id = v.get("id").and_then(Value::as_i64).unwrap_or(0);
                if id == 0 {
                    continue; // 事件：本探针不订阅，直接丢弃
                }
                let Some(inner) = weak.upgrade() else { return };
                let tx = lock(&inner.pending).remove(&id);
                if let Some(tx) = tx {
                    // 对应 Go 的非阻塞 `select { case ch <- msg: default: }`。
                    let _ = tx.try_send(parse_reply(&v));
                }
            }
        });
        Ok(Client { inner })
    }

    /// 关闭连接，可重复调用。
    pub fn close(&self) {
        self.inner.mark_closed();
    }

    /// 发出一条 CDP 命令并等待回包。`session_id` 为空表示浏览器级 target。
    ///
    /// 取消：用 `tokio::time::timeout_at` 包裹本 future，等价于 Go 的 ctx.Done。
    pub async fn call(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: &str,
    ) -> Result<Value, ClientError> {
        let mut closed_rx = self.inner.closed_tx.subscribe();
        if *closed_rx.borrow() {
            return Err(ClientError::Closed);
        }
        let id = {
            let mut next = lock(&self.inner.next_id);
            *next += 1;
            *next
        };
        let (tx, mut rx) = mpsc::channel::<Reply>(1);
        lock(&self.inner.pending).insert(id, tx);
        // defer：删除 pending 项。
        let _remove = PendingGuard {
            inner: &self.inner,
            id,
        };

        let mut frame = serde_json::Map::new();
        frame.insert("id".into(), json!(id));
        frame.insert("method".into(), json!(method));
        if let Some(p) = params.filter(|p| !p.is_null()) {
            frame.insert("params".into(), p);
        }
        if !session_id.is_empty() {
            frame.insert("sessionId".into(), json!(session_id));
        }
        let raw = Value::Object(frame).to_string();
        {
            let mut sink = self.inner.sink.lock().await;
            sink.send(Message::Text(raw.into()))
                .await
                .map_err(|e| ClientError::Write {
                    detail: e.to_string(),
                })?;
        }

        // 与 Go select 三路对应：ctx.Done（调用方的 timeout）/ closed / 回包。
        tokio::select! {
            biased;
            _ = closed_rx.changed() => Err(ClientError::Closed),
            reply = rx.recv() => match reply {
                Some(Ok(v)) => Ok(v),
                Some(Err(e)) => Err(ClientError::Cdp(e)),
                None => Err(ClientError::Closed),
            },
        }
    }

    /// 把 `result` 反序列化到 `T`；`result` 缺失按空对象处理（Go 零值语义）。
    pub async fn call_json<T: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        params: Option<Value>,
        session_id: &str,
    ) -> Result<T, ClientError> {
        let res = self.call(method, params, session_id).await?;
        let res = if res.is_null() { json!({}) } else { res };
        serde_json::from_value(res).map_err(|e| ClientError::Decode(e.to_string()))
    }

    /// 在指定 session 上执行 JS 表达式，返回 `result.value` 的 JSON 值。
    pub async fn eval(&self, session_id: &str, expr: &str) -> Result<Value, ClientError> {
        #[derive(Deserialize)]
        struct EvalReply {
            #[serde(default)]
            result: EvalInner,
            #[serde(default, rename = "exceptionDetails")]
            exception_details: Option<ExceptionDetails>,
        }
        #[derive(Deserialize, Default)]
        struct EvalInner {
            #[serde(default)]
            value: Option<Value>,
        }
        #[derive(Deserialize)]
        struct ExceptionDetails {
            #[serde(default)]
            text: String,
            #[serde(default)]
            exception: ExceptionObj,
        }
        #[derive(Deserialize, Default)]
        struct ExceptionObj {
            #[serde(default)]
            description: String,
        }
        let r: EvalReply = self
            .call_json(
                "Runtime.evaluate",
                Some(json!({
                    "expression": expr,
                    "returnByValue": true,
                    "awaitPromise": true,
                    "userGesture": true,
                })),
                session_id,
            )
            .await?;
        if let Some(ex) = r.exception_details {
            let mut d = ex.exception.description;
            if d.is_empty() {
                d = ex.text;
            }
            return Err(ClientError::JsException(d));
        }
        Ok(r.result.value.unwrap_or(Value::Null))
    }

    /// 开一个新页面 target，返回 targetId。
    pub async fn create_target(&self, url: &str) -> Result<String, ClientError> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default, rename = "targetId")]
            target_id: String,
        }
        let r: R = self
            .call_json("Target.createTarget", Some(json!({"url": url})), "")
            .await?;
        if r.target_id.is_empty() {
            return Err(ClientError::MissingTargetId);
        }
        Ok(r.target_id)
    }

    /// 把某个 target 附加到当前连接（flatten:true），返回 sessionId。
    pub async fn attach(&self, target_id: &str) -> Result<String, ClientError> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default, rename = "sessionId")]
            session_id: String,
        }
        let r: R = self
            .call_json(
                "Target.attachToTarget",
                Some(json!({"targetId": target_id, "flatten": true})),
                "",
            )
            .await?;
        if r.session_id.is_empty() {
            return Err(ClientError::MissingSessionId);
        }
        Ok(r.session_id)
    }
}

/// 探针只看 `Evaluator::eval` 的返回值；错误统一为可读字符串（即 Go 的 `err.Error()`）。
impl crate::probe::Evaluator for Client {
    fn eval<'a>(
        &'a self,
        session_id: &'a str,
        expr: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send + 'a>>
    {
        Box::pin(async move {
            Client::eval(self, session_id, expr)
                .await
                .map_err(|e| e.to_string())
        })
    }
}

/// 锁中毒时仍复用内部数据：本结构只存临时索引，不变量在 panic 后仍成立。
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct PendingGuard<'a> {
    inner: &'a Arc<Inner>,
    id: i64,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        lock(&self.inner.pending).remove(&self.id);
    }
}

struct CloseOnDrop(std::sync::Weak<Inner>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        if let Some(inner) = self.0.upgrade() {
            // 对应 readLoop 的 defer c.Close()。
            inner.mark_closed();
        }
    }
}

fn parse_reply(v: &Value) -> Reply {
    if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
        #[derive(Deserialize)]
        struct RawErr {
            #[serde(default)]
            code: i64,
            #[serde(default)]
            message: String,
        }
        return match serde_json::from_value::<RawErr>(err.clone()) {
            Ok(e) => Err(CdpError {
                code: e.code,
                message: e.message,
            }),
            Err(e) => Err(CdpError {
                code: 0,
                message: e.to_string(),
            }),
        };
    }
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}
