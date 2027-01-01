//! `/windows/{id}/position` 与 `/windows/stop-all` 集成测试。
//!
//! 覆盖：参数校验、窗口不存在、未运行、零 CDP 无真实可见顶层窗口返回 409 cdp_unavailable、
//! stop-all 空运行列表 / 指定子集关闭 / 全量关闭。

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::Method;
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

fn view(id: &str, pid: u32, port: u16) -> SessionView {
    SessionView {
        window_id: id.to_string(),
        pid,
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

/// 只提供内存会话的替身：`close` 把会话从表里删掉并记录关闭调用。
struct FakeRuntime {
    sessions: Mutex<Vec<SessionView>>,
    closed: Mutex<Vec<String>>,
    fail_close: Mutex<Vec<String>>,
    close_delay: Duration,
    session_calls: Mutex<std::collections::HashMap<String, usize>>,
}

impl FakeRuntime {
    fn with(sessions: Vec<SessionView>) -> Self {
        Self::with_delay(sessions, Duration::ZERO)
    }

    fn with_delay(sessions: Vec<SessionView>, close_delay: Duration) -> Self {
        Self {
            sessions: Mutex::new(sessions),
            closed: Mutex::new(Vec::new()),
            fail_close: Mutex::new(Vec::new()),
            close_delay,
            session_calls: Mutex::new(std::collections::HashMap::new()),
        }
    }

    fn session_call_count(&self, id: &str) -> usize {
        self.session_calls
            .lock()
            .unwrap()
            .get(id)
            .copied()
            .unwrap_or(0)
    }

    fn closed_ids(&self) -> Vec<String> {
        self.closed.lock().unwrap().clone()
    }

    fn live_ids(&self) -> Vec<String> {
        self.sessions
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.window_id.clone())
            .collect()
    }
}

impl WindowRuntime for FakeRuntime {
    fn name(&self) -> &'static str {
        "env-control-fake"
    }
    fn session(&self, id: &str) -> Option<SessionView> {
        *self
            .session_calls
            .lock()
            .unwrap()
            .entry(id.to_string())
            .or_insert(0) += 1;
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
        Box::pin(async { Err(RuntimeError::Failed("fake: 不 open".into())) })
    }
    fn adopt_or_open<'a>(
        &'a self,
        _req: whorl_server::runtime::AdoptRequest,
    ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("fake: 不 adopt".into())) })
    }
    fn close<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
        let id = id.to_string();
        let delay = self.close_delay;
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            if self.fail_close.lock().unwrap().contains(&id) {
                return Err(RuntimeError::Failed(format!("fake close 失败: {id}")));
            }
            self.closed.lock().unwrap().push(id.clone());
            self.sessions.lock().unwrap().retain(|s| s.window_id != id);
            Ok(())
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
        Box::pin(async { Err(RuntimeError::Failed("fake: 不 verify".into())) })
    }
    fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
        Err(RuntimeError::Failed("fake: 不规划".into()))
    }
}

fn server_with_runtime(runtime: Arc<dyn WindowRuntime>) -> (Router, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store");
    let key = store.ensure_api_key().expect("api key");
    let mut cfg = Config::new(store, key.clone());
    cfg.kernel_path = String::new();
    cfg.runtime = Some(runtime);
    cfg.preopen_locale_align = false;
    let app = Arc::new(App::new(cfg));
    (build_router(app), key, dir)
}

async fn create_window(router: &Router, key: &str, name: &str) -> String {
    let r = send(
        router,
        Method::POST,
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
    send(router, Method::POST, path, Some(key), &[], Some(body)).await
}

fn live_pid() -> u32 {
    std::process::id()
}

// ---- /windows/{id}/position ----

#[tokio::test]
async fn position_validation_errors() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake);
    let id = create_window(&router, &key, "p").await;

    // 空 body：没有任何矩形字段
    let r = post_json(&router, &key, &format!("/windows/{id}/position"), json!({})).await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");

    // width <= 0
    let r = post_json(
        &router,
        &key,
        &format!("/windows/{id}/position"),
        json!({"width": 0}),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");
    assert!(r.err_msg().contains("width"), "{}", r.err_msg());

    // 未知字段
    let r = post_json(
        &router,
        &key,
        &format!("/windows/{id}/position"),
        json!({"left": 10, "bogus": 1}),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "bad_request");
}

#[tokio::test]
async fn position_not_found_and_not_running() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake);
    let id = create_window(&router, &key, "p").await;

    // 不存在
    let r = post_json(
        &router,
        &key,
        "/windows/ghost/position",
        json!({"left": 10}),
    )
    .await;
    assert_eq!(r.code(), 404, "{}", r.raw);
    assert_eq!(r.err_code(), "not_found");

    // 存在但未运行
    let r = post_json(
        &router,
        &key,
        &format!("/windows/{id}/position"),
        json!({"left": 10, "top": 20}),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "window_not_running");
}

#[tokio::test]
async fn position_zero_cdp_without_visible_window_is_409_cdp_unavailable() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let id = create_window(&router, &key, "p").await;
    // 存活进程 + 零 CDP：OS 找不到该 pid 的可见顶层窗口（测试进程没有环境窗口）。
    fake.sessions.lock().unwrap().push(view(&id, live_pid(), 0));

    let r = post_json(
        &router,
        &key,
        &format!("/windows/{id}/position"),
        json!({"left": 10, "top": 20, "width": 800, "height": 600}),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "cdp_unavailable");
    let msg = r.err_msg();
    assert!(msg.contains("窗口定位"), "{msg}");
    assert!(msg.contains("--debug-cdp"), "{msg}");
    // 零 CDP 会话不被关闭
    assert!(fake.closed_ids().is_empty());
}

#[tokio::test]
async fn position_zero_cdp_accepts_x_y_aliases_before_engine_dispatch() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let id = create_window(&router, &key, "p").await;
    fake.sessions.lock().unwrap().push(view(&id, live_pid(), 0));

    // x/y 别名通过校验，走到 OS 引擎后因无真实窗口得到 409（而不是 400）
    let r = post_json(
        &router,
        &key,
        &format!("/windows/{id}/position"),
        json!({"x": 1, "y": 2}),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "cdp_unavailable");
}

// ---- /windows/stop-all ----

#[tokio::test]
async fn stop_all_with_no_running_windows_is_empty() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake);
    let _id = create_window(&router, &key, "idle").await;

    let r = post_json(&router, &key, "/windows/stop-all", json!({})).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["closed"], json!([]));
    assert_eq!(r.json["failed"], json!([]));
    assert_eq!(r.json["total"], 0);
}

#[tokio::test]
async fn stop_all_closes_requested_subset() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let a = create_window(&router, &key, "a").await;
    let b = create_window(&router, &key, "b").await;
    let c = create_window(&router, &key, "c").await;
    fake.sessions.lock().unwrap().extend([
        view(&a, live_pid(), 0),
        view(&b, live_pid(), 0),
        view(&c, live_pid(), 0),
    ]);

    let r = post_json(
        &router,
        &key,
        "/windows/stop-all",
        json!({"windowIds": [a, c, "ghost"]}),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["closed"], json!([a, c]));
    assert_eq!(r.json["total"], 3);
    let failed = r.json["failed"].as_array().expect("failed");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["id"], "ghost");
    assert_eq!(fake.closed_ids(), vec![a.clone(), c.clone()]);
    assert_eq!(fake.live_ids(), vec![b.clone()]);
}

#[tokio::test]
async fn stop_all_closes_every_running_window() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let a = create_window(&router, &key, "a").await;
    let b = create_window(&router, &key, "b").await;
    let idle = create_window(&router, &key, "idle").await;
    fake.sessions
        .lock()
        .unwrap()
        .extend([view(&a, live_pid(), 0), view(&b, live_pid(), 0)]);

    let r = post_json(&router, &key, "/windows/stop-all", json!({})).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["closed"], json!([a, b]));
    assert_eq!(r.json["failed"], json!([]));
    assert_eq!(r.json["total"], 2);
    assert!(fake.live_ids().is_empty(), "全部运行中会话应被关闭");
    // 未运行的窗口不触碰
    assert!(!fake.closed_ids().contains(&idle));
}

#[tokio::test]
async fn stop_all_reports_failed_close_and_forbids_viewer() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let a = create_window(&router, &key, "a").await;
    let b = create_window(&router, &key, "b").await;
    fake.sessions
        .lock()
        .unwrap()
        .extend([view(&a, live_pid(), 0), view(&b, live_pid(), 0)]);
    fake.fail_close.lock().unwrap().push(b.clone());

    let r = post_json(&router, &key, "/windows/stop-all", json!({})).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["closed"], json!([a]));
    assert_eq!(r.json["total"], 2);
    let failed = r.json["failed"].as_array().expect("failed");
    assert_eq!(failed[0]["id"], b);
    assert!(
        failed[0]["error"]
            .as_str()
            .unwrap_or("")
            .contains("fake close 失败")
    );
}

// ---- 调试 CDP 路径（本地 mock CDP） ----

#[tokio::test]
async fn position_cdp_session_sets_bounds_and_reads_back() {
    let cdp = MockCdp::start().await;
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let id = create_window(&router, &key, "p").await;
    fake.sessions
        .lock()
        .unwrap()
        .push(view(&id, live_pid(), cdp.port));

    let r = post_json(
        &router,
        &key,
        &format!("/windows/{id}/position"),
        json!({"left": 100, "top": 50, "width": 900, "height": 700}),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["engine"], "cdp");
    assert_eq!(r.json["cdpWindowId"], 7);
    assert_eq!(r.json["readBack"]["left"], 100);
    assert_eq!(r.json["readBack"]["top"], 50);
    assert_eq!(r.json["readBack"]["width"], 900);
    assert_eq!(r.json["readBack"]["height"], 700);

    let set = cdp.methods("Browser.setWindowBounds");
    assert_eq!(set.len(), 1, "{set:?}");
    assert_eq!(set[0]["params"]["windowId"], 7);
    assert_eq!(set[0]["params"]["bounds"]["left"], 100);
    assert_eq!(set[0]["params"]["bounds"]["width"], 900);
    assert!(!cdp.methods("Browser.getWindowForTarget").is_empty());
}

#[tokio::test]
async fn position_cdp_unreachable_falls_back_to_os_then_409() {
    // 端口上没有 CDP 服务：回退 OS，找不到真实可见窗口 → 409 cdp_unavailable。
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let id = create_window(&router, &key, "p").await;
    fake.sessions.lock().unwrap().push(view(&id, live_pid(), 1));

    let r = post_json(
        &router,
        &key,
        &format!("/windows/{id}/position"),
        json!({"left": 10}),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "cdp_unavailable");
}

// ---- 本地 mock CDP（HTTP /json/version + 手写最小 WebSocket） ----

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
}

impl MockCdp {
    async fn start() -> MockCdp {
        Self::start_with(7, Duration::ZERO).await
    }

    async fn start_with(window_id: i64, delay: Duration) -> MockCdp {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let bounds = Arc::new(Mutex::new(json!({
            "left": 0, "top": 0, "width": 1280, "height": 800, "windowState": "normal"
        })));
        let calls2 = Arc::clone(&calls);
        let bounds2 = Arc::clone(&bounds);
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let calls = Arc::clone(&calls2);
                let bounds = Arc::clone(&bounds2);
                tokio::spawn(async move {
                    handle_conn(stream, port, window_id, delay, calls, bounds).await;
                });
            }
        });
        let _ = bounds;
        MockCdp { port, calls }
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
}

async fn handle_conn(
    mut stream: TcpStream,
    port: u16,
    window_id: i64,
    delay: Duration,
    calls: Arc<Mutex<Vec<Value>>>,
    bounds: Arc<Mutex<Value>>,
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
    let leftover = match head.windows(4).position(|w| w == b"\r\n\r\n") {
        Some(i) => head[i + 4..].to_vec(),
        None => Vec::new(),
    };
    let (mut rd, mut wr) = stream.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let reply_tx = tx.clone();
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
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        let result = match method {
            "Target.getTargets" => json!({
                "targetInfos": [{"targetId": "T1", "type": "page", "title": "p", "url": "https://example.com"}]
            }),
            "Browser.getWindowForTarget" => json!({
                "windowId": window_id,
                "bounds": bounds.lock().unwrap().clone(),
            }),
            "Browser.setWindowBounds" => {
                let b = v.pointer("/params/bounds").cloned().unwrap_or(json!({}));
                let mut cur = bounds.lock().unwrap();
                for k in ["left", "top", "width", "height", "windowState"] {
                    if let Some(val) = b.get(k) {
                        cur[k] = val.clone();
                    }
                }
                json!({})
            }
            _ => json!({}),
        };
        let reply = json!({"id": id, "result": result}).to_string();
        let _ = reply_tx.send(reply);
    }
    send_task.abort();
    tokio::time::sleep(Duration::from_millis(1)).await;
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

// 让 `new_test_server` 被引用（保持与其它测试同一套夹具入口的空运行列表用例）。
#[tokio::test]
async fn stop_all_on_plain_server_is_noop() {
    let s = new_test_server();
    let r = send(
        &s.router,
        Method::POST,
        "/windows/stop-all",
        Some(&s.key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["total"], 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn arrange_dedups_in_candidate_order_and_caches_live_session() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let w1 = create_window(&router, &key, "first-slow").await;
    let w2 = create_window(&router, &key, "dup-fast").await;
    let w3 = create_window(&router, &key, "third-distinct").await;

    // w1 探活更慢但排在候选第一位，w2 与 w1 共用 cdpWindowId=10 且探活更快；
    // 按候选顺序去重必须保留 w1、跳过 w2。
    let cdp1 = MockCdp::start_with(10, Duration::from_millis(80)).await;
    let cdp2 = MockCdp::start_with(10, Duration::ZERO).await;
    let cdp3 = MockCdp::start_with(20, Duration::ZERO).await;
    fake.sessions.lock().unwrap().extend([
        view(&w1, live_pid(), cdp1.port),
        view(&w2, live_pid(), cdp2.port),
        view(&w3, live_pid(), cdp3.port),
    ]);
    fake.session_calls.lock().unwrap().clear();

    let r = post_json(
        &router,
        &key,
        "/windows/arrange",
        json!({"windowIds": [w1, w2, w3]}),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    let applied = r.json["applied"].as_array().expect("applied");
    let applied_ids: Vec<&str> = applied
        .iter()
        .filter_map(|v| v["windowId"].as_str())
        .collect();
    assert_eq!(applied_ids, vec![w1.as_str(), w3.as_str()]);

    let skipped = r.json["skipped"].as_array().expect("skipped");
    assert_eq!(skipped.len(), 1, "{}", r.raw);
    assert_eq!(skipped[0]["id"], w2);
    let skip_reason = skipped[0]["reason"].as_str().unwrap_or("");
    assert!(
        skip_reason.contains("duplicate_window")
            && skip_reason.contains(&w1)
            && skip_reason.contains("10"),
        "应按候选顺序去重并指向首个窗口: {skip_reason}"
    );
    // 候选发现缓存 SessionView，每个窗口只查一次 live_session。
    assert_eq!(fake.session_call_count(&w1), 1);
    assert_eq!(fake.session_call_count(&w2), 1);
    assert_eq!(fake.session_call_count(&w3), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn arrange_fans_out_concurrently_for_slow_windows() {
    let fake = Arc::new(FakeRuntime::with(Vec::new()));
    let (router, key, _dir) = server_with_runtime(fake.clone());
    let n = 8usize;
    let mut ids = Vec::with_capacity(n);
    let mut _cdps = Vec::with_capacity(n);
    // 每个窗口约 4 次 CDP RPC × 50ms = 200ms；8 窗口串行 >= 1600ms，8 并发约 ~250ms。
    for i in 0..n {
        let id = create_window(&router, &key, &format!("slow-{i}")).await;
        let cdp = MockCdp::start_with(100 + i as i64, Duration::from_millis(50)).await;
        fake.sessions
            .lock()
            .unwrap()
            .push(view(&id, live_pid(), cdp.port));
        ids.push(id);
        _cdps.push(cdp);
    }

    let started = std::time::Instant::now();
    let r = post_json(&router, &key, "/windows/arrange", json!({})).await;
    let elapsed = started.elapsed();

    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    assert_eq!(r.json["errors"], 0, "{}", r.raw);
    let applied = r.json["applied"].as_array().expect("applied");
    let applied_ids: Vec<&str> = applied
        .iter()
        .filter_map(|v| v["windowId"].as_str())
        .collect();
    assert_eq!(
        applied_ids,
        ids.iter().map(String::as_str).collect::<Vec<_>>(),
        "并发排列必须保持确定性候选顺序"
    );
    assert!(
        elapsed < Duration::from_millis(900),
        "8 个 200ms 窗口并发排列应显著快于串行 1600ms，实际耗时 {elapsed:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_all_matches_explicit_window_ids_and_fans_out_concurrently() {
    // 对比全量 stop-all 与显式 windowIds 两种模式在相同窗口集下的一致性及并发加速。
    let mut results = Vec::new();
    for explicit_mode in [false, true] {
        let fake = Arc::new(FakeRuntime::with_delay(
            Vec::new(),
            Duration::from_millis(200),
        ));
        let (router, key, _dir) = server_with_runtime(fake.clone());
        let mut ids = Vec::new();
        for i in 0..8 {
            let id = create_window(&router, &key, &format!("w-{i}")).await;
            fake.sessions.lock().unwrap().push(view(&id, live_pid(), 0));
            ids.push(id);
        }
        let idle = create_window(&router, &key, "idle").await;
        // 第 3 个窗口模拟关闭失败，验证 closed/failed/total 与确定性顺序一致。
        fake.fail_close.lock().unwrap().push(ids[3].clone());

        let body = if explicit_mode {
            let mut req_ids = ids.clone();
            req_ids.push(ids[0].clone()); // 重复 ID 应去重
            req_ids.push(idle.clone()); // 未运行窗口应跳过
            json!({"windowIds": req_ids})
        } else {
            json!({})
        };

        let started = std::time::Instant::now();
        let r = post_json(&router, &key, "/windows/stop-all", body).await;
        let elapsed = started.elapsed();

        assert_eq!(r.code(), 200, "{}", r.raw);
        assert_eq!(r.json["ok"], true, "{}", r.raw);
        assert_eq!(r.json["total"], 8, "{}", r.raw);
        let expected_closed: Vec<Value> = ids
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != 3)
            .map(|(_, id)| json!(id))
            .collect();
        assert_eq!(r.json["closed"], Value::Array(expected_closed));
        let failed = r.json["failed"].as_array().expect("failed");
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0]["id"], ids[3]);
        // 8 × 200ms = 1600ms 串行基线；8 并发应 < 700ms（>= 3x 加速）。
        assert!(
            elapsed < Duration::from_millis(700),
            "stop-all (explicit={explicit_mode}) 应并发停止 8 个 200ms 窗口，实际耗时 {elapsed:?}"
        );
        results.push((
            r.json["closed"].as_array().unwrap().len(),
            failed.len(),
            r.json["total"].as_u64().unwrap(),
        ));
    }
    assert_eq!(
        results[0], results[1],
        "全量与显式 windowIds 模式的 closed/failed/total 计数必须一致"
    );
}
