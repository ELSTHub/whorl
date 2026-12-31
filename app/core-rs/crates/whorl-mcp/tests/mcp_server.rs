//! `whorl-mcp` 全离线确定性集成测试：协议握手、工具与资源清单、对抗性凭据隔离、
//! 以及真实回环 Streamable HTTP 端到端测试。

use std::collections::HashMap;
use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use whorl_launcher::Manager;
use whorl_mcp::{McpConfig, McpService, serve_streamable_http};
use whorl_model::defaults::default_window_fingerprint;
use whorl_model::{Account, Proxy};
use whorl_pool::{CrawlerPool, PoolConfig};
use whorl_store::Store;

const EXPECTED_TOOLS: &[&str] = &[
    "browser_list_windows",
    "browser_open",
    "browser_close",
    "browser_pool_stats",
    "browser_navigate",
    "browser_tabs",
    "browser_wait",
    "browser_snapshot",
    "browser_click",
    "browser_type",
    "browser_press_key",
    "browser_hover",
    "browser_scroll",
    "browser_mouse_move",
    "browser_screenshot",
    "browser_cookies",
    "browser_downloads",
    "proxy_list_health",
    "proxy_rotate",
    "browser_handover_human",
    "browser_handover_resume",
    // 指纹参数定义与管理工具（与 Agent 控制面工具共存于同一个 whorl mcp 服务）。
    "get_capabilities",
    "preview_fingerprint",
    "create_window",
    "update_window",
    "list_windows",
    "get_window",
    "delete_window",
    "list_proxies",
    "create_proxy",
    "list_groups",
    "create_group",
    "open_window",
    "close_window",
    "verify_window",
    // 网络抓包工具（CDP Network 域，不启用 Fetch 拦截）。
    "network_capture",
    "network_requests",
    // 窗口模板与跨窗口相似度检查。
    "check_similarity",
    "list_templates",
    "create_template",
    // 窗口回收站工具。
    "list_trash",
    "restore_windows",
    "purge_trash",
];

struct TestFixture {
    _tmp: tempfile::TempDir,
    store: Store,
    service: Arc<McpService>,
}

fn new_fixture(token: Option<&str>) -> TestFixture {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = Store::open(tmp.path()).expect("open store");
    let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
    let pool =
        CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).expect("pool");
    let cfg = McpConfig {
        home: tmp.path().to_path_buf(),
        http_addr: "127.0.0.1:0".to_string(),
        token: token.map(str::to_string),
        allowed_origins: Vec::new(),
        server_version: "0.1.0-test".to_string(),
    };
    let service = McpService::new(cfg, store.clone(), mgr, pool);
    TestFixture {
        _tmp: tmp,
        store,
        service,
    }
}

async fn rpc_call(svc: &McpService, req: Value) -> Value {
    let raw = svc
        .handle_json_line(&req.to_string())
        .await
        .expect("expected json-rpc response");
    serde_json::from_str(&raw).expect("valid json response")
}

#[tokio::test]
async fn direct_rejects_ambiguous_proxy_settings_before_launch() {
    let fixture = new_fixture(None);
    for arguments in [
        json!({"direct":"true"}),
        json!({"direct":true,"country":"US"}),
        json!({"direct":true,"countryCode":"US"}),
        json!({"direct":true,"proxyId":"some-proxy"}),
    ] {
        let response = rpc_call(
            &fixture.service,
            json!({
                "jsonrpc":"2.0", "id":1, "method":"tools/call",
                "params":{"name":"browser_open","arguments":arguments}
            }),
        )
        .await;
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(
            response["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("direct")
        );
    }
}

#[tokio::test]
async fn fingerprint_lock_applies_to_mcp_edits_and_launch_overrides() {
    let fixture = new_fixture(None);
    let mut window = default_window_fingerprint("windows");
    window.name = "locked window".to_string();
    let window = fixture.store.add_window(window).unwrap();
    for (tool, arguments, message) in [
        (
            "update_window",
            json!({"windowId": window.id, "patch": {"seed": window.seed + 1}}),
            whorl_model::lock::FINGERPRINT_LOCK_MESSAGE,
        ),
        (
            "browser_open",
            json!({"windowId": window.id, "proxyId": "other-proxy"}),
            whorl_model::lock::PROXY_LOCK_MESSAGE,
        ),
        (
            "proxy_rotate",
            json!({"leaseId": "ignored"}),
            whorl_model::lock::PROXY_LOCK_MESSAGE,
        ),
    ] {
        let result = rpc_call(
            &fixture.service,
            json!({
                "jsonrpc":"2.0", "id":1, "method":"tools/call",
                "params":{"name":tool,"arguments":arguments}
            }),
        )
        .await;
        assert_eq!(result["result"]["isError"], true, "{result}");
        assert!(result.to_string().contains(message), "{result}");
    }
    let result = rpc_call(&fixture.service, json!({
        "jsonrpc":"2.0", "id":2, "method":"tools/call",
        "params":{"name":"update_window","arguments":{"windowId":window.id,"patch":{"name":"renamed"}}}
    })).await;
    assert_eq!(result["result"]["isError"], false, "{result}");
    assert_eq!(
        fixture.store.get_window(&window.id).unwrap().name,
        "renamed"
    );
}

struct RawHttpResponse {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn http_request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> RawHttpResponse {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.expect("write head");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).await.expect("write body");
    }
    stream.flush().await.expect("flush");

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read response");
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, raw_body) = text
        .split_once("\r\n\r\n")
        .expect("http header/body separator");
    let mut lines = head.lines();
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("parse status");
    let mut map = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let decoded_body = if map
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked(raw_body)
    } else {
        raw_body.to_string()
    };
    RawHttpResponse {
        status,
        headers: map,
        body: decoded_body,
    }
}

fn decode_chunked(mut raw: &str) -> String {
    let mut out = String::new();
    while let Some((size_hex, rest)) = raw.split_once("\r\n") {
        let size = usize::from_str_radix(size_hex.trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        let chunk = &rest[..size.min(rest.len())];
        out.push_str(chunk);
        raw = rest.get(size + 2..).unwrap_or("");
    }
    out
}

async fn wait_tcp_ready(addr: SocketAddr) {
    for _ in 0..100 {
        if TcpStream::connect(addr).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("server did not become ready on {addr}");
}

#[tokio::test]
async fn create_proxy_redacts_new_password_before_json_encoding() {
    let fx = new_fixture(None);
    let password = r#"private"quoted\password"#;
    let response = rpc_call(
        &fx.service,
        json!({
            "jsonrpc":"2.0", "id":11, "method":"tools/call",
            "params":{"name":"create_proxy", "arguments":{
                "host":"127.0.0.1", "port":1080, "username":"test",
                "password":password, "name":format!("proxy-{password}")
            }}
        }),
    )
    .await;
    let result = &response["result"];
    assert_eq!(result["isError"], false, "{result}");
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, result["structuredContent"]);
    assert_eq!(text["proxy"]["name"], "proxy-[REDACTED]");
    assert_eq!(fx.store.list_proxies()[0].password, password);
}

#[tokio::test]
async fn protocol_lifecycle_tools_resources_and_errors() {
    let fx = new_fixture(None);

    // 1. initialize (2025-03-26 & 2024-11-05 兼容)
    let init = rpc_call(
        &fx.service,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        }),
    )
    .await;
    assert_eq!(init["result"]["protocolVersion"], json!("2025-03-26"));
    assert_eq!(init["result"]["serverInfo"]["name"], json!("whorl-mcp"));
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["capabilities"]["resources"].is_object());

    let init_legacy = rpc_call(
        &fx.service,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }),
    )
    .await;
    assert_eq!(
        init_legacy["result"]["protocolVersion"],
        json!("2024-11-05")
    );

    // 2. notifications/initialized 不回包
    assert!(
        fx.service
            .handle_json_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .await
            .is_none()
    );

    // 3. ping
    let ping = rpc_call(
        &fx.service,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }),
    )
    .await;
    assert_eq!(ping["result"], json!({}));

    // 4. tools/list 覆盖全部核心工具与指纹工具、抓包工具
    let tools = rpc_call(
        &fx.service,
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }),
    )
    .await;
    let listed = tools["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = listed
        .iter()
        .filter_map(|t| t.get("name").and_then(Value::as_str))
        .collect();
    for expected in EXPECTED_TOOLS {
        assert!(names.contains(expected), "missing MCP tool: {expected}");
    }
    for t in listed {
        assert!(t["inputSchema"].is_object(), "invalid inputSchema in {t}");
        let props = &t["inputSchema"]["properties"];
        if t["name"] == "open_window" {
            assert_eq!(props["noActivate"]["type"], "boolean");
        }
        if t["name"] == "create_proxy" {
            assert_eq!(props["password"]["type"], "string");
        }
    }
    let handover_schema = &listed
        .iter()
        .find(|tool| tool["name"] == "browser_handover_human")
        .expect("human handover tool")["inputSchema"];
    assert_eq!(
        handover_schema["properties"]["noActivate"]["type"],
        "boolean"
    );
    assert!(
        handover_schema["required"]
            .as_array()
            .is_none_or(|required| !required.contains(&json!("noActivate")))
    );

    // 5. resources/list & resources/read
    let res_list = rpc_call(
        &fx.service,
        json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" }),
    )
    .await;
    assert_eq!(
        res_list["result"]["resources"][0]["uri"],
        json!("whorl://guide/agent")
    );

    let res_read = rpc_call(
        &fx.service,
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "resources/read",
            "params": { "uri": "whorl://guide/agent" }
        }),
    )
    .await;
    let guide_text = res_read["result"]["contents"][0]["text"]
        .as_str()
        .expect("guide text");
    assert!(guide_text.contains("browser_snapshot"));
    assert!(guide_text.contains("browser_handover_human"));

    // 6. 非法 JSON (-32700) 与未知方法 (-32601)
    let bad_json_raw = fx
        .service
        .handle_json_line("{not-valid-json")
        .await
        .expect("parse error response");
    let bad_json: Value = serde_json::from_str(&bad_json_raw).expect("valid error json");
    assert_eq!(bad_json["error"]["code"], json!(-32700));

    let unknown = rpc_call(
        &fx.service,
        json!({ "jsonrpc": "2.0", "id": 7, "method": "no/such/method" }),
    )
    .await;
    assert_eq!(unknown["error"]["code"], json!(-32601));
}

#[tokio::test]
async fn adversarial_credential_isolation_across_tools_and_errors() {
    let fx = new_fixture(Some("HTTP_AUTH_TOKEN_SECRET_777"));

    let proxy_pw = "PROXY_SUPER_SECRET_PW_98765";
    let account_pw = "ACCOUNT_SUPER_SECRET_PW_54321";
    let api_key = fx.store.ensure_api_key().expect("ensure api key");
    assert!(api_key.starts_with("whorl_"));

    let proxy = Proxy {
        id: "px_sec_01".to_string(),
        name: format!("US Exit ({proxy_pw})"),
        protocol: "http".to_string(),
        host: "proxy.example.com".to_string(),
        port: 8080,
        username: "px_user".to_string(),
        password: proxy_pw.to_string(),
        country: "US".to_string(),
        exit_ip: "198.51.100.10".to_string(),
        latency_ms: 42,
        last_check_ok: true,
        last_error: format!("connect failed via http://px_user:{proxy_pw}@proxy.example.com:8080"),
        ..Proxy::default()
    };
    fx.store.add_proxy(proxy).expect("add proxy");

    let account = Account {
        platform: "custom".to_string(),
        username: "bot_user".to_string(),
        password: account_pw.to_string(),
        ..Account::default()
    };
    fx.store.add_account(account).expect("add account");

    let mut win = default_window_fingerprint("windows");
    win.name = format!("AgentWin C:\\Users\\me\\whorl\\main-store.key.dpapi {account_pw}");
    win.proxy_id = "px_sec_01".to_string();
    win.startup_url =
        "https://alice:WIN_URL_SECRET_444@app.example.com/start?token=abcdef0123456789".to_string();
    fx.store.add_window(win).expect("add window");

    let calls = vec![
        json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": { "name": "browser_list_windows", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": { "name": "proxy_list_health", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": { "name": "browser_pool_stats", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0", "id": 13, "method": "tools/call",
            "params": {
                "name": "browser_navigate",
                "arguments": {
                    "windowId": "missing_/etc/whorl/main-store.key",
                    "url": format!(
                        "http://bob:ERR_URL_PASS_888@evil.local/x?token=deadbeef01234567&k={api_key}"
                    )
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 14, "method": "tools/call",
            "params": {
                "name": format!("bad_tool_{account_pw}_Authorization: Bearer BEARER_999 X-Whorl-Session: SESS_888"),
                "arguments": {}
            }
        }),
    ];

    let forbidden = [
        proxy_pw,
        account_pw,
        api_key.as_str(),
        "HTTP_AUTH_TOKEN_SECRET_777",
        "WIN_URL_SECRET_444",
        "ERR_URL_PASS_888",
        "abcdef0123456789",
        "deadbeef01234567",
        "BEARER_999",
        "SESS_888",
        "main-store.key",
    ];

    let mut proxy_health_payload = Value::Null;
    for req in calls {
        let raw = fx
            .service
            .handle_json_line(&req.to_string())
            .await
            .expect("response");
        for secret in forbidden {
            assert!(
                !raw.contains(secret),
                "leaked forbidden secret `{secret}` in response: {raw}"
            );
        }
        if req["id"] == json!(11) {
            let parsed: Value = serde_json::from_str(&raw).expect("parse proxy response");
            let text = parsed["result"]["content"][0]["text"]
                .as_str()
                .expect("proxy text");
            proxy_health_payload = serde_json::from_str(text).expect("proxy json");
        }
    }

    // 确认 proxy_list_health 保留 hasPassword=true 且不含 password 字段
    let p0 = &proxy_health_payload["proxies"][0];
    assert_eq!(p0["id"], json!("px_sec_01"));
    assert_eq!(p0["hasPassword"], json!(true));
    assert!(p0.get("password").is_none());
}

#[tokio::test]
async fn streamable_http_end_to_end_session_auth_and_delete() {
    // 非回环无 token 必须拒绝绑定
    let no_auth_fx = new_fixture(None);
    let err = serve_streamable_http(Arc::clone(&no_auth_fx.service), "0.0.0.0:0")
        .await
        .expect_err("must reject non-loopback without token");
    assert!(err.to_string().contains("non-loopback"));

    let bearer_token = "mcp_e2e_bearer_token_2026";
    let fx = new_fixture(Some(bearer_token));
    let probe = StdTcpListener::bind("127.0.0.1:0").expect("bind probe");
    let addr = probe.local_addr().expect("local addr");
    drop(probe);

    let svc = Arc::clone(&fx.service);
    let server_task = tokio::spawn(async move {
        let _ = serve_streamable_http(svc, &addr.to_string()).await;
    });
    wait_tcp_ready(addr).await;

    // 1. GET /health
    let health = http_request(addr, "GET", "/health", &[], None).await;
    assert_eq!(health.status, 200);
    let health_json: Value = serde_json::from_str(&health.body).expect("health json");
    assert_eq!(health_json, json!({ "ok": true, "server": "whorl-mcp" }));

    // 2. 无 Bearer token → 401；错误 Bearer token → 401
    let init_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2025-03-26" }
    })
    .to_string();
    let unauth = http_request(addr, "POST", "/mcp", &[], Some(&init_body)).await;
    assert_eq!(unauth.status, 401);

    let wrong = http_request(
        addr,
        "POST",
        "/mcp",
        &[("Authorization", "Bearer wrong_token")],
        Some(&init_body),
    )
    .await;
    assert_eq!(wrong.status, 401);

    // 3. 正确 Bearer token：initialize 拿到 Mcp-Session-Id
    let auth_header = format!("Bearer {bearer_token}");
    let init_resp = http_request(
        addr,
        "POST",
        "/mcp",
        &[("Authorization", &auth_header)],
        Some(&init_body),
    )
    .await;
    assert_eq!(init_resp.status, 200);
    let session_id = init_resp
        .headers
        .get("mcp-session-id")
        .cloned()
        .expect("Mcp-Session-Id header");
    assert!(!session_id.is_empty());

    // 4. 携带 Mcp-Session-Id 发送 notifications/initialized → 202
    let notif_resp = http_request(
        addr,
        "POST",
        "/mcp",
        &[
            ("Authorization", &auth_header),
            ("Mcp-Session-Id", &session_id),
        ],
        Some(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
    )
    .await;
    assert_eq!(notif_resp.status, 202);

    // 5. tools/list
    let list_body = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }).to_string();
    let list_resp = http_request(
        addr,
        "POST",
        "/mcp",
        &[
            ("Authorization", &auth_header),
            ("Mcp-Session-Id", &session_id),
        ],
        Some(&list_body),
    )
    .await;
    assert_eq!(list_resp.status, 200);
    let list_json: Value = serde_json::from_str(&list_resp.body).expect("list json");
    assert_eq!(
        list_json["result"]["tools"]
            .as_array()
            .expect("tools")
            .len(),
        EXPECTED_TOOLS.len()
    );

    // 6. tools/call (browser_pool_stats)
    let call_body = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "browser_pool_stats", "arguments": {} }
    })
    .to_string();
    let call_resp = http_request(
        addr,
        "POST",
        "/mcp",
        &[
            ("Authorization", &auth_header),
            ("Mcp-Session-Id", &session_id),
        ],
        Some(&call_body),
    )
    .await;
    assert_eq!(call_resp.status, 200);
    assert!(!call_resp.body.contains(bearer_token));
    let call_json: Value = serde_json::from_str(&call_resp.body).expect("call json");
    assert_eq!(call_json["result"]["isError"], json!(false));

    // 7. DELETE /mcp → 204
    let del_resp = http_request(
        addr,
        "DELETE",
        "/mcp",
        &[
            ("Authorization", &auth_header),
            ("Mcp-Session-Id", &session_id),
        ],
        None,
    )
    .await;
    assert_eq!(del_resp.status, 204);

    // 8. 删除后再用旧 Mcp-Session-Id 调用 POST /mcp 与 DELETE /mcp → 404
    let stale_post = http_request(
        addr,
        "POST",
        "/mcp",
        &[
            ("Authorization", &auth_header),
            ("Mcp-Session-Id", &session_id),
        ],
        Some(&list_body),
    )
    .await;
    assert_eq!(stale_post.status, 404);

    let stale_del = http_request(
        addr,
        "DELETE",
        "/mcp",
        &[
            ("Authorization", &auth_header),
            ("Mcp-Session-Id", &session_id),
        ],
        None,
    )
    .await;
    assert_eq!(stale_del.status, 404);

    server_task.abort();
}

#[tokio::test]
async fn interaction_tools_schema_validation_and_no_session_errors() {
    let fx = new_fixture(None);
    let tools = rpc_call(
        &fx.service,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    let listed = tools["result"]["tools"].as_array().expect("tools array");

    for (name, expected_props, expected_required) in [
        ("browser_hover", &["ref"][..], &["ref"][..]),
        (
            "browser_scroll",
            &["deltaX", "deltaY", "x", "y", "ref"][..],
            &[][..],
        ),
        ("browser_mouse_move", &["x", "y"][..], &["x", "y"][..]),
    ] {
        let def = listed
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("missing tool {name}"));
        let props = def["inputSchema"]["properties"]
            .as_object()
            .expect("properties");
        for p in expected_props {
            assert!(
                props.contains_key(*p),
                "{name} schema 缺属性 {p}: {props:?}"
            );
        }
        if name == "browser_scroll" || name == "browser_mouse_move" {
            for key in ["deltaX", "deltaY", "x", "y"] {
                if let Some(v) = props.get(key) {
                    assert_eq!(v["type"], "number", "{name}.{key} 类型应为 number: {v}");
                }
            }
        }
        let required = def["inputSchema"]["required"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        for r in expected_required {
            assert!(required.contains(r), "{name} required 缺 {r}: {required:?}");
        }
    }

    async fn call(svc: &McpService, name: &str, args: Value) -> Value {
        rpc_call(
            svc,
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }),
        )
        .await
    }

    // 参数校验：缺少 ref / x / y 返回 isError 结构化错误。
    for (tool, args, needle) in [
        ("browser_hover", json!({}), "ref"),
        (
            "browser_hover",
            json!({"leaseId": "lease_nonexistent"}),
            "ref",
        ),
        ("browser_click", json!({}), "ref"),
        ("browser_mouse_move", json!({"y": 10}), "x"),
        ("browser_mouse_move", json!({"x": 10}), "y"),
        ("browser_mouse_move", json!({}), "x"),
    ] {
        let r = call(&fx.service, tool, args.clone()).await;
        assert_eq!(r["result"]["isError"], true, "{tool} args={args} → {r}");
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .contains(needle),
            "{tool} 错误文案应含 {needle}: {r}"
        );
    }

    // 无活跃会话时的错误处理（参数齐全但不给 leaseId/windowId，或给不存在的 id）。
    for (tool, args) in [
        ("browser_hover", json!({"ref": "e1"})),
        ("browser_scroll", json!({"deltaY": 200})),
        ("browser_mouse_move", json!({"x": 100, "y": 200})),
        (
            "browser_mouse_move",
            json!({"x": 100, "y": 200, "windowId": "win_missing"}),
        ),
        (
            "browser_scroll",
            json!({"deltaY": 200, "leaseId": "lease_missing"}),
        ),
        (
            "browser_hover",
            json!({"ref": "e1", "windowId": "win_missing"}),
        ),
    ] {
        let r = call(&fx.service, tool, args.clone()).await;
        assert_eq!(r["result"]["isError"], true, "{tool} args={args} → {r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(!text.trim().is_empty(), "错误文本非空: {r}");
        assert!(
            text.contains("leaseId or windowId")
                || text.contains("lease not found")
                || text.contains("window is not running")
                || text.contains("pipe_cdp"),
            "{tool} 无会话错误文案应清晰: {text}"
        );
    }
}

async fn http_request_raw(
    addr: SocketAddr,
    method: &str,
    path: &str,
    host_override: Option<&str>,
    content_type: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> RawHttpResponse {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let body_bytes = body.unwrap_or("").as_bytes();
    let host = host_override
        .map(str::to_string)
        .unwrap_or_else(|| addr.to_string());
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    if let Some(ct) = content_type {
        req.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    if body.is_some() {
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.expect("write head");
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).await.expect("write body");
    }
    stream.flush().await.expect("flush");

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read response");
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, raw_body) = text
        .split_once("\r\n\r\n")
        .expect("http header/body separator");
    let mut lines = head.lines();
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("parse status");
    let mut map = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let decoded_body = if map
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked(raw_body)
    } else {
        raw_body.to_string()
    };
    RawHttpResponse {
        status,
        headers: map,
        body: decoded_body,
    }
}

#[tokio::test]
async fn streamable_http_rejects_loopback_without_token_and_enforces_host_origin_content_type() {
    // 1. 回环地址无 token 或仅空白 token 均必须拒绝绑定
    let no_auth_fx = new_fixture(None);
    let err = serve_streamable_http(Arc::clone(&no_auth_fx.service), "127.0.0.1:0")
        .await
        .expect_err("must reject loopback without token");
    assert!(err.to_string().contains("auth token"), "err={err}");

    let blank_auth_fx = new_fixture(Some("   "));
    let err_blank = serve_streamable_http(Arc::clone(&blank_auth_fx.service), "127.0.0.1:0")
        .await
        .expect_err("must reject loopback with blank token");
    assert!(
        err_blank.to_string().contains("auth token"),
        "err={err_blank}"
    );

    // 2. 使用存储 API Key + 显式 allowed_origins 启动独立回环服务
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = Store::open(tmp.path()).expect("open store");
    let store_api_key = store.ensure_api_key().expect("ensure api key");
    let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
    let pool =
        CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).expect("pool");
    let cfg = McpConfig {
        home: tmp.path().to_path_buf(),
        http_addr: "127.0.0.1:0".to_string(),
        token: Some(store_api_key.clone()),
        allowed_origins: vec!["https://allowed.example".to_string()],
        server_version: "0.1.0-test".to_string(),
    };
    let svc = McpService::new(cfg, store, mgr, pool);

    let probe = StdTcpListener::bind("127.0.0.1:0").expect("bind probe");
    let addr = probe.local_addr().expect("local addr");
    drop(probe);

    let server_task = tokio::spawn({
        let svc = Arc::clone(&svc);
        async move {
            let _ = serve_streamable_http(svc, &addr.to_string()).await;
        }
    });
    wait_tcp_ready(addr).await;

    let auth_header = format!("Bearer {store_api_key}");
    let list_body =
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }).to_string();

    // 3. 未鉴权 POST /mcp 与 DELETE /mcp 返回 401
    let unauth_post = http_request_raw(
        addr,
        "POST",
        "/mcp",
        None,
        Some("application/json"),
        &[],
        Some(&list_body),
    )
    .await;
    assert_eq!(unauth_post.status, 401);

    let unauth_del = http_request_raw(addr, "DELETE", "/mcp", None, None, &[], None).await;
    assert_eq!(unauth_del.status, 401);

    // 4. 非回环 Host 头在 /mcp 与 /health 上均返回 403
    let bad_host_post = http_request_raw(
        addr,
        "POST",
        "/mcp",
        Some("untrusted.example"),
        Some("application/json"),
        &[("Authorization", &auth_header)],
        Some(&list_body),
    )
    .await;
    assert_eq!(bad_host_post.status, 403);

    let bad_host_health = http_request_raw(
        addr,
        "GET",
        "/health",
        Some("untrusted.example"),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(bad_host_health.status, 403);

    // 合法回环 Host 访问 /health 无需鉴权仍返回 200
    let ok_health = http_request_raw(addr, "GET", "/health", None, None, &[], None).await;
    assert_eq!(ok_health.status, 200);

    // 5. 跨端口回环 Origin（如 http://localhost:3000）返回 403
    let cross_port_origin = http_request_raw(
        addr,
        "POST",
        "/mcp",
        None,
        Some("application/json"),
        &[
            ("Authorization", &auth_header),
            ("Origin", "http://localhost:3000"),
        ],
        Some(&list_body),
    )
    .await;
    assert_eq!(cross_port_origin.status, 403);

    let cross_port_del = http_request_raw(
        addr,
        "DELETE",
        "/mcp",
        None,
        None,
        &[
            ("Authorization", &auth_header),
            ("Origin", "http://localhost:3000"),
        ],
        None,
    )
    .await;
    assert_eq!(cross_port_del.status, 403);

    // 精确同源 Origin（匹配当前 Host）放行
    let same_origin = format!("http://{addr}");
    let same_origin_resp = http_request_raw(
        addr,
        "POST",
        "/mcp",
        None,
        Some("application/json"),
        &[("Authorization", &auth_header), ("Origin", &same_origin)],
        Some(&list_body),
    )
    .await;
    assert_eq!(same_origin_resp.status, 200);

    // 显式 allowed_origins 白名单放行
    let allowlisted_origin_resp = http_request_raw(
        addr,
        "POST",
        "/mcp",
        None,
        Some("application/json"),
        &[
            ("Authorization", &auth_header),
            ("Origin", "https://allowed.example"),
        ],
        Some(&list_body),
    )
    .await;
    assert_eq!(allowlisted_origin_resp.status, 200);

    // 6. 非 JSON Content-Type（text/plain 或缺失）返回 415
    let text_plain_resp = http_request_raw(
        addr,
        "POST",
        "/mcp",
        None,
        Some("text/plain"),
        &[("Authorization", &auth_header)],
        Some(&list_body),
    )
    .await;
    assert_eq!(text_plain_resp.status, 415);

    let missing_ct_resp = http_request_raw(
        addr,
        "POST",
        "/mcp",
        None,
        None,
        &[("Authorization", &auth_header)],
        Some(&list_body),
    )
    .await;
    assert_eq!(missing_ct_resp.status, 415);

    // application/json; charset=utf-8 放行
    let charset_resp = http_request_raw(
        addr,
        "POST",
        "/mcp",
        None,
        Some("application/json; charset=utf-8"),
        &[("Authorization", &auth_header)],
        Some(&list_body),
    )
    .await;
    assert_eq!(charset_resp.status, 200);

    // 7. 组合攻击请求（无鉴权 + 非回环 Host + 跨端口 Origin + text/plain）必须被拒绝
    let combined_attack = http_request_raw(
        addr,
        "POST",
        "/mcp",
        Some("untrusted.example"),
        Some("text/plain"),
        &[("Origin", "http://localhost:3000")],
        Some(&list_body),
    )
    .await;
    assert!(
        matches!(combined_attack.status, 401 | 403 | 415),
        "combined attack must be rejected, got {}",
        combined_attack.status
    );

    server_task.abort();
}
