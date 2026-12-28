//! `/mcp` 内嵌 MCP Streamable HTTP 端点集成测试（不走独立网络端口，直接 oneshot 主 router）。
//!
//! 覆盖：Bearer 鉴权（复用主 API api-key）、initialize 握手与 `Mcp-Session-Id`、
//! `notifications/initialized` 202、`tools/list`（37 工具）、凭据脱敏后的 `tools/call`、
//! 真实写入 store 的 `create_window`（与 `/windows` 共享同一 Store）、DELETE 会话与过期 404、
//! 非法 JSON → 400/-32700、未知方法 → JSON-RPC error、跨源写请求被 CORS 中间件拒绝、
//! `--ui` 模式下 `/mcp` 仍走 API 而非静态站点。

mod common;

use axum::http::Method;
use common::{Resp, new_test_server, send_raw};
use serde_json::{Value, json};

async fn post_mcp(
    router: &axum::Router,
    key: Option<&str>,
    session: Option<&str>,
    body: &str,
    extra: &[(&str, &str)],
) -> Resp {
    let mut headers: Vec<(&str, &str)> = extra.to_vec();
    if let Some(sid) = session {
        headers.push(("Mcp-Session-Id", sid));
    }
    send_raw(
        router,
        Method::POST,
        "/mcp",
        key,
        &headers,
        Some((
            "application/json",
            axum::body::Body::from(body.as_bytes().to_vec()),
        )),
    )
    .await
}

fn parse_json(r: &Resp) -> Value {
    serde_json::from_str(&r.raw).unwrap_or_else(|e| panic!("not json ({e}): {}", r.raw))
}

#[tokio::test]
async fn mcp_post_requires_main_api_bearer_and_rejects_bad_origin() {
    let s = new_test_server();
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26" }
    })
    .to_string();

    // 无 Bearer api-key → 主 API 的 401 错误信封（不是 whorl-mcp 自己那套 {"error":"unauthorized"}）。
    let unauth = post_mcp(&s.router, None, None, &init, &[]).await;
    assert_eq!(unauth.code(), 401, "{}", unauth.raw);
    assert_eq!(unauth.err_code(), "unauthorized");
    assert_eq!(unauth.err_msg(), "缺少或错误的 Bearer api-key");

    // 错误 api-key → 401。
    let wrong = post_mcp(&s.router, Some("whorl_wrongkey"), None, &init, &[]).await;
    assert_eq!(wrong.code(), 401);

    // 非回环 Origin 的写请求（跨源 POST）在 CORS 中间件即被拒绝（403），与 /windows 等写接口一致。
    let bad_origin = post_mcp(
        &s.router,
        Some(&s.key),
        None,
        &init,
        &[("Origin", "https://evil.example")],
    )
    .await;
    assert_eq!(bad_origin.code(), 403, "{}", bad_origin.raw);
    assert_eq!(bad_origin.err_msg(), "拒绝跨源写请求");

    // 白名单/回环同源 Origin 的写请求放行：本机回环 Origin 与 Host 同源即可。
    let good_origin = post_mcp(
        &s.router,
        Some(&s.key),
        None,
        &init,
        &[("Origin", "http://127.0.0.1:52800")],
    )
    .await;
    assert_eq!(good_origin.code(), 200, "{}", good_origin.raw);
    // 回环同源 Origin 被写保护放行；默认同源策略下不回显 ACAO（只有显式白名单才回显）。
    assert_eq!(good_origin.header("access-control-allow-origin"), "");
    // CORS 暴露头包含 Mcp-Session-Id，浏览器内本地 Agent 可读取会话头。
    let expose = good_origin
        .header("access-control-expose-headers")
        .to_ascii_lowercase();
    assert!(expose.contains("mcp-session-id"), "expose={expose}");

    // DELETE 同样要求 api-key。
    let del_unauth = send_raw(&s.router, Method::DELETE, "/mcp", None, &[], None).await;
    assert_eq!(del_unauth.code(), 401, "{}", del_unauth.raw);
    assert_eq!(del_unauth.err_code(), "unauthorized");
}

#[tokio::test]
async fn mcp_full_session_lifecycle_tools_list_and_create_window_shares_store() {
    let s = new_test_server();

    // 1) initialize → 200 + Mcp-Session-Id + 协议协商结果。
    let init_body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name":"whorl-it","version":"1"} }
    })
    .to_string();
    let init = post_mcp(&s.router, Some(&s.key), None, &init_body, &[]).await;
    assert_eq!(init.code(), 200, "{}", init.raw);
    assert!(init.header("content-type").starts_with("application/json"));
    let sid = init.header("mcp-session-id");
    assert!(!sid.is_empty(), "initialize 必须返回 Mcp-Session-Id");
    let init_json = parse_json(&init);
    assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init_json["result"]["serverInfo"]["name"], "whorl-mcp");
    assert!(init_json["result"]["capabilities"]["tools"].is_object());

    // 2) notifications/initialized（带会话头）→ 202 Accepted 空体。
    let notif = post_mcp(
        &s.router,
        Some(&s.key),
        Some(&sid),
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        &[],
    )
    .await;
    assert_eq!(notif.code(), 202, "{}", notif.raw);
    assert!(notif.raw.is_empty(), "202 通知响应应为空体: {}", notif.raw);

    // 3) tools/list（带会话头）→ 与独立启动的 whorl mcp 完全同一份工具清单（37 项）。
    let list = post_mcp(
        &s.router,
        Some(&s.key),
        Some(&sid),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        &[],
    )
    .await;
    assert_eq!(list.code(), 200, "{}", list.raw);
    let list_json = parse_json(&list);
    let tools = list_json["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(tools.len(), 37, "工具数应与 whorl mcp 独立入口一致");
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|t| t.get("name").and_then(Value::as_str))
        .collect();
    for want in [
        "get_capabilities",
        "create_window",
        "list_windows",
        "open_window",
        "browser_open",
        "browser_navigate",
        "browser_snapshot",
        "browser_click",
        "verify_window",
        "network_capture",
        "network_requests",
    ] {
        assert!(names.contains(&want), "缺少工具 {want}: {names:?}");
    }

    // 4) resources/list 也可用。
    let res_list = post_mcp(
        &s.router,
        Some(&s.key),
        Some(&sid),
        r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
        &[],
    )
    .await;
    assert_eq!(res_list.code(), 200, "{}", res_list.raw);
    let res_json = parse_json(&res_list);
    let resources = res_json["result"]["resources"]
        .as_array()
        .expect("resources");
    assert!(
        resources.iter().any(|r| r["uri"] == "whorl://guide/agent"),
        "缺少 guide resource"
    );

    // 5) tools/call: get_capabilities（只读，不启动内核）。
    let cap = post_mcp(
        &s.router,
        Some(&s.key),
        Some(&sid),
        &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_capabilities","arguments":{}}}).to_string(),
        &[],
    )
    .await;
    assert_eq!(cap.code(), 200, "{}", cap.raw);
    let cap_json = parse_json(&cap);
    assert_eq!(cap_json["result"]["isError"], json!(false), "{cap_json}");
    assert!(
        !cap.raw.contains(&s.key),
        "MCP 响应绝不能回显主 API key: {}",
        cap.raw
    );

    // 6) tools/call: create_window —— 写进同一个 Store；随后主 HTTP API 的 GET /windows 能看到。
    let create = post_mcp(
        &s.router,
        Some(&s.key),
        Some(&sid),
        &json!({
            "jsonrpc":"2.0","id":5,"method":"tools/call",
            "params":{"name":"create_window","arguments":{"name":"mcp-created","seed":424242,"osType":"windows","language":"en-US","timezone":"UTC"}}
        })
        .to_string(),
        &[],
    )
    .await;
    assert_eq!(create.code(), 200, "{}", create.raw);
    let create_json = parse_json(&create);
    assert_eq!(
        create_json["result"]["isError"],
        json!(false),
        "{create_json}"
    );
    let windows = common::call(&s, "GET", "/windows", None).await;
    assert_eq!(windows.code(), 200, "{}", windows.raw);
    assert_eq!(
        windows.json["total"], 1,
        "MCP create_window 应写入共享 Store: {}",
        windows.raw
    );
    assert_eq!(windows.json["items"][0]["name"], "mcp-created");

    // 7) tools/call: list_windows 看到同一窗口。
    let listed = post_mcp(
        &s.router,
        Some(&s.key),
        Some(&sid),
        &json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"list_windows","arguments":{}}}).to_string(),
        &[],
    )
    .await;
    assert_eq!(listed.code(), 200, "{}", listed.raw);
    assert!(listed.raw.contains("mcp-created"), "{}", listed.raw);

    // 8) DELETE /mcp（带会话头）→ 204 No Content。
    let del = send_raw(
        &s.router,
        Method::DELETE,
        "/mcp",
        Some(&s.key),
        &[("Mcp-Session-Id", &sid)],
        None,
    )
    .await;
    assert_eq!(del.code(), 204, "{}", del.raw);
    assert!(del.raw.is_empty());

    // 9) 删除后旧会话头 → 404 session not found（JSON error）。
    let stale = post_mcp(
        &s.router,
        Some(&s.key),
        Some(&sid),
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#,
        &[],
    )
    .await;
    assert_eq!(stale.code(), 404, "{}", stale.raw);
    assert_eq!(parse_json(&stale)["error"], "session not found");
}

#[tokio::test]
async fn mcp_protocol_errors_and_session_header_rules() {
    let s = new_test_server();

    // 未知 Mcp-Session-Id（未初始化）→ 404。
    let unknown_sid = post_mcp(
        &s.router,
        Some(&s.key),
        Some("mcp_unknown_session"),
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        &[],
    )
    .await;
    assert_eq!(unknown_sid.code(), 404, "{}", unknown_sid.raw);
    assert_eq!(parse_json(&unknown_sid)["error"], "session not found");

    // 无会话头直接 ping（无状态调用）→ 200 {"result":{}}。
    let ping = post_mcp(
        &s.router,
        Some(&s.key),
        None,
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        &[],
    )
    .await;
    assert_eq!(ping.code(), 200, "{}", ping.raw);
    assert_eq!(parse_json(&ping)["result"], json!({}));

    // 非法 JSON → 400 + JSON-RPC Parse error (-32700)，id=null。
    let bad = post_mcp(&s.router, Some(&s.key), None, "{not-json", &[]).await;
    assert_eq!(bad.code(), 400, "{}", bad.raw);
    let bad_json = parse_json(&bad);
    assert_eq!(bad_json["error"]["code"], -32700);
    assert_eq!(bad_json["id"], Value::Null);

    // 未知方法 → 200 + JSON-RPC Method not found (-32601)。
    let unknown = post_mcp(
        &s.router,
        Some(&s.key),
        None,
        r#"{"jsonrpc":"2.0","id":9,"method":"bogus/method"}"#,
        &[],
    )
    .await;
    assert_eq!(unknown.code(), 200, "{}", unknown.raw);
    let unknown_json = parse_json(&unknown);
    assert_eq!(unknown_json["error"]["code"], -32601);

    // 缺少 Mcp-Session-Id 的 DELETE → 404 missing Mcp-Session-Id。
    let del_missing = send_raw(&s.router, Method::DELETE, "/mcp", Some(&s.key), &[], None).await;
    assert_eq!(del_missing.code(), 404, "{}", del_missing.raw);
    assert_eq!(
        parse_json(&del_missing)["error"]["message"],
        "missing Mcp-Session-Id"
    );

    // GET /mcp 未在路由表登记 → 405 Method Not Allowed（Allow: DELETE, POST）。
    let get = send_raw(&s.router, Method::GET, "/mcp", Some(&s.key), &[], None).await;
    assert_eq!(get.code(), 405, "{}", get.raw);
    let allow = get.header("allow");
    assert!(
        allow.contains("POST") && allow.contains("DELETE"),
        "allow={allow}"
    );
}

#[tokio::test]
async fn mcp_is_served_as_api_not_spa_when_ui_static_is_enabled() {
    use whorl_server::{App, Config, build_router};

    let ui = tempfile::tempdir().unwrap();
    std::fs::write(ui.path().join("index.html"), "<h1>whorl ui</h1>").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = whorl_store::Store::open(dir.path()).unwrap();
    let key = store.ensure_api_key().unwrap();
    let mut cfg = Config::new(store, key.clone());
    cfg.ui_dir = ui.path().to_string_lossy().into_owned();
    let app = std::sync::Arc::new(App::new(cfg));
    let router = build_router(app);

    // /mcp 不带 api-key 时不能被 SPA fallback 吞成 index.html，必须 401。
    let unauth = send_raw(
        &router,
        Method::POST,
        "/mcp",
        None,
        &[],
        Some((
            "application/json",
            axum::body::Body::from(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_vec()),
        )),
    )
    .await;
    assert_eq!(unauth.code(), 401, "{}", unauth.raw);
    assert!(!unauth.raw.contains("whorl ui"));

    // 带 api-key 正常返回 JSON-RPC。
    let ok = send_raw(
        &router,
        Method::POST,
        "/mcp",
        Some(&key),
        &[],
        Some((
            "application/json",
            axum::body::Body::from(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_vec()),
        )),
    )
    .await;
    assert_eq!(ok.code(), 200, "{}", ok.raw);
    assert_eq!(parse_json(&ok)["result"], json!({}));

    // 静态页面照旧免鉴权。
    let index = send_raw(&router, Method::GET, "/index.html", None, &[], None).await;
    assert_eq!(index.code(), 200, "{}", index.raw);
    assert!(index.raw.contains("whorl ui"));
}
