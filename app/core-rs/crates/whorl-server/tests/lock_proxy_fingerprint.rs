//! 「禁止切换代理与指纹」锁定：默认开启、持久化、各切换入口拦截与出口对齐放行。

mod common;

use common::{call, do_req, new_test_server};
use serde_json::{Value, json};
use whorl_server::error::codes;

async fn set_lock(s: &common::TestServer, lock: bool) {
    let r = do_req(
        s,
        "PUT",
        "/settings",
        &s.key,
        Some(json!({"lockProxyFingerprint": lock})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["settings"]["lockProxyFingerprint"], lock);
}

async fn create_window_with_proxy(s: &common::TestServer) -> (String, String, String) {
    let px1 = call(
        s,
        "POST",
        "/proxies",
        Some(json!({"host": "203.0.113.10", "port": 1080, "protocol": "socks5"})),
    )
    .await;
    assert_eq!(px1.code(), 201);
    let px2 = call(
        s,
        "POST",
        "/proxies",
        Some(json!({"host": "198.51.100.20", "port": 8080, "protocol": "http"})),
    )
    .await;
    assert_eq!(px2.code(), 201);
    let pid1 = px1.json["id"].as_str().unwrap().to_string();
    let pid2 = px2.json["id"].as_str().unwrap().to_string();

    // 创建窗口时绑定初始代理与指纹是允许的（不是切换已有环境）。
    let w = call(
        s,
        "POST",
        "/windows",
        Some(json!({"name": "locked-win", "seed": 123456, "proxyId": pid1})),
    )
    .await;
    assert_eq!(w.code(), 201, "{}", w.raw);
    (w.json["id"].as_str().unwrap().to_string(), pid1, pid2)
}

#[tokio::test]
async fn lock_defaults_on_and_persists_in_settings() {
    let s = new_test_server();
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["lockProxyFingerprint"], true);

    set_lock(&s, false).await;
    let r = do_req(&s, "GET", "/settings", &s.key, None).await;
    assert_eq!(r.json["lockProxyFingerprint"], false);
    assert!(
        !s.app.store.settings().lock_proxy_fingerprint(),
        "持久化到 Store"
    );

    set_lock(&s, true).await;
    assert!(s.app.store.settings().lock_proxy_fingerprint());
}

#[tokio::test]
async fn window_kernel_options_are_allowed_even_when_locked() {
    let s = new_test_server();
    let created = call(
        &s,
        "POST",
        "/windows",
        Some(json!({
            "name": "kernel-options",
            "hostGpu": true,
            "hideMediaDevices": true,
            "fingerprintNoise": false,
            "screenPreset": null
        })),
    )
    .await;
    assert_eq!(created.code(), 201, "{}", created.raw);
    let id = created.json["id"].as_str().unwrap();
    let path = format!("/windows/{id}");
    assert_eq!(created.json["hostGpu"], true);
    assert_eq!(created.json["hideMediaDevices"], true);

    // 锁定下内核能力开关单独修改放行
    let r1 = call(&s, "PUT", &path, Some(json!({"hostGpu": false}))).await;
    assert_eq!(r1.code(), 200, "{}", r1.raw);
    assert!(!s.app.store.get_window(id).unwrap().host_gpu);

    let r2 = call(&s, "PUT", &path, Some(json!({"hideMediaDevices": false}))).await;
    assert_eq!(r2.code(), 200, "{}", r2.raw);
    assert!(!s.app.store.get_window(id).unwrap().hide_media_devices);

    // 其它指纹字段（如 seed）仍被全局锁定拦截
    let rejected = call(
        &s,
        "PUT",
        &path,
        Some(json!({"hostGpu": true, "seed": 999})),
    )
    .await;
    assert_eq!(rejected.code(), 409, "{}", rejected.raw);
    assert_eq!(rejected.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
    assert!(!s.app.store.get_window(id).unwrap().host_gpu);

    // 锁定下开启隐藏媒体设备及其联动字段（关指纹噪声、清屏幕预设）也放行
    let on_media = call(
        &s,
        "PUT",
        &path,
        Some(json!({"hideMediaDevices": true, "fingerprintNoise": false, "screenPreset": null})),
    )
    .await;
    assert_eq!(on_media.code(), 200, "{}", on_media.raw);
    let saved = s.app.store.get_window(id).unwrap();
    assert!(!saved.host_gpu && saved.hide_media_devices);
}

#[tokio::test]
async fn lock_blocks_proxy_and_fingerprint_switches_but_allows_exit_align() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let body = r#"{"status":"success","country":"Japan","query":"203.0.113.77","timezone":"Asia/Tokyo","city":"Tokyo","isp":"Mock ISP"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 1024];
                let _ =
                    tokio::time::timeout(std::time::Duration::from_secs(2), stream.read(&mut buf))
                        .await;
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    let s = {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = whorl_store::Store::open(dir.path()).expect("store");
        let key = store.ensure_api_key().expect("api key");
        let mut cfg = whorl_server::Config::new(store, key.clone());
        cfg.kernel_path = "/x/chrome".to_string();
        cfg.preopen_locale_align = false;
        cfg.risk_check_endpoint = format!("http://{addr}/json");
        let app = std::sync::Arc::new(whorl_server::App::new(cfg));
        let router = whorl_server::build_router(app.clone());
        common::TestServer {
            app,
            router,
            key,
            dir,
        }
    };
    let (wid, pid1, pid2) = create_window_with_proxy(&s).await;
    let before = s.app.store.get_window(&wid).unwrap();

    // 1. 切换窗口代理 → 409。
    let r = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"proxyId": pid2})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
    assert_eq!(s.app.store.get_window(&wid).unwrap().proxy_id, pid1);

    // 2. 改 seed / UA / 核心参数 → 409。
    for body in [
        json!({"seed": before.seed + 1}),
        json!({"userAgent": "Custom/1.0"}),
        json!({"webRtc": "webRtcDisabled"}),
    ] {
        let r = call(&s, "PUT", &format!("/windows/{wid}"), Some(body)).await;
        assert_eq!(r.code(), 409, "{}", r.raw);
        assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
    }

    // 3. 重新生成指纹 → 409。
    let r = call(&s, "POST", &format!("/windows/{wid}/regenerate"), None).await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);

    // 4. 已绑定代理的节点地址或删除（删除会改绑窗口）→ 409；未绑定代理库可增删。
    let r = call(
        &s,
        "PUT",
        &format!("/proxies/{pid1}"),
        Some(json!({"protocol": "socks5", "host": "203.0.113.99", "port": 1080})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
    let r = call(&s, "DELETE", &format!("/proxies/{pid1}"), None).await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
    let r = call(&s, "DELETE", &format!("/proxies/{pid2}"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);

    // 5. 全局网络模式切换 → 409。
    let r = call(&s, "PUT", "/network", Some(json!({"mode": "direct"}))).await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);

    // 6. 非切换类编辑（名称、尺寸、备注、相同代理、时区）正常放行。
    let r = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"name": "新名字", "remark": "r", "windowWidth": 1440, "proxyId": pid1})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["name"], "新名字");
    assert_eq!(r.json["seed"], before.seed);

    // 7. 网络出口对齐放行：探测可用出口并写回时区/语言，不改 seed。
    s.app
        .store
        .patch_window(&wid, |w| {
            w.proxy_id = String::new();
            w.timezone_manual = true;
            w.timezone = "Asia/Shanghai".to_string();
        })
        .unwrap();
    let r = call(
        &s,
        "POST",
        &format!("/windows/{wid}/risk-check"),
        Some(json!({"force": true, "align": true, "overrideManual": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["aligned"], Value::Bool(true), "{}", r.raw);
    assert_eq!(r.json["declaredTimezone"], "Asia/Tokyo");
    assert_eq!(s.app.store.get_window(&wid).unwrap().seed, before.seed);

    // 8. 关闭锁定后恢复可切换。
    set_lock(&s, false).await;
    let r = call(&s, "POST", &format!("/windows/{wid}/regenerate"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_ne!(s.app.store.get_window(&wid).unwrap().seed, before.seed);
    let r = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"proxyId": pid1})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(s.app.store.get_window(&wid).unwrap().proxy_id, pid1);
}

#[tokio::test]
async fn per_window_proxy_unlock_allows_only_target_proxy_and_keeps_global_lock() {
    let s = new_test_server();
    let (wid, pid1, pid2) = create_window_with_proxy(&s).await;
    let before = s.app.store.get_window(&wid).unwrap();

    // 带 allowProxyChange=true 只放行 proxyId，不改全局锁定。
    let r = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"proxyId": pid2, "allowProxyChange": true, "name": "单窗解锁"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(s.app.store.get_window(&wid).unwrap().proxy_id, pid2);
    assert_eq!(s.app.store.get_window(&wid).unwrap().name, "单窗解锁");
    assert!(
        s.app.store.settings().lock_proxy_fingerprint(),
        "全局锁定仍开启"
    );

    // 同一请求里改 seed 仍被拒绝。
    let r = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"proxyId": pid1, "allowProxyChange": true, "seed": before.seed + 99})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
    assert_eq!(
        s.app.store.get_window(&wid).unwrap().proxy_id,
        pid2,
        "整请求未落盘"
    );

    // 下一次不带 allowProxyChange 又回到锁定。
    let r = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"proxyId": pid1})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(s.app.store.get_window(&wid).unwrap().proxy_id, pid2);
}

#[tokio::test]
async fn per_window_fingerprint_noise_unlock_allows_only_noise_and_keeps_global_lock() {
    let s = new_test_server();
    // 模拟老窗口：默认 fingerprint_noise = true，显式关掉模拟存量环境。
    let created = call(
        &s,
        "POST",
        "/windows",
        Some(json!({"name": "legacy-noise", "seed": 123456, "fingerprintNoise": false})),
    )
    .await;
    assert_eq!(created.code(), 201, "{}", created.raw);
    let id = created.json["id"].as_str().unwrap().to_string();
    let path = format!("/windows/{id}");
    assert!(s.app.store.settings().lock_proxy_fingerprint());
    assert!(!s.app.store.get_window(&id).unwrap().fingerprint_noise);

    // 1. 不带 allowFingerprintNoiseChange（或显式 false）改 fingerprintNoise → 409 且不落盘。
    for body in [
        json!({"fingerprintNoise": true}),
        json!({"fingerprintNoise": true, "allowFingerprintNoiseChange": false}),
    ] {
        let r = call(&s, "PUT", &path, Some(body)).await;
        assert_eq!(r.code(), 409, "{}", r.raw);
        assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
        assert!(!s.app.store.get_window(&id).unwrap().fingerprint_noise);
    }

    // 2. 带 allowFingerprintNoiseChange: true 把 false 改为 true → 200 落盘且全局锁仍开启。
    let r = call(
        &s,
        "PUT",
        &path,
        Some(json!({"fingerprintNoise": true, "allowFingerprintNoiseChange": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(s.app.store.get_window(&id).unwrap().fingerprint_noise);
    assert_eq!(r.json["fingerprintNoise"], true);
    assert!(
        s.app.store.settings().lock_proxy_fingerprint(),
        "全局锁定仍开启"
    );

    // 2.5 不带 allowFingerprintNoiseChange（或显式 false）把 true 改回 false → 409 且保持 true。
    for body in [
        json!({"fingerprintNoise": false}),
        json!({"fingerprintNoise": false, "allowFingerprintNoiseChange": false}),
    ] {
        let r = call(&s, "PUT", &path, Some(body)).await;
        assert_eq!(r.code(), 409, "{}", r.raw);
        assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
        assert!(s.app.store.get_window(&id).unwrap().fingerprint_noise);
    }

    // 3. 带 allowFingerprintNoiseChange: true 把 true 改为 false → 200 落盘。
    let r = call(
        &s,
        "PUT",
        &path,
        Some(json!({"fingerprintNoise": false, "allowFingerprintNoiseChange": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(!s.app.store.get_window(&id).unwrap().fingerprint_noise);
    assert!(s.app.store.settings().lock_proxy_fingerprint());

    // 4. 同时改其他受锁字段（seed / webRtc / proxyId 等）仍 → 409 且 fingerprintNoise 不落盘。
    for extra in [
        json!({"seed": 999999}),
        json!({"webRtc": "webRtcDisabled"}),
        json!({"userAgent": "Custom/1.0"}),
        json!({"screenPreset": "1920x1080"}),
    ] {
        let mut body = json!({"fingerprintNoise": true, "allowFingerprintNoiseChange": true});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let r = call(&s, "PUT", &path, Some(body)).await;
        assert_eq!(r.code(), 409, "{}", r.raw);
        assert_eq!(r.err_code(), codes::PROXY_FINGERPRINT_LOCKED);
        assert!(!s.app.store.get_window(&id).unwrap().fingerprint_noise);
        assert_eq!(s.app.store.get_window(&id).unwrap().seed, 123456);
    }

    // 5. hideMediaDevices: true 与 fingerprintNoise: true 互斥 → 400；同时关掉 hideMediaDevices 则 200。
    s.app
        .store
        .patch_window(&id, |w| {
            w.hide_media_devices = true;
            w.fingerprint_noise = false;
            w.screen_preset = None;
        })
        .unwrap();

    let r = call(
        &s,
        "PUT",
        &path,
        Some(json!({"fingerprintNoise": true, "allowFingerprintNoiseChange": true})),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert!(!s.app.store.get_window(&id).unwrap().fingerprint_noise);
    assert!(s.app.store.get_window(&id).unwrap().hide_media_devices);

    let r = call(
        &s,
        "PUT",
        &path,
        Some(json!({
            "hideMediaDevices": false,
            "fingerprintNoise": true,
            "allowFingerprintNoiseChange": true
        })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let saved = s.app.store.get_window(&id).unwrap();
    assert!(!saved.hide_media_devices);
    assert!(saved.fingerprint_noise);
    assert!(s.app.store.settings().lock_proxy_fingerprint());
}
