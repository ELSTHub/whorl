//! 生产零 CDP（`SessionView.port == 0`、`injection_mode == "extension"`）下的守卫测试。
//!
//! 所有 CDP 依赖入口在拨端口前必须返回 409 `cdp_unavailable`，文案统一，且不关掉/改动运行中的会话。

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::Method;
use common::send;
use serde_json::json;
use whorl_launcher::{Actual, RuntimeRecord};
use whorl_server::runtime::{
    AdoptOk, BoxFuture, OpenRequest, PlanRequest, PlanView, RuntimeError, RuntimeOwnership,
    SessionView, WindowRuntime,
};
use whorl_server::{App, Config, SharedApp, build_router};
use whorl_store::Store;

/// 零 CDP 运行中窗口的会话视图：没有调试端口，注入走扩展。
fn zero_view(id: &str, pid: u32) -> SessionView {
    SessionView {
        window_id: id.to_string(),
        pid,
        port: 0,
        version: "150.0.7871.186".to_string(),
        browser: "Chrome/150".to_string(),
        user_data_dir: format!("/h/profiles/{id}"),
        log_path: format!("/h/logs/{id}.log"),
        args: vec!["--headless=new".to_string()],
        started_at: whorl_model::now_millis() - 5_000,
        headless: true,
        injection_mode: "extension".to_string(),
    }
}

#[derive(Default)]
struct ZeroCdpInner {
    sessions: Vec<SessionView>,
    open_result: Option<SessionView>,
    verify_calls: usize,
    open_calls: usize,
    adopt_calls: usize,
    close_calls: usize,
    close_owned_calls: usize,
}

/// 替身：默认持有一个运行中的零 CDP 会话；任何 open/adopt/verify/close 调用都记录次数并报错，
/// 这样一旦守卫漏掉，测试会看到调用计数而不是真的挂起或拨端口。
#[derive(Default)]
struct ZeroCdpRuntime {
    inner: Mutex<ZeroCdpInner>,
}

impl ZeroCdpRuntime {
    fn with_running(id: &str, pid: u32) -> Self {
        let rt = Self::default();
        rt.inner
            .lock()
            .expect("lock")
            .sessions
            .push(zero_view(id, pid));
        rt
    }

    fn counts(&self) -> (usize, usize, usize, usize, usize) {
        let g = self.inner.lock().expect("lock");
        (
            g.verify_calls,
            g.open_calls,
            g.adopt_calls,
            g.close_calls,
            g.close_owned_calls,
        )
    }

    fn session_count(&self) -> usize {
        self.inner.lock().expect("lock").sessions.len()
    }
}

impl WindowRuntime for ZeroCdpRuntime {
    fn name(&self) -> &'static str {
        "zero-cdp-fake"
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
            g.open_calls += 1;
            if let Some(s) = g.open_result.clone() {
                if !g.sessions.iter().any(|x| x.window_id == s.window_id) {
                    g.sessions.push(s.clone());
                }
                return Ok(s);
            }
            Err(RuntimeError::Failed(
                "ZeroCdpRuntime: 零 CDP 守卫漏了，不应尝试 open".to_string(),
            ))
        })
    }
    fn adopt_or_open<'a>(
        &'a self,
        _req: whorl_server::runtime::AdoptRequest,
    ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
        Box::pin(async move {
            self.inner.lock().expect("lock").adopt_calls += 1;
            Err(RuntimeError::Failed(
                "ZeroCdpRuntime: 零 CDP 守卫漏了，不应尝试 adopt".to_string(),
            ))
        })
    }
    fn close<'a>(&'a self, _id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            self.inner.lock().expect("lock").close_calls += 1;
            Ok(())
        })
    }
    fn close_owned<'a>(
        &'a self,
        _id: &'a str,
        _own: RuntimeOwnership,
    ) -> BoxFuture<'a, Result<(), RuntimeError>> {
        Box::pin(async move {
            self.inner.lock().expect("lock").close_owned_calls += 1;
            Ok(())
        })
    }
    fn verify_session<'a>(&'a self, _id: &'a str) -> BoxFuture<'a, Result<Actual, RuntimeError>> {
        Box::pin(async move {
            self.inner.lock().expect("lock").verify_calls += 1;
            Err(RuntimeError::Failed(
                "ZeroCdpRuntime: 零 CDP 守卫漏了，不应尝试 verify_session".to_string(),
            ))
        })
    }
    fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
        Err(RuntimeError::Failed(
            "ZeroCdpRuntime: 不规划参数".to_string(),
        ))
    }
}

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
    cfg.debug_cdp = debug_cdp;
    cfg.runtime = Some(runtime);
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

fn assert_cdp_error(r: &common::Resp, action: &str) {
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "cdp_unavailable", "{}", r.raw);
    let msg = r.err_msg();
    assert!(
        msg.contains("该环境以生产零 CDP 模式运行（未开调试端口）"),
        "{msg}"
    );
    assert!(msg.contains(action), "{msg}");
    assert!(msg.contains("--debug-cdp"), "{msg}");
    assert!(!msg.contains("127.0.0.1:0"), "{msg}");
}

/// `guard_port` 的零 CDP 分支与 `check_port_owner` 一致：409 `cdp_unavailable`，且不改动会话。
#[tokio::test]
async fn guard_port_on_zero_cdp_session_returns_cdp_unavailable() {
    let pid = std::process::id();
    let fake = Arc::new(ZeroCdpRuntime::with_running("win_zero_guard", pid));
    let (app, _router, _key, _dir) = server_with(fake.clone());
    // 窗口记录不必存在：guard_port 只看运行态会话。
    let err = whorl_server::runtime::guard_port(&app, "win_zero_guard")
        .await
        .expect_err("零 CDP 会话必须被 guard_port 拒绝");
    assert_eq!(err.status.as_u16(), 409);
    assert_eq!(err.code, "cdp_unavailable");
    assert!(
        err.message
            .contains("该环境以生产零 CDP 模式运行（未开调试端口）")
    );
    assert!(err.message.contains("--debug-cdp"));
    // 直接调用 check_port_owner 同样拒绝。
    let direct = whorl_server::runtime::check_port_owner(&zero_view("win_zero_guard", pid))
        .expect_err("零 CDP 必须被 check_port_owner 拒绝");
    assert_eq!(direct.status.as_u16(), 409);
    assert_eq!(direct.code, "cdp_unavailable");
    // 会话仍在、未被关闭。
    assert_eq!(fake.session_count(), 1);
    let (verify, open, adopt, close, close_owned) = fake.counts();
    assert_eq!((verify, open, adopt, close, close_owned), (0, 0, 0, 0, 0));
}

/// (a) 运行中零 CDP 会话：`GET /windows/{id}/verify` → 409 `cdp_unavailable`，不读回、不关会话。
#[tokio::test]
async fn verify_running_zero_cdp_session_is_409_and_does_not_close() {
    let pid = std::process::id();
    let fake = Arc::new(ZeroCdpRuntime::with_running("", pid));
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "zero-verify").await;
    {
        let mut g = fake.inner.lock().unwrap();
        g.sessions.clear();
        g.sessions.push(zero_view(&id, pid));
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
    assert_eq!(r.err_code(), "cdp_unavailable");
    let msg = r.err_msg();
    assert!(
        msg.starts_with(
            "该环境以生产零 CDP 模式运行（未开调试端口）；HTTP verify 需要 CDP 读回指纹"
        ),
        "{msg}"
    );
    assert!(msg.contains("--debug-cdp"), "{msg}");
    assert!(msg.contains("whorl verify"), "{msg}");
    // 运行中的会话原样保留：没有 verify_session / open / adopt / close / close_owned。
    assert_eq!(fake.session_count(), 1);
    let (verify, open, adopt, close, close_owned) = fake.counts();
    assert_eq!(
        (verify, open, adopt, close, close_owned),
        (0, 0, 0, 0, 0),
        "零 CDP verify 不得触碰运行中的会话"
    );
    assert_eq!(
        fake.session(&id).expect("会话仍在").port,
        0,
        "会话端口不得被改动"
    );
    assert_eq!(
        fake.session(&id).expect("会话仍在").injection_mode,
        "extension"
    );
    // verify 锁已释放：再次请求仍是 409 cdp_unavailable，而不是 verify_in_progress。
    let again = send(
        &router,
        Method::GET,
        &format!("/windows/{id}/verify"),
        Some(&key),
        &[],
        None,
    )
    .await;
    assert_eq!(again.code(), 409, "{}", again.raw);
    assert_eq!(again.err_code(), "cdp_unavailable");
    // store 状态未被 verify 改动。
    assert_eq!(
        app.store.get_window(&id).expect("window").status,
        whorl_model::status::IDLE,
        "verify 不该改窗口记录状态"
    );
}

/// verify 走 runtime.json 记录认领/新建路径时，若接管/新建出来的是零 CDP 会话，同样 409，
/// 且只回收本轮 owned 的临时内核。
#[tokio::test]
async fn verify_adopted_zero_cdp_session_is_409_and_closes_only_owned_ephemeral() {
    // 先让替身持有一个零 CDP 会话让 live_session 命中？这里要测的是无内存会话 + 有记录 → adopt。
    let fake = Arc::new(ZeroCdpRuntime::default());
    let (_app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "zero-verify-adopt").await;
    // 直接走 verify_with_budget/verify_inner 的路径：把桩做成 adopt_or_open 返回零 CDP 会话。
    // ZeroCdpRuntime::adopt_or_open 固定报错，所以改用一个小型一次性替身。
    struct AdoptZero {
        inner: Mutex<AdoptInner>,
    }
    #[derive(Default)]
    struct AdoptInner {
        closes: usize,
        adopt_calls: usize,
        verify_calls: usize,
    }
    impl WindowRuntime for AdoptZero {
        fn name(&self) -> &'static str {
            "adopt-zero"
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
            Box::pin(async { Err(RuntimeError::Failed("不应 open".to_string())) })
        }
        fn adopt_or_open<'a>(
            &'a self,
            req: whorl_server::runtime::AdoptRequest,
        ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
            Box::pin(async move {
                self.inner.lock().unwrap().adopt_calls += 1;
                Ok((
                    zero_view(&req.window.id, std::process::id()),
                    RuntimeOwnership {
                        owned: true,
                        pid: std::process::id(),
                    },
                    None,
                ))
            })
        }
        fn close<'a>(&'a self, _id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
            Box::pin(async move {
                self.inner.lock().unwrap().closes += 1;
                Ok(())
            })
        }
        fn close_owned<'a>(
            &'a self,
            _id: &'a str,
            _own: RuntimeOwnership,
        ) -> BoxFuture<'a, Result<(), RuntimeError>> {
            Box::pin(async move {
                self.inner.lock().unwrap().closes += 1;
                Ok(())
            })
        }
        fn verify_session<'a>(
            &'a self,
            _id: &'a str,
        ) -> BoxFuture<'a, Result<Actual, RuntimeError>> {
            Box::pin(async move {
                self.inner.lock().unwrap().verify_calls += 1;
                Err(RuntimeError::Failed("不应 verify_session".to_string()))
            })
        }
        fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
            Err(RuntimeError::Failed("n/a".to_string()))
        }
    }
    let adopt = Arc::new(AdoptZero {
        inner: Mutex::new(AdoptInner::default()),
    });
    let (app, router, key, dir) = server_with_debug(adopt.clone(), true);
    let id2 = create_window(&router, &key, "zero-verify-adopt2").await;
    let rec = RuntimeRecord {
        window_id: id2.clone(),
        pid: 424242,
        port: 0,
        injection_mode: "extension".to_string(),
        ..RuntimeRecord::default()
    };
    whorl_launcher::runtime::put_runtime(&app.home().to_string_lossy(), &rec).unwrap();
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
    assert_eq!(r.err_code(), "cdp_unavailable");
    assert!(r.err_msg().contains("--debug-cdp"), "{}", r.err_msg());
    let g = adopt.inner.lock().unwrap();
    assert_eq!(g.adopt_calls, 1);
    assert_eq!(g.closes, 1, "owned 临时零 CDP 会话要回收");
    assert_eq!(g.verify_calls, 0, "不应拨端口读回");
    drop(g);
    let _ = (fake, id, dir, _app);
}

/// `POST /windows/arrange`：涉及的可解析窗口全为零 CDP → 409 `cdp_unavailable`，
/// 不向端口 0 发 CDP 请求、不改动会话；显式 windowIds 与未指定（扫描全部窗口）两条路径一致。
#[tokio::test]
async fn arrange_on_zero_cdp_is_409_cdp_unavailable_without_cdp_calls() {
    let pid = std::process::id();
    let fake = Arc::new(ZeroCdpRuntime::default());
    let (_app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "arrange-zero").await;
    fake.inner
        .lock()
        .unwrap()
        .sessions
        .push(zero_view(&id, pid));
    for body in [json!({"windowIds": [id]}), json!({})] {
        let r = send(
            &router,
            Method::POST,
            "/windows/arrange",
            Some(&key),
            &[],
            Some(body),
        )
        .await;
        assert_cdp_error(&r, "窗口排列");
        assert!(r.err_msg().contains(&id), "{}", r.err_msg());
    }
    assert_eq!(fake.session_count(), 1, "会话保留");
    let (verify, open, adopt, close, close_owned) = fake.counts();
    assert_eq!(
        (verify, open, adopt, close, close_owned),
        (0, 0, 0, 0, 0),
        "不得触碰会话"
    );
}

/// (b) 未运行窗口 + 零 CDP（`debug_cdp == false`）：直接 409 `cdp_unavailable`，绝不调用 open/adopt。
#[tokio::test]
async fn verify_stopped_window_under_zero_cdp_is_409_without_open() {
    let fake = Arc::new(ZeroCdpRuntime::default());
    let (_app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "zero-verify-stopped").await;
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
        assert_eq!(r.code(), 409, "{}", r.raw);
        assert_eq!(r.err_code(), "cdp_unavailable", "{}", r.raw);
    }
    let (verify, open, adopt, close, close_owned) = fake.counts();
    assert_eq!((verify, open, adopt, close, close_owned), (0, 0, 0, 0, 0));
}

/// 守卫回归：零 CDP 会话的 `check_port_owner` 必须返回 409 `cdp_unavailable`，
/// 而不是像以前那样放行（放行后调用方会去拨端口 0 / 80）。
#[test]
fn check_port_owner_zero_port_is_never_ok() {
    let sess = zero_view("win_zero_unit", 4242);
    let err = whorl_server::runtime::check_port_owner(&sess).unwrap_err();
    assert_eq!(err.status.as_u16(), 409);
    assert_eq!(err.code, "cdp_unavailable");
    assert_eq!(
        err.message,
        "该环境以生产零 CDP 模式运行（未开调试端口）；该操作 需要以调试模式（--debug-cdp）启动"
    );
}
