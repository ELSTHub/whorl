//! 最小 CDP over WebSocket 客户端（Go 侧 cdp.go 的逐字翻译；传输层换成 tokio-tungstenite）。
//!
//! 协议要点与 Go 一致：
//!   - 浏览器级命令走 /json/version 返回的 webSocketDebuggerUrl；
//!   - 要给某个页面发命令，必须先 Target.attachToTarget（flatten:true），之后在命令里带 sessionId；
//!   - 页面事件与命令回包共用同一条连接，靠 id / method 区分；
//!   - `send`（Go 的 Call）按 id 路由回包；`send_nowait`（Go 的 Send）只写不读，返回一个稍后给出
//!     明确结果的句柄（Ok / Protocol / SendTimeout / ConnClosed，绝不"关闭了但没值"）。
//!
//! 与 Go 的一处差异：读循环对 `Target.receivedMessageFromTarget`（非 flatten 模式）做了展开——
//! 把内层 JSON 按普通帧重新路由（有 id 回 pending，有 method 进事件流，sessionId 取外层 params.sessionId）。
//! Go 只用 flatten:true，不处理这条事件；展开对 flatten 模式无影响。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, Weak};
use std::time::Duration;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::{Mutex as AsyncMutex, broadcast, oneshot, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::error::CdpError;
use crate::http::ws_url;

/// Go：`sendTimeout` — Send 等回包的上限（暂停中的 target 在放行之后才回包）。
pub const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// Go：`websocket.Dialer{HandshakeTimeout: 10 * time.Second}`
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Go：`conn.SetReadLimit(64 << 20)` — addScriptToEvaluateOnNewDocument 的脚本有 20KB+。
pub const READ_LIMIT: usize = 64 << 20;
/// Go：`probeTargetTitle` — verify 探针页的标题，FirstPage 跳过它。
pub const PROBE_TARGET_TITLE: &str = "whorl-probe";
const EVENT_CHANNEL_CAPACITY: usize = 4096;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Pending = StdMutex<HashMap<u64, oneshot::Sender<Result<Value, CdpError>>>>;
/// 某 session 上排队的 load waiter：`(id, sender)`，id 用于按条精确摘除。
type WaiterList = Vec<(u64, oneshot::Sender<()>)>;

/// 一条 CDP 事件（对应 Go 传给 hook 的 cdpMessage 的 method / sessionId / params 三个字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CdpEvent {
    pub method: String,
    #[serde(default, rename = "sessionId")]
    pub session_id: String,
    #[serde(default)]
    pub params: Value,
}

/// 对应 Go `TargetInfo`（Target.getTargets 的条目）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInfo {
    pub target_id: String,
    #[serde(rename = "type")]
    pub target_type: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
}

/// 对应 Go `originalURLOf` 里 history.entries[] 的条目。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationEntry {
    pub id: i64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    #[serde(rename = "userTypedURL")]
    pub user_typed_url: String,
    #[serde(default)]
    pub transition_type: String,
}

/// 对应 `Page.getNavigationHistory` 的 result。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationHistory {
    pub current_index: i64,
    #[serde(default)]
    pub entries: Vec<NavigationEntry>,
}

/// `send_nowait` 的回包句柄：一定给出一个明确结果（对应 Go Send 返回的 `<-chan error`）。
///
///   - `Ok(())`：内核回包且没有 error 字段；
///   - `Err(Protocol)`：内核回包但报错；
///   - `Err(SendTimeout)`：send_timeout 内没回包（已清掉 pending，回包晚到会被丢弃）；
///   - `Err(ConnClosed)`：写入之后连接先断了。
#[derive(Debug)]
pub struct SendHandle {
    rx: oneshot::Receiver<Result<(), CdpError>>,
}

impl SendHandle {
    /// 等待并消费回包结果。句柄被 drop 不会泄漏：内部的等待任务到点自己清理。
    pub async fn wait(self) -> Result<(), CdpError> {
        self.rx.await.unwrap_or(Err(CdpError::Closed))
    }
}

/// 一次已注册的 load 等待（`Page.loadEventFired` waiter）。
pub struct LoadWaiter {
    sid: String,
    id: u64,
    rx: oneshot::Receiver<()>,
    shared: Weak<Shared>,
}

impl Drop for LoadWaiter {
    fn drop(&mut self) {
        // 超时 / 断连 / 调用方根本没等（navigate 失败时直接丢弃）：按 id 精确摘掉本条，
        // sender 不会残留在表里按 session 越攒越多。
        remove_waiter(&self.shared, &self.sid, self.id);
    }
}

impl LoadWaiter {
    /// 等到该 session 上的 load 事件；超时 / 连接断开返回 false。
    pub async fn wait(mut self, timeout: Duration) -> bool {
        let timeout = if timeout.is_zero() {
            Duration::from_secs(5)
        } else {
            timeout
        };
        let Some(shared) = self.shared.upgrade() else {
            return false;
        };
        let mut closed_rx = shared.closed_tx.subscribe();
        let fired = if *closed_rx.borrow() {
            false
        } else {
            tokio::select! {
                r = &mut self.rx => r.is_ok(),
                _ = tokio::time::sleep(timeout) => false,
                _ = closed_rx.changed() => false,
            }
        };
        // 没等到：Drop（按 id 精确 remove）在本函数返回时兜底摘表。
        fired
    }
}

/// 按 `(session, id)` 从表里摘掉一条 waiter（幂等；已被 notify_load 唤醒过就是 no-op）。
fn remove_waiter(shared: &Weak<Shared>, sid: &str, id: u64) {
    let Some(s) = shared.upgrade() else {
        return;
    };
    let mut w = lock(&s.load_waiters);
    if let Some(list) = w.get_mut(sid) {
        list.retain(|(i, _)| *i != id);
        if list.is_empty() {
            w.remove(sid);
        }
    }
}

struct Shared {
    instance_id: u64,
    /// `None` = 已关闭并放掉（`close()` 取走后 drop 即关写侧 socket）。
    sink: AsyncMutex<Option<SplitSink<Ws, Message>>>,
    pending: Pending,
    next_id: AtomicCounter,
    sessions: StdMutex<HashMap<String, String>>,
    closed_tx: watch::Sender<bool>,
    events_tx: broadcast::Sender<CdpEvent>,
    load_waiters: StdMutex<HashMap<String, WaiterList>>,
    waiter_seq: AtomicCounter,
    fb_done: StdMutex<HashSet<String>>,
    send_timeout: Duration,
}

/// 自增 id（从 1 起，与 Go 的 nextID++ 一致）。
struct AtomicCounter(std::sync::atomic::AtomicU64);

/// 连接实例的全局唯一编号（注入处理器注册表的键，避免 Arc 地址复用）。
fn next_instance_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl AtomicCounter {
    fn next(&self) -> u64 {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
    }
}

fn lock<T>(m: &StdMutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 一条 CDP 连接。可 Clone（共享同一条连接）；最后一个引用 drop 时关闭连接。
#[derive(Clone)]
pub struct Client {
    shared: Arc<Shared>,
    reader: Arc<StdMutex<Option<JoinHandle<()>>>>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("closed", &self.is_closed())
            .field("pending", &lock(&self.shared.pending).len())
            .finish_non_exhaustive()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if Arc::strong_count(&self.shared) == 1 {
            self.close();
            if let Some(h) = self.reader.lock().ok().and_then(|mut g| g.take()) {
                h.abort();
            }
        }
    }
}

/// 连接的弱句柄：只用于"不能吊着连接"的后台任务（注入处理器）。
///
/// 两个 `Weak` 都失效（= 所有 `Client` 都已 drop）时 `upgrade` 返回 None，任务据此退出。
pub(crate) struct WeakClient {
    shared: Weak<Shared>,
    reader: Weak<StdMutex<Option<JoinHandle<()>>>>,
}

impl WeakClient {
    pub(crate) fn upgrade(&self) -> Option<Client> {
        Some(Client {
            shared: self.shared.upgrade()?,
            reader: self.reader.upgrade()?,
        })
    }
}

impl Client {
    /// 对应 Go `DialCDP(wsURL)`：连到浏览器级 WebSocket 端点。
    pub async fn connect(ws_url_text: &str) -> Result<Client, CdpError> {
        Self::connect_with_send_timeout(ws_url_text, SEND_TIMEOUT).await
    }

    /// 同 [`Client::connect`]，但覆盖等回包上限（测试用；生产路径用默认 30s）。
    pub async fn connect_with_send_timeout(
        ws_url_text: &str,
        send_timeout: Duration,
    ) -> Result<Client, CdpError> {
        let cfg = WebSocketConfig::default()
            .max_message_size(Some(READ_LIMIT))
            .max_frame_size(Some(READ_LIMIT));
        let dial = tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            tokio_tungstenite::connect_async_with_config(ws_url_text, Some(cfg), true),
        )
        .await;
        let (stream, _resp) = match dial {
            Err(_elapsed) => {
                let source = WsError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "websocket: the handshake timed out",
                ));
                return Err(CdpError::Connect { code: 0, source });
            }
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => {
                let code = match &e {
                    WsError::Http(r) => r.status().as_u16(),
                    _ => 0,
                };
                return Err(CdpError::Connect { code, source: e });
            }
        };
        let (sink, stream) = stream.split();
        let (closed_tx, closed_rx) = watch::channel(false);
        let (events_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let shared = Arc::new(Shared {
            instance_id: next_instance_id(),
            sink: AsyncMutex::new(Some(sink)),
            pending: StdMutex::new(HashMap::new()),
            next_id: AtomicCounter(std::sync::atomic::AtomicU64::new(0)),
            sessions: StdMutex::new(HashMap::new()),
            closed_tx,
            events_tx,
            load_waiters: StdMutex::new(HashMap::new()),
            waiter_seq: AtomicCounter(std::sync::atomic::AtomicU64::new(0)),
            fb_done: StdMutex::new(HashSet::new()),
            send_timeout,
        });
        let reader = tokio::spawn(read_loop(Arc::downgrade(&shared), stream, closed_rx));
        Ok(Client {
            shared,
            reader: Arc::new(StdMutex::new(Some(reader))),
        })
    }

    /// 先 GET `http://127.0.0.1:<port>/json/version` 取 webSocketDebuggerUrl，再连。
    pub async fn connect_port(port: u16) -> Result<Client, CdpError> {
        let ws = ws_url(port).await?;
        Self::connect(&ws).await
    }

    /// 关连接。可重复调用。
    ///
    /// 只置标志不够：sink 还被 `Arc<Shared>` 握着，TCP 连接会一直开到最后一个 `Client` drop。
    /// 这里置完标志再向 sink 发 `Message::Close` 并放掉它；读侧由 `read_loop` 看到标志后退出时
    /// drop，两半都放掉 socket 才真的关。
    pub fn close(&self) {
        self.shared.closed_tx.send_replace(true);
        let shared = Arc::clone(&self.shared);
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move {
                    let taken = shared.sink.lock().await.take();
                    if let Some(mut sink) = taken {
                        let _ = sink.send(Message::Close(None)).await;
                        let _ = sink.close().await;
                    }
                });
            }
            Err(_) => {
                // 没有运行时（Drop 发生在异步上下文之外）：发不了 Close 帧，
                // 锁空闲就直接放掉 sink，让 socket 随读循环退出一起关。
                if let Ok(mut guard) = shared.sink.try_lock() {
                    drop(guard.take());
                }
            }
        }
    }

    /// 连接是否已关闭（读循环退出 / 显式 close）。
    #[must_use]
    pub fn is_closed(&self) -> bool {
        *self.shared.closed_tx.borrow()
    }

    /// 对应 Go `Done()`：连接断开时完成。
    pub async fn done(&self) {
        let mut rx = self.shared.closed_tx.subscribe();
        if *rx.borrow() {
            return;
        }
        let _ = rx.changed().await;
    }

    /// 事件流：每条带 method 的事件都会进这里（Go 的 onEvent hook 的替代）。
    pub fn events(&self) -> broadcast::Receiver<CdpEvent> {
        self.shared.events_tx.subscribe()
    }

    // ---- 发命令 ----

    /// 对应 Go `Call`：发命令并等回包。`session_id` 为 None / 空表示发到浏览器 target。
    ///
    /// 等待上限是 [`SEND_TIMEOUT`]（30s；Go 的 Call 由调用方的 ctx 决定，Rust 没有Ctx，
    /// 所以把 Go Send 的 30s 作为默认，需要更短的用 [`Client::send_with_timeout`]）。
    pub async fn send(
        &self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, CdpError> {
        self.send_with_timeout(session_id, method, params, self.shared.send_timeout)
            .await
    }

    /// 同 [`Client::send`]，自定义等回包上限。
    pub async fn send_with_timeout(
        &self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, CdpError> {
        if self.is_closed() {
            return Err(CdpError::Closed);
        }
        let (id, mut rx) = self.register_pending();
        if let Err(e) = self.write_frame(id, session_id, method, params).await {
            lock(&self.shared.pending).remove(&id);
            return Err(e);
        }
        let mut closed_rx = self.shared.closed_tx.subscribe();
        if *closed_rx.borrow() {
            lock(&self.shared.pending).remove(&id);
            return Err(CdpError::Closed);
        }
        let result = tokio::select! {
            r = &mut rx => r.unwrap_or(Err(CdpError::Closed)),
            _ = closed_rx.changed() => Err(CdpError::Closed),
            _ = tokio::time::sleep(timeout) => Err(CdpError::SendTimeout),
        };
        if result.is_err() {
            // 失败时清掉 pending，避免表无限长（回包晚到会被丢弃）。
            lock(&self.shared.pending).remove(&id);
        }
        result
    }

    /// 对应 Go `Send`：只把命令写出去，不等回包。
    ///
    /// 为什么必须有这一条：`waitForDebuggerOnStart:true` 时新 target 的渲染进程是暂停的，
    /// 对它发 Page.enable 会一直不返回；Playwright/Chrome 的标准做法是把 enable/addScript
    /// 写进去（同一条 WebSocket 的写序保证到达顺序），紧接着发 Runtime.runIfWaitingForDebugger 放行。
    pub async fn send_nowait(
        &self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<SendHandle, CdpError> {
        if self.is_closed() {
            return Err(CdpError::Closed);
        }
        let (id, mut rx) = self.register_pending();
        if let Err(e) = self.write_frame(id, session_id, method, params).await {
            lock(&self.shared.pending).remove(&id);
            return Err(e);
        }
        let shared = Arc::clone(&self.shared);
        let (tx, done_rx) = oneshot::channel();
        let mut closed_rx = self.shared.closed_tx.subscribe();
        tokio::spawn(async move {
            let res = if *closed_rx.borrow() {
                lock(&shared.pending).remove(&id);
                Err(CdpError::ConnClosed)
            } else {
                let r = tokio::select! {
                    r = &mut rx => r.unwrap_or(Err(CdpError::Closed)).map(|_| ()),
                    _ = closed_rx.changed() => Err(CdpError::ConnClosed),
                    _ = tokio::time::sleep(shared.send_timeout) => Err(CdpError::SendTimeout),
                };
                if r.is_err() {
                    lock(&shared.pending).remove(&id);
                }
                r
            };
            let _ = tx.send(res);
        });
        Ok(SendHandle { rx: done_rx })
    }

    fn register_pending(&self) -> (u64, oneshot::Receiver<Result<Value, CdpError>>) {
        let id = self.shared.next_id.next();
        let (tx, rx) = oneshot::channel();
        lock(&self.shared.pending).insert(id, tx);
        (id, rx)
    }

    async fn write_frame(
        &self,
        id: u64,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<(), CdpError> {
        let mut frame = json!({ "id": id, "method": method });
        if !params.is_null() {
            frame["params"] = params;
        }
        if let Some(sid) = session_id.filter(|s| !s.is_empty()) {
            frame["sessionId"] = json!(sid);
        }
        let text = frame.to_string();
        let mut sink = self.shared.sink.lock().await;
        let Some(sink) = sink.as_mut() else {
            return Err(CdpError::Closed);
        };
        sink.send(Message::Text(text.into()))
            .await
            .map_err(|source| CdpError::Write { source })
    }

    // ---- target / session ----

    /// 对应 Go `Attach`：把某个 target 附加到当前连接（flatten:true），返回 sessionId 并记入表。
    pub async fn attach(&self, target_id: &str) -> Result<String, CdpError> {
        let r = self
            .send(
                None,
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
            )
            .await?;
        let sid = r
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        lock(&self.shared.sessions).insert(target_id.to_string(), sid.clone());
        Ok(sid)
    }

    /// 对应 Go `SessionFor`：查已建立的 session。
    #[must_use]
    pub fn session_for(&self, target_id: &str) -> Option<String> {
        lock(&self.shared.sessions).get(target_id).cloned()
    }

    /// 对应 Go `FirstPage`：第一个 type=page 的 target（优先 url 非空的；跳过 verify 探针页）。
    pub async fn first_page(&self) -> Result<TargetInfo, CdpError> {
        let targets = self.get_targets().await?;
        let mut fallback: Option<TargetInfo> = None;
        for t in targets {
            if t.target_type != "page" || is_probe_target(&t) {
                continue;
            }
            if !t.url.is_empty() && t.url != "about:blank" {
                return Ok(t);
            }
            if fallback.is_none() {
                fallback = Some(t);
            }
        }
        fallback.ok_or(CdpError::NoPage)
    }

    /// `Target.getTargets`。
    pub async fn get_targets(&self) -> Result<Vec<TargetInfo>, CdpError> {
        let r = self.send(None, "Target.getTargets", Value::Null).await?;
        Ok(
            serde_json::from_value(r.get("targetInfos").cloned().unwrap_or(Value::Null))
                .unwrap_or_default(),
        )
    }

    /// 对应 Go `NewPage`：开一个新 tab 并返回 targetID（url 为空时开 about:blank）。
    pub async fn new_page(&self, url: &str) -> Result<String, CdpError> {
        let url = if url.is_empty() { "about:blank" } else { url };
        self.create_target(url).await
    }

    /// `Target.createTarget`。
    pub async fn create_target(&self, url: &str) -> Result<String, CdpError> {
        let r = self
            .send(None, "Target.createTarget", json!({ "url": url }))
            .await?;
        Ok(r.get("targetId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    /// `Target.closeTarget`，返回内核给的 success（缺省为 true）。
    pub async fn close_target(&self, target_id: &str) -> Result<bool, CdpError> {
        let r = self
            .send(None, "Target.closeTarget", json!({ "targetId": target_id }))
            .await?;
        Ok(r.get("success").and_then(Value::as_bool).unwrap_or(true))
    }

    // ---- 常用封装 ----

    /// 浏览器级 / 会话级 `Target.setAutoAttach`（autoAttach + waitForDebuggerOnStart + flatten 全为 true）。
    pub async fn set_auto_attach(&self, session_id: Option<&str>) -> Result<Value, CdpError> {
        self.send(
            session_id,
            "Target.setAutoAttach",
            json!({
                "autoAttach": true,
                "waitForDebuggerOnStart": true,
                "flatten": true,
            }),
        )
        .await
    }

    /// 对应 Go `Eval`：在指定 session 上执行表达式，返回 result.value。
    /// 参数与 Go 一致：returnByValue / awaitPromise / userGesture 全为 true。
    pub async fn eval(&self, session_id: &str, expr: &str) -> Result<Value, CdpError> {
        self.eval_with_timeout(session_id, expr, self.shared.send_timeout)
            .await
    }

    /// 同 [`Client::eval`]，自定义等回包上限。
    pub async fn eval_with_timeout(
        &self,
        session_id: &str,
        expr: &str,
        timeout: Duration,
    ) -> Result<Value, CdpError> {
        let r = self
            .send_with_timeout(
                Some(session_id),
                "Runtime.evaluate",
                json!({
                    "expression": expr,
                    "returnByValue": true,
                    "awaitPromise": true,
                    "userGesture": true,
                }),
                timeout,
            )
            .await?;
        if let Some(exc) = r.get("exceptionDetails").filter(|v| !v.is_null()) {
            let mut d = exc
                .pointer("/exception/description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if d.is_empty() {
                d = exc
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
            }
            return Err(CdpError::JsException(d));
        }
        Ok(r.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }

    /// `Page.addScriptToEvaluateOnNewDocument`，返回 identifier。
    pub async fn add_script_on_new_document(
        &self,
        session_id: &str,
        source: &str,
    ) -> Result<String, CdpError> {
        let r = self
            .send(
                Some(session_id),
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": source }),
            )
            .await?;
        Ok(r.get("identifier")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    /// `Page.getNavigationHistory`。
    pub async fn navigation_history(
        &self,
        session_id: &str,
    ) -> Result<NavigationHistory, CdpError> {
        let r = self
            .send_with_timeout(
                Some(session_id),
                "Page.getNavigationHistory",
                Value::Null,
                self.shared.send_timeout,
            )
            .await?;
        Ok(serde_json::from_value(r).unwrap_or_default())
    }

    /// `Page.navigate`（只发命令，返回内核的 result）。
    pub async fn navigate(&self, session_id: &str, url: &str) -> Result<Value, CdpError> {
        self.send(Some(session_id), "Page.navigate", json!({ "url": url }))
            .await
    }

    /// 注册一个"等该 session 上**下一次** Page.loadEventFired"的 waiter（与 onEvent 完全解耦）。
    ///
    /// 与 Go 的差别：Go 在 navigate 回包之后才注册（真内核回包先到、load 后到，所以能工作；
    /// 假服务端必须延迟发事件才不漏）。这里在 navigate **之前**注册，不依赖那个时序。
    #[must_use]
    pub fn register_load_waiter(&self, session_id: &str) -> LoadWaiter {
        let id = self.shared.waiter_seq.next();
        let (tx, rx) = oneshot::channel();
        lock(&self.shared.load_waiters)
            .entry(session_id.to_string())
            .or_default()
            .push((id, tx));
        LoadWaiter {
            sid: session_id.to_string(),
            id,
            rx,
            shared: Arc::downgrade(&self.shared),
        }
    }

    /// 对应 Go `waitLoadOnce`：等到该 session 上下一次 load 事件，或超时 / 断连。
    /// 返回 false 表示没等到（超时 / 连接断 / 页面根本没触发 load —— about:blank 常见）。
    pub async fn wait_load_once(&self, session_id: &str, timeout: Duration) -> bool {
        let waiter = self.register_load_waiter(session_id);
        waiter.wait(timeout).await
    }

    /// `Page.navigate` + 等 loadEventFired（Go 兜底里的 `Call(navigate)` → `waitLoadOnce`）。
    /// 返回是否在 timeout 内等到 load。
    pub async fn navigate_and_wait_load(
        &self,
        session_id: &str,
        url: &str,
        timeout: Duration,
    ) -> Result<bool, CdpError> {
        let waiter = self.register_load_waiter(session_id);
        self.navigate(session_id, url).await?;
        Ok(waiter.wait(timeout).await)
    }

    // ---- 兜底名额 ----

    /// 对应 Go `claimFallback`："每个 target 最多兜底一次"的闸门。
    /// 返回 false 表示这个 target 之前已经兜底过（或正在兜底），调用方必须直接放弃。
    pub fn claim_fallback(&self, target_id: &str) -> bool {
        if target_id.is_empty() {
            return false;
        }
        lock(&self.shared.fb_done).insert(target_id.to_string())
    }

    /// 对应 Go `releaseFallback`：兜底什么都没做时撤回名额，让后续真需要的时候还能用一次。
    pub fn release_fallback(&self, target_id: &str) {
        if target_id.is_empty() {
            return;
        }
        lock(&self.shared.fb_done).remove(target_id);
    }

    /// 已兜底的 target 数（测试与诊断用）。
    #[must_use]
    pub fn fallback_count(&self) -> usize {
        lock(&self.shared.fb_done).len()
    }

    /// 连接实例的身份（注入处理器注册表用）。
    #[must_use]
    pub(crate) fn shared_id(&self) -> usize {
        self.shared.instance_id as usize
    }

    /// 弱句柄（不增加 `Arc<Shared>` 强引用计数）。
    pub(crate) fn downgrade(&self) -> WeakClient {
        WeakClient {
            shared: Arc::downgrade(&self.shared),
            reader: Arc::downgrade(&self.reader),
        }
    }

    /// 连接实例编号（测试用：配合 `inject::attach_handler_registered_id`）。
    #[doc(hidden)]
    #[must_use]
    pub fn instance_id(&self) -> usize {
        self.shared.instance_id as usize
    }

    /// 测试用：拿到连接关闭信号的订阅端，用于直接测 [`LoadWaiter::wait`]。
    #[doc(hidden)]
    #[must_use]
    pub fn closed_receiver(&self) -> watch::Receiver<bool> {
        self.shared.closed_tx.subscribe()
    }

    /// 测试用：当前挂着的 load waiter 数（超时 / 被丢弃后必须归零，不能按 session 增长）。
    #[doc(hidden)]
    #[must_use]
    pub fn load_waiter_count(&self) -> usize {
        lock(&self.shared.load_waiters).values().map(Vec::len).sum()
    }
}

/// Go：`isProbeTarget` — 探针页的 HTML 写死 `<title>whorl-probe</title>`，按标题判。
fn is_probe_target(t: &TargetInfo) -> bool {
    t.title == PROBE_TARGET_TITLE
}

async fn read_loop(
    shared: Weak<Shared>,
    mut stream: SplitStream<Ws>,
    mut closed_rx: watch::Receiver<bool>,
) {
    loop {
        let msg = tokio::select! {
            m = stream.next() => m,
            _ = closed_rx.changed() => break,
        };
        let Some(msg) = msg else { break };
        let Some(s) = shared.upgrade() else { break };
        match msg {
            Ok(Message::Text(t)) => handle_text(&s, t.as_str()),
            Ok(Message::Binary(b)) => {
                if let Ok(text) = String::from_utf8(b.to_vec()) {
                    handle_text(&s, &text);
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(e) => {
                tracing::debug!(error = %e, "CDP 读循环退出");
                break;
            }
        }
    }
    if let Some(s) = shared.upgrade() {
        // 读循环退出 = 连接已断：给所有在等回包的调用方一个明确结果，再关 closed 信号。
        let drained: Vec<_> = lock(&s.pending).drain().map(|(_, tx)| tx).collect();
        for tx in drained {
            let _ = tx.send(Err(CdpError::ConnClosed));
        }
        s.closed_tx.send_replace(true);
    }
}

fn handle_text(shared: &Shared, text: &str) {
    let Ok(mut v) = serde_json::from_str::<Value>(text) else {
        tracing::debug!(text, "CDP 帧不是合法 JSON");
        return;
    };
    route_value(shared, &mut v);
}

/// 按帧内容路由：有非零 id → 回 pending；有 method → 事件（loadEventFired 先唤醒 waiter）。
fn route_value(shared: &Shared, v: &mut Value) {
    let id = v.get("id").and_then(Value::as_u64).filter(|i| *i != 0);
    if let Some(id) = id {
        let tx = lock(&shared.pending).remove(&id);
        if let Some(tx) = tx {
            let res = match v.get("error").filter(|e| !e.is_null()) {
                Some(err) => Err(CdpError::Protocol {
                    code: err.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                }),
                None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = tx.send(res);
        }
        return;
    }
    let Some(method) = v.get("method").and_then(Value::as_str) else {
        return;
    };
    let method = method.to_string();
    let session_id = v
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let params = v.get("params").cloned().unwrap_or(Value::Null);
    if method == "Page.loadEventFired" {
        notify_load(shared, &session_id);
    }
    let ev = CdpEvent {
        method: method.clone(),
        session_id: session_id.clone(),
        params: params.clone(),
    };
    let _ = shared.events_tx.send(ev);
    if method == "Target.receivedMessageFromTarget" {
        // 非 flatten 模式：内层消息是一条 JSON 字符串，sessionId 在外层 params 里。
        let inner_sid = params
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(message) = params.get("message").and_then(Value::as_str)
            && let Ok(mut inner) = serde_json::from_str::<Value>(message)
        {
            if inner.get("sessionId").is_none() {
                inner["sessionId"] = json!(inner_sid);
            }
            route_value(shared, &mut inner);
        }
    }
}

/// 唤醒等在该 session 上的 waiter（每个只唤醒一次、非阻塞）。
fn notify_load(shared: &Shared, sid: &str) {
    let list = lock(&shared.load_waiters).remove(sid).unwrap_or_default();
    for (_, tx) in list {
        let _ = tx.send(());
    }
}
