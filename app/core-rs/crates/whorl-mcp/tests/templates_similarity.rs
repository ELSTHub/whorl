//! 验证 MCP 新增的 `check_similarity` / `list_templates` / `create_template` 与 `create_window(templateId=...)`。

use serde_json::{Value, json};
use std::sync::Arc;
use whorl_launcher::Manager;
use whorl_mcp::{McpConfig, McpService};
use whorl_model::defaults::default_window_fingerprint;
use whorl_pool::{CrawlerPool, PoolConfig};
use whorl_store::Store;

struct Fixture {
    _tmp: tempfile::TempDir,
    service: Arc<McpService>,
    store: Store,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = Store::open(tmp.path()).expect("open store");
    store.ensure_api_key().expect("api key");
    let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
    let pool =
        CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).expect("pool");
    let cfg = McpConfig {
        home: tmp.path().to_path_buf(),
        http_addr: "127.0.0.1:0".to_string(),
        token: None,
        allowed_origins: Vec::new(),
        server_version: "0.1.0-test".to_string(),
    };
    let service = McpService::new(cfg, store.clone(), mgr, pool);
    Fixture {
        _tmp: tmp,
        service,
        store,
    }
}

async fn call_tool(service: &McpService, name: &str, args: &Value) -> Value {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": name, "arguments": args }
    });
    let raw = service
        .handle_json_line(&req.to_string())
        .await
        .expect("json-rpc response");
    let v: Value = serde_json::from_str(&raw).expect("valid json");
    v["result"].clone()
}

fn is_err(r: &Value) -> bool {
    r["isError"].as_bool().unwrap_or(false)
}

fn seed_window(
    fx: &Fixture,
    id: &str,
    name: &str,
    seed: i64,
    group_id: &str,
) -> whorl_model::Window {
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
    fx.store.put_window(w).expect("put window");
    fx.store.get_window(id).expect("reget")
}

#[tokio::test]
async fn mcp_similarity_and_template_tools_end_to_end() {
    let fx = fixture();
    let srv = Arc::clone(&fx.service);

    // 工具注册与注解检查。
    let init_req = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}).to_string();
    let list_raw = srv.handle_json_line(&init_req).await.unwrap();
    let list_v: Value = serde_json::from_str(&list_raw).unwrap();
    let tools = list_v["result"]["tools"].as_array().unwrap();
    let find_tool = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("缺工具 {name}"))
            .clone()
    };
    assert_eq!(
        find_tool("check_similarity")["annotations"]["readOnlyHint"],
        true
    );
    assert_eq!(
        find_tool("list_templates")["annotations"]["readOnlyHint"],
        true
    );
    assert_eq!(
        find_tool("create_template")["annotations"]["readOnlyHint"],
        false
    );
    assert!(find_tool("create_window")["inputSchema"]["properties"]["templateId"].is_object());

    fx.store
        .add_group(whorl_model::Group {
            id: "grp_tokyo".into(),
            name: "日本组".into(),
            ..whorl_model::Group::default()
        })
        .expect("add group");
    seed_window(&fx, "win_a", "东京主号", 555000, "grp_tokyo");
    seed_window(&fx, "win_b", "东京副号", 555000, "grp_tokyo");
    let mut c = seed_window(&fx, "win_c", "外部窗口", 999888, "");
    c.proxy_id = String::new();
    fx.store.put_window(c).unwrap();

    // 1) check_similarity 默认阈值 + 分组 id / 分组名 / windowIds 过滤。
    let rep = call_tool(&srv, "check_similarity", &json!({})).await;
    assert!(!is_err(&rep), "check_similarity: {rep}");
    let sc = &rep["structuredContent"];
    assert_eq!(sc["totalWindows"], 3);
    assert_eq!(sc["riskCount"], 1);
    assert_eq!(sc["highRiskPairs"][0]["sameSeed"], true);
    assert_eq!(sc["highRiskPairs"][0]["windowAName"], "东京主号");
    assert_eq!(sc["highRiskPairs"][0]["windowBName"], "东京副号");

    for group_arg in ["grp_tokyo", "日本组"] {
        let r = call_tool(&srv, "check_similarity", &json!({"group": group_arg})).await;
        assert!(!is_err(&r));
        assert_eq!(
            r["structuredContent"]["totalWindows"], 2,
            "group={group_arg}"
        );
        assert_eq!(r["structuredContent"]["checkedPairs"], 1);
    }
    let by_ids = call_tool(
        &srv,
        "check_similarity",
        &json!({"windowIds": ["win_a", "win_c"], "threshold": 0.95}),
    )
    .await;
    assert!(!is_err(&by_ids));
    assert_eq!(by_ids["structuredContent"]["totalWindows"], 2);
    assert_eq!(by_ids["structuredContent"]["threshold"], 0.95);

    for bad in [json!(0), json!(1.2), json!(-1), json!("bad")] {
        let r = call_tool(&srv, "check_similarity", &json!({"threshold": bad})).await;
        assert!(is_err(&r), "非法 threshold {bad} 应报错");
    }

    // 2) create_template：从窗口提取 + 显式参数直接创建。
    let from_w = call_tool(
        &srv,
        "create_template",
        &json!({"name": "东京模板", "description": "从主号提取", "fromWindowId": "win_a"}),
    )
    .await;
    assert!(
        !is_err(&from_w),
        "create_template fromWindowId: {}",
        from_w["content"]
    );
    let tpl = &from_w["structuredContent"];
    let tpl_id = tpl["id"].as_str().unwrap().to_string();
    assert!(tpl_id.starts_with("tpl_"));
    assert_eq!(tpl["name"], "东京模板");
    assert!(tpl.get("seed").is_none());
    assert!(tpl.get("proxyId").is_none());
    assert!(
        from_w["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("summary")
    );

    let direct = call_tool(
        &srv,
        "create_template",
        &json!({
            "name": "美式办公模板",
            "cpuCores": 12,
            "deviceMemory": 4,
            "osType": "linux",
            "webRtc": "disabled",
            "timezone": "America/New_York",
            "screenPreset": "2560x1440"
        }),
    )
    .await;
    assert!(
        !is_err(&direct),
        "create_template direct: {}",
        direct["content"]
    );
    let dsc = &direct["structuredContent"];
    assert_eq!(dsc["osType"], "linux");
    assert_eq!(dsc["deviceCpu"], 12);
    assert_eq!(dsc["deviceMemory"], 4);
    assert_eq!(dsc["webRtc"], "webRtcDisabled");
    assert_eq!(dsc["timezone"], "America/New_York");

    let invalid = call_tool(&srv, "create_template", &json!({"name": "  "})).await;
    assert!(is_err(&invalid));
    let missing_from = call_tool(
        &srv,
        "create_template",
        &json!({"name": "x", "fromWindowId": "win_missing"}),
    )
    .await;
    assert!(is_err(&missing_from));

    // 3) list_templates 返回 2 条。
    let lt = call_tool(&srv, "list_templates", &json!({})).await;
    assert!(!is_err(&lt));
    assert_eq!(lt["structuredContent"]["count"], 2);
    assert_eq!(
        lt["structuredContent"]["items"].as_array().unwrap().len(),
        2
    );

    // 4) create_window 带 templateId：批量生成独立 seed，不复制来源代理。
    fx.store
        .add_proxy(whorl_model::Proxy {
            id: "px_mcp_origin".into(),
            name: "来源代理".into(),
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: 18100,
            ..whorl_model::Proxy::default()
        })
        .expect("add proxy");
    fx.store
        .patch_window("win_a", |w| w.proxy_id = "px_mcp_origin".to_string())
        .expect("bind proxy on source");

    let create_w = call_tool(
        &srv,
        "create_window",
        &json!({"name": "新店", "count": 3, "templateId": tpl_id, "webRtc": "disabled"}),
    )
    .await;
    assert!(
        !is_err(&create_w),
        "create_window templateId: {}",
        create_w["content"]
    );
    let items = create_w["structuredContent"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    let mut seeds = std::collections::HashSet::new();
    for item in items {
        let w = &item["window"];
        let seed = w["seed"].as_i64().expect("summary seed");
        assert_ne!(seed, 555000);
        assert!(seeds.insert(seed), "批量创建 seed 必须互不相同");
        assert_eq!(w["proxy"], Value::Null, "模板不得复制来源窗口代理");
        assert_eq!(w["remark"], "");
        assert!(w["name"].as_str().unwrap_or("").starts_with("新店"));
    }

    let missing_tpl = call_tool(
        &srv,
        "create_window",
        &json!({"name": "x", "templateId": "tpl_missing"}),
    )
    .await;
    assert!(is_err(&missing_tpl));
}
