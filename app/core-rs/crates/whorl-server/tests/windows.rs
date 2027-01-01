//! 翻译 Go server_test.go / q1q2_test.go / shipfinal_test.go 的 windows CRUD 用例。

mod common;

use common::{call, do_req, empty, new_test_server, unlock_proxy_fingerprint};
use serde_json::{Value, json};

fn items(v: &Value) -> &Vec<Value> {
    v["items"].as_array().expect("items 应为数组")
}

#[tokio::test]
async fn window_and_new_proxy_commit_together() {
    let s = new_test_server();
    let proxy =
        json!({"host":"proxy.example","port":8080,"username":"alice","password":"test-secret"});
    for body in [
        json!({"name":"","newProxy":proxy}),
        json!({"name":"a","newProxy":proxy,"count":2}),
        json!({"name":"a","newProxy":proxy,"proxyId":"old"}),
        json!({"name":"a","newProxy":{"host":"x","port":0}}),
        json!({"name":"a"}),
    ] {
        let r = call(&s, "POST", "/windows/with-proxy", Some(body)).await;
        assert_eq!(r.code(), 400, "{}", r.raw);
    }
    assert!(s.app.store.list_proxies().is_empty());
    assert!(s.app.store.list_windows().is_empty());
    let r = call(
        &s,
        "POST",
        "/windows/with-proxy",
        Some(json!({"name":"a","newProxy":proxy})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert!(!r.raw.contains("test-secret"));
    let win = &s.app.store.list_windows()[0];
    let saved = s.app.store.get_proxy(&win.proxy_id).unwrap();
    assert_eq!(saved.password, "test-secret");
    let path = format!("/windows/{}/with-proxy", win.id);
    let r = call(&s, "PUT", &path, Some(json!({"newProxy":proxy}))).await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(s.app.store.list_proxies().len(), 1);
    assert_eq!(s.app.store.get_window(&win.id).unwrap().proxy_id, saved.id);
    let r = call(
        &s,
        "PUT",
        &path,
        Some(json!({"newProxy":proxy,"allowProxyChange":true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(!r.raw.contains("test-secret"));
    assert_ne!(s.app.store.get_window(&win.id).unwrap().proxy_id, saved.id);
    assert_eq!(s.app.store.list_proxies().len(), 2);
}

#[tokio::test]
async fn test_create_validation() {
    // Go TestCreateValidation：非法 os / count > 200 / 空名字都 400。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "x", "os": "beos"})),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid");
    assert_eq!(r.err_msg(), "os/osType 必须是 windows|macos|linux");
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "x", "count": 500})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");
    assert_eq!(r.err_msg(), "单次最多创建 200 个");
    let r = do_req(&s, "POST", "/windows", &s.key, Some(json!({"name": ""}))).await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
    // count < 1 归 1
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "neg", "count": -3})),
    )
    .await;
    assert_eq!(r.code(), 201);
    assert_eq!(r.json["total"], 1);
    // osType 优先级：osType > os > settings.defaultOsType
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "m", "os": "linux", "osType": "macos"})),
    )
    .await;
    assert_eq!(r.json["osType"], "macos");
    let _ = call(
        &s,
        "PUT",
        "/settings",
        Some(json!({"defaultOsType": "linux"})),
    )
    .await;
    let r = do_req(&s, "POST", "/windows", &s.key, Some(json!({"name": "d"}))).await;
    assert_eq!(r.json["osType"], "linux");
}

#[tokio::test]
async fn test_window_crud() {
    // Go TestWindowCRUD：完整生命周期（不真的起浏览器）。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "测试", "os": "macos", "count": 2})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["total"], 2, "应创建 2 个");
    let list = items(&r.json);
    let first = &list[0];
    let id = first["id"].as_str().expect("id").to_string();
    assert!(id.starts_with("win_"), "id 形状不符: {id}");
    assert_eq!(id.len(), "win_".len() + 6 + 1 + 4, "win_<6hex>_<seq4>");
    assert_eq!(first["osType"], "macos", "osType 未被尊重");
    // 默认命名：namePrefix 为空 → "name %d"
    assert_eq!(first["name"], "测试 1");
    assert_eq!(list[1]["name"], "测试 2");

    // 列表
    let r = do_req(&s, "GET", "/windows", &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["total"], 2);
    assert_eq!(r.json["totalAll"], 2);
    assert_eq!(r.json["workspace"], "default");
    let names: Vec<&str> = items(&r.json)
        .iter()
        .map(|w| w["name"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(names, vec!["测试 1", "测试 2"]);

    // 局部更新
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"name": "改过", "remark": "备注"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["name"], "改过");
    assert_eq!(r.json["remark"], "备注");
    assert!(
        r.json["timezoneAlign"].is_object(),
        "PUT 应带 timezoneAlign"
    );
    assert!(
        !r.json
            .get("timezoneMismatch")
            .is_some_and(Value::is_boolean)
            || r.json["timezoneMismatch"] == true
    );
    // id 不允许被 patch 改掉
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"id": "hacked"})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["id"], id.as_str(), "id 不该被 patch 改写");
    assert_eq!(r.err_code(), "");
    // GET 读回
    let r = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["name"], "改过");
    assert_eq!(r.json["remark"], "备注");
    assert!(r.json["timezoneAlign"].is_null(), "GET 不带 timezoneAlign");

    // 软删除：profiles/<id> 压缩进 trash/<id>.tar.gz 并删除原目录，随后可完整还原。
    let profile1 = s.dir.path().join("profiles").join(&id);
    std::fs::create_dir_all(profile1.join("Default/Cache")).unwrap();
    std::fs::write(profile1.join("Default/Cookies"), b"crud-cookie").unwrap();
    std::fs::write(profile1.join("Default/Cache/junk"), vec![0u8; 2048]).unwrap();
    let r = do_req(&s, "DELETE", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["deleted"], id.as_str());
    assert_eq!(r.json["trashed"], true);
    assert_eq!(r.json["profileRemoved"], true);
    assert_eq!(r.json["archived"], "");
    assert!(r.json["profileBytes"].as_i64().unwrap() > 0);
    assert!(!profile1.exists(), "软删后 profiles/<id> 应被压缩移除");
    let trash_gz = s.dir.path().join("trash").join(format!("{id}.tar.gz"));
    assert!(trash_gz.is_file(), "回收站压缩包应存在");
    assert_eq!(
        r.json["profileBytes"].as_i64().unwrap(),
        std::fs::metadata(&trash_gz).unwrap().len() as i64
    );
    assert!(!s.dir.path().join("archives").exists());
    let r = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 404, "软删后 GET 应 404");

    let r = do_req(
        &s,
        "POST",
        "/windows/trash/restore",
        &s.key,
        Some(json!({ "ids": [id] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["restoredIds"], json!([id]));
    assert_eq!(
        std::fs::read(profile1.join("Default/Cookies")).unwrap(),
        b"crud-cookie"
    );
    assert!(!profile1.join("Default/Cache").exists(), "缓存目录应跳过");
    assert!(!trash_gz.exists(), "还原后压缩包应删除");

    // 彻底删除（?permanent=true）：清理 profile 与记录，绝不写 archives/。
    let r = do_req(
        &s,
        "DELETE",
        &format!("/windows/{id}?permanent=true"),
        &s.key,
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["deleted"], id.as_str());
    assert_eq!(r.json["trashed"], false);
    assert_eq!(r.json["archived"], "");
    assert_eq!(r.json["profileRemoved"], true);
    assert_eq!(r.json["profileBytes"], 11);
    assert!(!profile1.exists());
    assert!(!s.dir.path().join("archives").exists());
    let r = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 404, "删除后应 404");
    // 手工删掉 profile 目录后再彻底删除：profileRemoved=false、profileBytes=0、archived=""
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "noprof"})),
    )
    .await;
    let id2 = r.json["id"].as_str().unwrap().to_string();
    std::fs::remove_dir_all(s.dir.path().join("profiles").join(&id2)).unwrap();
    let r = do_req(
        &s,
        "DELETE",
        &format!("/windows/{id2}?permanent=true"),
        &s.key,
        None,
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["trashed"], false);
    assert_eq!(
        r.json["archived"], "",
        "没有 profile 目录时 archived 为空串"
    );
    assert_eq!(r.json["profileRemoved"], false);
    assert_eq!(r.json["profileBytes"], 0);
    assert!(!s.dir.path().join("archives").exists());
}

#[tokio::test]
async fn create_flat_and_items_shapes() {
    // 历史行为：默认同时给单对象平铺字段 + items/total；?shape= 选形态。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/windows?shape=both",
        &s.key,
        Some(json!({"name": "flat", "count": 2})),
    )
    .await;
    assert_eq!(r.code(), 201);
    assert_eq!(r.json["name"], "flat 1", "顶层是 items[0] 的单对象字段");
    assert_eq!(r.json["id"], items(&r.json)[0]["id"]);
    assert_eq!(r.json["total"], 2);
    assert_eq!(items(&r.json).len(), 2);

    let r = do_req(
        &s,
        "POST",
        "/windows?shape=ITEMS",
        &s.key,
        Some(json!({"name": "old", "count": 1})),
    )
    .await;
    assert_eq!(r.code(), 201);
    let mut keys: Vec<&str> = r
        .json
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        vec!["items", "total"],
        "shape=items 只给 {{items,total}}"
    );
    assert_eq!(r.json["total"], 1);
    assert!(r.json.get("id").is_none());

    let r = do_req(
        &s,
        "POST",
        "/windows?shape=single",
        &s.key,
        Some(json!({"name": "one", "count": 3})),
    )
    .await;
    assert_eq!(r.code(), 201);
    assert_eq!(r.json["name"], "one 1");
    assert!(r.json.get("items").is_none(), "shape=single 只给单对象");
    assert!(r.json.get("total").is_none());
    // 未知 shape → 按 both 处理
    let r = do_req(
        &s,
        "POST",
        "/windows?shape=weird",
        &s.key,
        Some(json!({"name": "w"})),
    )
    .await;
    assert_eq!(r.code(), 201);
    assert_eq!(r.json["name"], "w");
    assert_eq!(r.json["total"], 1);
}

#[tokio::test]
async fn batch_create_parity() {
    // 翻译 Go q1q2_test.go TestBatchCreateMatchesSingleCreate / TestBatchCreateExplicitOverrideWins。
    let s = new_test_server();
    let one = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "solo", "seed": 424242})),
    )
    .await;
    let many = do_req(
        &s,
        "POST",
        "/windows/batch-create?shape=items",
        &s.key,
        Some(json!({"namePrefix": "B", "count": 2, "seed": 424242})),
    )
    .await;
    assert_eq!(many.code(), 201);
    let m = items(&many.json);
    assert_eq!(m.len(), 2);
    assert_eq!(m[0]["name"], "B-01");
    assert_eq!(m[1]["name"], "B-02");
    // 同 seed 同 OS → 派生指纹一致
    for k in [
        "userAgent",
        "platformVersion",
        "brand",
        "deviceCpu",
        "deviceMemory",
        "canvasSeed",
        "cookieSeed",
    ] {
        assert_eq!(m[0][k], one.json[k], "{k} 应与单建一致");
    }
    assert_ne!(m[0]["id"], m[1]["id"], "id 各自独立");
    // 显式字段覆盖派生值
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "ov", "brand": "Edge", "deviceCpu": 4, "userAgent": "CustomUA/1.0"})),
    )
    .await;
    assert_eq!(r.json["deviceCpu"], 4);
    assert_eq!(r.json["userAgent"], "CustomUA/1.0");
    assert_eq!(r.json["userAgentManual"], true);
    // names 逐条指定名字（不带 name 键时）：超出长度复用最后一个。
    let r = do_req(
        &s,
        "POST",
        "/windows?shape=items",
        &s.key,
        Some(json!({"names": ["n1", "n2"], "count": 3})),
    )
    .await;
    let ns: Vec<&str> = items(&r.json)
        .iter()
        .map(|w| w["name"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(ns, vec!["n1", "n2", "n2"]);
    // 历史行为（Go applyPatch 逐字）：同时给 name 与 names、count>1 时，applyPatch 的
    // `setStr("name")` 在序号名盖回之后执行，且 `len(names)==0` 才盖回 → 全部叫 name。
    // 这是 Go 的既有输出，Rust 照抄（记入已知差异）。
    let r = do_req(
        &s,
        "POST",
        "/windows?shape=items",
        &s.key,
        Some(json!({"name": "p", "names": ["n1", "n2"], "count": 3})),
    )
    .await;
    let ns: Vec<&str> = items(&r.json)
        .iter()
        .map(|w| w["name"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(ns, vec!["p", "p", "p"]);
    // 不带 names 且 count>1 时序号化名字盖回（applyPatch 里的 name 不把每条写成同一个）
    let r = do_req(
        &s,
        "POST",
        "/windows?shape=items",
        &s.key,
        Some(json!({"name": "pfx", "count": 2})),
    )
    .await;
    let ns: Vec<&str> = items(&r.json)
        .iter()
        .map(|w| w["name"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(ns, vec!["pfx 1", "pfx 2"]);
    // 显式 seed 使批量每条形似（Go：所有条都拿 explicitSeed）
    let r = do_req(
        &s,
        "POST",
        "/windows?shape=items",
        &s.key,
        Some(json!({"name": "s", "count": 2, "seed": 7})),
    )
    .await;
    assert_eq!(items(&r.json)[0]["seed"], 7);
    assert_eq!(items(&r.json)[1]["seed"], 7);
}

#[tokio::test]
async fn test_new_window_defaults_all_sync_on_via_api() {
    // Go TestNewWindowDefaultsAllSyncOnViaAPI（去掉 /export 部分）：8 个同步开关默认 true、3 个清理开关 false。
    let s = new_test_server();
    let r = do_req(&s, "POST", "/windows", &s.key, Some(json!({"name": "DEF"}))).await;
    assert!(r.json.get("error").is_none(), "创建失败: {}", r.raw);
    let id = r.json["id"].as_str().unwrap().to_string();
    let w = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None)
        .await
        .json;
    for k in [
        "bookSyncSwitch",
        "historySyncSwitch",
        "labelSyncSwitch",
        "cookieSyncSwitch",
        "passwordSyncSwitch",
        "dbSyncSwitch",
        "storageSyncSwitch",
        "sessionSyncSwitch",
    ] {
        assert_eq!(w[k], true, "{k} 默认应为 true");
    }
    for k in [
        "startupCacheCleanSwitch",
        "startupCookieCleanSwitch",
        "startupStorageCleanSwitch",
    ] {
        assert_eq!(w[k], false, "{k} 默认应为 false");
    }
    // TestDefaultFingerprintSwitchesOn：Go DefaultWindowFingerprint + fpgen.Apply 的默认值。
    for k in [
        "audioSwitch",
        "pictureSwitch",
        "videoSwitch",
        "webGlSwitch",
        "deviceGpuAccelerateSwitch",
        "canvasRandomSwitch",
        "portableCookies",
    ] {
        assert_eq!(w[k], true, "{k} 默认应为 true");
    }
    // 这几个是 fpgen 按 seed 派生的开关 / 随机品牌：只断言类型与取值范围。
    for k in [
        "webGlRandomSwitch",
        "fontRandomSwitch",
        "fingerprintNoise",
        "deviceTlsErrorIgnoreSwitch",
    ] {
        assert!(w[k].is_boolean(), "{k} 应为布尔");
    }
    assert!(["Chrome", "Edge", "Opera", "Vivaldi"].contains(&w["brand"].as_str().unwrap_or("")));
    assert!(
        w["userAgent"]
            .as_str()
            .unwrap()
            .contains("Chrome/159.0.0.0 Safari/537.36")
    );
    assert_eq!(w["status"], "idle");
    assert_eq!(w["coreType"], "chrome");
    assert_eq!(w["screenLocation"], "CENTER");
    assert_eq!(w["locationAssable"], "ask");
    assert_eq!(w["webRtc"], "webRtcProxy");
    assert_eq!(w["linkEngine"], "linkEngineGoogle");
    assert_eq!(w["storageQuota"], 10240);
    assert_eq!(w["pluginId"], json!([]));
    // fpgen.Apply 清掉手工 UA 标记（Go tag 是 `json:"userAgentManual"`，无 omitempty → 恒出现）
    assert_eq!(
        w["userAgentManual"], false,
        "新建后 userAgentManual 应为 false"
    );
    assert!(!w["ipLocationPauseSwitch"].as_bool().unwrap());
    let _ = empty();
}

#[tokio::test]
async fn test_update_window_no_dirty_write() {
    // Go TestUpdateWindowNoDirtyWrite：校验失败时 store 一个字节都不动。
    let s = new_test_server();
    unlock_proxy_fingerprint(&s);
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "脏写", "os": "windows", "count": 1})),
    )
    .await;
    assert_eq!(r.code(), 201);
    let id = r.json["id"].as_str().unwrap().to_string();
    let before = s.app.store.get_window(&id).expect("窗口存在");
    assert!(
        matches!(before.device_memory, 1 | 2 | 4 | 8),
        "基线 deviceMemory: {}",
        before.device_memory
    );
    let cases: [(&str, Value); 6] = [
        ("deviceMemory 超档", json!({"deviceMemory": 999})),
        ("deviceCpu 越界", json!({"deviceCpu": 9999})),
        ("timezone 非法", json!({"timezone": "Mars/Olympus"})),
        ("osType 非法", json!({"osType": "beos"})),
        ("screenLocation 非法", json!({"screenLocation": "NOPE"})),
        ("name 空", json!({"name": ""})),
    ];
    for (name, body) in cases {
        let r = do_req(&s, "PUT", &format!("/windows/{id}"), &s.key, Some(body)).await;
        assert_eq!(r.code(), 400, "{name}: 应 400");
        assert_eq!(r.err_code(), "invalid", "{name}");
        assert!(!r.err_msg().is_empty(), "{name}: 应带具体字段错误");
        let after = s.app.store.get_window(&id).expect("窗口还在");
        assert_eq!(
            after.device_memory, before.device_memory,
            "{name}: 校验失败却写了 deviceMemory"
        );
        assert_eq!(after.device_cpu, before.device_cpu, "{name}: deviceCpu");
        assert_eq!(after.timezone, before.timezone, "{name}: timezone");
        assert_eq!(after.os_type, before.os_type, "{name}: osType");
        assert_eq!(
            after.screen_location, before.screen_location,
            "{name}: screenLocation"
        );
        assert_eq!(after.name, before.name, "{name}: name");
    }
    // 合法请求仍要能写进去
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"deviceMemory": 4})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(s.app.store.get_window(&id).unwrap().device_memory, 4);
    // 再叠一个非法值：不能把它冲掉
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"deviceMemory": 999})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(s.app.store.get_window(&id).unwrap().device_memory, 4);
}

#[tokio::test]
async fn put_semantics_manual_flags_and_ua() {
    // applyPatch 的判别位语义（P2-1 / fixtz）：
    let s = new_test_server();
    unlock_proxy_fingerprint(&s);
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "sem", "os": "windows", "seed": 123456})),
    )
    .await;
    let id = r.json["id"].as_str().unwrap().to_string();
    let base = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None)
        .await
        .json;
    assert!(
        base["userAgent"]
            .as_str()
            .unwrap()
            .contains("Windows NT 10.0")
    );
    // 1) 改 brand → UA 自动重算（除非手工）
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"brand": "Edge"})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert!(
        r.json["userAgent"].as_str().unwrap().contains(" Edg/"),
        "改 brand 后 UA 应重算: {}",
        r.json["userAgent"]
    );
    assert_ne!(r.json["userAgent"], base["userAgent"]);
    // 2) 非空 userAgent → 手工值，此后改 brand 不再动它
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"userAgent": "Mine/1"})),
    )
    .await;
    assert_eq!(r.json["userAgent"], "Mine/1");
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"brand": "Opera"})),
    )
    .await;
    assert_eq!(
        r.json["userAgent"], "Mine/1",
        "手工 UA 不该被无关的 brand 修改推翻"
    );
    assert!(s.app.store.get_window(&id).unwrap().user_agent_manual);
    // 3) 空串 userAgent → 取消手工值并按当前 brand 重算
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"userAgent": ""})),
    )
    .await;
    assert!(
        r.json["userAgent"].as_str().unwrap().contains(" OPR/"),
        "空串应重算为当前 brand: {}",
        r.json["userAgent"]
    );
    // 4) timezone 非空 → Manual=true，之后 Align 不覆盖；空串 → 交回自动
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"timezone": "Asia/Tokyo"})),
    )
    .await;
    assert_eq!(r.json["timezone"], "Asia/Tokyo");
    let w = s.app.store.get_window(&id).unwrap();
    assert!(w.timezone_manual);
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"timezone": ""})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert!(
        !s.app.store.get_window(&id).unwrap().timezone_manual,
        "空串应取消手工值"
    );
    // 无代理时 Align 不动 timezone（空串），随后 NormalizeDefaults 补默认 America/New_York（同 Go）。
    assert_eq!(
        r.json["timezone"], "America/New_York",
        "取消手工后应走 NormalizeDefaults 默认值"
    );
    // 5) languageView 同理
    let _ = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"languageView": "ja-JP"})),
    )
    .await;
    assert!(s.app.store.get_window(&id).unwrap().language_manual);
    let _ = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"languageView": "  "})),
    )
    .await;
    assert!(!s.app.store.get_window(&id).unwrap().language_manual);
    // 6) autoTimezoneFromProxy：显式 false / true 都要能落库；缺席保持原值
    let _ = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"autoTimezoneFromProxy": false})),
    )
    .await;
    let w = s.app.store.get_window(&id).unwrap();
    assert_eq!(w.auto_timezone_from_proxy, Some(false));
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"remark": "x"})),
    )
    .await;
    assert_eq!(r.json["autoTimezoneFromProxy"], false, "缺席不改变开关");
    let _ = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"autoTimezoneFromProxy": true})),
    )
    .await;
    assert_eq!(
        s.app
            .store
            .get_window(&id)
            .unwrap()
            .auto_timezone_from_proxy,
        Some(true)
    );
}

#[tokio::test]
async fn put_status_alias_and_readonly_fields() {
    let s = new_test_server();
    unlock_proxy_fingerprint(&s);
    let r = do_req(&s, "POST", "/windows", &s.key, Some(json!({"name": "st"}))).await;
    let id = r.json["id"].as_str().unwrap().to_string();
    // status 别名：stopped → idle；error → error；running/starting 不接受（防脏数据复活）
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"status": "error"})),
    )
    .await;
    assert_eq!(r.json["status"], "error");
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"status": "running"})),
    )
    .await;
    assert_eq!(r.json["status"], "error", "running 不接受");
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"status": "stopped"})),
    )
    .await;
    assert_eq!(r.json["status"], "idle");
    // 白名单之外：seq / createdAt / workspaceId / proxyId 等
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"seq": 9999, "createdAt": 1, "workspaceId": "other", "teamId": "t1", "ownerUserId": "u1"})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_ne!(r.json["seq"], 9999, "seq 不可 patch");
    assert_eq!(r.json["createdAt"], r.json["createdAt"].as_i64().unwrap());
    assert_ne!(r.json["workspaceId"], "other", "workspaceId 不可 patch");
    assert_eq!(r.json["teamId"], "t1");
    assert_eq!(r.json["ownerUserId"], "u1");
    // 字段类型不对当没填（Go raw 语义），不 400
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"deviceCpu": "many", "remark": 5})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    // 空 body = 空 map（保持原值）
    let before = s.app.store.get_window(&id).unwrap();
    let r = common::do_h(&s, "PUT", &format!("/windows/{id}"), &s.key, &[], None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(s.app.store.get_window(&id).unwrap().name, before.name);
    // 未知顶层键被忽略（map[string]json.RawMessage 收）
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"nonsense": 1, "remark": "ok"})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["remark"], "ok");
    // 合法枚举 / 数值字段
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"longitude": 121.47, "latitude": 31.23, "pluginId": ["a", "b"], "touchDeviceType": "laptop",
                    "maxTouchPoints": 5, "windowWidth": 1600, "windowHeight": 900, "seed": 99})),
    )
    .await;
    assert_eq!(r.json["longitude"], 121.47);
    assert_eq!(r.json["latitude"], 31.23);
    assert_eq!(r.json["pluginId"], json!(["a", "b"]));
    assert_eq!(r.json["touchDeviceType"], "laptop");
    assert_eq!(r.json["maxTouchPoints"], 5);
    assert_eq!(r.json["windowWidth"], 1600);
    assert_eq!(r.json["seed"], 99);
    // pluginId: null → []
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"pluginId": null})),
    )
    .await;
    assert_eq!(r.json["pluginId"], json!([]));
    // 非法 touchDeviceType 由 Validate 拒
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"touchDeviceType": "watch"})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
}

#[tokio::test]
async fn put_unknown_id_and_wrong_verb_405() {
    let s = new_test_server();
    let r = do_req(
        &s,
        "PUT",
        "/windows/win_nope_0001",
        &s.key,
        Some(json!({"name": "x"})),
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    let r = do_req(&s, "DELETE", "/windows/win_nope_0001", &s.key, None).await;
    assert_eq!(r.code(), 404);
    // 历史行为：PATCH /windows/{id} → 405（不是 404）
    let r = do_req(
        &s,
        "PATCH",
        "/windows/win_nope_0001",
        &s.key,
        Some(json!({"name": "x"})),
    )
    .await;
    assert_eq!(r.code(), 405, "PATCH /windows/{{id}} 应 405");
    let allow = r.header("allow");
    assert!(
        allow.contains("GET") && allow.contains("PUT") && allow.contains("DELETE"),
        "Allow: {allow}"
    );
    // 未知路径 404（plain text，同 Go ServeMux）
    let r = do_req(&s, "GET", "/nope", &s.key, None).await;
    assert_eq!(r.code(), 404);
}

#[tokio::test]
async fn dto_json_keys_case_insensitive_raw_map_exact() {
    // 两类入参的 Go 语义不同，分别锁定：
    // 1) 结构体 DTO（Proxy / Group / Workspace / Settings …）：Go encoding/json 键名不区分大小写
    //    → canonicalize_keys 归一后 from_value。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"Host": "1.2.3.4", "PORT": 1080, "Protocol": "socks5h"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["host"], "1.2.3.4");
    assert_eq!(r.json["port"], 1080);
    assert_eq!(r.json["protocol"], "socks5");
    let r = do_req(
        &s,
        "POST",
        "/groups",
        &s.key,
        Some(json!({"NAME": "ci-group"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["name"], "ci-group");
    // 未知字段被拒（Go DisallowUnknownFields）。
    let r = do_req(
        &s,
        "POST",
        "/groups",
        &s.key,
        Some(json!({"name": "x", "bogus": 1})),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");
    // 2) 窗口补丁是 map[string]json.RawMessage：Go 只认精确键（"Name"/"OSTYPE" 不是白名单键）。
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"Name": "ci", "OSTYPE": "linux"})),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_msg(), "name 不能为空");
    // 大小写变体的键被当成无关键忽略，不报错。
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "ci", "OSTYPE": "linux"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_ne!(r.json["osType"], "linux");
}

#[tokio::test]
async fn delete_archives_profile_long_paths() {
    // 超过 100 字节单段文件名和深层 Service Worker 路径在软删压缩与还原后完整保留（GNU 长名扩展）。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "arch-long"})),
    )
    .await;
    let id = r.json["id"].as_str().unwrap().to_string();
    let profile = s.dir.path().join("profiles").join(&id);
    let deep = profile.join("Default/Service Worker/CacheStorage/5a9eff27f61490e3364186409f123dfe2a5540720123456789abcdef");
    std::fs::create_dir_all(&deep).unwrap();
    let long_name = format!("{}-LICENSE", "a".repeat(110));
    std::fs::write(deep.join(&long_name), b"license text").unwrap();
    std::fs::create_dir_all(profile.join("Default/Cache")).unwrap();
    std::fs::write(profile.join("Default/Cache/junk.bin"), vec![0u8; 4096]).unwrap();

    let r = do_req(&s, "DELETE", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["trashed"], true, "{}", r.raw);
    assert_eq!(r.json["archived"], "", "{}", r.raw);
    assert_eq!(r.json["profileRemoved"], true);
    assert!(!profile.exists(), "软删后 profiles/<id> 应被删除");
    let trash_gz = s.dir.path().join("trash").join(format!("{id}.tar.gz"));
    assert!(trash_gz.is_file(), "回收站压缩包应存在");
    assert_eq!(
        r.json["profileBytes"].as_i64().unwrap(),
        std::fs::metadata(&trash_gz).unwrap().len() as i64
    );
    assert!(!s.dir.path().join("archives").exists());

    let f = std::fs::File::open(&trash_gz).unwrap();
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
    let mut found = false;
    for e in ar.entries().unwrap() {
        let mut e = e.unwrap();
        let path = e.path().unwrap().to_string_lossy().replace('\\', "/");
        assert!(!path.contains("Default/Cache"), "缓存目录应跳过: {path}");
        if path.ends_with(&format!("Service Worker/CacheStorage/5a9eff27f61490e3364186409f123dfe2a5540720123456789abcdef/{long_name}")) {
            assert!(path.starts_with(&format!("{id}/Default/")));
            let mut body = String::new();
            std::io::Read::read_to_string(&mut e, &mut body).unwrap();
            assert_eq!(body, "license text");
            found = true;
        }
    }
    assert!(found, "长路径文件应写入回收站压缩包");

    let r = do_req(
        &s,
        "POST",
        "/windows/trash/restore",
        &s.key,
        Some(json!({ "ids": [id] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["restoredIds"], json!([id]));
    assert_eq!(
        std::fs::read(deep.join(&long_name)).unwrap(),
        b"license text"
    );
    assert!(
        !profile.join("Default/Cache").exists(),
        "还原后不应出现缓存目录"
    );
    assert!(!trash_gz.exists(), "还原后应删除回收站压缩包");

    // ?permanent=true 彻底删除：清理目录与记录，绝不产生 archives/ 文件。
    let r = do_req(
        &s,
        "DELETE",
        &format!("/windows/{id}?permanent=true"),
        &s.key,
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["trashed"], false);
    assert_eq!(r.json["archived"], "");
    assert_eq!(r.json["profileRemoved"], true);
    assert!(!profile.exists());
    assert!(!trash_gz.exists());
    assert!(!s.dir.path().join("archives").exists());
    assert!(s.app.store.get_window_any(&id).is_none());
}

#[tokio::test]
async fn delete_archives_profile_file_over_256_mib() {
    use std::io::{Read, Seek, SeekFrom, Write};

    let s = new_test_server();
    let r = call(&s, "POST", "/windows", Some(json!({"name": "arch-large"}))).await;
    let id = r.json["id"].as_str().unwrap().to_string();
    let profile = s.dir.path().join("profiles").join(&id);
    let offset = 256u64 << 20;
    let mut file = std::fs::File::create(profile.join("large.bin")).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(b"X").unwrap();
    drop(file);

    let r = call(&s, "DELETE", &format!("/windows/{id}"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["trashed"], true);
    assert_eq!(r.json["archived"], "");
    assert_eq!(r.json["profileRemoved"], true);
    assert!(!profile.exists(), "软删后 profiles/<id> 应被移除");
    let trash_gz = s.dir.path().join("trash").join(format!("{id}.tar.gz"));
    assert!(trash_gz.is_file(), "回收站压缩包应存在");
    assert_eq!(
        r.json["profileBytes"].as_i64().unwrap(),
        std::fs::metadata(&trash_gz).unwrap().len() as i64
    );
    assert!(!s.dir.path().join("archives").exists());

    let r = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({ "ids": [id] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["restoredIds"], json!([id]));
    assert!(!trash_gz.exists(), "还原后回收站压缩包应删除");
    let restored_file = profile.join("large.bin");
    assert_eq!(
        std::fs::metadata(&restored_file).unwrap().len(),
        offset + 1,
        "还原后文件大小必须超过 256 MiB"
    );
    let mut file = std::fs::File::open(&restored_file).unwrap();
    let mut head = [1u8; 1];
    file.read_exact(&mut head).unwrap();
    assert_eq!(head, [0], "稀疏前缀内容应还原为零");
    file.seek(SeekFrom::Start(offset)).unwrap();
    let mut tail = [0u8; 1];
    file.read_exact(&mut tail).unwrap();
    assert_eq!(&tail, b"X");

    let r = call(&s, "DELETE", &format!("/windows/{id}?permanent=true"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["trashed"], false);
    assert_eq!(r.json["archived"], "");
    assert_eq!(r.json["profileRemoved"], true);
    assert_eq!(r.json["profileBytes"].as_u64().unwrap(), offset + 1);
    assert!(!profile.exists());
    assert!(!trash_gz.exists());
    assert!(!s.dir.path().join("archives").exists());
}

#[tokio::test]
async fn delete_archives_profile_before_removing() {
    // 软删除：先压缩 profile 到 trash/<id>.tar.gz 并删源目录，再标 deleted_at；还原后完整读回，跳过 Default/Cache。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "arch"})),
    )
    .await;
    let id = r.json["id"].as_str().unwrap().to_string();
    // 新建时就建好了 profile 目录（B1）
    let profile = s.dir.path().join("profiles").join(&id);
    assert!(profile.is_dir(), "创建时应建 profiles/<id>/");
    std::fs::write(profile.join("hello.txt"), b"hello world").expect("write profile file");
    std::fs::create_dir_all(profile.join("Default/Cache")).unwrap();
    std::fs::write(profile.join("Default/Cache/junk.bin"), vec![0u8; 4096]).unwrap();

    let r = do_req(&s, "DELETE", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["trashed"], true);
    assert_eq!(r.json["profileRemoved"], true);
    assert_eq!(r.json["archived"], "");
    let trash_gz = s.dir.path().join("trash").join(format!("{id}.tar.gz"));
    assert!(
        trash_gz.is_file(),
        "回收站压缩包应存在: {}",
        trash_gz.display()
    );
    let arch_bytes = std::fs::metadata(&trash_gz).unwrap().len() as i64;
    assert!(arch_bytes > 0);
    assert_eq!(r.json["profileBytes"], arch_bytes);
    assert!(!profile.exists(), "软删后原未压缩 profile 目录应被删除");
    assert!(!s.dir.path().join("archives").exists());
    assert!(s.app.store.get_window(&id).is_none());
    assert!(s.app.store.get_window_any(&id).unwrap().deleted_at > 0);

    // 压缩包内容：hello.txt 在 <id>/hello.txt；Default/Cache 跳过
    let f = std::fs::File::open(&trash_gz).unwrap();
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
    let names: Vec<String> = ar
        .entries()
        .unwrap()
        .map(|e| {
            e.unwrap()
                .path()
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert!(names.contains(&format!("{id}/hello.txt")), "{names:?}");
    assert!(
        !names.iter().any(|n| n.contains("Cache")),
        "缓存目录应跳过: {names:?}"
    );

    // 还原：解压回 profiles/<id>，删压缩包，清 deleted_at
    let r = do_req(
        &s,
        "POST",
        "/windows/trash/restore",
        &s.key,
        Some(json!({ "ids": [id] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["restoredIds"], json!([id]));
    assert!(s.app.store.get_window(&id).is_some());
    assert_eq!(
        std::fs::read(profile.join("hello.txt")).unwrap(),
        b"hello world"
    );
    assert!(!profile.join("Default/Cache").exists());
    assert!(!trash_gz.exists());
    assert!(!s.dir.path().join("archives").exists());

    // 再软删进回收站后直接 ?permanent=true：profiles/<id> 与 trash/<id>.tar.gz 都不留，archives/ 也不生成
    let r = do_req(&s, "DELETE", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let r = do_req(
        &s,
        "DELETE",
        &format!("/windows/{id}?permanent=true"),
        &s.key,
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["trashed"], false);
    assert_eq!(r.json["archived"], "");
    assert_eq!(r.json["profileRemoved"], true);
    assert!(!profile.exists());
    assert!(!trash_gz.exists());
    assert!(s.app.store.get_window_any(&id).is_none());
    assert!(!s.dir.path().join("archives").exists());
}

#[tokio::test]
async fn list_windows_filter_status_and_q() {
    // Go TestListWindowsFilter（status / q / totalAll）。
    let s = new_test_server();
    let _ = do_req(
        &s,
        "POST",
        "/windows?shape=items",
        &s.key,
        Some(json!({"names": ["BATCH-01", "alpha", "beta"], "count": 3})),
    )
    .await;
    let r = do_req(&s, "GET", "/windows?q=batch", &s.key, None).await;
    assert_eq!(r.json["total"], 1);
    assert_eq!(r.json["totalAll"], 3);
    assert_eq!(items(&r.json)[0]["name"], "BATCH-01");
    let r = do_req(&s, "GET", "/windows?status=idle", &s.key, None).await;
    assert_eq!(r.json["total"], 3);
    let r = do_req(&s, "GET", "/windows?status=RUNNING", &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["total"], 0);
    assert_eq!(r.json["totalAll"], 3);
    let r = do_req(&s, "GET", "/windows?status=starting", &s.key, None).await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid_status");
    assert_eq!(
        r.err_msg(),
        "status 只支持 running / idle / error（收到 starting）"
    );
    // q 匹配 remark
    let id = r.json.get("id").and_then(Value::as_str);
    let _ = id;
    let all = do_req(&s, "GET", "/windows", &s.key, None).await;
    let aid = items(&all.json)[0]["id"].as_str().unwrap().to_string();
    let _ = do_req(
        &s,
        "PUT",
        &format!("/windows/{aid}"),
        &s.key,
        Some(json!({"remark": "UniqueNeedle"})),
    )
    .await;
    let r = do_req(&s, "GET", "/windows?q=uniqueneedle", &s.key, None).await;
    assert_eq!(r.json["total"], 1);
    // 叠加：status 先、q 后
    let r = do_req(
        &s,
        "GET",
        "/windows?status=idle&q=uniqueneedle",
        &s.key,
        None,
    )
    .await;
    assert_eq!(r.json["total"], 1);
    let r = do_req(
        &s,
        "GET",
        "/windows?status=error&q=uniqueneedle",
        &s.key,
        None,
    )
    .await;
    assert_eq!(r.json["total"], 0);
    assert_eq!(r.json["totalAll"], 3);
}

#[tokio::test]
async fn test_window_decorated() {
    // Go TestWindowDecorated：proxy / group 展开、密码不打码明文、group.count 现算、status=idle。
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"protocol": "socks5", "host": "1.2.3.4", "port": 1080, "username": "u", "password": "secret-pw-123", "remark": "测试"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    let pid = r.json["id"].as_str().unwrap().to_string();
    assert_eq!(r.json["account"], "u", "account 未从 username 投影");
    assert_eq!(r.json["maskedPassword"], "***", "maskedPassword 应打码");
    assert!(r.json.get("password").is_none(), "响应不应带 password 字段");
    assert_eq!(r.json["hasPassword"], true);
    assert_eq!(r.json["status"], "unknown");
    assert_eq!(r.json["latency"], 0);
    assert_eq!(r.json["flag"], "");
    assert_eq!(r.json["renewable"], false);
    assert_eq!(r.json["raw"], "socks5://u:***@1.2.3.4:1080 测试");
    assert!(!r.raw.contains("secret-pw-123"), "响应里出现明文密码");

    let r = do_req(
        &s,
        "POST",
        "/groups",
        &s.key,
        Some(json!({"name": "分组A"})),
    )
    .await;
    assert_eq!(r.code(), 201);
    let gid = r.json["id"].as_str().unwrap().to_string();
    assert_eq!(r.json["count"], 0);

    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "带资源", "proxyId": pid, "groupId": gid, "count": 1})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    let r = do_req(&s, "GET", "/windows", &s.key, None).await;
    let w = &items(&r.json)[0];
    assert_eq!(w["proxy"]["host"], "1.2.3.4", "proxy 展开不对");
    assert_eq!(w["proxy"]["account"], "u");
    assert!(w["proxy"].get("password").is_none());
    assert_eq!(w["group"]["name"], "分组A", "group 展开不对");
    assert_eq!(w["group"]["count"], 1, "group.count 应算出 1");
    assert_eq!(w["status"], "idle");
    // 列表项直接带真实 expectedScreen（供极简列表页直读，无需逐个单窗请求）
    assert!(w["effectiveWindowWidth"].as_i64().unwrap() > 0);
    assert!(w["expectedScreen"]["width"].as_i64().unwrap() > 0);
    assert!(w["expectedScreen"]["physicalWidth"].as_i64().unwrap() > 0);
    // 未绑代理/分组的窗口：proxy / group 为 null
    let _ = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "lonely"})),
    )
    .await;
    let r = do_req(&s, "GET", "/windows?q=lonely", &s.key, None).await;
    let lw = &items(&r.json)[0];
    assert!(lw["proxy"].is_null());
    assert!(lw["group"].is_null());
    // 单条读取也要展开
    let id = w["id"].as_str().unwrap().to_string();
    let r = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 200);
    assert!(r.json["proxy"].is_object(), "单条读取缺 proxy");
    assert!(r.json["group"].is_object());
    // 单条读的 expectedScreen 与 effective 尺寸
    assert!(r.json["expectedScreen"]["width"].as_i64().unwrap() > 0);
    assert!(r.json["expectedScreen"]["physicalWidth"].as_i64().unwrap() > 0);
    assert_eq!(
        w["expectedScreen"], r.json["expectedScreen"],
        "列表与单条读取的 expectedScreen 必须一致"
    );
    assert!(r.json["effectiveWindowHeight"].as_i64().unwrap() > 0);
    // 分组列表里 count 也反映
    let g = do_req(&s, "GET", "/groups", &s.key, None).await;
    assert_eq!(items(&g.json)[0]["count"], 1);
}

#[tokio::test]
async fn test_no_plaintext_password() {
    // Go TestNoPlaintextPassword：列表响应里没有明文密码。
    let s = new_test_server();
    let secret = "S3cr3t-Marker-PW";
    let r = do_req(&s, "POST", "/proxies", &s.key, Some(json!({"protocol": "http", "host": "9.9.9.9", "port": 8080, "username": "user1", "password": secret}))).await;
    let pid = r.json["id"].as_str().unwrap().to_string();
    assert!(!r.raw.contains(secret), "POST /proxies 回显了明文密码");
    let r = do_req(&s, "GET", "/proxies", &s.key, None).await;
    assert!(!r.raw.contains(secret), "GET /proxies 回显了明文密码");
    let _ = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "pw", "proxyId": pid})),
    )
    .await;
    let r = do_req(&s, "GET", "/windows", &s.key, None).await;
    assert!(!r.raw.contains(secret), "GET /windows 回显了明文密码");
    let wid = items(&r.json)[0]["id"].as_str().unwrap().to_string();
    let r = do_req(&s, "GET", &format!("/windows/{wid}"), &s.key, None).await;
    assert!(
        !r.raw.contains(secret),
        "GET /windows/{{id}} 回显了明文密码"
    );
    assert_eq!(r.json["proxy"]["hasPassword"], true);
    // 但存储里（加密载荷）确实保留了密码，供内核使用。
    assert_eq!(s.app.store.get_proxy(&pid).unwrap().password, secret);
}

#[tokio::test]
async fn delete_window_twice_and_running_state_reset() {
    let s = new_test_server();
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "twice"})),
    )
    .await;
    let id = r.json["id"].as_str().unwrap().to_string();
    assert_eq!(
        do_req(&s, "DELETE", &format!("/windows/{id}"), &s.key, None)
            .await
            .code(),
        200
    );
    let r = do_req(&s, "DELETE", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_msg(), format!("窗口不存在: {id}"));
    // store 里的 status 是脏的 running（外部 kill 弄脏）→ 读路径修正为 idle
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "dirty"})),
    )
    .await;
    let id = r.json["id"].as_str().unwrap().to_string();
    let _ = s
        .app
        .store
        .patch_window(&id, |w| w.status = "running".to_string())
        .unwrap();
    let r = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(
        r.json["status"], "idle",
        "记录说在跑、进程不在 → 读路径回退 idle"
    );
    let r = do_req(&s, "GET", "/windows?status=running", &s.key, None).await;
    assert_eq!(r.json["total"], 0, "过滤作用在运行态修正后的 view 上");
}

#[tokio::test]
async fn placeholder_routes_are_501_with_envelope() {
    // 尚未移植的路由挂 501 not_implemented 占位（列出仍占位的代表）。
    // 运行时四条（open/close/args/verify）已在第二轮接通，不再是占位。
    let s = new_test_server();
    // 动态取一条仍占位的路由来断言 501 信封（不写死题号：第二轮起占位集合逐日缩小）。
    let Some(entry) = whorl_server::placeholder_routes().into_iter().next() else {
        return;
    };
    let (method, pattern) = entry.split_once(' ').expect("METHOD /path");
    let path = pattern
        .replace("{id}", "win_x_0001")
        .replace("{mid}", "mem_x")
        .replace("{jobId}", "kjob_x");
    let body = if matches!(method, "POST" | "PUT") {
        Some(empty())
    } else {
        None
    };
    let r = do_req(&s, method, &path, &s.key, body).await;
    assert_eq!(r.code(), 501, "{entry}: {}", r.raw);
    assert_eq!(r.err_code(), "not_implemented");
    assert!(r.err_msg().contains(&entry), "{}", r.err_msg());
    assert_eq!(r.header("x-whorl-not-implemented"), "1");
}

#[tokio::test]
async fn legacy_profile_mode_requests_are_ignored() {
    let s = new_test_server();
    // 旧客户端 POST / PUT 携带 profileMode：不再报错或写入响应，窗口按普通指纹窗口创建/更新。
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "sm", "profileMode": "daily"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert!(r.json.get("profileMode").is_none(), "{}", r.raw);
    let id = r.json["id"].as_str().unwrap().to_string();
    let got = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None).await;
    assert!(got.json.get("profileMode").is_none(), "{}", got.raw);

    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"profileMode": "stealth"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(r.json.get("profileMode").is_none(), "{}", r.raw);
}

#[tokio::test]
async fn list_windows_returns_live_runtime_state_and_external_writes() {
    use whorl_launcher::RuntimeRecord;

    let s = new_test_server();
    let home = s.dir.path().to_str().unwrap().to_string();

    // 绑定代理与分组，验证 decorator 从共享快照读出的 proxy / group 正确。
    let px = do_req(
        &s,
        "POST",
        "/proxies",
        &s.key,
        Some(json!({"host": "127.0.0.1", "port": 18080, "protocol": "http"})),
    )
    .await;
    assert_eq!(px.code(), 201, "{}", px.raw);
    let px_id = px.json["id"].as_str().unwrap().to_string();

    let grp = do_req(
        &s,
        "POST",
        "/groups",
        &s.key,
        Some(json!({"name": "grp-live"})),
    )
    .await;
    assert_eq!(grp.code(), 201, "{}", grp.raw);
    let grp_id = grp.json["id"].as_str().unwrap().to_string();

    let created = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "live-a", "count": 2, "os": "windows", "proxyId": px_id, "groupId": grp_id})),
    )
    .await;
    assert_eq!(created.code(), 201, "{}", created.raw);

    let first = do_req(&s, "GET", "/windows", &s.key, None).await;
    assert_eq!(first.code(), 200);
    assert_eq!(first.json["total"], 2);
    assert_eq!(first.json["totalAll"], 2);
    for item in first.json["items"].as_array().unwrap() {
        assert_eq!(item["running"], false);
        assert_eq!(item["status"], "idle");
        assert_eq!(item["proxy"]["id"], px_id);
        assert_eq!(item["group"]["id"], grp_id);
        assert_eq!(item["group"]["count"], 2);
    }

    // runtime.json 写入本进程 pid → GET /windows 立即报告 running + port + injectionMode。
    let wid = first.json["items"][0]["id"].as_str().unwrap().to_string();
    whorl_launcher::runtime::put_runtime(
        &home,
        &RuntimeRecord {
            window_id: wid.clone(),
            pid: i64::from(std::process::id()),
            port: 9456,
            injection_mode: "extension".to_string(),
            injection_lost: true,
            ..RuntimeRecord::default()
        },
    )
    .unwrap();

    let running = do_req(&s, "GET", "/windows?status=running", &s.key, None).await;
    assert_eq!(running.json["total"], 1);
    assert_eq!(running.json["totalAll"], 2);
    let item = &running.json["items"][0];
    assert_eq!(item["id"], wid);
    assert_eq!(item["running"], true);
    assert_eq!(item["status"], "running");
    assert_eq!(item["port"], 9456);
    assert_eq!(item["injectionMode"], "extension");
    assert_eq!(item["injectionLost"], true);

    // 移除 runtime.json 记录后立刻回落 idle（无 stale 缓存）。
    whorl_launcher::runtime::remove_runtime(&home, &wid).unwrap();
    let stopped = do_req(&s, "GET", "/windows", &s.key, None).await;
    for it in stopped.json["items"].as_array().unwrap() {
        assert_eq!(it["running"], false);
        assert_eq!(it["status"], "idle");
        assert!(it.get("port").is_none());
    }

    // 另一个独立 Store 句柄改库 → GET /windows 立刻穿透看到。
    let other = whorl_store::Store::open(s.dir.path()).unwrap();
    other
        .patch_window(&wid, |w| w.name = "renamed-externally".to_string())
        .unwrap();
    let q = do_req(&s, "GET", "/windows?q=renamed-externally", &s.key, None).await;
    assert_eq!(q.json["total"], 1);
    assert_eq!(q.json["items"][0]["name"], "renamed-externally");
}

#[tokio::test]
async fn window_headless_field_create_patch_and_clear() {
    let s = new_test_server();
    let created = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "headless-test", "count": 2, "headless": true})),
    )
    .await;
    assert_eq!(created.code(), 201, "{}", created.raw);
    let list = do_req(&s, "GET", "/windows", &s.key, None).await;
    for item in items(&list.json) {
        assert_eq!(item["headless"], true, "{}", item);
    }
    let id = items(&list.json)[0]["id"].as_str().unwrap().to_string();

    let patched = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"headless": false})),
    )
    .await;
    assert_eq!(patched.code(), 200, "{}", patched.raw);
    assert_eq!(patched.json["headless"], false, "{}", patched.json);

    let cleared = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"headless": null})),
    )
    .await;
    assert_eq!(cleared.code(), 200, "{}", cleared.json);
    assert!(
        cleared.json.get("headless").is_none(),
        "null 跟随全局时不输出 headless 键：{}",
        cleared.json
    );
}

#[tokio::test]
async fn window_screen_preset_and_language_manual_patch() {
    let s = new_test_server();
    unlock_proxy_fingerprint(&s);
    let created = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "fp-preset", "osType": "windows", "count": 1})),
    )
    .await;
    assert_eq!(created.code(), 201, "{}", created.raw);
    let id = created.json["id"].as_str().unwrap().to_string();

    // 显式选择精简档位：保存并反映到 expectedScreen 与 seed 无关的稳定尺寸。
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"screenPreset": "2048x1152"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["screenPreset"], "2048x1152", "{}", r.json);
    assert_eq!(r.json["expectedScreen"]["width"], 2048);
    assert_eq!(r.json["expectedScreen"]["height"], 1152);
    assert_eq!(r.json["expectedScreen"]["devicePixelRatio"], 1.25);
    assert_eq!(r.json["expectedScreen"]["physicalWidth"], 2560);
    assert_eq!(r.json["expectedScreen"]["physicalHeight"], 1440);

    // 4K 150% 预设：逻辑 2560x1440，物理 3840x2160。
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"screenPreset": "3840x2160"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["screenPreset"], "3840x2160");
    assert_eq!(r.json["expectedScreen"]["width"], 2560);
    assert_eq!(r.json["expectedScreen"]["height"], 1440);
    assert_eq!(r.json["expectedScreen"]["devicePixelRatio"], 1.5);
    assert_eq!(r.json["expectedScreen"]["physicalWidth"], 3840);
    assert_eq!(r.json["expectedScreen"]["physicalHeight"], 2160);

    // 已下线的 1536x864 与其余非法档位一样忽略不写入；null 清空回到按 seed 派生。
    for bad in ["1536x864", "1366x768"] {
        let r = do_req(
            &s,
            "PUT",
            &format!("/windows/{id}"),
            &s.key,
            Some(json!({"screenPreset": bad})),
        )
        .await;
        assert_eq!(r.code(), 200, "{}", r.raw);
        assert_eq!(r.json["screenPreset"], "3840x2160", "bad preset {bad}");
    }

    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"screenPreset": null})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(r.json.get("screenPreset").is_none(), "{}", r.json);

    // 语言自动模式：前端发空 languageView + languageManual=false → 不锁手工。
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"languageView": "", "languageManual": false})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(
        r.json.get("languageManual").is_none(),
        "false 省略该键：{}",
        r.json
    );

    // 手工锁定：显式 languageManual=true 优先。
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"languageView": "ja-JP", "languageManual": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["languageView"], "ja-JP");
    assert_eq!(r.json["languageManual"], true);

    // 改回自动：传 languageManual=false，随后带 timezone 的 align 可覆盖语言。
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"languageView": "en-US", "languageManual": false})),
    )
    .await;
    assert!(r.json.get("languageManual").is_none(), "{}", r.json);
}

#[tokio::test]
async fn core_type_and_version_stay_in_sync_for_miniblink() {
    let s = new_test_server();
    unlock_proxy_fingerprint(&s);
    // 只给 coreType=miniblink：coreVersion 必须归一到 MiniBlink 的版本标签，不能留着 Chromium 159。
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "mb", "coreType": "miniblink"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    let id = r.json["id"].as_str().expect("id").to_string();
    assert_eq!(r.json["coreType"], "miniblink", "{}", r.json);
    assert_eq!(r.json["coreVersion"], whorl_miniblink::MINIBLINK_VERSION);

    // 显式 coreVersion 优先，不被归一覆盖。
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"coreType": "miniblink", "coreVersion": "132.custom"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["coreVersion"], "132.custom");

    // 切回 chrome 且未显式给版本：回到 Chromium 默认版本。
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({"coreType": "chrome"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["coreType"], "chrome");
    assert_eq!(r.json["coreVersion"], "159.0.8154.113");

    // 普通 chrome 创建不受影响。
    let r = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "std", "coreType": "chrome"})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(r.json["coreVersion"], "159.0.8154.113");
}

#[tokio::test]
async fn put_auto_timezone_unlocks_manual_flags_and_aligns_with_new_proxy() {
    let s = new_test_server();
    unlock_proxy_fingerprint(&s);
    let px = call(
        &s,
        "POST",
        "/proxies",
        Some(json!({"host": "127.0.0.1", "port": 7898, "protocol": "socks5", "timezone": "America/Chicago"})),
    )
    .await;
    let pid = px.json["id"].as_str().unwrap().to_string();
    let w = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({
            "name": "locked",
            "timezone": "Asia/Seoul",
            "languageView": "ko-KR",
            "autoTimezoneFromProxy": true
        })),
    )
    .await;
    assert_eq!(w.code(), 201, "{}", w.raw);
    let wid = w.json["id"].as_str().unwrap().to_string();
    assert!(
        w.json.get("timezoneManual").is_none(),
        "非空 timezone 也不应锁手工: {}",
        w.raw
    );

    // 模拟已被旧版误锁 timezoneManual=true 的窗口：再提交完整窗口表单改绑代理并开启跟随出口。
    s.app
        .store
        .patch_window(&wid, |x| x.timezone_manual = true)
        .unwrap();
    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        &s.key,
        Some(json!({
            "proxyId": pid,
            "autoTimezoneFromProxy": true,
            "timezoneManual": false,
            "languageManual": false,
            "timezone": "",
            "languageView": ""
        })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["timezone"], "America/Chicago");
    assert_eq!(r.json["languageView"], "en-US");
    assert!(r.json.get("timezoneManual").is_none());
    assert!(r.json.get("languageManual").is_none());

    // 即便旧客户端回传非空 timezone 但显式 timezoneManual=false，也不得重新锁死。
    let r2 = do_req(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        &s.key,
        Some(json!({
            "autoTimezoneFromProxy": true,
            "timezoneManual": false,
            "languageManual": false,
            "timezone": "Asia/Tokyo"
        })),
    )
    .await;
    assert_eq!(r2.code(), 200, "{}", r2.raw);
    assert_eq!(r2.json["timezone"], "America/Chicago");
    assert!(r2.json.get("timezoneManual").is_none());
}

#[tokio::test]
async fn test_window_pin_and_reorder() {
    let s = new_test_server();
    let mut ids = Vec::new();
    for name in ["w-a", "w-b", "w-c"] {
        let r = do_req(&s, "POST", "/windows", &s.key, Some(json!({"name": name}))).await;
        assert_eq!(r.code(), 201, "{}", r.raw);
        ids.push(r.json["id"].as_str().unwrap().to_string());
    }

    let list = call(&s, "GET", "/windows", None).await;
    let got: Vec<&str> = items(&list.json)
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    assert_eq!(got, ids);

    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{}", ids[2]),
        &s.key,
        Some(json!({"pinned": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["pinned"], true);
    let list = call(&s, "GET", "/windows", None).await;
    let got: Vec<&str> = items(&list.json)
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    assert_eq!(got, vec![ids[2].as_str(), ids[0].as_str(), ids[1].as_str()]);

    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{}", ids[0]),
        &s.key,
        Some(json!({"orderedIds": [ids[0], ids[2]]})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let got: Vec<&str> = items(&r.json)
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        got,
        vec![ids[2].as_str(), ids[0].as_str(), ids[1].as_str()],
        "pinned 仍优先，其余按 seq"
    );

    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{}", ids[2]),
        &s.key,
        Some(json!({"pinned": false})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json.get("pinned"), None, "false 不序列化");
    let list = call(&s, "GET", "/windows", None).await;
    let got: Vec<&str> = items(&list.json)
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    assert_eq!(got, vec![ids[0].as_str(), ids[2].as_str(), ids[1].as_str()]);

    let stored = s.app.store.get_window(&ids[0]).unwrap();
    assert_eq!(stored.seq, 1);

    let r = do_req(
        &s,
        "PUT",
        &format!("/windows/{}", ids[1]),
        &s.key,
        Some(json!({"orderedIds": [ids[1], ids[2], ids[0]], "pinned": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let moved = s.app.store.get_window(&ids[1]).unwrap();
    assert!(moved.pinned);
    assert_eq!(moved.seq, 1);
    assert!(!s.app.store.get_window(&ids[0]).unwrap().pinned);
}

#[tokio::test]
async fn list_windows_filters_status_and_query_before_decoration_preserving_total_all() {
    use whorl_launcher::runtime::RuntimeRecord;

    let s = new_test_server();
    let home = s.dir.path().to_string_lossy().into_owned();

    let mut ids = Vec::new();
    for (name, remark) in [
        ("win-live", "alpha-live"),
        ("win-dead", "alpha-dead"),
        ("win-err", "alpha-err"),
        ("win-other", "beta-idle"),
        ("win-deleted", "alpha-deleted"),
    ] {
        let r = do_req(
            &s,
            "POST",
            "/windows",
            &s.key,
            Some(json!({"name": name, "remark": remark})),
        )
        .await;
        assert_eq!(r.code(), 201, "{}", r.raw);
        ids.push(r.json["id"].as_str().unwrap().to_string());
    }

    // win-live: persisted idle, live PID in runtime.json -> effective status "running"
    whorl_launcher::runtime::put_runtime(
        &home,
        &RuntimeRecord {
            window_id: ids[0].clone(),
            pid: i64::from(std::process::id()),
            port: 9501,
            injection_mode: "extension".to_string(),
            ..RuntimeRecord::default()
        },
    )
    .unwrap();

    // win-dead: persisted running, dead PID in runtime.json -> effective status "idle"
    s.app
        .store
        .patch_window(&ids[1], |w| {
            w.status = whorl_model::status::RUNNING.to_string();
        })
        .unwrap();
    whorl_launcher::runtime::put_runtime(
        &home,
        &RuntimeRecord {
            window_id: ids[1].clone(),
            pid: 999_999_999,
            port: 9502,
            ..RuntimeRecord::default()
        },
    )
    .unwrap();

    // win-err: persisted error, no live PID -> effective status "error"
    s.app
        .store
        .patch_window(&ids[2], |w| {
            w.status = whorl_model::status::ERROR.to_string();
        })
        .unwrap();

    // win-deleted: soft-deleted -> excluded from both items and totalAll
    s.app
        .store
        .patch_window(&ids[4], |w| {
            w.deleted_at = 1_700_000_000;
        })
        .unwrap();

    // Invalid status returns 400 INVALID_STATUS.
    let bad = do_req(&s, "GET", "/windows?status=bogus", &s.key, None).await;
    assert_eq!(bad.code(), 400, "{}", bad.raw);
    assert_eq!(bad.err_code(), whorl_server::error::codes::INVALID_STATUS);

    // status=running matches only live PID window; totalAll stays 4.
    let r_running = do_req(&s, "GET", "/windows?status=running", &s.key, None).await;
    assert_eq!(r_running.code(), 200, "{}", r_running.raw);
    assert_eq!(r_running.json["total"], 1);
    assert_eq!(r_running.json["totalAll"], 4);
    assert_eq!(items(&r_running.json)[0]["id"], ids[0]);
    assert_eq!(items(&r_running.json)[0]["status"], "running");
    assert_eq!(items(&r_running.json)[0]["running"], true);

    // status=idle includes dead-PID persisted-running window + normal idle window.
    let r_idle = do_req(&s, "GET", "/windows?status=idle", &s.key, None).await;
    assert_eq!(r_idle.code(), 200, "{}", r_idle.raw);
    assert_eq!(r_idle.json["total"], 2);
    assert_eq!(r_idle.json["totalAll"], 4);
    let idle_ids: Vec<&str> = items(&r_idle.json)
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    assert_eq!(idle_ids, vec![ids[1].as_str(), ids[3].as_str()]);
    assert_eq!(items(&r_idle.json)[0]["status"], "idle");
    assert_eq!(items(&r_idle.json)[0]["running"], false);

    // status=error matches only error window.
    let r_err = do_req(&s, "GET", "/windows?status=error", &s.key, None).await;
    assert_eq!(r_err.code(), 200, "{}", r_err.raw);
    assert_eq!(r_err.json["total"], 1);
    assert_eq!(r_err.json["totalAll"], 4);
    assert_eq!(items(&r_err.json)[0]["id"], ids[2]);

    // Combined status=idle&q=alpha matches only win-dead, preserving totalAll=4.
    let r_combo = do_req(&s, "GET", "/windows?status=idle&q=ALPHA", &s.key, None).await;
    assert_eq!(r_combo.code(), 200, "{}", r_combo.raw);
    assert_eq!(r_combo.json["total"], 1);
    assert_eq!(r_combo.json["totalAll"], 4);
    assert_eq!(items(&r_combo.json)[0]["id"], ids[1]);

    // Non-matching query returns empty list, preserving totalAll=4.
    let r_empty = do_req(&s, "GET", "/windows?q=no-match-anywhere", &s.key, None).await;
    assert_eq!(r_empty.code(), 200, "{}", r_empty.raw);
    assert_eq!(r_empty.json["total"], 0);
    assert_eq!(r_empty.json["totalAll"], 4);
    assert!(items(&r_empty.json).is_empty());
}

#[tokio::test]
async fn expected_screen_reuses_cache_without_cross_os_or_preset_bleed() {
    struct ScreenCase {
        name: &'static str,
        os: &'static str,
        preset: Option<&'static str>,
        tb: i64,
        ww: i64,
        wh: i64,
    }

    let s = new_test_server();
    let shared_seed: i64 = 424_242;

    let specs = [
        ScreenCase {
            name: "win-base",
            os: "windows",
            preset: None,
            tb: 0,
            ww: 1280,
            wh: 800,
        },
        ScreenCase {
            name: "mac-base",
            os: "macos",
            preset: None,
            tb: 0,
            ww: 1280,
            wh: 800,
        },
        ScreenCase {
            name: "win-preset",
            os: "windows",
            preset: Some("3840x2160"),
            tb: 60,
            ww: 2500,
            wh: 1400,
        },
        ScreenCase {
            name: "win-preset-2x",
            os: "windows",
            preset: Some("3840x2160@2"),
            tb: 48,
            ww: 1900,
            wh: 1050,
        },
        ScreenCase {
            name: "win-taskbar",
            os: "windows",
            preset: None,
            tb: 120,
            ww: 1900,
            wh: 1020,
        },
    ];

    let mut ids = Vec::new();
    for c in &specs {
        let r = do_req(
            &s,
            "POST",
            "/windows",
            &s.key,
            Some(json!({"name": c.name, "osType": c.os})),
        )
        .await;
        assert_eq!(r.code(), 201, "{}", r.raw);
        let id = r.json["id"].as_str().unwrap().to_string();
        s.app
            .store
            .patch_window(&id, |w| {
                w.seed = shared_seed;
                w.os_type = c.os.to_string();
                w.screen_preset = c.preset.map(ToString::to_string);
                w.taskbar_height = c.tb;
                w.window_width = c.ww;
                w.window_height = c.wh;
            })
            .unwrap();
        ids.push(id);
    }

    let list = do_req(&s, "GET", "/windows", &s.key, None).await;
    assert_eq!(list.code(), 200, "{}", list.raw);
    assert_eq!(list.json["total"], specs.len());

    for item in items(&list.json) {
        let id = item["id"].as_str().unwrap();
        let w = s.app.store.get_window(id).unwrap();
        let fp = whorl_fpgen::from_window(&w);
        let exp = whorl_fpgen::expected_for(&w);
        let (pw, ph) = whorl_kernel::expected_physical(&w, &fp);
        let (ew, eh) = whorl_kernel::window_size(&w, &fp);

        let es = &item["expectedScreen"];
        assert_eq!(
            es["width"], exp.screen_width,
            "width mismatch for {}",
            w.name
        );
        assert_eq!(
            es["height"], exp.screen_height,
            "height mismatch for {}",
            w.name
        );
        assert_eq!(
            es["devicePixelRatio"],
            whorl_server::wire::go_number(exp.device_pixel_ratio),
            "dpr mismatch for {}",
            w.name
        );
        assert_eq!(es["physicalWidth"], pw, "pw mismatch for {}", w.name);
        assert_eq!(es["physicalHeight"], ph, "ph mismatch for {}", w.name);
        assert_eq!(
            item["effectiveWindowWidth"], ew,
            "effectiveWindowWidth mismatch for {}",
            w.name
        );
        assert_eq!(
            item["effectiveWindowHeight"], eh,
            "effectiveWindowHeight mismatch for {}",
            w.name
        );
    }

    // Verify preset windows actually reflect their preset dimensions.
    let preset_item = items(&list.json)
        .iter()
        .find(|v| v["name"] == "win-preset")
        .unwrap();
    assert_eq!(preset_item["expectedScreen"]["width"], 2560);
    assert_eq!(preset_item["expectedScreen"]["height"], 1440);
    assert_eq!(preset_item["expectedScreen"]["devicePixelRatio"], 1.5);
    assert_eq!(preset_item["expectedScreen"]["physicalWidth"], 3840);
    assert_eq!(preset_item["expectedScreen"]["physicalHeight"], 2160);
}

#[tokio::test]
async fn decorate_one_matches_decorator_decorate_exactly() {
    let s = new_test_server();

    // Create multiple proxies and groups so Decorator builds non-trivial maps.
    let mut proxy_ids = Vec::new();
    for i in 0..5 {
        let r = call(
            &s,
            "POST",
            "/proxies",
            Some(json!({
                "host": format!("10.0.0.{}", i + 1),
                "port": 8080 + i,
                "username": format!("user{i}"),
                "password": format!("secret{i}"),
                "country": "US",
            })),
        )
        .await;
        assert_eq!(r.code(), 201, "{}", r.raw);
        proxy_ids.push(r.json["id"].as_str().unwrap().to_string());
    }
    let mut group_ids = Vec::new();
    for name in ["grp-a", "grp-b", "grp-c"] {
        let r = call(&s, "POST", "/groups", Some(json!({"name": name}))).await;
        assert_eq!(r.code(), 201, "{}", r.raw);
        group_ids.push(r.json["id"].as_str().unwrap().to_string());
    }

    // Create windows covering proxy+group, proxy-only, group-only, neither, and dangling IDs.
    let cases = [
        (
            "both-1",
            Some(proxy_ids[0].as_str()),
            Some(group_ids[0].as_str()),
        ),
        (
            "both-2",
            Some(proxy_ids[1].as_str()),
            Some(group_ids[0].as_str()),
        ),
        ("proxy-only", Some(proxy_ids[2].as_str()), None),
        ("group-only", None, Some(group_ids[1].as_str())),
        ("neither", None, None),
        ("dangling", Some("px_missing"), Some("grp_missing")),
    ];
    let mut win_ids = Vec::new();
    for (name, pid, gid) in cases {
        let r = do_req(&s, "POST", "/windows", &s.key, Some(json!({"name": name}))).await;
        assert_eq!(r.code(), 201, "{}", r.raw);
        let wid = r.json["id"].as_str().unwrap().to_string();
        s.app
            .store
            .patch_window(&wid, |w| {
                w.proxy_id = pid.unwrap_or("").to_string();
                w.group_id = gid.unwrap_or("").to_string();
            })
            .unwrap();
        win_ids.push(wid);
    }

    let decorator = whorl_server::wire::new_decorator(&s.app.store);
    for wid in &win_ids {
        let w = s.app.store.get_window(wid).unwrap();
        let from_batch = Value::Object(decorator.decorate(&w));
        let from_one = Value::Object(whorl_server::wire::decorate_one(&s.app.store, &w));
        assert_eq!(
            from_one, from_batch,
            "decorate_one parity failed for {}",
            w.name
        );
    }
}

#[tokio::test]
async fn test_window_kernel_drift_warnings_non_breaking() {
    let s = new_test_server();
    unlock_proxy_fingerprint(&s);

    // Default clean Windows window omits kernelDriftWarnings (non-breaking schema).
    let created = do_req(
        &s,
        "POST",
        "/windows",
        &s.key,
        Some(json!({"name": "clean-win", "os": "windows", "count": 1})),
    )
    .await;
    assert_eq!(created.code(), 201, "{}", created.raw);
    let id = created.json["id"].as_str().unwrap().to_string();
    assert!(
        created.json.get("kernelDriftWarnings").is_none(),
        "default windows profile should omit kernelDriftWarnings: {}",
        created.raw
    );

    let got_clean = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(got_clean.code(), 200, "{}", got_clean.raw);
    assert!(got_clean.json.get("kernelDriftWarnings").is_none());

    // Patching ignored/conflicting fields surfaces kernelDriftWarnings on PUT and GET.
    let patched = do_req(
        &s,
        "PUT",
        &format!("/windows/{id}"),
        &s.key,
        Some(json!({
            "brand": "Edge",
            "webGlRandomSwitch": true,
            "hostGpu": true
        })),
    )
    .await;
    assert_eq!(patched.code(), 200, "{}", patched.raw);
    let warnings = patched.json["kernelDriftWarnings"]
        .as_array()
        .expect("kernelDriftWarnings array on patch");
    assert!(
        warnings
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("brand")),
        "expected brand drift warning: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("webGlRandomSwitch")),
        "expected webGlRandomSwitch warning: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("hostGpu")),
        "expected hostGpu drift warning: {warnings:?}"
    );

    let got_drifted = do_req(&s, "GET", &format!("/windows/{id}"), &s.key, None).await;
    assert_eq!(got_drifted.code(), 200, "{}", got_drifted.raw);
    let get_warnings = got_drifted.json["kernelDriftWarnings"]
        .as_array()
        .expect("kernelDriftWarnings array on GET");
    assert!(!get_warnings.is_empty());
}
