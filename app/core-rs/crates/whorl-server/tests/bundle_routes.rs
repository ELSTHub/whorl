//! `POST /windows/{id}/bundle/export` 与 `POST /windows/bundle/import` 的 HTTP 级测试。

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use tower::ServiceExt;
use whorl_extctl::CookieItem;
use whorl_server::bundle_archive::{BUNDLE_FORMAT, BUNDLE_MANIFEST_VERSION, BundleManifest};
use whorl_server::bundle_crypto::{
    MIN_M_KIB, MIN_P_COST, MIN_PASSPHRASE_CHARS, MIN_T_COST, encrypt_bundle_with_params,
};
use whorl_server::runtime::{
    BoxFuture, OpenRequest, RuntimeError, RuntimeOwnership, SessionView, WindowRuntime,
};
use whorl_server::{App, Config, build_router};
use whorl_store::Store;

const PASS: &str = "correct-horse-battery";

// ---- Mock WindowRuntime ----

struct MockState {
    sessions: HashMap<String, SessionView>,
    silent_ids: Vec<String>,
    opens: Vec<OpenRequest>,
    closes: Vec<String>,
    live_control_ok: bool,
    silent_control_ok: bool,
    cookies_to_get: Vec<CookieItem>,
    cookies_set: Vec<CookieItem>,
    cookie_gate: Option<Arc<tokio::sync::Notify>>,
    fail_cookies_set: bool,
    fail_open: bool,
    next_pid: u32,
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            sessions: HashMap::new(),
            silent_ids: Vec::new(),
            opens: Vec::new(),
            closes: Vec::new(),
            live_control_ok: true,
            silent_control_ok: true,
            cookies_to_get: Vec::new(),
            cookies_set: Vec::new(),
            cookie_gate: None,
            fail_cookies_set: false,
            fail_open: false,
            next_pid: 420_000,
        }
    }
}

struct MockRuntime {
    st: Mutex<MockState>,
}

impl MockRuntime {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            st: Mutex::new(MockState::default()),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, MockState> {
        self.st.lock().unwrap_or_else(|p| p.into_inner())
    }
}

fn view_for(id: &str, pid: u32, headless: bool) -> SessionView {
    SessionView {
        window_id: id.to_string(),
        pid,
        port: 0,
        version: "136.0".into(),
        browser: "Chrome".into(),
        user_data_dir: String::new(),
        log_path: String::new(),
        args: Vec::new(),
        started_at: whorl_model::now_millis(),
        headless,
        injection_mode: "extension".into(),
    }
}

impl WindowRuntime for MockRuntime {
    fn name(&self) -> &'static str {
        "mock-bundle"
    }

    fn session(&self, window_id: &str) -> Option<SessionView> {
        self.state().sessions.get(window_id).cloned()
    }

    fn list(&self) -> Vec<SessionView> {
        self.state().sessions.values().cloned().collect()
    }

    fn open<'a>(&'a self, req: OpenRequest) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
        Box::pin(async move {
            let mut s = self.state();
            s.opens.push(req.clone());
            if s.fail_open {
                return Err(RuntimeError::Failed("mock open failed".into()));
            }
            let pid = s.next_pid.max(std::process::id());
            s.next_pid = pid + 1;
            let v = view_for(&req.window.id, pid, req.headless);
            s.sessions.insert(req.window.id.clone(), v.clone());
            s.silent_ids.push(req.window.id.clone());
            Ok(v)
        })
    }

    fn adopt_or_open<'a>(
        &'a self,
        _req: whorl_server::runtime::AdoptRequest,
    ) -> BoxFuture<'a, Result<whorl_server::runtime::AdoptOk, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("unsupported".into())) })
    }

    fn close<'a>(&'a self, window_id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut s = self.state();
            s.closes.push(window_id.to_string());
            s.silent_ids.retain(|id| id != window_id);
            if s.sessions.remove(window_id).is_none() {
                return Err(RuntimeError::WindowNotRunning(format!(
                    "窗口 {window_id} 未在运行"
                )));
            }
            Ok(())
        })
    }

    fn close_owned<'a>(
        &'a self,
        window_id: &'a str,
        _own: RuntimeOwnership,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        self.close(window_id)
    }

    fn verify_session<'a>(
        &'a self,
        _window_id: &'a str,
    ) -> BoxFuture<'a, Result<whorl_launcher::Actual, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("unsupported".into())) })
    }

    fn plan_launch(
        &self,
        _req: whorl_server::runtime::PlanRequest,
    ) -> Result<whorl_server::runtime::PlanView, RuntimeError> {
        Err(RuntimeError::Failed("unsupported".into()))
    }

    fn wait_control_ready<'a>(
        &'a self,
        window_id: &'a str,
        _timeout: std::time::Duration,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let s = self.state();
            let ok = if s.silent_ids.iter().any(|id| id == window_id) {
                s.silent_control_ok
            } else {
                s.live_control_ok
            };
            if ok {
                Ok(())
            } else {
                Err(RuntimeError::Failed("control_unavailable".into()))
            }
        })
    }

    fn cookies_get<'a>(
        &'a self,
        _window_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CookieItem>, RuntimeError>> {
        Box::pin(async move { Ok(self.state().cookies_to_get.clone()) })
    }

    fn cookies_set<'a>(
        &'a self,
        _window_id: &'a str,
        cookie: CookieItem,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let gate = self.state().cookie_gate.take();
            if let Some(gate) = gate {
                gate.notified().await;
            }
            let mut s = self.state();
            if s.fail_cookies_set {
                return Err(RuntimeError::Failed(format!(
                    "write rejected for {}",
                    cookie.value
                )));
            }
            s.cookies_set.push(cookie);
            Ok(())
        })
    }
}

struct Harness {
    app: Arc<App>,
    router: Router,
    key: String,
    runtime: Arc<MockRuntime>,
    _dir: tempfile::TempDir,
}

fn harness() -> Harness {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store open");
    let key = store.ensure_api_key().expect("api key");
    let rt = MockRuntime::new();
    let mut cfg = Config::new(store, key.clone());
    cfg.kernel_path = "/x/chrome".to_string();
    cfg.runtime = Some(rt.clone());
    cfg.preopen_locale_align = false;
    let app = Arc::new(App::new(cfg));
    let router = build_router(app.clone());
    Harness {
        app,
        router,
        key,
        runtime: rt,
        _dir: dir,
    }
}

struct RawResp {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    bytes: Vec<u8>,
    json: Value,
}

impl RawResp {
    fn code(&self) -> u16 {
        self.status.as_u16()
    }
    fn err_code(&self) -> String {
        self.json["error"]["code"]
            .as_str()
            .unwrap_or("")
            .to_string()
    }
    fn header(&self, k: &str) -> String {
        self.headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    }
}

async fn raw_req(
    h: &Harness,
    method: Method,
    uri: &str,
    key: Option<&str>,
    ct: Option<&str>,
    body: Vec<u8>,
) -> RawResp {
    let mut rb = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:52800");
    if let Some(k) = key {
        rb = rb.header(header::AUTHORIZATION, format!("Bearer {k}"));
    }
    if let Some(c) = ct {
        rb = rb.header(header::CONTENT_TYPE, c);
    }
    let req = rb.body(Body::from(body)).expect("request");
    let resp = h.router.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("bytes")
        .to_vec();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    RawResp {
        status,
        headers,
        bytes,
        json,
    }
}

async fn post_json(h: &Harness, uri: &str, body: Value) -> RawResp {
    raw_req(
        h,
        Method::POST,
        uri,
        Some(&h.key),
        Some("application/json"),
        serde_json::to_vec(&body).unwrap(),
    )
    .await
}

async fn export(h: &Harness, id: &str, body: Value) -> RawResp {
    post_json(h, &format!("/windows/{id}/bundle/export"), body).await
}

fn multipart_body(fields: &[(&str, &[u8])], filename: Option<&str>) -> (String, Vec<u8>) {
    let boundary = "----whorlBundleBoundary42";
    let mut out = Vec::new();
    for (name, data) in fields {
        out.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"").as_bytes(),
        );
        if *name == "file" {
            if let Some(fn_name) = filename {
                out.extend_from_slice(format!("; filename=\"{fn_name}\"").as_bytes());
            }
            out.extend_from_slice(b"\r\nContent-Type: application/octet-stream\r\n\r\n");
        } else {
            out.extend_from_slice(b"\r\n\r\n");
        }
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), out)
}

fn cookie(name: &str, expires: Option<f64>, session: Option<bool>) -> CookieItem {
    CookieItem {
        name: name.to_string(),
        value: format!("val-{name}-secret"),
        domain: ".example.com".into(),
        path: "/".into(),
        expires,
        session,
        ..CookieItem::default()
    }
}

fn sample_window(id: &str, name: &str) -> whorl_model::Window {
    let mut w = whorl_model::Window {
        id: id.to_string(),
        name: name.to_string(),
        os_type: "windows".into(),
        timezone: "Asia/Tokyo".into(),
        timezone_manual: true,
        language_view: "ja-JP".into(),
        user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/136.0.0.0 Safari/537.36".into(),
        cookie_sync_switch: true,
        book_sync_switch: true,
        startup_url: "https://example.com/landing".into(),
        seed: 77_777,
        device_tls_error_ignore_switch: true,
        ..whorl_model::Window::default()
    };
    w.validate_in_place().expect("valid sample window");
    w
}

fn sample_proxy() -> whorl_model::Proxy {
    whorl_model::Proxy {
        protocol: "socks5".into(),
        host: "proxy.example.com".into(),
        port: 1080,
        username: "alice".into(),
        password: "proxy-pass".into(),
        remark: "from-bundle".into(),
        ..whorl_model::Proxy::default()
    }
}

fn build_envelope(
    win: &whorl_model::Window,
    proxy: Option<whorl_model::Proxy>,
    cookies: &[CookieItem],
    entries: &[(&str, &[u8])],
    pass: &str,
) -> Vec<u8> {
    let manifest = BundleManifest {
        format: BUNDLE_FORMAT.to_string(),
        version: BUNDLE_MANIFEST_VERSION,
        window: win.clone(),
        proxy,
        types: vec![
            "bookmarks".into(),
            "cookies".into(),
            "history".into(),
            "storage".into(),
        ],
        skipped: Vec::new(),
        skipped_reasons: Default::default(),
        cookie_count: cookies.len(),
        has_browser_data: true,
        generated_at: whorl_server::util::now_rfc3339(),
        source_os: std::env::consts::OS.to_string(),
        note: "test bundle".into(),
    };
    let pdir = tempfile::tempdir().expect("profile dir");
    for (rel, data) in entries {
        let full = pdir.path().join(rel);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, data).unwrap();
    }
    let types = whorl_server::bundle_archive::BUNDLE_TYPES
        .iter()
        .filter(|t| manifest.types.iter().any(|name| name == t.name))
        .collect::<Vec<_>>();
    let (offline, _) =
        whorl_server::bundle_archive::collect_offline_entries(pdir.path(), &types).unwrap();
    let tar_gz = whorl_server::bundle_archive::write_bundle_tar_gz(
        &manifest,
        Some(cookies),
        &offline,
        1_700_000_000,
    )
    .expect("write_bundle_tar_gz");
    encrypt_bundle_with_params(&tar_gz, pass, MIN_M_KIB, MIN_T_COST, MIN_P_COST)
        .expect("encrypt_bundle_with_params")
}

// ---- 纯参数校验 / 路由注册（不依赖 S2 真实实现） ----

#[tokio::test]
async fn legacy_routes_return_404_and_bundle_routes_registered() {
    let h = harness();
    let w = h.app.store.add_window(sample_window("", "w1")).unwrap();
    let r = raw_req(
        &h,
        Method::GET,
        &format!("/windows/{}/export", w.id),
        Some(&h.key),
        None,
        Vec::new(),
    )
    .await;
    assert_eq!(r.code(), 404, "旧 GET export 应已移除");
    let r = raw_req(
        &h,
        Method::POST,
        &format!("/windows/{}/import", w.id),
        Some(&h.key),
        Some("application/json"),
        b"{}".to_vec(),
    )
    .await;
    assert_eq!(r.code(), 404, "旧 POST import 应已移除");

    let table = whorl_server::route_table();
    assert_eq!(table.len(), 82);
    assert!(table.contains(&"POST /windows/{id}/bundle/export".to_string()));
    assert!(table.contains(&"POST /windows/bundle/import".to_string()));
    assert_eq!(whorl_server::IMPLEMENTED_ROUTES.len(), 82);
}

#[tokio::test]
async fn export_requires_auth_404_and_passphrase_validation() {
    let h = harness();
    let w = h
        .app
        .store
        .add_window(sample_window("", "exp-auth"))
        .unwrap();

    let r = raw_req(
        &h,
        Method::POST,
        &format!("/windows/{}/bundle/export", w.id),
        None,
        Some("application/json"),
        format!(r#"{{"passphrase":"{PASS}"}}"#).into_bytes(),
    )
    .await;
    assert_eq!(r.code(), 401);
    assert_eq!(r.err_code(), "unauthorized");

    let r = export(&h, "win_missing_0001", json!({"passphrase": PASS})).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");

    assert_eq!(MIN_PASSPHRASE_CHARS, 8);
    for body in [
        json!({}),
        json!({"passphrase": "short"}),
        json!({"passphrase": "x".repeat(1025)}),
        json!({"passphrase": PASS, "unknownField": 1}),
        json!({"passphrase": 12345}),
    ] {
        let r = export(&h, &w.id, body).await;
        assert_eq!(r.code(), 400, "应拒绝非法参数: {}", r.json);
        assert_eq!(r.err_code(), "invalid", "{}", r.json);
    }
    assert!(h.runtime.state().opens.is_empty(), "校验失败不应启动浏览器");
}

#[tokio::test]
async fn import_auth_passphrase_and_multipart_validation() {
    let h = harness();
    let body = br#"{"path":"/nonexistent/bundle.whorl","passphrase":"short"}"#.to_vec();
    let r = raw_req(
        &h,
        Method::POST,
        "/windows/bundle/import",
        None,
        Some("application/json"),
        body.clone(),
    )
    .await;
    assert_eq!(r.code(), 401);
    assert_eq!(r.err_code(), "unauthorized");

    let r = raw_req(
        &h,
        Method::POST,
        "/windows/bundle/import",
        Some(&h.key),
        Some("application/json"),
        body,
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");

    let (ct, mp) = multipart_body(&[("passphrase", b"short")], Some("x.whorl"));
    let r = raw_req(
        &h,
        Method::POST,
        "/windows/bundle/import",
        Some(&h.key),
        Some(&ct),
        mp,
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");

    let (ct, mp) = multipart_body(
        &[("passphrase", PASS.as_bytes()), ("includeProxy", b"maybe")],
        Some("x.whorl"),
    );
    let r = raw_req(
        &h,
        Method::POST,
        "/windows/bundle/import",
        Some(&h.key),
        Some(&ct),
        mp,
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");
}

// ---- 以下用例走 S2 真实 bundle_crypto / bundle_archive 契约（合并 S2 后全部执行） ----

#[tokio::test]
async fn export_rejects_unknown_type_and_running_without_control() {
    let h = harness();
    let w = h
        .app
        .store
        .add_window(sample_window("", "exp-409"))
        .unwrap();

    let r = export(
        &h,
        &w.id,
        json!({"passphrase": PASS, "types": ["bogus-type"]}),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid");

    {
        let mut s = h.runtime.state();
        s.sessions
            .insert(w.id.clone(), view_for(&w.id, std::process::id(), false));
        s.live_control_ok = false;
    }
    let r = export(&h, &w.id, json!({"passphrase": PASS, "types": ["cookies"]})).await;
    assert_eq!(r.code(), 409, "{}", r.json);
    assert_eq!(r.err_code(), "already_running");
    let st = h.runtime.state();
    assert!(st.opens.is_empty(), "运行中窗口不应再启动临时会话");
    assert!(st.closes.is_empty(), "运行中窗口绝不能被关闭");
}

#[tokio::test]
async fn export_rejects_oversized_offline_file_instead_of_silent_partial_backup() {
    let h = harness();
    let w = h
        .app
        .store
        .add_window(sample_window("", "large-file"))
        .unwrap();
    let dir = whorl_server::runtime::profile_dir(&h.app, &w.id).join("Default/IndexedDB");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("small"), b"small").unwrap();
    std::fs::File::create(dir.join("large"))
        .unwrap()
        .set_len(whorl_server::bundle_archive::MAX_SINGLE_FILE + 1)
        .unwrap();
    let r = export(
        &h,
        &w.id,
        json!({"passphrase": PASS, "types": ["indexeddb"]}),
    )
    .await;
    assert_eq!(r.code(), 413, "{}", r.json);
    assert_eq!(r.err_code(), "too_large");
}

#[tokio::test]
async fn export_stopped_skips_launch_without_cookies_and_launches_silently_with_cookies() {
    let h = harness();
    let mut w = sample_window("", "exp-stopped");
    w.cookie_sync_switch = false;
    let mut w = h.app.store.add_window(w).unwrap();
    let px = h.app.store.add_proxy(sample_proxy()).unwrap();
    w.proxy_id = px.id.clone();
    h.app.store.put_window(w.clone()).unwrap();

    let r = export(
        &h,
        &w.id,
        json!({"passphrase": PASS, "types": ["bookmarks"], "includeProxy": false}),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(r.header("content-type"), "application/octet-stream");
    assert_eq!(r.header("x-whorl-format"), "whorl-bundle-v1");
    assert_eq!(r.header("x-whorl-types"), "bookmarks");
    assert_eq!(r.header("x-whorl-has-proxy"), "false");
    assert!(r.header("content-disposition").contains(".whorl\""));
    assert!(r.bytes.starts_with(b"WHORLBDL"));
    assert!(h.runtime.state().opens.is_empty());
    assert!(h.runtime.state().closes.is_empty());

    h.runtime.state().cookies_to_get = vec![cookie("live", Some(4_000_000_000.0), None)];
    let r = export(
        &h,
        &w.id,
        json!({"passphrase": PASS, "types": ["cookies"], "includeProxy": true}),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(r.header("x-whorl-cookies"), "1");
    assert_eq!(r.header("x-whorl-has-proxy"), "true");
    {
        let st = h.runtime.state();
        assert_eq!(st.opens.len(), 1);
        let req = &st.opens[0];
        assert!(
            req.headless
                && req.enable_control
                && req.suppress_cleanup
                && req.no_activate
                && !req.debug_cdp
        );
        assert!(req.proxy.is_none());
        assert_eq!(req.window.startup_url, "about:blank");
        assert!(
            !req.window.ip_location_pause_switch
                && !req.window.startup_cache_clean_switch
                && !req.window.startup_cookie_clean_switch
                && !req.window.startup_storage_clean_switch
        );
        let route = req.route.as_ref().expect("route");
        assert!(route.no_proxy && route.mode == "direct" && route.proxy_server.is_empty());
        assert_eq!(st.closes, vec![w.id.clone()]);
        assert!(!st.sessions.contains_key(&w.id));
    }
    assert_ne!(h.app.store.get_window(&w.id).unwrap().status, "running");

    // 解密验证 includeProxy=false 时 manifest 不含代理且清 proxy_id，includeProxy=true 时包含。
    let tar = whorl_server::bundle_crypto::decrypt_bundle(&r.bytes, PASS).expect("decrypt");
    let (m_with, ck_with) =
        whorl_server::bundle_archive::read_bundle_manifest(&tar).expect("manifest");
    assert_eq!(ck_with.len(), 1);
    assert!(m_with.proxy.is_some());
    assert_eq!(m_with.window.proxy_id, px.id);
}

#[tokio::test]
async fn export_waits_for_cli_startup_then_rechecks_the_runtime_record() {
    let h = harness();
    let w = h
        .app
        .store
        .add_window(sample_window("", "starting"))
        .unwrap();
    let guard = whorl_launcher::open::lock_profile_io(h.app.home(), &w.id)
        .await
        .unwrap();
    let pending = export(&h, &w.id, json!({"passphrase": PASS, "types": ["history"]}));
    tokio::pin!(pending);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), &mut pending)
            .await
            .is_err()
    );
    whorl_launcher::runtime::put_runtime(
        &h.app.home().to_string_lossy(),
        &whorl_launcher::RuntimeRecord {
            window_id: w.id.clone(),
            pid: i64::from(std::process::id()),
            ..Default::default()
        },
    )
    .unwrap();
    drop(guard);
    let response = pending.await;
    assert_eq!(response.code(), 409, "{}", response.json);
    assert_eq!(response.err_code(), "already_running");
}

#[tokio::test]
async fn export_live_window_rejects_offline_types_but_allows_config() {
    let h = harness();
    let w = h.app.store.add_window(sample_window("", "live")).unwrap();
    h.runtime
        .state()
        .sessions
        .insert(w.id.clone(), view_for(&w.id, std::process::id(), false));
    for body in [
        json!({"passphrase": PASS}),
        json!({"passphrase": PASS, "types": ["history"]}),
        json!({"passphrase": PASS, "types": ["indexeddb", "cookies"]}),
    ] {
        let r = export(&h, &w.id, body).await;
        assert_eq!(r.code(), 409, "{}", r.json);
        assert_eq!(r.err_code(), "already_running");
    }
    let r = export(&h, &w.id, json!({"passphrase": PASS, "types": []})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(r.header("x-whorl-has-browser-data"), "false");
    let st = h.runtime.state();
    assert!(st.opens.is_empty() && st.closes.is_empty());
    assert!(st.sessions.contains_key(&w.id));
}

#[tokio::test]
async fn export_detached_browser_does_not_read_files_or_launch_cookie_session() {
    let h = harness();
    let w = h
        .app
        .store
        .add_window(sample_window("", "detached"))
        .unwrap();
    whorl_launcher::runtime::put_runtime(
        &h.app.home().to_string_lossy(),
        &whorl_launcher::RuntimeRecord {
            window_id: w.id.clone(),
            pid: i64::from(std::process::id()),
            ..Default::default()
        },
    )
    .unwrap();
    for kind in ["storage", "cookies"] {
        let r = export(&h, &w.id, json!({"passphrase": PASS, "types": [kind]})).await;
        assert_eq!(r.code(), 409, "{}", r.json);
        assert_eq!(r.err_code(), "already_running");
    }
    let st = h.runtime.state();
    assert!(st.opens.is_empty() && st.closes.is_empty());
}

#[tokio::test]
async fn export_running_with_control_reads_live_cookies_without_closing() {
    let h = harness();
    let w = h
        .app
        .store
        .add_window(sample_window("", "exp-live"))
        .unwrap();
    {
        let mut s = h.runtime.state();
        s.sessions
            .insert(w.id.clone(), view_for(&w.id, std::process::id(), false));
        s.cookies_to_get = vec![cookie("a", None, Some(true)), cookie("b", None, Some(true))];
    }
    let r = export(&h, &w.id, json!({"passphrase": PASS, "types": ["cookies"]})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(r.header("x-whorl-cookies"), "2");
    let st = h.runtime.state();
    assert!(st.opens.is_empty());
    assert!(st.closes.is_empty());
}

#[tokio::test]
async fn import_empty_or_bad_passphrase_tampered_bundle_and_running_target() {
    let h = harness();
    let src_win = sample_window("win_src_0003", "src");
    let env = build_envelope(&src_win, None, &[cookie("k", None, Some(true))], &[], PASS);
    let dir = tempfile::tempdir().unwrap();
    let fpath = dir.path().join("sec.whorl");
    std::fs::write(&fpath, &env).unwrap();
    let epath = dir.path().join("empty.whorl");
    std::fs::write(&epath, b"").unwrap();

    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": epath.to_string_lossy(), "passphrase": PASS}),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid_bundle");

    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": fpath.to_string_lossy(), "passphrase": "wrong-passphrase-123"}),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_passphrase");

    let mut tampered = env.clone();
    tampered[0] ^= 0xff;
    let tpath = dir.path().join("tampered.whorl");
    std::fs::write(&tpath, &tampered).unwrap();
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": tpath.to_string_lossy(), "passphrase": PASS}),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid_bundle");

    let mut bad_ver = env.clone();
    bad_ver[8] = 99;
    let vpath = dir.path().join("badver.whorl");
    std::fs::write(&vpath, &bad_ver).unwrap();
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": vpath.to_string_lossy(), "passphrase": PASS}),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "invalid_bundle");

    let mut tampered_ct = env.clone();
    let last = tampered_ct.len() - 1;
    tampered_ct[last] ^= 0x55;
    let ct_path = dir.path().join("tampered_ct.whorl");
    std::fs::write(&ct_path, &tampered_ct).unwrap();
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": ct_path.to_string_lossy(), "passphrase": PASS}),
    )
    .await;
    assert_eq!(r.code(), 400);
    assert_eq!(r.err_code(), "bad_passphrase");

    let target = h
        .app
        .store
        .add_window(sample_window("", "running-target"))
        .unwrap();
    h.runtime.state().sessions.insert(
        target.id.clone(),
        view_for(&target.id, std::process::id(), false),
    );
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": fpath.to_string_lossy(), "passphrase": PASS, "targetWindowId": target.id}),
    )
    .await;
    assert_eq!(r.code(), 409);
    assert_eq!(r.err_code(), "already_running");

    let r = post_json(&h, "/windows/bundle/import", json!({"path": fpath.to_string_lossy(), "passphrase": PASS, "targetWindowId": "win_missing_9999"})).await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(h.app.store.list_windows().len(), 1);
}

#[tokio::test]
async fn import_multipart_json_roundtrip_proxy_cookies_and_expiry() {
    let h = harness();
    let src_win = sample_window("win_src_0001", "原窗口名");
    let px = sample_proxy();
    let now_secs = (whorl_model::now_millis() as f64) / 1000.0;
    let cookies = vec![
        cookie("fresh", Some(now_secs + 3600.0), None),
        cookie("sess", None, Some(true)),
        cookie("expired", Some(now_secs - 60.0), None),
    ];
    let envelope = build_envelope(
        &src_win,
        Some(px),
        &cookies,
        &[("Default/Bookmarks", b"{\"roots\":{}}")],
        PASS,
    );

    let (ct, mp) = multipart_body(
        &[
            ("file", &envelope),
            ("passphrase", PASS.as_bytes()),
            ("newName", "新导入窗口".as_bytes()),
            ("includeProxy", b"yes"),
        ],
        Some("bundle.whorl"),
    );
    let r = raw_req(
        &h,
        Method::POST,
        "/windows/bundle/import",
        Some(&h.key),
        Some(&ct),
        mp,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(r.json["ok"], true);
    assert_eq!(r.json["created"], true);
    assert_eq!(r.json["proxyBound"], true);
    assert_eq!(r.json["proxyCreated"], true);
    assert_eq!(r.json["cookies"]["total"], 3);
    assert_eq!(r.json["cookies"]["imported"], 2);
    assert_eq!(r.json["cookies"]["expired"], 1);
    assert_eq!(r.json["cookies"]["failed"], 0);
    assert_eq!(r.json["window"]["name"], "新导入窗口");
    assert_eq!(r.json["window"]["deviceTlsErrorIgnoreSwitch"], false);
    assert_eq!(r.json["window"]["timezone"], "Asia/Tokyo");
    let target_id = r.json["windowId"].as_str().unwrap().to_string();
    assert_ne!(target_id, src_win.id);

    assert_eq!(h.app.store.list_proxies().len(), 1);
    let bm = h
        .app
        .home()
        .join("profiles")
        .join(&target_id)
        .join("Default")
        .join("Bookmarks");
    assert_eq!(std::fs::read(bm).unwrap(), b"{\"roots\":{}}");
    assert!(
        !h.app
            .home()
            .join("profiles")
            .join(&target_id)
            .join("manifest.json")
            .exists()
    );
    {
        let st = h.runtime.state();
        assert_eq!(st.closes.iter().filter(|id| **id == target_id).count(), 1);
        assert!(!st.sessions.contains_key(&target_id));
        let names: Vec<&str> = st.cookies_set.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["fresh", "sess"]);
    }

    unlock_config(&h);
    let target2 = h
        .app
        .store
        .add_window(sample_window("", "已有窗口"))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let fpath = dir.path().join("b.whorl");
    std::fs::write(&fpath, &envelope).unwrap();
    let r = post_json(&h, "/windows/bundle/import", json!({
        "path": fpath.to_string_lossy(), "passphrase": PASS, "targetWindowId": target2.id, "includeProxy": true
    })).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(r.json["created"], false);
    assert_eq!(r.json["proxyCreated"], false);
    assert_eq!(r.json["window"]["name"], "已有窗口");
    assert_eq!(h.app.store.list_proxies().len(), 1);
}

fn unlock_config(h: &Harness) {
    h.app
        .store
        .patch_settings(|s| s.lock_proxy_fingerprint = Some(false))
        .unwrap();
}

#[tokio::test]
async fn import_existing_respects_config_lock_before_modifying_profile() {
    let h = harness();
    let target = h
        .app
        .store
        .add_window(sample_window("", "existing"))
        .unwrap();
    let mut source = target.clone();
    source.seed += 1;
    let bundle = h.app.home().join("locked.whorl");
    std::fs::write(
        &bundle,
        build_envelope(
            &source,
            Some(sample_proxy()),
            &[cookie("blocked", None, Some(true))],
            &[("Default/Bookmarks", b"new")],
            PASS,
        ),
    )
    .unwrap();
    let profile = whorl_server::runtime::profile_dir(&h.app, &target.id);
    for flags in [
        json!({}),
        json!({"includeProxy": false, "restoreConfig": true}),
    ] {
        let mut req = json!({"path": bundle, "passphrase": PASS, "targetWindowId": target.id});
        req.as_object_mut()
            .unwrap()
            .extend(flags.as_object().unwrap().clone());
        let r = post_json(&h, "/windows/bundle/import", req).await;
        assert_eq!(r.code(), 409, "{}", r.json);
        assert_eq!(r.err_code(), "proxy_fingerprint_locked");
        assert!(!profile.exists());
        assert!(h.runtime.state().opens.is_empty());
        assert!(h.app.store.list_proxies().is_empty());
        let saved = h.app.store.get_window(&target.id).unwrap();
        assert_eq!(saved.seed, target.seed);
        assert!(saved.proxy_id.is_empty());
    }
    let px = h.app.store.add_proxy(sample_proxy()).unwrap();
    h.app
        .store
        .patch_window(&target.id, |w| w.proxy_id = px.id.clone())
        .unwrap();
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": bundle, "passphrase": PASS, "targetWindowId": target.id}),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(h.app.store.get_window(&target.id).unwrap().proxy_id, px.id);
}

#[tokio::test]
async fn import_existing_rolls_back_on_concurrent_window_or_proxy_change() {
    let env = build_envelope(
        &sample_window("source", "source"),
        Some(sample_proxy()),
        &[cookie("hold", None, Some(true))],
        &[("Default/Bookmarks", b"new")],
        PASS,
    );
    for change in ["reorder", "delete_proxy", "edit_proxy"] {
        let h = harness();
        unlock_config(&h);
        let mut win = sample_window("", "existing");
        if change != "reorder" {
            win.proxy_id = h.app.store.add_proxy(sample_proxy()).unwrap().id;
        }
        let target = h.app.store.add_window(win).unwrap();
        let profile = whorl_server::runtime::profile_dir(&h.app, &target.id);
        let bookmarks = profile.join("Default/Bookmarks");
        std::fs::create_dir_all(profile.join("Default")).unwrap();
        std::fs::write(&bookmarks, b"old").unwrap();
        let bundle = h.app.home().join("conflict.whorl");
        std::fs::write(&bundle, &env).unwrap();
        let gate = Arc::new(tokio::sync::Notify::new());
        h.runtime.state().cookie_gate = Some(gate.clone());
        let mut pending = Box::pin(post_json(
            &h,
            "/windows/bundle/import",
            json!({"path": bundle, "passphrase": PASS, "targetWindowId": target.id}),
        ));
        tokio::select! {
            _ = &mut pending => panic!("request finished before cookie write"),
            ready = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while h.runtime.state().cookie_gate.is_some() {
                    tokio::task::yield_now().await;
                }
            }) => ready.expect("导入未进入 Cookie 写入阶段"),
        }
        assert_eq!(std::fs::read(&bookmarks).unwrap(), b"new");
        let store = &h.app.store;
        match change {
            "reorder" => {
                // 排序可能只改 seq，不更新 updated_at。
                store.update(|d| d.windows[0].seq += 1).unwrap();
            }
            "delete_proxy" => assert!(store.delete_proxy(&target.proxy_id).unwrap()),
            "edit_proxy" => {
                let mut proxy = store.get_proxy(&target.proxy_id).unwrap();
                proxy.port += 1;
                store.put_proxy(proxy).unwrap();
            }
            _ => unreachable!(),
        }
        let expected = store.get_window(&target.id).unwrap();
        let proxies = store.list_proxies();
        gate.notify_one();
        let r = pending.await;
        assert_eq!(r.code(), 409, "{change}: {}", r.json);
        assert_eq!(r.err_code(), "restore_conflict");
        assert_eq!(store.get_window(&target.id).unwrap(), expected);
        assert_eq!(store.list_proxies(), proxies);
        assert_eq!(std::fs::read(&bookmarks).unwrap(), b"old");
        assert!(h.runtime.state().sessions.is_empty());
    }
}

#[tokio::test]
async fn import_existing_waits_for_cli_startup_and_rechecks_record() {
    let h = harness();
    let target = h
        .app
        .store
        .add_window(sample_window("", "starting"))
        .unwrap();
    let bundle = h.app.home().join("starting.whorl");
    std::fs::write(
        &bundle,
        build_envelope(&target, None, &[], &[("Default/Bookmarks", b"new")], PASS),
    )
    .unwrap();
    let guard = whorl_launcher::open::lock_profile_io(h.app.home(), &target.id)
        .await
        .unwrap();
    let pending = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": bundle, "passphrase": PASS, "targetWindowId": target.id}),
    );
    tokio::pin!(pending);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(200), &mut pending)
            .await
            .is_err()
    );
    whorl_launcher::runtime::put_runtime(
        &h.app.home().to_string_lossy(),
        &whorl_launcher::RuntimeRecord {
            window_id: target.id.clone(),
            pid: i64::from(std::process::id()),
            ..Default::default()
        },
    )
    .unwrap();
    drop(guard);
    let r = pending.await;
    assert_eq!(r.code(), 409, "{}", r.json);
    assert_eq!(r.err_code(), "already_running");
    assert!(!whorl_server::runtime::profile_dir(&h.app, &target.id).exists());
}

#[tokio::test]
async fn import_existing_window_reports_new_then_reused_proxy() {
    let h = harness();
    unlock_config(&h);
    let target = h
        .app
        .store
        .add_window(sample_window("", "existing"))
        .unwrap();
    let env = build_envelope(&target, Some(sample_proxy()), &[], &[], PASS);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new-proxy.whorl");
    std::fs::write(&path, env).unwrap();
    for expected in [true, false] {
        let r = post_json(
            &h,
            "/windows/bundle/import",
            json!({
                "path": path, "passphrase": PASS, "targetWindowId": target.id, "includeProxy": true
            }),
        )
        .await;
        assert_eq!(r.code(), 200, "{}", r.json);
        assert_eq!(r.json["created"], false);
        assert_eq!(r.json["proxyCreated"], expected);
        assert_eq!(r.json["proxyBound"], true);
        assert_eq!(h.app.store.list_proxies().len(), 1);
    }
}

#[tokio::test]
async fn import_restore_config_matches_proxy_and_sanitizes_plugins() {
    let h = harness();
    unlock_config(&h);
    let exist_px = h.app.store.add_proxy(sample_proxy()).unwrap();
    let ext_dir = h.app.home().join("ext-local");
    std::fs::create_dir_all(&ext_dir).unwrap();
    let ext = h
        .app
        .store
        .add_extension(whorl_model::Extension {
            name: "Local Ext".into(),
            path: ext_dir.to_string_lossy().into_owned(),
            enabled: true,
            ..whorl_model::Extension::default()
        })
        .unwrap();

    let mut src_win = sample_window("win_src_0002", "配置源");
    src_win.plugin_id = vec![ext.id.clone(), "../evil".into(), "missing-ext-id".into()];
    src_win.device_tls_error_ignore_switch = true;
    let mut alt_px = sample_proxy();
    alt_px.protocol = "SOCKS5".to_string();
    alt_px.id = "px_should_not_reuse_id".into();
    let env = build_envelope(&src_win, Some(alt_px), &[], &[], PASS);

    let target = h
        .app
        .store
        .add_window(sample_window("", "目标原名"))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let fpath = dir.path().join("cfg.whorl");
    std::fs::write(&fpath, &env).unwrap();

    let r = post_json(&h, "/windows/bundle/import", json!({
        "path": fpath.to_string_lossy(), "passphrase": PASS, "targetWindowId": target.id, "restoreConfig": true
    })).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    let w = h.app.store.get_window(&target.id).unwrap();
    assert_eq!(w.id, target.id);
    assert_eq!(w.name, "目标原名");
    assert_eq!(w.timezone, "Asia/Tokyo");
    assert_eq!(w.seed, 77_777);
    assert!(!w.device_tls_error_ignore_switch);
    assert_eq!(w.proxy_id, exist_px.id);
    assert_eq!(h.app.store.list_proxies().len(), 1);
    assert_eq!(w.plugin_id, vec![ext.id.clone()]);
    assert!(r.json["warnings"].as_array().is_some_and(|a| !a.is_empty()));

    // includeProxy=false：不绑代理、也不写代理
    let target2 = h
        .app
        .store
        .add_window(sample_window("", "不恢复代理"))
        .unwrap();
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({
            "path": fpath.to_string_lossy(), "passphrase": PASS, "targetWindowId": target2.id,
            "restoreConfig": true, "includeProxy": false
        }),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(r.json["proxyBound"], false);
    assert_eq!(h.app.store.list_proxies().len(), 1);
}

#[tokio::test]
async fn import_new_completes_or_rolls_back_after_disconnect() {
    for fail in [false, true] {
        let h = harness();
        let bundle = h.app.home().join("cancel.whorl");
        std::fs::write(
            &bundle,
            build_envelope(
                &sample_window("", "new"),
                Some(sample_proxy()),
                &[cookie("new", None, Some(true))],
                &[("Default/Bookmarks", b"new")],
                PASS,
            ),
        )
        .unwrap();
        let gate = Arc::new(tokio::sync::Notify::new());
        h.runtime.state().cookie_gate = Some(gate.clone());
        h.runtime.state().fail_cookies_set = fail;
        let mut pending = Box::pin(post_json(
            &h,
            "/windows/bundle/import",
            json!({"path": bundle, "passphrase": PASS}),
        ));
        tokio::select! {
            _ = &mut pending => panic!("request finished before cookie write"),
            _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while h.runtime.state().cookie_gate.is_some() {
                    tokio::task::yield_now().await;
                }
            }) => assert!(h.runtime.state().cookie_gate.is_none()),
        }
        let id = h.app.store.list_windows()[0].id.clone();
        let profile = whorl_server::runtime::profile_dir(&h.app, &id);
        drop(pending);
        gate.notify_one();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !h.runtime.state().sessions.is_empty()
                || (fail && (profile.exists() || !h.app.store.list_proxies().is_empty()))
            {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("导入断连后仍应关闭会话并完成提交或回滚");
        assert_eq!(h.app.store.list_windows().is_empty(), fail);
        assert_eq!(h.app.store.list_proxies().is_empty(), fail);
        assert_eq!(profile.join("Default/Bookmarks").exists(), !fail);
        assert_eq!(h.runtime.state().cookies_set.is_empty(), fail);
    }
}

#[tokio::test]
async fn import_existing_keeps_database_files_together() {
    let h = harness();
    let w = h
        .app
        .store
        .add_window(sample_window("", "existing"))
        .unwrap();
    let profile = whorl_server::runtime::profile_dir(&h.app, &w.id).join("Default");
    let leveldb = profile.join("Local Storage/leveldb");
    std::fs::create_dir_all(&leveldb).unwrap();
    for name in [
        "History",
        "History-wal",
        "History-shm",
        "History-journal",
        "Bookmarks",
        "Local Storage/leveldb/CURRENT",
        "Local Storage/leveldb/old.log",
    ] {
        std::fs::write(profile.join(name), b"old").unwrap();
    }
    let path = h.app.home().join("history.whorl");
    let req = json!({"path": path, "passphrase": PASS, "targetWindowId": w.id});
    std::fs::write(
        &path,
        build_envelope(&w, None, &[], &[("Default/History-wal", b"orphan")], PASS),
    )
    .unwrap();
    let r = post_json(&h, "/windows/bundle/import", req.clone()).await;
    assert_eq!(r.code(), 400, "{}", r.json);
    assert_eq!(std::fs::read(profile.join("History-wal")).unwrap(), b"old");
    std::fs::write(
        &path,
        build_envelope(
            &w,
            None,
            &[],
            &[
                ("Default/History", b"new"),
                ("Default/History-wal", b"new wal"),
                ("Default/Local Storage/leveldb/CURRENT", b"MANIFEST-000002"),
                ("Default/Local Storage/leveldb/MANIFEST-000002", b"new"),
            ],
            PASS,
        ),
    )
    .unwrap();
    let r = post_json(&h, "/windows/bundle/import", req).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(std::fs::read(profile.join("History")).unwrap(), b"new");
    assert_eq!(
        std::fs::read(profile.join("History-wal")).unwrap(),
        b"new wal"
    );
    assert!(!profile.join("History-shm").exists());
    assert!(!profile.join("History-journal").exists());
    assert!(!leveldb.join("old.log").exists());
    assert_eq!(std::fs::read(profile.join("Bookmarks")).unwrap(), b"old");
}

#[tokio::test]
async fn import_rolls_back_created_window_and_proxy_when_cookie_session_fails() {
    let h = harness();
    let src_win = sample_window("win_src_0004", "will-rollback");
    let cookies = vec![cookie("c1", None, Some(true))];
    let env = build_envelope(&src_win, Some(sample_proxy()), &cookies, &[], PASS);
    let dir = tempfile::tempdir().unwrap();
    let fpath = dir.path().join("rollback.whorl");
    std::fs::write(&fpath, &env).unwrap();

    h.runtime.state().fail_open = true;
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": fpath.to_string_lossy(), "passphrase": PASS}),
    )
    .await;
    assert_eq!(r.code(), 500);
    assert_eq!(r.err_code(), "open_failed");
    assert_eq!(h.app.store.list_windows().len(), 0);
    assert_eq!(h.app.store.list_proxies().len(), 0);

    h.runtime.state().fail_open = false;
    h.runtime.state().silent_control_ok = false;
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": fpath.to_string_lossy(), "passphrase": PASS}),
    )
    .await;
    assert_eq!(r.code(), 500);
    assert_eq!(r.err_code(), "control_unavailable");
    assert_eq!(h.app.store.list_windows().len(), 0);
    assert_eq!(h.app.store.list_proxies().len(), 0);
    assert!(h.runtime.state().sessions.is_empty());

    h.runtime.state().silent_control_ok = true;
    h.runtime.state().fail_cookies_set = true;
    let r = post_json(
        &h,
        "/windows/bundle/import",
        json!({"path": fpath.to_string_lossy(), "passphrase": PASS}),
    )
    .await;
    assert_eq!(r.code(), 500);
    assert_eq!(r.err_code(), "control_unavailable");
    assert_eq!(h.app.store.list_windows().len(), 0);
    assert!(
        !r.json.to_string().contains("val-c1-secret"),
        "响应绝不泄露 cookie value"
    );
}

#[tokio::test]
async fn import_existing_preserves_profile_on_file_or_cookie_failure_and_allows_retry() {
    let h = harness();
    unlock_config(&h);
    let mut current = sample_window("", "现有窗口");
    current.timezone = "Europe/London".into();
    let current = h.app.store.add_window(current).unwrap();
    let profile = whorl_server::runtime::profile_dir(&h.app, &current.id);
    let bookmarks = profile.join("Default/Bookmarks");
    let local_state = profile.join("Local State");
    std::fs::create_dir_all(&bookmarks).unwrap();
    std::fs::write(&local_state, b"existing local state").unwrap();

    let source = sample_window("win_import_source", "导入来源");
    let env = build_envelope(
        &source,
        Some(sample_proxy()),
        &[cookie("retry", None, Some(true))],
        &[("Default/Bookmarks", b"imported bookmarks")],
        PASS,
    );
    let bundle = h.app.home().join("retry.whorl");
    std::fs::write(&bundle, env).unwrap();
    let request = json!({
        "path": bundle.to_string_lossy(), "passphrase": PASS,
        "targetWindowId": current.id, "restoreConfig": true
    });

    let failed = post_json(&h, "/windows/bundle/import", request.clone()).await;
    assert_eq!(failed.code(), 500, "{}", failed.json);
    assert_eq!(failed.err_code(), "fs_error");
    assert!(bookmarks.is_dir());
    assert!(h.runtime.state().opens.is_empty());
    assert!(h.app.store.list_proxies().is_empty());

    std::fs::remove_dir(&bookmarks).unwrap();
    std::fs::write(&bookmarks, b"existing bookmarks").unwrap();
    h.runtime.state().fail_cookies_set = true;
    let failed = post_json(&h, "/windows/bundle/import", request.clone()).await;
    assert_eq!(failed.code(), 500, "{}", failed.json);
    assert_eq!(failed.err_code(), "control_unavailable");
    assert_eq!(std::fs::read(&bookmarks).unwrap(), b"existing bookmarks");
    assert_eq!(
        std::fs::read(&local_state).unwrap(),
        b"existing local state"
    );
    let failed_target = h.app.store.get_window(&current.id).unwrap();
    assert_eq!(failed_target.timezone, "Europe/London");
    assert!(failed_target.proxy_id.is_empty());
    assert!(h.app.store.list_proxies().is_empty());
    assert!(h.runtime.state().sessions.is_empty());

    h.runtime.state().fail_cookies_set = false;
    let retried = post_json(&h, "/windows/bundle/import", request).await;
    assert_eq!(retried.code(), 200, "{}", retried.json);
    assert_eq!(retried.json["created"], false);
    assert_eq!(retried.json["cookies"]["imported"], 1);
    assert_eq!(std::fs::read(&bookmarks).unwrap(), b"imported bookmarks");
    assert_eq!(
        std::fs::read(&local_state).unwrap(),
        b"existing local state"
    );
    let restored_target = h.app.store.get_window(&current.id).unwrap();
    assert_eq!(restored_target.timezone, source.timezone);
    assert!(!restored_target.proxy_id.is_empty());
    assert_eq!(h.app.store.list_proxies().len(), 1);
    assert_eq!(
        std::fs::read_dir(profile.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
}

#[tokio::test]
async fn export_open_failure_still_closes_and_does_not_mutate_store_status() {
    let h = harness();
    let w = h
        .app
        .store
        .add_window(sample_window("", "exp-openfail"))
        .unwrap();
    h.runtime.state().fail_open = true;
    let r = export(&h, &w.id, json!({"passphrase": PASS, "types": ["cookies"]})).await;
    assert_eq!(r.code(), 500);
    assert_eq!(r.err_code(), "open_failed");
    assert!(h.runtime.state().closes.iter().any(|id| id == &w.id));
    assert_ne!(h.app.store.get_window(&w.id).unwrap().status, "running");
}
