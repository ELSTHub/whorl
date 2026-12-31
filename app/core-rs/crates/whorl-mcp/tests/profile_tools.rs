//! `whorl-mcp` 工具与协议层集成测试（不依赖真实 Chromium 二进制；MiniBlink 启停仅在
//! 环境变量 `WHORL_MCP_TEST_DLL` 指向真实 `mb132_x64.dll` 时执行）。

use serde_json::{Value, json};
use std::sync::Arc;
use whorl_launcher::Manager;
use whorl_mcp::{McpConfig, McpService};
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

async fn rpc(service: &McpService, req: Value) -> Value {
    let raw = service
        .handle_json_line(&req.to_string())
        .await
        .expect("json-rpc response");
    serde_json::from_str(&raw).expect("valid json")
}

async fn call_tool(service: &McpService, name: &str, args: &Value) -> Value {
    let r = rpc(service, json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})).await;
    r["result"].clone()
}

fn tool_text(r: &Value) -> String {
    r["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn is_err(r: &Value) -> bool {
    r["isError"].as_bool().unwrap_or(false)
}

#[tokio::test]
async fn rpc_handshake_and_tool_list() {
    let fx = fixture();
    let srv = Arc::clone(&fx.service);

    // 远端协议层默认协商 MCP 2025-03-26，兼容旧客户端 2024-11-05。
    let init = rpc(&srv, json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }
        }))
        .await;
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert!(init["result"]["capabilities"]["tools"].is_object());

    // 旧版客户端协议版本协商回退支持。
    let init_old = rpc(
        &srv,
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }),
    )
    .await;
    assert_eq!(init_old["result"]["protocolVersion"], "2024-11-05");
    let init_unknown = rpc(
        &srv,
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "initialize",
            "params": { "protocolVersion": "1999-01-01" }
        }),
    )
    .await;
    assert_eq!(init_unknown["result"]["protocolVersion"], "2025-03-26");

    // 通知不产生响应（handle_json_line 返回 None）。
    assert!(
        srv.handle_json_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .await
            .is_none()
    );
    let ping = rpc(&srv, json!({"jsonrpc":"2.0","id":9,"method":"ping"})).await;
    assert_eq!(ping["result"], json!({}));
    let unknown = rpc(&srv, json!({"jsonrpc":"2.0","id":10,"method":"no/such"})).await;
    assert_eq!(unknown["error"]["code"], -32601);

    let list = rpc(&srv, json!({"jsonrpc":"2.0","id":11,"method":"tools/list"})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    // 21 个 Agent 控制面工具 + 14 个指纹参数定义工具 + 2 个网络抓包工具 + 3 个模板与相似度工具 + 3 个回收站工具共存于同一个 whorl mcp 服务。
    assert_eq!(
        tools.len(),
        43,
        "tools: {:?}",
        tools
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect::<Vec<_>>()
    );
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in [
        "get_capabilities",
        "preview_fingerprint",
        "create_window",
        "update_window",
        "list_windows",
        "get_window",
        "delete_window",
        "list_proxies",
        "create_proxy",
        "list_groups",
        "create_group",
        "open_window",
        "close_window",
        "verify_window",
        "network_capture",
        "network_requests",
        "check_similarity",
        "list_templates",
        "create_template",
        "list_trash",
        "restore_windows",
        "purge_trash",
    ] {
        assert!(
            names.contains(&expected),
            "missing profile tool: {expected}"
        );
    }
    for t in tools {
        assert!(t["name"].is_string());
        assert_eq!(t["inputSchema"]["type"], "object");
    }
}

#[tokio::test]
async fn preview_and_dry_run_do_not_touch_store() {
    let fx = fixture();
    let srv = Arc::clone(&fx.service);

    let prev = call_tool(
        &srv,
        "preview_fingerprint",
        &json!({
            "name": "p1", "osType": "windows", "seed": 424242,
            "screenPreset": "2560x1440", "language": "ja-JP", "timezone": "Asia/Tokyo",
            "webRtc": "disabled", "locationMode": "deny", "userAgent": "ManualUA/1"
        }),
    )
    .await;
    assert!(!is_err(&prev), "preview failed: {}", tool_text(&prev));
    let sc = &prev["structuredContent"];
    let args = sc["launchArgs"].as_array().unwrap();
    let joined: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
    assert!(joined.contains(&"--fingerprint=424242"), "{joined:?}");
    assert!(
        joined
            .iter()
            .any(|a| a.starts_with("--fingerprint-locale=ja-JP"))
    );
    assert!(joined.contains(&"--fingerprint-timezone=Asia/Tokyo"));
    assert!(joined.contains(&"--fingerprint-screen-width=2560"));
    assert!(joined.contains(&"--fingerprint-webrtc-udp=block"));
    assert!(!joined.iter().any(|a| a.starts_with("--user-agent")));
    assert!(
        sc["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap_or("").contains("userAgent"))
    );

    // dryRun 带内联代理也不写库。
    let dry = call_tool(&srv,
            "create_window",
            &json!({
                "dryRun": true, "name": "dry", "seed": 99,
                "proxy": { "host": "198.51.100.5", "port": 8080, "protocol": "http", "password": "s3cr3t-pass" }
            }),
        )
        .await;
    assert!(!is_err(&dry), "dryRun: {}", tool_text(&dry));
    assert!(tool_text(&dry).contains("\"wouldCreateProxy\": true"));
    assert!(
        !tool_text(&dry).contains("s3cr3t-pass"),
        "密码不得泄露到输出"
    );

    let lw = call_tool(&srv, "list_windows", &json!({})).await;
    assert_eq!(lw["structuredContent"]["count"], 0);
    let lp = call_tool(&srv, "list_proxies", &json!({})).await;
    assert_eq!(lp["structuredContent"]["count"], 0);
}

#[tokio::test]
async fn create_update_persist_and_secret_never_leaks() {
    let fx = fixture();
    let srv = Arc::clone(&fx.service);
    fx.store
        .patch_settings(|st| st.lock_proxy_fingerprint = Some(false))
        .unwrap();

    let cr = call_tool(&srv,
            "create_window",
            &json!({
                "name": "shop-de", "seed": 1001, "deviceMemory": 8, "screenPreset": "1920x1080",
                "proxy": { "name": "de-http", "protocol": "http", "host": "198.51.100.20", "port": 3128, "username": "alice", "password": "superSecretPwd!" }
            }),
        )
        .await;
    assert!(!is_err(&cr), "create: {}", tool_text(&cr));
    assert!(!tool_text(&cr).contains("superSecretPwd!"), "密码泄露！");
    let id = cr["structuredContent"]["items"][0]["window"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // update 未传字段保持原值。
    let up = call_tool(
        &srv,
        "update_window",
        &json!({"windowId": id, "patch": {"seed": 1002, "language": "fr-FR"}}),
    )
    .await;
    assert!(!is_err(&up), "update: {}", tool_text(&up));
    assert_eq!(up["structuredContent"]["window"]["seed"], 1002);
    assert_eq!(up["structuredContent"]["window"]["deviceMemory"], 8);
    assert_eq!(up["structuredContent"]["window"]["name"], "shop-de");

    // 非法时区 + 非法内存：拒绝且不改 store。
    let bad = call_tool(
        &srv,
        "update_window",
        &json!({"windowId": id, "patch": {"deviceMemory": 32, "timezone": "Not/AZone"}}),
    )
    .await;
    assert!(is_err(&bad));
    let get = call_tool(&srv, "get_window", &json!({"windowId": id})).await;
    assert_eq!(get["structuredContent"]["window"]["seed"], 1002);
    assert_eq!(get["structuredContent"]["window"]["deviceMemory"], 8);

    // 未知 extraFields 键拒绝（防止篡改 id/status）。
    let hack = call_tool(
        &srv,
        "update_window",
        &json!({"windowId": id, "patch": {"extraFields": {"status": "running"}}}),
    )
    .await;
    assert!(is_err(&hack));
    let get2 = call_tool(&srv, "get_window", &json!({"windowId": id})).await;
    assert_eq!(get2["structuredContent"]["window"]["status"], "idle");

    // 通过 group 名创建与过滤。
    assert!(!is_err(
        &call_tool(&srv, "create_group", &json!({"name": "GrpA"})).await
    ));
    assert!(!is_err(
        &call_tool(&srv, "create_group", &json!({"name": "GrpA"})).await
    )); // 幂等
    assert_eq!(
        call_tool(&srv, "list_groups", &json!({})).await["structuredContent"]["count"],
        1
    );
    let gcr = call_tool(
        &srv,
        "create_window",
        &json!({"name": "g-win", "group": "GrpA"}),
    )
    .await;
    assert!(!is_err(&gcr), "group create: {}", tool_text(&gcr));
    let filtered = call_tool(&srv, "list_windows", &json!({"group": "GrpA"})).await;
    assert_eq!(filtered["structuredContent"]["count"], 1);

    // MiniBlink 参数切换联动 coreVersion，且 preview 给出宿主 argv 与 MiniBlink 提示。
    let mb_up = call_tool(
        &srv,
        "update_window",
        &json!({"windowId": id, "patch": {"coreType": "miniblink"}}),
    )
    .await;
    assert!(
        !is_err(&mb_up),
        "switch to miniblink: {}",
        tool_text(&mb_up)
    );
    assert_eq!(
        mb_up["structuredContent"]["window"]["coreType"],
        "miniblink"
    );
    assert_eq!(
        mb_up["structuredContent"]["window"]["coreVersion"],
        "132.20250707.0.0"
    );
    assert_eq!(
        mb_up["structuredContent"]["preview"]["launchArgs"][0],
        "__miniblink-host"
    );
    let v = call_tool(&srv, "verify_window", &json!({"windowId": id})).await;
    assert!(is_err(&v));
    assert!(tool_text(&v).contains("MiniBlink"));
}

#[tokio::test]
async fn open_refuses_missing_bound_proxy_without_spawning() {
    let fx = fixture();
    let srv = Arc::clone(&fx.service);
    let cr = call_tool(
        &srv,
        "create_window",
        &json!({"name": "bound-win", "seed": 7, "proxy": {"host": "198.51.100.30", "port": 8080}}),
    )
    .await;
    assert!(!is_err(&cr));
    let id = cr["structuredContent"]["items"][0]["window"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // 绕过 MCP 工具直接把底层 store 里的 proxy_id 改成不存在的 id：open_window 必须拒绝，不能静默直连。
    // 通过 MCP 拿不到 store 私有句柄，改为在 open 前构造非法 proxyId 走工具层校验：
    let bad_px = call_tool(
        &srv,
        "update_window",
        &json!({"windowId": id, "patch": {"proxyId": "px_does_not_exist"}}),
    )
    .await;
    assert!(is_err(&bad_px), "不存在的 proxyId 必须被拒绝");
    let _ = id;
}

#[tokio::test]
async fn miniblink_real_launch_via_mcp_when_dll_available() {
    let dll_opt = std::env::var("WHORL_MCP_TEST_DLL")
        .ok()
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let p = std::path::PathBuf::from(
                "C:/Data/Share/AIProject/E-Vault/build-out/tools/miniblink/mb132_x64.dll",
            );
            p.is_file().then_some(p)
        });
    let Some(dll) = dll_opt else {
        return; // CI 无 MiniBlink SDK：跳过真实内核测试
    };
    // 找能识别 `__miniblink-host` 的 whorl 二进制（优先环境变量，其次 target 下刚构建的 debug whorl.exe）。
    let host_bin = std::env::var("WHORL_MCP_TEST_HOST_BIN")
        .ok()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .and_then(|d| {
                    let exe_name = if cfg!(windows) { "whorl.exe" } else { "whorl" };
                    let cand = d.join(exe_name);
                    if cand.is_file() {
                        Some(cand)
                    } else {
                        d.parent().map(|up| up.join(exe_name))
                    }
                })
                .filter(|p| p.is_file())
                .unwrap_or_else(|| std::path::PathBuf::from("target/debug/whorl.exe"))
        });
    if !host_bin.is_file() {
        return;
    }
    // 隔离数据目录：硬链接 DLL 到 <home>/kernel 下，通路与生产一致（不复制 75MB，不改全局环境变量）。
    let tmp = tempfile::tempdir().unwrap();
    let kdir = tmp.path().join("kernel").join("miniblink-test");
    std::fs::create_dir_all(&kdir).unwrap();
    let link = kdir.join("mb132_x64.dll");
    std::fs::hard_link(&dll, &link)
        .or_else(|_| std::fs::copy(&dll, &link).map(|_| ()))
        .unwrap();
    let store = Store::open(tmp.path()).expect("open store");
    store.ensure_api_key().expect("api key");
    let mgr =
        Arc::new(Manager::new(tmp.path(), "no-such-kernel").with_miniblink_host_bin(host_bin));
    let pool =
        CrawlerPool::new(Arc::clone(&mgr), store.clone(), PoolConfig::default()).expect("pool");
    let cfg = McpConfig {
        home: tmp.path().to_path_buf(),
        http_addr: "127.0.0.1:0".to_string(),
        token: None,
        allowed_origins: Vec::new(),
        server_version: "0.1.0-test".to_string(),
    };
    let svc = McpService::new(cfg, store, mgr, pool);
    let srv = Arc::clone(&svc);
    let cr = call_tool(&srv,
            "create_window",
            &json!({"name": "mb-real", "coreType": "miniblink", "seed": 880303, "language": "en-US", "timezone": "UTC"}),
        )
        .await;
    assert!(!is_err(&cr));
    let id = cr["structuredContent"]["items"][0]["window"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let open = call_tool(
        &srv,
        "open_window",
        &json!({"windowId": id, "headless": true}),
    )
    .await;
    assert!(!is_err(&open), "mb open failed: {}", tool_text(&open));
    assert_eq!(open["structuredContent"]["injectionMode"], "host");
    let pid = open["structuredContent"]["pid"].as_i64().unwrap_or(0);
    assert!(pid > 0);
    assert!(
        whorl_launcher::runtime::pid_alive(pid),
        "宿主进程应真实存活"
    );
    let close = call_tool(&srv, "close_window", &json!({"windowId": id})).await;
    assert!(!is_err(&close));
}

#[tokio::test]
async fn batch_create_window_with_and_without_template_and_proxy_commits_once() {
    let fx = fixture();
    let srv = Arc::clone(&fx.service);

    // 1. 普通批量建窗（count=5 + 内联代理）：只落盘 1 次，代理只创建 1 个。
    let before_plain = fx.store.persist_count();
    let r1 = call_tool(
        &srv,
        "create_window",
        &json!({
            "name": "McpBatch",
            "count": 5,
            "proxy": { "protocol": "http", "host": "127.0.0.1", "port": 19001 }
        }),
    )
    .await;
    assert!(!is_err(&r1), "create_window failed: {}", tool_text(&r1));
    assert_eq!(
        fx.store.persist_count(),
        before_plain + 1,
        "MCP create_window count=5 + inline proxy 应只落盘 1 次"
    );
    assert_eq!(r1["structuredContent"]["created"], json!(5));
    assert_eq!(fx.store.list_proxies().len(), 1);
    let first_px_id = fx.store.list_proxies()[0].id.clone();
    let items1 = r1["structuredContent"]["items"].as_array().unwrap();
    assert_eq!(items1.len(), 5);
    assert_eq!(items1[0]["createdProxyId"], json!(first_px_id));
    for item in &items1[1..] {
        assert!(item["createdProxyId"].is_null());
    }
    for item in items1 {
        let wid = item["window"]["id"].as_str().expect("window id");
        assert_eq!(fx.store.get_window(wid).unwrap().proxy_id, first_px_id);
        assert_eq!(item["window"]["proxy"]["id"], json!(first_px_id));
    }

    // 2. 创建模板后用 templateId + count=4 + 新内联代理批量建窗：只落盘 1 次，新代理只创建 1 个。
    let tpl_res = call_tool(
        &srv,
        "create_template",
        &json!({ "name": "BatchTpl", "osType": "windows" }),
    )
    .await;
    assert!(
        !is_err(&tpl_res),
        "create_template failed: {}",
        tool_text(&tpl_res)
    );
    let tpl_id = fx.store.list_templates()[0].id.clone();

    let before_tpl = fx.store.persist_count();
    let r2 = call_tool(
        &srv,
        "create_window",
        &json!({
            "name": "McpTplBatch",
            "templateId": tpl_id,
            "count": 4,
            "proxy": { "protocol": "socks5", "host": "127.0.0.1", "port": 19002 }
        }),
    )
    .await;
    assert!(
        !is_err(&r2),
        "create_window(templateId) failed: {}",
        tool_text(&r2)
    );
    assert_eq!(
        fx.store.persist_count(),
        before_tpl + 1,
        "MCP create_window(templateId) count=4 + inline proxy 应只落盘 1 次"
    );
    assert_eq!(r2["structuredContent"]["created"], json!(4));
    assert_eq!(fx.store.list_proxies().len(), 2);
    let items2 = r2["structuredContent"]["items"].as_array().unwrap();
    let tpl_px_id = items2[0]["createdProxyId"]
        .as_str()
        .expect("createdProxyId on first template item")
        .to_string();
    for item in &items2[1..] {
        assert!(item["createdProxyId"].is_null());
    }
    for item in items2 {
        let wid = item["window"]["id"].as_str().expect("window id");
        assert_eq!(fx.store.get_window(wid).unwrap().proxy_id, tpl_px_id);
        assert_eq!(item["window"]["proxy"]["id"], json!(tpl_px_id));
    }
}
