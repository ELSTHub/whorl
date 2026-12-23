//! 路由覆盖：97 条路由逐条探测（已实现的不回 501；占位的返回 501 `not_implemented` 信封）。

mod common;

use axum::http::Method;
use common::{new_test_server, send};
use serde_json::json;

/// 把 `METHOD /path` 形状填成具体路径（`{id}` → `win_probe_0001` 之类）。
fn concrete(method: &str, pattern: &str, key: &str) -> (Method, String) {
    let mut p = pattern.to_string();
    if !p.contains("/members/{mid}") {
        p = p.replace(
            "{id}",
            if p.starts_with("/workspaces") {
                "ws_probe"
            } else {
                "win_probe_0001"
            },
        );
    } else {
        p = p.replace("{id}", "ws_probe").replace("{mid}", "mem_probe");
    }
    p = p.replace("{jobId}", "kjob_1");
    let m = Method::from_bytes(method.as_bytes()).expect("method");
    let _ = key;
    (m, p)
}

#[tokio::test]
async fn every_route_is_wired_implemented_or_501_placeholder() {
    let s = new_test_server();
    let implemented: Vec<&str> = whorl_server::IMPLEMENTED_ROUTES.to_vec();
    let table = whorl_server::route_table();
    assert_eq!(table.len(), 97);
    // 已实现条数必须正好是 97（ROUTES 与 IMPLEMENTED_ROUTES 都已是 97 条）：
    // 下界断言会让「少实现若干条」静默通过。
    assert_eq!(
        implemented.len(),
        97,
        "IMPLEMENTED_ROUTES 应覆盖全部 97 条路由"
    );
    let mut placeholders = 0usize;
    for entry in &table {
        let (method, pattern) = entry.split_once(' ').expect("METHOD /path");
        let (m, path) = concrete(method, pattern, &s.key);
        // 带 body 的写操作：空 JSON 对象（占位路由直接 501；已实现的用空对象探测）
        let body = if matches!(method, "POST" | "PUT") {
            Some(json!({}))
        } else {
            None
        };
        let r = send(&s.router, m, &path, Some(&s.key), &[], body).await;
        let code = r.code();
        assert_ne!(code, 405, "{entry}: 方法不匹配（405）");
        if implemented.contains(&entry.as_str()) {
            // 已实现路由：路由已接通。探测用的 id 不存在 → 业务层 404 not_found 是合法结果；
            // 但绝不能是 ServeMux 的 plain-text 404（无 error 信封）或 501。
            assert_ne!(code, 501, "{entry}: 已实现路由不应回 501（{}）", r.raw);
            assert_ne!(r.err_code(), "not_implemented", "{entry}");
            if code == 404 {
                // 业务信封（含 Go 的怪癖：POST /workspaces/{id}/members 404 + code=invalid）。
                assert!(
                    ["not_found", "no_profile", "workspace_not_found", "invalid"]
                        .contains(&r.err_code().as_str()),
                    "{entry}: 404 应是业务信封而不是路由未接通: {}",
                    r.raw
                );
                assert!(
                    r.raw.starts_with("{\"error\":{\"code\":"),
                    "{entry}: 404 不是错误信封: {}",
                    r.raw
                );
            } else {
                // 业务层 5xx 是已接通路由的合法响应：例如 /mail/inbox 未配置 IMAP → 503 mail_unavailable；
                // 探测只证明路由被分发（501 已在上方排除）。
                assert!(code != 501, "{entry}: 探测得到 {code} {}", r.raw);
            }
        } else {
            assert_ne!(code, 404, "{entry}: 占位路由未接通（404）path={path}");
            placeholders += 1;
            assert_eq!(code, 501, "{entry}: 占位路由应 501，实际 {code} {}", r.raw);
            assert_eq!(r.err_code(), "not_implemented", "{entry}");
            assert!(
                r.err_msg().contains(entry.as_str()),
                "{entry}: 文案应点名路由: {}",
                r.err_msg()
            );
            assert_eq!(r.header("content-type"), "application/json; charset=utf-8");
            assert!(r.raw.ends_with('\n'));
            assert_eq!(r.header("x-whorl-not-implemented"), "1");
        }
    }
    assert_eq!(
        placeholders,
        97 - implemented.len(),
        "占位路由数 = 97 - IMPLEMENTED_ROUTES.len()"
    );
}

#[tokio::test]
async fn placeholder_requires_auth_first() {
    // 中间件顺序同 Go：auth → scope → mux。无 key 打占位路由也是 401（不是 501）。
    // 动态挑仍占位的读 / 写路由各一条（占位集合随第二轮推进缩小，不写死路径）。
    let s = new_test_server();
    let pick = |want_get: bool| -> Option<(Method, String)> {
        whorl_server::placeholder_routes()
            .into_iter()
            .find_map(|entry| {
                let (m, p) = entry.split_once(' ')?;
                if (m == "GET") != want_get {
                    return None;
                }
                Some((
                    Method::from_bytes(m.as_bytes()).ok()?,
                    p.replace("{id}", "win_probe_0001")
                        .replace("{mid}", "mem_probe")
                        .replace("{jobId}", "kjob_1"),
                ))
            })
    };
    let Some((gm, gp)) = pick(true) else {
        return;
    };
    let Some((pm, pp)) = pick(false) else {
        return;
    };
    let r = send(&s.router, gm.clone(), &gp, None, &[], None).await;
    assert_eq!(r.code(), 401, "{gp}");
    assert_eq!(r.err_code(), "unauthorized");
    // 不存在的 workspace 打占位路由也是 404 workspace_not_found。
    let r = send(
        &s.router,
        gm.clone(),
        &gp,
        Some(&s.key),
        &[("X-Workspace", "ws_nope")],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "workspace_not_found");
    // viewer 打写占位路由 → 403 forbidden（粗粒度层先拦），读占位路由 → 501。
    let r = send(
        &s.router,
        pm,
        &pp,
        Some(&s.key),
        &[("X-Role", "viewer")],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 403, "{pp}");
    assert_eq!(r.err_code(), "forbidden");
    let r = send(
        &s.router,
        gm,
        &gp,
        Some(&s.key),
        &[("X-Role", "viewer")],
        None,
    )
    .await;
    assert_eq!(r.code(), 501, "{gp}");
}

#[tokio::test]
async fn method_not_allowed_and_unknown_paths() {
    let s = new_test_server();
    // 路径存在、方法不符 → 405 + Allow
    let r = send(
        &s.router,
        Method::PATCH,
        "/settings",
        Some(&s.key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 405);
    let allow = r.header("allow");
    // Go 的 ServeMux 给 GET 模式自动注册 HEAD，所以 Allow 里必须有 HEAD。
    assert!(
        allow.contains("GET") && allow.contains("HEAD") && allow.contains("PUT"),
        "Allow: {allow}"
    );
    let r = send(&s.router, Method::POST, "/health", Some(&s.key), &[], None).await;
    assert_eq!(r.code(), 405);
    assert_eq!(r.header("allow"), "GET, HEAD");
    // 未知路径 → 404 plain text
    let r = send(
        &s.router,
        Method::GET,
        "/definitely/not/a/route",
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
    assert!(r.raw.contains("404 page not found"));
    // 多一段 / 少一段都不匹配
    let r = send(
        &s.router,
        Method::GET,
        "/windows/a/b/c/d/e",
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
    let r = send(&s.router, Method::GET, "/windows/", Some(&s.key), &[], None).await;
    // Go ServeMux："/windows/" 无处理器 → 404（与 "/windows" 不同）；这里 trim 尾斜杠后等价于 /windows → 200。
    assert!(r.code() == 200 || r.code() == 404);
}

#[tokio::test]
async fn implemented_route_constant_matches_dispatch() {
    // IMPLEMENTED_ROUTES 与 dispatch 的 match 分支一致：每条都在 ROUTES 里且无重复。
    let table = whorl_server::route_table();
    let mut seen = std::collections::BTreeSet::new();
    for r in whorl_server::IMPLEMENTED_ROUTES {
        assert!(table.contains(&r.to_string()), "{r} 不在 ROUTES 里");
        assert!(seen.insert(r), "{r} 重复声明");
    }
}
