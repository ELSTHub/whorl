//! 测试夹具：临时目录里的真实 `Store` + `App` + `Router`（oneshot 驱动）。
#![allow(dead_code)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use whorl_server::{App, Config, build_router};
use whorl_store::Store;

pub struct TestServer {
    pub app: Arc<App>,
    pub router: Router,
    pub key: String,
    pub dir: tempfile::TempDir,
}

/// 一个响应：状态码 + 响应头 + 原始 body + 解析后的 JSON（非 JSON 为 Null）。
pub struct Resp {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub raw: String,
    pub json: Value,
}

impl Resp {
    pub fn code(&self) -> u16 {
        self.status.as_u16()
    }
    pub fn header(&self, name: &str) -> String {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    }
    pub fn err_code(&self) -> String {
        self.json
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }
    pub fn err_msg(&self) -> String {
        self.json
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }
}

pub fn testdata_dir() -> std::path::PathBuf {
    whorl_golden::testdata_dir(env!("CARGO_MANIFEST_DIR"))
}

fn server() -> TestServer {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store open");
    let key = store.ensure_api_key().expect("api key");
    let mut cfg = Config::new(store, key.clone());
    cfg.kernel_path = "/x/chrome".to_string();
    cfg.preopen_locale_align = false;
    let app = Arc::new(App::new(cfg));
    let router = build_router(app.clone());
    TestServer {
        app,
        router,
        key,
        dir,
    }
}

/// 临时 home + `/x/chrome` 假内核的测试服务。
pub fn new_test_server() -> TestServer {
    server()
}

/// 真实内核夹具：`kernel_path` 走 `resolve_kernel()`（vendor/*/chrome），
/// 且默认 headless 打开，供 `#[ignore]` 的 live 用例使用。
///
/// 与 `new_test_server`（`/x/chrome` 假路径）分开，避免普通用例看到真实内核。
pub fn new_live_server() -> TestServer {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store open");
    let key = store.ensure_api_key().expect("api key");
    // 测试不在桌面弹窗：持久设置钉成 headless，open 的档位解析直接走无头。
    store
        .patch_settings(|st| st.headless = true)
        .expect("set headless");
    let mut cfg = Config::new(store, key.clone());
    cfg.kernel_path = whorl_launcher::kernelpath::resolve_kernel()
        .to_string_lossy()
        .into_owned();
    assert!(
        std::path::Path::new(&cfg.kernel_path).is_file(),
        "未找到真实内核（{}）；先 `whorl kernel install --root vendor`",
        cfg.kernel_path
    );
    let app = Arc::new(App::new(cfg));
    let router = build_router(app.clone());
    TestServer {
        app,
        router,
        key,
        dir,
    }
}

/// 发一个请求。`headers` 是额外头（如 `X-Workspace` / `X-Role`）。
pub async fn send(
    router: &Router,
    method: Method,
    path: &str,
    key: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Resp {
    let mut b = axum::body::Body::empty();
    if let Some(v) = body {
        b = Body::from(serde_json::to_vec(&v).expect("serialize body"));
    }
    send_raw(
        router,
        method,
        path,
        key,
        headers,
        Some(("application/json", b)),
    )
    .await
}

/// 发一个带原始字节 body 的请求。
pub async fn send_raw(
    router: &Router,
    method: Method,
    path: &str,
    key: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<(&str, Body)>,
) -> Resp {
    let mut rb = Request::builder().method(method).uri(path);
    if let Some(k) = key {
        rb = rb.header(header::AUTHORIZATION, format!("Bearer {k}"));
    }
    rb = rb.header(header::HOST, "127.0.0.1:52800");
    for (k, v) in headers {
        rb = rb.header(*k, *v);
    }
    let req = match body {
        Some((ct, b)) => rb.header(header::CONTENT_TYPE, ct).body(b),
        None => rb.body(Body::empty()),
    }
    .expect("build request");
    collect(router.clone().oneshot(req).await.expect("oneshot")).await
}

async fn collect(resp: axum::response::Response) -> Resp {
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let json = serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null);
    Resp {
        status,
        headers,
        raw,
        json,
    }
}

/// Go `do`：带 key、无额外头。
pub async fn do_req(
    s: &TestServer,
    method: &str,
    path: &str,
    key: &str,
    body: Option<Value>,
) -> Resp {
    let m = Method::from_bytes(method.as_bytes()).expect("method");
    send(
        &s.router,
        m,
        path,
        if key.is_empty() { None } else { Some(key) },
        &[],
        body,
    )
    .await
}

/// Go `doH`：带自定义头。
pub async fn do_h(
    s: &TestServer,
    method: &str,
    path: &str,
    key: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Resp {
    let m = Method::from_bytes(method.as_bytes()).expect("method");
    send(
        &s.router,
        m,
        path,
        if key.is_empty() { None } else { Some(key) },
        headers,
        body,
    )
    .await
}

/// 便捷：用服务器自己的 key 发 JSON 请求。
pub async fn call(s: &TestServer, method: &str, path: &str, body: Option<Value>) -> Resp {
    let key = s.key.clone();
    do_req(s, method, path, &key, body).await
}

/// 空 JSON 对象（等价 Go `map[string]any{}`）。
pub fn empty() -> Value {
    json!({})
}

/// 测试中显式关闭「禁止切换代理与指纹」，供原有 CRUD/切换用例使用。
pub fn unlock_proxy_fingerprint(s: &TestServer) {
    s.app
        .store
        .patch_settings(|st| st.lock_proxy_fingerprint = Some(false))
        .expect("unlock proxy/fingerprint");
}
