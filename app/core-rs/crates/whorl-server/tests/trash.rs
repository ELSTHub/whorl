//! 窗口回收站 HTTP 级测试：压缩软删除、彻底删除、列表过滤、解压恢复、彻底清理、清空与代理引用保护。

mod common;

use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use common::{TestServer, call, new_test_server, send, send_raw};
use serde_json::{Value, json};
use whorl_server::archive::sanitize_profile_name;

fn profile_dir(s: &TestServer, id: &str) -> PathBuf {
    s.dir
        .path()
        .join("profiles")
        .join(sanitize_profile_name(id))
}

fn trash_archive(s: &TestServer, id: &str) -> PathBuf {
    s.dir
        .path()
        .join("trash")
        .join(format!("{}.tar.gz", sanitize_profile_name(id)))
}

fn archive_len(s: &TestServer, id: &str) -> i64 {
    let p = trash_archive(s, id);
    assert!(p.is_file(), "回收站压缩包应存在: {}", p.display());
    i64::try_from(std::fs::metadata(p).unwrap().len()).unwrap()
}

fn assert_no_archives_dir(s: &TestServer) {
    assert!(
        !s.dir.path().join("archives").exists(),
        "绝不在 archives/ 生成文件"
    );
}

fn write_profile_file(s: &TestServer, id: &str, name: &str, len: usize) -> PathBuf {
    let p = profile_dir(s, id).join(name);
    std::fs::create_dir_all(p.parent().unwrap()).expect("create profile parent dir");
    std::fs::write(&p, vec![b'x'; len]).expect("write profile file");
    p
}

async fn create_window(s: &TestServer, name: &str, remark: &str, proxy_id: &str) -> String {
    let mut body = json!({ "name": name, "remark": remark });
    if !proxy_id.is_empty() {
        body["proxyId"] = json!(proxy_id);
    }
    let r = call(s, "POST", "/windows", Some(body)).await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    r.json["id"].as_str().expect("window id").to_string()
}

async fn soft_delete(s: &TestServer, id: &str) -> Value {
    let r = call(s, "DELETE", &format!("/windows/{id}"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["deleted"], json!(id));
    assert_eq!(r.json["trashed"], json!(true));
    assert_eq!(r.json["profileRemoved"], json!(true));
    assert_eq!(r.json["archived"], json!(""));
    assert!(r.json["deletedAt"].as_i64().unwrap_or(0) > 0);
    assert!(!profile_dir(s, id).exists(), "软删后原未压缩目录应被删除");
    let bytes = archive_len(s, id);
    assert_eq!(r.json["profileBytes"], json!(bytes));
    assert_no_archives_dir(s);
    r.json
}

async fn trash_ids(s: &TestServer, q: &str) -> Vec<String> {
    let r = call(s, "GET", &format!("/windows/trash{q}"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    r.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|w| w["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn soft_delete_preserves_existing_archive_and_active_profile() {
    let s = new_test_server();
    let id = create_window(&s, "旧归档", "", "").await;
    let cookies = write_profile_file(&s, &id, "Cookies", 128);
    let archive = trash_archive(&s, &id);
    std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
    std::fs::write(&archive, b"previous").unwrap();
    let r = call(&s, "DELETE", &format!("/windows/{id}"), None).await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(std::fs::read(archive).unwrap(), b"previous");
    assert_eq!(std::fs::read(cookies).unwrap(), vec![b'x'; 128]);
    assert!(s.app.store.get_window(&id).is_some());
}

#[tokio::test]
async fn soft_delete_compresses_profile_to_trash_archive() {
    let s = new_test_server();
    let id = create_window(&s, "主窗口A", "跨境电商", "").await;
    let normal_id = create_window(&s, "正常窗口B", "", "").await;
    write_profile_file(&s, &id, "Cookies", 128);
    write_profile_file(&s, &id, "Default/Cookies", 256);
    write_profile_file(&s, &id, "Default/Cache/junk.bin", 4096);

    let body = soft_delete(&s, &id).await;
    let arch_bytes = archive_len(&s, &id);
    assert!(arch_bytes > 0);
    assert_eq!(body["profileBytes"], json!(arch_bytes));

    // 记录仍在 store，但标记为回收站；常规查询与单查都不可见
    let any = s.app.store.get_window_any(&id).expect("record kept");
    assert!(any.deleted_at > 0);
    assert!(s.app.store.get_window(&id).is_none());
    assert_eq!(s.app.store.list_trashed_windows().len(), 1);
    assert_eq!(s.app.store.list_windows().len(), 1);

    // 未压缩目录已删除，只留下 trash/<id>.tar.gz；archives/ 绝不生成
    assert!(!profile_dir(&s, &id).exists());
    assert!(trash_archive(&s, &id).is_file());
    assert_no_archives_dir(&s);

    assert_eq!(
        call(&s, "GET", &format!("/windows/{id}"), None)
            .await
            .code(),
        404
    );
    let list = call(&s, "GET", "/windows", None).await;
    assert_eq!(list.json["total"], json!(1));
    assert_eq!(list.json["totalAll"], json!(1));
    assert_eq!(list.json["items"][0]["id"], json!(normal_id));
    assert!(list.json["items"][0].get("deletedAt").is_none());

    // 再次删除已在回收站的窗口 → 404，且已有压缩包不被破坏
    assert_eq!(
        call(&s, "DELETE", &format!("/windows/{id}"), None)
            .await
            .code(),
        404
    );
    assert_eq!(archive_len(&s, &id), arch_bytes);
    // 彻底删除不存在的 id → 404
    assert_eq!(
        call(&s, "DELETE", "/windows/win_missing?permanent=true", None)
            .await
            .code(),
        404
    );
}

#[tokio::test]
async fn soft_delete_skips_default_cache_and_restores_real_data() {
    let s = new_test_server();
    let id = create_window(&s, "缓存过滤", "", "").await;
    write_profile_file(&s, &id, "Default/Cookies", 64);
    let ls = profile_dir(&s, &id).join("Default/Local Storage/leveldb/000003.log");
    std::fs::create_dir_all(ls.parent().unwrap()).unwrap();
    std::fs::write(&ls, b"leveldb-payload").unwrap();
    write_profile_file(&s, &id, "Default/Cache/junk.bin", 32 * 1024);
    write_profile_file(&s, &id, "Default/Code Cache/js/xx", 8 * 1024);

    soft_delete(&s, &id).await;

    let r = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({ "ids": [id] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["count"], json!(1));
    assert_eq!(r.json["restoredIds"], json!([id]));
    assert_eq!(r.json["failed"], json!([]));

    assert_eq!(
        std::fs::read(ls).unwrap(),
        b"leveldb-payload",
        "非缓存数据完整还原"
    );
    assert!(profile_dir(&s, &id).join("Default/Cookies").is_file());
    assert!(
        !profile_dir(&s, &id).join("Default/Cache").exists(),
        "Default/Cache 不进回收站压缩包"
    );
    assert!(
        !profile_dir(&s, &id).join("Default/Code Cache").exists(),
        "Default/Code Cache 不进回收站压缩包"
    );
    assert!(
        !trash_archive(&s, &id).exists(),
        "还原成功后应删除 trash/<id>.tar.gz"
    );
    assert_no_archives_dir(&s);
}

#[tokio::test]
async fn restore_failure_keeps_trash_record_and_archive() {
    let s = new_test_server();
    let id = create_window(&s, "坏包", "", "").await;
    write_profile_file(&s, &id, "Cookies", 32);
    soft_delete(&s, &id).await;

    // 覆盖成损坏的 gzip 字节，强制解压失败
    std::fs::write(trash_archive(&s, &id), b"not a gzip archive").unwrap();
    let r = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({ "ids": [id] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["count"], json!(0));
    assert_eq!(r.json["restoredIds"], json!([]));
    assert_eq!(r.json["restored"], json!([]));
    let failed = r.json["failed"].as_array().expect("failed array");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["id"], json!(id));
    assert!(!failed[0]["error"].as_str().unwrap_or("").is_empty());

    // 回收站记录与 trash/<id>.tar.gz 原封不动，profiles/<id> 不留残骸
    assert!(s.app.store.get_window_any(&id).unwrap().deleted_at > 0);
    assert!(s.app.store.get_window(&id).is_none());
    assert!(trash_archive(&s, &id).is_file());
    assert!(!profile_dir(&s, &id).exists());
    assert_no_archives_dir(&s);
}

#[tokio::test]
async fn legacy_uncompressed_trash_entry_still_lists_and_restores() {
    let s = new_test_server();
    let id = create_window(&s, "旧回收站", "", "").await;
    write_profile_file(&s, &id, "legacy.bin", 300);
    // 模拟旧版本软删除：只打 deleted_at，profiles/<id> 未压缩，没有 trash/<id>.tar.gz
    s.app.store.trash_window(&id, 1_700_000_000_000).unwrap();
    assert!(!trash_archive(&s, &id).exists());

    let list = call(&s, "GET", "/windows/trash", None).await;
    assert_eq!(list.json["total"], json!(1));
    assert_eq!(list.json["items"][0]["profileBytes"], json!(300));
    assert_eq!(list.json["totalBytes"], json!(300));

    let r = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({ "ids": [id] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["count"], json!(1));
    assert_eq!(r.json["failed"], json!([]));
    assert!(s.app.store.get_window(&id).is_some());
    assert_eq!(
        std::fs::metadata(profile_dir(&s, &id).join("legacy.bin"))
            .unwrap()
            .len(),
        300
    );
    assert!(!trash_archive(&s, &id).exists());
    assert_no_archives_dir(&s);
}

#[tokio::test]
async fn list_windows_and_reorder_and_export_skip_trashed() {
    let s = new_test_server();
    let a = create_window(&s, "A", "", "").await;
    let b = create_window(&s, "B", "", "").await;
    let c = create_window(&s, "C", "", "").await;
    let seq_b = s.app.store.get_window(&b).unwrap().seq;
    soft_delete(&s, &b).await;

    // 重排只影响正常窗口；回收站窗口保留原 seq
    let r = call(
        &s,
        "PUT",
        &format!("/windows/{c}"),
        Some(json!({ "orderedIds": [c, b, a] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["total"], json!(2));
    assert_eq!(s.app.store.get_window_any(&b).unwrap().seq, seq_b);

    let list = call(&s, "GET", "/windows", None).await;
    assert_eq!(list.json["total"], json!(2));
    assert_eq!(list.json["totalAll"], json!(2));
    let ids: Vec<&str> = list.json["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![c.as_str(), a.as_str()]);

    // GET /export 不导出回收站窗口
    let exp = call(&s, "GET", "/export", None).await;
    assert_eq!(exp.code(), 200);
    assert_eq!(exp.json["windows"], json!(2));
    assert_eq!(exp.json["data"]["windows"].as_array().unwrap().len(), 2);
    assert!(
        exp.json["data"]["windows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["id"] != json!(b))
    );

    // 更新回收站窗口返回 404（不污染正常列表）
    assert_eq!(
        call(
            &s,
            "PUT",
            &format!("/windows/{b}"),
            Some(json!({"name": "X"}))
        )
        .await
        .code(),
        404
    );
}

#[tokio::test]
async fn permanent_delete_removes_everything_without_archives() {
    let s = new_test_server();
    for query in ["?permanent=true", "?permanent=1"] {
        let id = create_window(&s, "永久删除", "", "").await;
        write_profile_file(&s, &id, "state.bin", 64);
        let r = call(&s, "DELETE", &format!("/windows/{id}{query}"), None).await;
        assert_eq!(r.code(), 200, "{}", r.raw);
        assert_eq!(r.json["deleted"], json!(id));
        assert_eq!(r.json["trashed"], json!(false));
        assert_eq!(r.json["profileRemoved"], json!(true));
        assert_eq!(r.json["profileBytes"], json!(64));
        assert_eq!(r.json["archived"], json!(""));
        assert!(s.app.store.get_window_any(&id).is_none());
        assert!(!profile_dir(&s, &id).exists());
        assert!(!trash_archive(&s, &id).exists());
        assert_no_archives_dir(&s);
        assert_eq!(
            call(&s, "GET", &format!("/windows/{id}"), None)
                .await
                .code(),
            404
        );
        assert!(trash_ids(&s, "").await.is_empty());
    }

    // 已在回收站（只有 trash/<id>.tar.gz）的窗口执行 ?permanent=true：连压缩包一并清除
    let tid = create_window(&s, "回收站永久删除", "", "").await;
    write_profile_file(&s, &tid, "state.bin", 128);
    soft_delete(&s, &tid).await;
    let compressed = archive_len(&s, &tid);
    let r = call(
        &s,
        "DELETE",
        &format!("/windows/{tid}?permanent=true"),
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["trashed"], json!(false));
    assert_eq!(r.json["archived"], json!(""));
    assert_eq!(r.json["profileRemoved"], json!(true));
    assert_eq!(r.json["profileBytes"], json!(compressed));
    assert!(s.app.store.get_window_any(&tid).is_none());
    assert!(!profile_dir(&s, &tid).exists());
    assert!(!trash_archive(&s, &tid).exists());
    assert_no_archives_dir(&s);
}

#[tokio::test]
async fn trash_list_filters_by_query_and_sums_total_bytes() {
    let s = new_test_server();
    let px = call(
        &s,
        "POST",
        "/proxies",
        Some(
            json!({"name": "HK", "protocol": "http", "host": "hk-proxy.example.com", "port": 8080}),
        ),
    )
    .await;
    assert_eq!(px.code(), 201, "{}", px.raw);
    let proxy_id = px.json["id"].as_str().unwrap().to_string();

    let w1 = create_window(&s, "AlphaShop", "北美店铺", &proxy_id).await;
    let w2 = create_window(&s, "BetaMail", "欧洲邮箱", "").await;
    let keep = create_window(&s, "AlphaLive", "正常窗口", "").await;
    write_profile_file(&s, &w1, "a.bin", 100);
    write_profile_file(&s, &w2, "b.bin", 250);

    soft_delete(&s, &w1).await;
    soft_delete(&s, &w2).await;
    let b1 = archive_len(&s, &w1);
    let b2 = archive_len(&s, &w2);

    let r = call(&s, "GET", "/windows/trash", None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["total"], json!(2));
    assert_eq!(r.json["totalBytes"], json!(b1 + b2));
    let items = r.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    // 按 deleted_at 降序，同值按 seq 降序：后删的 w2 在前
    assert_eq!(items[0]["id"], json!(w2));
    assert_eq!(items[0]["profileBytes"], json!(b2));
    assert_eq!(items[1]["id"], json!(w1));
    assert_eq!(items[1]["profileBytes"], json!(b1));
    assert_eq!(items[1]["proxy"]["host"], json!("hk-proxy.example.com"));
    assert!(items[1]["deletedAt"].as_i64().unwrap() > 0);
    assert!(items[1]["proxy"].is_object());

    // ?q= 匹配 name / remark / 代理 host（大小写不敏感），且 totalBytes 只统计过滤后的项
    for (q, expected_id, expected_bytes) in [
        ("q=alphashop", &w1, b1),
        ("q=%E5%8C%97%E7%BE%8E", &w1, b1), // 北美
        ("q=HK-PROXY.EXAMPLE", &w1, b1),
        ("q=beta", &w2, b2),
        ("q=%E6%AC%A7%E6%B4%B2", &w2, b2), // 欧洲
    ] {
        let r = call(&s, "GET", &format!("/windows/trash?{q}"), None).await;
        assert_eq!(r.json["total"], json!(1), "q={q}: {}", r.raw);
        assert_eq!(r.json["totalBytes"], json!(expected_bytes), "q={q}");
        assert_eq!(
            r.json["items"][0]["profileBytes"],
            json!(expected_bytes),
            "q={q}"
        );
        assert_eq!(r.json["items"][0]["id"], json!(expected_id), "q={q}");
    }
    let miss = call(&s, "GET", "/windows/trash?q=not-exist", None).await;
    assert_eq!(miss.json["total"], json!(0));
    assert_eq!(miss.json["totalBytes"], json!(0));

    // 正常窗口即使命中 q 也不出现在回收站
    assert_eq!(trash_ids(&s, "?q=alpha").await, vec![w1.clone()]);
    assert_ne!(keep, w1);
}

#[tokio::test]
async fn restore_trash_restores_matching_items_and_validates_body() {
    let s = new_test_server();
    let w1 = create_window(&s, "R1", "r1备注", "").await;
    let w2 = create_window(&s, "R2", "", "").await;
    write_profile_file(&s, &w1, "cookie", 77);
    write_profile_file(&s, &w2, "Default/Preferences", 55);
    soft_delete(&s, &w1).await;
    soft_delete(&s, &w2).await;

    // 空 body / 非法 JSON / 非字符串数组 → 400
    for raw in [
        &b""[..],
        b"{not json",
        b"{}",
        b"{\"ids\": \"w1\"}",
        b"{\"ids\": [123]}",
    ] {
        let r = send_raw(
            &s.router,
            Method::POST,
            "/windows/trash/restore",
            Some(&s.key),
            &[],
            Some(("application/json", Body::from(raw.to_vec()))),
        )
        .await;
        assert_eq!(r.code(), 400, "body={:?}", String::from_utf8_lossy(raw));
    }

    let r = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({ "ids": [w1, "win_not_in_trash", w2, w1] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["count"], json!(2));
    assert_eq!(r.json["restoredIds"].as_array().unwrap().len(), 2);
    assert_eq!(r.json["failed"], json!([]));
    let restored = r.json["restored"].as_array().unwrap();
    assert_eq!(restored.len(), 2);
    for w in restored {
        assert_eq!(w.get("deletedAt"), None);
        assert!(w["proxy"].is_null() || w["proxy"].is_object());
    }

    assert_eq!(trash_ids(&s, "").await.len(), 0);
    assert_eq!(
        call(&s, "GET", &format!("/windows/{w1}"), None).await.json["name"],
        json!("R1")
    );
    assert_eq!(
        call(&s, "GET", "/windows", None).await.json["total"],
        json!(2)
    );
    // Profile 从压缩包解压还原且压缩包已删除
    assert_eq!(
        std::fs::metadata(profile_dir(&s, &w1).join("cookie"))
            .unwrap()
            .len(),
        77
    );
    assert_eq!(
        std::fs::metadata(profile_dir(&s, &w2).join("Default/Preferences"))
            .unwrap()
            .len(),
        55
    );
    assert!(!trash_archive(&s, &w1).exists());
    assert!(!trash_archive(&s, &w2).exists());
    assert_no_archives_dir(&s);

    // 空数组是合法幂等请求
    let r = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({"ids": []})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["count"], json!(0));
}

#[tokio::test]
async fn purge_trash_deletes_only_trashed_items_and_never_normal_windows() {
    let s = new_test_server();
    let trashed_id = create_window(&s, "待清理", "", "").await;
    let normal_id = create_window(&s, "绝不能删", "", "").await;
    write_profile_file(&s, &trashed_id, "data.bin", 512);
    write_profile_file(&s, &normal_id, "keep.bin", 999);
    soft_delete(&s, &trashed_id).await;
    let arch_bytes = archive_len(&s, &trashed_id);

    for raw in [&b""[..], b"bad", b"{\"ids\":null}", b"{\"ids\":[false]}"] {
        let r = send_raw(
            &s.router,
            Method::POST,
            "/windows/trash/purge",
            Some(&s.key),
            &[],
            Some(("application/json", Body::from(raw.to_vec()))),
        )
        .await;
        assert_eq!(r.code(), 400);
    }

    let r = call(
        &s,
        "POST",
        "/windows/trash/purge",
        Some(json!({ "ids": [trashed_id, normal_id, "win_ghost_0001"] })),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["purgedIds"], json!([trashed_id]));
    assert_eq!(r.json["count"], json!(1));
    assert_eq!(r.json["freedBytes"], json!(arch_bytes));
    assert_eq!(r.json["failed"].as_array().unwrap().len(), 2);
    let failed_ids: Vec<&str> = r.json["failed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert!(failed_ids.contains(&normal_id.as_str()));
    assert!(failed_ids.contains(&"win_ghost_0001"));
    for f in r.json["failed"].as_array().unwrap() {
        assert!(!f["error"].as_str().unwrap_or("").is_empty());
    }

    // 回收站项已物理移除记录、压缩包与目录（不做归档）
    assert!(s.app.store.get_window_any(&trashed_id).is_none());
    assert!(!profile_dir(&s, &trashed_id).exists());
    assert!(!trash_archive(&s, &trashed_id).exists());
    assert_no_archives_dir(&s);

    // 正常窗口记录与目录毫发无损
    assert!(s.app.store.get_window(&normal_id).is_some());
    assert_eq!(
        std::fs::metadata(profile_dir(&s, &normal_id).join("keep.bin"))
            .unwrap()
            .len(),
        999
    );
    assert_eq!(
        call(&s, "GET", &format!("/windows/{normal_id}"), None)
            .await
            .code(),
        200
    );

    // 若回收站项同时残留未压缩 profiles/<id>，purge 也一并清除
    write_profile_file(&s, &normal_id, "extra.bin", 10); // 已存在的 normal_id 不动
    let legacy = create_window(&s, "混合残留", "", "").await;
    write_profile_file(&s, &legacy, "p.bin", 40);
    soft_delete(&s, &legacy).await;
    let mixed_arch = archive_len(&s, &legacy);
    write_profile_file(&s, &legacy, "leftover.bin", 60);
    let r = call(
        &s,
        "POST",
        "/windows/trash/purge",
        Some(json!({ "ids": [legacy] })),
    )
    .await;
    assert_eq!(r.json["purgedIds"], json!([legacy]));
    assert_eq!(r.json["freedBytes"], json!(mixed_arch + 60));
    assert!(!trash_archive(&s, &legacy).exists());
    assert!(!profile_dir(&s, &legacy).exists());
    assert_no_archives_dir(&s);
}

#[tokio::test]
async fn empty_trash_clears_all_trashed_and_keeps_normal() {
    let s = new_test_server();
    let t1 = create_window(&s, "T1", "", "").await;
    let t2 = create_window(&s, "T2", "", "").await;
    let keep = create_window(&s, "Keep", "", "").await;
    write_profile_file(&s, &t1, "1.bin", 300);
    write_profile_file(&s, &t2, "2.bin", 200);
    write_profile_file(&s, &keep, "k.bin", 50);
    soft_delete(&s, &t1).await;
    soft_delete(&s, &t2).await;
    let expected_freed = archive_len(&s, &t1) + archive_len(&s, &t2);

    let r = call(&s, "POST", "/windows/trash/empty", None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["count"], json!(2));
    assert_eq!(r.json["freedBytes"], json!(expected_freed));
    assert_eq!(r.json["failed"], json!([]));
    let purged: Vec<&str> = r.json["purgedIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(purged.contains(&t1.as_str()) && purged.contains(&t2.as_str()));

    assert!(s.app.store.list_trashed_windows().is_empty());
    assert!(!profile_dir(&s, &t1).exists());
    assert!(!profile_dir(&s, &t2).exists());
    assert!(!trash_archive(&s, &t1).exists());
    assert!(!trash_archive(&s, &t2).exists());
    assert_no_archives_dir(&s);
    assert_eq!(
        call(&s, "GET", &format!("/windows/{keep}"), None)
            .await
            .code(),
        200
    );
    assert!(profile_dir(&s, &keep).is_dir());

    // 已清空时再清空返回空结果
    let r = call(&s, "POST", "/windows/trash/empty", None).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["count"], json!(0));
    assert_eq!(r.json["freedBytes"], json!(0));
}

#[tokio::test]
async fn proxy_referenced_by_trashed_window_cannot_be_deleted_or_modified() {
    // 默认开启「禁止切换代理与指纹」，代理被任意窗口（含回收站）引用时删除与改端点都会被拦截
    let s = new_test_server();
    let px = call(
        &s,
        "POST",
        "/proxies",
        Some(json!({"name": "Dedicated", "protocol": "socks5", "host": "10.8.0.1", "port": 1080})),
    )
    .await;
    assert_eq!(px.code(), 201, "{}", px.raw);
    let pid = px.json["id"].as_str().unwrap().to_string();
    let wid = create_window(&s, "绑定代理", "", &pid).await;
    soft_delete(&s, &wid).await;

    // 回收站窗口仍引用该代理 → DELETE 409
    let del = send(
        &s.router,
        Method::DELETE,
        &format!("/proxies/{pid}"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(del.code(), StatusCode::CONFLICT.as_u16(), "{}", del.raw);
    assert_eq!(del.err_code(), "proxy_fingerprint_locked");
    assert!(s.app.store.get_proxy(&pid).is_some());

    // 回收站窗口仍引用该代理 → 改 host/port 也 409
    let upd = call(
        &s,
        "PUT",
        &format!("/proxies/{pid}"),
        Some(json!({"protocol": "socks5", "host": "10.9.0.2", "port": 1080})),
    )
    .await;
    assert_eq!(upd.code(), 409, "{}", upd.raw);

    // 恢复后引用仍保留；再从回收站 purge 掉回收站引用后才允许删除代理
    let r = call(
        &s,
        "POST",
        "/windows/trash/restore",
        Some(json!({"ids": [wid]})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["count"], json!(1), "{}", r.raw);
    assert_eq!(
        call(&s, "GET", &format!("/windows/{wid}"), None).await.json["proxy"]["id"],
        json!(pid)
    );

    soft_delete(&s, &wid).await;
    let r = call(
        &s,
        "POST",
        "/windows/trash/purge",
        Some(json!({"ids": [wid]})),
    )
    .await;
    assert_eq!(r.json["count"], json!(1));
    assert_no_archives_dir(&s);
    let del = send(
        &s.router,
        Method::DELETE,
        &format!("/proxies/{pid}"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(del.code(), 200, "{}", del.raw);
}
