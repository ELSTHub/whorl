//! 扩展市场（Go `extensions.go`）：列表 / 上传（multipart 或裸 body）/ 商店下载 / 启停改名 / 删除 / 绑定。

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use whorl_extmgr::{self as extmgr};
use whorl_model::Extension;

use crate::app::{SharedApp, scope_of};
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
    let _ = scope_of(&req);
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
    let _ = scope_of(&req);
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
        if end >= 2 && &body[end - 2..end] == b"\r\n" {
            end -= 2;
        } else if end >= 1 && body[end - 1] == b'\n' {
            end -= 1;
        }
        let chunk = &body[start..end];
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
    let _ = scope_of(&req);
    let (raw, filename) = match read_package(req).await {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(e).into_response(),
    };
    let home = app.home().to_string_lossy().into_owned();
    let res = match extmgr::unpack(
        &home,
        &raw,
        &extmgr::Options {
            source: whorl_model::ext_source::UPLOAD.to_string(),
            source_url: String::new(),
            id: String::new(),
        },
    ) {
        Ok(v) => v,
        Err(e) => {
            return AppError::new(
                StatusCode::BAD_REQUEST,
                codes::INVALID_EXTENSION,
                e.to_string(),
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
    let saved = app.store.get_extension(&ext.id).unwrap_or(ext);
    ok(&json!({
        "ok": true,
        "extension": ext_view(&saved),
        "filename": filename,
        "files": res.files,
        "sizeBytes": raw.len(),
    }))
}

/// Go `handleWebstoreExtension`。
pub async fn webstore_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct In {
        id: String,
    }
    let body = match crate::util::read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let input: In = match decode_struct(&body, &["id"]) {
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
    let home = app.home().to_string_lossy().into_owned();
    let res = match extmgr::unpack(
        &home,
        &dl.bytes,
        &extmgr::Options {
            source: whorl_model::ext_source::WEBSTORE.to_string(),
            source_url: extmgr::webstore_detail_url(&id),
            id: String::new(),
        },
    ) {
        Ok(v) => v,
        Err(e) => {
            return AppError::new(
                StatusCode::BAD_REQUEST,
                codes::INVALID_EXTENSION,
                format!(
                    "crx 已下载（HTTP {}，{} 字节）但解包失败: {e}",
                    dl.http_status,
                    dl.bytes.len()
                ),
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
    let saved = app.store.get_extension(&ext.id).unwrap_or(ext);
    tracing::info!(
        "[ext] 商店安装 {id}（{} {}，crx {} 字节）",
        res.extension.name,
        res.extension.version,
        dl.bytes.len()
    );
    ok(&json!({
        "ok": true,
        "extension": ext_view(&saved),
        "httpStatus": dl.http_status,
        "url": dl.url,
        "crxBytes": dl.bytes.len(),
        "files": res.files,
        "webstoreId": id,
    }))
}

/// Go `handleUpdateExtension`：启停 / 改名 / 改描述。
pub async fn update_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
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
    let _ = scope_of(&req);
    let id = path_segment(req.uri().path(), 1);
    let (old, found) = match app.store.delete_extension(&id) {
        Ok(v) => v,
        Err(e) => return store_err(e).into_response(),
    };
    if !found {
        return AppError::not_found(format!("扩展不存在: {id}")).into_response();
    }
    let mut resp = Map::new();
    resp.insert("deleted".into(), json!(id));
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
    let _ = scope_of(&req);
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
        win.plugin_id.push(id);
    }
    let plugin_ids = win.plugin_id.clone();
    let wid = win.id.clone();
    if let Err(e) = app.store.put_window(win) {
        return store_err(e).into_response();
    }
    ok(&json!({"ok": true, "windowId": wid, "pluginId": plugin_ids}))
}

/// Go `handleUnbindExtension`。
pub async fn unbind_extension(State(app): State<SharedApp>, req: Request) -> Response {
    let _ = scope_of(&req);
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
