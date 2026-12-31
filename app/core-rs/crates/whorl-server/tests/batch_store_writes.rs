//! 批量写入回归测试：验证 HTTP 批量建窗、批量导入代理、批量回收站恢复/清理均只落盘一次。

mod common;

use std::fmt::Write as _;

use common::{call, new_test_server};
use serde_json::json;
use whorl_server::archive::sanitize_profile_name;

#[tokio::test]
async fn http_bulk_window_create_and_with_proxy_commit_once() {
    let s = new_test_server();

    // 1. POST /windows (count=100) 只落盘一次。
    let before = s.app.store.persist_count();
    let r = call(
        &s,
        "POST",
        "/windows",
        Some(json!({ "namePrefix": "BulkWin", "count": 100 })),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    assert_eq!(
        s.app.store.persist_count(),
        before + 1,
        "POST /windows count=100 应只落盘 1 次"
    );
    let items = r.json["items"].as_array().expect("items array");
    assert_eq!(items.len(), 100);
    assert_eq!(s.app.store.list_windows().len(), 100);

    // 2. POST /windows/batch-create (count=10) 只落盘一次。
    let before_batch = s.app.store.persist_count();
    let r_batch = call(
        &s,
        "POST",
        "/windows/batch-create",
        Some(json!({ "name": "BatchWin", "count": 10 })),
    )
    .await;
    assert_eq!(r_batch.code(), 201, "{}", r_batch.raw);
    assert_eq!(
        s.app.store.persist_count(),
        before_batch + 1,
        "POST /windows/batch-create 应只落盘 1 次"
    );
    assert_eq!(r_batch.json["items"].as_array().unwrap().len(), 10);

    // 3. POST /windows/with-proxy 只落盘一次且同时写入窗口与代理。
    let before_px = s.app.store.persist_count();
    let r_px = call(
        &s,
        "POST",
        "/windows/with-proxy",
        Some(json!({
            "name": "PxWin",
            "newProxy": { "protocol": "http", "host": "127.0.0.1", "port": 18080 }
        })),
    )
    .await;
    assert_eq!(r_px.code(), 201, "{}", r_px.raw);
    assert_eq!(
        s.app.store.persist_count(),
        before_px + 1,
        "POST /windows/with-proxy 应只落盘 1 次"
    );
    assert_eq!(s.app.store.list_proxies().len(), 1);
    let expected_px_id = s.app.store.list_proxies()[0].id.clone();
    assert_eq!(r_px.json["proxyId"], json!(expected_px_id));
}

#[tokio::test]
async fn http_bulk_proxy_import_commits_once() {
    let s = new_test_server();

    let mut text = String::new();
    for i in 0..100 {
        let _ = writeln!(text, "http://10.0.1.{}:{}", (i % 250) + 1, 10000 + i);
    }
    text.push_str("not-a-valid-proxy-line\n");

    let before = s.app.store.persist_count();
    let r = call(
        &s,
        "POST",
        "/proxies/import",
        Some(json!({ "text": text, "defaultScheme": "http" })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(
        s.app.store.persist_count(),
        before + 1,
        "POST /proxies/import 100 条合法代理应只落盘 1 次"
    );
    assert_eq!(r.json["count"], json!(100));
    assert_eq!(r.json["imported"].as_array().unwrap().len(), 100);
    assert_eq!(r.json["failedN"], json!(1));
    assert_eq!(s.app.store.list_proxies().len(), 100);
}

#[tokio::test]
async fn http_bulk_trash_restore_and_purge_commit_once() {
    let s = new_test_server();

    let r_create = call(
        &s,
        "POST",
        "/windows",
        Some(json!({ "namePrefix": "TrashBatch", "count": 5 })),
    )
    .await;
    assert_eq!(r_create.code(), 201, "{}", r_create.raw);
    let ids: Vec<String> = r_create.json["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_str().unwrap().to_string())
        .collect();

    // 为每个窗口写入 profile 文件并软删除到回收站。
    for id in &ids {
        let p = s
            .dir
            .path()
            .join("profiles")
            .join(sanitize_profile_name(id))
            .join("Default")
            .join("Cookies");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"cookie-data").unwrap();
        let del = call(&s, "DELETE", &format!("/windows/{id}"), None).await;
        assert_eq!(del.code(), 200, "{}", del.raw);
    }

    // 1. 批量恢复 5 个窗口只落盘 1 次。
    let before_restore = s.app.store.persist_count();
    let r_restore = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({ "ids": ids })),
    )
    .await;
    assert_eq!(r_restore.code(), 200, "{}", r_restore.raw);
    assert_eq!(
        s.app.store.persist_count(),
        before_restore + 1,
        "POST /windows/trash/restore 批量恢复应只落盘 1 次"
    );
    assert_eq!(r_restore.json["count"], json!(5));
    assert_eq!(r_restore.json["failed"].as_array().unwrap().len(), 0);
    for id in &ids {
        assert!(
            s.dir
                .path()
                .join("profiles")
                .join(sanitize_profile_name(id))
                .join("Default")
                .join("Cookies")
                .is_file()
        );
        assert!(
            !s.dir
                .path()
                .join("trash")
                .join(format!("{}.tar.gz", sanitize_profile_name(id)))
                .exists()
        );
    }

    // 再次软删除前 3 个窗口，保留第 4 个作为正常窗口，验证批量 purge 只落盘 1 次且正常窗口进 failed。
    for id in &ids[..3] {
        let del = call(&s, "DELETE", &format!("/windows/{id}"), None).await;
        assert_eq!(del.code(), 200, "{}", del.raw);
    }
    let purge_req_ids = vec![
        ids[0].clone(),
        ids[1].clone(),
        ids[2].clone(),
        ids[3].clone(),
        "win_nonexistent".to_string(),
    ];
    let before_purge = s.app.store.persist_count();
    let r_purge = call(
        &s,
        "POST",
        "/windows/trash/purge",
        Some(json!({ "ids": purge_req_ids })),
    )
    .await;
    assert_eq!(r_purge.code(), 200, "{}", r_purge.raw);
    assert_eq!(
        s.app.store.persist_count(),
        before_purge + 1,
        "POST /windows/trash/purge 批量清理应只落盘 1 次"
    );
    assert_eq!(r_purge.json["count"], json!(3));
    assert_eq!(r_purge.json["failed"].as_array().unwrap().len(), 2);
    assert!(s.app.store.get_window(&ids[3]).is_some());

    // 软删除剩余 2 个窗口并测试 store 落盘失败时回滚解压目录。
    for id in &ids[3..] {
        let del = call(&s, "DELETE", &format!("/windows/{id}"), None).await;
        assert_eq!(del.code(), 200, "{}", del.raw);
    }
    // 阻断 main-store.json.tmp 创建以模拟 store 落盘失败。
    let tmp_blocker = s.dir.path().join(whorl_store::FILE_TMP);
    std::fs::create_dir(&tmp_blocker).unwrap();
    let r_fail = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({ "ids": &ids[3..] })),
    )
    .await;
    std::fs::remove_dir(&tmp_blocker).unwrap();
    assert_eq!(r_fail.code(), 200, "{}", r_fail.raw);
    assert_eq!(r_fail.json["count"], json!(0));
    assert_eq!(r_fail.json["failed"].as_array().unwrap().len(), 2);
    for id in &ids[3..] {
        assert!(
            !s.dir
                .path()
                .join("profiles")
                .join(sanitize_profile_name(id))
                .exists(),
            "store 提交失败时必须回滚刚解压的 profile 目录"
        );
        assert!(
            s.dir
                .path()
                .join("trash")
                .join(format!("{}.tar.gz", sanitize_profile_name(id)))
                .is_file(),
            "store 提交失败时必须保留回收站压缩包"
        );
    }

    // 最后测试 POST /windows/trash/empty 只落盘 1 次。
    let before_empty = s.app.store.persist_count();
    let r_empty = call(&s, "POST", "/windows/trash/empty", None).await;
    assert_eq!(r_empty.code(), 200, "{}", r_empty.raw);
    assert_eq!(
        s.app.store.persist_count(),
        before_empty + 1,
        "POST /windows/trash/empty 应只落盘 1 次"
    );
    assert_eq!(r_empty.json["count"], json!(2));
}
