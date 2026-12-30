//! 翻译 Go server_test.go：鉴权、错误信封、CORS、api-key 端点（鉴权相关部分）。
//! 用例名与 Go 侧一一对应（`test_<go 名>`），便于逐条对照。

mod common;

use axum::body::Body;
use axum::http::Method;
use common::{TestServer, do_h, do_req, new_test_server, send, send_raw};
use serde_json::{Value, json};
use whorl_store::KEY_PREFIX;

#[tokio::test]
async fn test_auth() {
    // Go TestAuth：无 key 401，错误 key 401，正确 key 200，/health 免鉴权。
    let s = new_test_server();
    assert_eq!(do_req(&s, "GET", "/windows", "", None).await.code(), 401);
    assert_eq!(
        do_req(&s, "GET", "/windows", "wrong", None).await.code(),
        401
    );
    assert_eq!(
        do_req(&s, "GET", "/windows", &s.key, None).await.code(),
        200
    );
    assert_eq!(do_req(&s, "GET", "/health", "", None).await.code(), 200);
}

#[tokio::test]
async fn store_key_rotation_updates_http_and_mcp_and_fails_closed() {
    let s = new_test_server();
    let mut cfg = whorl_server::Config::new(s.app.store.clone(), s.key.clone());
    cfg.follow_store_api_key = true;
    let router = whorl_server::build_router(std::sync::Arc::new(whorl_server::App::new(cfg)));
    let path = s.dir.path().join(whorl_store::FILE_STORE);
    let modified = path.metadata().unwrap().modified().unwrap();
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}});
    let before = send(
        &router,
        Method::POST,
        "/mcp",
        Some(&s.key),
        &[],
        Some(init.clone()),
    )
    .await;
    assert_eq!(before.code(), 200);

    let other = whorl_store::Store::open(s.dir.path()).unwrap();
    let new_key = other.reset_api_key().unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    for (key, expected) in [(&s.key, 401), (&new_key, 200)] {
        let http = send(&router, Method::GET, "/windows", Some(key), &[], None).await;
        assert_eq!(http.code(), expected);
        let mcp = send(
            &router,
            Method::POST,
            "/mcp",
            Some(key),
            &[],
            Some(init.clone()),
        )
        .await;
        assert_eq!(mcp.code(), expected);
    }
    // 原夹具的静态配置不跟随存储变动。
    assert_eq!(
        do_req(&s, "GET", "/windows", &s.key, None).await.code(),
        200
    );
    std::fs::write(path, b"invalid").unwrap();
    for key in [Some(s.key.as_str()), Some(new_key.as_str()), None] {
        let response = send(&router, Method::GET, "/windows", key, &[], None).await;
        assert_eq!(response.code(), 401);
    }
}

#[tokio::test]
async fn test_error_shape() {
    // Go TestErrorShape：统一错误格式 {"error":{"code","message"}}。
    let s = new_test_server();
    let r = do_req(&s, "GET", "/windows/nope", &s.key, None).await;
    assert_eq!(r.code(), 404);
    let e = r.json["error"].as_object().expect("error 应为对象");
    assert_eq!(e["code"], "not_found");
    assert_eq!(e["message"], "窗口不存在: nope");
    assert!(r.header("content-type").starts_with("application/json"));
    assert!(r.raw.ends_with('\n'));
}

#[tokio::test]
async fn unauthorized_body_and_headers() {
    let s = new_test_server();
    let r = do_req(&s, "GET", "/windows", "", None).await;
    assert_eq!(r.code(), 401);
    assert_eq!(r.err_code(), "unauthorized");
    assert_eq!(r.err_msg(), "缺少或错误的 Bearer api-key");
    // CORS 默认同源：不发 Access-Control-Allow-Origin，也不广告 X-Role。
    assert_eq!(r.header("access-control-allow-origin"), "");
    assert_eq!(
        r.header("access-control-allow-methods"),
        "GET,POST,PUT,DELETE,OPTIONS"
    );
    assert_eq!(
        r.header("access-control-allow-headers"),
        "Authorization,Content-Type,X-Workspace,Mcp-Session-Id"
    );
    assert_eq!(r.header("access-control-max-age"), "600");
    assert_eq!(r.header("x-content-type-options"), "nosniff");
    assert_eq!(r.header("referrer-policy"), "no-referrer");
    // `?api_key=` 不再作为鉴权凭据（防止查询串泄露 token），GET/HEAD 同样 401。
    let q = send(
        &s.router,
        Method::GET,
        &format!("/windows?api_key={}", s.key),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(q.code(), 401);
    let h = send(
        &s.router,
        Method::HEAD,
        &format!("/windows?api_key={}", s.key),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(h.code(), 401);
    // 带正确 Bearer 头时即使查询串里带 `?api_key=` 也正常放行。
    let ok_with_bearer = send(
        &s.router,
        Method::GET,
        &format!("/windows?api_key={}", s.key),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(ok_with_bearer.code(), 200);
    // Authorization 头优先于查询参数（头里是错的就 401，不回落到 query）。
    let bad = send(
        &s.router,
        Method::GET,
        &format!("/windows?api_key={}", s.key),
        Some("wrong"),
        &[],
        None,
    )
    .await;
    assert_eq!(bad.code(), 401);
    // 非 Bearer 方案 → 取不到 token → 401。
    let basic = send_raw(
        &s.router,
        Method::GET,
        "/windows",
        None,
        &[("authorization", "Basic dXNlcjpwYXNz")],
        None,
    )
    .await;
    assert_eq!(basic.code(), 401);
}

#[tokio::test]
async fn test_cors() {
    // Go TestCORS：预检 204 + Access-Control-Allow-Origin: *。
    let s = new_test_server();
    let r = send(&s.router, Method::OPTIONS, "/windows", None, &[], None).await;
    assert_eq!(r.code(), 204);
    assert_eq!(r.header("access-control-allow-origin"), "");
    assert!(!r.header("access-control-allow-headers").contains("X-Role"));
    // 预检不鉴权（OPTIONS 在 auth 之前就被 CORS 短路）。
    let r2 = send(&s.router, Method::OPTIONS, "/apiKey/reset", None, &[], None).await;
    assert_eq!(r2.code(), 204);
}

#[tokio::test]
async fn test_cors_exposes_transfer_headers() {
    // Go TestCORSExposesTransferHeaders：预检与实际响应都带 Expose-Headers。
    let s = new_test_server();
    let r = send(
        &s.router,
        Method::OPTIONS,
        "/windows/x/export",
        None,
        &[],
        None,
    )
    .await;
    let exp = r.header("access-control-expose-headers");
    for want in [
        "X-Whorl-Types",
        "X-Whorl-Skipped",
        "X-Whorl-Note",
        "Content-Disposition",
        "X-Whorl-Files",
        "X-Whorl-Dirs",
        "X-Whorl-Bytes",
        "X-Whorl-Symlinks-Skipped",
        "Content-Type",
    ] {
        assert!(exp.contains(want), "预检缺 Expose-Headers {want}: {exp:?}");
    }
    assert_eq!(r.code(), 204);
    // 实际请求（含 501 占位的 /export）同样带 CORS 头。
    let got = do_req(&s, "GET", "/export", &s.key, None).await;
    assert!(
        got.header("access-control-expose-headers")
            .contains("X-Whorl-Types")
    );
    assert_eq!(got.header("access-control-allow-origin"), "");
}

#[tokio::test]
async fn cors_allowlist_echoes_exact_origin_only() {
    let mut cfg = whorl_server::Config::new(
        whorl_store::Store::open(tempfile::tempdir().unwrap().path()).unwrap(),
        "k",
    );
    cfg.allowed_origins = vec!["http://127.0.0.1:5173".into(), "*".into()];
    let app = std::sync::Arc::new(whorl_server::App::new(cfg));
    let router = whorl_server::build_router(app);
    let r = send(
        &router,
        Method::GET,
        "/health",
        None,
        &[("origin", "http://127.0.0.1:5173")],
        None,
    )
    .await;
    assert_eq!(
        r.header("access-control-allow-origin"),
        "http://127.0.0.1:5173"
    );
    assert_eq!(r.header("access-control-allow-credentials"), "true");
    assert!(r.header("vary").contains("Origin"));
    let bad = send(
        &router,
        Method::GET,
        "/health",
        None,
        &[("origin", "http://127.0.0.1:5174")],
        None,
    )
    .await;
    assert_eq!(bad.header("access-control-allow-origin"), "");
    let star = send(
        &router,
        Method::GET,
        "/health",
        None,
        &[("origin", "*")],
        None,
    )
    .await;
    assert_eq!(star.header("access-control-allow-origin"), "");
}

#[tokio::test]
async fn cors_tauri_origins_hit_exactly() {
    let mut cfg = whorl_server::Config::new(
        whorl_store::Store::open(tempfile::tempdir().unwrap().path()).unwrap(),
        "k",
    );
    cfg.allowed_origins = vec![
        "tauri://localhost".into(),
        "http://tauri.localhost".into(),
        "https://tauri.localhost".into(),
    ];
    let app = std::sync::Arc::new(whorl_server::App::new(cfg));
    let router = whorl_server::build_router(app);
    for origin in [
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
    ] {
        let r = send(
            &router,
            Method::OPTIONS,
            "/windows",
            None,
            &[("origin", origin)],
            None,
        )
        .await;
        assert_eq!(r.code(), 204);
        assert_eq!(r.header("access-control-allow-origin"), origin);
        assert_eq!(r.header("access-control-allow-credentials"), "true");
    }
    for origin in ["http://tauri.localhost:1420", "https://evil.example", "*"] {
        let r = send(
            &router,
            Method::GET,
            "/health",
            None,
            &[("origin", origin)],
            None,
        )
        .await;
        assert_eq!(
            r.header("access-control-allow-origin"),
            "",
            "{origin} must not be echoed"
        );
    }
}

fn auth_case(s: &TestServer, cur: &str, tok: Option<&str>) -> u16 {
    s.app.set_key(cur);
    let headers: Vec<(&str, &str)> = Vec::new();
    // 不能用 block_on：这里用同步小技巧不可行，改为直接调用纯函数级断言 + 另见下面的 HTTP 版。
    let _ = headers;
    let _ = tok;
    // 仅当 cur 与 tok 满足匹配口径时预期 200。
    match tok {
        Some(t) if whorl_server::api_key_matches(cur, t) => 200,
        _ => 401,
    }
}

#[tokio::test]
async fn test_api_key_requires_exact_prefix_and_body() {
    let s = new_test_server();
    assert!(s.key.starts_with(KEY_PREFIX), "签发 key 应带 whorl_ 前缀");
    let body = s.key.trim_start_matches(KEY_PREFIX).to_string();
    let wrong_prefix = format!("xwhorl_{body}");
    let cases: [(&str, Option<&str>, u16); 4] = [
        ("正确 key", Some(&s.key), 200),
        ("错误前缀", Some(&wrong_prefix), 401),
        ("缺少前缀", Some(&body), 401),
        ("空 token", None, 401),
    ];
    for (name, tok, want) in cases {
        let r = send(&s.router, Method::GET, "/settings", tok, &[], None).await;
        assert_eq!(r.code(), want, "{name}: body={}", r.raw);
        assert_eq!(auth_case(&s, &s.key, tok), want, "{name}");
    }
}

#[tokio::test]
async fn test_api_key_requires_auth() {
    // Go TestAPIKeyRequiresAuth：无 key 一律 401 + JSON 错误；带 key 的 /apiKey 回真 JSON。
    let s = new_test_server();
    for p in [
        "/apiKey",
        "/apiKey/reset",
        "/network",
        "/windows",
        "/settings",
    ] {
        let method = if p == "/apiKey/reset" { "POST" } else { "GET" };
        let r = do_req(&s, method, p, "", None).await;
        assert_eq!(r.code(), 401, "{p} 无 key 应 401（body={}）", r.raw);
        assert!(
            r.header("content-type").contains("application/json"),
            "{p} 应回 JSON 错误"
        );
        assert_eq!(r.err_code(), "unauthorized");
    }
    // 带 key → 已实现端点回真 JSON（/apiKey 仍是 501 占位，见差异记录）。
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["hasApiKey"], true);
    assert_eq!(s.app.current_key(), s.key);
    assert!(s.key.starts_with(KEY_PREFIX));
}

#[tokio::test]
async fn role_header_is_ignored() {
    // 本机单用户版：X-Role / X-Workspace 头不再参与鉴权或作用域隔离。
    let s = new_test_server();
    let r = send(
        &s.router,
        Method::GET,
        "/windows",
        None,
        &[("X-Role", "owner")],
        None,
    )
    .await;
    assert_eq!(r.code(), 401);
    let r = send(
        &s.router,
        Method::POST,
        "/windows",
        Some(&s.key),
        &[("X-Role", "viewer"), ("X-Workspace", "ws_other")],
        Some(json!({"name": "hdr"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
}

#[tokio::test]
async fn health_shape_and_unauthenticated() {
    // 未鉴权 `/health` 收敛为 `{"ok": true}`，不回显 kernel 路径、计数或实例数。
    let s = new_test_server();
    let r = do_req(&s, "GET", "/health", "", None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json, json!({"ok": true}));

    let _ = do_req(&s, "POST", "/windows", &s.key, Some(json!({"name": "h"}))).await;
    let _ = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"protocol": "http", "host": "1.1.1.1", "port": 80})),
    )
    .await;
    let _ = do_req(&s, "POST", "/groups", &s.key, Some(json!({"name": "g"}))).await;
    let r = do_req(&s, "GET", "/health", "", None).await;
    assert_eq!(r.json, json!({"ok": true}));
}

#[tokio::test]
async fn empty_api_key_disables_auth_like_go() {
    // Go：`if cur != "" && !apiKeyMatches(cur, tok)` —— 当前 key 为空时鉴权整体放行。
    let s = new_test_server();
    s.app.set_key("");
    let r = do_req(&s, "GET", "/windows", "", None).await;
    assert_eq!(r.code(), 200);
}

#[tokio::test]
async fn raw_body_helpers_smoke() {
    // 鉴权之外给 common 的原始 body 通道留一条烟雾测试（空 body 的 POST /windows 走 400 invalid）。
    let s = new_test_server();
    let r = do_h(&s, "POST", "/windows", &s.key, &[], None).await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    let raw = send_raw(
        &s.router,
        Method::POST,
        "/windows",
        Some(&s.key),
        &[("X-Dummy", "1")],
        Some(("application/json", Body::from("{not json"))),
    )
    .await;
    assert_eq!(raw.code(), 400);
    assert_eq!(raw.err_code(), "bad_request");
    let _: Value = raw.json;
}

async fn send_custom(
    router: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(axum::http::HeaderName, axum::http::HeaderValue)],
    body: Option<Value>,
) -> common::Resp {
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let mut rb = axum::http::Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        rb = rb.header(k.clone(), v.clone());
    }
    let b = match body {
        Some(v) => {
            rb = rb.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&v).expect("serialize"))
        }
        None => Body::empty(),
    };
    let req = rb.body(b).expect("build request");
    let resp = router.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let hdrs = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let json = serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null);
    common::Resp {
        status,
        headers: hdrs,
        raw,
        json,
    }
}

fn hv(k: &str, v: &str) -> (axum::http::HeaderName, axum::http::HeaderValue) {
    (
        axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
        axum::http::HeaderValue::from_str(v).unwrap(),
    )
}

#[test]
fn is_loopback_host_rules() {
    use whorl_server::app::is_loopback_host;
    for ok in [
        "localhost",
        "LOCALHOST",
        "127.0.0.1",
        "[::1]",
        "127.0.0.1:52800",
        "localhost:52800",
        "LocalHost:0",
        "[::1]:52800",
        " [::1]:65535 ",
        "127.0.0.1:65535",
    ] {
        assert!(is_loopback_host(ok), "{ok} 应判为回环");
    }
    for bad in [
        "",
        "   ",
        "evil.com",
        "evil.com:52800",
        "127.0.0.1.evil.com",
        "127.0.0.1:badport",
        "0.0.0.0:52800",
        "[::1]:bad",
        "[::1]:",
        "127.0.0.1:",
        "127.0.0.1:65536",
        "127.0.0.1:99999",
        "127.0.0.1@evil.com",
        "::1",
        "[::2]:52800",
        "[::1",
        "[::1]extra",
    ] {
        assert!(!is_loopback_host(bad), "{bad} 不应判为回环");
    }
}

#[tokio::test]
async fn host_header_must_be_loopback() {
    use whorl_server::{App, Config, build_router};

    let ui = tempfile::tempdir().unwrap();
    std::fs::write(ui.path().join("index.html"), "<h1>whorl ui</h1>").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = whorl_store::Store::open(dir.path()).unwrap();
    let mut cfg = Config::new(store, "secret-key");
    cfg.ui_dir = ui.path().to_string_lossy().into_owned();
    let router = build_router(std::sync::Arc::new(App::new(cfg)));

    for bad in [
        "evil.com:52800",
        "evil.com",
        "127.0.0.1.evil.com",
        "0.0.0.0:52800",
    ] {
        for path in ["/health", "/windows", "/openapi.json", "/", "/index.html"] {
            let r = send_custom(
                &router,
                Method::GET,
                path,
                &[hv("host", bad), hv("authorization", "Bearer secret-key")],
                None,
            )
            .await;
            assert_eq!(r.code(), 403, "Host {bad} {path}: {}", r.raw);
            assert_eq!(r.err_msg(), "拒绝非回环 Host 头");
        }
    }

    for good in ["127.0.0.1:52800", "localhost:52800", "[::1]:52800"] {
        let h = send_custom(&router, Method::GET, "/health", &[hv("host", good)], None).await;
        assert_eq!(h.code(), 200, "{good} /health: {}", h.raw);
        let w = send_custom(
            &router,
            Method::GET,
            "/windows",
            &[hv("host", good), hv("authorization", "Bearer secret-key")],
            None,
        )
        .await;
        assert_eq!(w.code(), 200, "{good} /windows: {}", w.raw);
        let s = send_custom(
            &router,
            Method::GET,
            "/index.html",
            &[hv("host", good)],
            None,
        )
        .await;
        assert_eq!(s.code(), 200, "{good} /index.html: {}", s.raw);
        assert!(s.raw.contains("whorl ui"));
    }
}

#[tokio::test]
async fn cross_origin_write_requests_rejected_and_null_filtered() {
    use whorl_server::{App, Config, build_router};

    let dir = tempfile::tempdir().unwrap();
    let store = whorl_store::Store::open(dir.path()).unwrap();
    let mut cfg = Config::new(store, "");
    cfg.allowed_origins = vec![
        "http://127.0.0.1:5173".into(),
        "null".into(),
        "NULL".into(),
        " Null ".into(),
        "*".into(),
    ];
    let app = std::sync::Arc::new(App::new(cfg));
    assert!(!app.allowed_origins.contains("null"));
    assert!(!app.allowed_origins.contains("NULL"));
    assert!(!app.allowed_origins.contains("Null"));
    assert!(!app.allowed_origins.contains("*"));
    assert!(app.allowed_origins.contains("http://127.0.0.1:5173"));
    let router = build_router(app);

    // 空 api_key 模式下跨源写仍 403。
    for origin in ["https://evil.example", "null", "http://evil.example:52800"] {
        for (method, path) in [
            (Method::POST, "/windows"),
            (Method::PUT, "/settings"),
            (Method::DELETE, "/windows/nope"),
            (Method::PATCH, "/settings"),
        ] {
            let r = send_custom(
                &router,
                method.clone(),
                path,
                &[hv("host", "127.0.0.1:52800"), hv("origin", origin)],
                Some(json!({"name": "evil"})),
            )
            .await;
            assert_eq!(r.code(), 403, "{method} {path} Origin {origin}: {}", r.raw);
            assert_eq!(r.err_msg(), "拒绝跨源写请求");
        }
    }

    // 非 UTF-8 Origin → 403。
    let non_utf8 = send_custom(
        &router,
        Method::POST,
        "/windows",
        &[
            hv("host", "127.0.0.1:52800"),
            (
                axum::http::header::ORIGIN,
                axum::http::HeaderValue::from_bytes(b"\xff\xfe").unwrap(),
            ),
        ],
        Some(json!({"name": "raw"})),
    )
    .await;
    assert_eq!(non_utf8.code(), 403);

    // 无 Origin 的同源/本机客户端写请求不受影响。
    let no_origin = send_custom(
        &router,
        Method::POST,
        "/windows",
        &[hv("host", "127.0.0.1:52800")],
        Some(json!({"name": "no-origin"})),
    )
    .await;
    assert_eq!(no_origin.code(), 201, "{}", no_origin.raw);

    // 与回环 Host 严格同源的 Origin 放行。
    for (host, origin) in [
        ("127.0.0.1:52800", "http://127.0.0.1:52800"),
        ("localhost:52800", "http://localhost:52800"),
        ("[::1]:52800", "https://[::1]:52800"),
    ] {
        let r = send_custom(
            &router,
            Method::POST,
            "/windows",
            &[hv("host", host), hv("origin", origin)],
            Some(json!({"name": "same-origin"})),
        )
        .await;
        assert_eq!(r.code(), 201, "{host} {origin}: {}", r.raw);
    }

    // 白名单 Origin 放行并回显 ACAO。
    let allowed = send_custom(
        &router,
        Method::POST,
        "/windows",
        &[
            hv("host", "127.0.0.1:52800"),
            hv("origin", "http://127.0.0.1:5173"),
        ],
        Some(json!({"name": "allowlisted"})),
    )
    .await;
    assert_eq!(allowed.code(), 201, "{}", allowed.raw);
    assert_eq!(
        allowed.header("access-control-allow-origin"),
        "http://127.0.0.1:5173"
    );

    // 非白名单 Origin 读请求（GET）仍照常处理，仅不发 ACAO。
    let get = send_custom(
        &router,
        Method::GET,
        "/windows",
        &[
            hv("host", "127.0.0.1:52800"),
            hv("origin", "https://evil.example"),
        ],
        None,
    )
    .await;
    assert_eq!(get.code(), 200);
    assert_eq!(get.header("access-control-allow-origin"), "");
}

#[tokio::test]
async fn write_requests_reject_query_api_key() {
    let s = new_test_server();
    let q = format!("/windows?api_key={}", s.key);

    let post_q = send(
        &s.router,
        Method::POST,
        &q,
        None,
        &[],
        Some(json!({"name": "q"})),
    )
    .await;
    assert_eq!(post_q.code(), 401, "{}", post_q.raw);

    let put = send_raw(
        &s.router,
        Method::PUT,
        &format!("/settings?api_key={}", s.key),
        None,
        &[],
        Some(("application/json", Body::from("{}"))),
    )
    .await;
    assert_eq!(put.code(), 401);

    let del = send_raw(
        &s.router,
        Method::DELETE,
        &format!("/windows/nope?api_key={}", s.key),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(del.code(), 401);

    // 带 Bearer 头时写请求正常放行（Authorization 优先于 query）。
    let post_auth = send(
        &s.router,
        Method::POST,
        "/windows",
        Some(&s.key),
        &[],
        Some(json!({"name": "bearer"})),
    )
    .await;
    assert_eq!(post_auth.code(), 201, "{}", post_auth.raw);

    // GET 也不再支持 `?api_key=`。
    let get_q = send(&s.router, Method::GET, &q, None, &[], None).await;
    assert_eq!(get_q.code(), 401, "{}", get_q.raw);
}

#[tokio::test]
async fn follow_store_api_key_survives_in_process_writes_and_fails_closed() {
    let s = new_test_server();
    let mut cfg = whorl_server::Config::new(s.app.store.clone(), s.key.clone());
    cfg.follow_store_api_key = true;
    let router = whorl_server::build_router(std::sync::Arc::new(whorl_server::App::new(cfg)));

    // 进程内写盘（创建窗口）后鉴权仍立即放行。
    let created = send(
        &router,
        Method::POST,
        "/windows",
        Some(&s.key),
        &[],
        Some(json!({"name": "after-write"})),
    )
    .await;
    assert_eq!(created.code(), 201, "{}", created.raw);

    let listed = send(&router, Method::GET, "/windows", Some(&s.key), &[], None).await;
    assert_eq!(listed.code(), 200, "{}", listed.raw);

    // 进程内重置 api-key 后旧 key 立刻 401、新 key 立刻 200。
    let new_key = s.app.store.reset_api_key().expect("reset key");
    let old_req = send(&router, Method::GET, "/windows", Some(&s.key), &[], None).await;
    assert_eq!(old_req.code(), 401);
    let new_req = send(&router, Method::GET, "/windows", Some(&new_key), &[], None).await;
    assert_eq!(new_req.code(), 200);

    // 主文件损坏时 fail-closed 返回 401。
    std::fs::write(s.dir.path().join(whorl_store::FILE_STORE), b"corrupt").unwrap();
    let corrupt_req = send(&router, Method::GET, "/windows", Some(&new_key), &[], None).await;
    assert_eq!(corrupt_req.code(), 401);
}
