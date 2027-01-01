//! 运行时四条路由（open / close / args / verify）+ withRuntime 投影的 oneshot 测试。
//!
//! - 默认运行时（`LauncherRuntime` → `whorl-launcher`）覆盖 `/args` 与错误路径；
//! - `NoopRuntime` 覆盖"运行时未接入"的桩行为；
//! - `FakeRuntime` 精确钉住 open 的 500 injection_unavailable / open_failed 分流、
//!   close 幂等与 running 标志、verify 的临时内核收尾与端口归属冲突。

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::Method;
use common::{Resp, new_live_server, new_test_server, send};
use serde_json::{Value, json};
use whorl_launcher::{Actual, RuntimeRecord};
use whorl_model::Window;
use whorl_server::runtime::{
    AdoptOk, BoxFuture, NoopRuntime, OpenRequest, PlanRequest, PlanView, RuntimeError,
    RuntimeOwnership, SessionView, WindowRuntime,
};
use whorl_server::{App, Config, SharedApp, build_router};
use whorl_store::Store;

fn server_with(runtime: Arc<dyn WindowRuntime>) -> (SharedApp, Router, String, tempfile::TempDir) {
    server_with_debug(runtime, false)
}

fn server_with_debug(
    runtime: Arc<dyn WindowRuntime>,
    debug_cdp: bool,
) -> (SharedApp, Router, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store");
    let key = store.ensure_api_key().expect("api key");
    let mut cfg = Config::new(store, key.clone());
    cfg.kernel_path = String::new();
    cfg.runtime = Some(runtime);
    cfg.debug_cdp = debug_cdp;
    cfg.preopen_locale_align = false;
    let app = Arc::new(App::new(cfg));
    let router = build_router(app.clone());
    (app, router, key, dir)
}

async fn create_window(router: &Router, key: &str, name: &str) -> String {
    let r = send(
        router,
        Method::POST,
        "/windows",
        Some(key),
        &[],
        Some(json!({"name": name, "osType": "windows", "count": 1})),
    )
    .await;
    assert_eq!(r.code(), 201, "建窗口: {}", r.raw);
    r.json["id"].as_str().expect("id").to_string()
}

fn view(id: &str, pid: u32, port: u16, mode: &str) -> SessionView {
    SessionView {
        window_id: id.to_string(),
        pid,
        port,
        version: "150.0.7871.186".to_string(),
        browser: "Chrome/150".to_string(),
        user_data_dir: format!("/h/profiles/{id}"),
        log_path: format!("/h/logs/{id}.log"),
        args: vec!["--headless=new".to_string()],
        started_at: whorl_model::now_millis() - 5_000,
        headless: true,
        injection_mode: mode.to_string(),
    }
}

/// 可编程的运行时替身：记下每次调用，按预设脚本返回。
#[derive(Default)]
struct FakeRuntime {
    inner: Mutex<FakeInner>,
}

#[derive(Default)]
struct FakeInner {
    sessions: Vec<SessionView>,
    open_result: Option<Result<SessionView, RuntimeError>>,
    adopt_result: Option<Result<AdoptOk, RuntimeError>>,
    verify_result: Option<Result<Actual, RuntimeError>>,
    close_result: Option<Result<(), RuntimeError>>,
    opens: usize,
    closes: usize,
    adopts: usize,
}

impl FakeRuntime {
    fn with_open(mut self, r: Result<SessionView, RuntimeError>) -> Self {
        self.inner.get_mut().expect("lock").open_result = Some(r);
        self
    }

    fn opens(&self) -> usize {
        self.inner.lock().expect("lock").opens
    }
    fn closes(&self) -> usize {
        self.inner.lock().expect("lock").closes
    }
    fn adopts(&self) -> usize {
        self.inner.lock().expect("lock").adopts
    }
}

impl WindowRuntime for FakeRuntime {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn session(&self, id: &str) -> Option<SessionView> {
        self.inner
            .lock()
            .expect("lock")
            .sessions
            .iter()
            .find(|s| s.window_id == id)
            .cloned()
    }
    fn list(&self) -> Vec<SessionView> {
        self.inner.lock().expect("lock").sessions.clone()
    }
    fn open<'a>(&'a self, _req: OpenRequest) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("lock");
            g.opens += 1;
            let out = match g.open_result.clone() {
                Some(r) => r,
                None => Err(RuntimeError::Failed(
                    "FakeRuntime: 未配置 open 结果".to_string(),
                )),
            };
            // 与真 Manager 同形：open 成功即登记进内存会话表（后续 liveSession / 409 才看得到）。
            if let Ok(s) = &out
                && !g.sessions.iter().any(|x| x.window_id == s.window_id)
            {
                g.sessions.push(s.clone());
            }
            out
        })
    }
    fn adopt_or_open<'a>(
        &'a self,
        _req: whorl_server::runtime::AdoptRequest,
    ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("lock");
            g.adopts += 1;
            match g.adopt_result.clone() {
                Some(r) => r,
                None => Err(RuntimeError::Failed(
                    "FakeRuntime: 未配置 adopt 结果".to_string(),
                )),
            }
        })
    }
    fn close<'a>(&'a self, _id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("lock");
            g.closes += 1;
            match g.close_result.clone() {
                Some(r) => r,
                None => Err(RuntimeError::WindowNotRunning("窗口未在运行".to_string())),
            }
        })
    }
    fn close_owned<'a>(
        &'a self,
        _id: &'a str,
        _own: RuntimeOwnership,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        self.close(_id)
    }
    fn verify_session<'a>(&'a self, _id: &'a str) -> BoxFuture<'a, Result<Actual, RuntimeError>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("lock");
            match g.verify_result.clone() {
                Some(r) => r,
                None => Err(RuntimeError::Failed(
                    "FakeRuntime: 未配置 verify 结果".to_string(),
                )),
            }
        })
    }
    fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
        Err(RuntimeError::Failed("FakeRuntime: 不规划参数".to_string()))
    }
}

// ---- open ----

#[tokio::test]
async fn open_window_missing_is_404_and_viewer_is_403() {
    let s = new_test_server();
    let r = send(
        &s.router,
        Method::POST,
        "/windows/win_nope/open",
        Some(&s.key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), "窗口不存在: win_nope");

    // 角色头不再参与鉴权：带 X-Role: viewer 的写请求仍按正常路径处理（这里是假内核）。
    let id = create_window(&s.router, &s.key, "viewer-open").await;
    let r = send(
        &s.router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&s.key),
        &[("X-Role", "viewer")],
        Some(json!({})),
    )
    .await;
    assert_ne!(r.code(), 403, "{}", r.raw);
}

#[tokio::test]
async fn open_window_bad_body_is_400() {
    let s = new_test_server();
    let id = create_window(&s.router, &s.key, "bad-body").await;
    let r = common::send_raw(
        &s.router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&s.key),
        &[],
        Some(("application/json", axum::body::Body::from("{not json"))),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "bad_request");
    assert!(r.err_msg().starts_with("JSON 解析失败: "));
    // 未知字段拒绝（Go DisallowUnknownFields）
    let r = send(
        &s.router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&s.key),
        &[],
        Some(json!({"bogus": 1})),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "bad_request");
}

#[tokio::test]
async fn open_window_noop_runtime_is_500_open_failed_and_marks_error() {
    let (app, router, key, _dir) = server_with(Arc::new(NoopRuntime));
    let id = create_window(&router, &key, "noop-open").await;
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 500, "{}", r.raw);
    assert_eq!(r.err_code(), "open_failed");
    assert!(r.err_msg().contains("NoopRuntime"), "{}", r.err_msg());
    assert_eq!(
        app.store.get_window(&id).expect("win").status,
        whorl_model::status::ERROR,
        "非注入类失败 → status=error"
    );
    // 不留 runtime 记录
    assert!(whorl_launcher::record_of(&app.home().to_string_lossy(), &id).is_none());
}

#[tokio::test]
async fn open_window_injection_unavailable_is_500_and_resets_idle() {
    let fake = Arc::new(
        FakeRuntime::default().with_open(Err(RuntimeError::InjectionUnavailable(
            "注入不可用，拒绝启动裸指纹浏览器: 预热失败".to_string(),
        ))),
    );
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "inj-unavail").await;
    let _ = app
        .store
        .patch_window(&id, |w| w.status = "running".to_string());
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 500, "{}", r.raw);
    assert_eq!(r.err_code(), "injection_unavailable");
    assert_eq!(r.err_msg(), "注入不可用，拒绝启动裸指纹浏览器: 预热失败");
    assert_eq!(
        app.store.get_window(&id).expect("win").status,
        whorl_model::status::IDLE,
        "注入不可用 → status 打回 idle（不是 error）"
    );
    assert_eq!(fake.opens(), 1);
    assert!(whorl_launcher::record_of(&app.home().to_string_lossy(), &id).is_none());
}

#[tokio::test]
async fn open_window_refuses_none_injection_mode_and_closes() {
    let fake = Arc::new(FakeRuntime::default().with_open(Ok(view(
        "__ID__",
        std::process::id(),
        1,
        "none",
    ))));
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "none-mode").await;
    // 让 Fake 返回的 session 的 window_id 与真实 id 一致
    {
        let mut g = fake.inner.lock().unwrap();
        if let Some(Ok(s)) = g.open_result.as_mut() {
            s.window_id = id.clone();
        }
    }
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 500, "{}", r.raw);
    assert_eq!(r.err_code(), "injection_unavailable");
    assert!(
        r.err_msg().contains("injectionMode=\"none\""),
        "{}",
        r.err_msg()
    );
    assert_eq!(fake.closes(), 1, "兜底闸门必须关掉裸会话");
    assert_eq!(
        app.store.get_window(&id).expect("win").status,
        whorl_model::status::IDLE
    );
}

#[tokio::test]
async fn open_window_headless_setting_skips_css_leak_and_runtime_json_does_not_block_open() {
    let (app, router, key, _dir) = server_with(Arc::new(NoopRuntime));
    let id = create_window(&router, &key, "already").await;
    // store 置 headless=true → 无头档，不判 cssLeak
    app.store
        .patch_settings(|st| st.headless = true)
        .expect("patch_settings");
    // runtime.json 里有指向存活 pid 的记录，但内存无 Session（Noop / CLI --detach 场景）：
    // Go liveSession 只看内存 → open 不撞 409，照常往下走（这里 Noop → 500 open_failed）。
    let rec = RuntimeRecord {
        window_id: id.clone(),
        pid: i64::from(std::process::id()),
        port: 9499,
        injection_mode: "extension".to_string(),
        ..RuntimeRecord::default()
    };
    whorl_launcher::runtime::put_runtime(&app.home().to_string_lossy(), &rec).unwrap();
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 500, "{}", r.raw);
    assert_eq!(r.err_code(), "open_failed");
    assert_ne!(r.err_code(), "already_running");
    // 反向证明：headless=true 档下成功路径不判 cssLeak、headless 字段为 true
    let fake = Arc::new(FakeRuntime::default());
    let (app2, router2, key2, _dir2) = server_with(fake.clone());
    let id2 = create_window(&router2, &key2, "headless-ok").await;
    app2.store
        .patch_settings(|st| st.headless = true)
        .expect("patch_settings");
    {
        let mut g = fake.inner.lock().unwrap();
        g.open_result = Some(Ok(view(&id2, std::process::id(), 9422, "fallback")));
    }
    let r = send(
        &router2,
        Method::POST,
        &format!("/windows/{id2}/open"),
        Some(&key2),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["headless"], true, "{}", r.raw);
    assert!(
        r.json.get("cssLeak").is_none(),
        "headless 档不判 cssLeak: {}",
        r.raw
    );
    assert!(r.json.get("screenConsistency").is_none());
}

#[tokio::test]
async fn open_window_success_returns_runtime_fields() {
    let fake = Arc::new(FakeRuntime::default());
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "open-ok").await;
    {
        let mut g = fake.inner.lock().unwrap();
        g.open_result = Some(Ok(view(&id, std::process::id(), 9411, "extension")));
    }
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({"display": ""})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["windowId"], id);
    assert_eq!(r.json["pid"], std::process::id());
    assert_eq!(r.json["port"], 9411);
    assert_eq!(r.json["version"], "150.0.7871.186");
    // store 的零值 settings.headless=false：
    // - Windows 宿主不需要 display、不回落 → 有头档；
    // - Linux 无头 CI（DISPLAY 为空）→ 按 resolveOpenMode 回落到 headless=true + fallbackReason="display_empty"。
    if cfg!(windows) || r.json["headless"] == false {
        assert_eq!(r.json["headless"], false, "{}", r.raw);
        // 有头档：Windows 优先通过 EnumDisplaySettingsW 读取主屏物理像素；
        // 读得到且几何一致时 known=true / leaks=false 且不报 cssLeak；
        // 读得到但不一致时 cssLeak=true；读不到才退回 "unknown"。
        if r.json["screenConsistency"]["known"] == true {
            if r.json["screenConsistency"]["leaks"] == true {
                assert_eq!(r.json["cssLeak"], true, "{}", r.raw);
                assert_eq!(
                    r.json["cssLeakWarning"],
                    "有头模式屏幕几何与伪装值不一致：CSS @media 可读出真实分辨率",
                    "几何不一致必须给出显式告警字段: {}",
                    r.raw
                );
            } else {
                assert!(
                    r.json.get("cssLeak").is_none(),
                    "几何匹配（known=true, leaks=false）不应报 cssLeak: {}",
                    r.raw
                );
            }
        } else {
            assert_eq!(r.json["cssLeak"], "unknown", "{}", r.raw);
            assert_eq!(
                r.json["cssLeakWarning"],
                "有头模式 display 几何未知，无法确认 CSS @media 是否泄漏真实分辨率",
                "有头 + 几何未知必须给出显式告警字段: {}",
                r.raw
            );
            assert_eq!(r.json["screenConsistency"]["leaks"], false);
        }
    } else {
        assert_eq!(r.json["headless"], true, "{}", r.raw);
        assert_eq!(r.json["fallbackReason"], "display_empty", "{}", r.raw);
        assert!(r.json.get("cssLeak").is_none(), "{}", r.raw);
    }
    assert!(r.json["elapsedMs"].is_i64());
    assert_eq!(r.json["userDataDir"], format!("/h/profiles/{id}"));
    assert_eq!(r.json["logPath"], format!("/h/logs/{id}.log"));
    assert!(
        r.json["network"]["mode"].is_string(),
        "{}",
        r.json["network"]
    );
    assert!(r.json["consistency"]["timezoneAligned"].is_boolean());
    if cfg!(windows) || r.json["headless"] == false {
        assert!(
            r.json.get("fallbackReason").is_none(),
            "有头模式不应回落：{}",
            r.raw
        );
    }
    let w = app.store.get_window(&id).expect("win");
    assert_eq!(w.status, whorl_model::status::RUNNING);
    assert!(w.last_open_at > 0, "lastOpenAt 必须写入");
    // 第二个 open：内存里已有存活会话 → 409 already_running
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "already_running");
}

// ---- close ----

#[tokio::test]
async fn close_window_missing_404_viewer_403() {
    let s = new_test_server();
    let r = do_none(&s.router, &s.key, "/windows/win_nope/close").await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    let id = create_window(&s.router, &s.key, "viewer-close").await;
    let r = send(
        &s.router,
        Method::POST,
        &format!("/windows/{id}/close"),
        Some(&s.key),
        &[("X-Role", "viewer")],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "角色头不再拦截写操作: {}", r.raw);
}

async fn do_none(router: &Router, key: &str, path: &str) -> Resp {
    send(router, Method::POST, path, Some(key), &[], None).await
}

#[tokio::test]
async fn close_window_not_running_is_idempotent_200_with_note() {
    let (app, router, key, _dir) = server_with(Arc::new(NoopRuntime));
    let id = create_window(&router, &key, "close-idem").await;
    let _ = app
        .store
        .patch_window(&id, |w| w.status = "error".to_string());
    let r = do_none(&router, &key, &format!("/windows/{id}/close")).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["closed"], id);
    assert_eq!(r.json["status"], "idle");
    assert_eq!(r.json["running"], false);
    assert!(r.json["elapsedMs"].is_i64());
    let note = r.json["note"].as_str().expect("note");
    assert!(note.contains("未在运行"), "{note}");
    // store 的 status 被强制打回 idle（哪怕是 error / running）
    assert_eq!(
        app.store.get_window(&id).expect("win").status,
        whorl_model::status::IDLE
    );
}

#[tokio::test]
async fn close_window_running_reports_true_and_calls_close_once() {
    // 用一个"存活 pid"的会话：live_session 通过 → running=true。用本进程 pid 只是让它判活。
    let fake = Arc::new(FakeRuntime::default());
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "close-run").await;
    fake.inner
        .lock()
        .unwrap()
        .sessions
        .push(view(&id, std::process::id(), 9433, "fallback"));
    let _ = app
        .store
        .patch_window(&id, |w| w.status = "running".to_string());
    {
        let mut g = fake.inner.lock().unwrap();
        g.close_result = Some(Ok(()));
    }
    let r = do_none(&router, &key, &format!("/windows/{id}/close")).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["running"], true);
    assert!(r.json.get("note").is_none(), "Close 成功不应带 note");
    assert!(fake.closes() >= 1);
    assert_eq!(app.store.get_window(&id).expect("win").status, "idle");
}

#[tokio::test]
async fn failed_close_preserves_running_status_and_blocks_delete() {
    let fake = Arc::new(FakeRuntime::default());
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "close-timeout").await;
    app.store
        .patch_window(&id, |w| w.status = "running".to_string())
        .unwrap();
    {
        let mut g = fake.inner.lock().unwrap();
        g.sessions
            .push(view(&id, std::process::id(), 9433, "fallback"));
        g.close_result = Some(Err(RuntimeError::Failed("仍在运行".into())));
    }
    for (method, path) in [
        (Method::POST, format!("/windows/{id}/close")),
        (Method::DELETE, format!("/windows/{id}")),
    ] {
        let r = send(&router, method, &path, Some(&key), &[], None).await;
        assert_eq!(r.code(), 409, "{}", r.raw);
        assert_eq!(r.err_code(), "close_failed");
        assert_eq!(app.store.get_window(&id).unwrap().status, "running");
    }
}

// ---- args ----

#[tokio::test]
async fn args_window_default_runtime_plans_core_compat_noproxy() {
    let s = new_test_server();
    let id = create_window(&s.router, &s.key, "args-static").await;
    let r = send(
        &s.router,
        Method::GET,
        &format!("/windows/{id}/args?port=9333"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let core = r.json["core"].as_array().expect("core").clone();
    assert!(!core.is_empty());
    let core_s: Vec<String> = core
        .iter()
        .map(|v| v.as_str().expect("arg str").to_string())
        .collect();
    // 生产默认零 CDP：即使传了 port 查询参数也不输出调试端口；也不含自动化/无沙箱自曝 flag。
    assert!(
        !core_s
            .iter()
            .any(|a| a.starts_with("--remote-debugging-port")),
        "生产默认不应输出调试端口: {core_s:?}"
    );
    for bad in [
        "--enable-automation",
        "--no-sandbox",
        "--enable-unsafe-swiftshader",
    ] {
        assert!(
            !core_s.iter().any(|a| a == bad),
            "生产默认不应输出 {bad}: {core_s:?}"
        );
    }
    // 查询参数 ?debug=1 不再能打开调试端口：只有服务配置 debug_cdp 才控制。
    let rd = send(
        &s.router,
        Method::GET,
        &format!("/windows/{id}/args?port=9333&debug=1"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    // 查询参数 ?swiftshader=1 显式透传软渲染开关（默认仍关闭）。
    let rs = send(
        &s.router,
        Method::GET,
        &format!("/windows/{id}/args?swiftshader=1"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(rs.code(), 200, "{}", rs.raw);
    assert!(
        rs.json["core"]
            .as_array()
            .expect("core")
            .iter()
            .any(|v| v.as_str() == Some("--enable-unsafe-swiftshader")),
        "显式 ?swiftshader=1 应输出 --enable-unsafe-swiftshader: {}",
        rs.json["core"]
    );
    assert_eq!(rd.code(), 200, "{}", rd.raw);
    let dbg_s: Vec<String> = rd.json["core"]
        .as_array()
        .expect("debug core")
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    for bad in [
        "--remote-debugging-port=9333",
        "--remote-allow-origins=http://127.0.0.1:9333",
    ] {
        assert!(
            !dbg_s.iter().any(|a| a == bad),
            "?debug=1 不得打开调试端口（{bad}）: {dbg_s:?}"
        );
    }
    assert!(
        !dbg_s
            .iter()
            .any(|a| a.starts_with("--remote-debugging-port")),
        "?debug=1 不得输出任何调试端口参数: {dbg_s:?}"
    );
    assert!(core_s.iter().any(|a| a == "--headless=new"));
    assert!(core_s.iter().any(|a| a.starts_with("--window-size=")));
    // 默认 flavor 是 aliasmode-chromium：时区走 --fingerprint-timezone，locale 走 --fingerprint-locale。
    assert!(
        core_s
            .iter()
            .any(|a| a.starts_with("--fingerprint-timezone="))
            || core_s.iter().any(|a| a.starts_with("--timezone=")),
        "缺少时区参数: {core_s:?}"
    );
    assert!(
        core_s
            .iter()
            .any(|a| a.starts_with("--fingerprint-locale="))
    );
    assert!(core_s.iter().any(|a| a.starts_with("--user-data-dir=")));
    assert_eq!(r.json["windowId"], id);
    // explain 与 core 一一对应（name/note/live 字段）
    let explain = r.json["explain"].as_array().expect("explain");
    assert_eq!(explain.len(), core_s.len());
    assert!(explain[0]["name"].is_string());
    assert!(explain[0]["note"].is_string());
    assert!(explain[0]["live"].is_boolean());
    // env 非空且含 TZ=
    let env = r.json["env"].as_array().expect("env");
    assert!(
        env.iter()
            .any(|v| v.as_str().unwrap_or("").starts_with("TZ="))
    );
    // compat / coreNoProxy 保留兼容结构（Args / Env / Opts / Profile / ExtDir）
    for key in ["compat", "coreNoProxy"] {
        for f in ["Args", "Env", "Opts", "Profile", "ExtDir"] {
            assert!(
                r.json[key].get(f).is_some(),
                "{key} 缺 {f}: {}",
                r.json[key]
            );
        }
    }
    assert_eq!(
        r.json["compat"]["Args"],
        r.json["core"]
            .as_array()
            .map(|a| serde_json::Value::Array(a.clone()))
            .unwrap_or(Value::Null)
    );
    assert!(r.json["coreNoProxy"]["Opts"]["Route"].is_null());
    assert_eq!(r.json["coreNoProxy"]["Opts"]["Port"], 9333);
    assert!(r.json["proxy"].is_null());
    assert_eq!(r.json["network"]["mode"], "system");
    // 缺省 port → 0 → 不输出 remote-debugging-port
    let r = send(
        &s.router,
        Method::GET,
        &format!("/windows/{id}/args"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200);
    let core2: Vec<String> = r.json["core"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        !core2
            .iter()
            .any(|a| a.starts_with("--remote-debugging-port"))
    );
    // headless=false → 不输出 --headless=new
    let r = send(
        &s.router,
        Method::GET,
        &format!("/windows/{id}/args?headless=false"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200);
    let core3: Vec<String> = r.json["core"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        !core3.iter().any(|a| a == "--headless=new"),
        "headless=false 不应带 --headless=new"
    );
}

#[tokio::test]
async fn args_window_debug_cdp_is_controlled_only_by_server_config() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store");
    let key = store.ensure_api_key().expect("api key");
    let mut cfg = Config::new(store, key.clone());
    cfg.kernel_path = String::new();
    cfg.debug_cdp = true;
    cfg.preopen_locale_align = false;
    let app = Arc::new(App::new(cfg));
    let router = build_router(app);
    let id = create_window(&router, &key, "args-debug-on").await;
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/args?port=9333"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let core: Vec<String> = r.json["core"]
        .as_array()
        .expect("core")
        .iter()
        .map(|v| v.as_str().expect("arg str").to_string())
        .collect();
    assert!(
        core.iter().any(|a| a == "--remote-debugging-port=9333"),
        "服务配置 debug_cdp=true 时 /args 应输出调试端口: {core:?}"
    );
    assert!(
        core.iter()
            .any(|a| a == "--remote-allow-origins=http://127.0.0.1:9333"),
        "服务配置 debug_cdp=true 时应输出本机限定 origin: {core:?}"
    );
}

#[tokio::test]
async fn args_window_includes_injection_extension_written_to_profile() {
    let s = new_test_server();
    let id = create_window(&s.router, &s.key, "args-ext").await;
    let ext_dir = s
        .app
        .home()
        .join("profiles")
        .join(&id)
        .join("whorl-inject-ext");
    std::fs::create_dir_all(&ext_dir).unwrap();
    std::fs::write(
        ext_dir.join("manifest.json"),
        r#"{"manifest_version":3,"name":"WhorlInject","version":"1.0","content_scripts":[{"matches":["<all_urls>"],"js":["inject.js"],"run_at":"document_start"}]}"#,
    )
    .unwrap();
    std::fs::write(ext_dir.join("inject.js"), "/*x*/").unwrap();
    let r = send(
        &s.router,
        Method::GET,
        &format!("/windows/{id}/args?port=9301"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let core: Vec<String> = r.json["core"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap_or("").to_string())
        .collect();
    let load = core
        .iter()
        .find_map(|a| a.strip_prefix("--load-extension="))
        .unwrap_or_else(|| {
            panic!("profile 里已有扩展目录，/args 仍不体现 --load-extension: {core:?}")
        });
    assert!(load.contains("whorl-inject-ext"), "{load}");
    assert!(
        !core
            .iter()
            .any(|a| a == "--disable-extensions-except"
                || a.starts_with("--disable-extensions-except=")),
        "/args 不得输出 --disable-extensions-except: {core:?}"
    );
    // 无代理对照与 core 用同一注入扩展
    let noproxy: Vec<String> = r.json["coreNoProxy"]["Args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        noproxy
            .iter()
            .any(|a| a == &format!("--load-extension={load}")
                || a == &format!("--load-extension={load}"))
    );
}

#[tokio::test]
async fn args_window_missing_404_and_noop_500() {
    let s = new_test_server();
    let r = send(
        &s.router,
        Method::GET,
        "/windows/win_nope/args",
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
    assert_eq!(r.err_msg(), "窗口不存在: win_nope");

    let (app, router, key, _dir) = server_with(Arc::new(NoopRuntime));
    let id = create_window(&router, &key, "args-noop").await;
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/args"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 500, "{}", r.raw);
    assert_eq!(r.err_code(), "open_failed");
    let _ = app;
}

// ---- verify ----

#[tokio::test]
async fn verify_window_missing_404() {
    let s = new_test_server();
    let r = send(
        &s.router,
        Method::GET,
        "/windows/win_nope/verify",
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 404);
    assert_eq!(r.err_code(), "not_found");
}

#[tokio::test]
async fn verify_window_lock_held_is_409_with_retry_after_and_per_window() {
    let s = new_test_server();
    let a = create_window(&s.router, &s.key, "cv-a").await;
    let b = create_window(&s.router, &s.key, "cv-b").await;
    let guard = s.app.verify_locks().try_lock(&a).expect("首次取锁应成功");
    let r = send(
        &s.router,
        Method::GET,
        &format!("/windows/{a}/verify"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "verify_in_progress");
    assert_eq!(r.header("retry-after"), "1");
    assert!(r.err_msg().contains("verify 正在进行"), "{}", r.err_msg());
    // 另一窗口不被 A 的锁挡住（锁粒度 = windowId）：非 verify_in_progress（默认零 CDP 未运行 → 409 cdp_unavailable）
    let r = send(
        &s.router,
        Method::GET,
        &format!("/windows/{b}/verify"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_ne!(
        r.err_code(),
        "verify_in_progress",
        "B 被 A 的锁挡住了: {}",
        r.raw
    );
    assert_eq!(r.err_code(), "cdp_unavailable");
    // 释放后 A 不再 409 verify_in_progress（未运行窗口在非调试模式直接 409 cdp_unavailable）
    drop(guard);
    let r = send(
        &s.router,
        Method::GET,
        &format!("/windows/{a}/verify"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_ne!(
        r.err_code(),
        "verify_in_progress",
        "锁释放后不应再占锁: {}",
        r.raw
    );
}

#[tokio::test]
async fn verify_window_ephemeral_session_runs_compare_and_closes() {
    let fake = Arc::new(FakeRuntime::default());
    let (app, router, key, _dir) = server_with_debug(fake.clone(), true);
    let id = create_window(&router, &key, "verify-ok").await;
    let mut actual = Actual::default();
    actual
        .values
        .insert("navigator.platform".to_string(), json!("Win32"));
    {
        let mut g = fake.inner.lock().unwrap();
        g.open_result = Some(Ok(view(&id, std::process::id(), 9455, "extension")));
        g.verify_result = Some(Ok(actual));
        g.close_result = Some(Ok(()));
    }
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["windowId"], id);
    assert_eq!(r.json["pid"], std::process::id());
    assert_eq!(r.json["port"], 9455);
    assert_eq!(r.json["ephemeral"], true, "临时起的实例必须标记 ephemeral");
    let rows = r.json["rows"].as_array().expect("rows");
    assert!(!rows.is_empty());
    let total = r.json["total"].as_u64().expect("total");
    let fail = r.json["fail"].as_u64().expect("fail");
    assert_eq!(r.json["hardFail"].as_u64(), Some(fail));
    assert!(total >= fail);
    let sum = &r.json["summary"];
    for k in ["rowsTotal", "hardTotal", "hardPass", "fail", "info"] {
        assert!(sum.get(k).is_some(), "summary 缺 {k}: {sum}");
    }
    assert_eq!(sum["rowsTotal"].as_u64(), Some(rows.len() as u64));
    assert!(
        r.json["warnings"].is_array(),
        "warnings 必须是数组而非 null"
    );
    assert_eq!(r.json["actual"]["values"]["navigator.platform"], "Win32");
    assert_eq!(r.json["network"]["mode"], "system");
    assert!(r.json["elapsed"].is_i64());
    assert_eq!(fake.opens(), 1);
    assert_eq!(fake.closes(), 1, "临时内核读完必须关掉（不留进程）");
    // ephemeral 关闭后 store 状态仍保持原样（verify 不改 status）
    let _ = app;
}

#[tokio::test]
async fn verify_window_reuses_running_session_and_does_not_close() {
    let fake = Arc::new(FakeRuntime::default());
    let (_app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "verify-live").await;
    {
        let mut g = fake.inner.lock().unwrap();
        g.sessions
            .push(view(&id, std::process::id(), 9456, "fallback"));
        g.verify_result = Some(Ok(Actual::default()));
    }
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ephemeral"], false);
    assert_eq!(fake.opens(), 0, "已在跑就直接读，不新起");
    assert_eq!(fake.closes(), 0, "复用别人的会话绝不关");
}

#[tokio::test]
async fn verify_window_port_owner_mismatch_is_409() {
    let fake = Arc::new(FakeRuntime::default());
    let (_app, router, key, _dir) = server_with_debug(fake.clone(), true);
    let id = create_window(&router, &key, "verify-mismatch").await;
    {
        let mut g = fake.inner.lock().unwrap();
        g.open_result = Some(Ok(view(&id, std::process::id(), 9457, "extension")));
        g.verify_result = Some(Err(RuntimeError::PortOwnerMismatch {
            port: 9457,
            expected: 4242,
            actual: 7777,
        }));
        g.close_result = Some(Ok(()));
    }
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "port_owner_mismatch");
    assert!(r.err_msg().contains("监听者是 pid 7777"), "{}", r.err_msg());
    assert_eq!(fake.closes(), 1, "即使读回失败也要收尾临时内核");
}

#[tokio::test]
async fn verify_window_adopt_path_owned_false_is_not_closed() {
    let fake = Arc::new(FakeRuntime::default());
    let (_app, router, key, _dir) = server_with_debug(fake.clone(), true);
    let id = create_window(&router, &key, "verify-adopt").await;
    {
        let mut g = fake.inner.lock().unwrap();
        g.adopt_result = Some(Ok((
            view(&id, std::process::id(), 9458, "extension"),
            RuntimeOwnership {
                owned: false,
                pid: std::process::id(),
            },
            None,
        )));
        g.verify_result = Some(Ok(Actual::default()));
    }
    // 有 runtime.json 记录（cli --detach / 重启接管前）→ 走 AdoptOrOpen，而不是直接 Open
    let rec = RuntimeRecord {
        window_id: id.clone(),
        pid: 424242,
        port: 9458,
        ..RuntimeRecord::default()
    };
    whorl_launcher::runtime::put_runtime(&_app.home().to_string_lossy(), &rec).unwrap();
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ephemeral"], false, "接管来的会话不是临时内核");
    assert_eq!(fake.adopts(), 1);
    assert_eq!(fake.opens(), 0, "有记录但内存无 session：先认领，不新起");
    assert_eq!(fake.closes(), 0, "owned=false 绝不关");
    // 认领失败：端口归属不符 → 409 port_owner_mismatch（不新建第二个内核）
    let id2 = create_window(&router, &key, "verify-adopt-fail").await;
    {
        let mut g = fake.inner.lock().unwrap();
        g.adopt_result = Some(Err(RuntimeError::PortOwnerMismatch {
            port: 9459,
            expected: 1,
            actual: 2,
        }));
    }
    let rec2 = RuntimeRecord {
        window_id: id2.clone(),
        pid: 515151,
        port: 9459,
        ..RuntimeRecord::default()
    };
    whorl_launcher::runtime::put_runtime(&_app.home().to_string_lossy(), &rec2).unwrap();
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id2}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "port_owner_mismatch");
    assert_eq!(fake.opens(), 0);
}

#[tokio::test]
async fn verify_window_noop_runtime_is_500_open_failed() {
    // 非调试模式：未运行窗口直接 409 cdp_unavailable，不触碰运行时。
    let (app, router, key, _dir) = server_with(Arc::new(NoopRuntime));
    let id = create_window(&router, &key, "verify-noop").await;
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "cdp_unavailable");
    drop(router);
    drop(app);

    // 调试模式允许临时起核：NoopRuntime → 500 open_failed，锁释放后再次仍是 500。
    let (app, router, key, _dir) = server_with_debug(Arc::new(NoopRuntime), true);
    let id = create_window(&router, &key, "verify-noop").await;
    for _ in 0..2 {
        let r = send(
            &router,
            Method::GET,
            &format!("/windows/{id}/verify"),
            Some(&key),
            &[],
            None,
        )
        .await;
        assert_eq!(r.code(), 500, "{}", r.raw);
        assert_eq!(r.err_code(), "open_failed");
    }
    let _ = app;
}

// ---- withRuntime 投影 / health.running / delete 前先 Close ----

#[tokio::test]
async fn with_runtime_projects_running_port_injection_mode_from_runtime_json() {
    let (app, router, key, _dir) = server_with(Arc::new(NoopRuntime));
    let id = create_window(&router, &key, "proj").await;
    let home = app.home().to_string_lossy().into_owned();
    // 未运行：idle + running false + 无 port/injectionMode
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.json["running"], false);
    assert_eq!(r.json["status"], "idle");
    assert!(r.json.get("port").is_none());
    assert!(r.json.get("injectionMode").is_none());
    assert!(r.json.get("injectionLost").is_none());
    // 写入指向存活进程（本进程 pid）的 runtime.json → running + port + injectionMode
    let rec = RuntimeRecord {
        window_id: id.clone(),
        pid: i64::from(std::process::id()),
        port: 9477,
        injection_mode: "fallback".to_string(),
        injection_lost: true,
        ..RuntimeRecord::default()
    };
    whorl_launcher::runtime::put_runtime(&home, &rec).unwrap();
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.json["running"], true, "{}", r.raw);
    assert_eq!(r.json["status"], "running");
    assert_eq!(r.json["port"], 9477);
    assert_eq!(r.json["injectionMode"], "fallback");
    assert_eq!(r.json["injectionLost"], true);
    let _ = app
        .store
        .patch_window(&id, |w| w.status = "idle".to_string());
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.json["running"], true);
    assert_eq!(
        r.json["status"], "running",
        "以 pid 验活为准，不看 store 的脏 idle"
    );
    // 列表也带同样运行态
    let r = send(&router, Method::GET, "/windows", Some(&key), &[], None).await;
    let item = r.json["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == id.as_str())
        .expect("item");
    assert_eq!(item["running"], true);
    assert_eq!(item["port"], 9477);
    // 记录换成死 pid → 回退 idle，不报 port
    let dead = RuntimeRecord {
        window_id: id.clone(),
        pid: 999_999_998,
        port: 9477,
        injection_mode: "extension".to_string(),
        ..RuntimeRecord::default()
    };
    whorl_launcher::runtime::put_runtime(&home, &dead).unwrap();
    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.json["running"], false);
    assert_eq!(r.json["status"], "idle");
    assert!(r.json.get("port").is_none());
    assert!(r.json.get("injectionMode").is_none());
    assert!(r.json.get("injectionLost").is_none());
    // /health 已收敛为 {"ok": true}，不暴露运行实例数。
    let h = send(&router, Method::GET, "/health", None, &[], None).await;
    assert_eq!(h.json, json!({"ok": true}));
}

#[tokio::test]
async fn health_is_minimal_and_delete_closes_running_window_first() {
    let fake = Arc::new(FakeRuntime::default());
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "h-run").await;
    fake.inner
        .lock()
        .unwrap()
        .sessions
        .push(view(&id, std::process::id(), 9488, "extension"));
    let h = send(&router, Method::GET, "/health", None, &[], None).await;
    assert_eq!(h.json, json!({"ok": true}));
    assert_eq!(h.header("x-content-type-options"), "nosniff");
    assert_eq!(h.header("referrer-policy"), "no-referrer");
    {
        let mut g = fake.inner.lock().unwrap();
        g.close_result = Some(Ok(()));
    }
    let r = send(
        &router,
        Method::DELETE,
        &format!("/windows/{id}"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["deleted"], id);
    assert!(fake.closes() >= 1, "DELETE 运行中的窗口必须先 Close");
    let _ = app;
}

#[tokio::test]
async fn update_window_running_flags_needs_restart() {
    let fake = Arc::new(FakeRuntime::default());
    let (_app, router, key, _dir) = server_with(fake.clone());
    _app.store
        .patch_settings(|st| st.lock_proxy_fingerprint = Some(false))
        .unwrap();
    let id = create_window(&router, &key, "restart").await;
    fake.inner
        .lock()
        .unwrap()
        .sessions
        .push(view(&id, std::process::id(), 9489, "extension"));
    // 未运行（另一窗口）不报 needsRestart
    let other = create_window(&router, &key, "restart-idle").await;
    let r = send(
        &router,
        Method::PUT,
        &format!("/windows/{other}"),
        Some(&key),
        &[],
        Some(json!({"timezone": "Asia/Tokyo", "remark": "x"})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(r.json.get("needsRestart").is_none());
    // 运行中改启动字段 → needsRestart + changedFields（排序）+ restartHint
    let r = send(
        &router,
        Method::PUT,
        &format!("/windows/{id}"),
        Some(&key),
        &[],
        Some(json!({"remark": "只改备注", "seed": 42})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["needsRestart"], true, "{}", r.raw);
    let changed: Vec<String> = r.json["changedFields"]
        .as_array()
        .expect("changedFields")
        .iter()
        .map(|v| v.as_str().unwrap_or("").to_string())
        .collect();
    assert_eq!(changed, vec!["seed".to_string()]);
    assert!(
        r.json["restartHint"]
            .as_str()
            .unwrap_or("")
            .contains("POST /windows/{id}/close → /open")
    );
    // 只改 remark → 不报
    let r = send(
        &router,
        Method::PUT,
        &format!("/windows/{id}"),
        Some(&key),
        &[],
        Some(json!({"remark": "仅备注"})),
    )
    .await;
    assert_eq!(r.code(), 200);
    assert!(r.json.get("needsRestart").is_none());
}

#[tokio::test]
async fn auto_open_spawns_background_open_per_created_window() {
    // 用一个记录 open 调用的替身：autoOpen 必须异步触发（不阻塞 201），且每个窗口一次。
    struct CountingRuntime {
        opens: AtomicUsize,
    }
    impl WindowRuntime for CountingRuntime {
        fn name(&self) -> &'static str {
            "counting"
        }
        fn session(&self, _id: &str) -> Option<SessionView> {
            None
        }
        fn list(&self) -> Vec<SessionView> {
            Vec::new()
        }
        fn open<'a>(
            &'a self,
            _req: OpenRequest,
        ) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
            self.opens.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Err(RuntimeError::Failed("测试替身：不真起".to_string())) })
        }
        fn adopt_or_open<'a>(
            &'a self,
            _req: whorl_server::runtime::AdoptRequest,
        ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
            Box::pin(async { Err(RuntimeError::Failed("n/a".to_string())) })
        }
        fn close<'a>(&'a self, _id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
            Box::pin(async { Err(RuntimeError::WindowNotRunning("no".to_string())) })
        }
        fn close_owned<'a>(
            &'a self,
            id: &'a str,
            _own: RuntimeOwnership,
        ) -> BoxFuture<'a, Result<(), RuntimeError>> {
            self.close(id)
        }
        fn verify_session<'a>(
            &'a self,
            _id: &'a str,
        ) -> BoxFuture<'a, Result<Actual, RuntimeError>> {
            Box::pin(async { Err(RuntimeError::Failed("n/a".to_string())) })
        }
        fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
            Err(RuntimeError::Failed("n/a".to_string()))
        }
    }
    let rt = Arc::new(CountingRuntime {
        opens: AtomicUsize::new(0),
    });
    let (app, router, key, _dir) = server_with(rt.clone());
    let r = send(
        &router,
        Method::POST,
        "/windows",
        Some(&key),
        &[],
        Some(json!({"name": "auto", "osType": "windows", "count": 2, "autoOpen": true})),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    // 等后台任务跑完（替身立即返回）
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while rt.opens.load(Ordering::SeqCst) < 2 && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        rt.opens.load(Ordering::SeqCst),
        2,
        "autoOpen：每个新建窗口起一个后台 open"
    );
    // 失败不把 status 弄成 running
    for it in r.json["items"].as_array().unwrap() {
        let id = it["id"].as_str().unwrap();
        let st = app
            .store
            .get_window(id)
            .map(|w| w.status)
            .unwrap_or_default();
        assert_ne!(st, whorl_model::status::RUNNING);
    }
    // 不开 autoOpen：不触发
    let before = rt.opens.load(Ordering::SeqCst);
    let r = send(
        &router,
        Method::POST,
        "/windows",
        Some(&key),
        &[],
        Some(json!({"name": "manual", "osType": "windows", "count": 1})),
    )
    .await;
    assert_eq!(r.code(), 201);
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    assert_eq!(rt.opens.load(Ordering::SeqCst), before);
    let _: Option<&Window> = None;
}

// ---- P0 代理 / 网络 / IP 保护与 /args 脱敏 ----

fn fake_ok_open(id: &str, port: u16) -> Arc<FakeRuntime> {
    Arc::new(FakeRuntime::default().with_open(Ok(view(id, std::process::id(), port, "extension"))))
}

#[tokio::test]
async fn open_and_verify_with_dangling_proxy_id_are_400_invalid_proxy() {
    let fake = fake_ok_open("dangling", 9451);
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "dangling-proxy").await;
    app.store
        .patch_window(&id, |w| w.proxy_id = "px_dangling_missing".to_string())
        .expect("patch_window");

    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 400, "{}", r.raw);
    assert_eq!(r.err_code(), "invalid_proxy", "{}", r.raw);
    assert!(
        r.err_msg().contains("px_dangling_missing") && r.err_msg().contains("拒绝无代理启动"),
        "{}",
        r.err_msg()
    );
    assert_eq!(fake.opens(), 0, "悬空 proxyId 绝不调用 runtime.open");

    let v = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(v.code(), 400, "{}", v.raw);
    assert_eq!(v.err_code(), "invalid_proxy", "{}", v.raw);
    assert_eq!(fake.opens(), 0, "verify 同样拒绝悬空 proxyId");
}

#[tokio::test]
async fn open_and_verify_with_relay_network_error_refuse_to_start() {
    let fake = fake_ok_open("relay-err", 9452);
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "relay-net-err").await;
    app.store
        .put_network(whorl_model::NetworkState {
            mode: whorl_model::network::RELAY.to_string(),
            relay: whorl_model::Relay {
                host: String::new(),
                port: 0,
                protocol: "socks5".to_string(),
                ..whorl_model::Relay::default()
            },
            updated_at: String::new(),
        })
        .expect("put_network");

    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 500, "{}", r.raw);
    assert_eq!(r.err_code(), "open_failed", "{}", r.raw);
    assert!(r.err_msg().contains("网络链路未就绪"), "{}", r.err_msg());
    assert_eq!(fake.opens(), 0, "网络链路未就绪绝不调用 runtime.open");
    assert_eq!(
        app.store.get_window(&id).expect("win").status,
        whorl_model::status::ERROR,
        "open 路径网络失败走 open_failure 置 status=error"
    );

    let v = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    // 非调试模式下未运行窗口先被零 CDP 闸门拦截为 409，不发起链路/起核。
    assert_eq!(v.code(), 409, "{}", v.raw);
    assert_eq!(v.err_code(), "cdp_unavailable");

    // 调试模式允许临时起核时，verify 同样执行网络链路 fail-closed 检查。
    let (app_dbg, router_dbg, key_dbg, _dir_dbg) = server_with_debug(fake.clone(), true);
    app_dbg
        .store
        .put_network(whorl_model::NetworkState {
            mode: whorl_model::network::RELAY.to_string(),
            relay: whorl_model::Relay {
                host: String::new(),
                port: 0,
                protocol: "socks5".to_string(),
                ..whorl_model::Relay::default()
            },
            updated_at: String::new(),
        })
        .expect("put_network");
    let id_dbg = create_window(&router_dbg, &key_dbg, "relay-verify").await;
    let v = send(
        &router_dbg,
        Method::GET,
        &format!("/windows/{id_dbg}/verify"),
        Some(&key_dbg),
        &[],
        None,
    )
    .await;
    assert_eq!(v.code(), 500, "{}", v.raw);
    assert_eq!(v.err_code(), "open_failed", "{}", v.raw);
    assert!(v.err_msg().contains("网络链路未就绪"), "{}", v.err_msg());
    assert_eq!(fake.opens(), 0);
}

#[tokio::test]
async fn verify_ephemeral_ip_location_pause_gate_blocks_before_open() {
    // debug_cdp=true 时 verify 新建临时内核前也必须跑 ipLocationPauseSwitch 闸门。
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let dead_port = l.local_addr().expect("local_addr").port();
    drop(l);

    let fake = fake_ok_open("verify-pause-dead", 9461);
    let (app, router, key, _dir) = server_with_debug(fake.clone(), true);
    let px = app
        .store
        .add_proxy(whorl_model::Proxy {
            protocol: "http".to_string(),
            host: "127.0.0.1".to_string(),
            port: i64::from(dead_port),
            ..whorl_model::Proxy::default()
        })
        .expect("add_proxy");
    let id = create_window(&router, &key, "verify-pause-dead").await;
    app.store
        .patch_window(&id, |w| {
            w.proxy_id = px.id.clone();
            w.ip_location_pause_switch = true;
        })
        .expect("patch_window");

    let r = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 500, "{}", r.raw);
    assert!(
        r.err_msg().contains("出口归属地探测失败，已暂停打开"),
        "{}",
        r.err_msg()
    );
    assert_eq!(fake.opens(), 0, "归属地探测失败不得起临时内核");
}

#[tokio::test]
async fn open_ip_location_pause_blocks_unreachable_proxy_and_ignore_risk_skips() {
    // 先占一个 loopback 端口再释放，拿到一个几乎必然 connection refused 的本地端口。
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let dead_port = l.local_addr().expect("local_addr").port();
    drop(l);

    let fake = fake_ok_open("pause-dead", 9453);
    let (app, router, key, _dir) = server_with(fake.clone());
    app.store
        .patch_settings(|st| st.headless = true)
        .expect("patch_settings");
    let px = app
        .store
        .add_proxy(whorl_model::Proxy {
            protocol: "http".to_string(),
            host: "127.0.0.1".to_string(),
            port: i64::from(dead_port),
            ..whorl_model::Proxy::default()
        })
        .expect("add_proxy");
    let id = create_window(&router, &key, "pause-dead").await;
    app.store
        .patch_window(&id, |w| {
            w.proxy_id = px.id.clone();
            w.ip_location_pause_switch = true;
        })
        .expect("patch_window");

    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 500, "{}", r.raw);
    assert_eq!(r.err_code(), "open_failed", "{}", r.raw);
    assert!(
        r.err_msg().contains("出口归属地探测失败，已暂停打开"),
        "{}",
        r.err_msg()
    );
    assert_eq!(fake.opens(), 0, "探测失败不得启动内核");
    assert_eq!(
        app.store.get_window(&id).expect("win").status,
        whorl_model::status::ERROR
    );

    // ignoreRisk=true 零成本跳过前置探测，照常启动。
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({"ignoreRisk": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(fake.opens(), 1);
    assert!(r.json.get("warning").is_none(), "跳过探测不应产生 warning");
}

/// 最小 HTTP 正向代理桩：收下请求头后直接回固定 JSON（`country` 可由测试动态切换）。
async fn spawn_mock_exit_proxy(
    initial_country: &str,
) -> (u16, Arc<Mutex<String>>, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock proxy");
    let port = listener.local_addr().expect("local_addr").port();
    let country = Arc::new(Mutex::new(initial_country.to_string()));
    let country_srv = Arc::clone(&country);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let country = Arc::clone(&country_srv);
            tokio::spawn(async move {
                let mut buf: Vec<u8> = Vec::new();
                let mut tmp = [0u8; 1024];
                loop {
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(3),
                        stream.read(&mut tmp),
                    )
                    .await
                    {
                        Ok(Ok(0)) | Ok(Err(_)) | Err(_) => return,
                        Ok(Ok(n)) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                            if buf.len() > 16384 {
                                return;
                            }
                        }
                    }
                }
                let c = country.lock().expect("country").clone();
                let (c, tz, ip) = match c.as_str() {
                    "DE" => ("DE", "Europe/Berlin", "198.51.100.20"),
                    "DE-alt" => ("DE", "Europe/Berlin", "198.51.100.21"),
                    _ => (c.as_str(), "America/New_York", "203.0.113.10"),
                };
                let body = format!(
                    "{{\"status\":\"success\",\"country\":\"{c}\",\"query\":\"{ip}\",\"timezone\":\"{tz}\",\"city\":\"MockCity\",\"isp\":\"MockISP\"}}"
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (port, country, handle)
}

#[tokio::test]
async fn open_ip_location_pause_records_baseline_then_blocks_country_change() {
    // 通过 App 级 risk_check_endpoint 注入本地回环 mock 端点（默认端点已是 https://ipwho.is/）。
    let (port, country, srv) = spawn_mock_exit_proxy("US").await;
    let fake = fake_ok_open("pause-change", 9454);
    let (app, _router0, key, _dir) = server_with(fake.clone());
    app.store
        .patch_settings(|st| st.headless = true)
        .expect("patch_settings");
    fake.inner.lock().expect("lock").close_result = Some(Ok(()));
    let px = app
        .store
        .add_proxy(whorl_model::Proxy {
            protocol: "http".to_string(),
            host: "127.0.0.1".to_string(),
            port: i64::from(port),
            ..whorl_model::Proxy::default()
        })
        .expect("add_proxy");
    let id = create_window(&_router0, &key, "pause-change").await;
    app.store
        .patch_window(&id, |w| {
            w.proxy_id = px.id.clone();
            w.ip_location_pause_switch = true;
        })
        .expect("patch_window");

    let mut cfg = Config::new(app.store.clone(), key.clone());
    cfg.kernel_path = String::new();
    cfg.debug_cdp = true;
    cfg.runtime = Some(fake.clone());
    cfg.risk_check_endpoint = format!("http://127.0.0.1:{port}/json");
    cfg.preopen_align_endpoint = format!("http://127.0.0.1:{port}/json");
    let app2 = Arc::new(App::new(cfg));
    let router = build_router(app2);

    // 第一次：首次采样打基线，放行启动（200），并在响应里给出 baseline warning。
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(
        r.json["warning"]["type"], "ip_location_baseline",
        "{}",
        r.raw
    );
    assert_eq!(fake.opens(), 1);

    // 模拟关闭后重开（FakeRuntime.close 不清 sessions，这里手动清掉以通过 live_session）。
    fake.inner.lock().expect("lock").sessions.clear();

    // 切国家：第二次 open 必须 409 + warning，且不再启动内核。
    *country.lock().expect("country") = "DE".to_string();
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "exit_change_confirm", "{}", r.raw);
    assert_eq!(r.json["warning"]["type"], "ip_country_changed", "{}", r.raw);
    assert_eq!(r.json["warning"]["from"], "US", "{}", r.raw);
    assert_eq!(r.json["warning"]["to"], "DE", "{}", r.raw);
    assert_eq!(fake.opens(), 1, "出口变化被阻断时绝不起第二个内核");

    // 取消确认后再次打开，开启和关闭归属地暂停都应继续比较上次接受的出口。
    for pause in [true, false, false] {
        app.store
            .patch_window(&id, |w| w.ip_location_pause_switch = pause)
            .expect("patch_window");
        let retry = send(
            &router,
            Method::POST,
            &format!("/windows/{id}/open"),
            Some(&key),
            &[],
            Some(json!({})),
        )
        .await;
        assert_eq!(retry.code(), 409, "{}", retry.raw);
        assert_eq!(retry.json["exitChange"]["fromIp"], "203.0.113.10");
        assert_eq!(fake.opens(), 1);
    }
    app.store
        .patch_window(&id, |w| w.ip_location_pause_switch = true)
        .expect("patch_window");

    // confirmExitChange=true：重新探测并按当前出口对齐时区语言后开窗。
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({"confirmExitChange": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(fake.opens(), 2, "确认后应起新内核");
    let updated_win = app.store.get_window(&id).expect("window");
    assert!(
        !updated_win.timezone_manual,
        "确认出口变化后时区交回自动派生"
    );
    assert_eq!(
        updated_win.timezone, "Europe/Berlin",
        "确认后时区须先按 DE 出口更新"
    );
    assert!(
        !updated_win.language_view.is_empty(),
        "确认后语言须按新时区更新"
    );
    fake.inner.lock().expect("lock").sessions.clear();

    // 已确认的出口再次启动不需要确认。
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(fake.opens(), 3);
    fake.inner.lock().expect("lock").sessions.clear();

    *country.lock().expect("country") = "DE-alt".to_string();
    for _ in 0..2 {
        let retry = send(
            &router,
            Method::POST,
            &format!("/windows/{id}/open"),
            Some(&key),
            &[],
            Some(json!({})),
        )
        .await;
        assert_eq!(retry.code(), 409, "{}", retry.raw);
        assert_eq!(retry.json["warning"]["type"], "ip_exit_changed");
        assert_eq!(retry.json["exitChange"]["fromIp"], "198.51.100.20");
        assert_eq!(retry.json["exitChange"]["exitIp"], "198.51.100.21");
    }

    // 传 ignoreRisk=true：跳过闸门放行。
    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({"ignoreRisk": true})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(fake.opens(), 4);

    srv.abort();
}

#[tokio::test]
async fn args_window_masks_bound_proxy_password() {
    let s = new_test_server();
    let px = s
        .app
        .store
        .add_proxy(whorl_model::Proxy {
            name: "auth-proxy".to_string(),
            protocol: "http".to_string(),
            host: "127.0.0.1".to_string(),
            port: 18080,
            username: "alice".to_string(),
            password: "s3cr3t-proxy-pw-9f2a".to_string(),
            ..whorl_model::Proxy::default()
        })
        .expect("add_proxy");
    let id = create_window(&s.router, &s.key, "args-proxy-mask").await;
    s.app
        .store
        .patch_window(&id, |w| w.proxy_id = px.id.clone())
        .expect("patch_window");

    let r = send(
        &s.router,
        Method::GET,
        &format!("/windows/{id}/args"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert!(r.json["proxy"].is_object(), "{}", r.raw);
    assert_eq!(r.json["proxy"]["id"], px.id.as_str());
    assert_eq!(r.json["proxy"]["hasPassword"], true, "{}", r.raw);
    assert!(
        r.json["proxy"].get("password").is_none(),
        "proxy 视图不得包含 password 字段: {}",
        r.raw
    );
    assert!(
        !r.raw.contains("s3cr3t-proxy-pw-9f2a"),
        "整个 /args 响应都不得泄漏明文密码: {}",
        r.raw
    );
}

#[tokio::test]
#[ignore = "需要 vendor/ 下的真实内核（whorl-launcher 真起进程）"]
async fn open_window_real_kernel_smoke() {
    let s = new_live_server();
    let id = create_window(&s.router, &s.key, "real-open").await;
    let r = send(
        &s.router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&s.key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    let port = r.json["port"].as_u64().expect("port") as u16;
    assert!(port >= 9300, "port={port}");
    // 真实 CDP：/json/version 能读到内核版本。
    let v = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        whorl_cdp::http_json_version(port),
    )
    .await
    .expect("GET /json/version 超时")
    .expect("GET /json/version");
    assert!(
        v.browser.starts_with("Chrome/150."),
        "browser={}",
        v.browser
    );
    // 注入自检结论在 GET /windows/{id} 的投影里（Go handleOpen 的响应不含 injectionMode）。
    let g = send(
        &s.router,
        Method::GET,
        &format!("/windows/{id}"),
        Some(&s.key),
        &[],
        None,
    )
    .await;
    assert_eq!(g.code(), 200, "{}", g.raw);
    assert_eq!(g.json["running"], true, "{}", g.raw);
    assert_eq!(g.json["status"], "running", "{}", g.raw);
    assert_eq!(g.json["port"], json!(port), "{}", g.raw);
    assert!(
        g.json["injectionMode"] == "extension" || g.json["injectionMode"] == "fallback",
        "{}",
        g.raw
    );
    let c = do_none(&s.router, &s.key, &format!("/windows/{id}/close")).await;
    assert_eq!(c.code(), 200);
    assert_eq!(c.json["running"], true);
}

#[tokio::test]
async fn open_window_preopen_aligns_timezone_and_locale_from_exit_ip() {
    use std::sync::Arc as StdArc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::Mutex as TokioMutex;

    struct RecRuntime {
        seen: StdArc<TokioMutex<Vec<(String, String)>>>,
    }
    impl WindowRuntime for RecRuntime {
        fn name(&self) -> &'static str {
            "rec"
        }
        fn session(&self, _id: &str) -> Option<SessionView> {
            None
        }
        fn list(&self) -> Vec<SessionView> {
            Vec::new()
        }
        fn open<'a>(
            &'a self,
            req: OpenRequest,
        ) -> whorl_server::runtime::BoxFuture<'a, Result<SessionView, RuntimeError>> {
            Box::pin(async move {
                self.seen.lock().await.push((
                    req.window.timezone.clone(),
                    req.window.language_view.clone(),
                ));
                Ok(view(&req.window.id, std::process::id(), 19453, "extension"))
            })
        }
        fn adopt_or_open<'a>(
            &'a self,
            _req: whorl_server::runtime::AdoptRequest,
        ) -> whorl_server::runtime::BoxFuture<
            'a,
            Result<(SessionView, RuntimeOwnership, Option<String>), RuntimeError>,
        > {
            Box::pin(async move { Err(RuntimeError::Failed("unused".into())) })
        }
        fn close<'a>(
            &'a self,
            _id: &str,
        ) -> whorl_server::runtime::BoxFuture<'a, Result<(), RuntimeError>> {
            Box::pin(async move { Ok(()) })
        }
        fn close_owned<'a>(
            &'a self,
            _id: &'a str,
            _own: RuntimeOwnership,
        ) -> whorl_server::runtime::BoxFuture<'a, Result<(), RuntimeError>> {
            Box::pin(async move { Ok(()) })
        }
        fn verify_session<'a>(
            &'a self,
            _id: &'a str,
        ) -> whorl_server::runtime::BoxFuture<'a, Result<Actual, RuntimeError>> {
            Box::pin(async move { Err(RuntimeError::Failed("unused".into())) })
        }
        fn plan_launch(
            &self,
            _req: PlanRequest,
        ) -> Result<whorl_server::runtime::PlanView, RuntimeError> {
            Err(RuntimeError::Failed("unused".into()))
        }
    }

    // 本地 mock 探测服务：直连 GET /json 直接返回东京地理。
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().unwrap().port();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ =
                    tokio::time::timeout(std::time::Duration::from_secs(2), sock.read(&mut buf))
                        .await;
                let body = r#"{"status":"success","country":"Japan","query":"203.0.113.55","timezone":"Asia/Tokyo","city":"Tokyo","isp":"Example JP"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let store = whorl_store::Store::open(dir.path()).expect("store");
    let key = store.ensure_api_key().unwrap();
    let seen = StdArc::new(TokioMutex::new(Vec::new()));
    let mut cfg = Config::new(store.clone(), key.clone());
    cfg.runtime = Some(StdArc::new(RecRuntime { seen: seen.clone() }));
    cfg.preopen_locale_align = true;
    cfg.preopen_align_endpoint = format!("http://127.0.0.1:{port}/json");
    let app = StdArc::new(whorl_server::App::new(cfg));
    let router = whorl_server::build_router(app.clone());

    let r = send(
        &router,
        Method::POST,
        "/windows",
        Some(&key),
        &[],
        Some(json!({
            "name": "follow-exit",
            "osType": "windows",
            "count": 1,
            "timezone": "",
            "autoTimezoneFromProxy": true,
            "languageView": "",
            "languageManual": false,
            "ipLocationPauseSwitch": false
        })),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    let id = r.json["id"].as_str().unwrap().to_string();

    let r = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(
        seen.lock().await.as_slice(),
        [("Asia/Tokyo".to_string(), "ja-JP".to_string())],
        "OpenRequest.window 必须携带按出口对齐后的时区与语言"
    );
    let saved = app.store.get_window(&id).unwrap();
    assert_eq!(saved.timezone, "Asia/Tokyo");
    assert_eq!(saved.language_view, "ja-JP");

    // 手工锁定语言后再次启动：语言保持 en-US，不被东京出口覆盖。
    app.store
        .patch_window(&id, |w| {
            w.language_manual = true;
            w.language_view = "en-US".into();
        })
        .unwrap();
    // live_session 在内存会话表里（RecRuntime.session 恒 None，但路由表会拦截？open_window 用 live_session，它是查 app.runtime().session）。
    // 直接第二次调用 ensure：这里 live_session 为 None，可再次 open。
    let r2 = send(
        &router,
        Method::POST,
        &format!("/windows/{id}/open"),
        Some(&key),
        &[],
        Some(json!({})),
    )
    .await;
    assert_eq!(r2.code(), 200, "{}", r2.raw);
    assert_eq!(
        seen.lock().await.last().cloned(),
        Some(("Asia/Tokyo".to_string(), "en-US".to_string()))
    );
    srv.abort();
}

#[test]
fn config_new_defaults_preopen_locale_align_true_and_strict_gate_false() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store");
    let cfg = Config::new(store, "k");
    assert!(
        cfg.preopen_locale_align,
        "Config::new 应默认开启 preopen_locale_align 与 CLI 保持一致"
    );
    assert!(
        !cfg.strict_consistency_gate,
        "Config::new 应默认关闭 strict_consistency_gate 以保持向后兼容"
    );
}

#[tokio::test]
async fn create_window_high_risk_windows_preset_applies_zero_tamper_fields() {
    let (app, router, key, _dir) = server_with(Arc::new(NoopRuntime));
    let r = send(
        &router,
        Method::POST,
        "/windows",
        Some(&key),
        &[],
        Some(json!({
            "name": "google-outlook-high-risk",
            "preset": "high-risk-windows",
            "count": 1
        })),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    let id = r.json["id"].as_str().expect("id");
    let saved = app.store.get_window(id).expect("saved window");
    assert_eq!(saved.os_type, whorl_model::os_type::WINDOWS);
    assert!(saved.host_gpu);
    assert!(!saved.fingerprint_noise);
    assert!(!saved.canvas_random_switch);
    assert!(!saved.web_gl_random_switch);
    assert!(saved.auto_timezone_on());
    assert_eq!(saved.location, whorl_model::location::AUTO_IP);
    assert_eq!(saved.web_rtc, whorl_model::webrtc::PROXY);

    // 未知 preset 应返回 400 invalid。
    let bad = send(
        &router,
        Method::POST,
        "/windows",
        Some(&key),
        &[],
        Some(json!({
            "name": "bad-preset",
            "preset": "nonexistent-preset",
            "count": 1
        })),
    )
    .await;
    assert_eq!(bad.code(), 400, "{}", bad.raw);
}

#[tokio::test]
async fn open_strict_consistency_gate_blocks_errors_and_allows_clean_window() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store");
    let key = store.ensure_api_key().expect("api key");
    store
        .patch_settings(|st| st.headless = true)
        .expect("headless");
    let rt = Arc::new(FakeRuntime::default().with_open(Ok(view(
        "strict-gate-win",
        4242,
        9301,
        "extension",
    ))));
    let mut cfg = Config::new(store.clone(), key.clone());
    cfg.preopen_locale_align = false;
    cfg.runtime = Some(rt.clone());
    let app = Arc::new(App::new(cfg));
    let router = build_router(app.clone());

    let px = store
        .add_proxy(whorl_model::Proxy {
            name: "us-proxy".into(),
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: 18080,
            exit_ip: "198.51.100.10".into(),
            country: "United States".into(),
            timezone: "America/New_York".into(),
            ..whorl_model::Proxy::default()
        })
        .expect("add proxy");

    // 构造一个手工锁定错误时区+错误语言+冲突坐标的窗口。
    let r = send(
        &router,
        Method::POST,
        "/windows",
        Some(&key),
        &[],
        Some(json!({
            "name": "mismatched-win",
            "preset": "high-risk-windows",
            "proxyId": px.id,
            "timezone": "Asia/Tokyo",
            "timezoneManual": true,
            "languageView": "fr-FR",
            "languageManual": true,
            "geolocationOverride": [40.7128, -74.0060],
            "ipLocationPauseSwitch": false
        })),
    )
    .await;
    assert_eq!(r.code(), 201, "{}", r.raw);
    let bad_id = r.json["id"].as_str().expect("id").to_string();

    // 开启 strictConsistencyGate=true：必须 409 consistency_gate_blocked 阻断，且不触发 runtime.open。
    let blocked = send(
        &router,
        Method::POST,
        &format!("/windows/{bad_id}/open"),
        Some(&key),
        &[],
        Some(json!({"strictConsistencyGate": true})),
    )
    .await;
    assert_eq!(blocked.code(), 409, "{}", blocked.raw);
    assert_eq!(blocked.err_code(), "consistency_gate_blocked");
    assert!(blocked.json["audit"]["errorCount"].as_u64().unwrap_or(0) >= 2);
    assert_eq!(rt.opens(), 0);

    let mut strict_cfg = Config::new(store.clone(), key.clone());
    strict_cfg.strict_consistency_gate = true;
    strict_cfg.debug_cdp = true;
    strict_cfg.runtime = Some(rt.clone());
    let strict_router = build_router(Arc::new(App::new(strict_cfg)));
    let verified = send(
        &strict_router,
        Method::GET,
        &format!("/windows/{bad_id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(verified.code(), 409, "{}", verified.raw);
    assert_eq!(verified.err_code(), "consistency_gate_blocked");
    assert_eq!(rt.opens(), 0);

    // 修正为自洽窗口后再次开启 strictConsistencyGate=true：放行并成功打开。
    store
        .patch_window(&bad_id, |w| {
            w.timezone = "America/New_York".into();
            w.language_view = "en-US".into();
            w.geolocation_override = Some([40.7128, -74.0060]);
        })
        .expect("patch window");
    let allowed = send(
        &router,
        Method::POST,
        &format!("/windows/{bad_id}/open"),
        Some(&key),
        &[],
        Some(json!({"strictConsistencyGate": true})),
    )
    .await;
    assert_eq!(allowed.code(), 200, "{}", allowed.raw);
    assert_eq!(rt.opens(), 1);
}

#[allow(dead_code)]
fn _unused(_: Value) {}
