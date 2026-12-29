//! 模板 CRUD、`fromWindowId`、`templateId` 创建窗口与 `/windows/similarity` 集成测试。

mod common;

use axum::http::Method;
use common::{new_test_server, send};
use serde_json::{Value, json};
use whorl_model::defaults::default_window_fingerprint;

async fn call(
    s: &common::TestServer,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> common::Resp {
    send(&s.router, method, path, Some(&s.key), &[], body).await
}

fn fixed_window(id: &str, name: &str, seed: i64, group_id: &str) -> whorl_model::Window {
    let mut w = default_window_fingerprint("windows");
    w.id = id.to_string();
    w.name = name.to_string();
    w.seed = seed;
    w.group_id = group_id.to_string();
    w.screen_preset = Some("1920x1080".to_string());
    w.device_cpu = 8;
    w.device_memory = 8;
    w.timezone = "Asia/Tokyo".to_string();
    w.language_view = "ja-JP".to_string();
    w.window_width = 1440;
    w.window_height = 900;
    w.web_rtc = "webRtcProxy".to_string();
    w
}

#[tokio::test]
async fn similarity_threshold_validation_same_seed_names_and_filters() {
    let s = new_test_server();
    s.app
        .store
        .add_group(whorl_model::Group {
            id: "grp_a".into(),
            name: "分组A".into(),
            ..whorl_model::Group::default()
        })
        .expect("add group");
    s.app
        .store
        .add_group(whorl_model::Group {
            id: "grp_b".into(),
            name: "分组B".into(),
            ..whorl_model::Group::default()
        })
        .expect("add group");

    for w in [
        fixed_window("win_s1", "日本一号", 424242, "grp_a"),
        fixed_window("win_s2", "日本二号", 424242, "grp_a"),
        {
            let mut w3 = fixed_window("win_s3", "美西三号", 777777, "grp_b");
            w3.screen_preset = Some("2560x1440".to_string());
            w3.device_cpu = 16;
            w3.device_memory = 4;
            w3.timezone = "America/New_York".to_string();
            w3.language_view = "en-US".to_string();
            w3.window_width = 1280;
            w3.window_height = 800;
            w3.web_rtc = "webRtcDisabled".to_string();
            w3
        },
    ] {
        s.app.store.put_window(w).expect("seed window");
    }

    // `/windows/similarity` 不能落入 `/windows/{id}`。
    let r = call(&s, Method::GET, "/windows/similarity", None).await;
    assert_eq!(r.code(), 200, "similarity: {}", r.raw);
    assert_eq!(r.json["totalWindows"], 3);
    assert_eq!(r.json["checkedPairs"], 3);
    assert!((r.json["threshold"].as_f64().unwrap() - 0.85).abs() < 1e-9);
    let pairs = r.json["highRiskPairs"].as_array().expect("highRiskPairs");
    assert_eq!(pairs.len(), 1, "同 seed 必须告警: {}", r.json);
    assert_eq!(pairs[0]["sameSeed"], true);
    assert_eq!(pairs[0]["windowAName"], "日本一号");
    assert_eq!(pairs[0]["windowBName"], "日本二号");
    assert_eq!(pairs[0]["score"], 1.0);

    // threshold 边界校验。
    for bad in ["0", "-0.1", "1.01", "1.5", "abc", "NaN", "inf"] {
        let r = call(
            &s,
            Method::GET,
            &format!("/windows/similarity?threshold={bad}"),
            None,
        )
        .await;
        assert_eq!(r.code(), 400, "threshold={bad} 应 400: {}", r.raw);
    }
    let ok_max = call(&s, Method::GET, "/windows/similarity?threshold=1.0", None).await;
    assert_eq!(ok_max.code(), 200);

    // 分组过滤：grp_b 只有 1 个窗口，无配对。
    let grp_b = call(&s, Method::GET, "/windows/similarity?groupId=grp_b", None).await;
    assert_eq!(grp_b.code(), 200);
    assert_eq!(grp_b.json["totalWindows"], 1);
    assert_eq!(grp_b.json["checkedPairs"], 0);
    assert_eq!(grp_b.json["highRiskPairs"].as_array().unwrap().len(), 0);

    // ids 过滤：只检查 win_s2 与 win_s3，不会告警同 seed 对。
    let subset = call(
        &s,
        Method::GET,
        "/windows/similarity?ids=win_s2,win_s3",
        None,
    )
    .await;
    assert_eq!(subset.code(), 200);
    assert_eq!(subset.json["totalWindows"], 2);
    assert_eq!(subset.json["checkedPairs"], 1);
}

#[tokio::test]
async fn template_crud_from_window_id_and_error_codes() {
    let s = new_test_server();
    let mut src = fixed_window("win_src", "母本窗口", 13579, "grp_x");
    src.proxy_id = "px_secret_proxy".to_string();
    src.remark = "机密备注".to_string();
    s.app.store.put_window(src.clone()).expect("put src");

    // 空列表。
    let list0 = call(&s, Method::GET, "/templates", None).await;
    assert_eq!(list0.code(), 200);
    assert_eq!(list0.json["total"], 0);

    // 直接字段创建。
    let create = call(
        &s,
        Method::POST,
        "/templates",
        Some(json!({
            "name": "  电商标准模板  ",
            "description": "8核8G",
            "osType": "macos",
            "deviceCpu": 8,
            "deviceMemory": 8,
            "webRtc": "webRtcDisabled",
            "screenPreset": "2560x1440",
            "seed": 999999,
            "proxyId": "px_should_not_copy"
        })),
    )
    .await;
    // seed / proxyId 属于敏感/身份字段，模板接口拒绝未知键（400），防止误传后以为生效。
    assert_eq!(create.code(), 400, "敏感字段必须拒绝: {}", create.raw);

    let create = call(
        &s,
        Method::POST,
        "/templates",
        Some(json!({
            "name": "  电商标准模板  ",
            "description": "8核8G",
            "osType": "macos",
            "deviceCpu": 8,
            "deviceMemory": 8,
            "webRtc": "webRtcDisabled",
            "screenPreset": "2560x1440"
        })),
    )
    .await;
    assert_eq!(create.code(), 201, "create: {}", create.raw);
    let tpl_id = create.json["id"].as_str().expect("id").to_string();
    assert!(tpl_id.starts_with("tpl_"));
    assert_eq!(create.json["name"], "电商标准模板");
    assert_eq!(create.json["osType"], "macos");
    assert!(create.json.get("seed").is_none());
    assert!(create.json.get("proxyId").is_none());

    // 非法字段 400、空名称 400。
    for bad in [
        json!({"name": ""}),
        json!({"name": "x", "webRtc": "bogus"}),
        json!({"name": "x", "osType": "android"}),
        json!({"name": "x", "timezone": "No/Such_Zone"}),
    ] {
        let r = call(&s, Method::POST, "/templates", Some(bad)).await;
        assert_eq!(r.code(), 400, "非法模板应 400: {}", r.raw);
    }

    // fromWindowId 创建：不复制 seed/proxyId/remark，且保留显式 name/description。
    let from_w = call(
        &s,
        Method::POST,
        "/templates",
        Some(json!({
            "fromWindowId": "win_src",
            "name": "从窗口提取",
            "description": "提取自母本"
        })),
    )
    .await;
    assert_eq!(from_w.code(), 201, "fromWindowId: {}", from_w.raw);
    assert_eq!(from_w.json["name"], "从窗口提取");
    assert_eq!(from_w.json["description"], "提取自母本");
    assert_eq!(from_w.json["deviceCpu"], 8);
    assert_eq!(from_w.json["timezone"], "Asia/Tokyo");
    assert!(from_w.json.get("seed").is_none());
    assert!(from_w.json.get("proxyId").is_none());
    assert!(from_w.json.get("remark").is_none());
    assert_ne!(from_w.json["id"], "win_src");

    let missing_win = call(
        &s,
        Method::POST,
        "/templates",
        Some(json!({"fromWindowId": "win_missing"})),
    )
    .await;
    assert_eq!(missing_win.code(), 404);

    // PUT 局部更新。
    let put = call(
        &s,
        Method::PUT,
        &format!("/templates/{tpl_id}"),
        Some(json!({"description": "新说明", "deviceMemory": 4})),
    )
    .await;
    assert_eq!(put.code(), 200, "put: {}", put.raw);
    assert_eq!(put.json["description"], "新说明");
    assert_eq!(put.json["deviceMemory"], 4);
    assert_eq!(put.json["name"], "电商标准模板", "未传字段保持原值");
    assert_eq!(put.json["osType"], "macos");

    let put_bad = call(
        &s,
        Method::PUT,
        &format!("/templates/{tpl_id}"),
        Some(json!({"osType": "bad_os"})),
    )
    .await;
    assert_eq!(put_bad.code(), 400);
    let put_404 = call(
        &s,
        Method::PUT,
        "/templates/tpl_nope",
        Some(json!({"description": "x"})),
    )
    .await;
    assert_eq!(put_404.code(), 404);

    // 列表与删除。
    let list = call(&s, Method::GET, "/templates", None).await;
    assert_eq!(list.json["total"], 2);
    assert_eq!(list.json["items"].as_array().unwrap().len(), 2);

    let del = call(&s, Method::DELETE, &format!("/templates/{tpl_id}"), None).await;
    assert_eq!(del.code(), 200);
    assert_eq!(del.json["deleted"], json!(tpl_id));
    let del404 = call(&s, Method::DELETE, &format!("/templates/{tpl_id}"), None).await;
    assert_eq!(del404.code(), 404);
}

#[tokio::test]
async fn create_windows_with_template_id_gets_distinct_seeds_and_no_proxy_copy() {
    let s = new_test_server();
    let mut src = fixed_window("win_tpl_src", "模板来源窗口", 987654, "grp_main");
    src.proxy_id = "px_origin".to_string();
    src.remark = "敏感来源备注".to_string();
    src.web_rtc = "webRtcDisabled".to_string();
    src.device_cpu = 16;
    src.device_memory = 8;
    src.screen_preset = Some("2560x1440".to_string());
    s.app.store.put_window(src).expect("put src");
    s.app
        .store
        .add_proxy(whorl_model::Proxy {
            id: "px_origin".into(),
            name: "源代理".into(),
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: 18080,
            ..whorl_model::Proxy::default()
        })
        .expect("add proxy");

    let tpl = call(
        &s,
        Method::POST,
        "/templates",
        Some(json!({"fromWindowId": "win_tpl_src", "name": "高防模板"})),
    )
    .await;
    assert_eq!(tpl.code(), 201, "create template: {}", tpl.raw);
    let tpl_id = tpl.json["id"].as_str().unwrap().to_string();

    // 批量创建带 templateId，并传 proxyId 指定新窗口自己的代理。
    s.app
        .store
        .add_proxy(whorl_model::Proxy {
            id: "px_chosen".into(),
            name: "目标代理".into(),
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: 18081,
            ..whorl_model::Proxy::default()
        })
        .expect("add proxy 2");

    let batch = call(
        &s,
        Method::POST,
        "/windows/batch-create",
        Some(json!({
            "count": 3,
            "namePrefix": "店铺",
            "templateId": tpl_id,
            "proxyId": "px_chosen"
        })),
    )
    .await;
    assert_eq!(batch.code(), 201, "batch create: {}", batch.raw);
    let items = batch.json["items"].as_array().expect("items");
    assert_eq!(items.len(), 3);
    let mut seeds = std::collections::HashSet::new();
    for w in items {
        let seed = w["seed"].as_i64().expect("seed");
        assert_ne!(seed, 0);
        assert_ne!(seed, 987654, "不得复制模板来源窗口 seed");
        assert!(seeds.insert(seed), "新建窗口 seed 必须互不相同: {seed}");
        assert_eq!(w["osType"], "windows");
        assert_eq!(w["deviceCpu"], 16);
        assert_eq!(w["webRtc"], "webRtcDisabled");
        assert_eq!(w["screenPreset"], "2560x1440");
        assert_eq!(w["proxyId"], "px_chosen", "模板不得覆盖显式传入的代理");
        assert_eq!(w["groupId"], "grp_main");
        assert_eq!(w["remark"], "", "不得复制来源窗口备注");
    }

    // 单个 POST /windows 带 templateId。
    let single = call(
        &s,
        Method::POST,
        "/windows",
        Some(json!({"name": "单建窗口", "templateId": tpl_id})),
    )
    .await;
    assert_eq!(single.code(), 201, "single: {}", single.raw);
    assert!(!seeds.contains(&single.json["seed"].as_i64().unwrap()));
    assert_eq!(single.json["deviceCpu"], 16);
    assert_eq!(single.json["proxyId"], "");

    // 不存在的 templateId → 404 且不创建窗口。
    let before = s.app.store.list_windows().len();
    let missing = call(
        &s,
        Method::POST,
        "/windows",
        Some(json!({"name": "x", "templateId": "tpl_missing"})),
    )
    .await;
    assert_eq!(missing.code(), 404);
    assert_eq!(s.app.store.list_windows().len(), before);
}
