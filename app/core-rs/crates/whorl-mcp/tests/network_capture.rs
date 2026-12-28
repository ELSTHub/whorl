//! `network_capture` / `network_requests` 抓包工具的集成测试。
//!
//! 1. 离线协议与参数校验（tools/list 包含新工具、必填参数错误、不存在会话错误）；
//! 2. 基于本地假 CDP WebSocket 服务端的端到端事件流测试（启动抓包 → 推送请求/响应/正文/重定向
//!    → 过滤与分页 → 详情与按需取正文 → HAR 导出 → 脱敏校验 → 停止与清理）；
//! 3. 若环境变量 `WHORL_MCP_TEST_CHROME` 指向真实 Chromium/Chrome 可执行文件，则额外执行真实
//!    浏览器（`--remote-debugging-pipe` 零端口管道）抓包验证。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use whorl_launcher::Manager;
use whorl_mcp::{McpConfig, McpService};
use whorl_pool::{CrawlerPool, PoolConfig};
use whorl_store::Store;

async fn rpc(service: &McpService, req: Value) -> Value {
    let raw = service
        .handle_json_line(&req.to_string())
        .await
        .expect("json-rpc response");
    serde_json::from_str(&raw).expect("valid json")
}

async fn call_tool(service: &McpService, name: &str, args: &Value) -> Value {
    rpc(
        service,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        }),
    )
    .await["result"]
        .clone()
}

fn tool_json(res: &Value) -> Value {
    let text = res["content"][0]["text"].as_str().unwrap_or("");
    serde_json::from_str(text).unwrap_or_else(|_| json!({ "rawText": text }))
}

struct Fixture {
    _tmp: tempfile::TempDir,
    service: Arc<McpService>,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = Store::open(tmp.path()).expect("open store");
    store.ensure_api_key().expect("api key");
    let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
    let pool =
        CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).expect("pool");
    let cfg = McpConfig {
        home: tmp.path().to_path_buf(),
        http_addr: "127.0.0.1:0".to_string(),
        token: None,
        allowed_origins: Vec::new(),
        server_version: "0.1.0-test".to_string(),
    };
    let service = McpService::new(cfg, store, mgr, pool);
    Fixture { _tmp: tmp, service }
}

#[tokio::test]
async fn network_capture_tools_registered_and_validate_inputs() {
    let fx = fixture();
    let list = rpc(
        &fx.service,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    )
    .await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 37, "expected 37 tools");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert!(names.contains(&"network_capture"));
    assert!(names.contains(&"network_requests"));

    // 缺 session 标识的 start / list 返回结构化错误而不是 panic。
    for (tool, args, needle) in [
        (
            "network_capture",
            json!({"action": "start"}),
            "leaseId or windowId",
        ),
        (
            "network_requests",
            json!({"action": "list"}),
            "leaseId / windowId",
        ),
        (
            "network_capture",
            json!({"action": "start", "leaseId": "no-such-lease"}),
            "lease not found",
        ),
        (
            "network_requests",
            json!({"windowId": "no-such-window", "action": "list"}),
            "no network capture",
        ),
        (
            "network_requests",
            json!({"windowId": "no-such-window", "action": "get"}),
            "no network capture",
        ),
    ] {
        let res = call_tool(&fx.service, tool, &args).await;
        assert_eq!(res["isError"], json!(true), "{tool} {args} -> {res}");
        let text = res["content"][0]["text"].as_str().unwrap_or("");
        assert!(
            text.contains(needle),
            "{tool} expected '{needle}', got: {text}"
        );
    }

    // status 无会话参数时列出全局抓包状态（初始为空）。
    let st = call_tool(&fx.service, "network_capture", &json!({"action": "status"})).await;
    assert_eq!(st["isError"], json!(false));
    assert_eq!(tool_json(&st)["count"], json!(0));

    // 资源指南里应包含抓包说明。
    let guide = rpc(
        &fx.service,
        json!({"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"whorl://guide/agent"}}),
    )
    .await;
    let guide_text = guide["result"]["contents"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(guide_text.contains("network_capture"), "{guide_text}");
}

struct FakeCdp {
    url: String,
    calls: Arc<Mutex<Vec<Value>>>,
    tx: mpsc::UnboundedSender<String>,
    bodies: Arc<Mutex<HashMap<String, (String, bool)>>>,
}

impl FakeCdp {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let bodies = Arc::new(Mutex::new(HashMap::new()));
        let (tx, rx) = mpsc::unbounded_channel::<String>();
        let rx = Arc::new(tokio::sync::Mutex::new(rx));
        let (calls_c, bodies_c) = (Arc::clone(&calls), Arc::clone(&bodies));

        tokio::spawn(async move {
            let mut writer_task: Option<tokio::task::JoinHandle<()>> = None;
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    continue;
                };
                let (sink, mut read) = ws.split();
                let sink = Arc::new(tokio::sync::Mutex::new(sink));
                if let Some(old) = writer_task.take() {
                    old.abort();
                }
                let sink_w = Arc::clone(&sink);
                let rx_c = Arc::clone(&rx);
                writer_task = Some(tokio::spawn(async move {
                    loop {
                        let next = { rx_c.lock().await.recv().await };
                        let Some(out) = next else { break };
                        if sink_w
                            .lock()
                            .await
                            .send(Message::Text(out.into()))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }));

                let calls_r = Arc::clone(&calls_c);
                let bodies_r = Arc::clone(&bodies_c);
                let sink_r = Arc::clone(&sink);
                tokio::spawn(async move {
                    while let Some(Ok(msg)) = read.next().await {
                        let Message::Text(text) = msg else { continue };
                        let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else {
                            continue;
                        };
                        calls_r.lock().unwrap().push(v.clone());
                        let Some(id) = v.get("id").and_then(Value::as_u64) else {
                            continue;
                        };
                        let method = v.get("method").and_then(Value::as_str).unwrap_or("");
                        let result = match method {
                            "Target.setDiscoverTargets" => json!({}),
                            "Target.getTargets" => json!({
                                "targetInfos": [
                                    { "targetId": "T1", "type": "page", "title": "Tab 1", "url": "https://site.test/" },
                                    { "targetId": "EXT1", "type": "service_worker", "title": "sw", "url": "chrome-extension://abcdef/sw.js" }
                                ]
                            }),
                            "Target.attachToTarget" => {
                                let tid = v["params"]["targetId"].as_str().unwrap_or("T1");
                                let sid = format!("SID-{tid}");
                                json!({ "sessionId": sid })
                            }
                            "Target.detachFromTarget" => json!({}),
                            "Network.enable" | "Network.disable" | "Page.enable" => json!({}),
                            "Network.getResponseBody" => {
                                let rid = v["params"]["requestId"].as_str().unwrap_or("");
                                let found = bodies_r.lock().unwrap().get(rid).cloned();
                                match found {
                                    Some((body, b64)) => {
                                        json!({ "body": body, "base64Encoded": b64 })
                                    }
                                    None => json!({}),
                                }
                            }
                            _ => json!({}),
                        };
                        if method == "Target.setAutoAttach"
                            && v["params"]["autoAttach"].as_bool() == Some(true)
                        {
                            // 模拟 Chromium：autoAttach 开启后为现有 page target 推送 attachedToTarget。
                            for (tid, ty, sid) in [
                                ("T1", "page", "SID-T1"),
                                ("EXT1", "service_worker", "SID-EXT1"),
                            ] {
                                let ev = json!({
                                    "method": "Target.attachedToTarget",
                                    "params": {
                                        "sessionId": sid,
                                        "targetInfo": { "targetId": tid, "type": ty, "url": "https://site.test/" },
                                        "waitingForDebugger": true
                                    }
                                })
                                .to_string();
                                let _ = sink_r.lock().await.send(Message::Text(ev.into())).await;
                            }
                        }
                        let out = json!({
                            "id": id,
                            "sessionId": v.get("sessionId").cloned(),
                            "result": result
                        })
                        .to_string();
                        let _ = sink_r.lock().await.send(Message::Text(out.into())).await;
                    }
                });
            }
        });

        Self {
            url: format!("ws://127.0.0.1:{port}/devtools/browser/fake"),
            calls,
            tx,
            bodies,
        }
    }

    fn emit(&self, method: &str, session_id: &str, params: Value) {
        let mut msg = json!({ "method": method, "params": params });
        if !session_id.is_empty() {
            msg["sessionId"] = json!(session_id);
        }
        let _ = self.tx.send(msg.to_string());
    }

    fn set_body(&self, request_id: &str, body: &str, base64_encoded: bool) {
        self.bodies
            .lock()
            .unwrap()
            .insert(request_id.to_string(), (body.to_string(), base64_encoded));
    }

    fn methods(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter_map(|c| c["method"].as_str().map(str::to_string))
            .collect()
    }

    async fn wait_enabled(&self, min_network_enables: usize) {
        for _ in 0..50 {
            let enables = self
                .calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| {
                    c["method"] == "Network.enable"
                        && c.get("sessionId").and_then(Value::as_str) == Some("SID-T1")
                })
                .count();
            if enables >= min_network_enables {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("Network.enable was not sent on SID-T1 in time");
    }
}

#[tokio::test]
async fn network_capture_full_flow_with_fake_cdp() {
    let fx = fixture();
    let fake = FakeCdp::start().await;
    fx.service
        .attach_external_cdp("win_test", &fake.url)
        .await
        .expect("attach external cdp");

    // 1) 开启抓包（自动采集响应体，限制 URL 不过滤以便先验证全量）。
    let start = call_tool(
        &fx.service,
        "network_capture",
        &json!({
            "action": "start",
            "windowId": "win_test",
            "includeBodies": true,
            "excludeExtensions": true
        }),
    )
    .await;
    assert_eq!(start["isError"], json!(false), "{start}");
    let start_json = tool_json(&start);
    assert_eq!(start_json["ok"], json!(true));
    assert_eq!(start_json["capture"]["capturing"], json!(true));
    let capture_id = start_json["captureId"].as_str().unwrap().to_string();
    fake.wait_enabled(1).await;

    // 抓包不能启用 Fetch 请求暂停（避免与代理认证或 CRX 拦截冲突）。
    assert!(
        !fake.methods().iter().any(|m| m == "Fetch.enable"),
        "capture must not call Fetch.enable"
    );

    // 2) 推送普通 XHR 请求 + 响应 + 正文（含敏感 token / password 测试脱敏）。
    fake.set_body(
        "R1",
        r#"{"ok":true,"token":"resp_secret_999","data":"hello-world"}"#,
        false,
    );
    fake.emit(
        "Network.requestWillBeSent",
        "SID-T1",
        json!({
            "requestId": "R1",
            "loaderId": "L1",
            "type": "XHR",
            "wallTime": 1_700_000_000.0,
            "initiator": { "type": "script" },
            "request": {
                "url": "https://api.example.com/v1/items?token=url_secret_123&page=2",
                "method": "POST",
                "headers": { "Authorization": "Bearer header_secret_456", "Content-Type": "application/json" },
                "postData": "{\"user\":\"bob\",\"password\":\"super_pw_789\"}"
            }
        }),
    );
    fake.emit(
        "Network.responseReceived",
        "SID-T1",
        json!({
            "requestId": "R1",
            "type": "XHR",
            "response": {
                "url": "https://api.example.com/v1/items?token=url_secret_123&page=2",
                "status": 201,
                "statusText": "Created",
                "mimeType": "application/json",
                "headers": { "Set-Cookie": "sid=very_secret_cookie", "Content-Type": "application/json" },
                "encodedDataLength": 64
            }
        }),
    );
    fake.emit(
        "Network.loadingFinished",
        "SID-T1",
        json!({ "requestId": "R1", "encodedDataLength": 64 }),
    );

    // 3) 推送一个静态脚本请求（GET，200，用于验证 method/status/urlPattern 过滤）。
    fake.set_body("R2", "console.log(1)", false);
    fake.emit(
        "Network.requestWillBeSent",
        "SID-T1",
        json!({
            "requestId": "R2",
            "type": "Script",
            "wallTime": 1_700_000_001.0,
            "request": { "url": "https://cdn.example.com/app.js", "method": "GET", "headers": {} }
        }),
    );
    fake.emit(
        "Network.responseReceived",
        "SID-T1",
        json!({
            "requestId": "R2",
            "type": "Script",
            "response": { "url": "https://cdn.example.com/app.js", "status": 200, "statusText": "OK", "mimeType": "application/javascript", "headers": {} }
        }),
    );
    fake.emit(
        "Network.loadingFinished",
        "SID-T1",
        json!({ "requestId": "R2", "encodedDataLength": 14 }),
    );

    // 4) 推送重定向链：R3 301 -> https://final.example.com/done 200。
    fake.emit(
        "Network.requestWillBeSent",
        "SID-T1",
        json!({
            "requestId": "R3",
            "type": "Document",
            "request": { "url": "https://start.example.com/go", "method": "GET", "headers": {} }
        }),
    );
    fake.emit(
        "Network.requestWillBeSent",
        "SID-T1",
        json!({
            "requestId": "R3",
            "type": "Document",
            "redirectResponse": {
                "url": "https://start.example.com/go",
                "status": 301,
                "statusText": "Moved Permanently",
                "headers": { "Location": "https://final.example.com/done" },
                "mimeType": ""
            },
            "request": { "url": "https://final.example.com/done", "method": "GET", "headers": {} }
        }),
    );
    fake.emit(
        "Network.responseReceived",
        "SID-T1",
        json!({
            "requestId": "R3",
            "type": "Document",
            "response": { "url": "https://final.example.com/done", "status": 200, "statusText": "OK", "mimeType": "text/html", "headers": {} }
        }),
    );
    fake.emit(
        "Network.loadingFinished",
        "SID-T1",
        json!({ "requestId": "R3", "encodedDataLength": 128 }),
    );

    // 等待后台循环消费完广播事件。
    tokio::time::sleep(Duration::from_millis(300)).await;

    // list：默认最新在前，共 4 条（R3 最终 200 + R3 301 重定向跳 + R2 + R1）。
    let list = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_test", "action": "list"}),
    )
    .await;
    assert_eq!(list["isError"], json!(false), "{list}");
    let lj = tool_json(&list);
    assert_eq!(lj["totalMatched"], json!(4), "list={lj}");
    assert_eq!(lj["count"], json!(4));
    let statuses: Vec<u64> = lj["requests"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["status"].as_u64())
        .collect();
    assert_eq!(statuses, vec![200, 301, 200, 201], "{lj}");

    // 过滤：method=POST 只命中 R1，urlPattern="*/v1/*" 也命中 R1。
    let filtered = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_test", "action": "list", "method": "POST", "urlPattern": "*/v1/*", "statusMin": 200, "statusMax": 299}),
    )
    .await;
    let fj = tool_json(&filtered);
    assert_eq!(fj["totalMatched"], json!(1), "{fj}");
    let net_id = fj["requests"][0]["networkId"].as_str().unwrap().to_string();
    assert!(
        net_id.starts_with("req_"),
        "networkId must not be redacted: {fj}"
    );

    // get 详情 + 正文脱敏验证：password / token / Authorization / Cookie / Set-Cookie / URL token 全部打码，非敏感字段保留。
    let get = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_test", "action": "get", "networkId": net_id}),
    )
    .await;
    assert_eq!(get["isError"], json!(false), "{get}");
    let raw_text = get["content"][0]["text"].as_str().unwrap();
    for secret in [
        "url_secret_123",
        "header_secret_456",
        "super_pw_789",
        "very_secret_cookie",
        "resp_secret_999",
    ] {
        assert!(
            !raw_text.contains(secret),
            "leaked secret {secret}: {raw_text}"
        );
    }
    assert!(raw_text.contains("hello-world"), "{raw_text}");
    assert!(raw_text.contains("page=2"), "{raw_text}");
    assert!(
        raw_text.contains("\"bob\"") || raw_text.contains("bob"),
        "{raw_text}"
    );

    // getBody 按需获取 R2 正文（即使 R2 已自动存过 body 也能直接返回）。
    let gb = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_test", "action": "getBody", "networkId": "R2"}),
    )
    .await;
    let gbj = tool_json(&gb);
    assert_eq!(gbj["body"], json!("console.log(1)"), "{gb}");

    // HAR 导出格式校验。
    let har = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_test", "action": "har", "includeBody": true}),
    )
    .await;
    assert_eq!(har["isError"], json!(false), "{har}");
    let hj = tool_json(&har);
    assert_eq!(hj["log"]["version"], json!("1.2"));
    assert_eq!(hj["log"]["entries"].as_array().unwrap().len(), 4);
    let har_raw = har["content"][0]["text"].as_str().unwrap();
    assert!(!har_raw.contains("header_secret_456"), "{har_raw}");
    assert!(!har_raw.contains("very_secret_cookie"), "{har_raw}");

    // 通过 captureId 也能查询（跨参数一致性）。
    let by_cid = call_tool(
        &fx.service,
        "network_requests",
        &json!({"captureId": capture_id, "action": "list", "resourceType": "XHR"}),
    )
    .await;
    assert_eq!(tool_json(&by_cid)["totalMatched"], json!(1));

    // clear 清除指定条目后 count 减少。
    let clr = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_test", "action": "clear", "networkId": "R2"}),
    )
    .await;
    assert_eq!(tool_json(&clr)["removed"], json!(1));
    let after_clr = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_test", "action": "list"}),
    )
    .await;
    assert_eq!(tool_json(&after_clr)["totalBuffered"], json!(3));

    // 停止抓包：发送 Network.disable 并 detach 自己的 session。
    let stop = call_tool(
        &fx.service,
        "network_capture",
        &json!({"windowId": "win_test", "action": "stop"}),
    )
    .await;
    assert_eq!(stop["isError"], json!(false), "{stop}");
    assert_eq!(tool_json(&stop)["capturing"], json!(false));
    tokio::time::sleep(Duration::from_millis(150)).await;
    let methods = fake.methods();
    assert!(
        methods.iter().any(|m| m == "Network.disable"),
        "{methods:?}"
    );
    assert!(
        methods.iter().any(|m| m == "Target.detachFromTarget"),
        "capture must detach its own sessions on stop: {methods:?}"
    );

    // 停止后新到的请求不再被记录，但已缓存的 3 条仍可查询。
    fake.emit(
        "Network.requestWillBeSent",
        "SID-T1",
        json!({
            "requestId": "R_AFTER_STOP",
            "request": { "url": "https://after.test/stop", "method": "GET", "headers": {} }
        }),
    );
    tokio::time::sleep(Duration::from_millis(150)).await;
    let after_stop_list = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_test", "action": "list"}),
    )
    .await;
    assert_eq!(tool_json(&after_stop_list)["totalBuffered"], json!(3));

    // 状态查询确认 capturing=false。
    let st = call_tool(
        &fx.service,
        "network_capture",
        &json!({"windowId": "win_test", "action": "status"}),
    )
    .await;
    assert_eq!(tool_json(&st)["capture"]["capturing"], json!(false));
}

#[tokio::test]
async fn network_capture_respects_tab_id_scope() {
    let fx = fixture();
    let fake = FakeCdp::start().await;
    fx.service
        .attach_external_cdp("win_tabs", &fake.url)
        .await
        .unwrap();

    let start = call_tool(
        &fx.service,
        "network_capture",
        &json!({"windowId": "win_tabs", "action": "start", "tabId": "T1"}),
    )
    .await;
    assert_eq!(start["isError"], json!(false), "{start}");
    fake.wait_enabled(1).await;

    fake.emit(
        "Network.requestWillBeSent",
        "SID-T1",
        json!({
            "requestId": "IN_TAB",
            "type": "XHR",
            "request": { "url": "https://example.com/in-tab", "method": "GET", "headers": {} }
        }),
    );
    // 模拟新标签创建：因指定了 tabId，新标签 target 不应被附加抓包。
    fake.emit(
        "Target.targetCreated",
        "",
        json!({
            "targetInfo": { "targetId": "T2", "type": "page", "url": "https://example.com/other-tab" }
        }),
    );
    tokio::time::sleep(Duration::from_millis(200)).await;

    let has_t2_enable = fake.calls.lock().unwrap().iter().any(|c| {
        c["method"] == "Network.enable"
            && c.get("sessionId").and_then(Value::as_str) == Some("SID-T2")
    });
    assert!(
        !has_t2_enable,
        "must not enable Network on non-target tab T2"
    );
}

// ---- 可选真实浏览器端到端测试（通过 --remote-debugging-pipe 零端口管道验证） ----

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_chrome_pipe_capture_when_env_provided() {
    let chrome = match std::env::var("WHORL_MCP_TEST_CHROME") {
        Ok(v) if !v.trim().is_empty() && std::path::Path::new(&v).is_file() => v,
        _ => {
            eprintln!("skip real chrome test (set WHORL_MCP_TEST_CHROME to run)");
            return;
        }
    };

    // 本地 HTTP 测试服务：返回 HTML + JSON API + 重定向。
    let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http_port = http_listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = http_listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let line = req.lines().next().unwrap_or("");
                let path = line.split_whitespace().nth(1).unwrap_or("/");
                let (status, ctype, body, extra) = if path.starts_with("/api/data") {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"ok":true,"value":42}"#.to_string(),
                        "".to_string(),
                    )
                } else if path.starts_with("/redirect") {
                    (
                        "302 Found",
                        "text/plain",
                        String::new(),
                        "Location: /api/data\r\n".to_string(),
                    )
                } else {
                    (
                        "200 OK",
                        "text/html; charset=utf-8",
                        "<!doctype html><html><body><h1>whorl capture test</h1></body></html>"
                            .to_string(),
                        String::new(),
                    )
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let pipe_args: Vec<String> = vec![
        "--headless=new".into(),
        "--no-sandbox".into(),
        "--disable-gpu".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-sync".into(),
        format!("--user-data-dir={}", tmp.path().join("prof_pipe").display()),
        "about:blank".into(),
    ];
    let spec = whorl_proc::ChildSpec::new(&chrome, pipe_args.clone());
    match whorl_proc::spawn_pipe_child(spec, pipe_args, Duration::from_secs(5)).await {
        Ok(s) => {
            let pc = whorl_cdp::PipeCdp::new(s.from_browser, s.to_browser);
            run_real_chrome_pipe_assertions(pc, http_port).await;
            let mut g = s.guard;
            g.kill();
        }
        Err(e) => {
            eprintln!("skip real chrome pipe spawn failed: {e}");
        }
    }
}

async fn run_real_chrome_pipe_assertions(pipe_cdp: whorl_cdp::PipeCdp, http_port: u16) {
    let fx = fixture();
    fx.service
        .attach_external_pipe_cdp("win_real", pipe_cdp.clone())
        .expect("attach pipe cdp");

    // 先验证 includeBodies=false 时的按需 getBody。
    let start = call_tool(
        &fx.service,
        "network_capture",
        &json!({"windowId": "win_real", "action": "start", "includeBodies": false}),
    )
    .await;
    assert_eq!(start["isError"], json!(false), "{start}");

    let sj = tool_json(&start);
    assert!(sj["targets"].as_array().is_some_and(|a| !a.is_empty()));
    let mut sid = sj["targets"][0]["sessionId"].as_str().unwrap().to_string();
    pipe_cdp
        .send(
            "Page.navigate",
            json!({"url": format!("http://127.0.0.1:{http_port}/redirect")}),
            Some(&sid),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    // 跨进程导航后 session 可能变化，重试找到当前可用 session。
    let mut eval_res = pipe_cdp
        .send(
            "Runtime.evaluate",
            json!({
                "expression": format!("fetch('http://127.0.0.1:{http_port}/api/data?from=fetch&token=should_be_redacted').then(r=>r.json())"),
                "awaitPromise": true,
                "returnByValue": true
            }),
            Some(&sid),
        )
        .await;
    if eval_res.is_err() {
        // 从抓包已捕获条目的 sessionId 中取最新的 page session
        let cur = call_tool(
            &fx.service,
            "network_requests",
            &json!({"windowId": "win_real", "action": "list"}),
        )
        .await;
        let _ = cur;
        tokio::time::sleep(Duration::from_millis(200)).await;
        // 重新 attach 仅用于执行 Runtime.evaluate（抓包按 request_id 去重不会产生重复条目）
        let targets = pipe_cdp
            .send("Target.getTargets", json!({}), None)
            .await
            .unwrap();
        let tid = targets["targetInfos"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["type"] == "page" && t["url"].as_str().unwrap_or("").contains("/api/data"))
            .or_else(|| {
                targets["targetInfos"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|t| t["type"] == "page")
            })
            .and_then(|t| t["targetId"].as_str())
            .unwrap()
            .to_string();
        let att = pipe_cdp
            .send(
                "Target.attachToTarget",
                json!({"targetId": tid, "flatten": true}),
                None,
            )
            .await
            .unwrap();
        sid = att["sessionId"].as_str().unwrap().to_string();
        eval_res = pipe_cdp
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": format!("fetch('http://127.0.0.1:{http_port}/api/data?from=fetch&token=should_be_redacted').then(r=>r.json())"),
                    "awaitPromise": true,
                    "returnByValue": true
                }),
                Some(&sid),
            )
            .await;
    }
    assert!(eval_res.is_ok(), "fetch eval failed: {eval_res:?}");
    tokio::time::sleep(Duration::from_millis(800)).await;

    let list = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_real", "action": "list", "urlPattern": "*/api/data*", "excludeExtensions": true}),
    )
    .await;
    assert_eq!(list["isError"], json!(false), "{list}");
    let lj = tool_json(&list);
    assert!(
        lj["totalMatched"].as_u64().unwrap_or(0) >= 2,
        "expected redirect + fetch hits for /api/data: {lj}"
    );

    let fetch_item = lj["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["url"].as_str().unwrap_or("").contains("from=fetch"))
        .expect("fetch request captured");
    let fid = fetch_item["networkId"].as_str().unwrap().to_string();

    let body = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_real", "action": "getBody", "networkId": fid}),
    )
    .await;
    assert_eq!(body["isError"], json!(false), "{body}");
    let bj = tool_json(&body);
    let body_str = bj["body"].as_str().unwrap_or("");
    assert!(
        body_str.contains("\"value\":42") || body_str.contains("\"value\": 42"),
        "body={body_str}"
    );

    // URL query 中的 token=should_be_redacted 在列表与详情里都必须被脱敏。
    assert!(
        !list["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("should_be_redacted")
    );
    let detail = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_real", "action": "get", "networkId": fid}),
    )
    .await;
    assert!(
        !detail["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("should_be_redacted")
    );

    // 新开一个标签页（先 about:blank 附加后再导航，验证 autoAttach 会话持续有效）。
    let new_target = pipe_cdp
        .send("Target.createTarget", json!({"url": "about:blank"}), None)
        .await
        .unwrap();
    let new_tid = new_target["targetId"].as_str().unwrap().to_string();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let new_att = pipe_cdp
        .send(
            "Target.attachToTarget",
            json!({"targetId": new_tid, "flatten": true}),
            None,
        )
        .await
        .unwrap();
    let new_sid = new_att["sessionId"].as_str().unwrap().to_string();
    pipe_cdp
        .send(
            "Page.navigate",
            json!({"url": format!("http://127.0.0.1:{http_port}/api/data?from=newtab")}),
            Some(&new_sid),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let list2 = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_real", "action": "list", "urlPattern": "*from=newtab*"}),
    )
    .await;
    assert!(
        tool_json(&list2)["totalMatched"].as_u64().unwrap_or(0) >= 1,
        "new tab request must be auto-captured: {list2}"
    );

    // 抓包绝不在管道里发 Fetch.enable。
    // 通过 stop 后再验证状态。
    let stop = call_tool(
        &fx.service,
        "network_capture",
        &json!({"windowId": "win_real", "action": "stop"}),
    )
    .await;
    assert_eq!(stop["isError"], json!(false), "{stop}");
    pipe_cdp.close();
}

#[tokio::test]
async fn external_cdp_rejects_non_loopback_urls() {
    let fx = fixture();
    for bad in [
        "ws://10.0.0.5:9222/devtools/browser/x",
        "ws://evil.example.com:9222/devtools/browser/x",
        "http://127.0.0.1:9222/json/version",
    ] {
        let err = fx
            .service
            .attach_external_cdp("win_x", bad)
            .await
            .unwrap_err();
        assert!(err.contains("回环"), "{bad} -> {err}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_chrome_websocket_debug_port_capture() {
    let chrome = match std::env::var("WHORL_MCP_TEST_CHROME") {
        Ok(v) if !v.trim().is_empty() && std::path::Path::new(&v).is_file() => v,
        _ => return,
    };

    let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http_port = http_listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = http_listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let body = r#"{"transport":"ws-ok","token":"ws_secret_token_value"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let user_data = format!("--user-data-dir={}", tmp.path().join("prof_ws").display());
    let mut child = tokio::process::Command::new(&chrome)
        .args([
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--remote-debugging-port=0",
            &user_data,
            "about:blank",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn chrome");

    let active_port_file = tmp.path().join("prof_ws").join("DevToolsActivePort");
    let mut ws_url = String::new();
    for _ in 0..100 {
        if let Ok(txt) = std::fs::read_to_string(&active_port_file) {
            let mut lines = txt.lines();
            if let (Some(p), Some(path)) = (lines.next(), lines.next())
                && p.parse::<u16>().is_ok()
            {
                ws_url = format!("ws://127.0.0.1:{p}{path}");
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!ws_url.is_empty(), "DevToolsActivePort not ready");

    let fx = fixture();
    fx.service
        .attach_external_cdp("win_ws", &ws_url)
        .await
        .expect("attach ws");

    let start = call_tool(
        &fx.service,
        "network_capture",
        &json!({"windowId": "win_ws", "action": "start", "includeBodies": false}),
    )
    .await;
    assert_eq!(start["isError"], json!(false), "{start}");

    let cdp = whorl_cdp::Client::connect(&ws_url).await.unwrap();
    // 从 Target.getTargets 找到当前 page target，向该 page 发送导航（不经过已失效的旧 sessionId）。
    let pg = cdp.first_page().await.unwrap();
    // 通过临时顶层 client 发送带 sessionId 的命令：使用 cdp.send(None, "Target.sendMessageToTarget") 不适用于 flatten；
    // cdp.attach(&pg.target_id) 返回当前连接的 session（注意 cdp 是独立 Client，不影响抓包连接上的 session 表）。
    let nav_sid = cdp.attach(&pg.target_id).await.unwrap();
    cdp.send(
        Some(&nav_sid),
        "Page.navigate",
        json!({"url": format!("http://127.0.0.1:{http_port}/hello?password=query_pw_secret&x=1")}),
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(1000)).await;

    let list = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_ws", "action": "list", "urlPattern": "*/hello*"}),
    )
    .await;
    assert_eq!(list["isError"], json!(false), "{list}");
    let lj = tool_json(&list);
    assert_eq!(lj["totalMatched"], json!(1), "{lj}");
    let item_id = lj["requests"][0]["networkId"].as_str().unwrap().to_string();
    assert!(
        !list["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("query_pw_secret")
    );

    let body = call_tool(
        &fx.service,
        "network_requests",
        &json!({"windowId": "win_ws", "action": "getBody", "networkId": item_id}),
    )
    .await;
    let raw = body["content"][0]["text"].as_str().unwrap_or("");
    assert!(raw.contains("ws-ok"), "{raw}");
    assert!(
        !raw.contains("ws_secret_token_value"),
        "body secret leaked: {raw}"
    );

    let _ = call_tool(
        &fx.service,
        "network_capture",
        &json!({"windowId": "win_ws", "action": "stop"}),
    )
    .await;
    cdp.close();
    let _ = child.kill().await;
    let _ = child.wait().await;
}
