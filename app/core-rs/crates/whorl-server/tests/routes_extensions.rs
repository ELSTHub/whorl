//! 扩展路由（Go `extensions.go`）HTTP 级测试：上传用 zip（裸 body 与 multipart），下载走本地 mock。

mod common;

use std::io::Write;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use axum::routing::get;
use common::{call, new_test_server, send_raw};
use serde_json::json;
use whorl_model::{Window, status};

/// 生成只含 manifest.json 的最小扩展 zip。
fn make_zip(name: &str, version: &str) -> Vec<u8> {
    let manifest = json!({
        "manifest_version": 3,
        "name": name,
        "version": version,
        "description": "fixture",
        "permissions": ["storage"],
        "host_permissions": ["https://example.com/*"],
        "content_scripts": [{"matches": ["https://a.example/*"]}, {"matches": ["https://b.example/*"]}]
    })
    .to_string();
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut cur);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(manifest.as_bytes()).unwrap();
        zw.finish().unwrap();
    }
    cur.into_inner()
}

fn multipart_body(boundary: &str, field: &str, filename: &str, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    out.extend_from_slice(data);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

async fn upload_raw(s: &common::TestServer, data: Vec<u8>) -> common::Resp {
    send_raw(
        &s.router,
        Method::POST,
        "/extensions/upload",
        Some(&s.key),
        &[],
        Some(("application/zip", Body::from(data))),
    )
    .await
}

async fn upload_multipart(
    s: &common::TestServer,
    field: &str,
    filename: &str,
    data: &[u8],
) -> common::Resp {
    let boundary = "----whorlfixture7MA4YWxkTrZu0gW";
    let body = multipart_body(boundary, field, filename, data);
    let ct = format!("multipart/form-data; boundary={boundary}");
    send_raw(
        &s.router,
        Method::POST,
        "/extensions/upload",
        Some(&s.key),
        &[],
        Some((ct.as_str(), Body::from(body))),
    )
    .await
}

#[tokio::test]
async fn extension_upload_get_list_update_delete() {
    let s = new_test_server();
    let zip = make_zip("Demo Ext", "1.2.3");

    // 非法包 → 400 invalid_extension，Display 文案带 `扩展包不合法:`。
    let bad = upload_raw(&s, b"not a zip at all".to_vec()).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "invalid_extension");
    assert!(
        bad.err_msg().starts_with("扩展包不合法"),
        "{}",
        bad.err_msg()
    );
    // 空 body → 400 bad_request。
    let bad = upload_raw(&s, Vec::new()).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");

    // multipart 字段名 file。
    let up = upload_multipart(&s, "file", "demo.zip", &zip).await;
    assert_eq!(up.code(), 200, "{}", up.raw);
    assert_eq!(up.json["ok"], true);
    assert_eq!(up.json["filename"], "demo.zip");
    assert_eq!(up.json["files"], 1);
    assert_eq!(up.json["sizeBytes"], zip.len());
    let ext = &up.json["extension"];
    let id = ext["id"].as_str().expect("id").to_string();
    assert_eq!(ext["name"], "Demo Ext");
    assert_eq!(ext["version"], "1.2.3");
    assert_eq!(ext["source"], "upload");
    assert_eq!(ext["enabled"], true);
    assert_eq!(ext["manifestVersion"], 3);
    assert_eq!(
        ext["size"],
        format!("{} B", ext["sizeBytes"].as_i64().unwrap())
    );
    assert!(ext["sizeBytes"].as_i64().unwrap() > 0);
    let dir = s.dir.path().join("extensions").join(&id);
    assert!(
        dir.join("manifest.json").is_file(),
        "解包目录 <home>/extensions/<id>/"
    );

    // 重复上传同包 → 同 id，保留 createdAt/enabled。
    let upd = call(
        &s,
        "PUT",
        &format!("/extensions/{id}"),
        Some(json!({"enabled": false, "name": "Renamed"})),
    )
    .await;
    assert_eq!(upd.code(), 200);
    assert_eq!(upd.json["enabled"], false);
    assert_eq!(upd.json["name"], "Renamed");
    let created_at = upd.json["createdAt"].as_i64().unwrap();
    let up2 = upload_multipart(&s, "file", "demo2.zip", &zip).await;
    assert_eq!(up2.code(), 200);
    assert_eq!(up2.json["extension"]["id"], id);
    assert_eq!(up2.json["extension"]["enabled"], false);
    assert_eq!(up2.json["extension"]["createdAt"], created_at);
    assert_eq!(up2.json["filename"], "demo2.zip");
    assert_eq!(call(&s, "GET", "/extensions", None).await.json["total"], 1);

    // 裸 body 上传另一版本。
    let zip2 = make_zip("Second", "2.0.0");
    let up3 = upload_raw(&s, zip2.clone()).await;
    assert_eq!(up3.code(), 200, "{}", up3.raw);
    assert_eq!(up3.json["filename"], "");
    assert_eq!(up3.json["sizeBytes"], zip2.len());
    assert_eq!(up3.json["extension"]["source"], "upload");
    let id2 = up3.json["extension"]["id"].as_str().unwrap().to_string();

    // 列表 + source 过滤。
    let list = call(&s, "GET", "/extensions", None).await;
    assert_eq!(list.json["total"], 2);
    assert_eq!(
        call(&s, "GET", "/extensions?source=webstore", None)
            .await
            .json["total"],
        0
    );
    assert_eq!(
        call(&s, "GET", "/extensions?source=upload", None)
            .await
            .json["total"],
        2
    );

    // 详情带 manifest 摘要。
    let got = call(&s, "GET", &format!("/extensions/{id}"), None).await;
    assert_eq!(got.code(), 200);
    assert_eq!(got.json["dirExists"], true);
    assert_eq!(got.json["manifest"]["name"], "Demo Ext");
    assert_eq!(got.json["manifest"]["manifest_version"], 3);
    assert_eq!(got.json["manifest"]["permissions"], json!(["storage"]));
    assert_eq!(
        got.json["manifest"]["matches"],
        json!(["https://a.example/*", "https://b.example/*"])
    );

    // 更新：未知字段 400；404。
    let bad = call(
        &s,
        "PUT",
        &format!("/extensions/{id}"),
        Some(json!({"nope": 1})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");
    let upd = call(
        &s,
        "PUT",
        &format!("/extensions/{id}"),
        Some(json!({"description": "d2"})),
    )
    .await;
    assert_eq!(upd.json["description"], "d2");
    assert_eq!(upd.json["enabled"], false, "省略 enabled 不改");
    assert_eq!(
        call(&s, "PUT", "/extensions/missing", Some(json!({})))
            .await
            .code(),
        404
    );

    // 删除同时清理关闭窗口里的扩展 - 旧窗口可能直接用路径绑定。
    let crx_id = s.app.store.get_extension(&id).unwrap().crx_id;
    assert_eq!(crx_id.len(), 32);
    let dir_binding = dir.to_string_lossy().into_owned();
    let w = Window {
        id: "win_delete_extension".into(),
        plugin_id: vec![id.clone(), dir_binding, id2.clone()],
        ..Window::default()
    };
    s.app.store.put_window(w.clone()).unwrap();
    let residual = whorl_launcher::launchargs::profile_dir(s.dir.path(), &w.id)
        .join("Default")
        .join("Extensions")
        .join(crx_id);
    std::fs::create_dir_all(&residual).unwrap();
    std::fs::write(residual.join("manifest.json"), b"{}").unwrap();
    let del = call(&s, "DELETE", &format!("/extensions/{id}"), None).await;
    assert_eq!(del.code(), 200);
    assert_eq!(del.json["deleted"], id);
    assert_eq!(del.json["dirRemoved"], true);
    assert!(!dir.exists());
    assert!(!residual.exists());
    assert_eq!(
        s.app.store.get_window(&w.id).unwrap().plugin_id,
        std::slice::from_ref(&id2)
    );
    assert_eq!(
        call(&s, "GET", &format!("/extensions/{id}"), None)
            .await
            .code(),
        404
    );
    assert_eq!(
        call(&s, "DELETE", &format!("/extensions/{id}"), None)
            .await
            .code(),
        404
    );
    assert_eq!(
        call(&s, "DELETE", "/extensions/missing", None)
            .await
            .err_code(),
        "not_found"
    );

    // 第二条仍在。
    assert_eq!(call(&s, "GET", "/extensions", None).await.json["total"], 1);
    let del2 = call(&s, "DELETE", &format!("/extensions/{id2}"), None).await;
    assert_eq!(del2.json["dirRemoved"], true);
}

#[tokio::test]
async fn extension_upload_multipart_variants() {
    let s = new_test_server();
    let zip = make_zip("Alias", "0.1.0");
    // 字段名 crx / extension / package / 任意文件名都走第一个文件。
    for (i, field) in ["crx", "extension", "package", "whatever"]
        .iter()
        .enumerate()
    {
        let name = format!("p{i}.zip");
        let r = upload_multipart(&s, field, &name, &zip).await;
        assert_eq!(r.code(), 200, "{field}: {}", r.raw);
        assert_eq!(r.json["filename"], name);
    }
    // 字段按 file → crx → extension → package 优先级；多文件时取第一个匹配字段。
    let boundary = "xBOUND";
    let mut body = Vec::new();
    for (field, name) in [
        ("other", "other.zip"),
        ("package", "pkg.zip"),
        ("file", "first.zip"),
    ] {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&zip);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let ct = format!("multipart/form-data; boundary={boundary}");
    let r = send_raw(
        &s.router,
        Method::POST,
        "/extensions/upload",
        Some(&s.key),
        &[],
        Some((ct.as_str(), Body::from(body))),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["filename"], "first.zip");

    // boundary 缺省 → 400 bad_request。
    let r = send_raw(
        &s.router,
        Method::POST,
        "/extensions/upload",
        Some(&s.key),
        &[],
        Some(("multipart/form-data", Body::from("x"))),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_request");
}

#[tokio::test]
async fn extension_upload_adjacent_boundaries_do_not_panic() {
    let s = new_test_server();
    for body in [
        b"--x\r\n--x--".to_vec(),
        b"--x\n--x--".to_vec(),
        b"--x\r\n\r\n--x--".to_vec(),
    ] {
        let r = send_raw(
            &s.router,
            Method::POST,
            "/extensions/upload",
            Some(&s.key),
            &[],
            Some(("multipart/form-data; boundary=x", Body::from(body.clone()))),
        )
        .await;
        assert_eq!(r.code(), 400, "body={body:?}: {}", r.raw);
        assert_eq!(r.err_code(), "bad_request");
    }
}

#[tokio::test]
async fn extension_bind_unbind_idempotent() {
    let s = new_test_server();
    let zip = make_zip("Bind", "1.0.0");
    let up = upload_raw(&s, zip).await;
    let id = up.json["extension"]["id"].as_str().unwrap().to_string();
    let w = s
        .app
        .store
        .add_window(Window {
            name: "w".into(),
            status: status::IDLE.into(),
            ..Window::default()
        })
        .expect("window");
    let wid = w.id.clone();

    // 缺 windowId → 400；扩展/窗口不存在 → 404。
    let bad = call(
        &s,
        "POST",
        &format!("/extensions/{id}/bind"),
        Some(json!({})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");
    let bad = call(
        &s,
        "POST",
        "/extensions/missing/bind",
        Some(json!({"windowId": wid})),
    )
    .await;
    assert_eq!(bad.code(), 404);
    assert!(bad.err_msg().contains("扩展不存在"));
    let bad = call(
        &s,
        "POST",
        &format!("/extensions/{id}/bind"),
        Some(json!({"windowId": "nope"})),
    )
    .await;
    assert_eq!(bad.code(), 404);
    assert!(bad.err_msg().contains("环境不存在"));

    // 绑定：写入 window.PluginID，重复绑定幂等。
    for _ in 0..2 {
        let r = call(
            &s,
            "POST",
            &format!("/extensions/{id}/bind"),
            Some(json!({"windowId": wid})),
        )
        .await;
        assert_eq!(r.code(), 200, "{}", r.raw);
        assert_eq!(r.json["ok"], true);
        assert_eq!(r.json["windowId"], wid);
        assert_eq!(r.json["pluginId"], json!([id]));
    }
    assert_eq!(
        s.app.store.get_window(&wid).unwrap().plugin_id,
        vec![id.clone()]
    );

    // 解绑。
    let r = call(
        &s,
        "POST",
        &format!("/extensions/{id}/unbind"),
        Some(json!({"windowId": wid})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["pluginId"], json!([]));
    let r = call(
        &s,
        "POST",
        &format!("/extensions/{id}/unbind"),
        Some(json!({"windowId": wid})),
    )
    .await;
    assert_eq!(r.code(), 200, "幂等");
    let bad = call(
        &s,
        "POST",
        &format!("/extensions/{id}/unbind"),
        Some(json!({})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    let bad = call(
        &s,
        "POST",
        &format!("/extensions/{id}/unbind"),
        Some(json!({"windowId": "nope"})),
    )
    .await;
    assert_eq!(bad.code(), 404);
    assert_eq!(bad.err_code(), "not_found");
}

#[tokio::test]
async fn extension_webstore_validation_and_download_mock() {
    let s = new_test_server();
    // 非法 id（含详情页 URL 提取失败）→ 400 bad_request。
    let bad = call(
        &s,
        "POST",
        "/extensions/webstore",
        Some(json!({"id": "not-an-id"})),
    )
    .await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");
    assert!(bad.err_msg().contains("扩展 id 不合法"));
    let bad = call(&s, "POST", "/extensions/webstore", Some(json!({"huh": 1}))).await;
    assert_eq!(bad.code(), 400);
    assert_eq!(bad.err_code(), "bad_request");

    // 合法 id 会真连商店；用本地 mock 验下载/解包/入库。
    let id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
    let zip = make_zip("From Store", "3.1.4");
    let zip_for_srv = zip.clone();
    let app = Router::new().route(
        "/crx",
        get(move || {
            let z = zip_for_srv.clone();
            async move { (StatusCode::OK, z) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let dl = whorl_extmgr::download_url(
        &client,
        &format!("http://{addr}/crx"),
        whorl_extmgr::MAX_PACKAGE_BYTES,
    )
    .await
    .expect("download mock");
    assert_eq!(dl.http_status, 200);
    assert_eq!(dl.bytes, zip);

    // 把刚下载的字节按 webstore 流程解包入库（与 handler 同一 extmgr API）。
    let home = s.dir.path().to_string_lossy().into_owned();
    let res = whorl_extmgr::unpack(
        &home,
        &dl.bytes,
        &whorl_extmgr::Options {
            source: "webstore".into(),
            source_url: whorl_extmgr::webstore_detail_url(id),
            id: String::new(),
        },
    )
    .expect("unpack crx");
    assert_eq!(res.extension.source, "webstore");
    assert_eq!(
        res.extension.source_url,
        whorl_extmgr::webstore_detail_url(id)
    );
    s.app.store.add_extension(res.extension.clone()).unwrap();
    let got = call(
        &s,
        "GET",
        &format!("/extensions/{}", res.extension.id),
        None,
    )
    .await;
    assert_eq!(got.code(), 200);
    assert_eq!(got.json["extension"]["source"], "webstore");
    srv.abort();
}

/// 真商店下载需外网，默认忽略。
///
/// 用 React Developer Tools（`fmkadmapgofadopljbjfkapdkoienihi`）做活体靶：
/// 原用例选的 uBlock Origin `cjpalhdlnbpafiamejdnhcphjbkeiagm` 已从商店下架，
/// `/service/update2/crx` 对它返回 HTTP 204（无包体）——那是下架不是网络问题。
#[tokio::test]
#[ignore = "需要访问 Chrome Web Store 外网"]
async fn extension_webstore_live() {
    let s = new_test_server();
    let id = "fmkadmapgofadopljbjfkapdkoienihi";
    let r = call(&s, "POST", "/extensions/webstore", Some(json!({"id": id}))).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    assert_eq!(r.json["httpStatus"], 200, "{}", r.raw);
    assert_eq!(r.json["webstoreId"], id, "{}", r.raw);
    assert!(
        r.json["url"]
            .as_str()
            .unwrap_or("")
            .starts_with("https://clients2.googleusercontent.com/crx/blobs/"),
        "最终地址应在 googleusercontent: {}",
        r.raw
    );
    assert!(
        r.json["crxBytes"].as_u64().unwrap_or(0) > 100_000,
        "包体过小: {}",
        r.raw
    );
    assert!(
        r.json["files"].as_u64().unwrap_or(0) > 10,
        "解包文件数过少: {}",
        r.raw
    );
    let ext = &r.json["extension"];
    assert_eq!(ext["name"], "React Developer Tools", "{}", r.raw);
    assert_eq!(ext["source"], "webstore", "{}", r.raw);
    assert_eq!(ext["enabled"], true, "{}", r.raw);
    // 落库并可在列表里查到。
    let ext_id = ext["id"].as_str().expect("extension id").to_string();
    let got = call(&s, "GET", &format!("/extensions/{ext_id}"), None).await;
    assert_eq!(got.code(), 200, "{}", got.raw);
    assert_eq!(got.json["extension"]["source"], "webstore");
    let _ = header::CONTENT_TYPE;
}

#[tokio::test]
async fn local_import_requires_developer_mode_and_copies_dir() {
    let s = new_test_server();
    let home = s.app.home().to_path_buf();
    let dir = home.join("my-local-ext");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        r#"{"manifest_version":3,"name":"本地工具","version":"1.0.0","description":"dev"}"#,
    )
    .unwrap();
    std::fs::write(dir.join("bg.js"), b"console.log('hi');").unwrap();

    let path_str = dir.to_string_lossy().to_string();
    let r = call(
        &s,
        "POST",
        "/extensions/import-local",
        Some(json!({"path": path_str})),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);

    let r = call(&s, "PUT", "/settings", Some(json!({"developerMode": true}))).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let r = call(&s, "GET", "/settings", None).await;
    assert_eq!(r.json["developerMode"], true);

    let r = call(
        &s,
        "POST",
        "/extensions/import-local",
        Some(json!({"path": path_str})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["extension"]["name"], "本地工具");
    assert_eq!(r.json["extension"]["source"], "local");
    assert_eq!(r.json["extension"]["manifestVersion"], 3);
    let ext_id = r.json["extension"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        ext_id.len(),
        32,
        "本地导入 id 应为 32 位 Chromium id: {ext_id}"
    );
    let ext_path = std::path::PathBuf::from(r.json["extension"]["path"].as_str().unwrap());
    assert!(
        ext_path.starts_with(home.join("extensions")),
        "扩展应复制到扩展库: {}",
        ext_path.display()
    );
    assert!(ext_path.join("bg.js").is_file());

    let created = call(&s, "POST", "/windows", Some(json!({"name": "ext-win"}))).await;
    assert_eq!(created.code(), 201, "{}", created.raw);
    let wid = created.json["id"]
        .as_str()
        .or_else(|| created.json["window"]["id"].as_str())
        .or_else(|| created.json["items"][0]["id"].as_str())
        .expect("window id")
        .to_string();
    let r = call(
        &s,
        "PUT",
        &format!("/windows/{wid}"),
        Some(json!({"pluginAll": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let r = call(&s, "GET", &format!("/windows/{wid}/args"), None).await;
    let core: Vec<&str> = r.json["core"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    assert!(
        core.iter().any(|s| s
            .replace('\\', "/")
            .ends_with(&format!("extensions/{ext_id}"))),
        "pluginAll 应把所有扩展目录传给 --load-extension（期望含 {ext_id}）: {core:?}"
    );

    let r = call(&s, "DELETE", &format!("/extensions/{ext_id}"), None).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(!ext_path.exists());
    let r = call(&s, "GET", &format!("/windows/{wid}"), None).await;
    assert!(
        r.json["pluginId"]
            .as_array()
            .map(|a| a.is_empty())
            .unwrap_or(true)
    );
}

#[tokio::test]
async fn webstore_reuses_existing_library_extension_and_binds_window() {
    let s = new_test_server();
    let mut w = Window {
        id: "w_ext_reuse".into(),
        name: "复用窗口".into(),
        ..Window::default()
    };
    w.plugin_id = vec!["other_ext".to_string()];
    w.plugin_all = false;
    s.app.store.put_window(w).unwrap();

    let id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
    let zip = make_zip("Cached Store Ext", "2.0.0");
    let home = s.app.home().to_string_lossy().into_owned();
    let res = whorl_extmgr::unpack(
        &home,
        &zip,
        &whorl_extmgr::Options {
            source: "webstore".into(),
            source_url: whorl_extmgr::webstore_detail_url(id),
            id: id.to_string(),
        },
    )
    .unwrap();
    s.app.store.put_extension(res.extension).unwrap();

    let r = call(
        &s,
        "POST",
        "/extensions/webstore",
        Some(json!({"id": id, "windowId": "w_ext_reuse"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["cached"], json!(true), "{}", r.raw);
    assert_eq!(r.json["extension"]["id"], json!(id));
    assert_eq!(s.app.store.list_extensions().len(), 1);
    let win = s.app.store.get_window("w_ext_reuse").unwrap();
    assert!(win.plugin_id.contains(&id.to_string()));
    assert!(win.plugin_id.contains(&"other_ext".to_string()));
    assert!(!win.plugin_all);
}

#[tokio::test(flavor = "current_thread")]
async fn extension_upload_and_import_offload_off_current_thread_worker() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let s = Arc::new(new_test_server());
    let mut st = s.app.store.settings();
    st.developer_mode = true;
    s.app.store.put_settings(st).unwrap();

    // 构造含多个文件的扩展包，测试 upload_extension 卸载到 blocking pool。
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut cur);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(
            br#"{"manifest_version":3,"name":"Heavy Ext","version":"1.0.0","description":"heavy"}"#,
        )
        .unwrap();
        for i in 0..16 {
            zw.start_file(format!("assets/chunk_{i}.bin"), opts)
                .unwrap();
            zw.write_all(&vec![b'a' + (i as u8); 16 * 1024]).unwrap();
        }
        zw.finish().unwrap();
    }
    let zip_bytes = cur.into_inner();

    let heavy_done = Arc::new(AtomicBool::new(false));
    let heavy_done_flag = Arc::clone(&heavy_done);
    let s_heavy = Arc::clone(&s);
    let heavy = tokio::spawn(async move {
        let r = upload_raw(&s_heavy, zip_bytes).await;
        heavy_done_flag.store(true, Ordering::SeqCst);
        r
    });
    let s_probe = Arc::clone(&s);
    let probe_done = Arc::clone(&heavy_done);
    let probe = tokio::spawn(async move {
        let ran_while_in_flight = !probe_done.load(Ordering::SeqCst);
        let r = call(&s_probe, "GET", "/apiKey", None).await;
        assert_eq!(r.code(), 200, "{}", r.raw);
        ran_while_in_flight
    });
    let (heavy_res, probe_res) = tokio::join!(heavy, probe);
    let up = heavy_res.expect("upload task");
    assert_eq!(up.code(), 200, "{}", up.raw);
    assert!(
        probe_res.expect("probe task"),
        "POST /extensions/upload 在单线程 Tokio 运行时上应让出 worker 线程"
    );

    // 构造本地扩展目录，测试 import_local_extension 卸载到 blocking pool。
    let local_tmp = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        local_tmp.path().join("manifest.json"),
        br#"{"manifest_version":3,"name":"Local Heavy Ext","version":"1.0.0"}"#,
    )
    .unwrap();
    for i in 0..24 {
        std::fs::write(
            local_tmp.path().join(format!("asset_{i}.bin")),
            vec![0x55u8; 8192],
        )
        .unwrap();
    }
    let local_path = local_tmp.path().to_string_lossy().into_owned();

    let heavy_done2 = Arc::new(AtomicBool::new(false));
    let heavy_done2_flag = Arc::clone(&heavy_done2);
    let s_heavy2 = Arc::clone(&s);
    let heavy2 = tokio::spawn(async move {
        let r = call(
            &s_heavy2,
            "POST",
            "/extensions/import-local",
            Some(json!({ "path": local_path })),
        )
        .await;
        heavy_done2_flag.store(true, Ordering::SeqCst);
        r
    });
    let s_probe2 = Arc::clone(&s);
    let probe_done2 = Arc::clone(&heavy_done2);
    let probe2 = tokio::spawn(async move {
        let ran_while_in_flight = !probe_done2.load(Ordering::SeqCst);
        let r = call(&s_probe2, "GET", "/apiKey", None).await;
        assert_eq!(r.code(), 200, "{}", r.raw);
        ran_while_in_flight
    });
    let (heavy2_res, probe2_res) = tokio::join!(heavy2, probe2);
    let imp = heavy2_res.expect("import task");
    assert_eq!(imp.code(), 200, "{}", imp.raw);
    assert!(
        probe2_res.expect("probe2 task"),
        "POST /extensions/import-local 在单线程 Tokio 运行时上应让出 worker 线程"
    );
}
