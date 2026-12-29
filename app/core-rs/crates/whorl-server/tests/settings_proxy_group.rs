//! 翻译 Go server_test.go / shipfinal_test.go 的 settings、proxies、groups 用例。

mod common;

use common::{do_req, new_test_server, unlock_proxy_fingerprint};
use serde_json::{Value, json};

fn items(v: &Value) -> &Vec<Value> {
    v["items"].as_array().expect("items 应为数组")
}

#[tokio::test]
async fn test_groups_and_settings() {
    // Go TestGroupsAndSettings：分组 CRUD + 设置读写。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/groups",
        &s.key,
        Some(json!({"name": "电商A", "color": "#4F8"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["workspaceId"], "default");
    assert_eq!(r.json["count"], 0);
    assert_eq!(r.json["color"], "#4F8");
    let gid = r.json["id"].as_str().unwrap().to_string();
    assert!(gid.starts_with("grp_"));
    assert!(r.json["createdAt"].as_i64().unwrap() > 0);
    assert!(r.json["updatedAt"].as_i64().unwrap() > 0);

    let r = do_req(&s, "POST", "/groups", &s.key, Some(json!({"name": "  "}))).await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    assert_eq!(r.err_msg(), "name 必填");

    let r = do_req(
        &s,
        "PUT",
        &format!("/groups/{gid}"),
        &s.key,
        Some(json!({"name": "改名"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["name"], "改名");
    assert_eq!(r.json["id"], gid.as_str());
    assert_eq!(
        r.json["color"], "",
        "PUT 是整对象覆盖：没传的 color 变零值（同 Go）"
    );
    assert_eq!(
        r.json["workspaceId"], "",
        "PUT 不传 workspaceId → 落成空串（空 = default，同 Go）"
    );
    assert_eq!(r.json["count"], 0);
    // 空名沿用旧名
    let r = do_req(
        &s,
        "PUT",
        &format!("/groups/{gid}"),
        &s.key,
        Some(json!({"color": "#000"})),
    )
    .await;
    assert_eq!(r.json["name"], "改名");
    // 列表
    let r = do_req(&s, "GET", "/groups", &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["total"], 1);
    assert_eq!(r.json["workspace"], "default");
    assert_eq!(items(&r.json)[0]["id"], gid.as_str());
    // 删
    let r = do_req(&s, "DELETE", &format!("/groups/{gid}"), &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["deleted"], gid.as_str());
    let r = do_req(&s, "DELETE", &format!("/groups/{gid}"), &s.key, None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), format!("分组不存在: {gid}"));
    let r = do_req(
        &s,
        "PUT",
        &format!("/groups/{gid}"),
        &s.key,
        Some(json!({"name": "x"})),
    )
    .await;
    assert_eq!(r.code(), 404);

    // 设置
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["hasApiKey"], true);
    for k in [
        "apiAddr",
        "kernelPath",
        "defaultOsType",
        "defaultCore",
        "headless",
        "display",
        "startPort",
        "portSpan",
        "verifyOnOpen",
        "home",
        "hasApiKey",
        "apiKeyCreatedAt",
        "theme",
        "ipCheckService",
        "cacheDir",
        "cleanCycle",
        "diskLimit",
        "memoryLimit",
        "autoStart",
        "language",
        "shortcut",
    ] {
        assert!(r.json.get(k).is_some(), "settings 缺字段 {k}");
    }
    assert!(r.json.get("apiKey").is_none(), "settings 不回显 apiKey");
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({"headless": true, "startPort": 9400})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["settings"]["headless"], true);
    assert_eq!(r.json["settings"]["startPort"], 9400);
}

#[tokio::test]
async fn settings_view_defaults_and_validation() {
    let s = new_test_server();
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    let j = &r.json;
    // 零值兜底（Go orStr / orInt）
    assert_eq!(
        j["kernelPath"], "/x/chrome",
        "空 kernelPath → cfg.KernelPath"
    );
    assert_eq!(j["defaultOsType"], "windows");
    assert_eq!(j["defaultCore"], "chrome");
    assert_eq!(j["startPort"], 9300);
    assert_eq!(j["portSpan"], 100);
    assert_eq!(j["headless"], false);
    // 新建 key 后 createdAt 是 RFC3339 字符串（Go：`time.UnixMilli(created).Format(time.RFC3339)`）
    assert!(j["apiKeyCreatedAt"].is_string());
    assert_eq!(j["home"], s.dir.path().to_string_lossy().as_ref());
    // apiKeyCreatedAt 形状：本地时区 RFC3339（带偏移）或 Z 结尾
    let ts = j["apiKeyCreatedAt"].as_str().unwrap();
    assert!(ts.len() >= 20 && ts.contains('T'), "RFC3339: {ts}");

    // 校验：非法 defaultOsType / defaultCore / startPort 范围
    for (body, msg) in [
        (
            json!({"defaultOsType": "beos"}),
            "defaultOsType 必须是 windows|macos|linux",
        ),
        (
            json!({"defaultCore": "gecko"}),
            "defaultCore 必须是 chrome|forward",
        ),
        (json!({"startPort": 0}), "startPort 必须在 1..65535"),
        (json!({"startPort": 65536}), "startPort 必须在 1..65535"),
        (json!({"startPort": -1}), "startPort 必须在 1..65535"),
    ] {
        let r = do_req(&s, "PUT", "/settings", &s.key, Some(body)).await;
        assert_eq!(r.code(), 400, "{msg}: {}", r.raw);
        assert_eq!(r.err_code(), "invalid");
        assert_eq!(r.err_msg(), msg);
        // 校验失败不落盘
        assert_eq!(
            do_req(&s, "GET", "/settings", &s.key, None).await.json["startPort"],
            9300
        );
    }
    // 边界值合法
    for sp in [1, 65535] {
        let r = do_req(
            &s,
            "PUT",
            "/settings",
            &s.key,
            Some(json!({"startPort": sp})),
        )
        .await;
        assert_eq!(r.code(), 200, "{}", r.raw);
        assert_eq!(r.json["settings"]["startPort"], sp);
    }
    // 写 apiKey / 未知字段 → 拒绝（apiKey 不在这里改，Go DisallowUnknownFields）
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({"apiKey": "whorl_hacked"})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");
    assert_eq!(s.app.current_key(), s.key, "apiKey 不应被改");
    // defaultCore=forward 合法
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({"defaultCore": "forward"})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["settings"]["defaultCore"], "forward");
}

#[tokio::test]
async fn test_settings_patch_semantics() {
    // Go TestSettingsPatchSemantics：patch 语义，只改传了的键；偏好字段不抹掉 core 字段。
    let s = new_test_server();
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({"startPort": 9500, "kernelPath": "/k/chrome"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["settings"]["startPort"], 9500);
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({
            "ipCheckService": "https://api.ip.sb/geoip",
            "cacheDir": "/data/cache",
            "cleanCycle": 7,
            "diskLimit": 40,
            "memoryLimit": 3072,
            "autoStart": true,
            "theme": "dark",
        })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    assert_eq!(r.json["startPort"], 9500, "startPort 被偏好保存抹掉了");
    assert_eq!(r.json["kernelPath"], "/k/chrome", "kernelPath 被抹掉了");
    assert_eq!(r.json["ipCheckService"], "https://api.ip.sb/geoip");
    assert_eq!(r.json["cacheDir"], "/data/cache");
    assert_eq!(r.json["cleanCycle"], 7);
    assert_eq!(r.json["diskLimit"], 40);
    assert_eq!(r.json["memoryLimit"], 3072);
    assert_eq!(r.json["autoStart"], true);
    assert_eq!(r.json["theme"], "dark");
    assert_eq!(r.json["hasApiKey"], true, "hasApiKey 丢了");
    // 显式 false / 空串也要能写进去（指针判别）
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({"autoStart": false, "theme": ""})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["settings"]["autoStart"], false);
    assert_eq!(r.json["settings"]["theme"], "");
    // 落盘的 settings 里 apiKey 原样（只改允许的字段）
    assert_eq!(s.app.store.settings().api_key, s.key);
    // 全部 core 字段可写
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({
            "apiAddr": "127.0.0.1:52801", "defaultOsType": "macos", "headless": true,
            "display": ":99", "verifyOnOpen": true, "language": "zh-CN", "shortcut": "Ctrl+Shift+W",
        })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let j = &r.json["settings"];
    assert_eq!(j["apiAddr"], "127.0.0.1:52801");
    assert_eq!(j["defaultOsType"], "macos");
    assert_eq!(j["headless"], true);
    assert_eq!(j["display"], ":99");
    assert_eq!(j["verifyOnOpen"], true);
    assert_eq!(j["language"], "zh-CN");
    assert_eq!(j["shortcut"], "Ctrl+Shift+W");
}

#[tokio::test]
async fn test_create_proxy_rejects_invalid_input() {
    // Go TestCreateProxyRejectsInvalidInput：脏代理一条都不许落库。
    let s = new_test_server();
    let cases: [(&str, Value); 11] = [
        (
            "host 带空格",
            json!({"host": "not a host!!", "port": 99999}),
        ),
        ("host 空", json!({"host": "", "port": 8080})),
        ("host 全空白", json!({"host": "   ", "port": 8080})),
        ("port 0", json!({"host": "1.2.3.4", "port": 0})),
        ("port 65536", json!({"host": "1.2.3.4", "port": 65536})),
        ("port 负", json!({"host": "1.2.3.4", "port": -1})),
        (
            "protocol 不认识",
            json!({"host": "1.2.3.4", "port": 8080, "protocol": "ftp"}),
        ),
        (
            "host 太像 IP 但不是",
            json!({"host": "999.1.1.1", "port": 8080}),
        ),
        ("host 双点", json!({"host": "a..b", "port": 8080})),
        (
            "host 内部换行",
            json!({"host": "1.2.3.4\n5.6.7.8", "port": 8080}),
        ),
        (
            "host 内部制表符",
            json!({"host": "1.2.\t3.4", "port": 8080}),
        ),
    ];
    for (name, body) in cases {
        let r = do_req(&s, "POST", "/proxies", &s.key, Some(body)).await;
        assert_eq!(r.code(), 400, "{name}: 应 400，实际 {} {}", r.code(), r.raw);
        assert_eq!(r.err_code(), "invalid_proxy", "{name}");
        assert!(!r.err_msg().is_empty(), "{name}");
    }
    let r = do_req(&s, "GET", "/proxies", &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["total"], 0, "非法输入不该落库");
    // PUT 也走同一套校验
    let r = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"host": "1.2.3.4", "port": 8080})),
    )
    .await;
    let id = r.json["id"].as_str().unwrap().to_string();
    let r = do_req(
        &s,
        "PUT",
        &format!("/proxies/{id}"),
        &s.key,
        Some(json!({"host": "bad host", "port": 8080})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid_proxy");
    assert_eq!(
        s.app.store.get_proxy(&id).unwrap().host,
        "1.2.3.4",
        "校验失败不应改动已存代理"
    );
}

#[tokio::test]
async fn test_create_proxy_normalizes() {
    // Go TestCreateProxyNormalizes：socks5h → socks5、空 protocol → http、host 去空白。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"host": "  1.2.3.4  ", "port": 1080, "protocol": "SOCKS5H"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["protocol"], "socks5");
    assert_eq!(r.json["host"], "1.2.3.4");
    assert_eq!(r.json["name"], "1.2.3.4:1080");
    assert_eq!(r.json["raw"], "socks5://1.2.3.4:1080");
    assert_eq!(r.json["hasPassword"], false);
    assert_eq!(r.json["maskedPassword"], "");
    let r = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"host": "example.com", "port": 8080})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["protocol"], "http");
    assert!(r.json["id"].as_str().unwrap().starts_with("px_"));
    // [IPv6] 可接受
    let r = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"host": "[::1]", "port": 1080})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
}

#[tokio::test]
async fn create_proxy_assigns_unique_ids_even_for_copied_input() {
    let s = new_test_server();
    let mut body = json!({"id": "client-id", "host": "proxy.example.com", "port": 8080});
    let first = do_req(&s, "POST", "/proxies", &s.key, Some(body.clone())).await;
    assert_eq!(first.code(), 201);
    let id = first.json["id"].as_str().unwrap();
    assert_ne!(id, "client-id");
    body["id"] = json!(id);
    let second = do_req(&s, "POST", "/proxies", &s.key, Some(body)).await;
    assert_eq!(second.code(), 201);
    let copy_id = second.json["id"].as_str().unwrap();
    assert_ne!(id, copy_id);
    assert!(s.app.store.delete_proxy(copy_id).unwrap());
    assert!(s.app.store.get_proxy(id).is_some());
}

#[tokio::test]
async fn proxy_crud_roundtrip() {
    let s = new_test_server();
    unlock_proxy_fingerprint(&s);
    let r = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"name": "出口A", "protocol": "https", "host": "proxy.example.com", "port": 443, "username": "alice", "password": "pw", "remark": "r"})),
    )
    .await;
    assert_eq!(r.code(), 201);
    let id = r.json["id"].as_str().unwrap().to_string();
    assert_eq!(r.json["name"], "出口A");
    assert_eq!(r.json["account"], "alice");
    assert_eq!(r.json["hasPassword"], true);
    assert_eq!(r.json["raw"], "https://alice:***@proxy.example.com:443 r");
    assert_eq!(r.json.get("password"), None, "密码不回显");
    // 列表：items/total/workspace
    let r = do_req(&s, "GET", "/proxies", &s.key, None).await;
    assert_eq!(r.json["total"], 1);
    assert_eq!(r.json["workspace"], "default");
    let p = &items(&r.json)[0];
    assert_eq!(p["id"], id.as_str());
    assert_eq!(p["status"], "unknown", "lastCheckAt=0 → unknown");
    assert!(p.get("password").is_none());
    // PUT：空 name/protocol 沿用旧值；保留 createdAt
    let before = s.app.store.get_proxy(&id).unwrap();
    let r = do_req(
        &s,
        "PUT",
        &format!("/proxies/{id}"),
        &s.key,
        Some(json!({"host": "2.2.2.2", "port": 1080})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["host"], "2.2.2.2");
    assert_eq!(r.json["name"], "出口A", "空 name 沿用");
    assert_eq!(r.json["protocol"], "https", "空 protocol 沿用");
    assert_eq!(r.json["createdAt"], before.created_at);
    assert_eq!(
        r.json["username"], "",
        "PUT 是整对象覆盖：没传的 username 变零值（同 Go）"
    );
    assert_eq!(
        r.json["workspaceId"], "",
        "PUT 不传 workspaceId → 零值（空 = default，同 Go）"
    );
    let after = s.app.store.get_proxy(&id).unwrap();
    assert_eq!(after.host, "2.2.2.2");
    assert!(after.updated_at >= before.updated_at);
    // PUT 不存在的 id → 404
    let r = do_req(
        &s,
        "PUT",
        "/proxies/px_nope",
        &s.key,
        Some(json!({"host": "1.1.1.1", "port": 80})),
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_msg(), "代理不存在: px_nope");
    // 删除：引用它的窗口 proxyId 置空
    let w = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "bound", "proxyId": id})),
    )
    .await;
    let wid = w.json["id"].as_str().unwrap().to_string();
    assert_eq!(w.json["proxy"]["id"], id.as_str());
    let r = do_req(&s, "DELETE", &format!("/proxies/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["deleted"], id.as_str());
    assert!(s.app.store.get_window(&wid).unwrap().proxy_id.is_empty());
    let r = do_req(&s, "GET", &format!("/windows/{wid}"), &s.key, None).await;
    assert!(r.json["proxy"].is_null());
    // 再删 → 404
    let r = do_req(&s, "DELETE", &format!("/proxies/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
}

#[tokio::test]
async fn proxy_check_route_is_implemented_and_404_for_unknown_id() {
    let s = new_test_server();
    let r = do_req(&s, "POST", "/proxies/px_x/check", &s.key, None).await;
    // 第二轮已实现：未知代理走业务 404（不再 501 占位）。
    assert_eq!(r.code(), 404, "{}", r.raw);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), "代理不存在: px_x");
}

#[tokio::test]
#[ignore = "需要真实网络：POST /proxies/{id}/check 真连代理检测出口"]
async fn proxy_check_requires_network() {
    let s = new_test_server();
    let p = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"host": "127.0.0.1", "port": 1})),
    )
    .await;
    let id = p.json["id"].as_str().unwrap().to_string();
    let r = do_req(&s, "POST", &format!("/proxies/{id}/check"), &s.key, None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], false);
    assert!(r.json["error"].is_string());
}

#[tokio::test]
async fn default_proxy_settings_are_independent_and_validated() {
    let s = new_test_server();
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    assert_eq!(r.json["defaultProxyEnabled"], false);
    assert_eq!(r.json["defaultProxyProtocol"], "http");
    assert_eq!(r.json["defaultProxyHost"], "");
    assert_eq!(r.json["defaultProxyPort"], 0);
    assert_eq!(r.json["defaultProxyHasPassword"], false);
    assert!(r.json.get("defaultProxyPassword").is_none());

    // 全局「禁止切换代理与指纹」默认开启时仍可保存默认代理
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    assert_eq!(r.json["lockProxyFingerprint"], true);

    // 开启但缺 host/port → 400，不落盘
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({"defaultProxyEnabled": true})),
    )
    .await;
    assert_eq!(r.code(), 400);
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    assert_eq!(r.json["defaultProxyEnabled"], false);

    // 开启并保存账号密码（密码不回显）
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({
            "defaultProxyEnabled": true,
            "defaultProxyProtocol": "socks5",
            "defaultProxyHost": "127.0.0.1",
            "defaultProxyPort": 1080,
            "defaultProxyUsername": "u1",
            "defaultProxyPassword": "secret-pass"
        })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let st = &r.json["settings"];
    assert_eq!(st["defaultProxyEnabled"], true);
    assert_eq!(st["defaultProxyProtocol"], "socks5");
    assert_eq!(st["defaultProxyHost"], "127.0.0.1");
    assert_eq!(st["defaultProxyPort"], 1080);
    assert_eq!(st["defaultProxyHasPassword"], true);
    assert_eq!(s.app.store.settings().default_proxy_password, "secret-pass");
    assert_eq!(r.json["settings"]["lockProxyFingerprint"], true);

    for patch in [
        json!({"defaultProxyHost": "localhost"}),
        json!({"defaultProxyPort": 8080}),
        json!({"defaultProxyProtocol": "http"}),
        json!({"defaultProxyUsername": "u2"}),
    ] {
        let same = json!({"defaultProxyHost": "127.0.0.1", "defaultProxyProtocol": "socks5h"});
        let r = do_req(&s, "PUT", "/settings", &s.key, Some(same)).await;
        assert_eq!(r.json["settings"]["defaultProxyHasPassword"], true);
        let r = do_req(&s, "PUT", "/settings", &s.key, Some(patch)).await;
        assert_eq!(r.json["settings"]["defaultProxyHasPassword"], false);
        assert!(s.app.store.settings().default_proxy_password.is_empty());
        let reset = json!({
            "defaultProxyProtocol": "socks5", "defaultProxyHost": "127.0.0.1",
            "defaultProxyPort": 1080, "defaultProxyUsername": "u1",
            "defaultProxyPassword": "new-pass"
        });
        let r = do_req(&s, "PUT", "/settings", &s.key, Some(reset)).await;
        assert_eq!(r.code(), 200);
        assert_eq!(s.app.store.settings().default_proxy_password, "new-pass");
    }

    // 显式清空密码
    let r = do_req(
        &s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({"defaultProxyPort": 1081, "defaultProxyPassword": ""})),
    )
    .await;
    assert_eq!(r.json["settings"]["defaultProxyHasPassword"], false);
    assert_eq!(r.json["settings"]["defaultProxyPort"], 1081);
}
