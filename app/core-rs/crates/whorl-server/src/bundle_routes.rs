//! 加密窗口包 HTTP 路由：`POST /windows/{id}/bundle/export`、`POST /windows/bundle/import`。
//!
//! 口令与 Cookie value 绝不写日志；口令在 `Zeroizing` 中持有，用完即清零。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, Weak};
use std::time::Duration;
use std::{fs, io};

use axum::body::{Body, to_bytes};
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Local;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use whorl_extctl::CookieItem;
use whorl_model::{Proxy, Window, status};
use whorl_store::Store;
use zeroize::Zeroizing;

use crate::app::{App, SharedApp};
use crate::bundle_archive::{
    BUNDLE_FORMAT, BUNDLE_MANIFEST_VERSION, BundleManifest, BundleType, ExtractedBundle,
    extract_bundle_tar_gz, select_bundle_types,
};
use crate::bundle_crypto::{
    BundleError, MAX_BUNDLE_BYTES, MAX_PASSPHRASE_BYTES, decrypt_bundle, encrypt_bundle,
    validate_passphrase,
};
use crate::error::{AppError, codes};
use crate::runtime::{OpenRequest, RuntimeError, live_session};
use crate::util::{decode_struct, ok, path_segment};
pub(crate) fn window_lock(home: &Path, window_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>> =
        OnceLock::new();
    let map = LOCKS.get_or_init(|| StdMutex::new(HashMap::new()));
    let key = format!(
        "{}\0{}",
        home.display(),
        crate::runtime::profile_key(window_id)
    );
    let mut g = map.lock().unwrap_or_else(|p| p.into_inner());
    g.retain(|_, lock| lock.strong_count() != 0);
    if let Some(lock) = g.get(&key).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    g.insert(key, Arc::downgrade(&lock));
    lock
}
fn parse_bundle_error(err: BundleError) -> AppError {
    match err {
        BundleError::PassphraseTooShort | BundleError::PassphraseTooLong => {
            AppError::invalid(err.to_string())
        }
        BundleError::DecryptionFailed => AppError::new(
            StatusCode::BAD_REQUEST,
            codes::BAD_PASSPHRASE,
            err.to_string(),
        ),
        BundleError::TooLarge(_) => AppError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            codes::TOO_LARGE,
            err.to_string(),
        ),
        BundleError::InvalidFormat(_)
        | BundleError::UnsupportedVersion(_)
        | BundleError::ParamsOutOfBounds(_) => AppError::new(
            StatusCode::BAD_REQUEST,
            codes::INVALID_BUNDLE,
            err.to_string(),
        ),
        BundleError::Crypto(_) => AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::FS_ERROR,
            err.to_string(),
        ),
    }
}
fn server_err(code: &'static str, msg: impl Into<String>) -> AppError {
    AppError::new(StatusCode::INTERNAL_SERVER_ERROR, code, msg)
}
fn silent_open_request(app: &App, win: &Window) -> OpenRequest {
    let mut w = win.clone();
    w.startup_url = "about:blank".into();
    w.ip_location_pause_switch = false;
    w.startup_cache_clean_switch = false;
    w.startup_cookie_clean_switch = false;
    w.startup_storage_clean_switch = false;
    OpenRequest {
        window: w,
        proxy: None,
        headless: true,
        display: String::new(),
        start_port: app.store.settings().start_port,
        route: Some(whorl_kernel::Route {
            mode: "direct".into(),
            proxy_server: String::new(),
            source: "bundle-offline".into(),
            no_proxy: true,
        }),
        debug_cdp: false,
        enable_control: true,
        suppress_cleanup: true,
        no_activate: true,
        swiftshader: whorl_launcher::resolve_swiftshader(None),
        strict_consistency_gate: false,
    }
}
async fn close_silent_session(app: &App, id: &str) -> Result<(), AppError> {
    match tokio::time::timeout(Duration::from_secs(20), app.runtime().close(id)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => {
            if !matches!(e, RuntimeError::WindowNotRunning(_)) {
                tracing::warn!("[bundle] 临时静默会话 {id} 关闭返回错误: {e}");
            }
            Err(server_err(
                codes::CONTROL_UNAVAILABLE,
                format!("关闭临时静默会话失败: {e}"),
            ))
        }
        Err(_) => Err(server_err(
            codes::CONTROL_UNAVAILABLE,
            "关闭临时静默会话超时（20s）",
        )),
    }
}

/// 打开临时静默会话并等待控制面就绪；任何失败都先兜底关闭临时会话再返回 500。
async fn open_silent_and_wait(app: &App, win: &Window) -> Result<(), AppError> {
    match tokio::time::timeout(
        Duration::from_secs(45),
        app.runtime().open(silent_open_request(app, win)),
    )
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => {
            let _ = close_silent_session(app, &win.id).await;
            return Err(server_err(
                codes::OPEN_FAILED,
                format!("临时静默会话启动失败: {e}"),
            ));
        }
        Err(_) => {
            let _ = close_silent_session(app, &win.id).await;
            if let Some(own) = app.runtime().pending_ownership(&win.id) {
                let _ = app.runtime().close_owned(&win.id, own).await;
            }
            return Err(server_err(
                codes::OPEN_FAILED,
                "临时静默会话启动超时（45s）",
            ));
        }
    }
    if let Err(e) = app
        .runtime()
        .wait_control_ready(&win.id, Duration::from_secs(20))
        .await
    {
        let _ = close_silent_session(app, &win.id).await;
        return Err(server_err(
            codes::CONTROL_UNAVAILABLE,
            format!("临时静默会话控制面未就绪: {e}"),
        ));
    }
    Ok(())
}
async fn read_cookies_with_timeout(app: &App, id: &str) -> Result<Vec<CookieItem>, AppError> {
    tokio::time::timeout(Duration::from_secs(30), app.runtime().cookies_get(id))
        .await
        .map_err(|_| server_err(codes::CONTROL_UNAVAILABLE, "读取 Cookie 超时（30s）"))?
        .map_err(|e| server_err(codes::CONTROL_UNAVAILABLE, format!("读取 Cookie 失败: {e}")))
}
fn norm_protocol(p: &str) -> String {
    match p.trim().to_ascii_lowercase().as_str() {
        "" => "http".to_string(),
        "socks5h" => "socks5".to_string(),
        s => s.to_string(),
    }
}
fn same_proxy(p: &Proxy, proxy: &Proxy) -> bool {
    norm_protocol(&p.protocol) == norm_protocol(&proxy.protocol)
        && p.host.trim().eq_ignore_ascii_case(proxy.host.trim())
        && p.port == proxy.port
        && p.username == proxy.username
        && p.password == proxy.password
}
fn resolve_or_create_proxy(store: &Store, proxy: &Proxy) -> Result<(String, bool), AppError> {
    if let Some(p) = store
        .list_proxies()
        .into_iter()
        .find(|p| same_proxy(p, proxy))
    {
        return Ok((p.id, false));
    }
    let mut p = proxy.clone();
    crate::proxyvalidate::validate_proxy(&mut p).map_err(AppError::invalid)?;
    p.id.clear();
    let saved = store
        .add_proxy(p)
        .map_err(|e| AppError::store(e.to_string()))?;
    Ok((saved.id, true))
}
fn sanitize_plugin_ids(app: &App, ids: &[String]) -> (Vec<String>, Vec<String>) {
    let exts = app.store.list_extensions();
    let mut kept = Vec::new();
    let mut dropped = Vec::new();
    for raw in ids {
        let s = raw.trim();
        let local = exts
            .iter()
            .any(|e| e.id == s || (!e.path.is_empty() && Path::new(&e.path) == Path::new(s)));
        if local
            && crate::routes_misc::valid_import_plugin_id(app.home(), &[s.to_string()], &app.store)
        {
            if !kept.iter().any(|k| k == s) {
                kept.push(s.to_string());
            }
        } else {
            dropped.push(s.to_string());
        }
    }
    let warnings = if dropped.is_empty() {
        vec![]
    } else {
        vec![format!(
            "以下扩展在本机不存在或路径不安全，已忽略：{}",
            dropped.join(", ")
        )]
    };
    (kept, warnings)
}
fn put_header(headers: &mut HeaderMap, name: &'static str, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        headers.insert(name, v);
    }
}
fn header_safe(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect()
}
// ---- POST /windows/{id}/bundle/export ----
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ExportInput {
    passphrase: String,
    types: Option<Vec<String>>,
    #[serde(rename = "includeProxy")]
    include_proxy: Option<bool>,
}

const EXPORT_KEYS: &[&str] = &["passphrase", "types", "includeProxy"];
pub async fn export_window_bundle(State(app): State<SharedApp>, req: Request) -> Response {
    export_inner(&app, req)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
fn recorded_browser_alive(app: &App, id: &str) -> Result<bool, AppError> {
    let rec = whorl_launcher::runtime::checked_record(&app.home().to_string_lossy(), id)
        .map_err(|e| AppError::store(e.to_string()))?;
    Ok(rec.is_some_and(|rec| whorl_launcher::runtime::pid_alive(rec.pid)))
}

fn require_offline_profile(app: &App, id: &str) -> Result<(), AppError> {
    if app
        .runtime()
        .session(id)
        .is_some_and(|s| crate::runtime::pid_alive(s.pid))
        || recorded_browser_alive(app, id)?
    {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            codes::ALREADY_RUNNING,
            "离线数据需要在窗口关闭后操作，请关闭该窗口后重试。运行中可单独导出 Cookie 或配置。",
        ));
    }
    Ok(())
}

async fn export_cookies(
    app: &App,
    win: &Window,
    need_cookies: bool,
) -> Result<Option<Vec<CookieItem>>, AppError> {
    if !need_cookies {
        return Ok(None);
    }
    if live_session(app, &win.id).await.is_some() {
        app.runtime().wait_control_ready(&win.id, Duration::from_secs(10)).await.map_err(|_| {
            AppError::new(
                StatusCode::CONFLICT,
                codes::ALREADY_RUNNING,
                "该窗口正在运行且未开启控制面，请先关闭该窗口后再导出加密包（导出时将自动静默启动读取 Cookie 并恢复关闭状态）",
            )
        })?;
        return read_cookies_with_timeout(app, &win.id).await.map(Some);
    }
    if recorded_browser_alive(app, &win.id)? {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            codes::ALREADY_RUNNING,
            "窗口仍在运行，当前服务无法读取它的 Cookie，请先关闭该窗口后重试",
        ));
    }
    open_silent_and_wait(app, win).await?;
    let res = read_cookies_with_timeout(app, &win.id).await;
    // 先关闭临时会话（优雅退出落盘 SQLite/leveldb WAL）再收集离线文件。
    close_silent_session(app, &win.id).await?;
    res.map(Some)
}
async fn export_inner(app: &SharedApp, req: Request) -> Result<Response, AppError> {
    let id = path_segment(req.uri().path(), 1);
    let body = to_bytes(req.into_body(), crate::util::BODY_LIMIT)
        .await
        .map_err(|e| AppError::bad_request(format!("读请求体失败: {e}")))?;
    let _guard = window_lock(app.home(), &id).lock_owned().await;
    let win = crate::runtime::profile_window(app, &id)?;
    let input: ExportInput = decode_struct(&body, EXPORT_KEYS)
        .map_err(|e| AppError::invalid(format!("JSON 解析失败: {e}")))?;
    let passphrase = Zeroizing::new(input.passphrase);
    validate_passphrase(&passphrase).map_err(parse_bundle_error)?;
    let (included, skipped, skipped_reasons, unknown) =
        select_bundle_types(&win, input.types.as_deref());
    if !unknown.is_empty() {
        return Err(AppError::invalid(format!(
            "未知导出类型: {}（可选: bookmarks,history,tabs,cookies,indexeddb,storage,session,all）",
            unknown.join(",")
        )));
    }
    let include_proxy = input.include_proxy.unwrap_or(true);
    // 窗口锁阻止服务内并发打开，但已经启动的浏览器仍会自行写入 SQLite 和 LevelDB。
    let need_offline = included.iter().any(|t| !t.virtual_entry);
    if need_offline {
        require_offline_profile(app, &win.id)?;
    }
    let need_cookies = included.iter().any(|t| t.virtual_entry);
    let cookies = export_cookies(app, &win, need_cookies).await?;
    // 静默 Cookie 会话也走 launcher，必须等它退出再加跨进程锁。
    let _io_guard = if need_offline {
        let guard = whorl_launcher::open::lock_profile_io(app.home(), &win.id)
            .await
            .map_err(|e| server_err(codes::FS_ERROR, e.to_string()))?;
        require_offline_profile(app, &win.id)?;
        Some(guard)
    } else {
        None
    };
    let profile_dir = crate::runtime::profile_dir(app, &win.id);
    let types_offline: Vec<&'static BundleType> = included.clone();
    let (entries, links_skipped) = tokio::task::spawn_blocking(move || {
        crate::bundle_archive::collect_offline_entries(&profile_dir, &types_offline)
    })
    .await
    .map_err(|e| server_err(codes::FS_ERROR, format!("收集离线文件任务失败: {e}")))??;

    let mut manifest_window = win.clone();
    let manifest_proxy = if include_proxy {
        if win.proxy_id.is_empty() {
            None
        } else {
            app.store.get_proxy(&win.proxy_id)
        }
    } else {
        manifest_window.proxy_id.clear();
        None
    };
    let cookie_count = cookies.as_ref().map_or(0, Vec::len);
    let files = entries.iter().filter(|e| e.is_file).count();
    let bytes_total: u64 = entries.iter().filter(|e| e.is_file).map(|e| e.size).sum();
    let has_browser_data = files > 0 || cookie_count > 0;
    let mut note = if has_browser_data {
        "已包含 Cookie 或离线浏览器数据".to_string()
    } else {
        "未收集到 Cookie 或离线浏览器数据，本包包含环境配置".to_string()
    };
    if links_skipped > 0 {
        note.push_str(&format!("；跳过 {links_skipped} 个符号链接"));
    }
    if !skipped.is_empty() {
        note.push_str(&format!("；未导出: {}", skipped.join(",")));
    }
    let type_names: Vec<String> = included.iter().map(|t| t.name.to_string()).collect();
    let manifest = BundleManifest {
        format: BUNDLE_FORMAT.to_string(),
        version: BUNDLE_MANIFEST_VERSION,
        window: manifest_window,
        proxy: manifest_proxy.clone(),
        types: type_names.clone(),
        skipped: skipped.clone(),
        skipped_reasons,
        cookie_count,
        has_browser_data,
        generated_at: crate::util::now_rfc3339(),
        source_os: std::env::consts::OS.to_string(),
        note: note.clone(),
    };
    let mtime = u64::try_from(whorl_model::now_millis() / 1000).unwrap_or(0);
    let envelope = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AppError> {
        let tar_gz = crate::bundle_archive::write_bundle_tar_gz(
            &manifest,
            cookies.as_deref(),
            &entries,
            mtime,
        )?;
        encrypt_bundle(&tar_gz, &passphrase).map_err(parse_bundle_error)
    })
    .await
    .map_err(|e| server_err(codes::FS_ERROR, format!("加密打包任务失败: {e}")))??;
    // 兼容未使用跨进程锁的旧版 CLI。
    if need_offline {
        require_offline_profile(app, &win.id)?;
    }

    let mut headers = HeaderMap::new();
    put_header(&mut headers, "content-type", "application/octet-stream");
    let filename = format!(
        "attachment; filename=\"{}-{}.whorl\"",
        crate::archive::sanitize_profile_name(&win.id),
        Local::now().format("%Y%m%d-%H%M%S")
    );
    put_header(&mut headers, "content-disposition", &filename);
    put_header(&mut headers, "x-whorl-format", "whorl-bundle-v1");
    put_header(&mut headers, "x-whorl-types", &type_names.join(","));
    put_header(&mut headers, "x-whorl-skipped", &skipped.join(","));
    put_header(&mut headers, "x-whorl-cookies", &cookie_count.to_string());
    put_header(&mut headers, "x-whorl-files", &files.to_string());
    put_header(&mut headers, "x-whorl-bytes", &bytes_total.to_string());
    put_header(
        &mut headers,
        "x-whorl-has-proxy",
        if manifest_proxy.is_some() {
            "true"
        } else {
            "false"
        },
    );
    put_header(
        &mut headers,
        "x-whorl-has-browser-data",
        if has_browser_data { "true" } else { "false" },
    );
    put_header(&mut headers, "x-whorl-note", &header_safe(&note));
    Ok((StatusCode::OK, headers, Body::from(envelope)).into_response())
}
// ---- POST /windows/bundle/import ----
struct ImportRequestData {
    envelope: Vec<u8>,
    passphrase: Zeroizing<String>,
    target_window_id: String,
    new_name: String,
    include_proxy: Option<bool>,
    restore_config: Option<bool>,
}
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ImportJsonInput {
    path: String,
    passphrase: String,
    target_window_id: Option<String>,
    new_name: Option<String>,
    include_proxy: Option<bool>,
    restore_config: Option<bool>,
}

const IMPORT_KEYS: &[&str] = &[
    "path",
    "passphrase",
    "targetWindowId",
    "newName",
    "includeProxy",
    "restoreConfig",
];
fn parse_multipart_bool(value: Option<&str>, field: &str) -> Result<Option<bool>, AppError> {
    let v = value.unwrap_or("").trim().to_ascii_lowercase();
    if v.is_empty() {
        return Ok(None);
    }
    match v.as_str() {
        "true" | "1" | "yes" => Ok(Some(true)),
        "false" | "0" | "no" => Ok(Some(false)),
        _ => Err(AppError::invalid(format!(
            "{field} 必须是 true/false（或 1/0/yes/no）"
        ))),
    }
}
fn map_multipart_err(e: axum::extract::multipart::MultipartError) -> AppError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        AppError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            codes::TOO_LARGE,
            "上传的加密包超过大小上限",
        )
    } else {
        AppError::bad_request(format!("解析 multipart 失败: {e}"))
    }
}
async fn read_multipart(req: Request) -> Result<ImportRequestData, AppError> {
    let mut req = req;
    DefaultBodyLimit::max(MAX_BUNDLE_BYTES.saturating_add(2 << 20)).apply(&mut req);
    let mut mp = Multipart::from_request(req, &())
        .await
        .map_err(|e| AppError::bad_request(format!("解析 multipart 失败: {e}")))?;
    let mut fields: HashMap<String, Vec<u8>> = HashMap::new();
    while let Some(mut field) = mp.next_field().await.map_err(map_multipart_err)? {
        let name = field.name().unwrap_or("").to_string();
        if !matches!(
            name.as_str(),
            "file" | "passphrase" | "targetWindowId" | "newName" | "includeProxy" | "restoreConfig"
        ) || fields.contains_key(&name)
        {
            continue;
        }
        let cap = match name.as_str() {
            "file" => MAX_BUNDLE_BYTES,
            "passphrase" => MAX_PASSPHRASE_BYTES * 4 + 1024,
            _ => 16 * 1024,
        };
        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(map_multipart_err)? {
            if buf.len().saturating_add(chunk.len()) > cap {
                let is_file = name == "file";
                let status = if is_file {
                    StatusCode::PAYLOAD_TOO_LARGE
                } else {
                    StatusCode::BAD_REQUEST
                };
                let code = if is_file {
                    codes::TOO_LARGE
                } else {
                    codes::INVALID
                };
                return Err(AppError::new(
                    status,
                    code,
                    format!("multipart 字段 {name} 超过大小上限 {cap} 字节"),
                ));
            }
            buf.extend_from_slice(&chunk);
        }
        fields.insert(name, buf);
    }
    let pass_bytes = fields.remove("passphrase").unwrap_or_default();
    let passphrase = Zeroizing::new(
        String::from_utf8(pass_bytes).map_err(|_| AppError::invalid("passphrase 非 UTF-8"))?,
    );
    validate_passphrase(&passphrase).map_err(parse_bundle_error)?;
    let get_text = |k: &str| {
        fields
            .get(k)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default()
    };
    let target_window_id = get_text("targetWindowId").trim().to_string();
    let new_name = get_text("newName");
    let include_s = fields
        .get("includeProxy")
        .map(|b| String::from_utf8_lossy(b));
    let restore_s = fields
        .get("restoreConfig")
        .map(|b| String::from_utf8_lossy(b));
    let include_proxy = parse_multipart_bool(include_s.as_deref(), "includeProxy")?;
    let restore_config = parse_multipart_bool(restore_s.as_deref(), "restoreConfig")?;
    Ok(ImportRequestData {
        envelope: fields.remove("file").unwrap_or_default(),
        passphrase,
        target_window_id,
        new_name,
        include_proxy,
        restore_config,
    })
}
async fn read_json_file(path: &str) -> Result<Vec<u8>, AppError> {
    if path.trim().is_empty() {
        return Err(AppError::invalid("JSON 导入需要非空 path"));
    }
    let p = PathBuf::from(path);
    tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AppError> {
        let f = std::fs::File::open(&p)
            .map_err(|e| AppError::bad_request(format!("打开加密包失败: {e}")))?;
        let mut buf = Vec::new();
        std::io::Read::read_to_end(
            &mut std::io::Read::take(f, (MAX_BUNDLE_BYTES as u64).saturating_add(1)),
            &mut buf,
        )
        .map_err(|e| server_err(codes::FS_ERROR, format!("读取加密包失败: {e}")))?;
        if buf.len() > MAX_BUNDLE_BYTES {
            return Err(AppError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                codes::TOO_LARGE,
                format!("加密包超过 {MAX_BUNDLE_BYTES} 字节"),
            ));
        }
        Ok(buf)
    })
    .await
    .map_err(|e| server_err(codes::FS_ERROR, format!("读取加密包任务失败: {e}")))?
}
async fn read_import_request(req: Request) -> Result<ImportRequestData, AppError> {
    let ct = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ct.starts_with("multipart/form-data") {
        return read_multipart(req).await;
    }
    if !ct.starts_with("application/json") && !ct.is_empty() {
        return Err(AppError::bad_request(
            "Content-Type 必须是 application/json 或 multipart/form-data",
        ));
    }
    let body = to_bytes(req.into_body(), crate::util::BODY_LIMIT)
        .await
        .map_err(|e| AppError::bad_request(format!("读请求体失败: {e}")))?;
    let input: ImportJsonInput = decode_struct(&body, IMPORT_KEYS)
        .map_err(|e| AppError::invalid(format!("JSON 解析失败: {e}")))?;
    let passphrase = Zeroizing::new(input.passphrase);
    validate_passphrase(&passphrase).map_err(parse_bundle_error)?;
    let envelope = read_json_file(&input.path).await?;
    Ok(ImportRequestData {
        envelope,
        passphrase,
        target_window_id: input
            .target_window_id
            .unwrap_or_default()
            .trim()
            .to_string(),
        new_name: input.new_name.unwrap_or_default(),
        include_proxy: input.include_proxy,
        restore_config: input.restore_config,
    })
}
fn copy_config_fields(dst: &mut Window, src: &Window) {
    let (id, name, proxy_id, seq, created_at, st, last_open) = (
        dst.id.clone(),
        dst.name.clone(),
        dst.proxy_id.clone(),
        dst.seq,
        dst.created_at,
        dst.status.clone(),
        dst.last_open_at,
    );
    *dst = src.clone();
    dst.id = id;
    dst.name = name;
    dst.proxy_id = proxy_id;
    dst.seq = seq;
    dst.created_at = created_at;
    dst.status = st;
    dst.last_open_at = last_open;
    dst.device_tls_error_ignore_switch = false;
}

/// 新建窗口导入失败时的回滚（仅新建窗口才删窗口与 profile 目录）。
struct RollbackCtx {
    created_window_id: String,
    created_proxy_id: Option<String>,
    profile_dir: PathBuf,
}
impl RollbackCtx {
    async fn rollback_new(self, app: &App) -> Result<(), AppError> {
        app.store
            .update(|d| {
                d.windows.retain(|w| w.id != self.created_window_id);
                if let Some(pid) = &self.created_proxy_id
                    && !d.windows.iter().any(|w| w.proxy_id == *pid)
                {
                    d.proxies.retain(|p| p.id != *pid);
                }
            })
            .map_err(|e| AppError::store(e.to_string()))?;
        let result = tokio::task::spawn_blocking(move || fs::remove_dir_all(self.profile_dir))
            .await
            .map_err(|e| server_err(codes::FS_ERROR, format!("回滚目录任务失败: {e}")))?;
        match result {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                Err(profile_fs_error("回滚新建 Profile", e))
            }
            _ => Ok(()),
        }
    }
}

struct ProfileReplacement {
    destination: PathBuf,
    scratch: PathBuf,
    had_original: bool,
}

impl ProfileReplacement {
    fn install(destination: PathBuf, tar_gz: &[u8]) -> Result<(Self, ExtractedBundle), AppError> {
        let parent = destination
            .parent()
            .ok_or_else(|| server_err(codes::FS_ERROR, "找不到目标 Profile 的上级目录"))?;
        fs::create_dir_all(parent).map_err(|e| profile_fs_error("创建 Profile 目录", e))?;
        let scratch = tempfile::Builder::new()
            .prefix(".whorl-bundle-restore-")
            .tempdir_in(parent)
            .map_err(|e| profile_fs_error("创建导入暂存目录", e))?;
        let working = scratch.path().join("working");
        // 先解包到空目录，区分随包提供的数据库与旧 Profile 中需要保留的数据。
        fs::create_dir(&working).map_err(|e| profile_fs_error("创建暂存 Profile", e))?;
        let extracted = extract_bundle_tar_gz(tar_gz, &working)?;
        let default_dir = working.join("Default");
        if !default_dir.join("History").is_file()
            && HISTORY_LOGS
                .iter()
                .any(|name| default_dir.join(name).exists())
        {
            return Err(AppError::new(
                StatusCode::BAD_REQUEST,
                codes::INVALID_BUNDLE,
                "加密包只包含 History 日志，缺少对应的数据库文件",
            ));
        }
        let had_original = match fs::symlink_metadata(&destination) {
            Ok(meta) if meta.is_dir() && !profile_link(&meta) => {
                copy_missing_profile_data(&destination, &working)
                    .map_err(|e| profile_fs_error("复制原 Profile 到暂存目录", e))?;
                true
            }
            Ok(_) => return Err(server_err(codes::FS_ERROR, "目标 Profile 不是普通目录")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(profile_fs_error("检查目标 Profile", e)),
        };
        // Once the original moves here, only explicitly remove the scratch directory after commit
        // or rollback. Keep the original recoverable even if the service exits unexpectedly.
        let previous = scratch.path().join("previous");
        if had_original {
            fs::rename(&destination, &previous)
                .map_err(|e| profile_fs_error("保留原 Profile", e))?;
        }
        let replacement = Self {
            destination,
            scratch: scratch.keep(),
            had_original,
        };
        if let Err(e) = fs::rename(working, &replacement.destination) {
            if had_original && let Err(restore_err) = fs::rename(previous, &replacement.destination)
            {
                return Err(replacement.recovery_error(&e.to_string(), &restore_err.to_string()));
            }
            replacement.discard();
            return Err(profile_fs_error("安装暂存 Profile", e));
        }
        Ok((replacement, extracted))
    }

    fn rollback(&self) -> io::Result<()> {
        fs::rename(&self.destination, self.scratch.join("failed"))?;
        if self.had_original {
            fs::rename(self.scratch.join("previous"), &self.destination)?;
        }
        Ok(())
    }

    fn recovery_error(&self, original_error: &str, recovery_error: &str) -> AppError {
        server_err(
            codes::FS_ERROR,
            format!(
                "导入失败：{original_error}。恢复原 Profile 失败：{recovery_error}。已保留恢复目录 {}",
                self.scratch.display()
            ),
        )
    }

    fn discard(self) {
        if let Err(e) = fs::remove_dir_all(&self.scratch) {
            tracing::warn!(path = %self.scratch.display(), error = %e, "清理 Profile 导入暂存目录失败");
        }
    }
}

fn profile_fs_error(action: &str, e: io::Error) -> AppError {
    server_err(codes::FS_ERROR, format!("{action}失败: {e}"))
}

fn profile_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

const HISTORY_LOGS: [&str; 3] = ["History-wal", "History-shm", "History-journal"];

fn copy_missing_profile_data(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    // 在复制任何旧文件前判断，不能依赖 read_dir 的返回顺序。
    let replace_history = to.ends_with("Default") && to.join("History").is_file();
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        let target = to.join(entry.file_name());
        if profile_link(&meta) || (!meta.is_dir() && !meta.is_file()) {
            return Err(io::Error::other(format!(
                "Profile 包含链接或特殊文件: {}",
                path.display()
            )));
        }
        if meta.is_dir() {
            // Chromium 的 LevelDB 使用 CURRENT 标识数据库，旧日志和表不能混入新库。
            if !target.join("CURRENT").is_file() {
                copy_missing_profile_data(&path, &target)?;
            }
        } else if !target.is_file()
            && !(replace_history && HISTORY_LOGS.iter().any(|name| entry.file_name() == *name))
        {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct CookieRestoreStats {
    total: usize,
    imported: usize,
    expired: usize,
    failed: usize,
    errors: Vec<String>,
}
async fn restore_cookies(
    app: &App,
    win: &Window,
    cookies: &[CookieItem],
) -> Result<CookieRestoreStats, AppError> {
    let now_secs = (whorl_model::now_millis() as f64) / 1000.0;
    let mut stats = CookieRestoreStats {
        total: cookies.len(),
        ..CookieRestoreStats::default()
    };
    let mut valid: Vec<&CookieItem> = Vec::new();
    for c in cookies {
        if c.session != Some(true) && c.expires.is_some_and(|e| e.is_finite() && e <= now_secs) {
            stats.expired += 1;
        } else {
            valid.push(c);
        }
    }
    if valid.is_empty() {
        return Ok(stats);
    }
    open_silent_and_wait(app, win).await?;
    let mut attempted = 0usize;
    for c in valid {
        attempted += 1;
        let res = tokio::time::timeout(
            Duration::from_secs(5),
            app.runtime().cookies_set(&win.id, c.clone()),
        )
        .await;
        match res {
            Ok(Ok(())) => stats.imported += 1,
            other => {
                stats.failed += 1;
                if stats.errors.len() < 5 {
                    let mut reason = match other {
                        Ok(Err(e)) => e.message(),
                        _ => "写入超时（5s）".to_string(),
                    };
                    if !c.value.is_empty() {
                        reason = reason.replace(&c.value, "***");
                    }
                    let label: String = format!("{} ({})", c.domain, c.name)
                        .chars()
                        .filter(|ch| !ch.is_control())
                        .take(120)
                        .collect();
                    stats.errors.push(format!("Cookie {label}: {reason}"));
                }
            }
        }
    }
    // 关闭临时会话让 Chromium 把 Cookies SQLite DB 刷到磁盘。
    close_silent_session(app, &win.id).await?;
    if attempted > 0 && stats.imported == 0 {
        return Err(server_err(
            codes::CONTROL_UNAVAILABLE,
            format!("全部 {attempted} 条 Cookie 写入失败，Cookie 恢复未生效"),
        ));
    }
    Ok(stats)
}
pub async fn import_window_bundle(State(app): State<SharedApp>, req: Request) -> Response {
    import_inner(&app, req)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
fn check_restore_lock(
    current: &Window,
    candidate: &Window,
    proxy_change: bool,
) -> Result<(), AppError> {
    let message = if proxy_change || current.proxy_id != candidate.proxy_id {
        crate::lock_guard::PROXY_LOCK_MESSAGE
    } else if crate::lock_guard::fingerprint_changed(current, candidate) {
        crate::lock_guard::FINGERPRINT_LOCK_MESSAGE
    } else {
        return Ok(());
    };
    Err(AppError::new(
        StatusCode::CONFLICT,
        codes::PROXY_FINGERPRINT_LOCKED,
        message,
    ))
}

async fn restore_existing_target(
    app: &App,
    data: &ImportRequestData,
    m_win: &Window,
    manifest_proxy: Option<&Proxy>,
    cookies: &[CookieItem],
    tar_gz: Vec<u8>,
) -> Result<(Window, Option<String>, ExtractedBundle, CookieRestoreStats), AppError> {
    let tid = data.target_window_id.as_str();
    let _guard = window_lock(app.home(), tid).lock_owned().await;
    if live_session(app, tid).await.is_some() || app.runtime().pending_ownership(tid).is_some() {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            codes::ALREADY_RUNNING,
            "目标窗口正在运行或启动，请先关闭后再导入加密包",
        ));
    }
    let io_guard = whorl_launcher::open::lock_profile_io(app.home(), tid)
        .await
        .map_err(|e| server_err(codes::FS_ERROR, e.to_string()))?;
    require_offline_profile(app, tid)?;
    let current = crate::runtime::profile_window(app, tid)?;
    let mut updated = current.clone();
    if data.restore_config.unwrap_or(false) {
        let keep_name = updated.name.clone();
        copy_config_fields(&mut updated, m_win);
        if data.new_name.trim().is_empty() {
            updated.name = keep_name;
        } else {
            updated.name = data.new_name.trim().to_string();
        }
    }
    updated.device_tls_error_ignore_switch = false;
    updated
        .validate_in_place()
        .map_err(|e| AppError::invalid(e.to_string()))?;
    // 同端点同凭据保留原绑定，避免多个相同代理时改绑到列表首项。
    let bound_proxy = app.store.get_proxy(&current.proxy_id);
    let expected_proxy = manifest_proxy.or(bound_proxy.as_ref());
    let manifest_proxy = manifest_proxy.filter(|p| {
        !bound_proxy
            .as_ref()
            .is_some_and(|bound| same_proxy(bound, p))
    });
    if crate::lock_guard::is_locked(app) {
        check_restore_lock(&current, &updated, manifest_proxy.is_some())?;
    }
    let destination = crate::runtime::profile_dir(app, tid);
    let (replacement, extracted) =
        tokio::task::spawn_blocking(move || ProfileReplacement::install(destination, &tar_gz))
            .await
            .map_err(|e| server_err(codes::FS_ERROR, format!("恢复 Profile 任务失败: {e}")))??;
    let restored = async {
        let stats = whorl_launcher::open::with_profile_io(
            &io_guard,
            restore_cookies(app, &updated, cookies),
        )
        .await?;
        let created_proxy = if let Some(proxy) = manifest_proxy {
            let (id, created) = resolve_or_create_proxy(&app.store, proxy)?;
            updated.proxy_id = id;
            created.then(|| updated.proxy_id.clone())
        } else {
            None
        };
        // 排序和代理管理不持有窗口锁，提交时在同一写锁内复核快照、代理及配置锁。
        let saved = app
            .store
            .update(|d| {
                let w = d
                    .windows
                    .iter_mut()
                    .find(|w| w.id == tid)
                    .ok_or_else(|| AppError::not_found(format!("目标窗口不存在: {tid}")))?;
                if *w != current
                    || (!updated.proxy_id.is_empty()
                        && !d.proxies.iter().any(|p| {
                            p.id == updated.proxy_id
                                && expected_proxy.is_some_and(|expected| same_proxy(p, expected))
                        }))
                {
                    return Err(AppError::new(
                        StatusCode::CONFLICT,
                        "restore_conflict",
                        "目标窗口或绑定代理已变更，请刷新后重试",
                    ));
                }
                if d.settings.lock_proxy_fingerprint() {
                    check_restore_lock(w, &updated, false)?;
                }
                updated.updated_at = whorl_model::now_millis();
                *w = updated;
                Ok(w.clone())
            })
            .map_err(|e| AppError::store(e.to_string()))
            .and_then(|r| r);
        if saved.is_err()
            && let Some(id) = created_proxy.as_deref()
            && let Err(e) = app.store.update(|d| {
                if !d.windows.iter().any(|w| w.proxy_id == id) {
                    d.proxies.retain(|p| p.id != id);
                }
            })
        {
            tracing::warn!("[bundle] 清理导入新建的代理 {id} 失败: {e}");
        }
        Ok::<_, AppError>((saved?, created_proxy, extracted, stats))
    }
    .await;

    if let Err(e) = &restored
        && (live_session(app, tid).await.is_some()
            || app.runtime().pending_ownership(tid).is_some())
    {
        return Err(replacement.recovery_error(&e.message, "临时会话尚未退出"));
    }
    tokio::task::spawn_blocking(move || {
        if let Err(e) = &restored
            && let Err(rollback_error) = replacement.rollback()
        {
            return Err(replacement.recovery_error(&e.message, &rollback_error.to_string()));
        }
        replacement.discard();
        restored
    })
    .await
    .map_err(|e| server_err(codes::FS_ERROR, format!("完成 Profile 导入任务失败: {e}")))?
}
async fn prepare_create_target(
    app: &App,
    data: &ImportRequestData,
    m_win: &Window,
    manifest_proxy: Option<&Proxy>,
) -> Result<(Window, Option<String>), AppError> {
    let (proxy_id, created_proxy_id) = match manifest_proxy {
        Some(p) => {
            let (pid, pc) = resolve_or_create_proxy(&app.store, p)?;
            let created_pid = if pc { Some(pid.clone()) } else { None };
            (pid, created_pid)
        }
        None => (String::new(), None),
    };
    let mut new_w = m_win.clone();
    new_w.id.clear();
    new_w.status = status::IDLE.to_string();
    new_w.name = if data.new_name.trim().is_empty() {
        m_win.name.clone()
    } else {
        data.new_name.trim().to_string()
    };
    new_w.proxy_id = proxy_id;
    match app.store.add_window(new_w) {
        Ok(w) => Ok((w, created_proxy_id)),
        Err(e) => {
            if let Some(pid) = created_proxy_id {
                let _ = app.store.delete_proxy(&pid);
            }
            Err(AppError::store(e.to_string()))
        }
    }
}
async fn import_inner(app: &SharedApp, req: Request) -> Result<Response, AppError> {
    let mut data = read_import_request(req).await?;
    if data.envelope.is_empty() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            codes::INVALID_BUNDLE,
            "加密包内容为空",
        ));
    }
    let passphrase = data.passphrase.clone();
    let envelope = std::mem::take(&mut data.envelope);
    let (manifest, cookies, tar_gz) = tokio::task::spawn_blocking(move || {
        let tar_gz = decrypt_bundle(&envelope, &passphrase).map_err(parse_bundle_error)?;
        drop(passphrase);
        crate::bundle_archive::read_bundle_manifest(&tar_gz)
            .map(|(m, c)| (m, c, tar_gz))
            .map_err(|e| {
                if e.status.is_server_error() {
                    AppError::new(StatusCode::BAD_REQUEST, codes::INVALID_BUNDLE, e.message)
                } else {
                    e
                }
            })
    })
    .await
    .map_err(|e| server_err(codes::FS_ERROR, format!("解密任务失败: {e}")))??;

    if manifest.format != BUNDLE_FORMAT || manifest.version != BUNDLE_MANIFEST_VERSION {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            codes::INVALID_BUNDLE,
            format!(
                "不支持的加密包 manifest: {} v{}",
                manifest.format, manifest.version
            ),
        ));
    }
    let include_proxy = data.include_proxy.unwrap_or(true);
    let mut m_win = manifest.window.clone();
    m_win.device_tls_error_ignore_switch = false;
    let (clean_plugins, warnings) = sanitize_plugin_ids(app, &m_win.plugin_id);
    m_win.plugin_id = clean_plugins;
    m_win
        .validate_in_place()
        .map_err(|e| AppError::invalid(e.to_string()))?;
    let manifest_proxy = match (&manifest.proxy, include_proxy) {
        (Some(p), true) => {
            let mut probe = p.clone();
            crate::proxyvalidate::validate_proxy(&mut probe).map_err(AppError::invalid)?;
            Some(p)
        }
        _ => None,
    };

    // 客户端超时或断连只取消等待，已开始的导入仍需关闭临时会话并提交或回滚。
    let created = data.target_window_id.is_empty();
    let import_app = Arc::clone(app);
    let proxy = manifest_proxy.cloned();
    let (target_win, created_proxy_id, extracted, ck) = tokio::spawn(async move {
        let app = &import_app;
        if !created {
            restore_existing_target(app, &data, &m_win, proxy.as_ref(), &cookies, tar_gz).await
        } else {
            let (win, created_proxy_id) =
                prepare_create_target(app, &data, &m_win, proxy.as_ref()).await?;
            let _guard = window_lock(app.home(), &win.id).lock_owned().await;
            let rollback = RollbackCtx {
                created_window_id: win.id.clone(),
                created_proxy_id: created_proxy_id.clone(),
                profile_dir: crate::runtime::profile_dir(app, &win.id),
            };
            match extract_and_restore_cookies(
                app,
                &win,
                &cookies,
                tar_gz,
                rollback.profile_dir.clone(),
            )
            .await
            {
                Ok((extracted, stats)) => Ok((win, created_proxy_id, extracted, stats)),
                Err(err) => {
                    rollback.rollback_new(app).await?;
                    Err(err)
                }
            }
        }
    })
    .await
    .map_err(|e| server_err(codes::FS_ERROR, format!("导入任务异常退出: {e}")))??;
    let target_id = target_win.id.clone();
    let final_win = app.store.get_window(&target_id).unwrap_or(target_win);
    let decorated = crate::wire::decorate_one(&app.store, &final_win);
    let window_val = Value::Object(crate::runtime::with_runtime(app, decorated, &final_win));
    let types_map: Map<String, Value> = extracted
        .extracted_types
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    Ok(ok(&json!({
        "ok": true,
        "window": window_val,
        "windowId": target_id,
        "created": created,
        "proxyBound": !final_win.proxy_id.is_empty(),
        "proxyCreated": created_proxy_id.is_some(),
        "cookies": {
            "total": ck.total, "imported": ck.imported, "expired": ck.expired, "failed": ck.failed, "errors": ck.errors,
        },
        "types": types_map,
        "files": extracted.files,
        "skipped": extracted.skipped,
        "skippedReasons": manifest.skipped_reasons,
        "bytes": extracted.bytes,
        "warnings": warnings,
    })))
}
async fn extract_and_restore_cookies(
    app: &App,
    target_win: &Window,
    cookies: &[CookieItem],
    tar_gz: Vec<u8>,
    pdir: PathBuf,
) -> Result<(crate::bundle_archive::ExtractedBundle, CookieRestoreStats), AppError> {
    let extracted = tokio::task::spawn_blocking(move || {
        fs::create_dir_all(&pdir).map_err(|e| profile_fs_error("建 profile 目录", e))?;
        crate::bundle_archive::extract_bundle_tar_gz(&tar_gz, &pdir)
    })
    .await
    .map_err(|e| server_err(codes::FS_ERROR, format!("解包任务失败: {e}")))??;
    let stats = restore_cookies(app, target_win, cookies).await?;
    Ok((extracted, stats))
}
