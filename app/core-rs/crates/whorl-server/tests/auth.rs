//! 翻译 Go server_test.go：鉴权、错误信封、CORS、api-key 端点（鉴权相关部分）。
//! 用例名与 Go 侧一一对应（`test_<go 名>`），便于逐条对照。

mod common;

use axum::body::Body;
use axum::http::Method;
use common::{TestServer, do_h, do_req, new_test_server, send, send_raw};
use serde_json::{Value, json};
use whorl_store::{KEY_PREFIX, KEY_PREFIX_LEGACY};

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
        "Authorization,Content-Type,X-Workspace"
    );
    assert_eq!(r.header("access-control-max-age"), "600");
    // 无 Authorization 头时 ?api_key= 可用（curl / 浏览器直接点）。
    let ok = send(
        &s.router,
        Method::GET,
        &format!("/windows?api_key={}", s.key),
        None,
        &[],
        None,
    )
    .await;
    assert_eq!(ok.code(), 200);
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
async fn test_api_key_legacy_prefix_still_valid() {
    // Go TestAPIKeyLegacyPrefixStillValid：api-key 前缀改名兼容锁（走真实 HTTP）。
    let s = new_test_server();
    assert!(s.key.starts_with(KEY_PREFIX), "新签发 key 应带 whorl_ 前缀");
    let body = s.key.trim_start_matches(KEY_PREFIX).to_string();
    let legacy_tok = format!("{KEY_PREFIX_LEGACY}{body}");
    let legacy_cur = format!("{KEY_PREFIX_LEGACY}{body}");
    let cases: [(&str, &str, Option<&str>, u16); 7] = [
        ("新 key + 新 token", &s.key, Some(&s.key), 200),
        ("新 key + 旧前缀 token", &s.key, Some(&legacy_tok), 200),
        ("旧 key + 旧 token", &legacy_cur, Some(&legacy_tok), 200),
        ("旧 key + 新前缀 token", &legacy_cur, Some(&s.key), 200),
        (
            "主体不同",
            &s.key,
            Some(&format!("{KEY_PREFIX}deadbeef")),
            401,
        ),
        ("无前缀 token", &s.key, Some(&body), 401),
        ("空 token", &s.key, None, 401),
    ];
    let original = s.key.clone();
    for (name, cur, tok, want) in cases {
        s.app.set_key(cur);
        // 探针用 GET /settings（本轮已实现；/apiKey 仍是 501 占位）。
        let r = send(&s.router, Method::GET, "/settings", tok, &[], None).await;
        assert_eq!(r.code(), want, "{name}: body={}", r.raw);
        // 纯函数口径与 HTTP 结果一致。
        assert_eq!(auth_case(&s, cur, tok), want, "{name}");
    }
    s.app.set_key(&original);
    // 还原后原 key 仍可用。
    let r = do_req(&s, "GET", "/settings", &original, None).await;
    assert_eq!(r.code(), 200);
}

#[tokio::test]
async fn test_api_key_requires_auth() {
    // Go TestAPIKeyRequiresAuth：无 key 一律 401 + JSON 错误；带 key 的 /apiKey 回真 JSON。
    let s = new_test_server();
    for p in [
        "/apiKey",
        "/apiKey/reset",
        "/sync",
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
async fn roles_ignored_when_header_disabled() {
    // TestRoleHeaderDisabledByDefault 的前置：默认形态下无 key 仍是 401（X-Role 不绕过鉴权）。
    let s = common::new_test_server_no_role_header();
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
}

#[tokio::test]
async fn health_shape_and_unauthenticated() {
    // Go handleHealth：ok/service/version/windows/proxies/groups/kernel/time/running。
    let s = new_test_server();
    let r = do_req(&s, "GET", "/health", "", None).await;
    assert_eq!(r.code(), 200);
    let j = &r.json;
    assert_eq!(j["ok"], true);
    assert_eq!(j["service"], "whorl");
    assert_eq!(j["version"], "0.1.0");
    assert_eq!(j["windows"], 0);
    assert_eq!(j["proxies"], 0);
    assert_eq!(j["groups"], 0);
    assert_eq!(j["kernel"], "/x/chrome");
    assert_eq!(j["running"], 0);
    let t = j["time"].as_str().expect("time 字符串");
    // RFC3339：YYYY-MM-DDTHH:MM:SS(Z|±HH:MM)
    assert!(t.len() >= 20, "time={t}");
    assert_eq!(&t[4..5], "-");
    assert_eq!(&t[10..11], "T");
    // 建一个窗口 + 代理 + 分组后计数变化。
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
    assert_eq!(r.json["windows"], 1);
    assert_eq!(r.json["proxies"], 1);
    assert_eq!(r.json["groups"], 1);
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
