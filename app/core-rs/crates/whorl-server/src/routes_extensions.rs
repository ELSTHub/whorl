//! 扩展市场（Go `extensions.go`）：列表 / 上传（multipart 或裸 body）/ 商店下载 / 启停改名 / 删除 / 绑定。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use whorl_extmgr::{self as extmgr};
use whorl_model::Extension;

use crate::app::SharedApp;
use crate::error::{AppError, codes};
use crate::util::{decode_struct, ok, path_segment, query_get, val};

fn store_err(e: impl std::fmt::Display) -> AppError {
    AppError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        codes::STORE_ERROR,
        e.to_string(),
    )
}

/// Go `humanSize`。
#[must_use]
pub fn human_size(n: i64) -> String {
    if n <= 0 {
        "0 B".to_string()
    } else if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.0} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

/// Go `extView{Extension, Size}`：model 全字段 + `size`。
#[must_use]
pub fn ext_view(e: &Extension) -> Value {
    let mut v = match serde_json::to_value(e) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    v.insert("size".into(), json!(human_size(e.size_bytes)));
    Value::Object(v)
}

fn dir_exists(p: &str) -> bool {
    if p.is_empty() {
        return false;
    }
    std::fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

/// Go `readManifestSummary`：从磁盘 manifest.json 摘出 UI 关心的字段。
fn read_manifest_summary(dir: &str) -> Option<Value> {
    let raw = std::fs::read(std::path::Path::new(dir).join("manifest.json")).ok()?;
    let parsed: Value = serde_json::from_slice(&raw).ok()?;
    let m = parsed.as_object()?;
    let mut out = Map::new();
    for k in [
        "name",
        "version",
        "description",
        "manifest_version",
        "permissions",
        "host_permissions",
    ] {
        if let Some(v) = m.get(k) {
            out.insert(k.to_string(), v.clone());
        }
    }
    if let Some(Value::Array(cs)) = m.get("content_scripts") {
        let mut matches: Vec<Value> = Vec::new();
        for c in cs {
            if let Some(mm) = c.as_object()
                && let Some(Value::Array(arr)) = mm.get("matches")
            {
                matches.extend(arr.iter().cloned());
            }
        }
        out.insert("matches".into(), Value::Array(matches));
    }
    Some(Value::Object(out))
}

/// Go `handleListExtensions`。
pub async fn list_extensions(State(app): State<SharedApp>, req: Request) -> Response {
    let src = query_get(req.uri().query().unwrap_or(""), "source");
    let items: Vec<Value> = app
        .store
        .list_extensions()
        .iter()
        .filter(|e| src.is_empty() || e.source == src)
        .map(ext_view)
        .collect();
    ok(&json!({"items": items, "total": items.len()}))
}

/// Go `handleGetExtension`。
pub async fn get_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(e) = app.store.get_extension(&id) else {
        return AppError::not_found(format!("扩展不存在: {id}")).into_response();
    };
    let v = ext_view(&e);
    let exists = dir_exists(&e.path);
    match read_manifest_summary(&e.path) {
        Some(m) => ok(&json!({"extension": v, "manifest": m, "dirExists": exists})),
        None => ok(&json!({"extension": v, "dirExists": exists})),
    }
}

// ---- 上传 body 解析 ----

fn find_sub(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= hay.len() {
        return None;
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn multipart_field<'a>(body: &'a [u8], boundary: &str) -> Option<(String, &'a [u8])> {
    let delim = format!("--{boundary}");
    let db = delim.as_bytes();
    let mut pos = 0usize;
    let mut fields: Vec<(String, Option<String>, &[u8])> = Vec::new();
    while let Some(i) = find_sub(body, db, pos) {
        let mut start = i + db.len();
        if body.get(start..start + 2) == Some(b"--") {
            break;
        }
        if body.get(start..start + 2) == Some(b"\r\n") {
            start += 2;
        } else if body.get(start..start + 1) == Some(b"\n") {
            start += 1;
        }
        let Some(next) = find_sub(body, db, start) else {
            break;
        };
        let mut end = next;
        if end >= start + 2 && &body[end - 2..end] == b"\r\n" {
            end -= 2;
        } else if end > start && body[end - 1] == b'\n' {
            end -= 1;
        }
        let Some(chunk) = body.get(start..end) else {
            pos = next;
            continue;
        };
        if let Some(hdr_end) = find_sub(chunk, b"\r\n\r\n", 0) {
            let headers = String::from_utf8_lossy(&chunk[..hdr_end]).into_owned();
            let data = &chunk[hdr_end + 4..];
            let mut name = String::new();
            let mut filename: Option<String> = None;
            for line in headers.lines() {
                let lower = line.to_ascii_lowercase();
                if lower.starts_with("content-disposition:") {
                    for piece in line.split(';') {
                        let p = piece.trim();
                        if let Some(rest) = p.strip_prefix("name=") {
                            name = rest.trim_matches('"').to_string();
                        } else if let Some(rest) = p.strip_prefix("filename=") {
                            filename = Some(rest.trim_matches('"').to_string());
                        }
                    }
                }
            }
            fields.push((name, filename, data));
        }
        pos = next;
    }
    for key in ["file", "crx", "extension", "package"] {
        if let Some((_, fname, data)) = fields.iter().find(|(n, f, _)| n == key && f.is_some()) {
            let name = fname.clone().unwrap_or_default();
            if data.len() > extmgr::MAX_PACKAGE_BYTES {
                return None;
            }
            return Some((name, data));
        }
    }
    if let Some((_, fname, data)) = fields.iter().find(|(_, f, _)| f.is_some()) {
        let name = fname.clone().unwrap_or_default();
        if data.len() > extmgr::MAX_PACKAGE_BYTES {
            return None;
        }
        return Some((name, data));
    }
    None
}

/// Go `readPackageBody`：multipart 的 file/crx/extension/package 优先，其次第一个文件；非 multipart 取裸 body。
async fn read_package(req: Request) -> Result<(Vec<u8>, String), String> {
    // boundary 区分大小写：不能用小写化后的头去切 body。
    let ct_raw = req
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let ct = ct_raw.to_ascii_lowercase();
    let limit = extmgr::MAX_PACKAGE_BYTES + 1 + (1 << 20);
    let body = axum::body::to_bytes(req.into_body(), limit)
        .await
        .map_err(|e| format!("读请求体失败: {e}"))?
        .to_vec();
    if ct.starts_with("multipart/form-data") {
        let boundary = ct_raw
            .split(';')
            .find_map(|p| p.trim().strip_prefix("boundary="))
            .map(|b| b.trim_matches('"').to_string())
            .ok_or_else(|| "解析 multipart 失败: no boundary".to_string())?;
        if let Some((filename, data)) = multipart_field(&body, &boundary) {
            return Ok((data.to_vec(), filename));
        }
        return Err("multipart 里没有文件字段（期望 file=@x.zip）".to_string());
    }
    if body.is_empty() {
        return Err("请求体为空（用 --data-binary @x.zip 上传）".to_string());
    }
    if body.len() > extmgr::MAX_PACKAGE_BYTES {
        return Err(format!("包体超过上限 {} 字节", extmgr::MAX_PACKAGE_BYTES));
    }
    Ok((body, String::new()))
}

/// Go `handleUploadExtension`。
pub async fn upload_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let (raw, filename) = match read_package(req).await {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(e).into_response(),
    };
    let raw_len = raw.len();
    let home = app.home().to_string_lossy().into_owned();
    let res = match tokio::task::spawn_blocking(move || {
        extmgr::unpack(
            &home,
            &raw,
            &extmgr::Options {
                source: whorl_model::ext_source::UPLOAD.to_string(),
                source_url: String::new(),
                id: String::new(),
            },
        )
    })
    .await
    {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            return AppError::new(
                StatusCode::BAD_REQUEST,
                codes::INVALID_EXTENSION,
                e.to_string(),
            )
            .into_response();
        }
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::FS_ERROR,
                format!("解包扩展任务异常中止: {e}"),
            )
            .into_response();
        }
    };
    let mut ext = res.extension.clone();
    if let Some(old) = app.store.get_extension(&ext.id) {
        ext.created_at = old.created_at;
        ext.enabled = old.enabled;
        if let Err(e) = app.store.put_extension(ext.clone()) {
            return store_err(e).into_response();
        }
        tracing::info!("[ext] 覆盖上传 {}（{} {}）", ext.id, ext.name, ext.version);
    } else if let Err(e) = app.store.add_extension(ext.clone()) {
        return store_err(e).into_response();
    }
    let mut saved = app.store.get_extension(&ext.id).unwrap_or(ext);
    if saved.crx_id.is_empty() {
        saved.crx_id = extmgr::crx_id_for_dir(std::path::Path::new(&saved.path), None);
        let _ = app.store.put_extension(saved.clone());
    }
    ok(&json!({
        "ok": true,
        "extension": ext_view(&saved),
        "filename": filename,
        "files": res.files,
        "sizeBytes": raw_len,
    }))
}

/// 本地目录导入（开发者模式）：`{ path }` → 复制进 `<home>/extensions/<crxId>` 并登记扩展。
pub async fn import_local_extension(State(app): State<SharedApp>, req: Request) -> Response {
    if !app.store.settings().developer_mode {
        return AppError::bad_request("请先开启开发者模式").into_response();
    }
    let body = match crate::util::read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct In {
        path: String,
    }
    let input: In = match decode_struct(&body, &["path"]) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let home = app.home().to_string_lossy().into_owned();
    let src_path = input.path;
    let res = match tokio::task::spawn_blocking(move || extmgr::import_local_dir(&home, &src_path))
        .await
    {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            return AppError::new(
                StatusCode::BAD_REQUEST,
                codes::INVALID_EXTENSION,
                e.to_string(),
            )
            .into_response();
        }
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::FS_ERROR,
                format!("导入扩展任务异常中止: {e}"),
            )
            .into_response();
        }
    };
    let mut ext = res.extension;
    if let Some(old) = app.store.get_extension(&ext.id) {
        ext.created_at = old.created_at;
    }
    if let Err(e) = app.store.put_extension(ext.clone()) {
        return store_err(e).into_response();
    }
    ok(&json!({
        "ok": true,
        "extension": ext_view(&ext),
        "files": res.files,
    }))
}

/// Go `handleWebstoreExtension`。
pub async fn webstore_extension(State(app): State<SharedApp>, req: Request) -> Response {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct In {
        id: String,
        #[serde(rename = "windowId")]
        window_id: String,
    }
    let body = match crate::util::read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let input: In = match decode_struct(&body, &["id", "windowId"]) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let mut id = input.id.trim().to_lowercase();
    if id.contains("chrome.google.com") || id.contains("chromewebstore.google.com") {
        let trimmed = id.trim_matches('/').to_string();
        let parts: Vec<&str> = trimmed.split('/').collect();
        let mut last = parts.last().copied().unwrap_or("").to_string();
        if let Some(i) = last.find(['?', '#']) {
            last.truncate(i);
        }
        id = last;
    }
    if !extmgr::valid_web_store_id(&id) {
        return AppError::bad_request(format!(
            "扩展 id 不合法（应为 32 位 a-p 小写字母，例如 cjpalhdlnbpafiamejdnhcphjbkeiagm）: {id}"
        ))
        .into_response();
    }
    let window_id = input.window_id.trim().to_string();
    if !window_id.is_empty() && app.store.get_window(&window_id).is_none() {
        return AppError::not_found(format!("环境不存在: {window_id}")).into_response();
    }
    // 扩展管理库已有对应商店扩展时直接复用，不重新下载 CRX。
    if let Some(existing) = app.store.get_extension(&id).or_else(|| {
        app.store
            .list_extensions()
            .into_iter()
            .find(|e| e.crx_id.eq_ignore_ascii_case(&id) && !e.path.is_empty())
    }) {
        let mut saved = existing;
        if saved.crx_id.is_empty() {
            saved.crx_id = id.clone();
            let _ = app.store.put_extension(saved.clone());
        }
        if !window_id.is_empty() {
            crate::webstore_browser::bind_and_load_live(&app, &window_id, &saved).await;
        }
        tracing::info!("[ext] 商店扩展 {id} 已在扩展管理库，直接复用不重新下载");
        return ok(&json!({
            "ok": true,
            "cached": true,
            "extension": ext_view(&saved),
            "webstoreId": id,
        }));
    }
    let dl = match extmgr::download_web_store(&id).await {
        Ok(v) => v,
        Err(e) => {
            return AppError::new(
                StatusCode::BAD_GATEWAY,
                codes::DOWNLOAD_FAILED,
                format!("从商店下载失败（{id}）: {e}"),
            )
            .into_response();
        }
    };
    if dl.bytes.is_empty() {
        let detail = extmgr::webstore_detail_url(&id);
        return AppError::new(
            StatusCode::BAD_GATEWAY,
            codes::WEBSTORE_UNAVAILABLE,
            format!(
                "商店未返回包体（HTTP {}）：{}；商店页 {detail}",
                dl.http_status, dl.note
            ),
        )
        .into_response();
    }
    let dl_len = dl.bytes.len();
    let dl_bytes = dl.bytes;
    let home = app.home().to_string_lossy().into_owned();
    let source_url = extmgr::webstore_detail_url(&id);
    let res = match tokio::task::spawn_blocking(move || {
        extmgr::unpack(
            &home,
            &dl_bytes,
            &extmgr::Options {
                source: whorl_model::ext_source::WEBSTORE.to_string(),
                source_url,
                id: String::new(),
            },
        )
    })
    .await
    {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            return AppError::new(
                StatusCode::BAD_REQUEST,
                codes::INVALID_EXTENSION,
                format!(
                    "crx 已下载（HTTP {}，{} 字节）但解包失败: {e}",
                    dl.http_status, dl_len
                ),
            )
            .into_response();
        }
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::FS_ERROR,
                format!("解包商店扩展任务异常中止: {e}"),
            )
            .into_response();
        }
    };
    let mut ext = res.extension.clone();
    if let Some(old) = app.store.get_extension(&ext.id) {
        ext.created_at = old.created_at;
        ext.enabled = old.enabled;
        let _ = app.store.put_extension(ext.clone());
    } else if let Err(e) = app.store.add_extension(ext.clone()) {
        return store_err(e).into_response();
    }
    let mut saved = app.store.get_extension(&ext.id).unwrap_or(ext);
    if saved.crx_id.is_empty() {
        saved.crx_id = extmgr::crx_id_for_dir(std::path::Path::new(&saved.path), None);
        let _ = app.store.put_extension(saved.clone());
    }
    tracing::info!(
        "[ext] 商店安装 {id}（{} {}，crx {} 字节）",
        res.extension.name,
        res.extension.version,
        dl_len
    );
    if !window_id.is_empty() {
        crate::webstore_browser::bind_and_load_live(&app, &window_id, &saved).await;
    }
    ok(&json!({
        "ok": true,
        "extension": ext_view(&saved),
        "httpStatus": dl.http_status,
        "url": dl.url,
        "crxBytes": dl_len,
        "files": res.files,
        "webstoreId": id,
    }))
}

/// Go `handleUpdateExtension`：启停 / 改名 / 改描述。
pub async fn update_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_extension(&id).is_none() {
        return AppError::not_found(format!("扩展不存在: {id}")).into_response();
    }
    let body = match crate::util::read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct In {
        enabled: Option<bool>,
        name: Option<String>,
        description: Option<String>,
    }
    let input: In = match decode_struct(&body, &["enabled", "name", "description"]) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let patched = app.store.patch_extension(&id, move |e| {
        if let Some(v) = input.enabled {
            e.enabled = v;
        }
        if let Some(v) = input.name
            && !v.trim().is_empty()
        {
            e.name = v.trim().to_string();
        }
        if let Some(v) = input.description {
            e.description = v;
        }
    });
    match patched {
        Err(e) => store_err(e).into_response(),
        Ok((None, _)) | Ok((_, false)) => {
            AppError::not_found(format!("扩展不存在: {id}")).into_response()
        }
        Ok((Some(e), true)) => ok(&ext_view(&e)),
    }
}

/// Go `handleDeleteExtension`：删记录 + 删目录。
pub async fn delete_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    match tokio::task::spawn_blocking(move || delete_extension_files(&app, id)).await {
        Ok(response) => response,
        Err(e) => store_err(e).into_response(),
    }
}

fn delete_extension_files(app: &SharedApp, id: String) -> Response {
    let mut changes = app
        .extension_changes
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let (old, found) = match app.store.delete_extension(&id) {
        Ok(v) => v,
        Err(e) => return store_err(e).into_response(),
    };
    if !found {
        return AppError::not_found(format!("扩展不存在: {id}")).into_response();
    }
    let windows = app.store.list_windows();
    let mut resp = Map::new();
    resp.insert("deleted".into(), json!(id));
    let mut binding_errors = Vec::new();
    for w in &windows {
        let matches = |p: &String| crate::extwatch::matches_binding(p, &old);
        if w.plugin_id.iter().any(matches)
            && let Err(e) = app
                .store
                .patch_window(&w.id, |w| w.plugin_id.retain(|p| !matches(p)))
        {
            tracing::warn!(window_id = w.id, extension_id = id, %e, "扩展绑定清理失败");
            binding_errors.push(json!({"windowId": w.id, "error": e.to_string()}));
        }
    }
    if !binding_errors.is_empty() {
        resp.insert("bindingErrors".into(), json!(binding_errors));
    }

    let crx_id = if old.crx_id.is_empty() && !crate::extwatch::is_valid_crx_id(&id) {
        let path = Path::new(&old.path);
        let manifest = std::fs::read(path.join("manifest.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        manifest.map_or_else(String::new, |manifest| {
            extmgr::crx_id_for_dir(path, manifest.get("key").and_then(Value::as_str))
        })
    } else if old.crx_id.is_empty() {
        id.clone()
    } else {
        old.crx_id.to_ascii_lowercase()
    };
    if crate::extwatch::is_valid_crx_id(&crx_id) {
        changes
            .deleted
            .insert(crx_id.clone(), whorl_model::now_millis());
        let mut profiles: HashSet<_> = windows
            .iter()
            .map(|w| crate::runtime::profile_dir(app, &w.id))
            .collect();
        for session in app.runtime().list() {
            app.runtime()
                .request_extension_uninstall(&session.window_id, std::slice::from_ref(&crx_id));
            if !session.user_data_dir.is_empty() {
                profiles.insert(PathBuf::from(session.user_data_dir));
            }
        }
        let mut profile_errors = Vec::new();
        for profile in profiles {
            let path = profile.join("Default").join("Extensions").join(&crx_id);
            if let Err(e) = std::fs::remove_dir_all(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(path = %path.display(), %e, "扩展残留文件清理失败");
                profile_errors.push(json!({"path": path, "error": e.to_string()}));
            }
        }
        if !profile_errors.is_empty() {
            resp.insert("profileErrors".into(), json!(profile_errors));
        }
    }
    if !old.path.is_empty() {
        let home = app.home().to_string_lossy().into_owned();
        match extmgr::remove(&home, &old.id) {
            Ok(()) => {
                resp.insert("dirRemoved".into(), json!(true));
            }
            Err(e) => {
                tracing::warn!("[ext] 删除 {id}：删目录失败（记录已删）: {e}");
                resp.insert("dirError".into(), json!(e.to_string()));
            }
        }
    }
    ok(&Value::Object(resp))
}

fn parse_window_id(body: &[u8]) -> Result<String, Response> {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct In {
        #[serde(rename = "windowId")]
        window_id: String,
    }
    match decode_struct::<In>(body, &["windowId"]) {
        Ok(inp) if !inp.window_id.trim().is_empty() => Ok(inp.window_id),
        _ => Err(AppError::bad_request("需要 windowId").into_response()),
    }
}

/// Go `handleBindExtension`：把扩展 id 写进窗口 `pluginId`（去重追加）。
pub async fn bind_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_extension(&id).is_none() {
        return AppError::not_found(format!("扩展不存在: {id}")).into_response();
    }
    let body = match crate::util::read_body(req).await {
        Ok(b) => b,
        Err(_) => return AppError::bad_request("需要 windowId").into_response(),
    };
    let window_id = match parse_window_id(&body) {
        Ok(w) => w,
        Err(r) => return r,
    };
    let Some(mut win) = app.store.get_window(&window_id) else {
        return AppError::not_found(format!("环境不存在: {window_id}")).into_response();
    };
    if !win.plugin_id.contains(&id) {
        win.plugin_id.push(id.clone());
    }
    let plugin_ids = win.plugin_id.clone();
    let wid = win.id.clone();
    let plugin_all = win.plugin_all;
    if let Err(e) = app.store.put_window(win.clone()) {
        return store_err(e).into_response();
    }
    if let Some(ext) = app.store.get_extension(&id) {
        crate::webstore_browser::live_load_if_running(&app, &wid, &ext, plugin_all).await;
    }
    ok(&json!({"ok": true, "windowId": wid, "pluginId": plugin_ids}))
}

/// Go `handleUnbindExtension`。
pub async fn unbind_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let body = match crate::util::read_body(req).await {
        Ok(b) => b,
        Err(_) => return AppError::bad_request("需要 windowId").into_response(),
    };
    let window_id = match parse_window_id(&body) {
        Ok(w) => w,
        Err(r) => return r,
    };
    let Some(mut win) = app.store.get_window(&window_id) else {
        return AppError::not_found(format!("环境不存在: {window_id}")).into_response();
    };
    win.plugin_id.retain(|x| x != &id);
    let plugin_ids = win.plugin_id.clone();
    let wid = win.id.clone();
    if let Err(e) = app.store.put_window(win) {
        return store_err(e).into_response();
    }
    ok(&json!({"ok": true, "windowId": wid, "pluginId": plugin_ids}))
}

/// 便于测试/诊断：模型转值。
#[allow(dead_code)]
pub fn ext_value(e: &Extension) -> Value {
    val(e)
}
