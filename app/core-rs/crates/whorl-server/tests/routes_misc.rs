//! 资源与自动化类「其余」路由（Go server.go / updates.go / kernelapi.go / arrange.go / risk.go）的 HTTP 级测试：
//! network / sync / apiKey / export / import / updates / kernel / proxies import+check / arrange / risk / regenerate。

mod common;

use std::io::Write;

use axum::http::Method;
use common::{TestServer, call, do_h, new_live_server, new_test_server, send, send_raw};
use serde_json::{Value, json};

// ---- network ----

#[tokio::test]
async fn network_get_defaults_and_put_relay_forms() {
    let s = new_test_server();
    let r = call(&s, "GET", "/network", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["mode"], "system");
    assert_eq!(r.json["relay"]["id"], "");
    assert_eq!(r.json["relay"]["host"], "");
    assert!(r.json["effective"].is_object());
    assert!(r.json["windows"].is_array());

    // 未知窗口 → 404 not_found。
    let r = call(&s, "GET", "/network?windowId=nope", None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), "窗口不存在: nope");

    // 非法 mode → 400 invalid。
    let r = call(&s, "PUT", "/network", Some(json!({"mode": "warp"}))).await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    assert_eq!(r.err_msg(), "mode 必须是 direct|system|relay");

    // 独立版本没有内置目录：只填 ID 不能变出地址或默认端口。
    let r = call(
        &s,
        "PUT",
        "/network",
        Some(json!({"mode": "relay", "relay": "corp-relay"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["mode"], "relay");
    assert_eq!(r.json["relay"]["id"], "corp-relay");
    assert_eq!(r.json["relay"]["host"], "");
    assert_eq!(r.json["relay"]["port"], 0);
    assert_eq!(r.json["relay"]["protocol"], "socks5");
    assert!(r.json["updatedAt"].as_str().unwrap().contains('T'));
    assert!(r.json["effective"].is_object());

    // 对象形态：使用者显式填自定义地址、端口和用户名，原样保留。
    let r = call(
        &s,
        "PUT",
        "/network",
        Some(json!({"mode": "relay", "relay": {
            "id": "branch-relay", "host": "192.0.2.20", "port": 1080,
            "protocol": "socks5", "username": "u1"
        }})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["relay"]["host"], "192.0.2.20");
    assert_eq!(r.json["relay"]["port"], 1080);
    assert_eq!(r.json["relay"]["username"], "u1");

    // GET 回读落盘值；mode 空 → 保留旧 mode。
    let r = call(&s, "PUT", "/network", Some(json!({"mode": ""}))).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["mode"], "relay");
    assert_eq!(r.json["relay"]["id"], "branch-relay");

    // direct：effective.noProxy = true。
    let r = call(&s, "PUT", "/network", Some(json!({"mode": "direct"}))).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["effective"]["mode"], "direct");
    assert_eq!(r.json["effective"]["noProxy"], true);

    // 非对象 relay → 400 bad_request。
    let r = call(
        &s,
        "PUT",
        "/network",
        Some(json!({"mode": "relay", "relay": 42})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");
}

// ---- apiKey ----

#[tokio::test]
async fn api_key_get_and_reset_rotate_runtime_key() {
    let s = new_test_server();
    let r = call(&s, "GET", "/apiKey", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["value"], s.key.as_str());
    assert!(r.json["createdAt"].as_str().unwrap().contains('T'));
    assert!(r.json["lastUsedAt"].is_null());

    // reset：新 key 生效，旧 key 401。
    let old = s.key.clone();
    let r = call(&s, "POST", "/apiKey/reset", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let new_key = r.json["value"].as_str().unwrap().to_string();
    assert_ne!(new_key, old);
    assert!(new_key.starts_with("whorl_"));
    assert!(r.json["lastUsedAt"].is_null());
    assert_eq!(s.app.current_key(), new_key);
    let r = do_h(&s, "GET", "/apiKey", &old, &[], None).await;
    assert_eq!(r.code(), 401);
    assert_eq!(r.err_code(), "unauthorized");
    let r = do_h(&s, "GET", "/apiKey", &new_key, &[], None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["value"], new_key.as_str());
}

// ---- export / import ----

#[tokio::test]
async fn export_clears_api_key_and_import_replaces_only_provided_collections() {
    let s = new_test_server();
    let _ = call(&s, "POST", "/windows", Some(json!({"name": "w1"}))).await;
    let _ = call(
        &s,
        "POST",
        "/proxies",
        Some(json!({"host": "1.2.3.4", "port": 8080})),
    )
    .await;
    let r = call(&s, "GET", "/export", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["version"], 1);
    assert!(r.json["exportedAt"].as_i64().unwrap() > 0);
    assert_eq!(r.json["windows"], 1);
    assert_eq!(r.json["proxies"], 1);
    assert_eq!(r.json["groups"], 0);
    assert_eq!(
        r.json["data"]["settings"]["apiKey"], "",
        "导出不得夹带 apiKey（Go 零值空串）"
    );
    let data = r.json["data"].clone();
    assert!(data["accounts"].is_array());
    assert!(data["extensions"].is_array());
    assert!(data["scripts"].is_array());
    assert!(data["runs"].is_array());

    // 空/缺集合 → 400 invalid。
    let r = call(
        &s,
        "POST",
        "/import",
        Some(json!({"version": 1, "data": {"settings": {}}})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    assert_eq!(r.err_msg(), "data 里没有 windows/proxies/groups");

    // 未知顶层字段 → 400 bad_request；非法 JSON → 400。
    let r = call(
        &s,
        "POST",
        "/import",
        Some(json!({"version": 1, "data": {}, "x": 1})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");
    let r = send_raw(
        &s.router,
        Method::POST,
        "/import",
        Some(&s.key),
        &[],
        Some(("application/json", axum::body::Body::from("{bad"))),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");

    // 只给 groups=[]：windows/proxies 保留。
    let r = call(
        &s,
        "POST",
        "/import",
        Some(json!({"version": 1, "data": {"groups": []}})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(
        r.json["imported"],
        json!({"windows": 1, "proxies": 1, "groups": 0})
    );
    assert_eq!(r.json["windows"], 1);
    assert_eq!(r.json["conflicts"], 0);
    assert_eq!(r.json["skipped"], 0);

    // 用导出包导回：windows 集合被替换（同理 proxies）。
    let r = call(
        &s,
        "POST",
        "/import",
        Some(json!({"version": 1, "data": {"windows": data["windows"]}})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["windows"], 1);
    assert_eq!(r.json["proxies"], 1, "未提供的集合不动");
}

// ---- import 安全加固 ----

#[tokio::test]
async fn import_validates_windows_resets_tls_ignore_and_preserves_api_key() {
    let s = new_test_server();
    let orig_key = s.app.current_key();
    let orig_api_addr = s.app.store.settings().api_addr;

    // 1) startupUrl: "--no-sandbox" 绕过模型校验 → 400，且不落库。
    let r = call(
        &s,
        "POST",
        "/import",
        Some(json!({
            "version": 1,
            "data": {
                "windows": [{"id": "win_evil", "name": "evil", "startupUrl": "--no-sandbox"}]
            }
        })),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid", "{}", r.raw);
    assert!(s.app.store.list_windows().is_empty());

    // 2) 非空 settings.apiKey 不得篡改本地持久化 apiKey / settings；deviceTlsErrorIgnoreSwitch 强制 false。
    let r = call(
        &s,
        "POST",
        "/import",
        Some(json!({
            "version": 1,
            "data": {
                "windows": [{
                    "id": "win_good-1",
                    "name": "ok",
                    "startupUrl": "https://example.com/",
                    "deviceTlsErrorIgnoreSwitch": true
                }],
                "proxies": [{"id": "px_ok", "host": "1.2.3.4", "port": 8080, "protocol": "socks5h"}],
                "settings": {
                    "apiKey": "whorl_attacker_supplied_key_123456",
                    "apiAddr": "0.0.0.0:9999"
                }
            }
        })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(s.app.current_key(), orig_key, "内存当前 key 不变");
    assert_eq!(
        s.app.store.settings().api_key,
        orig_key,
        "持久化 apiKey 不被 /import 覆写"
    );
    assert_eq!(
        s.app.store.settings().api_addr,
        orig_api_addr,
        "/import 不得覆写 settings"
    );
    let wins = s.app.store.list_windows();
    assert_eq!(wins.len(), 1);
    assert!(!wins[0].device_tls_error_ignore_switch);
    assert_eq!(s.app.store.get_proxy("px_ok").unwrap().protocol, "socks5");

    // 旧 key 与攻击者 key 分别验证 HTTP 鉴权行为。
    let with_new_key = send(
        &s.router,
        Method::GET,
        "/windows",
        Some("whorl_attacker_supplied_key_123456"),
        &[],
        None,
    )
    .await;
    assert_eq!(with_new_key.code(), 401);

    // 3) 非法 id / 重复 profile / pluginId 路径 / 非法代理 → 400。
    for bad_win in [
        json!({"id": "", "name": "a"}),
        json!({"id": "a/b", "name": "a"}),
        json!({"id": "x".repeat(65), "name": "a"}),
        json!({"id": "bad\nid", "name": "a"}),
        json!({"id": "win_p", "name": "a", "pluginId": ["\\\\evil\\share"]}),
        json!({"id": "win_p", "name": "a", "pluginId": ["//evil/share"]}),
        json!({"id": "win_p", "name": "a", "pluginId": ["..\\evil"]}),
        json!({"id": "win_p", "name": "a", "pluginId": ["D:\\evil"]}),
    ] {
        let r = call(
            &s,
            "POST",
            "/import",
            Some(json!({"version": 1, "data": {"windows": [bad_win]}})),
        )
        .await;
        assert_eq!(r.code(), 400, "{}", r.raw);
        assert_eq!(r.err_code(), "invalid", "{}", r.raw);
    }

    for bad_px in [
        json!({"host": "", "port": 8080}),
        json!({"host": "1.2.3.4", "port": 0}),
        json!({"host": "1.2.3.4", "port": 8080, "protocol": "http; rm -rf"}),
    ] {
        let r = call(
            &s,
            "POST",
            "/import",
            Some(json!({"version": 1, "data": {"proxies": [bad_px]}})),
        )
        .await;
        assert_eq!(r.code(), 400, "{}", r.raw);
        assert_eq!(r.err_code(), "invalid_input", "{}", r.raw);
    }

    // 本地已登记的扩展路径允许作为 pluginId 导入。
    let ext_dir = s.dir.path().join("plugins").join("ext_local");
    std::fs::create_dir_all(&ext_dir).unwrap();
    s.app
        .store
        .add_extension(whorl_model::Extension {
            path: ext_dir.to_string_lossy().into_owned(),
            ..whorl_model::Extension::default()
        })
        .unwrap();
    let r = call(
        &s,
        "POST",
        "/import",
        Some(json!({
            "version": 1,
            "data": {
                "windows": [{
                    "id": "win_ext",
                    "name": "with-ext",
                    "pluginId": [ext_dir.to_string_lossy()]
                }]
            }
        })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
}

// ---- updates ----

#[tokio::test]
async fn updates_shape_and_local_manifests() {
    let s = new_test_server();
    for method in ["GET", "POST"] {
        let path = if method == "GET" {
            "/updates"
        } else {
            "/updates/check"
        };
        let r = call(&s, method, path, None).await;
        assert_eq!(r.code(), 200, "{method}: {}", r.raw);
        assert_eq!(r.json["channel"], "local");
        assert_eq!(r.json["source"], "local");
        assert_eq!(r.json["total"], 3);
        assert!(r.json["checkedAt"].as_i64().unwrap() > 0);
        assert!(
            r.json["note"]
                .as_str()
                .unwrap()
                .contains("本机版不连云端更新服务")
        );
        let items = r.json["items"].as_array().unwrap();
        let names: Vec<&str> = items
            .iter()
            .map(|i| i["component"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["client", "kernel", "extension"]);
        for it in items {
            assert_eq!(it["channel"], "local");
            assert_eq!(it["available"], "");
            assert_eq!(it["downloaded"], false);
            assert_eq!(it["updateReady"], false);
            assert!(!it["current"].as_str().unwrap().is_empty());
            assert!(it["checkedAt"].as_i64().unwrap() > 0);
        }
        assert_eq!(items[0]["current"], "0.1.0");
        assert_eq!(items[0]["source"], "binary");
        assert_eq!(
            items[1]["current"], "159.0.0.0",
            "空库且内核不存在 → 159.0.0.0"
        );
        assert_eq!(items[1]["source"], "kernel-dir");
        assert_eq!(items[2]["current"], "1.0");
        assert_eq!(r.json["updatable"], 0);
    }

    // 本地清单：client-versions.json 报出更高版本；扩展同理。
    let home = s.app.home().to_path_buf();
    std::fs::write(
        home.join("client-versions.json"),
        serde_json::to_vec(&json!({"versions": [
            {"version": "0.1.0", "notes": "当前"},
            {"version": "9.9.9", "notes": "手工清单", "downloaded": true},
            {"version": "0.2.0", "notes": "更低"}
        ]}))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        home.join("extension-versions.json"),
        serde_json::to_vec(&json!({"versions": [{"version": "2.5", "notes": "ext"}]})).unwrap(),
    )
    .unwrap();
    // 更高版本的内核目录（必须带当前平台可识别的非空可执行文件才算已装）。
    let kdir = home
        .join("kernel")
        .join("aliasmode-chromium-160.0.8000.10-linux-x64");
    std::fs::create_dir_all(&kdir).unwrap();
    std::fs::write(kdir.join(whorl_kernel::exec_name()), b"fake").unwrap();

    let r = call(&s, "GET", "/updates", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let items = r.json["items"].as_array().unwrap();
    let c = &items[0];
    assert_eq!(c["available"], "9.9.9");
    assert_eq!(c["downloaded"], true);
    assert_eq!(c["updateReady"], true);
    assert_eq!(c["source"], "local-manifest");
    assert!(c["notes"].as_str().unwrap().contains("手工清单"));
    let k = &items[1];
    assert_eq!(k["available"], "160.0.8000.10");
    assert_eq!(k["downloaded"], true, "已装在磁盘上 = 可直接切过去");
    assert_eq!(k["updateReady"], true);
    assert!(k["notes"].as_str().unwrap().contains("已装 160.0.8000.10"));
    let e = &items[2];
    assert_eq!(e["available"], "2.5");
    assert_eq!(e["downloaded"], false);
    assert_eq!(e["updateReady"], true);
    assert_eq!(e["source"], "local-manifest");
    assert_eq!(r.json["updatable"], 3);

    // 坏清单：available 保持空串并在 notes 里写明解析失败。
    std::fs::write(home.join("client-versions.json"), b"{bad").unwrap();
    let r = call(&s, "POST", "/updates/check", None).await;
    let c = &r.json["items"][0];
    assert_eq!(c["available"], "");
    assert_eq!(c["updateReady"], false);
    assert!(c["notes"].as_str().unwrap().contains("解析失败"));
}

// ---- kernel versions / integrity / download ----

#[tokio::test]
async fn kernel_versions_rows_and_features() {
    let s = new_test_server();
    let r = call(&s, "GET", "/kernel/versions", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["current"]["path"], "/x/chrome");
    assert_eq!(r.json["current"]["version"], "159.0.0.0");
    assert_eq!(r.json["current"]["major"], 159);
    assert_eq!(r.json["current"]["type"], "chrome");
    let rows = r.json["items"].as_array().unwrap();
    assert_eq!(
        r.json["versions"], r.json["items"],
        "items 与 versions 同值"
    );
    assert!(rows.len() >= 2);
    let k1 = &rows[0];
    assert_eq!(k1["id"], "k1");
    assert_eq!(k1["status"], "installed");
    assert_eq!(k1["installed"], true);
    assert_eq!(k1["available"], false);
    assert_eq!(k1["sizeBytes"], 0, "/x/chrome 不存在");
    assert_eq!(k1["path"], "/x/chrome");
    assert_eq!(k1["downloadUrl"], "");
    let k2 = &rows[1];
    assert_eq!(k2["id"], "k2");
    assert_eq!(k2["status"], "available");
    assert_eq!(k2["installed"], false);
    assert!(k2["available"].as_bool().unwrap());
    assert_eq!(k2["downloadReady"], k2["available"]);
    assert!(k2["downloadUrl"].as_str().unwrap().starts_with("https://"));
    assert_eq!(k2["sha256"].as_str().unwrap().len(), 64);
    assert!(k2["size"].as_f64().unwrap() > 1.0);
    assert_eq!(k2["coreType"], "chrome");
    assert_eq!(k2["minKernelMajor"], k2["minMajor"]);
    let f = &r.json["features"];
    assert_eq!(f["searchEngineMinMajor"], 144);
    assert_eq!(f["maxTouchPointsMinMajor"], 144);
    assert_eq!(f["portableCookiesMinMajor"], 144);

    // 在 <home>/kernel/ 放一份同版本目录（带非空 chrome）→ 该行 installed、path 指向副本。
    let home = s.app.home().to_path_buf();
    let entry = whorl_kernel::entries()
        .into_iter()
        .next()
        .expect("manifest entry");
    let dir = home.join("kernel").join(&entry.dir_name);
    let exec_path = if entry.exec_rel_path.is_empty() {
        dir.join(whorl_kernel::exec_name())
    } else {
        entry
            .exec_rel_path
            .split(['/', '\\'])
            .filter(|s| !s.is_empty())
            .fold(dir.clone(), |p, seg| p.join(seg))
    };
    std::fs::create_dir_all(exec_path.parent().unwrap()).unwrap();
    std::fs::write(&exec_path, b"fake").unwrap();
    let r = call(&s, "GET", "/kernel/versions", None).await;
    let row = r.json["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["version"] == entry.version.as_str())
        .unwrap()
        .clone();
    assert_eq!(row["installed"], true);
    assert_eq!(row["status"], "installed");
    assert_eq!(row["path"], exec_path.to_string_lossy().as_ref());
}

#[tokio::test]
async fn kernel_integrity_empty_path_compute_and_cache() {
    let s = new_test_server();
    // kernel_path = /x/chrome（父目录不存在）→ 200 + ok:false + error，不是 500。
    let r = call(&s, "GET", "/kernel/integrity", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], false);
    assert!(r.json["error"].as_str().unwrap().contains("内核目录不可读"));
    assert_eq!(r.json["cached"], false);
    assert!(r.json["checkedAt"].as_str().unwrap().contains('T'));
    assert!(r.json["elapsedMs"].is_i64());
    assert!(r.json["expectedDigest"].is_string());
    // 第二次 GET → 走缓存。
    let r = call(&s, "GET", "/kernel/integrity", None).await;
    assert_eq!(r.json["cached"], true);
    // POST → 强制重算，cached:false。
    let r = call(&s, "POST", "/kernel/integrity", None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["cached"], false);

    // KernelPath 为空 → 400 invalid。
    let dir = tempfile::tempdir().unwrap();
    let store = whorl_store::Store::open(dir.path()).unwrap();
    let key = store.ensure_api_key().unwrap();
    let mut cfg = whorl_server::Config::new(store, key.clone());
    cfg.kernel_path = String::new();
    let app = std::sync::Arc::new(whorl_server::App::new(cfg));
    let router = whorl_server::build_router(app);
    let r = send(
        &router,
        Method::GET,
        "/kernel/integrity",
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    assert_eq!(r.err_msg(), "未配置内核路径（KernelPath 为空）");

    // 真实目录：摘要按 "sha256  relpath\n" 升序聚合，主程序 SHA 单独给出。
    let kdir = tempfile::tempdir().unwrap();
    let exe = whorl_kernel::exec_name();
    std::fs::write(kdir.path().join(exe), b"binary-bytes").unwrap();
    std::fs::create_dir_all(kdir.path().join("locales")).unwrap();
    std::fs::write(kdir.path().join("locales").join("zh.pak"), b"pak").unwrap();
    std::fs::write(
        kdir.path().join("kernel.json"),
        br#"{"version":"159.0.8154.34"}"#,
    )
    .unwrap();
    let store = whorl_store::Store::open(dir.path()).unwrap();
    let mut cfg = whorl_server::Config::new(store, key.clone());
    cfg.kernel_path = kdir.path().join(exe).to_string_lossy().into_owned();
    let app = std::sync::Arc::new(whorl_server::App::new(cfg));
    let router = whorl_server::build_router(app);
    let r = send(
        &router,
        Method::POST,
        "/kernel/integrity",
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["version"], "159.0.8154.34");
    assert_eq!(r.json["files"], 3);
    assert_eq!(
        r.json["sizeBytes"],
        12 + 3 + br#"{"version":"159.0.8154.34"}"#.len() as i64
    );
    // 期望摘要口径的独立复算。
    use sha2::{Digest, Sha256};
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let h_exe = hex(&Sha256::digest(b"binary-bytes"));
    let h_pak = hex(&Sha256::digest(b"pak"));
    let h_meta = hex(&Sha256::digest(br#"{"version":"159.0.8154.34"}"#));
    let mut total = Sha256::new();
    total.update(format!("{h_exe}  {exe}\n").as_bytes());
    total.update(format!("{h_meta}  kernel.json\n").as_bytes());
    total.update(format!("{h_pak}  locales/zh.pak\n").as_bytes());
    assert_eq!(r.json["chromeSha256"], h_exe.as_str());
    assert_eq!(r.json["digest"], hex(&total.finalize()).as_str());
}

#[tokio::test]
async fn kernel_download_validation_and_status_errors() {
    let s = new_test_server();
    // 缺 version → 400 invalid；未知版本 → 404 not_found；未知字段 → 400 bad_request。
    let r = call(&s, "POST", "/kernel/download", Some(json!({}))).await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    assert_eq!(r.err_msg(), "缺 version");
    let r = call(
        &s,
        "POST",
        "/kernel/download",
        Some(json!({"version": "1.2.3"})),
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert!(r.err_msg().contains("版本 1.2.3 不在内置清单里"));
    let r = call(
        &s,
        "POST",
        "/kernel/download",
        Some(json!({"version": "159.0.8154.34", "nope": 1})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");

    // job 不存在 → 404 not_found（保留最近 8 个）。
    let r = call(&s, "GET", "/kernel/download/kd_nope", None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), "没有这个下载任务: kd_nope（只保留最近 8 个）");
}

#[tokio::test]
async fn kernel_jobs_dedup_view_and_eviction() {
    // 直接驱动 job 表：add 同版本去重、view 字段、终态淘汰（真下载走 #[ignore] 网络用例）。
    let ver = "159.0.8154.34";
    let (j1, created1) = whorl_server::kernel_jobs::add_job(
        ver,
        "https://example.invalid/a.zip",
        &"a".repeat(64),
        100,
        false,
        "dir-a",
    );
    assert!(created1);
    assert!(j1.id.starts_with("kd"));
    assert_eq!(j1.state, "running");
    assert_eq!(j1.stages.len(), 4);
    assert_eq!(j1.stages[0].state, "running");
    let (j2, created2) = whorl_server::kernel_jobs::add_job(
        ver,
        "https://example.invalid/a.zip",
        &"a".repeat(64),
        100,
        false,
        "dir-a",
    );
    assert!(!created2, "同版本运行中 → 去重");
    assert_eq!(j2.id, j1.id);
    let v = whorl_server::kernel_jobs::get_job(&j1.id).unwrap().view();
    assert_eq!(v["jobId"], j1.id.as_str());
    assert_eq!(v["state"], "running");
    assert_eq!(v["percent"], 0.0);
    assert!(v["finishedAt"].is_null());
    assert_eq!(v["stages"].as_array().unwrap().len(), 4);
    assert_eq!(v["stages"][1]["name"], "verify");
    assert_eq!(v["stages"][1]["state"], "pending");
    assert_eq!(v["downloadedBytes"], 0);
    assert!(whorl_server::kernel_jobs::get_job("kd_missing").is_none());
}

#[tokio::test]
#[ignore = "需要外网下载 145MB 内核归档"]
async fn kernel_download_live_dedup_and_progress() {
    let s = new_test_server();
    let r = call(
        &s,
        "POST",
        "/kernel/download",
        Some(json!({"version": "159.0.8154.34"})),
    )
    .await;
    assert_eq!(r.code(), 202, "{}", r.raw);
    assert_eq!(r.json["state"], "running");
    assert_eq!(r.json["dedup"], false);
    let job_id = r.json["jobId"].as_str().unwrap().to_string();
    let r2 = call(
        &s,
        "POST",
        "/kernel/download",
        Some(json!({"version": "159.0.8154.34"})),
    )
    .await;
    assert_eq!(r2.code(), 202);
    assert_eq!(r2.json["dedup"], true);
    assert_eq!(r2.json["jobId"], job_id.as_str());
    for _ in 0..120 {
        let st = call(&s, "GET", &format!("/kernel/download/{job_id}"), None).await;
        assert_eq!(st.code(), 200);
        let state = st.json["state"].as_str().unwrap().to_string();
        if state == "done" || state == "failed" {
            assert!(!st.json["finishedAt"].is_null());
            assert!(st.json["elapsedMs"].as_i64().unwrap() >= 0);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

// ---- proxies import / check ----

#[tokio::test]
async fn proxies_import_batch_and_check_errors() {
    let s = new_test_server();
    let r = call(
        &s,
        "POST",
        "/proxies/import",
        Some(json!({"text": "1.2.3.4:8080 note-a\nsocks5://u:p@5.6.7.8:1080\nnot a proxy line\n# comment\n", "defaultScheme": "socks5"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["count"], 2);
    assert_eq!(r.json["failedN"], 1);
    assert_eq!(r.json["failed"][0]["raw"], "not a proxy line");
    assert_eq!(r.json["failed"][0]["ok"], false);
    let imported = r.json["imported"].as_array().unwrap();
    assert_eq!(imported[0]["host"], "1.2.3.4");
    assert_eq!(imported[0]["port"], 8080);
    assert_eq!(imported[0]["protocol"], "socks5", "defaultScheme 生效");
    assert_eq!(imported[0]["remark"], "note-a");
    assert!(imported[0].get("password").is_none(), "视图不回显密码");
    assert_eq!(imported[1]["host"], "5.6.7.8");
    assert_eq!(imported[1]["hasPassword"], true);
    assert_eq!(imported[1]["status"], "unknown");
    // 真落库：GET /proxies 两条。
    let r = call(&s, "GET", "/proxies", None).await;
    assert_eq!(r.json["total"], 2);

    // 未知字段 → 400；空 body → 全空 200。
    let r = call(
        &s,
        "POST",
        "/proxies/import",
        Some(json!({"text": "1.2.3.4:80", "bogus": 1})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");
    let r = call(&s, "POST", "/proxies/import", Some(json!({}))).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["count"], 0);

    // check：不存在的代理 → 404 not_found。
    let r = call(&s, "POST", "/proxies/px_nope/check", None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), "代理不存在: px_nope");
}

#[tokio::test]
#[ignore = "需要真实网络：连 ip-api 检测出口"]
async fn proxy_check_live_returns_result() {
    let s = new_test_server();
    let r = call(
        &s,
        "POST",
        "/proxies",
        Some(json!({"host": "127.0.0.1", "port": 1, "protocol": "http"})),
    )
    .await;
    let id = r.json["id"].as_str().unwrap().to_string();
    let r = call(&s, "POST", &format!("/proxies/{id}/check"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], false, "127.0.0.1:1 必失败");
    assert!(!r.json["error"].as_str().unwrap().is_empty());
    assert!(r.json["latencyMs"].is_i64());
    assert_eq!(r.json["proxy"]["id"], id.as_str());
}

// ---- arrange ----

#[tokio::test]
async fn arrange_validation_and_no_running_windows() {
    let s = new_test_server();
    for (body, msg) in [
        (json!({"columns": 0}), "columns 必须在 1..8，实际 0"),
        (json!({"columns": 9}), "columns 必须在 1..8，实际 9"),
        (json!({"gap": -1}), "gap 必须在 0..64，实际 -1"),
        (json!({"gap": 65}), "gap 必须在 0..64，实际 65"),
        (
            json!({"display": {"width": 0, "height": 1080}}),
            "display 宽高必须 > 0，实际 0×1080",
        ),
        (
            json!({"display": {"width": 1920, "height": -5}}),
            "display 宽高必须 > 0，实际 1920×-5",
        ),
    ] {
        let r = call(&s, "POST", "/windows/arrange", Some(body)).await;
        assert_eq!(r.code(), 400, "{}", r.raw);
        assert_eq!(r.err_code(), "invalid");
        assert_eq!(r.err_msg(), msg);
    }
    let r = call(&s, "POST", "/windows/arrange", Some(json!({"bogus": true}))).await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");

    // 没有窗口 → 200 + ok:false + reason；columns/rows=0；数组不为 null。
    let r = call(&s, "POST", "/windows/arrange", Some(json!({}))).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], false);
    assert_eq!(r.json["reason"], "没有可排列的运行中窗口");
    assert_eq!(r.json["columns"], 0);
    assert_eq!(r.json["rows"], 0);
    assert_eq!(r.json["gap"], 8, "缺省取 store Sync.gap");
    assert_eq!(r.json["display"], json!({"width": 1920, "height": 1080}));
    assert_eq!(r.json["count"], 0);
    assert_eq!(r.json["applied"], json!([]));
    assert_eq!(r.json["skipped"], json!([]));
    assert_eq!(r.json["errors"], 0);
    assert_eq!(r.json["grid"], json!([]));

    // 指定不存在/未运行的窗口 → skipped 带机器可读前缀。
    let w = call(&s, "POST", "/windows", Some(json!({"name": "idle-w"}))).await;
    let wid = w.json["id"].as_str().unwrap().to_string();
    let r = call(
        &s,
        "POST",
        "/windows/arrange",
        Some(json!({"windowIds": ["ghost", wid]})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], false);
    let skipped = r.json["skipped"].as_array().unwrap();
    assert_eq!(skipped[0], json!({"id": "ghost", "reason": "not_found"}));
    assert_eq!(skipped[1]["id"], wid.as_str());
    assert_eq!(skipped[1]["name"], "idle-w");
    assert_eq!(skipped[1]["reason"], "not_running");
    let reason = r.json["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("没有窗口可排列: ghost: not_found; "),
        "{reason}"
    );
    assert!(reason.contains("not_running"));

    // 显式 columns/gap/display 原样回显。
    let r = call(
        &s,
        "POST",
        "/windows/arrange",
        Some(json!({"columns": 2, "gap": 4, "display": {"width": 1280, "height": 720}})),
    )
    .await;
    assert_eq!(r.json["gap"], 4);
    assert_eq!(r.json["display"], json!({"width": 1280, "height": 720}));
}

#[tokio::test]
#[ignore = "需要 vendor/ 下的真实内核（headless 起两个窗口 → arrange 真调 Browser.setWindowBounds → readBack）"]
async fn arrange_live_windows() {
    // 对应 Go TestArrangeRealHeadlessWindows：真起内核（headless）→ arrange 真调
    // Browser.getWindowForTarget / setWindowBounds → readBack 回读边界。
    let s = new_live_server();
    let w = call(
        &s,
        "POST",
        "/windows",
        Some(json!({"name": "网格", "osType": "windows", "count": 2})),
    )
    .await;
    assert_eq!(w.code(), 201, "{}", w.raw);
    let ids: Vec<String> = w.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|it| it["id"].as_str().expect("id").to_string())
        .collect();
    assert_eq!(ids.len(), 2, "{}", w.raw);
    for id in &ids {
        let r = call(&s, "POST", &format!("/windows/{id}/open"), Some(json!({}))).await;
        if r.code() != 200 {
            if r.err_code() == "injection_unavailable" {
                eprintln!("该机器上内核注入偶发失败，跳过真实排列: {}", r.raw);
                return;
            }
            panic!("open {id} 失败: {} {}", r.code(), r.raw);
        }
        assert_eq!(
            r.json["headless"], true,
            "无 DISPLAY/测试夹具应 headless: {}",
            r.raw
        );
        assert!(r.json["port"].as_u64().unwrap_or(0) >= 9300, "{}", r.raw);
    }
    let r = call(
        &s,
        "POST",
        "/windows/arrange",
        Some(json!({"columns": 2, "gap": 10, "display": {"width": 1920, "height": 1080}})),
    )
    .await;
    // 收尾先关窗口。
    for id in &ids {
        let _ = call(&s, "POST", &format!("/windows/{id}/close"), None).await;
    }
    assert_eq!(r.code(), 200, "{}", r.raw);
    let applied = r.json["applied"].as_array().expect("applied");
    if applied.is_empty() {
        let skipped = r.json["skipped"].as_array().expect("skipped");
        let reasons: Vec<String> = skipped
            .iter()
            .map(|sk| sk["reason"].as_str().unwrap_or("").to_string())
            .collect();
        if reasons
            .iter()
            .any(|x| x.starts_with("browser_window_api_missing"))
        {
            eprintln!("该内核 headless 下没有 Browser 窗口 API: {reasons:?}");
            return;
        }
        panic!("没有任何窗口被排列: {}", r.raw);
    }
    for (i, a) in applied.iter().enumerate() {
        let rb = &a["readBack"];
        assert!(
            rb.as_object().is_some_and(|m| !m.is_empty()),
            "第 {i} 个窗口没有 readBack: {a}"
        );
        assert_eq!(a["error"], json!(null), "第 {i} 个窗口带错误: {a}");
    }
    assert_eq!(r.json["columns"], 2, "{}", r.raw);
}

// ---- risk-events / risk-check ----

#[tokio::test]
async fn risk_events_not_found_and_empty_history() {
    let s = new_test_server();
    let r = call(&s, "GET", "/windows/win_nope/risk-events", None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), "窗口不存在: win_nope");
    let r = call(&s, "POST", "/windows/win_nope/risk-check", None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");

    let w = call(&s, "POST", "/windows", Some(json!({"name": "risk-w"}))).await;
    let wid = w.json["id"].as_str().unwrap().to_string();
    let r = call(&s, "GET", &format!("/windows/{wid}/risk-events"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["windowId"], wid.as_str());
    assert_eq!(r.json["count"], 0);
    assert_eq!(r.json["events"], json!([]));
    assert_eq!(r.json["lastCountry"], "");
    assert_eq!(r.json["lastExitIp"], "");

    // 开关关闭（默认）→ 不检测；checked:false，无 warning。
    let r = call(&s, "POST", &format!("/windows/{wid}/risk-check"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], false);
    assert!(r.json["warning"].is_null());
    assert_eq!(r.json["baseline"], false);
    assert_eq!(r.json["error"], "");
    assert_eq!(r.json["exitIp"], "");
}

#[tokio::test]
async fn risk_check_skips_without_proxy_or_when_direct() {
    let s = new_test_server();
    // 开关打开但没绑代理 → 不检测。
    let w = call(
        &s,
        "POST",
        "/windows",
        Some(json!({"name": "rw", "ipLocationPauseSwitch": true})),
    )
    .await;
    let wid = w.json["id"].as_str().unwrap().to_string();
    let r = call(&s, "POST", &format!("/windows/{wid}/risk-check"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], false);

    // 绑了代理但全局直连 → 不检测。
    let px = call(
        &s,
        "POST",
        "/proxies",
        Some(json!({"host": "10.0.0.9", "port": 8080})),
    )
    .await;
    let pid = px.json["id"].as_str().unwrap().to_string();
    let _ = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"proxyId": pid})),
    )
    .await;
    let _ = call(&s, "PUT", "/network", Some(json!({"mode": "direct"}))).await;
    let r = call(&s, "POST", &format!("/windows/{wid}/risk-check"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], false, "direct 模式没有出口归属地概念");
}

#[tokio::test]
async fn risk_check_force_without_proxy_or_direct_and_empty_body() {
    let s = new_test_server();
    let w = call(&s, "POST", "/windows", Some(json!({"name": "force-w"}))).await;
    let wid = w.json["id"].as_str().unwrap().to_string();
    let stored = s.app.store.get_window(&wid).unwrap();

    // 空 body / 纯空白 body：与之前完全一致，不报错、不检测。
    for raw in ["", "   \n\t "] {
        let r = send_raw(
            &s.router,
            Method::POST,
            &format!("/windows/{wid}/risk-check"),
            Some(&s.key),
            &[],
            Some(("application/json", axum::body::Body::from(raw))),
        )
        .await;
        assert_eq!(r.code(), 200, "{raw:?}: {}", r.raw);
        assert_eq!(r.json["checked"], false);
        assert_eq!(r.json["error"], "");
        assert_eq!(r.json["declaredTimezone"], stored.timezone.as_str());
        assert_eq!(r.json["declaredLocale"], stored.language_view.as_str());
        assert_eq!(
            r.json["localeMatch"],
            whorl_fpgen::locale_allowed_for_timezone(&stored.language_view, &stored.timezone)
                && !stored.language_view.is_empty()
        );
    }

    // force: true 但窗口没绑代理 → checked:false + 非空 error + 声明时区/语言字段。
    let r = call(
        &s,
        "POST",
        &format!("/windows/{wid}/risk-check"),
        Some(json!({"force": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], false);
    assert!(!r.json["error"].as_str().unwrap().is_empty());
    assert_eq!(r.json["declaredTimezone"], stored.timezone.as_str());
    assert_eq!(r.json["declaredLocale"], stored.language_view.as_str());
    assert!(r.json["localeMatch"].is_boolean());
    assert_eq!(r.json["aligned"], false);
    assert_eq!(r.json["timezoneMatch"], false);

    // force: true 但全局 direct 模式（即使绑了代理）→ checked:false + 非空 error。
    let px = call(
        &s,
        "POST",
        "/proxies",
        Some(json!({"host": "127.0.0.1", "port": 18080, "protocol": "http"})),
    )
    .await;
    let pid = px.json["id"].as_str().unwrap().to_string();
    s.app
        .store
        .patch_window(&wid, |w| w.proxy_id = pid)
        .unwrap();
    let _ = call(&s, "PUT", "/network", Some(json!({"mode": "direct"}))).await;
    let r = call(
        &s,
        "POST",
        &format!("/windows/{wid}/risk-check"),
        Some(json!({"force": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], false);
    assert!(!r.json["error"].as_str().unwrap().is_empty());
    assert_eq!(r.json["aligned"], false);
}

/// 起一个本地 HTTP 代理 mock：收到任意 GET（http 代理下是绝对 URI）直接回固定 JSON，
/// 并统计命中次数，证明 reqwest 确实经代理发出请求而不访问外网。
async fn spawn_ip_api_mock_proxy(
    body: &'static str,
    hits: std::sync::Arc<std::sync::atomic::AtomicUsize>,
) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let hits = std::sync::Arc::clone(&hits);
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 1024];
                loop {
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        sock.read(&mut tmp),
                    )
                    .await
                    {
                        Ok(Ok(n)) if n > 0 => {
                            buf.extend_from_slice(&tmp[..n]);
                            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        _ => return,
                    }
                }
                hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(body.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    port
}

#[tokio::test]
async fn risk_check_end_to_end_align_and_override_manual_via_mock_proxy() {
    let body = r#"{"status":"success","country":"United States","query":"198.51.100.42","timezone":"America/Los_Angeles","city":"Los Angeles","isp":"Example Net"}"#;
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let port = spawn_ip_api_mock_proxy(body, std::sync::Arc::clone(&hits)).await;

    // 默认探测地址已切到 https://ipwho.is/，这里用 App 级端点覆盖指向本地回环 mock 端点。
    let endpoint = format!("http://127.0.0.1:{port}/json");
    let s = {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = whorl_store::Store::open(dir.path()).expect("store");
        let key = store.ensure_api_key().expect("api key");
        let mut cfg = whorl_server::Config::new(store, key.clone());
        cfg.kernel_path = "/x/chrome".to_string();
        cfg.risk_check_endpoint = endpoint;
        let app = std::sync::Arc::new(whorl_server::App::new(cfg));
        let router = whorl_server::build_router(app.clone());
        TestServer {
            app,
            router,
            key,
            dir,
        }
    };
    let px = call(
        &s,
        "POST",
        "/proxies",
        Some(json!({"host": "127.0.0.1", "port": port, "protocol": "http", "name": "mock-la"})),
    )
    .await;
    assert_eq!(px.code(), 201, "{}", px.raw);
    let pid = px.json["id"].as_str().unwrap().to_string();
    let w = call(&s, "POST", "/windows", Some(json!({"name": "align-w"}))).await;
    let wid = w.json["id"].as_str().unwrap().to_string();

    // 预置：开关关闭（align 也会绕过它）、绑定 mock 代理、手工东京时区 + ja-JP。
    s.app
        .store
        .patch_window(&wid, |w| {
            w.proxy_id = pid.clone();
            w.ip_location_pause_switch = false;
            w.timezone = "Asia/Tokyo".to_string();
            w.timezone_manual = true;
            w.language_view = "ja-JP".to_string();
        })
        .unwrap();

    let path = format!("/windows/{wid}/risk-check");

    // 1) align: false（force: true）：检测到不一致但不改窗口；代理缓存已刷新。
    let r = call(
        &s,
        "POST",
        &path,
        Some(json!({"force": true, "align": false})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], true);
    assert_eq!(r.json["error"], "");
    assert_eq!(r.json["country"], "United States");
    assert_eq!(r.json["city"], "Los Angeles");
    assert_eq!(r.json["isp"], "Example Net");
    assert_eq!(r.json["exitIp"], "198.51.100.42");
    assert_eq!(r.json["exitTimezone"], "America/Los_Angeles");
    assert_eq!(r.json["declaredTimezone"], "Asia/Tokyo");
    assert_eq!(r.json["declaredLocale"], "ja-JP");
    assert_eq!(r.json["timezoneMatch"], false);
    assert_eq!(r.json["localeMatch"], false);
    assert_eq!(r.json["aligned"], false);
    assert_eq!(r.json["localeRepaired"], false);
    assert_eq!(r.json["restartRequired"], false);
    let cached = s.app.store.get_proxy(&pid).unwrap();
    assert_eq!(cached.timezone, "America/Los_Angeles");
    assert_eq!(cached.city, "Los Angeles");
    assert_eq!(cached.isp, "Example Net");
    assert_eq!(cached.country, "United States");
    assert_eq!(cached.exit_ip, "198.51.100.42");
    assert!(cached.last_check_ok);
    assert!(cached.last_check_at > 0);
    assert_eq!(s.app.store.get_window(&wid).unwrap().timezone, "Asia/Tokyo");

    // 2) align: true 尊重 timezoneManual=true：窗口不被修改。
    let r = call(&s, "POST", &path, Some(json!({"align": true}))).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], true, "align 应绕过 pause 开关");
    assert_eq!(r.json["aligned"], false);
    assert_eq!(r.json["localeRepaired"], false);
    assert_eq!(r.json["timezoneMatch"], false);
    assert_eq!(r.json["timezoneManual"], true);
    assert_eq!(r.json["declaredTimezone"], "Asia/Tokyo");
    assert_eq!(r.json["declaredLocale"], "ja-JP");
    assert_eq!(
        r.json["alignNote"],
        "窗口时区是显式设置（timezoneManual=true），不覆盖；如需自动对齐请提交一次 {\"timezone\":\"\"} 取消手工值"
    );
    let w_after_manual = s.app.store.get_window(&wid).unwrap();
    assert_eq!(w_after_manual.timezone, "Asia/Tokyo");
    assert_eq!(w_after_manual.language_view, "ja-JP");
    assert!(w_after_manual.timezone_manual);

    // 3) align: true + overrideManual: true：清手工标记、改时区、修语言、更新代理缓存。
    let r = call(
        &s,
        "POST",
        &path,
        Some(json!({"align": true, "overrideManual": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], true);
    assert_eq!(r.json["aligned"], true);
    assert_eq!(r.json["localeRepaired"], true);
    assert_eq!(r.json["timezoneMatch"], true);
    assert_eq!(r.json["localeMatch"], true);
    assert_eq!(r.json["timezoneManual"], false);
    assert_eq!(r.json["autoTimezoneFromProxy"], true);
    assert_eq!(r.json["declaredTimezone"], "America/Los_Angeles");
    assert_eq!(r.json["declaredLocale"], "en-US");
    assert_eq!(r.json["restartRequired"], false, "窗口未运行无需重启");
    let w_aligned = s.app.store.get_window(&wid).unwrap();
    assert_eq!(w_aligned.timezone, "America/Los_Angeles");
    assert_eq!(w_aligned.language_view, "en-US");
    assert!(!w_aligned.timezone_manual);
    assert_eq!(w_aligned.auto_timezone_from_proxy, Some(true));
    let cached2 = s.app.store.get_proxy(&pid).unwrap();
    assert_eq!(cached2.timezone, "America/Los_Angeles");
    assert_eq!(cached2.isp, "Example Net");

    // 4) 已对齐窗口再 align:true：幂等（aligned:false, timezoneMatch:true）。
    let r = call(&s, "POST", &path, Some(json!({"align": true}))).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["checked"], true);
    assert_eq!(r.json["aligned"], false);
    assert_eq!(r.json["localeRepaired"], false);
    assert_eq!(r.json["timezoneMatch"], true);
    assert_eq!(r.json["localeMatch"], true);
    assert_eq!(r.json["declaredTimezone"], "America/Los_Angeles");
    assert_eq!(r.json["declaredLocale"], "en-US");

    assert!(hits.load(std::sync::atomic::Ordering::SeqCst) >= 4);
}

// ---- regenerate ----

#[tokio::test]
async fn regenerate_replaces_fingerprint_and_respects_role() {
    let s = new_test_server();
    let w = call(
        &s,
        "POST",
        "/windows",
        Some(json!({"name": "regen", "seed": 424242})),
    )
    .await;
    let wid = w.json["id"].as_str().unwrap().to_string();
    let before = s.app.store.get_window(&wid).unwrap();
    let r = call(&s, "POST", &format!("/windows/{wid}/regenerate"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["id"], wid.as_str());
    let after = s.app.store.get_window(&wid).unwrap();
    assert_ne!(after.seed, before.seed, "换 seed");
    // 随机生成品牌固定为 Chrome 后同一 OS 的 UA 文本不再随 seed 变化；幂等性改由
    // 每 seed 派生的注入种子（canvasSeed 等）与 expectedScreen 是否真正更换来验证。
    let before_injected = whorl_fpgen::from_window(&before);
    let after_injected = whorl_fpgen::from_window(&after);
    assert_ne!(
        after_injected.canvas_seed, before_injected.canvas_seed,
        "regenerate 应换一套注入指纹"
    );
    assert_ne!(after_injected.cookie_seed, before_injected.cookie_seed);
    let expected = whorl_fpgen::regenerate(&whorl_fpgen::from_window(&before));
    assert_eq!(after.seed, expected.seed);
    assert_eq!(
        whorl_fpgen::from_window(&after).canvas_seed,
        expected.canvas_seed
    );
    assert_eq!(r.json["userAgent"], after.user_agent.as_str());
    assert!(r.json["expectedScreen"]["width"].as_i64().unwrap() > 0);
    assert_eq!(r.json["running"], false);
    assert_eq!(r.json["status"], "idle");
    assert!(r.json["effectiveWindowWidth"].as_i64().unwrap() > 0);

    // 第二次 regenerate 继续换。
    let r = call(&s, "POST", &format!("/windows/{wid}/regenerate"), None).await;
    assert_eq!(r.code(), 200);
    let again = s.app.store.get_window(&wid).unwrap();
    assert_ne!(again.seed, after.seed);

    // 不存在 → 404。
    let r = call(&s, "POST", "/windows/win_nope/regenerate", None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
}

// ---- profile 级 export / import ----

fn gzip_tar(entries: &[(&str, &[u8])]) -> Vec<u8> {
    // 手写 ustar：tar crate 的 set_path 会拒绝 `..`，而 Go archive/tar 允许，用它验证服务端拦截。
    let mut plain: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let mut block = [0u8; 512];
        let n = name.as_bytes();
        block[..n.len()].copy_from_slice(n);
        block[100..108].copy_from_slice(b"0000600\0");
        block[108..116].copy_from_slice(b"0000000\0");
        block[116..124].copy_from_slice(b"0000000\0");
        block[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
        block[136..148].copy_from_slice(b"00000000000\0");
        block[148..156].copy_from_slice(b"        ");
        block[156] = b'0';
        block[257..265].copy_from_slice(b"ustar  \0");
        let sum: u32 = block.iter().map(|b| u32::from(*b)).sum();
        block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        plain.extend_from_slice(&block);
        plain.extend_from_slice(data);
        let pad = (512 - data.len() % 512) % 512;
        plain.extend_from_slice(&vec![0u8; pad]);
    }
    plain.extend_from_slice(&[0u8; 1024]);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    use std::io::Write;
    gz.write_all(&plain).unwrap();
    gz.finish().unwrap()
}

fn gunzip(data: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(data)
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn tar_names(data: &[u8]) -> Vec<String> {
    let mut ar = tar::Archive::new(std::io::Cursor::new(data));
    ar.entries()
        .unwrap()
        .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn tar_file(data: &[u8], want: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut ar = tar::Archive::new(std::io::Cursor::new(data));
    for e in ar.entries().unwrap() {
        let mut e = e.unwrap();
        if e.path().unwrap().to_string_lossy() == want {
            let mut out = Vec::new();
            e.read_to_end(&mut out).unwrap();
            return Some(out);
        }
    }
    None
}

#[tokio::test]
async fn window_export_empty_profile_headers_and_manifest() {
    let s = new_test_server();
    let w = call(&s, "POST", "/windows", Some(json!({"name": "exp"}))).await;
    let wid = w.json["id"].as_str().unwrap().to_string();

    // 未知类型 → 400 invalid（列出 8 类 + all）。
    let r = call(
        &s,
        "GET",
        &format!("/windows/{wid}/export?types=bogus"),
        None,
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    assert!(r.err_msg().starts_with("未知类型: bogus（可选: bookmarks,history,tabs,cookies,passwords,indexeddb,storage,session,all）"));
    let r = call(&s, "GET", "/windows/win_nope/export", None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_msg(), "窗口不存在: win_nope");

    // 全新窗口（profile 目录都不存在）→ 200 空结构化包。
    let r = call(&s, "GET", &format!("/windows/{wid}/export?types=all"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.header("content-type"), "application/gzip");
    let cd = r.header("content-disposition");
    assert!(
        cd.starts_with(&format!("attachment; filename=\"{wid}-")),
        "{cd}"
    );
    assert!(cd.ends_with(".tar.gz\""));
    assert_eq!(
        r.header("x-whorl-types"),
        "bookmarks,history,tabs,cookies,passwords,indexeddb,storage,session"
    );
    assert_eq!(r.header("x-whorl-skipped"), "");
    assert_eq!(r.header("x-whorl-files"), "0");
    assert_eq!(r.header("x-whorl-dirs"), "0");
    assert_eq!(r.header("x-whorl-bytes"), "0");
    assert_eq!(r.header("x-whorl-profile-data"), "empty");
    assert_eq!(r.header("x-whorl-has-browser-data"), "false");
    assert_eq!(
        r.header("x-whorl-note"),
        "no browser data yet; exported config-only empty package"
    );
    assert_eq!(r.header("x-whorl-symlinks-skipped"), "0");
    // 用原始字节请求一次解析 tar。
    let bytes = raw_export(&s, &wid, "all").await;
    let tar = gunzip(&bytes);
    let names = tar_names(&tar);
    assert_eq!(names[0], "manifest.json");
    for t in [
        "bookmarks",
        "history",
        "tabs",
        "cookies",
        "passwords",
        "indexeddb",
        "storage",
        "session",
    ] {
        assert!(
            names.iter().any(|n| n.starts_with(&format!("{t}/"))),
            "缺类型目录头 {t}: {names:?}"
        );
    }
    let m: Value = serde_json::from_slice(&tar_file(&tar, "manifest.json").unwrap()).unwrap();
    assert_eq!(m["version"], 1);
    assert_eq!(m["windowId"], wid.as_str());
    assert_eq!(m["profileData"], "empty");
    assert_eq!(m["hasBrowserData"], false);
    assert_eq!(m["running"], false);
    assert_eq!(m["types"].as_array().unwrap().len(), 8);
    assert_eq!(m["skipped"], json!([]));
    assert_eq!(m["window"]["id"], wid.as_str());
    assert!(m["note"].as_str().unwrap().contains("hasBrowserData=false"));
    assert!(m["generatedAt"].as_str().unwrap().contains('T'));

    // 缺省 types：全部开关默认关 → 全进 skipped，包仍是空结构化包。
    let r = call(&s, "GET", &format!("/windows/{wid}/export"), None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(
        r.header("x-whorl-types"),
        "bookmarks,history,tabs,cookies,passwords,indexeddb,storage,session"
    );
    assert_eq!(r.header("x-whorl-skipped"), "");
}

async fn raw_export(s: &TestServer, wid: &str, types: &str) -> Vec<u8> {
    // Resp.raw 是 lossy UTF-8，gzip 字节必须直接 oneshot 收原始 body。
    use tower::ServiceExt;
    let req = axum::http::Request::builder()
        .method(Method::GET)
        .uri(format!("/windows/{wid}/export?types={types}"))
        .header("Authorization", format!("Bearer {}", s.key))
        .body(axum::body::Body::empty())
        .unwrap();
    let resp = s.router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), 200);
    axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

#[tokio::test]
async fn window_export_collects_files_and_window_import_roundtrip() {
    let s = new_test_server();
    let w = call(
        &s,
        "POST",
        "/windows",
        Some(json!({"name": "imp", "bookSyncSwitch": true, "cookieSyncSwitch": true, "historySyncSwitch": true, "storageSyncSwitch": false})),
    )
    .await;
    let wid = w.json["id"].as_str().unwrap().to_string();
    let home = s.app.home().to_path_buf();
    let pdir = home.join("profiles").join(&wid);
    std::fs::create_dir_all(pdir.join("Default").join("Network")).unwrap();
    std::fs::create_dir_all(pdir.join("Default").join("Local Storage")).unwrap();
    std::fs::write(pdir.join("Default").join("Bookmarks"), b"{\"roots\":{}}").unwrap();
    std::fs::write(
        pdir.join("Default").join("Network").join("Cookies"),
        b"COOKIE-DB",
    )
    .unwrap();
    std::fs::write(
        pdir.join("Default")
            .join("Local Storage")
            .join("leveldb.bak"),
        b"LVL",
    )
    .unwrap();

    let r = call(
        &s,
        "GET",
        &format!("/windows/{wid}/export?types=bookmarks,cookies"),
        None,
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.header("x-whorl-types"), "bookmarks,cookies");
    assert_eq!(r.header("x-whorl-skipped"), "");
    assert_eq!(r.header("x-whorl-files"), "2");
    assert_eq!(r.header("x-whorl-bytes"), "21");
    assert_eq!(r.header("x-whorl-profile-data"), "present");
    assert_eq!(r.header("x-whorl-has-browser-data"), "true");
    assert_eq!(r.header("x-whorl-note"), "idle; current on-disk data");
    let bytes = raw_export(&s, &wid, "bookmarks,cookies").await;
    let tar_bytes = gunzip(&bytes);
    let names = tar_names(&tar_bytes);
    assert!(
        names.contains(&"bookmarks/Default/Bookmarks".to_string()),
        "{names:?}"
    );
    assert!(
        names.contains(&"cookies/Default/Network/Cookies".to_string()),
        "{names:?}"
    );
    let m: Value = serde_json::from_slice(&tar_file(&tar_bytes, "manifest.json").unwrap()).unwrap();
    assert_eq!(m["profileData"], "present");
    assert_eq!(m["hasBrowserData"], true);
    assert_eq!(m["types"], json!(["bookmarks", "cookies"]));
    assert!(
        m["note"]
            .as_str()
            .unwrap()
            .contains("包里包含磁盘上的浏览器数据")
    );

    // types=all 无视开关：storage 也进包；开关关着的类型显式点名 → skipped。
    let r = call(&s, "GET", &format!("/windows/{wid}/export?types=all"), None).await;
    assert_eq!(r.header("x-whorl-files"), "3");
    assert_eq!(r.header("x-whorl-bytes"), "24");
    let r = call(
        &s,
        "GET",
        &format!("/windows/{wid}/export?types=bookmarks,storage"),
        None,
    )
    .await;
    assert_eq!(r.header("x-whorl-types"), "bookmarks");
    assert_eq!(r.header("x-whorl-skipped"), "storage");
    assert_eq!(r.header("x-whorl-files"), "1");

    // 导入到一个新窗口：raw gzip body；档案里的文件落到 profile。
    let w2 = call(
        &s,
        "POST",
        "/windows",
        Some(json!({
            "name": "dst", "bookSyncSwitch": true, "cookieSyncSwitch": true,
            "storageSyncSwitch": false, "labelSyncSwitch": false,
            "historySyncSwitch": false, "passwordSyncSwitch": false,
            "dbSyncSwitch": false, "sessionSyncSwitch": false
        })),
    )
    .await;
    let wid2 = w2.json["id"].as_str().unwrap().to_string();
    let payload = gzip_tar(&[
        ("manifest.json", b"{}"),
        ("bookmarks/Default/Bookmarks", b"NEW-BOOKMARKS"),
        ("cookies/Default/Network/Cookies", b"NEW-COOKIES"),
        ("storage/Default/Local Storage/x", b"SKIPPED-SWITCH-OFF"),
        ("tabs/Default/Last Tabs", b"SKIPPED-SWITCH-OFF"),
        ("unknown/Default/foo", b"SKIPPED-UNKNOWN"),
        ("bookmarks/../../escape.txt", b"BLOCKED"),
        ("cookies/Default/Network/Cookies-wal", b"12345"),
        ("cookies/Default/Preferences", b"PREF-BLOCKED"),
        ("cookies/Local State", b"STATE-BLOCKED"),
        ("cookies/Default/Extensions/evil/bg.js", b"BG-BLOCKED"),
    ]);
    let r = send_raw(
        &s.router,
        Method::POST,
        &format!("/windows/{wid2}/import"),
        Some(&s.key),
        &[],
        Some(("application/gzip", axum::body::Body::from(payload))),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["files"], 3);
    assert_eq!(r.json["bytes"], 13 + 11 + 5);
    assert_eq!(r.json["types"], json!({"bookmarks": 1, "cookies": 2}));
    assert_eq!(r.json["skippedTypes"], json!(["storage", "tabs"]));
    assert!(r.json["skipped"].as_i64().unwrap() >= 3);
    assert_eq!(r.json["traversalBlocked"], 4);
    let p2 = home.join("profiles").join(&wid2);
    assert_eq!(
        std::fs::read(p2.join("Default").join("Bookmarks")).unwrap(),
        b"NEW-BOOKMARKS"
    );
    assert_eq!(
        std::fs::read(p2.join("Default").join("Network").join("Cookies")).unwrap(),
        b"NEW-COOKIES"
    );
    assert_eq!(
        std::fs::read(p2.join("Default").join("Network").join("Cookies-wal")).unwrap(),
        b"12345"
    );
    assert!(
        !p2.join("Default").join("Preferences").exists(),
        "cookies 类型不允许导入 Preferences"
    );
    assert!(
        !p2.join("Local State").exists(),
        "cookies 类型不允许导入 Local State"
    );
    assert!(
        !p2.join("Default").join("Extensions").exists(),
        "cookies 类型不允许导入 Extensions"
    );
    assert!(
        !p2.join("Default").join("Local Storage").exists(),
        "开关关掉的类型不落盘"
    );
    assert!(!home.join("profiles").join("escape.txt").exists());
    assert!(!home.join("escape.txt").exists());

    // JSON {"path": ...} 形态；path 不存在 → 400 bad_request。
    let archive = home.join("pack.tar.gz");
    {
        let mut f = std::fs::File::create(&archive).unwrap();
        f.write_all(&gzip_tar(&[("bookmarks/Default/Bookmarks.bak", b"BAK")]))
            .unwrap();
    }
    let r = call(
        &s,
        "POST",
        &format!("/windows/{wid2}/import"),
        Some(json!({"path": archive.to_string_lossy()})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["files"], 1);
    assert_eq!(r.json["types"], json!({"bookmarks": 1}));
    assert_eq!(
        std::fs::read(p2.join("Default").join("Bookmarks.bak")).unwrap(),
        b"BAK"
    );
    let r = call(
        &s,
        "POST",
        &format!("/windows/{wid2}/import"),
        Some(json!({"path": "Z:/no/such/file.tar.gz"})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");
    assert!(r.err_msg().starts_with("打开导入包失败"));
    let r = call(
        &s,
        "POST",
        &format!("/windows/{wid2}/import"),
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert!(
        r.err_msg()
            .contains("需要 application/gzip 原始 body 或 JSON")
    );
    let r = call(&s, "POST", "/windows/win_nope/import", Some(json!({}))).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
}
