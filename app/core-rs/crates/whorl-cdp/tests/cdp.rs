//! whorl-cdp 集成测试：本地 tokio 假 CDP（TcpListener + tungstenite accept，同端口 /json/* 与 WS）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use whorl_cdp::{
    CdpError, CdpEvent, Client, HTTP_TIMEOUT, MARKER_DISCOVERY_JS, PROBE_TARGET_TITLE, READ_LIMIT,
    SEND_TIMEOUT, VERSION_BODY_LIMIT, VersionInfo, arm_auto_attach, attach_handler,
    fallback_inject_current_doc, http_json_list, http_json_version, inject_deadline_for,
    inject_session, js_string, marker_hint_of, ws_url, ws_url_port,
};

struct PrefixedStream {
    prefix: Vec<u8>,
    inner: tokio::net::TcpStream,
}

impl tokio::io::AsyncRead for PrefixedStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let me = self.get_mut();
        if !me.prefix.is_empty() {
            let n = me.prefix.len().min(buf.remaining());
            buf.put_slice(&me.prefix[..n]);
            me.prefix.drain(..n);
            return std::task::Poll::Ready(Ok(()));
        }
        std::pin::Pin::new(&mut me.inner).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for PrefixedStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }
    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }
    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

type WsSink =
    futures_util::stream::SplitSink<tokio_tungstenite::WebSocketStream<PrefixedStream>, Message>;

#[derive(Clone)]
struct FakeHandle {
    url: String,
    http_port: u16,
    calls: Arc<Mutex<Vec<Value>>>,
    conns: Arc<Mutex<Vec<Arc<tokio::sync::Mutex<WsSink>>>>>,
    results: Arc<Mutex<HashMap<String, Value>>>,
    closed: Arc<std::sync::atomic::AtomicUsize>,
}

impl FakeHandle {
    fn calls_of(&self, method: &str) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c["method"] == method)
            .cloned()
            .collect()
    }
    async fn push(&self, method: &str, session: &str, params: Value) {
        let mut frame = json!({ "method": method });
        if !session.is_empty() {
            frame["sessionId"] = json!(session);
        }
        if !params.is_null() {
            frame["params"] = params;
        }
        let conns = self.conns.lock().unwrap().clone();
        for c in conns {
            let _ = c
                .lock()
                .await
                .send(Message::Text(frame.to_string().into()))
                .await;
        }
    }
    fn set_result(&self, method: &str, result: Value) {
        self.results
            .lock()
            .unwrap()
            .insert(method.to_string(), result);
    }
    /// 服务端已看到关闭（Close 帧 / EOF）的 WS 连接数。
    fn closed_count(&self) -> usize {
        self.closed.load(std::sync::atomic::Ordering::SeqCst)
    }
    async fn wait_calls(&self, method: &str, n: usize, timeout: Duration) -> Vec<Value> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let got = self.calls_of(method);
            if got.len() >= n || tokio::time::Instant::now() >= deadline {
                return got;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

struct Fake;

impl Fake {
    async fn start() -> FakeHandle {
        Self::start_with(&[], &[]).await
    }

    async fn start_with(fail: &[(&str, i64, &str)], unreplied: &[&str]) -> FakeHandle {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_port = listener.local_addr().unwrap().port();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let conns = Arc::new(Mutex::new(Vec::new()));
        let results = Arc::new(Mutex::new(HashMap::new()));
        let closed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls2 = Arc::clone(&calls);
        let conns2 = Arc::clone(&conns);
        let results2 = Arc::clone(&results);
        let closed2 = Arc::clone(&closed);
        let mut reply = Self::default_reply();
        for name in unreplied {
            reply.insert((*name).to_string(), false);
        }
        let fail_map: HashMap<String, (i64, String)> = fail
            .iter()
            .map(|(m, c, s)| ((*m).to_string(), (*c, (*s).to_string())))
            .collect();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let calls = Arc::clone(&calls2);
                let conns = Arc::clone(&conns2);
                let results = Arc::clone(&results2);
                let closed = Arc::clone(&closed2);
                let reply = reply.clone();
                let fail = fail_map.clone();
                tokio::spawn(async move {
                    let mut stream = stream;
                    let mut head = Vec::new();
                    let mut buf = [0u8; 1024];
                    loop {
                        let Ok(n) = stream.read(&mut buf).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        head.extend_from_slice(&buf[..n]);
                        if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() > 8192 {
                            break;
                        }
                    }
                    let head_str = String::from_utf8_lossy(&head).to_string();
                    let is_upgrade = head_str.to_ascii_lowercase().contains("upgrade: websocket");
                    if !is_upgrade {
                        let path = head_str
                            .lines()
                            .next()
                            .unwrap_or("")
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("/");
                        let body = if path.starts_with("/json/version") {
                            format!(
                                r#"{{"Browser":"Chrome/150","Protocol-Version":"1.3","User-Agent":"ua","webSocketDebuggerUrl":"ws://127.0.0.1:{http_port}/devtools/browser/fake"}}"#
                            )
                        } else if path.starts_with("/json/list") {
                            r#"[{"id":"T1","type":"page","title":"t","url":"about:blank","webSocketDebuggerUrl":"ws://127.0.0.1:1/devtools/page/T1"}]"#.to_string()
                        } else {
                            "<html>not cdp</html>".to_string()
                        };
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                        return;
                    }
                    let Ok(ws) = tokio_tungstenite::accept_hdr_async(
                        PrefixedStream { prefix: head, inner: stream },
                        |_req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                         resp: tokio_tungstenite::tungstenite::handshake::server::Response| Ok(resp),
                    )
                    .await
                    else {
                        return;
                    };
                    let (sink, mut stream_in) = ws.split();
                    let sink = Arc::new(tokio::sync::Mutex::new(sink));
                    conns.lock().unwrap().push(Arc::clone(&sink));
                    loop {
                        let msg = stream_in.next().await;
                        let Some(Ok(msg)) = msg else { break };
                        let Message::Text(text) = msg else { continue };
                        let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else {
                            continue;
                        };
                        let id = v.get("id").and_then(Value::as_u64);
                        let method = v
                            .get("method")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        calls.lock().unwrap().push(v.clone());
                        let Some(id) = id else { continue };
                        if let Some((code, message)) = fail.get(&method) {
                            let out =
                                json!({ "id": id, "error": { "code": code, "message": message } });
                            let _ = sink
                                .lock()
                                .await
                                .send(Message::Text(out.to_string().into()))
                                .await;
                            continue;
                        }
                        if !reply.get(&method).copied().unwrap_or(false) {
                            continue;
                        }
                        let result = results
                            .lock()
                            .unwrap()
                            .get(&method)
                            .cloned()
                            .unwrap_or_else(|| json!({}));
                        let out = json!({ "id": id, "result": result });
                        let _ = sink
                            .lock()
                            .await
                            .send(Message::Text(out.to_string().into()))
                            .await;
                        if method == "Page.navigate" {
                            let sid = v
                                .get("sessionId")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            let sink2 = Arc::clone(&sink);
                            tokio::spawn(async move {
                                tokio::time::sleep(Duration::from_millis(20)).await;
                                let ev = json!({ "method": "Page.loadEventFired", "sessionId": sid, "params": { "timestamp": 1.0 } });
                                let _ = sink2
                                    .lock()
                                    .await
                                    .send(Message::Text(ev.to_string().into()))
                                    .await;
                            });
                        }
                    }
                    closed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                });
            }
        });
        FakeHandle {
            url: format!("ws://127.0.0.1:{http_port}/devtools/browser/fake"),
            http_port,
            calls,
            conns,
            results,
            closed,
        }
    }

    fn default_reply() -> HashMap<String, bool> {
        let mut m = HashMap::new();
        for name in [
            "Target.getTargets",
            "Target.attachToTarget",
            "Target.createTarget",
            "Target.closeTarget",
            "Target.setAutoAttach",
            "Page.enable",
            "Page.addScriptToEvaluateOnNewDocument",
            "Page.getNavigationHistory",
            "Page.navigate",
            "Runtime.enable",
            "Runtime.evaluate",
        ] {
            m.insert(name.to_string(), true);
        }
        m
    }
}

fn script_with_marker() -> String {
    "(function(){var CFG={\"markerKey\":\"_nx0123456789ab\"};Object.defineProperty(window,CFG.markerKey,{value:{applied:true}});})();".to_string()
}

#[tokio::test]
async fn connect_and_send_routes_by_id_and_builds_frame() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.expect("connect");
    fake.set_result(
        "Runtime.evaluate",
        json!({ "result": { "type": "number", "value": 42 } }),
    );
    let r = c
        .send(
            Some("S1"),
            "Runtime.evaluate",
            json!({ "expression": "6*7", "returnByValue": true }),
        )
        .await
        .expect("send");
    assert_eq!(r.pointer("/result/value"), Some(&json!(42)));
    let call = fake
        .calls_of("Runtime.evaluate")
        .pop()
        .expect("call recorded");
    assert_eq!(call["id"], 1);
    assert_eq!(call["method"], "Runtime.evaluate");
    assert_eq!(call["sessionId"], "S1");
    assert_eq!(call["params"]["expression"], "6*7");

    let _ = c
        .send(None, "Target.getTargets", Value::Null)
        .await
        .expect("get");
    let call = fake.calls_of("Target.getTargets").pop().unwrap();
    assert!(call.get("params").is_none());
    assert!(call.get("sessionId").is_none());
    assert_eq!(call["id"], 2);
}

#[tokio::test]
async fn send_maps_protocol_error_and_connect_error() {
    let fake = Fake::start_with(&[("Target.getTargets", -32000, "boom")], &[]).await;
    let c = Client::connect(&fake.url).await.expect("connect");
    let err = c
        .send(None, "Target.getTargets", Value::Null)
        .await
        .expect_err("Target.getTargets 应返回协议错误");
    assert_eq!(err.to_string(), "cdp error -32000: boom");
    assert_eq!(err.protocol_error(), Some((-32000, "boom")));
    let _ = fake.conns.lock().unwrap().len();

    let e = Client::connect("ws://127.0.0.1:1/devtools/browser/x")
        .await
        .expect_err("连不存在的端口应失败");
    match &e {
        CdpError::Connect { code, source } => {
            assert_eq!(*code, 0);
            assert!(!source.to_string().is_empty());
        }
        _ => panic!("expected Connect, got {e:?}"),
    }
    assert!(e.to_string().starts_with("连 CDP 失败 (HTTP 0): "));
}

#[tokio::test]
async fn events_broadcast_flatten_and_received_message_flattened() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.expect("connect");
    let mut rx = c.events();
    fake.push(
        "Target.attachedToTarget",
        "",
        json!({ "sessionId": "S9", "targetInfo": { "targetId": "T9", "type": "page" } }),
    )
    .await;
    let ev: CdpEvent = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ev.method, "Target.attachedToTarget");
    assert_eq!(ev.params["sessionId"], "S9");
    assert_eq!(ev.session_id, "");
    let inner =
        json!({ "id": 0, "method": "Runtime.consoleAPICalled", "params": { "type": "log" } })
            .to_string();
    fake.push(
        "Target.receivedMessageFromTarget",
        "",
        json!({ "sessionId": "S_IN", "message": inner }),
    )
    .await;
    let ev1 = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ev1.method, "Target.receivedMessageFromTarget");
    let ev2 = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ev2.method, "Runtime.consoleAPICalled");
    assert_eq!(ev2.session_id, "S_IN");
    c.set_auto_attach(None).await.unwrap();
    let call = fake.calls_of("Target.setAutoAttach").pop().unwrap();
    assert_eq!(call["params"]["autoAttach"], true);
    assert_eq!(call["params"]["waitForDebuggerOnStart"], true);
    assert_eq!(call["params"]["flatten"], true);
}

#[tokio::test]
async fn received_message_inner_id_completes_pending() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.expect("connect");
    let h = c
        .send_nowait(Some("S"), "Page.enable", Value::Null)
        .await
        .unwrap();
    let calls = fake
        .wait_calls("Page.enable", 1, Duration::from_secs(2))
        .await;
    let call = calls[0].clone();
    let id = call["id"].as_u64().unwrap();
    let inner = json!({ "id": id, "result": { "ok": true } }).to_string();
    fake.push(
        "Target.receivedMessageFromTarget",
        "",
        json!({ "sessionId": "S", "message": inner }),
    )
    .await;
    timeout_ok(h.wait())
        .await
        .expect("send_nowait resolves via inner id");
}

async fn timeout_ok<F: std::future::Future>(f: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(2), f)
        .await
        .expect("timed out")
}

#[tokio::test]
async fn eval_shapes_and_exception() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.expect("connect");
    fake.set_result(
        "Runtime.evaluate",
        json!({ "result": { "type": "boolean", "value": true } }),
    );
    assert_eq!(c.eval("S1", "x").await.unwrap(), json!(true));
    let call = fake.calls_of("Runtime.evaluate").pop().unwrap();
    assert_eq!(call["params"]["returnByValue"], true);
    assert_eq!(call["params"]["awaitPromise"], true);
    assert_eq!(call["params"]["userGesture"], true);
    assert_eq!(call["sessionId"], "S1");

    fake.set_result("Runtime.evaluate", json!({
        "result": { "type": "object" },
        "exceptionDetails": { "text": "Uncaught", "exception": { "description": "ReferenceError: x is not defined" } }
    }));
    let e = c.eval("S1", "x").await.expect_err("eval 应返回 JS 异常");
    assert_eq!(e.to_string(), "JS 异常: ReferenceError: x is not defined");

    fake.set_result(
        "Runtime.evaluate",
        json!({ "exceptionDetails": { "text": "Uncaught" } }),
    );
    let e = c.eval("S1", "x").await.expect_err("eval 应返回 JS 异常");
    assert_eq!(e.to_string(), "JS 异常: Uncaught");

    fake.set_result(
        "Runtime.evaluate",
        json!({ "result": { "type": "undefined" } }),
    );
    assert_eq!(c.eval("S1", "void 0").await.unwrap(), Value::Null);
}

#[tokio::test]
async fn first_page_skips_probe_and_prefers_nonblank() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.expect("connect");
    fake.set_result("Target.getTargets", json!({ "targetInfos": [
        { "targetId": "probe", "type": "page", "title": PROBE_TARGET_TITLE, "url": "http://127.0.0.1:1/" },
        { "targetId": "blank", "type": "page", "title": "", "url": "about:blank" },
        { "targetId": "real", "type": "page", "title": "t", "url": "http://example.test/" },
        { "targetId": "worker", "type": "worker", "title": "w", "url": "http://x/" }
    ] }));
    let t = c.first_page().await.unwrap();
    assert_eq!(t.target_id, "real");
    assert_eq!(t.target_type, "page");

    fake.set_result(
        "Target.getTargets",
        json!({ "targetInfos": [
        { "targetId": "blank", "type": "page", "title": "", "url": "about:blank" }
    ] }),
    );
    assert_eq!(c.first_page().await.unwrap().target_id, "blank");

    fake.set_result("Target.getTargets", json!({ "targetInfos": [] }));
    assert!(matches!(c.first_page().await, Err(CdpError::NoPage)));
}

#[tokio::test]
async fn attach_and_target_wrappers() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.expect("connect");
    fake.set_result("Target.attachToTarget", json!({ "sessionId": "S1" }));
    let sid = c.attach("T1").await.unwrap();
    assert_eq!(sid, "S1");
    assert_eq!(c.session_for("T1").as_deref(), Some("S1"));
    assert!(c.session_for("nope").is_none());
    let call = fake.calls_of("Target.attachToTarget").pop().unwrap();
    assert_eq!(call["params"]["targetId"], "T1");
    assert_eq!(call["params"]["flatten"], true);
    fake.set_result("Target.createTarget", json!({ "targetId": "T2" }));
    assert_eq!(c.create_target("http://x/").await.unwrap(), "T2");
    assert_eq!(c.new_page("").await.unwrap(), "T2");
    let call = fake.calls_of("Target.createTarget").pop().unwrap();
    assert_eq!(call["params"]["url"], "about:blank");
    let call = fake.calls_of("Target.createTarget")[0].clone();
    assert_eq!(call["params"]["url"], "http://x/");
    fake.set_result("Target.closeTarget", json!({ "success": true }));
    assert!(c.close_target("T2").await.unwrap());
    assert_eq!(
        fake.calls_of("Target.closeTarget").pop().unwrap()["params"]["targetId"],
        "T2"
    );
}

#[tokio::test]
async fn navigation_history_and_script_and_navigate_load() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.expect("connect");
    fake.set_result("Page.getNavigationHistory", json!({ "currentIndex": 1, "entries": [
        { "id": 0, "url": "about:blank", "userTypedURL": "", "transitionType": "typed" },
        { "id": 1, "url": "http://example.test/p", "userTypedURL": "http://example.test/p", "transitionType": "link" }
    ] }));
    let h = c.navigation_history("S1").await.unwrap();
    assert_eq!(h.current_index, 1);
    assert_eq!(h.entries[1].url, "http://example.test/p");
    assert_eq!(h.entries[1].user_typed_url, "http://example.test/p");
    assert_eq!(h.entries[1].transition_type, "link");

    fake.set_result(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "identifier": "7" }),
    );
    let id = c
        .add_script_on_new_document("S1", "window.x=1")
        .await
        .unwrap();
    assert_eq!(id, "7");
    assert_eq!(
        fake.calls_of("Page.addScriptToEvaluateOnNewDocument")
            .pop()
            .unwrap()["params"]["source"],
        "window.x=1"
    );

    let ok = c
        .navigate_and_wait_load("S1", "http://example.test/", Duration::from_secs(2))
        .await
        .unwrap();
    assert!(ok, "fake pushes loadEventFired 20ms after navigate reply");
    assert_eq!(
        fake.calls_of("Page.navigate").pop().unwrap()["params"]["url"],
        "http://example.test/"
    );
    assert!(!c.wait_load_once("S_OTHER", Duration::from_millis(50)).await);
}

#[tokio::test]
async fn load_waiter_times_out_and_returns_immediately_on_closed() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.expect("connect");
    let w = c.register_load_waiter("S1");
    let res = tokio::time::timeout(Duration::from_secs(1), w.wait(Duration::from_millis(30)))
        .await
        .unwrap();
    assert!(!res);
    let w = c.register_load_waiter("S2");
    c.close();
    let start = tokio::time::Instant::now();
    let res = tokio::time::timeout(Duration::from_secs(1), w.wait(Duration::from_secs(5)))
        .await
        .unwrap();
    assert!(!res, "已关闭的连接必须立即返回 false");
    assert!(start.elapsed() < Duration::from_millis(500));
    let _ = c.closed_receiver();
}

#[tokio::test]
async fn send_nowait_timeout_and_closed_paths() {
    let fake = Fake::start().await;
    let c = Client::connect_with_send_timeout(&fake.url, Duration::from_millis(60))
        .await
        .unwrap();
    let h = c
        .send_nowait(Some("S"), "Runtime.runIfWaitingForDebugger", Value::Null)
        .await
        .unwrap();
    let e = tokio::time::timeout(Duration::from_secs(2), h.wait())
        .await
        .unwrap()
        .expect_err("等回包应超时");
    assert!(e.is_send_timeout(), "got {e:?}");
    assert_eq!(e.to_string(), "cdp: Send 等回包超时");

    let c2 = Client::connect(&fake.url).await.unwrap();
    let h2 = c2
        .send_nowait(Some("S"), "Runtime.runIfWaitingForDebugger", Value::Null)
        .await
        .unwrap();
    c2.close();
    let e = tokio::time::timeout(Duration::from_secs(2), h2.wait())
        .await
        .unwrap()
        .expect_err("连接关闭后应返回错误");
    assert!(e.is_conn_closed(), "got {e:?}");
    assert_eq!(e.to_string(), "cdp: 连接在回包前关闭");
    assert!(matches!(
        c2.send_nowait(Some("S"), "Page.enable", Value::Null).await,
        Err(CdpError::Closed)
    ));
}

#[tokio::test]
async fn send_on_closed_returns_closed() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    c.close();
    let r = c.send(None, "Target.getTargets", Value::Null).await;
    assert!(matches!(r, Err(CdpError::Closed)), "{r:?}");
    assert!(c.is_closed());
    c.done().await;
    let r = c
        .send_with_timeout(
            None,
            "Target.getTargets",
            Value::Null,
            Duration::from_secs(1),
        )
        .await;
    assert!(matches!(r, Err(CdpError::Closed)), "{r:?}");
}

#[tokio::test]
async fn send_with_timeout_expires_and_late_reply_is_dropped() {
    let fake = Fake::start_with(&[], &["Page.enable"]).await;
    let c = Client::connect(&fake.url).await.unwrap();
    let r = c
        .send_with_timeout(
            Some("S"),
            "Page.enable",
            Value::Null,
            Duration::from_millis(50),
        )
        .await;
    assert!(matches!(r, Err(CdpError::SendTimeout)), "{r:?}");
    assert_eq!(r.unwrap_err().to_string(), "cdp: Send 等回包超时");
    // 连接仍然可用
    assert!(c.send(None, "Target.getTargets", Value::Null).await.is_ok());
}

#[tokio::test]
async fn claim_fallback_once_and_release() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    assert!(!c.claim_fallback(""));
    assert!(c.claim_fallback("T_SPA"));
    assert!(!c.claim_fallback("T_SPA"));
    assert_eq!(c.fallback_count(), 1);
    c.release_fallback("T_SPA");
    assert_eq!(c.fallback_count(), 0);
    assert!(c.claim_fallback("T_SPA"));
    c.release_fallback("");
    assert_eq!(c.fallback_count(), 1);
}

#[tokio::test]
async fn inject_session_releases_without_reply_and_orders_commands() {
    let fake = Fake::start_with(&[], &["Runtime.runIfWaitingForDebugger"]).await;
    let c = Client::connect_with_send_timeout(&fake.url, Duration::from_secs(5))
        .await
        .unwrap();
    let script = script_with_marker();
    let start = tokio::time::Instant::now();
    inject_session(&c, "SID_PAUSED", "page", &script, true, "T_PAUSED").await;
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "inject_session 等回包了: {:?}",
        start.elapsed()
    );
    let wait = fake
        .wait_calls(
            "Page.addScriptToEvaluateOnNewDocument",
            1,
            Duration::from_secs(2),
        )
        .await;
    assert!(!wait.is_empty());
    tokio::time::sleep(Duration::from_millis(30)).await;
    let calls = fake.calls.lock().unwrap().clone();
    let order: Vec<String> = calls
        .iter()
        .filter(|x| x.get("sessionId").and_then(Value::as_str) == Some("SID_PAUSED"))
        .map(|x| x["method"].as_str().unwrap().to_string())
        .collect();
    let pos = |m: &str| order.iter().position(|n| n == m).unwrap_or(usize::MAX);
    assert!(
        pos("Page.enable") < pos("Runtime.runIfWaitingForDebugger"),
        "{order:?}"
    );
    assert!(pos("Page.addScriptToEvaluateOnNewDocument") < pos("Runtime.runIfWaitingForDebugger"));
    assert!(pos("Runtime.evaluate") < pos("Runtime.runIfWaitingForDebugger"));
    let adds = fake.calls_of("Page.addScriptToEvaluateOnNewDocument");
    assert_eq!(adds[0]["params"]["source"], script.as_str());
    let ev = fake
        .calls_of("Runtime.evaluate")
        .into_iter()
        .find(|x| x["params"]["silent"] == true)
        .expect("首文档 evaluate 应带 silent:true");
    assert_eq!(ev["params"]["silent"], true);
    assert_eq!(ev["params"]["returnByValue"], false);
    assert_eq!(ev["params"]["awaitPromise"], false);
    assert!(!fake.calls_of("Target.setAutoAttach").is_empty());
}

#[tokio::test]
async fn inject_session_releases_even_when_closed() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    c.close();
    let start = tokio::time::Instant::now();
    inject_session(&c, "SID_DEAD", "page", "x", true, "T_DEAD").await;
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn inject_session_covers_types() {
    for (typ, want_enable, want_eval) in [
        ("page", true, true),
        ("iframe", true, true),
        ("worker", false, true),
        ("service_worker", false, true),
        ("other", false, false),
    ] {
        let fake = Fake::start().await;
        let c = Client::connect(&fake.url).await.unwrap();
        inject_session(&c, "SID", typ, "window.__x=1;", true, "T").await;
        let _ = fake
            .wait_calls("Runtime.runIfWaitingForDebugger", 1, Duration::from_secs(2))
            .await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(
            !fake.calls_of("Page.enable").is_empty(),
            want_enable,
            "{typ} Page.enable"
        );
        assert_eq!(
            !fake.calls_of("Runtime.evaluate").is_empty(),
            want_eval,
            "{typ} Runtime.evaluate"
        );
        if typ == "page" || typ == "iframe" {
            assert!(
                !fake.calls_of("Target.setAutoAttach").is_empty(),
                "{typ} 应挂会话级 autoAttach"
            );
        }
        if typ == "worker" || typ == "service_worker" {
            assert!(
                !fake.calls_of("Runtime.enable").is_empty(),
                "{typ} 应发 Runtime.enable"
            );
        }
    }
}

#[tokio::test]
async fn inject_deadlines_match_go() {
    assert_eq!(inject_deadline_for("page"), Duration::from_secs(3));
    assert_eq!(inject_deadline_for("iframe"), Duration::from_millis(1500));
    assert_eq!(inject_deadline_for("worker"), Duration::from_secs(2));
    assert_eq!(
        inject_deadline_for("service_worker"),
        Duration::from_secs(2)
    );
    assert_eq!(inject_deadline_for("shared_worker"), Duration::from_secs(2));
    assert_eq!(inject_deadline_for("worklet"), Duration::from_secs(2));
    assert_eq!(inject_deadline_for("webview"), Duration::from_secs(3));
    assert_eq!(
        inject_deadline_for("background_page"),
        Duration::from_secs(3)
    );
    assert_eq!(inject_deadline_for("app"), Duration::from_secs(3));
    assert_eq!(inject_deadline_for("other"), Duration::from_secs(3));
}

#[tokio::test]
async fn arm_auto_attach_only_for_owners() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    for (typ, want) in [
        ("page", true),
        ("iframe", true),
        ("webview", true),
        ("background_page", true),
        ("worker", false),
    ] {
        let before = fake.calls_of("Target.setAutoAttach").len();
        arm_auto_attach(&c, "S1", typ).await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        let got = fake.calls_of("Target.setAutoAttach").len();
        assert_eq!(got > before, want, "{typ}");
    }
}

#[tokio::test]
async fn attach_handler_injects_new_target_and_arms_children() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    let script = script_with_marker();
    attach_handler(&c, &script);
    fake.push(
        "Target.attachedToTarget",
        "",
        json!({
            "sessionId": "NEW_PAGE",
            "targetInfo": { "targetId": "T9", "type": "page", "url": "http://x/" },
            "waitingForDebugger": true
        }),
    )
    .await;
    let adds = fake
        .wait_calls(
            "Page.addScriptToEvaluateOnNewDocument",
            1,
            Duration::from_secs(2),
        )
        .await;
    assert_eq!(adds[0]["sessionId"], "NEW_PAGE");
    assert_eq!(adds[0]["params"]["source"], script.as_str());
    let armed = fake
        .wait_calls("Target.setAutoAttach", 1, Duration::from_secs(2))
        .await;
    assert!(armed.iter().any(|x| x["sessionId"] == "NEW_PAGE"));
}

#[tokio::test]
async fn fallback_triggers_when_unpatched_and_skips_when_patched() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    fake.set_result(
        "Runtime.evaluate",
        json!({ "result": { "type": "boolean", "value": false } }),
    );
    fake.set_result(
        "Page.getNavigationHistory",
        json!({ "currentIndex": 0, "entries": [
        { "id": 1, "url": "http://example.test/page", "transitionType": "typed" }
    ] }),
    );
    let script = script_with_marker();
    fallback_inject_current_doc(&c, "S_NEW", "page", &script, "_nx0123456789ab", "T_NEW").await;
    let navs = fake.calls_of("Page.navigate");
    let urls: Vec<&str> = navs
        .iter()
        .filter_map(|n| n["params"]["url"].as_str())
        .collect();
    assert_eq!(urls, vec!["about:blank", "http://example.test/page"]);
    let before = fake.calls_of("Page.navigate").len();
    fallback_inject_current_doc(&c, "S_NEW", "page", &script, "_nx0123456789ab", "T_NEW").await;
    assert_eq!(fake.calls_of("Page.navigate").len(), before);

    let fake2 = Fake::start().await;
    let c2 = Client::connect(&fake2.url).await.unwrap();
    fake2.set_result(
        "Runtime.evaluate",
        json!({ "result": { "type": "boolean", "value": true } }),
    );
    fallback_inject_current_doc(&c2, "S_OK", "page", &script, "_nx0123456789ab", "T_OK").await;
    assert!(fake2.calls_of("Page.navigate").is_empty());
    assert_eq!(c2.fallback_count(), 0);

    let fake3 = Fake::start().await;
    let c3 = Client::connect(&fake3.url).await.unwrap();
    fake3.set_result(
        "Runtime.evaluate",
        json!({ "result": { "type": "boolean", "value": false } }),
    );
    fake3.set_result(
        "Page.getNavigationHistory",
        json!({ "currentIndex": 0, "entries": [ { "id": 1, "url": "about:blank" } ] }),
    );
    fallback_inject_current_doc(
        &c3,
        "S_BLANK",
        "page",
        &script,
        "_nx0123456789ab",
        "T_BLANK",
    )
    .await;
    assert!(fake3.calls_of("Page.navigate").is_empty());
    let evals = fake3.calls_of("Runtime.evaluate");
    assert!(
        evals
            .iter()
            .any(|e| e["params"]["expression"].as_str() == Some(script.as_str()))
    );
}

#[tokio::test]
async fn fallback_skips_internal_urls() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    fake.set_result(
        "Runtime.evaluate",
        json!({ "result": { "type": "boolean", "value": false } }),
    );
    fake.set_result(
        "Page.getNavigationHistory",
        json!({ "currentIndex": 0, "entries": [ { "id": 1, "url": "chrome://settings" } ] }),
    );
    fallback_inject_current_doc(&c, "S", "page", "x", "", "T").await;
    assert!(fake.calls_of("Page.navigate").is_empty());
    assert_eq!(c.fallback_count(), 0, "未真正兜底应归还名额");
}

#[tokio::test]
async fn marker_hint_and_js_string() {
    assert_eq!(marker_hint_of(""), "");
    assert_eq!(
        marker_hint_of("window.__fpv1__={applied:true};"),
        "__fpv1__"
    );
    let s = r#"var CFG={"markerKey":"_nx0123456789ab"};"#;
    assert_eq!(marker_hint_of(s), "_nx0123456789ab");
    assert_eq!(
        marker_hint_of(r#"var CFG={"markerKey":"bad space"};"#),
        "__fpv1__"
    );
    assert_eq!(js_string("_nx01"), "'_nx01'");
    assert_eq!(js_string("a'b\\c\nd\re\x01"), r"'a\'b\\c\nd\re'");
    assert!(
        MARKER_DISCOVERY_JS
            .starts_with("(function(){try{var ks=Object.getOwnPropertyNames(window)")
    );
}

#[tokio::test]
async fn ws_url_port_parses_like_go() {
    assert_eq!(
        ws_url_port("ws://127.0.0.1:9300/devtools/browser/abc"),
        9300
    );
    assert_eq!(ws_url_port("ws://[::1]:9301/devtools/browser/xyz"), 9301);
    assert_eq!(ws_url_port("ws://localhost:1234/devtools/browser/"), 1234);
    assert_eq!(
        ws_url_port("wss://127.0.0.1:65535/devtools/browser/abc"),
        65535
    );
    assert_eq!(ws_url_port(""), 0);
    assert_eq!(ws_url_port("ws://127.0.0.1/devtools/browser/abc"), 0);
    assert_eq!(ws_url_port("ws://h:9300"), 9300);
}

#[tokio::test]
async fn http_endpoints_work_and_no_cdp_error_text() {
    let fake = Fake::start().await;
    let port = fake.http_port;
    let v: VersionInfo = http_json_version(port).await.unwrap();
    assert_eq!(v.browser, "Chrome/150");
    assert_eq!(v.protocol_version, "1.3");
    assert_eq!(v.user_agent, "ua");
    assert_eq!(v.web_socket_debugger_url, fake.url);
    let list = http_json_list(port).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], "T1");
    assert_eq!(ws_url(port).await.unwrap(), fake.url);

    let free = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().port()
    };
    let e = ws_url(free).await.expect_err("空闲端口上应没有 CDP");
    assert!(matches!(e, CdpError::NoCdp { .. }), "{e:?}");
    assert!(
        e.to_string()
            .starts_with(&format!("端口 {free} 上没有 CDP: "))
    );
    assert!(std::error::Error::source(&e).is_none());

    let e = http_json_version(free)
        .await
        .expect_err("空闲端口上 HTTP 请求应失败");
    assert!(e.to_string().starts_with("HTTP 请求失败: "), "{e:?}");
    assert_eq!(SEND_TIMEOUT, Duration::from_secs(30));
    assert_eq!(HTTP_TIMEOUT, Duration::from_secs(3));
    assert_eq!(READ_LIMIT, 64 << 20);
    assert_eq!(VERSION_BODY_LIMIT, 8192);
}

#[tokio::test]
async fn bad_version_error_text() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let body = r#"{"Browser":"x"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    let e = ws_url(port).await.expect_err("非 CDP 响应应报错");
    assert_eq!(
        e.to_string(),
        format!("端口 {port} 的 /json/version 不是合法 CDP 响应")
    );
    let e = http_json_list(port).await.expect_err("非法 JSON 应报错");
    assert!(e.to_string().starts_with("JSON 解析失败: "), "{e:?}");
}

#[tokio::test]
async fn connect_port_end_to_end() {
    let fake = Fake::start().await;
    let c = Client::connect_port(fake.http_port)
        .await
        .expect("connect_port");
    let _ = c
        .send(None, "Target.getTargets", Value::Null)
        .await
        .expect("send");
    assert_eq!(
        c.first_page().await.unwrap_err().to_string(),
        "没有找到 page target"
    );
    assert_eq!(whorl_cdp::HANDSHAKE_TIMEOUT, Duration::from_secs(10));
}

#[tokio::test]
async fn invalid_json_frame_is_ignored_and_binary_frame_works() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    let mut rx = c.events();
    let conns = fake.conns.lock().unwrap().clone();
    for conn in conns {
        let _ = conn
            .lock()
            .await
            .send(Message::Text("not json".into()))
            .await;
        let _ = conn
            .lock()
            .await
            .send(Message::Binary(
                b"{\"method\":\"X.evt\",\"params\":{\"a\":1}}"
                    .to_vec()
                    .into(),
            ))
            .await;
    }
    let ev = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ev.method, "X.evt");
    assert_eq!(ev.params["a"], 1);
}

#[tokio::test]
async fn server_disconnect_marks_closed_and_pending_conn_closed() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    let h = c
        .send_nowait(Some("S"), "Runtime.runIfWaitingForDebugger", Value::Null)
        .await
        .unwrap();
    let conns = fake.conns.lock().unwrap().clone();
    for conn in conns {
        let _ = conn.lock().await.close().await;
    }
    let e = tokio::time::timeout(Duration::from_secs(3), h.wait())
        .await
        .unwrap()
        .expect_err("连接被关掉后应返回错误");
    assert!(e.is_conn_closed(), "{e:?}");
    assert!(c.is_closed());
    c.done().await;
}

#[tokio::test]
#[ignore = "需要已启动的 Chromium CDP 端点（/json/version + evaluate）：设 WHORL_TEST_CDP_PORT 指向它（vendor/ 内核加 --remote-debugging-port 即可）"]
async fn real_kernel_smoke() {
    let port = std::env::var("WHORL_TEST_CDP_PORT").expect("WHORL_TEST_CDP_PORT");
    let c = Client::connect_port(port.parse().unwrap())
        .await
        .expect("connect");
    let _ = c.eval("S1", "1+1").await;
}

#[tokio::test]
async fn close_releases_socket_and_blocks_writes() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    c.close();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while fake.closed_count() == 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        fake.closed_count() >= 1,
        "close() 只置标志：服务端没收到 Close / EOF，socket 还开着"
    );
    assert!(c.is_closed());
    assert!(matches!(
        c.send(None, "Target.getTargets", Value::Null).await,
        Err(CdpError::Closed)
    ));
    c.close();
}

#[tokio::test]
async fn attach_handler_does_not_keep_connection_alive() {
    let fake = Fake::start().await;
    let script = script_with_marker();
    let c = Client::connect(&fake.url).await.unwrap();
    attach_handler(&c, &script);
    let id = c.instance_id();
    assert!(whorl_cdp::inject::attach_handler_registered_id(id));
    drop(c);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while (whorl_cdp::inject::attach_handler_registered_id(id) || fake.closed_count() == 0)
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !whorl_cdp::inject::attach_handler_registered_id(id),
        "handler 任务泄漏：仍挂在注册表里"
    );
    assert!(
        fake.closed_count() >= 1,
        "handler 持强引用 → Client::drop 永不触发关闭，socket 泄漏"
    );
}

#[tokio::test]
async fn load_waiter_table_does_not_grow() {
    let fake = Fake::start().await;
    let c = Client::connect(&fake.url).await.unwrap();
    for _ in 0..5 {
        assert!(!c.wait_load_once("S1", Duration::from_millis(20)).await);
    }
    assert_eq!(c.load_waiter_count(), 0, "超时后必须按 id 精确摘表");
    let w = c.register_load_waiter("S2");
    assert_eq!(c.load_waiter_count(), 1);
    drop(w);
    assert_eq!(c.load_waiter_count(), 0, "被丢弃的 waiter 不能残留");
    let w1 = c.register_load_waiter("S3");
    let w2 = c.register_load_waiter("S3");
    assert_eq!(c.load_waiter_count(), 2);
    assert!(!w1.wait(Duration::from_millis(20)).await);
    assert_eq!(c.load_waiter_count(), 1, "只摘超时的那一条");
    drop(w2);
    assert_eq!(c.load_waiter_count(), 0);
}

#[tokio::test]
async fn json_version_body_is_stream_limited() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1048576\r\n\r\n";
                let _ = s.write_all(head.as_bytes()).await;
                let mut body = Vec::new();
                body.extend_from_slice(
                    br#"{"Browser":"x","webSocketDebuggerUrl":"ws://127.0.0.1:1/","pad":""#,
                );
                body.extend(std::iter::repeat_n(b'0', VERSION_BODY_LIMIT * 4));
                let _ = s.write_all(&body).await;
                let _ = s.flush().await;
                // body 故意不结束：整读（resp.bytes()）会一直等到 3s 超时。
                tokio::time::sleep(Duration::from_secs(10)).await;
            });
        }
    });
    let start = tokio::time::Instant::now();
    let e = http_json_version(port)
        .await
        .expect_err("被 limit 截断的 body 不是合法 JSON");
    assert!(matches!(e, CdpError::Json(_)), "{e:?}");
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "必须读到 limit 就停，不能等整个 body: {:?}",
        start.elapsed()
    );
}
