//! 契约 golden：OpenAPI spec 与 Go 导出逐值相等；路由表与 Go `server.go` 解析结果逐项相等。

mod common;

use axum::http::Method;
use common::{do_h, new_test_server, send, testdata_dir};

/// 递归按键字典序重排对象（`serde_json` 开了 `preserve_order`，Map 保持插入序；
/// Go 的 `encoding/json` 对 map 按字典序输出，这里对齐成同一种确定性文本）。
fn canonicalize(v: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for k in keys {
                out.insert(k.clone(), canonicalize(&m[k]));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(canonicalize).collect()),
        other => other.clone(),
    }
}

#[test]
fn openapi_json_matches_go_golden() {
    let dir = testdata_dir();
    // 直接比进程内 spec（不经 HTTP），再单独验证 HTTP 端点返回同一个对象。
    // 两侧都是"解析后的值"的确定性文本：键字典序、关闭 HTML 转义、两空格缩进。
    let actual = canonicalize(whorl_server::openapi::spec());
    whorl_golden::assert_json(&dir, "server/openapi.json", &actual);
}

#[test]
fn openapi_counts() {
    let spec = whorl_server::openapi::spec();
    let paths = spec["paths"].as_object().expect("paths").len();
    let schemas = spec["components"]["schemas"]
        .as_object()
        .expect("schemas")
        .len();
    let mut writes = 0;
    let mut with_body = 0;
    for raw in spec["paths"].as_object().expect("paths").values() {
        for (m, op) in raw.as_object().expect("ops") {
            if matches!(m.as_str(), "post" | "put" | "patch") {
                writes += 1;
                if op.get("requestBody").is_some() {
                    with_body += 1;
                }
            }
        }
    }
    assert_eq!(paths, 70, "paths");
    assert_eq!(schemas, 23, "schemas");
    assert_eq!(writes, 50, "写操作");
    assert_eq!(with_body, 50, "带 requestBody 的写操作");
}

#[test]
fn route_table_matches_go_golden() {
    let dir = testdata_dir();
    // Go 历史 routes.txt 的 94 条必须是当前 ROUTES 的子集：Whorl 原生新增路由
    // （/sync/start、/sync/stop、/sync/status）不阻挡历史契约，但历史路由一条都不能丢。
    let golden: Vec<String> = whorl_golden::load_text(&dir, "server/routes.txt")
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    assert_eq!(golden.len(), 94, "Go 历史 routes.txt 应有 94 条");
    let actual = whorl_server::route_table();
    for r in &golden {
        assert!(actual.contains(r), "历史路由缺失: {r}");
    }
    // 已实现集合必须覆盖全部 97 条路由（与 tests/routes.rs 的 `== 97` 同口径）。
    assert_eq!(whorl_server::IMPLEMENTED_ROUTES.len(), 97);
}

#[test]
fn route_table_is_wellformed_and_consistent() {
    // Rust 已成为唯一实现：对路由表做自洽断言（不再读取已删除的 Go 源文件）。
    let routes = whorl_server::route_table();
    assert_eq!(routes.len(), 97, "路由数");
    let mut sorted = routes.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), routes.len(), "路由表存在重复项");
    for r in &routes {
        let (m, p) = r.split_once(' ').expect("`METHOD /path` 形态");
        assert!(
            matches!(
                m,
                "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS"
            ),
            "非法方法: {m}"
        );
        assert!(p.starts_with('/'), "路径必须以 / 开头: {r}");
    }
    let mut impl_sorted: Vec<String> = whorl_server::IMPLEMENTED_ROUTES
        .iter()
        .map(|s| s.to_string())
        .collect();
    impl_sorted.sort();
    assert_eq!(
        sorted, impl_sorted,
        "route_table 与 IMPLEMENTED_ROUTES 的集合必须一致"
    );
}

#[tokio::test]
async fn openapi_http_matches_in_process_spec() {
    let s = new_test_server();
    let r = send(&s.router, Method::GET, "/openapi.json", None, &[], None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(&r.json, whorl_server::openapi::spec());
    assert!(r.header("content-type").starts_with("application/json"));
    assert!(r.raw.ends_with('\n'), "Go json.Encoder 末尾带换行");
}

#[tokio::test]
async fn openapi_has_request_bodies_on_every_write() {
    // 翻译 Go server_test.go:1796 TestOpenAPIHasRequestBodies。
    let s = new_test_server();
    let r = do_h(&s, "GET", "/openapi.json", &s.key, &[], None).await;
    assert_eq!(r.code(), 200);
    let paths = r.json["paths"].as_object().expect("paths");
    let mut with_body = 0;
    let mut writes = 0;
    let mut fallback = 0;
    let mut missing = Vec::new();
    for (p, raw) in paths {
        for (m, op) in raw.as_object().expect("ops") {
            if !matches!(m.as_str(), "post" | "put" | "patch") {
                continue;
            }
            writes += 1;
            let Some(body) = op.get("requestBody").and_then(|v| v.as_object()) else {
                missing.push(format!("{m} {p}"));
                continue;
            };
            with_body += 1;
            assert_eq!(body.get("required"), Some(&serde_json::json!(true)));
            let schema = &body["content"]["application/json"]["schema"];
            if schema["$ref"] == "#/components/schemas/JSONObject" {
                fallback += 1;
            }
        }
    }
    assert!(missing.is_empty(), "缺 requestBody: {missing:?}");
    assert_eq!(writes, 50);
    assert_eq!(with_body, 50);
    assert!(fallback > 0 && fallback < with_body);
    let schemas = r.json["components"]["schemas"]
        .as_object()
        .expect("schemas");
    assert_eq!(schemas.len(), 23);
    for name in [
        "WindowCreate",
        "Account",
        "Member",
        "Quota",
        "Network",
        "JSONObject",
        "Error",
    ] {
        assert!(schemas.contains_key(name), "缺 schema {name}");
    }
    // 已登记的写操作不是兜底。
    assert_eq!(
        r.json["paths"]["/workspaces/{id}/members"]["post"]["requestBody"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/Member"
    );
    assert_eq!(
        r.json["paths"]["/windows/{id}"]["put"]["requestBody"]["description"],
        "局部更新，白名单字段与创建同一份（applyPatch）。"
    );
}

#[tokio::test]
async fn openapi_stays_public_without_key() {
    // 翻译 TestOpenAPIStaysPublic（本轮无 --ui，仅无 key 分支）。
    let s = new_test_server();
    let r = send(&s.router, Method::GET, "/openapi.json", None, &[], None).await;
    assert_eq!(r.code(), 200);
    assert!(r.json.get("openapi").is_some());
}
