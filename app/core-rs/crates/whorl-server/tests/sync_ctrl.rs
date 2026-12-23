//! 多窗口同步控制器（`/sync/status`、`/sync/start`、`/sync/stop`）集成测试。
//!
//! 覆盖：初始状态、参数校验、零 CDP 守卫（409 `cdp_unavailable`，不拨端口 0）、
//! `POST /sync/stop` 幂等，以及基于本地 mock CDP（HTTP `/json/version` + 手写最小
//! WebSocket 服务端）的真实事件转发链路：主窗口 `Runtime.bindingCalled` → 从窗口
//! `Input.dispatchMouseEvent` 坐标缩放。

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use common::{Resp, new_test_server, send};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use whorl_server::runtime::{
    AdoptOk, BoxFuture, OpenRequest, PlanRequest, PlanView, RuntimeError, RuntimeOwnership,
    SessionView, WindowRuntime,
};
use whorl_server::{App, Config, build_router};
use whorl_store::Store;

fn view(id: &str, port: u16) -> SessionView {
    SessionView {
        window_id: id.to_string(),
        pid: std::process::id(),
        port,
        version: "150.0.7871.186".to_string(),
        browser: "Chrome/150".to_string(),
        user_data_dir: format!("/h/profiles/{id}"),
        log_path: format!("/h/logs/{id}.log"),
        args: vec!["--headless=new".to_string()],
        started_at: whorl_model::now_millis() - 5_000,
        headless: true,
        injection_mode: "extension".to_string(),
    }
}

/// 只提供内存会话的替身（指向测试绑定的 mock CDP 端口）。
struct FakeRuntime {
    sessions: Mutex<Vec<SessionView>>,
}

impl FakeRuntime {
    fn with(sessions: Vec<SessionView>) -> Self {
        Self {
            sessions: Mutex::new(sessions),
        }
    }
}

impl WindowRuntime for FakeRuntime {
    fn name(&self) -> &'static str {
        "sync-fake"
    }
    fn session(&self, id: &str) -> Option<SessionView> {
        self.sessions
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.window_id == id)
            .cloned()
    }
    fn list(&self) -> Vec<SessionView> {
        self.sessions.lock().unwrap().clone()
    }
    fn open<'a>(&'a self, _req: OpenRequest) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("sync-fake: 不 open".into())) })
    }
    fn adopt_or_open<'a>(
        &'a self,
        _req: whorl_server::runtime::AdoptRequest,
    ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("sync-fake: 不 adopt".into())) })
    }
    fn close<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            Err(RuntimeError::WindowNotRunning(format!(
                "窗口 {id} 未在运行"
            )))
        })
    }
    fn close_owned<'a>(
        &'a self,
        id: &'a str,
        _own: RuntimeOwnership,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            Err(RuntimeError::WindowNotRunning(format!(
                "窗口 {id} 未在运行"
            )))
        })
    }
    fn verify_session<'a>(
        &'a self,
        _id: &'a str,
    ) -> BoxFuture<'a, Result<whorl_launcher::Actual, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("sync-fake: 不 verify".into())) })
    }
    fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
        Err(RuntimeError::Failed("sync-fake: 不规划".into()))
    }
}

fn server_with_runtime(
    runtime: Arc<dyn WindowRuntime>,
) -> (Arc<App>, Router, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store");
    let key = store.ensure_api_key().expect("api key");
    let mut cfg = Config::new(store, key.clone());
    cfg.allow_role_header = true;
    cfg.kernel_path = String::new();
    cfg.runtime = Some(runtime);
    let app = Arc::new(App::new(cfg));
    let router = build_router(app.clone());
    (app, router, key, dir)
}

async fn create_window(router: &Router, key: &str, name: &str) -> String {
    let r = send(
        router,
        axum::http::Method::POST,
        "/windows",
        Some(key),
        &[],
        Some(json!({"name": name, "osType": "windows", "count": 1})),
    )
    .await;
    assert_eq!(r.code(), 201, "建窗口: {}", r.raw);
    r.json["id"].as_str().expect("id").to_string()
}

async fn post_json(router: &Router, key: &str, path: &str, body: Value) -> Resp {
    send(
        router,
        axum::http::Method::POST,
        path,
        Some(key),
        &[],
        Some(body),
    )
    .await
}

async fn get_status(router: &Router, key: &str) -> Value {
    let r = send(
        router,
        axum::http::Method::GET,
        "/sync/status",
        Some(key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    r.json
}

#[tokio::test]
async fn status_initial_is_idle() {
    let s = new_test_server();
    let st = get_status(&s.router, &s.key).await;
    assert_eq!(st["running"], false);
    assert_eq!(st["masterId"], json!(null));
    assert_eq!(st["slaveIds"], json!([]));
    assert_eq!(st["forwarded"], json!({"click": 0, "wheel": 0, "key": 0}));
    assert_eq!(st["connectedSlaves"], 0);
    assert_eq!(st["lastError"], "");
    assert_eq!(st["startedAt"], json!(null));
    assert_eq!(st["opts"]["scale"], true);
    assert_eq!(st["opts"]["forwardClick"], true);
    assert_eq!(st["opts"]["forwardWheel"], true);
    assert_eq!(st["opts"]["forwardKey"], true);
}

#[tokio::test]
async fn stop_is_idempotent() {
    let s = new_test_server();
    for _ in 0..2 {
        let r = post_json(&s.router, &s.key, "/sync/stop", json!({})).await;
        assert_eq!(r.code(), 200, "{}", r.raw);
        assert_eq!(r.json["running"], false);
        assert_eq!(r.json["masterId"], json!(null));
        assert_eq!(r.json["slaveIds"], json!([]));
    }
}

#[tokio::test]
async fn start_validation_errors() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (_app, router, key, _dir) = server_with_runtime(fake);
    let mid = create_window(&router, &key, "m").await;
    let sid = create_window(&router, &key, "s").await;

    // 缺 masterId
    let r = post_json(&router, &key, "/sync/start", json!({"slaveIds": [sid]})).await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");
    assert!(r.err_msg().contains("masterId"), "{}", r.err_msg());

    // 无 slaveIds
    let r = post_json(&router, &key, "/sync/start", json!({"masterId": mid})).await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");

    // slaveIds 只有主窗口自己 → 过滤后为空
    let r = post_json(
        &router,
        &key,
        "/sync/start",
        json!({"masterId": mid, "slaveIds": [mid]}),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");

    // 窗口不存在
    let r = post_json(
        &router,
        &key,
        "/sync/start",
        json!({"masterId": "ghost", "slaveIds": [sid]}),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");
    assert!(r.err_msg().contains("ghost"), "{}", r.err_msg());

    let r = post_json(
        &router,
        &key,
        "/sync/start",
        json!({"masterId": mid, "slaveIds": ["ghost"]}),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");
    assert!(r.err_msg().contains("ghost"), "{}", r.err_msg());

    // 未运行
    let r = post_json(
        &router,
        &key,
        "/sync/start",
        json!({"masterId": mid, "slaveIds": [sid]}),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "window_not_running");

    // viewer 无 settings.write 权限
    let r = send(
        &router,
        axum::http::Method::POST,
        "/sync/start",
        Some(&key),
        &[("X-Role", "viewer")],
        Some(json!({"masterId": mid, "slaveIds": [sid]})),
    )
    .await;
    assert_eq!(r.code(), 403, "{}", r.raw);
    assert_eq!(r.err_code(), "forbidden");
}

#[tokio::test]
async fn zero_cdp_is_409_without_dialing_port_zero() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (_app, router, key, _dir) = server_with_runtime(fake.clone());
    let mid = create_window(&router, &key, "m").await;
    let sid = create_window(&router, &key, "s").await;
    fake.sessions.lock().unwrap().push(view(&mid, 0));
    fake.sessions.lock().unwrap().push(view(&sid, 0));

    // 主窗口零 CDP
    let r = post_json(
        &router,
        &key,
        "/sync/start",
        json!({"masterId": mid, "slaveIds": [sid]}),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "cdp_unavailable");
    let msg = r.err_msg();
    assert!(msg.contains("多窗口同步"), "{msg}");
    assert!(msg.contains("--debug-cdp"), "{msg}");
    assert!(!msg.contains("127.0.0.1:0"), "{msg}");

    // 主窗口非零 CDP、从窗口零 CDP：同样 409，不拨任何端口
    fake.sessions.lock().unwrap()[0].port = 65533;
    let r = post_json(
        &router,
        &key,
        "/sync/start",
        json!({"masterId": mid, "slaveIds": [sid]}),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "cdp_unavailable");
    assert!(r.err_msg().contains("多窗口同步"), "{}", r.err_msg());
    // 失败后状态保持未启动
    let st = get_status(&router, &key).await;
    assert_eq!(st["running"], false);
    assert_eq!(st["lastError"], "");
}

// ---- 本地 mock CDP（HTTP /json/version + 手写最小 WebSocket） ----

/// SHA-1（RFC 3174），仅用于 WebSocket 握手。
fn sha1(input: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut data = input.to_vec();
    let bit_len = (data.len() as u64) * 8;
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in data.chunks(64) {
        let mut w = [0u32; 80];
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            *slot = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[derive(Clone)]
struct MockCdp {
    port: u16,
    calls: Arc<Mutex<Vec<Value>>>,
    writers: Arc<Mutex<Vec<mpsc::UnboundedSender<String>>>>,
}

impl MockCdp {
    async fn start(geom_w: i64, geom_h: i64) -> MockCdp {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let writers: Arc<Mutex<Vec<mpsc::UnboundedSender<String>>>> =
            Arc::new(Mutex::new(Vec::new()));
        let calls2 = Arc::clone(&calls);
        let writers2 = Arc::clone(&writers);
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let calls = Arc::clone(&calls2);
                let writers = Arc::clone(&writers2);
                tokio::spawn(async move {
                    handle_conn(stream, port, geom_w, geom_h, calls, writers).await;
                });
            }
        });
        MockCdp {
            port,
            calls,
            writers,
        }
    }

    fn methods(&self, method: &str) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c["method"] == method)
            .cloned()
            .collect()
    }

    async fn wait_calls(&self, method: &str, n: usize, timeout: Duration) -> Vec<Value> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let got = self.methods(method);
            if got.len() >= n || tokio::time::Instant::now() >= deadline {
                return got;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn push_event(&self, frame: &Value) {
        let text = frame.to_string();
        let writers = self.writers.lock().unwrap().clone();
        for tx in writers {
            let _ = tx.send(text.clone());
        }
    }
}

async fn handle_conn(
    mut stream: TcpStream,
    port: u16,
    geom_w: i64,
    geom_h: i64,
    calls: Arc<Mutex<Vec<Value>>>,
    writers: Arc<Mutex<Vec<mpsc::UnboundedSender<String>>>>,
) {
    let mut head = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        let Ok(n) = stream.read(&mut buf).await else {
            return;
        };
        if n == 0 {
            return;
        }
        head.extend_from_slice(&buf[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() > 16384 {
            break;
        }
    }
    let text_head = String::from_utf8_lossy(&head).to_string();
    if !text_head
        .to_ascii_lowercase()
        .contains("upgrade: websocket")
    {
        let path = text_head
            .lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .nth(1)
            .unwrap_or("/");
        let body = if path.starts_with("/json/version") {
            format!(
                r#"{{"Browser":"Chrome/150","Protocol-Version":"1.3","User-Agent":"ua","webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/browser/fake"}}"#
            )
        } else {
            "{}".to_string()
        };
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }
    let key = text_head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("sec-websocket-key") {
                Some(v.trim().to_string())
            } else {
                None
            }
        })
        .unwrap_or_default();
    let accept = b64(&sha1(
        format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    ));
    let handshake = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(handshake.as_bytes()).await.is_err() {
        return;
    }
    // `head` 里可能已经含有了第一帧的字节（客户端通常握手后立刻发命令）。
    let leftover = match head.windows(4).position(|w| w == b"\r\n\r\n") {
        Some(i) => head[i + 4..].to_vec(),
        None => Vec::new(),
    };

    let (mut rd, mut wr) = stream.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let reply_tx = tx.clone();
    writers.lock().unwrap().push(tx);
    let send_task = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if write_text_frame(&mut wr, &text).await.is_err() {
                break;
            }
        }
    });

    let mut pending = leftover;
    loop {
        let payload = match read_text_frame(&mut rd, &mut pending).await {
            Ok(Some(p)) => p,
            Ok(None) => continue,
            Err(()) => break,
        };
        let Ok(v) = serde_json::from_str::<Value>(&payload) else {
            continue;
        };
        calls.lock().unwrap().push(v.clone());
        let Some(id) = v.get("id").cloned() else {
            continue;
        };
        let method = v.get("method").and_then(Value::as_str).unwrap_or("");
        let expr = v
            .pointer("/params/expression")
            .and_then(Value::as_str)
            .unwrap_or("");
        let result = match method {
            "Target.getTargets" => json!({
                "targetInfos": [{"targetId": "T1", "type": "page", "title": "p", "url": "https://example.com"}]
            }),
            "Target.attachToTarget" => json!({"sessionId": "S1"}),
            "Runtime.evaluate" if expr.contains("clientWidth") => {
                json!({"result": {"type": "object", "value": {"w": geom_w, "h": geom_h}}})
            }
            "Runtime.evaluate" => json!({"result": {"type": "string", "value": "installed"}}),
            "Page.addScriptToEvaluateOnNewDocument" => json!({"identifier": "1"}),
            _ => json!({}),
        };
        let reply = json!({"id": id, "result": result}).to_string();
        let _ = reply_tx.send(reply);
    }
    send_task.abort();
}

async fn read_exact_into(
    rd: &mut tokio::net::tcp::OwnedReadHalf,
    pending: &mut Vec<u8>,
    want: usize,
) -> Result<Vec<u8>, ()> {
    while pending.len() < want {
        let mut buf = [0u8; 4096];
        let Ok(n) = rd.read(&mut buf).await else {
            return Err(());
        };
        if n == 0 {
            return Err(());
        }
        pending.extend_from_slice(&buf[..n]);
    }
    let out: Vec<u8> = pending.drain(..want).collect();
    Ok(out)
}

/// 读一帧：文本帧返回 Ok(Some(text))，ping/close/其它返回 Ok(None)，EOF / 错误返回 Err。
async fn read_text_frame(
    rd: &mut tokio::net::tcp::OwnedReadHalf,
    pending: &mut Vec<u8>,
) -> Result<Option<String>, ()> {
    let b = read_exact_into(rd, pending, 2).await?;
    let opcode = b[0] & 0x0f;
    let masked = (b[1] & 0x80) != 0;
    let mut len = u64::from(b[1] & 0x7f);
    if len == 126 {
        let ext = read_exact_into(rd, pending, 2).await?;
        len = u64::from(u16::from_be_bytes([ext[0], ext[1]]));
    } else if len == 127 {
        let ext = read_exact_into(rd, pending, 8).await?;
        let mut arr = [0u8; 8];
        arr.copy_from_slice(&ext);
        len = u64::from_be_bytes(arr);
    }
    let mask = if masked {
        Some(read_exact_into(rd, pending, 4).await?)
    } else {
        None
    };
    let data = read_exact_into(rd, pending, len as usize).await?;
    let payload: Vec<u8> = match mask {
        Some(m) => data.iter().enumerate().map(|(i, v)| v ^ m[i % 4]).collect(),
        None => data,
    };
    match opcode {
        0x1 => Ok(Some(String::from_utf8_lossy(&payload).into_owned())),
        0x8 => Err(()),
        0x9 => Ok(None),
        _ => Ok(None),
    }
}

async fn write_text_frame(
    wr: &mut tokio::net::tcp::OwnedWriteHalf,
    text: &str,
) -> std::io::Result<()> {
    let data = text.as_bytes();
    let mut frame = Vec::with_capacity(data.len() + 10);
    frame.push(0x81);
    if data.len() < 126 {
        frame.push(data.len() as u8);
    } else if data.len() <= 0xffff {
        frame.push(126);
        frame.extend_from_slice(&(data.len() as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(data.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(data);
    wr.write_all(&frame).await
}

#[tokio::test]
async fn start_forwards_binding_events_to_slaves_and_stop_cleans_up() {
    let master_cdp = MockCdp::start(1000, 500).await;
    let slave_cdp = MockCdp::start(500, 250).await;
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (app, router, key, _dir) = server_with_runtime(fake.clone());
    let mid = create_window(&router, &key, "master").await;
    let sid = create_window(&router, &key, "slave").await;
    fake.sessions
        .lock()
        .unwrap()
        .extend([view(&mid, master_cdp.port), view(&sid, slave_cdp.port)]);

    let r = post_json(
        &router,
        &key,
        "/sync/start",
        json!({"masterId": mid, "slaveIds": [sid]}),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["running"], true, "{}", r.raw);
    assert_eq!(r.json["masterId"], mid);
    assert_eq!(r.json["slaveIds"], json!([sid]));
    assert_eq!(r.json["connectedSlaves"], 1);
    assert!(r.json["startedAt"].is_i64(), "{}", r.raw);

    // 主窗口收到 Runtime.enable / addBinding / evaluate / addScriptToEvaluateOnNewDocument。
    let _ = master_cdp
        .wait_calls("Runtime.evaluate", 2, Duration::from_secs(2))
        .await;
    assert!(!master_cdp.methods("Runtime.enable").is_empty());
    let bind = master_cdp.methods("Runtime.addBinding");
    assert_eq!(
        bind[0].pointer("/params/name"),
        Some(&json!("__whorlSyncEmit"))
    );
    assert!(
        !master_cdp
            .methods("Page.addScriptToEvaluateOnNewDocument")
            .is_empty()
    );

    // 注入 click（主 1000x500 → 从 500x250，坐标减半）。
    let payload = json!({"type": "click", "x": 400, "y": 200, "button": 0, "detail": 1});
    let event = json!({
        "method": "Runtime.bindingCalled",
        "sessionId": "S1",
        "params": {"name": "__whorlSyncEmit", "payload": payload.to_string()}
    });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        master_cdp.push_event(&event);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let st = get_status(&router, &key).await;
        if st["forwarded"]["click"].as_u64().unwrap_or(0) >= 1 {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("click 未转发: {st}");
        }
    }
    let mouse = slave_cdp.methods("Input.dispatchMouseEvent");
    let pressed = mouse
        .iter()
        .find(|c| c.pointer("/params/type") == Some(&json!("mousePressed")))
        .unwrap_or_else(|| panic!("没有 mousePressed: {mouse:?}"));
    assert_eq!(pressed.pointer("/params/x"), Some(&json!(200)));
    assert_eq!(pressed.pointer("/params/y"), Some(&json!(100)));
    let st = get_status(&router, &key).await;
    assert_eq!(st["forwarded"]["click"], 1);
    assert_eq!(st["lastError"], "");
    // store 的 sync.running 与 GET /sync 保持一致。
    assert!(app.store.sync_state().running);
    let sync_get = send(
        &router,
        axum::http::Method::GET,
        "/sync",
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(sync_get.json["running"], true, "{}", sync_get.raw);

    // stop：幂等结束并回写 running=false。
    let r = post_json(&router, &key, "/sync/stop", json!({})).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["running"], false);
    assert_eq!(r.json["slaveIds"], json!([]));
    assert!(!app.store.sync_state().running);
    // 主窗口收到清理 evaluate（Recorder 回调置空）。
    let evals = master_cdp.methods("Runtime.evaluate");
    assert!(
        evals.iter().any(|c| c
            .pointer("/params/expression")
            .and_then(Value::as_str)
            .is_some_and(|e| e.contains("__whorlSyncEmit = null"))),
        "未执行清理表达式: {evals:?}"
    );
    let st = get_status(&router, &key).await;
    assert_eq!(st["running"], false);
    assert_eq!(st["connectedSlaves"], 0);
}
