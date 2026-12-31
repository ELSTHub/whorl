//! 不依赖真实浏览器的集成用例（Go `detectprobe_test.go` 的翻译 + 错误分支补全）。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use whorl_detectprobe::cdp::{Client, ClientError, ws_url_from_port};
use whorl_detectprobe::report::{Item, Report, Summary, summarize};
use whorl_detectprobe::run::{PROBE_PAGE_HTML, RunError, run, run_with_timeout};
use whorl_detectprobe::runtime::resolve_port;
use whorl_detectprobe::{Evaluator, ProbeError, probe, probe_script};

type Handler = Arc<dyn Fn(&str, Value) -> Result<Value, (i64, String)> + Send + Sync + 'static>;

/// 最小 WebSocket CDP 服务端，应答 `/json/version` 与命令帧。
struct FakeCdp {
    port: i32,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeCdp {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn fake_cdp<F>(handler: F) -> FakeCdp
where
    F: Fn(&str, Value) -> Result<Value, (i64, String)> + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler: Handler = Arc::new(handler);
    let task = tokio::spawn(async move {
        loop {
            let Ok((stream, _peer)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move {
                handle_cdp_conn(stream, port, h).await;
            });
        }
    });
    FakeCdp {
        port: i32::from(port),
        task,
    }
}

async fn handle_cdp_conn(stream: tokio::net::TcpStream, port: u16, h: Handler) {
    // peek 出请求头但不消费：JSON 端点走普通 HTTP，其余当成 WebSocket 升级。
    let mut head: Vec<u8> = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match stream.peek(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                head.extend_from_slice(&buf[..n]);
                if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() > 16 * 1024 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    }
    let text = String::from_utf8_lossy(&head);
    let first = text.lines().next().unwrap_or("");
    let method = first.split_whitespace().next().unwrap_or("");
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let mut stream = stream;
    if method == "GET" && path == "/json/version" {
        let mut sink = [0u8; 4096];
        let _ = stream.read(&mut sink).await;
        let body = format!(
            r#"{{"Browser":"fake","webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/browser/fake"}}"#
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        let _ = stream.shutdown().await;
        return;
    }
    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    while let Some(item) = ws.next().await {
        let t = match item {
            Ok(Message::Text(t)) => t,
            Ok(_) => continue,
            Err(_) => return,
        };
        let Ok(req) = serde_json::from_str::<Value>(t.as_str()) else {
            return;
        };
        let id = req.get("id").cloned().unwrap_or(json!(0));
        let m = req
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
        let frame = match h(&m, params) {
            Ok(res) => json!({"id": id, "result": res}),
            Err((code, msg)) => json!({"id": id, "error": {"code": code, "message": msg}}),
        };
        if ws
            .send(Message::Text(frame.to_string().into()))
            .await
            .is_err()
        {
            return;
        }
    }
}

/// 只回固定 HTTP 响应的小服务（用于 `/json/version` 的失败分支）。
async fn raw_http(
    status_line: &'static str,
    body: &'static str,
) -> (i32, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let mut tmp = [0u8; 2048];
            let _ = s.read(&mut tmp).await;
            let resp = format!(
                "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes()).await;
        }
    });
    (i32::from(port), task)
}

/// `/json/version` 返回 200 且指向给定 ws 地址；其它请求一律 404（模拟握手被拒）。
async fn raw_ws_version(ws: &str) -> (i32, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = format!(r#"{{"webSocketDebuggerUrl":"{ws}"}}"#);
    let task = tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let mut tmp = [0u8; 2048];
            let _ = s.read(&mut tmp).await;
            let resp = if String::from_utf8_lossy(&tmp).contains("/json/version") {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope"
                    .to_string()
            };
            let _ = s.write_all(resp.as_bytes()).await;
        }
    });
    (i32::from(port), task)
}

// ---------- 1. report ----------

#[test]
fn summarize_counts() {
    let mk = |id: &str, ok: bool| Item {
        id: id.into(),
        ok,
        detail: String::new(),
    };
    let items = vec![
        mk("a", true),
        mk("b", false),
        mk("c", true),
        mk("d", false),
        mk("e", false),
    ];
    let s = summarize(&items);
    assert_eq!(
        s,
        Summary {
            total: 5,
            green: 2,
            red: 3
        }
    );
    let empty = summarize(&[]);
    assert_eq!((empty.total, empty.red), (0, 0));
}

#[test]
fn report_json_shape() {
    let items = vec![Item {
        id: "x".into(),
        ok: false,
        detail: "bad".into(),
    }];
    let rep = Report {
        tool: "detectprobe".into(),
        port: 9222,
        target_id: String::new(),
        url: String::new(),
        started_at: String::new(),
        duration_ms: 0,
        context: None,
        limits: vec![],
        summary: summarize(&items),
        items,
    };
    let b = serde_json::to_vec(&rep).unwrap();
    let m: Value = serde_json::from_slice(&b).unwrap();
    for k in ["tool", "port", "items", "summary"] {
        assert!(m.get(k).is_some(), "missing key {k:?} in report JSON: {m}");
    }
    // Go omitempty：空字段不出现；durationMs 无 omitempty，0 也照出。
    assert_eq!(m["durationMs"], 0);
    for k in ["targetId", "url", "startedAt", "context", "limits"] {
        assert!(m.get(k).is_none(), "omitempty key {k} should be absent");
    }
    let sm = &m["summary"];
    assert_eq!(sm["red"], 1);
    assert_eq!(sm["green"], 0);
    assert_eq!(sm["total"], 1);
    let it = &m["items"][0];
    for k in ["id", "ok", "detail"] {
        assert!(it.get(k).is_some(), "item missing key {k:?}: {it}");
    }
}

// ---------- 2. 独立性 ----------

#[test]
fn no_inject_dependency() {
    let manifest =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    for banned in ["whorl-inject", "whorl-fpgen", "whorl-launcher", "whorl-cdp"] {
        assert!(
            !manifest.contains(banned),
            "Cargo.toml depends on {banned} (detectprobe must stay independent)"
        );
    }
    let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let body = std::fs::read_to_string(&p).unwrap();
        for banned in [
            "whorl_inject::",
            "whorl_fpgen::",
            "whorl_launcher::",
            "whorl_cdp::",
            "use whorl_inject",
            "use whorl_fpgen",
            "use whorl_launcher",
            "use whorl_cdp",
        ] {
            assert!(
                !body.contains(banned),
                "{name} references {banned} (detectprobe must stay independent)"
            );
        }
        // 库代码（非测试模块）不 unwrap/expect：只检查 main.rs 以外的 #[cfg(test)] 之前部分。
        if name != "main.rs" {
            let prod = body.split("#[cfg(test)]").next().unwrap_or("");
            for bad in [".unwrap()", ".expect("] {
                assert!(!prod.contains(bad), "{name} uses {bad} outside tests");
            }
        }
        assert!(!body.contains("unsafe {"), "{name} uses unsafe");
    }
    let script = probe_script();
    for marker in ["nxInject", "CFG.", "whorl-fp-probe"] {
        assert!(!script.contains(marker), "probe script contains {marker:?}");
    }
    assert!(
        script.len() >= 1000,
        "probe script looks truncated: {}",
        script.len()
    );
}

// ---------- 3. runtime.json ----------

#[test]
fn resolve_port_cases() {
    let dir = std::env::temp_dir().join(format!(
        "whorl-detectprobe-rt-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |s: &str| std::fs::write(dir.join("runtime.json"), s).unwrap();
    let home = dir.to_string_lossy().to_string();

    write(r#"{"sessions":{"w1":{"port":9333},"w2":{"port":9444}}}"#);
    assert_eq!(resolve_port(&home, "w1").unwrap(), 9333);
    assert_eq!(resolve_port(&home, "w2").unwrap(), 9444);
    let e = resolve_port(&home, "").unwrap_err();
    assert_eq!(e.to_string(), "需要 --window（当前会话: w1, w2）");
    let e = resolve_port(&home, "nope").unwrap_err();
    assert_eq!(e.to_string(), "runtime.json 中找不到窗口 \"nope\"");

    write(r#"{"sessions":{"solo":{"port":9555}}}"#);
    assert_eq!(resolve_port(&home, "").unwrap(), 9555);

    write(r#"{"sessions":{}}"#);
    let e = resolve_port(&home, "").unwrap_err();
    assert!(e.to_string().ends_with("中没有运行中的窗口"), "{e}");

    write(r#"{"sessions":{"zero":{"port":0}}}"#);
    assert_eq!(
        resolve_port(&home, "").unwrap_err().to_string(),
        "窗口 zero 没有 CDP 端口"
    );
    assert_eq!(
        resolve_port(&home, "zero").unwrap_err().to_string(),
        "窗口 \"zero\" 没有 CDP 端口"
    );

    write(r#"{"sessions":null}"#);
    assert!(resolve_port(&home, "").is_err());

    write("not json");
    assert!(
        resolve_port(&home, "w1")
            .unwrap_err()
            .to_string()
            .starts_with("解析 runtime.json 失败: ")
    );

    let missing = resolve_port(&format!("{home}/missing"), "w1")
        .unwrap_err()
        .to_string();
    assert!(missing.starts_with("读取 runtime.json 失败: "), "{missing}");
    assert_eq!(
        resolve_port("  ", "w1").unwrap_err().to_string(),
        "需要 --home"
    );

    std::fs::remove_dir_all(&dir).unwrap();
}

// ---------- 4. CDP 客户端 ----------

#[tokio::test]
async fn cdp_client_with_fake_server() {
    let last_eval: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let le = last_eval.clone();
    let srv = fake_cdp(move |method, params| match method {
        "Target.attachToTarget" => Ok(json!({"sessionId": "S1"})),
        "Target.createTarget" => Ok(json!({"targetId": "T1"})),
        "Runtime.evaluate" => {
            *le.lock().unwrap() = params["expression"].as_str().unwrap_or("").to_string();
            Ok(json!({"result": {"type": "string", "value": "pong"}}))
        }
        "Boom" => Err((-32000, "cdp error -1: boom".to_string())),
        _ => Ok(json!({})),
    })
    .await;

    let c = Client::dial(srv.port).await.unwrap();
    let tid = c.create_target("about:blank").await.unwrap();
    assert_eq!(tid, "T1");
    let sid = c.attach(&tid).await.unwrap();
    assert_eq!(sid, "S1");
    let v = c.eval(&sid, "1+1").await.unwrap();
    assert_eq!(v, json!("pong"));
    assert_eq!(*last_eval.lock().unwrap(), "1+1");
    let err = c.call("Boom", None, &sid).await.unwrap_err();
    assert!(err.to_string().contains("boom"), "{err}");
    assert_eq!(err.to_string(), "cdp error -32000: cdp error -1: boom");
    assert!(matches!(err, ClientError::Cdp(_)));
    // 出错之后连接仍可用，且 id 递增不会串号。
    assert_eq!(c.eval(&sid, "1+1").await.unwrap(), json!("pong"));
    // 未知方法默认返回 {}。
    assert_eq!(c.call("Other", None, "").await.unwrap(), json!({}));
    c.close();
    c.close(); // 可重复调用
    assert!(matches!(
        c.call("Other", None, "").await,
        Err(ClientError::Closed)
    ));
}

#[tokio::test]
async fn cdp_eval_exception_and_params() {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    let srv = fake_cdp(move |method, params| match method {
        "Runtime.evaluate" => {
            s.lock().unwrap().push(params.clone());
            let expr = params["expression"].as_str().unwrap_or("");
            if expr == "throw" {
                Ok(json!({"result": {"type": "object"},
                    "exceptionDetails": {"text": "Uncaught", "exception": {"description": "Error: boom"}}}))
            } else if expr == "throw-nodesc" {
                Ok(json!({"result": {},
                    "exceptionDetails": {"text": "Uncaught (plain)"}}))
            } else if expr == "undef" {
                Ok(json!({"result": {"type": "undefined"}}))
            } else {
                Ok(json!({"result": {"type": "object", "value": {"a": 1}}}))
            }
        }
        "Target.createTarget" => Ok(json!({"targetId": ""})),
        "Target.attachToTarget" => Ok(json!({"result": {}})),
        _ => Ok(json!({})),
    })
    .await;
    let c = Client::dial(srv.port).await.unwrap();
    let v = c.eval("S1", "obj").await.unwrap();
    assert_eq!(v, json!({"a": 1}));
    {
        let g = seen.lock().unwrap();
        assert_eq!(g[0]["returnByValue"], true);
        assert_eq!(g[0]["awaitPromise"], true);
        assert_eq!(g[0]["userGesture"], true);
        assert_eq!(g[0]["expression"], "obj");
    }
    let e = c.eval("S1", "throw").await.unwrap_err();
    assert_eq!(e.to_string(), "JS 异常: Error: boom");
    let e = c.eval("S1", "throw-nodesc").await.unwrap_err();
    assert_eq!(e.to_string(), "JS 异常: Uncaught (plain)");
    assert_eq!(c.eval("S1", "undef").await.unwrap(), Value::Null);
    assert_eq!(
        c.create_target("x").await.unwrap_err(),
        ClientError::MissingTargetId
    );
    assert_eq!(
        c.attach("T").await.unwrap_err(),
        ClientError::MissingSessionId
    );
}

#[tokio::test]
async fn cdp_version_endpoint_failures() {
    // 非 200
    let (port, t) = raw_http("500 Internal Server Error", "oops").await;
    let e = ws_url_from_port(port).await.unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("端口 {port} 的 /json/version 返回 HTTP 500")
    );
    t.abort();
    // 非 JSON
    let (port, t) = raw_http("200 OK", "not-json").await;
    let e = ws_url_from_port(port).await.unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("端口 {port} 的 /json/version 不是合法 CDP 响应")
    );
    t.abort();
    // 缺 ws 地址
    let (port, t) = raw_http("200 OK", r#"{"Browser":"fake"}"#).await;
    let e = ws_url_from_port(port).await.unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("端口 {port} 的 /json/version 不是合法 CDP 响应")
    );
    t.abort();
    // 非法端口
    assert_eq!(
        ws_url_from_port(0).await.unwrap_err().to_string(),
        "无效的 CDP 端口: 0"
    );
    assert_eq!(
        ws_url_from_port(70000).await.unwrap_err().to_string(),
        "无效的 CDP 端口: 70000"
    );
    // 端口上没有服务 → "端口 N 上没有 CDP: ..."
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let free = l.local_addr().unwrap().port();
    drop(l);
    let e = ws_url_from_port(i32::from(free))
        .await
        .unwrap_err()
        .to_string();
    assert!(e.starts_with(&format!("端口 {free} 上没有 CDP: ")), "{e}");
    // 有效响应：字段改名 webSocketDebuggerUrl。
    let srv = fake_cdp(|_, _| Ok(json!({}))).await;
    let ws = ws_url_from_port(srv.port).await.unwrap();
    assert_eq!(
        ws,
        format!("ws://127.0.0.1:{}/devtools/browser/fake", srv.port)
    );
    // WebSocket 握手失败：/json/version 先返回一个连不上的 ws 地址（与 Go 同序：
    // 先取版本端点再拨 WebSocket）→ "连 CDP WebSocket 失败 (HTTP 0): ..."。
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tmp = listener.local_addr().unwrap().port();
    drop(listener);
    let bad_ws = format!("ws://127.0.0.1:{tmp}/devtools/browser/x");
    let (port, t) = raw_ws_version(&bad_ws).await;
    let e = Client::dial(port).await.err().unwrap();
    assert!(e.to_string().contains("连 CDP WebSocket 失败"), "{e}");
    t.abort();
}

// ---------- 5. Probe 解析 ----------

struct FakeEvaluator {
    last_expr: Mutex<String>,
    reply: Result<Value, String>,
}

impl FakeEvaluator {
    fn ok(reply: Value) -> Self {
        Self {
            last_expr: Mutex::new(String::new()),
            reply: Ok(reply),
        }
    }
}

impl Evaluator for FakeEvaluator {
    fn eval<'a>(
        &'a self,
        _session_id: &'a str,
        expr: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send + 'a>>
    {
        *self.last_expr.lock().unwrap() = expr.to_string();
        let reply = self.reply.clone();
        Box::pin(async move { reply })
    }
}

#[tokio::test]
async fn probe_parses_result() {
    let fe = FakeEvaluator::ok(json!({
        "items": [
            {"id": "native.functions", "ok": true, "detail": "ok"},
            {"id": "webgl.platform", "ok": false, "detail": "bad"}
        ],
        "context": {"url": "http://127.0.0.1/"},
        "limits": ["x"]
    }));
    let (items, pctx, limits) = probe(Some(&fe), "S1").await.unwrap();
    assert_eq!(*fe.last_expr.lock().unwrap(), probe_script());
    assert_eq!(items.len(), 2);
    assert!(items[0].ok);
    assert!(!items[1].ok);
    assert!(pctx.is_some());
    assert_eq!(limits.len(), 1);
    assert_eq!(
        summarize(&items),
        Summary {
            total: 2,
            green: 1,
            red: 1
        }
    );

    let bad = FakeEvaluator::ok(json!("not json as object"));
    assert!(matches!(
        probe(Some(&bad), "S1").await,
        Err(ProbeError::Parse(_))
    ));
    let empty = FakeEvaluator::ok(json!({"items": []}));
    assert!(matches!(
        probe(Some(&empty), "S1").await,
        Err(ProbeError::NoItems)
    ));
    let empty = FakeEvaluator::ok(json!({"items": []}));
    assert_eq!(
        probe(Some(&empty), "S1").await.unwrap_err().to_string(),
        "探针结果没有 items"
    );
    // limits/context 缺失时按空值。
    let minimal = FakeEvaluator::ok(json!({"items": [{"id": "a", "ok": true, "detail": "d"}]}));
    let (items, pctx, limits) = probe(Some(&minimal), "S1").await.unwrap();
    assert_eq!(items.len(), 1);
    assert!(pctx.is_none());
    assert!(limits.is_empty());
    // undefined → 没有返回结果
    let undef = FakeEvaluator::ok(Value::Null);
    assert_eq!(
        probe(Some(&undef), "S1").await.unwrap_err().to_string(),
        "探针脚本没有返回结果"
    );
    // nil evaluator
    assert_eq!(
        probe(None, "S1").await.unwrap_err().to_string(),
        "detectprobe: nil Evaluator"
    );
    // eval 失败
    let err = FakeEvaluator {
        last_expr: Mutex::new(String::new()),
        reply: Err("pipe closed".into()),
    };
    assert_eq!(
        probe(Some(&err), "S1").await.unwrap_err().to_string(),
        "运行探针脚本失败: pipe closed"
    );
}

// ---------- 6. Run 端到端（假 CDP） ----------

#[tokio::test]
async fn run_end_to_end_with_fake_cdp() {
    let closed_target: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let probe_url: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let eval_probe: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let probe_page_url: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let ct = closed_target.clone();
    let pu = probe_url.clone();
    let ep = eval_probe.clone();
    let ppu = probe_page_url.clone();
    let srv = fake_cdp(move |method, params| {
        match method {
            "Target.createTarget" => {
                // Go 测试里 probeURL 一个变量同时被 createTarget 与 evaluate 读取；
                // Rust 闭包不能同时借用两次，用两个 Arc 存同一个值。
                let url = params["url"].as_str().unwrap_or("").to_string();
                *pu.lock().unwrap() = url.clone();
                *ppu.lock().unwrap() = url;
                Ok(json!({"targetId": "T1"}))
            }
            "Target.attachToTarget" => {
                assert_eq!(params["targetId"], "T1");
                assert_eq!(params["flatten"], true);
                Ok(json!({"sessionId": "S1"}))
            }
            "Target.closeTarget" => {
                *ct.lock().unwrap() = params["targetId"].as_str().unwrap_or("").to_string();
                Ok(json!({"success": true}))
            }
            "Runtime.evaluate" => {
                let expr = params["expression"].as_str().unwrap_or("");
                // 先克隆并释放 ppu 锁：同一回调线程随后还会取它，重复加锁会自锁。
                let page = ppu.lock().unwrap().clone();
                if expr.contains("location.href") && expr.contains("readyState") {
                    return Ok(
                        json!({"result": {"type": "string", "value": format!("{page}|complete")}}),
                    );
                }
                *ep.lock().unwrap() = expr.to_string();
                Ok(json!({"result": {"type": "object", "value": {
                    "items": [
                        {"id": "native.functions", "ok": true, "detail": "ok"},
                        {"id": "webgl.platform", "ok": false, "detail": "bad"}
                    ],
                    "context": {"url": page},
                    "limits": ["limit"]
                }}}))
            }
            _ => Ok(json!({})),
        }
    })
    .await;

    let started = std::time::Instant::now();
    let rep = tokio::time::timeout(Duration::from_secs(5), run(srv.port))
        .await
        .expect("run timed out")
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(rep.tool, "detectprobe");
    assert_eq!(rep.port, srv.port);
    assert_eq!(rep.target_id, "T1");
    assert_eq!(
        rep.summary,
        Summary {
            total: 2,
            green: 1,
            red: 1
        }
    );
    assert_eq!(rep.limits, vec!["limit".to_string()]);
    assert_eq!(*eval_probe.lock().unwrap(), probe_script());
    assert_eq!(*closed_target.lock().unwrap(), "T1");

    let page_url = probe_url.lock().unwrap().clone();
    assert!(page_url.starts_with("http://127.0.0.1:"), "{page_url}");
    assert!(page_url.ends_with('/'), "{page_url}");
    assert_eq!(rep.url, page_url);
    // 已知差异：Go 的 shutdown 是 defer，Run 返回后探针页仍存活到调用方退出；
    // Rust 版在 Run 返回前就落掉 ProbePage，所以这里不能再用 page_url 回访。
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    // startedAt 是 UTC RFC3339（秒精度），形如 2026-12-21T04:05:06Z。
    assert!(rep.started_at.ends_with('Z'), "{}", rep.started_at);
    assert_eq!(rep.started_at.len(), 20, "{}", rep.started_at);
    assert!(rep.started_at.as_bytes()[4] == b'-' && rep.started_at.as_bytes()[10] == b'T');
    assert!(rep.duration_ms >= 0);
    // 探针页服务已随 Run 退出而停止。
    let after = http
        .get(&page_url)
        .timeout(Duration::from_millis(500))
        .send()
        .await;
    assert!(after.is_err(), "probe page should be shut down after run");

    // 报告 JSON 的端口为数字、字段名 camelCase。
    let v = serde_json::to_value(&rep).unwrap();
    assert_eq!(v["port"], srv.port);
    assert_eq!(v["targetId"], "T1");
    assert_eq!(v["summary"]["red"], 1);
    assert_eq!(v["context"]["url"], v["url"]);
}

/// 探针页确实是本地临时 HTTP 服务：根路径 200 + 固定 HTML + 头；其余路径 404。
#[tokio::test]
async fn probe_page_serves_html() {
    let page = whorl_detectprobe::run::ProbePage::start().await.unwrap();
    let url = page.url.clone();
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    assert!(url.ends_with('/'), "{url}");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let r = http.get(&url).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(
        r.headers()["content-type"].to_str().unwrap(),
        "text/html; charset=utf-8"
    );
    assert_eq!(r.headers()["cache-control"].to_str().unwrap(), "no-store");
    assert_eq!(r.text().await.unwrap(), PROBE_PAGE_HTML);
    for resource in ["probe.js", "snapshot.js", "worker.js", "worklet.js"] {
        let response = http
            .get(format!("{url}whorl-context/{resource}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 200, "{resource}");
        assert_eq!(
            response.headers()["content-type"],
            "text/javascript; charset=utf-8",
            "{resource}"
        );
        assert_eq!(
            response.headers()["cache-control"],
            "no-store",
            "{resource}"
        );
    }
    let r = http.get(format!("{url}missing")).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 404);
    assert_eq!(r.text().await.unwrap(), "404 page not found\n");
    // 监听地址只在 127.0.0.1。
    assert!(url.contains("127.0.0.1:"));
    page.shutdown();
    page.shutdown();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let after = http
        .get(&url)
        .timeout(Duration::from_millis(500))
        .send()
        .await;
    assert!(after.is_err(), "probe page should be shut down");
}

#[tokio::test]
async fn probe_page_serves_client_hints_and_cross_origin_iframe() {
    let page = whorl_detectprobe::run::ProbePage::start().await.unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    // 1) Root page advertises Accept-CH & Critical-CH for high-entropy client hints.
    let root = http.get(&page.url).send().await.unwrap();
    assert_eq!(root.status().as_u16(), 200);
    let accept_ch = root.headers()["accept-ch"].to_str().unwrap();
    assert!(
        accept_ch.contains("Sec-CH-UA-Platform-Version"),
        "{accept_ch}"
    );
    assert!(
        accept_ch.contains("Sec-CH-UA-Full-Version-List"),
        "{accept_ch}"
    );
    assert!(root.headers().contains_key("critical-ch"));

    // 2) /whorl-context/headers echoes and captures Sec-CH-UA-* headers.
    let hdr_resp = http
        .get(format!("{}whorl-context/headers", page.url))
        .header("User-Agent", "Mozilla/5.0 Chrome/159.0.0.0")
        .header("Accept-Language", "en-US,en;q=0.9")
        .header(
            "Sec-CH-UA",
            r#""Chromium";v="159", "Google Chrome";v="159""#,
        )
        .header("Sec-CH-UA-Mobile", "?0")
        .header("Sec-CH-UA-Platform", r#""Windows""#)
        .header("Sec-CH-UA-Platform-Version", r#""15.0.0""#)
        .header("Sec-CH-UA-Arch", r#""x86""#)
        .header("Sec-CH-UA-Model", r#""""#)
        .header(
            "Sec-CH-UA-Full-Version-List",
            r#""Chromium";v="159.0.8154.113""#,
        )
        .send()
        .await
        .unwrap();
    assert_eq!(hdr_resp.status().as_u16(), 200);
    let body: Value = hdr_resp.json().await.unwrap();
    assert_eq!(body["secChUaPlatform"], r#""Windows""#);
    assert_eq!(body["secChUaPlatformVersion"], r#""15.0.0""#);
    assert_eq!(body["secChUaArch"], r#""x86""#);
    assert_eq!(body["secChUaMobile"], "?0");
    let captured = page.captured_client_hints().expect("headers captured");
    assert_eq!(captured.sec_ch_ua_platform.as_deref(), Some(r#""Windows""#));

    // 3) /whorl-context/meta.json points to a distinct loopback origin/port for cross-origin iframe.
    let meta: Value = http
        .get(format!("{}whorl-context/meta.json", page.url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let cross_url = meta["crossOriginFrameUrl"].as_str().unwrap();
    assert_eq!(cross_url, page.cross_origin_url);
    assert!(
        !cross_url.starts_with(&page.url),
        "must use a different port/origin"
    );
    let frame_resp = http
        .get(format!("{cross_url}?token=abc123"))
        .send()
        .await
        .unwrap();
    assert_eq!(frame_resp.status().as_u16(), 200);
    let html = frame_resp.text().await.unwrap();
    assert!(html.contains("__detectprobe_xorigin"));
    assert!(html.contains("webgl2"));

    page.shutdown();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        http.get(cross_url)
            .timeout(Duration::from_millis(500))
            .send()
            .await
            .is_err(),
        "cross-origin server should shut down with ProbePage"
    );
}

#[tokio::test]
async fn run_retries_attach_and_waits_for_page() {
    let attach_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ready_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let closed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let a = attach_calls.clone();
    let r = ready_calls.clone();
    let c = closed.clone();
    let srv = fake_cdp(move |method, _params| match method {
        "Target.createTarget" => Ok(json!({"targetId": "T9"})),
        "Target.attachToTarget" => {
            // 前两次报 target not found，第三次成功。
            if a.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                Err((-32000, "No target with given id found".into()))
            } else {
                Ok(json!({"sessionId": "S9"}))
            }
        }
        "Runtime.evaluate" => {
            let expr = _params["expression"].as_str().unwrap_or("");
            if expr.contains("readyState") {
                let n = r.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let val = match n {
                    0 => "about:blank|complete".to_string(),
                    1 => "http://127.0.0.1:1/|loading".to_string(),
                    _ => "http://127.0.0.1:1/|complete".to_string(),
                };
                return Ok(json!({"result": {"type": "string", "value": val}}));
            }
            Ok(json!({"result": {"value": {
                "items": [{"id": "a", "ok": true, "detail": "d"}],
                "context": {},
                "limits": []
            }}}))
        }
        "Target.closeTarget" => {
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(json!({"success": true}))
        }
        _ => Ok(json!({})),
    })
    .await;
    let rep = tokio::time::timeout(Duration::from_secs(8), run(srv.port))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rep.target_id, "T9");
    assert_eq!(rep.summary.total, 1);
    assert!(rep.limits.is_empty());
    assert_eq!(attach_calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert_eq!(ready_calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert!(rep.context.is_some());
    // 测试结束时 closeTarget 一定已发出。
    let mut ok = false;
    for _ in 0..50 {
        if closed.load(std::sync::atomic::Ordering::SeqCst) == 1 {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(ok, "closeTarget not sent");
}

#[tokio::test]
async fn run_error_paths() {
    // 无效端口：不触网。
    let e = run(0).await.err().unwrap();
    assert_eq!(e.to_string(), "无效的 CDP 端口: 0");
    assert!(matches!(e, RunError::InvalidPort(0)));
    assert_eq!(
        run(65536).await.err().unwrap().to_string(),
        "无效的 CDP 端口: 65536"
    );

    // createTarget 失败 → "创建探针页失败: cdp error ..."。
    let srv = fake_cdp(|method, _| match method {
        "Target.createTarget" => Err((-32000, "cannot create".into())),
        _ => Ok(json!({})),
    })
    .await;
    let e = run(srv.port).await.err().unwrap();
    assert_eq!(
        e.to_string(),
        "创建探针页失败: cdp error -32000: cannot create"
    );
    assert!(matches!(e, RunError::CreateTarget { .. }));

    // attach 持续失败且 ctx 超时 → "attach 探针页失败: context deadline exceeded"。
    let srv = fake_cdp(|method, _| match method {
        "Target.createTarget" => Ok(json!({"targetId": "T1"})),
        "Target.attachToTarget" => Err((-32000, "No target".into())),
        _ => Ok(json!({})),
    })
    .await;
    let t0 = std::time::Instant::now();
    let e = run_with_timeout(srv.port, Duration::from_millis(300))
        .await
        .err()
        .unwrap();
    assert_eq!(
        e.to_string(),
        "attach 探针页失败: context deadline exceeded"
    );
    assert!(t0.elapsed() < Duration::from_secs(4), "{:?}", t0.elapsed());

    // 页面始终 about:blank → 就绪超时（无 lastErr 分支）。把 ready 等待打到 ctx 超时，
    // 用短超时覆盖有 lastErr / 无 lastErr 两路分支的成本太高，这里只验证 ctx 超时文案。
    let srv = fake_cdp(|method, params| match method {
        "Target.createTarget" => Ok(json!({"targetId": "T1"})),
        "Target.attachToTarget" => Ok(json!({"sessionId": "S1"})),
        "Runtime.evaluate" => {
            let expr = params["expression"].as_str().unwrap_or("");
            if expr.contains("readyState") {
                Ok(json!({"result": {"type": "string", "value": "about:blank|complete"}}))
            } else {
                Ok(json!({}))
            }
        }
        _ => Ok(json!({})),
    })
    .await;
    let e = run_with_timeout(srv.port, Duration::from_millis(300))
        .await
        .err()
        .unwrap();
    assert_eq!(
        e.to_string(),
        "等待探针页就绪超时: context deadline exceeded"
    );
    assert!(matches!(e, RunError::ReadyTimeout { .. }));

    // 探针返回 undefined（value 缺失）→ 透传 Probe 错误。
    let srv = fake_cdp(|method, params| match method {
        "Target.createTarget" => Ok(json!({"targetId": "T1"})),
        "Target.attachToTarget" => Ok(json!({"sessionId": "S1"})),
        "Runtime.evaluate" => {
            let expr = params["expression"].as_str().unwrap_or("");
            if expr.contains("readyState") {
                Ok(json!({"result": {"type": "string",
                    "value": "http://127.0.0.1:9/|complete"}}))
            } else {
                Ok(json!({"result": {"type": "undefined"}}))
            }
        }
        _ => Ok(json!({})),
    })
    .await;
    let e = run(srv.port).await.err().unwrap();
    assert_eq!(e.to_string(), "探针脚本没有返回结果");
    assert!(matches!(e, RunError::Probe(ProbeError::EmptyResult)));

    // JS 异常 → "运行探针脚本失败: JS 异常: ..."。
    let srv = fake_cdp(|method, params| match method {
        "Target.createTarget" => Ok(json!({"targetId": "T1"})),
        "Target.attachToTarget" => Ok(json!({"sessionId": "S1"})),
        "Runtime.evaluate" => {
            let expr = params["expression"].as_str().unwrap_or("");
            if expr.contains("readyState") {
                Ok(json!({"result": {"type": "string",
                    "value": "http://127.0.0.1:9/|complete"}}))
            } else {
                Ok(json!({"exceptionDetails": {"text": "Uncaught",
                    "exception": {"description": "TypeError: x is not a function"}}}))
            }
        }
        _ => Ok(json!({})),
    })
    .await;
    let e = run(srv.port).await.err().unwrap();
    assert_eq!(
        e.to_string(),
        "运行探针脚本失败: JS 异常: TypeError: x is not a function"
    );

    // 探针结果 items 为空 → "探针结果没有 items"。
    let srv = fake_cdp(|method, params| match method {
        "Target.createTarget" => Ok(json!({"targetId": "T1"})),
        "Target.attachToTarget" => Ok(json!({"sessionId": "S1"})),
        "Runtime.evaluate" => {
            let expr = params["expression"].as_str().unwrap_or("");
            if expr.contains("readyState") {
                Ok(json!({"result": {"type": "string",
                    "value": "http://127.0.0.1:9/|complete"}}))
            } else {
                Ok(json!({"result": {"value": {"items": []}}}))
            }
        }
        _ => Ok(json!({})),
    })
    .await;
    let e = run(srv.port).await.err().unwrap();
    assert_eq!(e.to_string(), "探针结果没有 items");
}

/// 真实 Chromium 的端到端用例：默认忽略（需要一个已启动的 CDP 端点）。
/// 手动跑：把 vendor/ 内核加 `--remote-debugging-port=<端口>` 起起来，
/// 设置 `WHORL_CDP_PORT=<该端口>` 后
/// `cargo test -p whorl-detectprobe -- --ignored`。
#[tokio::test]
#[ignore = "需要运行中的真实 Chromium CDP 端点：设 WHORL_CDP_PORT 指向它（vendor/ 内核加 --remote-debugging-port 即可）"]
async fn real_browser_run() {
    let port: i32 = std::env::var("WHORL_CDP_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(9222);
    let rep = run(port).await.unwrap();
    assert_eq!(rep.tool, "detectprobe");
    assert!(!rep.items.is_empty());
}
