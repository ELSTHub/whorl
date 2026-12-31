//! 窗口回收站 MCP 工具集成测试：
//! 覆盖 `delete_window` 默认软删除压缩到 `trash/<id>.tar.gz` → `list_trash`（压缩包体积）→ `restore_windows`（解压还原并删包）→ `purge_trash` / `emptyAll` / `permanent`（彻底清理且不生成 `archives/` 文件）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use whorl_launcher::Manager;
use whorl_launcher::profile_archive::{trash_archive_bytes, trash_archive_path};
use whorl_mcp::{McpConfig, McpService};
use whorl_pool::{CrawlerPool, PoolConfig};
use whorl_store::Store;

struct Fixture {
    home: PathBuf,
    _tmp: tempfile::TempDir,
    service: Arc<McpService>,
    store: Store,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().expect("tempdir");
    let store = Store::open(tmp.path()).expect("open store");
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
        home: tmp.path().to_path_buf(),
        _tmp: tmp,
        service,
        store,
    }
}

async fn call_tool(svc: &McpService, name: &str, args: &Value) -> Value {
    let raw = svc
        .handle_json_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            })
            .to_string(),
        )
        .await
        .expect("json-rpc response");
    let v: Value = serde_json::from_str(&raw).expect("valid json");
    v["result"].clone()
}

fn sc(res: &Value) -> &Value {
    assert_eq!(res["isError"], json!(false), "tool failed: {res}");
    &res["structuredContent"]
}

fn write_profile(home: &Path, id: &str, payload: &[u8]) -> PathBuf {
    let dir = whorl_launcher::launchargs::profile_dir(home, id);
    std::fs::create_dir_all(dir.join("Default")).expect("create profile dir");
    std::fs::write(dir.join("Default").join("Cookies"), payload).expect("write cookie file");
    dir
}

fn assert_no_archives(home: &Path) {
    let archives = home.join("archives");
    if archives.exists() {
        assert_eq!(
            std::fs::read_dir(&archives).expect("read archives").count(),
            0,
            "回收站流程不得生成 archives/ 文件"
        );
    }
}

async fn create_window(svc: &McpService, name: &str, remark: &str) -> String {
    let r = call_tool(
        svc,
        "create_window",
        &json!({ "name": name, "remark": remark, "seed": 1234 }),
    )
    .await;
    sc(&r)["items"][0]["window"]["id"]
        .as_str()
        .expect("created id")
        .to_string()
}

#[tokio::test]
async fn trash_tool_schemas_are_registered() {
    let fx = fixture();
    let raw = fx
        .service
        .handle_json_line(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
        .await
        .expect("response");
    let v: Value = serde_json::from_str(&raw).unwrap();
    let tools = v["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 43);
    let find = |name: &str| -> &Value {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("missing tool {name}"))
    };
    let del = find("delete_window");
    assert_eq!(
        del["inputSchema"]["properties"]["permanent"]["type"],
        "boolean"
    );
    assert_eq!(del["inputSchema"]["required"], json!(["windowId"]));
    assert_eq!(
        find("restore_windows")["inputSchema"]["required"],
        json!(["windowIds"])
    );
    assert_eq!(
        find("purge_trash")["inputSchema"]["properties"]["emptyAll"]["type"],
        "boolean"
    );
}

#[tokio::test]
async fn soft_delete_list_restore_and_purge_lifecycle() {
    let fx = fixture();
    let svc = &fx.service;
    let a_id = create_window(svc, "AlphaShop", "美股一号店").await;
    let b_id = create_window(svc, "BetaShop", "欧站备用").await;
    let keep_id = create_window(svc, "Keeper", "正常保留").await;

    let a_payload = b"0123456789";
    let b_payload = b"01234567890123456789";
    let a_dir = write_profile(&fx.home, &a_id, a_payload);
    let b_dir = write_profile(&fx.home, &b_id, b_payload);
    let keep_dir = write_profile(&fx.home, &keep_id, b"keep");
    let a_archive = trash_archive_path(&fx.home, &a_id);
    let b_archive = trash_archive_path(&fx.home, &b_id);

    // 1. 默认软删除：压缩到 trash/<id>.tar.gz，删除未压缩 profile 目录，再移入回收站。
    let del = call_tool(svc, "delete_window", &json!({ "windowId": a_id })).await;
    let del_sc = sc(&del);
    assert_eq!(del_sc["deleted"], json!(true));
    assert_eq!(del_sc["trashed"], json!(true));
    assert_eq!(del_sc["id"], json!(a_id));
    assert_eq!(del_sc["name"], json!("AlphaShop"));
    assert_eq!(del_sc["profileRemoved"], json!(true));
    assert!(del_sc["deletedAt"].as_i64().unwrap_or(0) > 0);
    assert!(a_archive.is_file(), "软删除必须生成 trash/<id>.tar.gz");
    let a_bytes = trash_archive_bytes(&fx.home, &a_id);
    assert!(a_bytes > 0);
    assert_eq!(del_sc["profileBytes"], json!(a_bytes));
    assert!(!a_dir.exists(), "软删除压缩后必须删除未压缩 profile 目录");
    assert_no_archives(&fx.home);
    assert!(fx.store.get_window(&a_id).is_none());
    assert!(fx.store.get_window_any(&a_id).is_some());

    // 重复删除同一回收站窗口返回明确错误，不影响压缩包。
    let del_again = call_tool(svc, "delete_window", &json!({ "windowId": a_id })).await;
    assert_eq!(del_again["isError"], json!(true));
    assert!(a_archive.is_file());

    // list_windows 与 get_window 不可见。
    let lw = call_tool(svc, "list_windows", &json!({})).await;
    assert_eq!(sc(&lw)["count"], json!(2));
    let get_a = call_tool(svc, "get_window", &json!({ "windowId": a_id })).await;
    assert_eq!(get_a["isError"], json!(true));

    // 2. list_trash 可见 + q 过滤 name / remark + profileBytes 返回压缩包字节。
    call_tool(svc, "delete_window", &json!({ "windowId": b_id })).await;
    assert!(b_archive.is_file());
    assert!(!b_dir.exists());
    let b_bytes = trash_archive_bytes(&fx.home, &b_id);
    assert!(b_bytes > 0);
    let trash = call_tool(svc, "list_trash", &json!({})).await;
    let trash_sc = sc(&trash);
    assert_eq!(trash_sc["count"], json!(2));
    assert_eq!(trash_sc["totalBytes"], json!(a_bytes + b_bytes));
    let items = trash_sc["items"].as_array().unwrap();
    assert!(items.iter().any(|it| it["id"] == a_id
        && it["name"] == "AlphaShop"
        && it["remark"] == "美股一号店"
        && it["profileBytes"] == a_bytes
        && it["deletedAt"].as_i64().unwrap_or(0) > 0));
    assert!(
        items
            .iter()
            .any(|it| it["id"] == b_id && it["profileBytes"] == b_bytes)
    );

    let by_name = call_tool(svc, "list_trash", &json!({ "q": "alphashop" })).await;
    assert_eq!(sc(&by_name)["count"], json!(1));
    assert_eq!(sc(&by_name)["items"][0]["id"], json!(a_id));

    let by_remark = call_tool(svc, "list_trash", &json!({ "q": "备用" })).await;
    assert_eq!(sc(&by_remark)["count"], json!(1));
    assert_eq!(sc(&by_remark)["items"][0]["id"], json!(b_id));

    // 3. restore_windows 解压还原 profile 文件并删除压缩包；正常窗口与不存在 id 进入 failed。
    let restore = call_tool(
        svc,
        "restore_windows",
        &json!({ "windowIds": [a_id.clone(), keep_id.clone(), "win_not_in_trash"] }),
    )
    .await;
    let res_sc = sc(&restore);
    assert_eq!(res_sc["count"], json!(1));
    assert_eq!(res_sc["restoredIds"], json!([a_id.clone()]));
    assert_eq!(res_sc["items"][0]["id"], json!(a_id));
    let failed = res_sc["failed"].as_array().expect("failed array");
    assert_eq!(failed.len(), 2);
    assert!(failed.iter().any(|f| f["id"] == keep_id));
    assert!(failed.iter().any(|f| f["id"] == "win_not_in_trash"));

    assert!(!a_archive.exists(), "恢复成功后必须删除 trash/<id>.tar.gz");
    assert_eq!(
        std::fs::read(a_dir.join("Default").join("Cookies")).expect("read restored cookies"),
        a_payload
    );

    let lw_after = call_tool(svc, "list_windows", &json!({})).await;
    assert_eq!(sc(&lw_after)["count"], json!(2));
    let get_a_restored = call_tool(svc, "get_window", &json!({ "windowId": a_id })).await;
    assert_eq!(sc(&get_a_restored)["window"]["id"], json!(a_id));
    let trash_after = call_tool(svc, "list_trash", &json!({})).await;
    assert_eq!(sc(&trash_after)["count"], json!(1));

    // 兼容旧数据：无压缩包但有未压缩目录的回收站项也能恢复。
    let legacy_id = create_window(svc, "Legacy", "").await;
    let legacy_dir = write_profile(&fx.home, &legacy_id, b"legacy-data");
    fx.store
        .trash_window(&legacy_id, whorl_model::now_millis())
        .expect("trash legacy window");
    let legacy_restore = call_tool(
        svc,
        "restore_windows",
        &json!({ "windowIds": [legacy_id.clone()] }),
    )
    .await;
    assert_eq!(sc(&legacy_restore)["count"], json!(1));
    assert_eq!(sc(&legacy_restore)["failed"], json!([]));
    assert!(legacy_dir.join("Default").join("Cookies").is_file());
    assert!(!trash_archive_path(&fx.home, &legacy_id).exists());

    // 空 windowIds 参数拒绝。
    let empty_restore = call_tool(svc, "restore_windows", &json!({ "windowIds": [] })).await;
    assert_eq!(empty_restore["isError"], json!(true));

    // 4. 再次软删 a，purge_trash 指定 ids（混入正常窗口 keep_id 绝不误删，且不生成 archives/）。
    let redel = call_tool(svc, "delete_window", &json!({ "windowId": a_id })).await;
    let a_bytes_2 = trash_archive_bytes(&fx.home, &a_id);
    assert!(a_bytes_2 > 0);
    assert_eq!(sc(&redel)["profileBytes"], json!(a_bytes_2));
    assert!(!a_dir.exists());
    assert!(a_archive.is_file());

    for bad_args in [
        json!({}),
        json!({ "windowIds": [] }),
        json!({ "windowIds": [], "emptyAll": false }),
    ] {
        let bad = call_tool(svc, "purge_trash", &bad_args).await;
        assert_eq!(bad["isError"], json!(true), "must reject {bad_args}: {bad}");
    }

    let purge = call_tool(
        svc,
        "purge_trash",
        &json!({ "windowIds": [a_id.clone(), keep_id.clone()] }),
    )
    .await;
    let purge_sc = sc(&purge);
    assert_eq!(purge_sc["count"], json!(1));
    assert_eq!(purge_sc["purgedIds"], json!([a_id.clone()]));
    assert_eq!(purge_sc["freedBytes"], json!(a_bytes_2));
    assert_eq!(
        purge_sc["failed"],
        json!([{ "id": keep_id, "error": "窗口不在回收站，拒绝彻底删除" }])
    );
    assert!(!a_dir.exists(), "purge 后 profile 目录必须删除");
    assert!(!a_archive.exists(), "purge 后 trash/<id>.tar.gz 必须删除");
    assert_no_archives(&fx.home);
    assert!(fx.store.get_window_any(&a_id).is_none());
    assert!(fx.store.get_window(&keep_id).is_some());
    assert!(keep_dir.is_dir(), "正常窗口记录与目录均不得受影响");

    // 5. purge_trash emptyAll=true：清空回收站、删除压缩包并释放空间，不生成 archives/。
    let empty = call_tool(svc, "purge_trash", &json!({ "emptyAll": true })).await;
    let empty_sc = sc(&empty);
    assert_eq!(empty_sc["count"], json!(1));
    assert_eq!(empty_sc["purgedIds"], json!([b_id.clone()]));
    assert_eq!(empty_sc["freedBytes"], json!(b_bytes));
    assert_eq!(empty_sc["failed"], json!([]));
    assert!(!b_dir.exists());
    assert!(
        !b_archive.exists(),
        "emptyAll 后 trash/<id>.tar.gz 必须删除"
    );
    assert_no_archives(&fx.home);
    assert!(fx.store.list_trashed_windows().is_empty());
    assert_eq!(fx.store.list_windows().len(), 2);
    assert!(fx.store.get_window(&keep_id).is_some());
}

#[tokio::test]
async fn delete_window_permanent_and_remove_profile_bypass_trash() {
    let fx = fixture();
    let svc = &fx.service;

    let p_id = create_window(svc, "PermWindow", "").await;
    let p_payload = b"permanent-bytes";
    let p_dir = write_profile(&fx.home, &p_id, p_payload);
    let p_del = call_tool(
        svc,
        "delete_window",
        &json!({ "windowId": p_id, "permanent": true }),
    )
    .await;
    let p_sc = sc(&p_del);
    assert_eq!(p_sc["deleted"], json!(true));
    assert_eq!(p_sc["trashed"], json!(false));
    assert_eq!(p_sc["profileRemoved"], json!(true));
    assert_eq!(
        p_sc["freedBytes"],
        json!(i64::try_from(p_payload.len()).unwrap())
    );
    assert!(p_sc.get("deletedAt").is_none());
    assert!(!p_dir.exists(), "permanent=true 必须清理 profile 目录");
    assert!(!trash_archive_path(&fx.home, &p_id).exists());
    assert_no_archives(&fx.home);
    assert!(fx.store.get_window_any(&p_id).is_none());
    let trash_now = call_tool(svc, "list_trash", &json!({})).await;
    assert_eq!(sc(&trash_now)["count"], json!(0));

    let r_id = create_window(svc, "RemoveProfileWindow", "").await;
    let r_payload = b"remove-profile-bytes";
    let r_dir = write_profile(&fx.home, &r_id, r_payload);
    let r_del = call_tool(
        svc,
        "delete_window",
        &json!({ "windowId": r_id, "removeProfile": true }),
    )
    .await;
    let r_sc = sc(&r_del);
    assert_eq!(r_sc["deleted"], json!(true));
    assert_eq!(r_sc["trashed"], json!(false));
    assert_eq!(r_sc["profileRemoved"], json!(true));
    assert_eq!(
        r_sc["freedBytes"],
        json!(i64::try_from(r_payload.len()).unwrap())
    );
    assert!(!r_dir.exists(), "removeProfile=true 同样彻底删除并清理目录");
    assert!(!trash_archive_path(&fx.home, &r_id).exists());
    assert_no_archives(&fx.home);
    assert!(fx.store.get_window_any(&r_id).is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn mcp_delete_restore_purge_offload_off_current_thread_worker() {
    use std::sync::atomic::{AtomicBool, Ordering};

    async fn assert_offloaded(svc: Arc<McpService>, op_name: &'static str, args: Value) -> Value {
        let heavy_done = Arc::new(AtomicBool::new(false));
        let heavy_done_flag = Arc::clone(&heavy_done);
        let svc_heavy = Arc::clone(&svc);
        let heavy = tokio::spawn(async move {
            let res = call_tool(&svc_heavy, op_name, &args).await;
            heavy_done_flag.store(true, Ordering::SeqCst);
            res
        });

        let svc_probe = Arc::clone(&svc);
        let probe_done = Arc::clone(&heavy_done);
        let probe = tokio::spawn(async move {
            let ran_while_in_flight = !probe_done.load(Ordering::SeqCst);
            let light = call_tool(&svc_probe, "list_windows", &json!({})).await;
            assert_eq!(
                light["isError"],
                json!(false),
                "lightweight call failed: {light}"
            );
            ran_while_in_flight
        });

        let (heavy_res, probe_res) = tokio::join!(heavy, probe);
        assert!(
            probe_res.expect("probe task"),
            "{op_name} 在单线程 Tokio 运行时上应让出 worker 线程，不能同步阻塞"
        );
        heavy_res.expect("heavy task")
    }

    let fx = fixture();
    let svc = Arc::clone(&fx.service);
    let id = create_window(&svc, "OffloadWindow", "").await;
    // 写一批不可压缩的伪随机数据，确保 tar.gz 打包/解包/删除在阻塞池中可被观测到。
    let payload: Vec<u8> = (0..256 * 1024u32)
        .map(|i| ((i.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)) >> 16) as u8)
        .collect();
    write_profile(&fx.home, &id, &payload);

    let del_res =
        assert_offloaded(Arc::clone(&svc), "delete_window", json!({ "windowId": id })).await;
    assert_eq!(sc(&del_res)["trashed"], json!(true));

    let restore_res = assert_offloaded(
        Arc::clone(&svc),
        "restore_windows",
        json!({ "windowIds": [id] }),
    )
    .await;
    assert_eq!(sc(&restore_res)["count"], json!(1));

    let del_again =
        assert_offloaded(Arc::clone(&svc), "delete_window", json!({ "windowId": id })).await;
    assert_eq!(sc(&del_again)["trashed"], json!(true));

    let purge_res = assert_offloaded(
        Arc::clone(&svc),
        "purge_trash",
        json!({ "windowIds": [id] }),
    )
    .await;
    assert_eq!(sc(&purge_res)["count"], json!(1));

    let perm_id = create_window(&svc, "PermanentOffloadWindow", "").await;
    write_profile(&fx.home, &perm_id, &payload);
    let perm_res = assert_offloaded(
        Arc::clone(&svc),
        "delete_window",
        json!({ "windowId": perm_id, "permanent": true }),
    )
    .await;
    assert_eq!(sc(&perm_res)["trashed"], json!(false));
    assert_eq!(sc(&perm_res)["deleted"], json!(true));
}

#[tokio::test]
async fn batch_restore_and_purge_trash_commit_once() {
    let fx = fixture();
    let svc = fx.service.as_ref();

    let cr = call_tool(
        svc,
        "create_window",
        &json!({ "name": "McpTrashBatch", "count": 4 }),
    )
    .await;
    let ids: Vec<String> = sc(&cr)["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["window"]["id"].as_str().unwrap().to_string())
        .collect();

    for id in &ids {
        write_profile(&fx.home, id, b"mcp-cookie-payload");
        let del = call_tool(svc, "delete_window", &json!({ "windowId": id })).await;
        assert_eq!(sc(&del)["trashed"], json!(true));
    }

    // 1. 批量 restore_windows 只落盘 1 次，不存在的 id 隔离在 failed。
    let before_restore = fx.store.persist_count();
    let restore = call_tool(
        svc,
        "restore_windows",
        &json!({ "windowIds": [&ids[0], &ids[1], &ids[2], "win_missing"] }),
    )
    .await;
    let restore_sc = sc(&restore);
    assert_eq!(
        fx.store.persist_count(),
        before_restore + 1,
        "MCP restore_windows 批量恢复应只落盘 1 次"
    );
    assert_eq!(restore_sc["count"], json!(3));
    assert_eq!(restore_sc["failed"].as_array().unwrap().len(), 1);

    // 重新软删除前 2 个窗口（加上原本还在回收站的 ids[3] 共 3 个），验证 purge_trash 只落盘 1 次。
    for id in &ids[..2] {
        let del = call_tool(svc, "delete_window", &json!({ "windowId": id })).await;
        assert_eq!(sc(&del)["trashed"], json!(true));
    }
    let before_purge = fx.store.persist_count();
    let purge = call_tool(
        svc,
        "purge_trash",
        &json!({ "windowIds": [&ids[0], &ids[1], &ids[3], &ids[2], "win_missing"] }),
    )
    .await;
    let purge_sc = sc(&purge);
    assert_eq!(
        fx.store.persist_count(),
        before_purge + 1,
        "MCP purge_trash 批量清理应只落盘 1 次"
    );
    assert_eq!(purge_sc["count"], json!(3));
    assert_eq!(purge_sc["failed"].as_array().unwrap().len(), 2);
    assert!(fx.store.get_window(&ids[2]).is_some());
}

#[tokio::test(flavor = "current_thread")]
async fn permanent_delete_finishes_store_update_after_caller_cancels() {
    let fx = fixture();
    let id = create_window(&fx.service, "CancelPermanent", "").await;
    let dir = write_profile(&fx.home, &id, b"cookie");
    let args = json!({"windowId": id, "permanent": true});
    {
        // 首次轮询提交后台清理；文件删除之后不再轮询调用方，模拟客户端断开。
        let mut request = Box::pin(call_tool(&fx.service, "delete_window", &args));
        std::future::poll_fn(|cx| {
            assert!(request.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while dir.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("后台应已完成目录清理");
    }
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while fx.store.get_window_any(&id).is_some() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("取消调用后不应遗留文件已删除的窗口记录");
}
