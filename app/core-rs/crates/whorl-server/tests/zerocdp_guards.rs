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
use whorl_model::{Account, Script, Step};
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
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path()).expect("store");
    let key = store.ensure_api_key().expect("api key");
    let mut cfg = Config::new(store, key.clone());
    cfg.allow_role_header = true;
    cfg.kernel_path = String::new();
    cfg.debug_cdp = false;
    cfg.runtime = Some(runtime);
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
    let (app, router, key, dir) = server_with(adopt.clone());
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

/// (b1) agent `fill_account` 在零 CDP 会话上返回 ok:false + 统一文案（不拨端口、不报超时）。
#[tokio::test]
async fn agent_fill_and_screenshot_on_zero_cdp_report_cdp_unavailable() {
    let pid = std::process::id();
    let fake = Arc::new(ZeroCdpRuntime::with_running("", pid));
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "zero-agent").await;
    {
        let mut g = fake.inner.lock().unwrap();
        g.sessions.clear();
        g.sessions.push(zero_view(&id, pid));
    }
    let acc = app
        .store
        .add_account(Account {
            username: "u".into(),
            password: "p".into(),
            ..Default::default()
        })
        .unwrap();
    let script = app
        .store
        .add_script(Script {
            name: "zero".into(),
            steps: vec![Step {
                action: "wait".into(),
                timeout: 10,
                ..Step::default()
            }],
            ..Script::default()
        })
        .unwrap();
    for (action, params, needle) in [
        (
            "fill_account",
            json!({"accountId": acc.id, "windowId": id}),
            "账号填表",
        ),
        (
            "run_script",
            json!({"scriptId": script.id, "windowId": id}),
            "执行脚本",
        ),
        ("screenshot", json!({"windowId": id}), "截图"),
    ] {
        let r = send(
            &router,
            Method::POST,
            "/agent/execute",
            Some(&key),
            &[],
            Some(json!({"action": action, "params": params})),
        )
        .await;
        assert_eq!(r.code(), 200, "{action}: {}", r.raw);
        assert_eq!(r.json["ok"], false, "{action}: {}", r.raw);
        let msg = r.json["error"].as_str().unwrap_or("");
        assert!(
            msg.contains("该环境以生产零 CDP 模式运行（未开调试端口）"),
            "{action}: {msg}"
        );
        assert!(msg.contains(needle), "{action}: {msg}");
        assert!(msg.contains("--debug-cdp"), "{action}: {msg}");
    }
    // 截图动作连 agent-shots 目录都不应创建（守卫在 mkdir 之前）。
    assert!(
        !app.home().join("agent-shots").join(&id).exists(),
        "零 CDP 截图不应建目录"
    );
    assert_eq!(fake.session_count(), 1, "会话保留");
    let (verify, open, adopt, close, close_owned) = fake.counts();
    assert_eq!((verify, open, adopt, close, close_owned), (0, 0, 0, 0, 0));
}

/// (b2) 账号填表 HTTP 路由（POST /accounts/fill 与 POST /accounts/{id}/fill）：409 `cdp_unavailable`。
#[tokio::test]
async fn account_fill_on_zero_cdp_is_409_cdp_unavailable() {
    let pid = std::process::id();
    let fake = Arc::new(ZeroCdpRuntime::with_running("", pid));
    let (app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "zero-fill").await;
    {
        let mut g = fake.inner.lock().unwrap();
        g.sessions.clear();
        g.sessions.push(zero_view(&id, pid));
    }
    let acc = app
        .store
        .add_account(Account {
            username: "u".into(),
            password: "p".into(),
            ..Default::default()
        })
        .unwrap();
    for (path, body) in [
        (
            "/accounts/fill".to_string(),
            json!({"accountId": acc.id, "windowId": id}),
        ),
        (
            format!("/accounts/{}/fill", acc.id),
            json!({"windowId": id}),
        ),
    ] {
        let r = send(&router, Method::POST, &path, Some(&key), &[], Some(body)).await;
        assert_cdp_error(&r, "账号填表");
        assert!(
            !r.err_msg().contains("操作超时"),
            "不得落入 CDP 超时分支: {}",
            r.err_msg()
        );
    }
    assert_eq!(fake.session_count(), 1);
    let (verify, open, adopt, close, close_owned) = fake.counts();
    assert_eq!((verify, open, adopt, close, close_owned), (0, 0, 0, 0, 0));
}

/// (b3) RPA 运行：本次请求涉及的可解析窗口全是零 CDP 时 409 `cdp_unavailable` 且原因明确；
/// 混合窗口时零 CDP 的跳过、正常端口的照常建 run；没有存活窗口仍是 `no_running_window`。
#[tokio::test]
async fn rpa_run_on_zero_cdp_is_skipped_with_cdp_message_and_no_run_created() {
    let s = common::new_test_server();
    let created = common::call(
        &s,
        "POST",
        "/scripts",
        Some(json!({
            "name": "rpa zero",
            "steps": [{"action": "wait", "timeout": 10}]
        })),
    )
    .await;
    assert_eq!(created.code(), 201, "{}", created.raw);
    let sid = created.json["id"].as_str().unwrap().to_string();

    // runtime.json 记录零 CDP 运行中窗口（CLI --detach / serve 重启接管前的形态）。
    let now = whorl_model::now_millis();
    let runtime = json!({"sessions": {"win_zero": {
        "windowId": "win_zero", "pid": std::process::id(), "port": 0,
        "version": "", "userDataDir": "", "logPath": "", "headless": true,
        "startedAt": now, "args": [], "injectionMode": "extension"
    }}});
    std::fs::write(s.app.home().join("runtime.json"), runtime.to_string()).unwrap();

    let r = common::call(
        &s,
        "POST",
        &format!("/scripts/{sid}/run"),
        Some(json!({"windowId": "win_zero"})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_cdp_error(&r, "RPA 运行");
    assert!(r.err_msg().contains("win_zero"), "{}", r.err_msg());
    // 没有为它建任何 run。
    let listed = common::call(
        &s,
        "GET",
        &format!("/runs?windowId=win_zero&scriptId={sid}"),
        None,
    )
    .await;
    assert_eq!(listed.code(), 200, "{}", listed.raw);
    assert_eq!(
        listed.json["items"].as_array().map(|a| a.len()),
        Some(0),
        "零 CDP 不得建 pending run: {}",
        listed.raw
    );

    // 多个存活窗口全是零 CDP：同样 409 cdp_unavailable，并列出涉及的窗口 id。
    let all_zero = json!({"sessions": {
        "win_zero": {
            "windowId": "win_zero", "pid": std::process::id(), "port": 0,
            "version": "", "userDataDir": "", "logPath": "", "headless": true,
            "startedAt": now, "args": [], "injectionMode": "extension"
        },
        "win_zero_2": {
            "windowId": "win_zero_2", "pid": std::process::id(), "port": 0,
            "version": "", "userDataDir": "", "logPath": "", "headless": true,
            "startedAt": now, "args": [], "injectionMode": "extension"
        }
    }});
    std::fs::write(s.app.home().join("runtime.json"), all_zero.to_string()).unwrap();
    let r = common::call(
        &s,
        "POST",
        &format!("/scripts/{sid}/run"),
        Some(json!({"windowIds": ["win_zero", "win_zero_2"]})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_cdp_error(&r, "RPA 运行");
    assert!(r.err_msg().contains("win_zero_2"), "{}", r.err_msg());

    // 混合：零 CDP 窗口 + 正常调试端口窗口 → 202，零 CDP 进 skipped，另一个建 run。
    let mixed = json!({"sessions": {
        "win_zero": {
            "windowId": "win_zero", "pid": std::process::id(), "port": 0,
            "version": "", "userDataDir": "", "logPath": "", "headless": true,
            "startedAt": now, "args": [], "injectionMode": "extension"
        },
        "win_debug": {
            "windowId": "win_debug", "pid": std::process::id(), "port": 65534,
            "version": "", "userDataDir": "", "logPath": "", "headless": true,
            "startedAt": now, "args": [], "injectionMode": "extension"
        }
    }});
    std::fs::write(s.app.home().join("runtime.json"), mixed.to_string()).unwrap();
    let r = common::call(
        &s,
        "POST",
        &format!("/scripts/{sid}/run"),
        Some(json!({"windowIds": ["win_zero", "win_debug"]})),
    )
    .await;
    assert_eq!(r.code(), 202, "{}", r.raw);
    let runs = r.json["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "{}", r.raw);
    assert_eq!(runs[0]["windowId"], "win_debug");
    let skipped = r.json["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{}", r.raw);
    assert_eq!(skipped[0]["windowId"], "win_zero");
    assert!(
        skipped[0]["reason"]
            .as_str()
            .unwrap()
            .contains("--debug-cdp"),
        "{}",
        skipped[0]
    );

    // 没有存活窗口：仍是原来的 no_running_window（不是 cdp_unavailable）。
    let r = common::call(
        &s,
        "POST",
        &format!("/scripts/{sid}/run"),
        Some(json!({"windowIds": ["win_ghost"]})),
    )
    .await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), "no_running_window", "{}", r.raw);
}

/// agent `open_window`：零 CDP 会话返回 `cdp: null`（不拼接端口 0），非零调试端口仍返回原 URL。
#[tokio::test]
async fn agent_open_window_zero_cdp_returns_null_cdp_and_nonzero_keeps_url() {
    let pid = std::process::id();
    let fake = Arc::new(ZeroCdpRuntime::default());
    let (_app, router, key, _dir) = server_with(fake.clone());
    let id = create_window(&router, &key, "agent-open-zero").await;
    fake.inner.lock().unwrap().open_result = Some(zero_view(&id, pid));
    let r = send(
        &router,
        Method::POST,
        "/agent/execute",
        Some(&key),
        &[],
        Some(json!({"action": "open_window", "params": {"windowId": id}})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    assert_eq!(r.json["data"]["windowId"], id);
    assert_eq!(r.json["data"]["port"], 0);
    assert_eq!(r.json["data"]["injectionMode"], "extension");
    assert!(r.json["data"]["cdp"].is_null(), "{}", r.raw);
    assert!(!r.raw.contains("127.0.0.1:0"), "{}", r.raw);
    assert_eq!(fake.session_count(), 1, "零 CDP 会话保留");

    let fake2 = Arc::new(ZeroCdpRuntime::default());
    let (_app2, router2, key2, _dir2) = server_with(fake2.clone());
    let id2 = create_window(&router2, &key2, "agent-open-debug").await;
    let mut debug = zero_view(&id2, pid);
    debug.port = 9411;
    fake2.inner.lock().unwrap().open_result = Some(debug);
    let r = send(
        &router2,
        Method::POST,
        "/agent/execute",
        Some(&key2),
        &[],
        Some(json!({"action": "open_window", "params": {"windowId": id2}})),
    )
    .await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    assert_eq!(r.json["data"]["port"], 9411);
    assert_eq!(
        r.json["data"]["cdp"], "http://127.0.0.1:9411/json/version",
        "{}",
        r.raw
    );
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
