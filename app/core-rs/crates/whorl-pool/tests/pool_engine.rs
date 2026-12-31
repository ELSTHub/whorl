//! `whorl-pool` 离线确定性集成测试（零外网依赖）。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use whorl_launcher::Manager;
use whorl_model::{Proxy, Window, now_millis};
use whorl_pool::{
    AcquireRequest, CrawlerPool, PoolConfig, PoolError, ProxySelectPolicy, RiskTrigger,
};
use whorl_store::Store;

fn write_fake_kernel(dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let p = dir.join("fake-kernel.cmd");
        std::fs::write(&p, "@echo off\r\nping -n 30 127.0.0.1 >nul\r\n").unwrap();
        p
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("fake-kernel.sh");
        std::fs::write(&p, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
}

fn extract_js_string(src: &str, key: &str) -> Option<String> {
    let idx = src.find(key)?;
    let rest = &src[idx + key.len()..];
    let q1 = rest.find('"')?;
    let after = &rest[q1 + 1..];
    let q2 = after.find('"')?;
    Some(after[..q2].to_string())
}

async fn post_ready(ctrl_url: &str, token: &str) -> bool {
    let Some(host_port) = ctrl_url.strip_prefix("http://") else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect(host_port).await else {
        return false;
    };
    let body = r#"{"mainApplied":true,"preWebdriver":false}"#;
    let req = format!(
        "POST /v1/injection/ready HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nX-Whorl-Session: {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if stream.write_all(req.as_bytes()).await.is_err() {
        return false;
    }
    let mut buf = [0u8; 256];
    let n = stream.read(&mut buf).await.unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).contains("200")
}

struct ReadyResponder {
    stop_tx: watch::Sender<bool>,
    join: tokio::task::JoinHandle<()>,
}

impl ReadyResponder {
    fn start(home: PathBuf) -> Self {
        let (stop_tx, stop_rx) = watch::channel(false);
        let join = tokio::spawn(async move {
            let mut posted: HashSet<String> = HashSet::new();
            let roots = [
                home.join("profiles"),
                std::env::temp_dir().join("whorl-ephemeral"),
            ];
            while !*stop_rx.borrow() {
                for root in &roots {
                    let Ok(rd) = std::fs::read_dir(root) else {
                        continue;
                    };
                    for entry in rd.flatten() {
                        let bridge = entry.path().join("whorl-inject-ext").join("bridge.js");
                        let Ok(text) = std::fs::read_to_string(&bridge) else {
                            continue;
                        };
                        let Some(url) = extract_js_string(&text, "CTRL_URL =") else {
                            continue;
                        };
                        let Some(tok) = extract_js_string(&text, "TOKEN =") else {
                            continue;
                        };
                        if posted.contains(&tok) {
                            continue;
                        }
                        if post_ready(&url, &tok).await {
                            posted.insert(tok);
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        });
        Self { stop_tx, join }
    }

    async fn stop(self) {
        let _ = self.stop_tx.send(true);
        let _ = self.join.await;
    }
}

fn make_proxy(id: &str, port: i64, country: &str, latency_ms: i64, ok: bool) -> Proxy {
    Proxy {
        id: id.into(),
        name: id.into(),
        protocol: "http".into(),
        host: "127.0.0.1".into(),
        port,
        country: country.into(),
        latency_ms,
        last_check_ok: ok,
        last_check_at: 1,
        ..Proxy::default()
    }
}

fn make_req(window_id: &str, ephemeral: bool) -> AcquireRequest {
    let mut req = AcquireRequest::new(Window {
        id: window_id.into(),
        name: window_id.into(),
        ..Window::default()
    });
    req.ephemeral = Some(ephemeral);
    req.enable_control = false;
    req
}

#[test]
fn config_validation_rejects_zero_concurrency() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let manager = Arc::new(Manager::new(dir.path(), "no-such-kernel"));
    let cfg = PoolConfig {
        max_concurrency: 0,
        ..PoolConfig::default()
    };
    let err = CrawlerPool::new(manager, store, cfg).unwrap_err();
    assert!(matches!(err, PoolError::InvalidConfig(_)), "{err:?}");
}

#[tokio::test]
async fn proxy_selection_round_robin_least_latency_country_and_quota() {
    let dir = tempfile::tempdir().unwrap();
    let kernel = write_fake_kernel(dir.path());
    let store = Store::open(dir.path()).unwrap();
    store
        .put_proxy(make_proxy("px_a", 18081, "us", 90, true))
        .unwrap();
    store
        .put_proxy(make_proxy("px_b", 18082, "US", 25, true))
        .unwrap();
    store
        .put_proxy(make_proxy("px_c", 18083, "jp", 0, true))
        .unwrap();
    let manager = Arc::new(Manager::new(dir.path(), &kernel));
    let responder = ReadyResponder::start(dir.path().to_path_buf());

    // 1. RoundRobin + 地域匹配 + max_sessions_per_proxy 配额限制
    let rr_pool = CrawlerPool::new(
        Arc::clone(&manager),
        store.clone(),
        PoolConfig {
            max_concurrency: 4,
            warm_size: 0,
            max_sessions_per_proxy: 1,
            policy: ProxySelectPolicy::RoundRobin,
            ..PoolConfig::default()
        },
    )
    .unwrap();
    let mut r1 = make_req("win_rr_1", true);
    r1.country_code = Some("us".into());
    let mut r2 = make_req("win_rr_2", true);
    r2.country_code = Some("US".into());
    let mut r3 = make_req("win_rr_3", true);
    r3.country_code = Some("us".into());
    let mut r_fr = make_req("win_fr", true);
    r_fr.country_code = Some("FR".into());

    let s1 = rr_pool.acquire(r1).await.unwrap();
    let s2 = rr_pool.acquire(r2).await.unwrap();
    assert_eq!(s1.proxy_id.as_deref(), Some("px_a"));
    assert_eq!(s2.proxy_id.as_deref(), Some("px_b"));
    assert!(matches!(
        rr_pool.acquire(r3).await,
        Err(PoolError::NoHealthyProxy(_))
    ));
    assert!(matches!(
        rr_pool.acquire(r_fr).await,
        Err(PoolError::NoHealthyProxy(_))
    ));
    rr_pool.shutdown().await.unwrap();

    // 2. LeastLatency（正延迟升序，0 视作次优）
    let ll_pool = CrawlerPool::new(
        manager,
        store,
        PoolConfig {
            max_concurrency: 2,
            warm_size: 0,
            max_sessions_per_proxy: 2,
            policy: ProxySelectPolicy::LeastLatency,
            ..PoolConfig::default()
        },
    )
    .unwrap();
    let best = ll_pool.acquire(make_req("win_ll_1", true)).await.unwrap();
    assert_eq!(best.proxy_id.as_deref(), Some("px_b"));
    let mut r_jp = make_req("win_ll_jp", true);
    r_jp.country_code = Some("JP".into());
    let jp = ll_pool.acquire(r_jp).await.unwrap();
    assert_eq!(jp.proxy_id.as_deref(), Some("px_c"));
    ll_pool.shutdown().await.unwrap();

    responder.stop().await;
}

#[tokio::test]
async fn risk_cooldown_and_auto_rotate_to_backup_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let kernel = write_fake_kernel(dir.path());
    let store = Store::open(dir.path()).unwrap();
    store
        .put_proxy(make_proxy("px_1", 18101, "US", 20, true))
        .unwrap();
    store
        .put_proxy(make_proxy("px_2", 18102, "US", 40, true))
        .unwrap();
    let manager = Arc::new(Manager::new(dir.path(), &kernel));
    let responder = ReadyResponder::start(dir.path().to_path_buf());

    let pool = CrawlerPool::new(
        manager,
        store,
        PoolConfig {
            max_concurrency: 1,
            warm_size: 0,
            policy: ProxySelectPolicy::LeastLatency,
            cooldown_duration: Duration::from_secs(120),
            ..PoolConfig::default()
        },
    )
    .unwrap();

    let s1 = pool.acquire(make_req("win_rot", true)).await.unwrap();
    assert_eq!(s1.proxy_id.as_deref(), Some("px_1"));
    let old_dir = s1.ephemeral_dir.clone().unwrap();
    assert!(old_dir.exists());

    let now_before = now_millis();
    let s2 = pool
        .report_risk_and_rotate(&s1.lease_id, RiskTrigger::Captcha)
        .await
        .unwrap();
    assert_eq!(s2.proxy_id.as_deref(), Some("px_2"));
    assert!(!old_dir.exists(), "旧临时目录应在轮换时彻底清理");
    assert_eq!(pool.stats().total_rotations, 1);

    let health = pool.proxy_health_list();
    let px1 = health.iter().find(|h| h.proxy_id == "px_1").unwrap();
    assert!(!px1.ok);
    assert!(px1.cooldown_until_ms > now_before);

    pool.shutdown().await.unwrap();
    responder.stop().await;
}

#[tokio::test]
async fn runtime_ip_location_pause_switch_pauses_offline_proxy() {
    let dead_port = {
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        ln.local_addr().unwrap().port()
    };
    let dir = tempfile::tempdir().unwrap();
    let kernel = write_fake_kernel(dir.path());
    let store = Store::open(dir.path()).unwrap();
    store
        .put_proxy(make_proxy("px_down", i64::from(dead_port), "US", 15, true))
        .unwrap();
    let manager = Arc::new(Manager::new(dir.path(), &kernel));
    let responder = ReadyResponder::start(dir.path().to_path_buf());

    let pool = CrawlerPool::new(
        manager,
        store,
        PoolConfig {
            max_concurrency: 2,
            warm_size: 0,
            health_check_interval: Duration::from_millis(80),
            max_consecutive_failures: 1,
            cooldown_duration: Duration::from_secs(60),
            ip_location_pause_switch: true,
            ..PoolConfig::default()
        },
    )
    .unwrap();

    let leased = pool.acquire(make_req("win_pause", true)).await.unwrap();
    let eph = leased.ephemeral_dir.clone().unwrap();
    pool.start_background();
    pool.start_background(); // 验证幂等

    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while pool.paused_windows().is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let paused = pool.paused_windows();
    assert_eq!(paused.len(), 1);
    assert_eq!(paused[0].0, "win_pause");
    assert_eq!(paused[0].1, RiskTrigger::ProxyOffline);
    assert_eq!(pool.stats().paused_count, 1);
    assert_eq!(pool.stats().leased, 0);
    assert!(!eph.exists(), "暂停后应清理临时目录");

    pool.shutdown().await.unwrap();
    responder.stop().await;
}

#[tokio::test]
async fn semaphore_concurrency_timeout_ephemeral_cleanup_and_closed() {
    let dir = tempfile::tempdir().unwrap();
    let kernel = write_fake_kernel(dir.path());
    let store = Store::open(dir.path()).unwrap();
    let manager = Arc::new(Manager::new(dir.path(), &kernel));
    let responder = ReadyResponder::start(dir.path().to_path_buf());

    let pool = CrawlerPool::new(
        manager,
        store,
        PoolConfig {
            max_concurrency: 1,
            warm_size: 0,
            acquire_timeout: Duration::from_millis(120),
            ..PoolConfig::default()
        },
    )
    .unwrap();

    let s1 = pool.acquire(make_req("win_sem_1", true)).await.unwrap();
    let dir1 = s1.ephemeral_dir.clone().unwrap();
    assert!(dir1.exists());

    // 并发满载触发 AcquireTimeout
    let err = pool.acquire(make_req("win_sem_2", true)).await.unwrap_err();
    assert!(
        matches!(err, PoolError::AcquireTimeout { timeout_ms: 120 }),
        "{err:?}"
    );

    // 归还后彻底删除临时目录并释放信号量
    pool.release(&s1.lease_id).await.unwrap();
    assert!(!dir1.exists(), "release 必须彻底删除临时目录");
    assert!(matches!(
        pool.release(&s1.lease_id).await,
        Err(PoolError::LeaseNotFound(_))
    ));

    let s2 = pool.acquire(make_req("win_sem_2", true)).await.unwrap();
    let dir2 = s2.ephemeral_dir.clone().unwrap();
    assert!(dir2.exists());

    // shutdown 后清理全部临时目录并拒绝新的 acquire
    pool.shutdown().await.unwrap();
    assert!(!dir2.exists(), "shutdown 必须彻底删除所有活跃临时目录");
    assert_eq!(pool.stats().leased, 0);
    let closed_err = pool.acquire(make_req("win_after", true)).await.unwrap_err();
    assert!(matches!(closed_err, PoolError::Closed), "{closed_err:?}");

    responder.stop().await;
}

#[tokio::test]
async fn direct_bypasses_scheduler_and_never_reuses_proxied_warm_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let kernel = write_fake_kernel(dir.path());
    let store = Store::open(dir.path()).unwrap();
    let proxy = make_proxy("px_us", 18081, "US", 10, true);
    store.put_proxy(proxy.clone()).unwrap();
    let manager = Arc::new(Manager::new(dir.path(), &kernel));
    let responder = ReadyResponder::start(dir.path().to_path_buf());
    let pool = CrawlerPool::new(
        manager,
        store,
        PoolConfig {
            country_code: Some("US".into()),
            warm_size: 1,
            ..PoolConfig::default()
        },
    )
    .unwrap();
    let auto = make_req("win_direct", false);
    let mut direct = auto.clone();
    direct.direct = true;

    let first = pool.acquire(auto.clone()).await.unwrap();
    assert_eq!(first.proxy_id.as_deref(), Some("px_us"));
    pool.release(&first.lease_id).await.unwrap();
    assert_eq!(pool.stats().warm_idle, 1);

    let plain = pool.acquire(direct.clone()).await.unwrap();
    assert!(plain.proxy_id.is_none());
    assert!(plain.country.is_empty());
    assert_eq!(pool.proxy_health_list()[0].in_use, 0);
    assert!(matches!(
        pool.report_risk_and_rotate(&plain.lease_id, RiskTrigger::Timeout)
            .await,
        Err(PoolError::InvalidConfig(_))
    ));
    pool.release(&plain.lease_id).await.unwrap();
    let reused = pool.acquire(direct.clone()).await.unwrap();
    assert_eq!(reused.session.pid, plain.session.pid);
    pool.release(&reused.lease_id).await.unwrap();

    let again = pool.acquire(auto).await.unwrap();
    assert_eq!(again.proxy_id.as_deref(), Some("px_us"));
    pool.release(&again.lease_id).await.unwrap();
    direct.proxy = Some(proxy);
    assert!(matches!(
        pool.acquire(direct).await,
        Err(PoolError::InvalidConfig(_))
    ));
    pool.shutdown().await.unwrap();
    responder.stop().await;
}

#[tokio::test]
async fn warm_queue_reuse_and_dead_session_self_healing() {
    let dir = tempfile::tempdir().unwrap();
    let kernel = write_fake_kernel(dir.path());
    let store = Store::open(dir.path()).unwrap();
    let manager = Arc::new(Manager::new(dir.path(), &kernel));
    let responder = ReadyResponder::start(dir.path().to_path_buf());

    let pool = CrawlerPool::new(
        Arc::clone(&manager),
        store,
        PoolConfig {
            max_concurrency: 2,
            warm_size: 1,
            ephemeral: false,
            ..PoolConfig::default()
        },
    )
    .unwrap();

    let s1 = pool.acquire(make_req("win_warm", false)).await.unwrap();
    let pid1 = s1.session.pid;
    pool.release(&s1.lease_id).await.unwrap();
    assert_eq!(pool.stats().warm_idle, 1);

    // 复用健康预热会话（同 PID）
    let s2 = pool.acquire(make_req("win_warm", false)).await.unwrap();
    assert_eq!(s2.session.pid, pid1);
    assert_eq!(pool.stats().warm_idle, 0);

    // 归还后再模拟内核崩溃，acquire 应自动回收并自增 total_restarts 后重启新进程
    pool.release(&s2.lease_id).await.unwrap();
    assert_eq!(pool.stats().warm_idle, 1);
    manager.close("win_warm").await.unwrap();

    let s3 = pool.acquire(make_req("win_warm", false)).await.unwrap();
    assert_ne!(s3.session.pid, pid1);
    assert!(pool.stats().total_restarts >= 1);

    pool.shutdown().await.unwrap();
    responder.stop().await;
}

#[tokio::test]
async fn acquire_and_risk_rotation_align_window_timezone_to_selected_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let kernel = write_fake_kernel(dir.path());
    let store = Store::open(dir.path()).unwrap();
    let mut px_ny = make_proxy("px_ny", 18281, "US", 20, true);
    px_ny.timezone = "America/New_York".to_string();
    let mut px_jp = make_proxy("px_jp", 18282, "JP", 40, true);
    px_jp.timezone = "Asia/Tokyo".to_string();
    store.put_proxy(px_ny).unwrap();
    store.put_proxy(px_jp).unwrap();

    let manager = Arc::new(Manager::new(dir.path(), &kernel));
    let responder = ReadyResponder::start(dir.path().to_path_buf());
    let pool = CrawlerPool::new(
        manager,
        store,
        PoolConfig {
            max_concurrency: 1,
            warm_size: 0,
            policy: ProxySelectPolicy::RoundRobin,
            cooldown_duration: Duration::from_secs(120),
            ..PoolConfig::default()
        },
    )
    .unwrap();

    let mut req = make_req("win_align_rot", true);
    req.window.location = "ask".to_string();
    let s1 = pool.acquire(req).await.unwrap();
    let first_ny = s1.proxy_id.as_deref() == Some("px_ny");
    assert!(first_ny || s1.proxy_id.as_deref() == Some("px_jp"));
    let (exp_pid1, exp_tz1) = if first_ny {
        ("px_ny", "America/New_York")
    } else {
        ("px_jp", "Asia/Tokyo")
    };
    assert_eq!(s1.proxy_id.as_deref(), Some(exp_pid1));
    let tz1 = s1
        .session
        .args()
        .iter()
        .find(|a| a.starts_with("--fingerprint-timezone="))
        .cloned()
        .unwrap_or_default();
    assert_eq!(tz1, format!("--fingerprint-timezone={exp_tz1}"), "{tz1}");

    let s2 = pool
        .report_risk_and_rotate(&s1.lease_id, RiskTrigger::Captcha)
        .await
        .unwrap();
    let (exp_pid2, exp_tz2, exp_lang2) = if first_ny {
        ("px_jp", "Asia/Tokyo", "--fingerprint-locale=ja-JP")
    } else {
        ("px_ny", "America/New_York", "--fingerprint-locale=en-US")
    };
    assert_eq!(s2.proxy_id.as_deref(), Some(exp_pid2));
    let args2 = s2.session.args();
    assert!(
        args2
            .iter()
            .any(|a| a == &format!("--fingerprint-timezone={exp_tz2}")),
        "轮换后窗口时区参数必须同步变为 {exp_tz2}: {args2:?}"
    );
    assert!(
        args2.iter().any(|a| a.starts_with(exp_lang2)),
        "轮换后语言参数必须同步对齐为 {exp_lang2}: {args2:?}"
    );

    pool.shutdown().await.unwrap();
    responder.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shutdown_closes_leased_and_warm_sessions_concurrently_without_orphans() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    #[cfg(not(windows))]
    let kernel = {
        use std::os::unix::fs::PermissionsExt;
        let p = tmp.path().join("slow-exit-kernel.sh");
        // 收到 SIGTERM 后延时 250ms 退出，模拟真实浏览器关闭耗时。
        std::fs::write(
            &p,
            "#!/bin/sh\ntrap 'sleep 0.25; exit 0' TERM\nwhile true; do sleep 0.05; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    #[cfg(windows)]
    let kernel = write_fake_kernel(tmp.path());

    // 注册 8 个显式代理（已知时区，避免外网探测），验证 shutdown 对 leased 释放代理、对 warm 保持不重复释放。
    let mut proxies = Vec::new();
    for i in 0..8 {
        let px = Proxy {
            id: format!("px_sd_{i}"),
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: 18000 + i as i64,
            timezone: "America/New_York".into(),
            country: "US".into(),
            ..Proxy::default()
        };
        store.put_proxy(px.clone()).expect("put proxy");
        proxies.push(px);
    }

    let mgr = Arc::new(Manager::new(tmp.path(), &kernel));
    let cfg = PoolConfig {
        max_concurrency: 8,
        warm_size: 4,
        acquire_timeout: Duration::from_secs(10),
        health_check_interval: Duration::from_secs(60),
        ephemeral: true,
        ..PoolConfig::default()
    };
    let pool = CrawlerPool::new(Arc::clone(&mgr), store.clone(), cfg).unwrap();
    let responder = ReadyResponder::start(tmp.path().to_path_buf());

    // 并发获取 8 个临时会话：前 4 个释放进 warm_queue（release 时已释放代理），后 4 个保持 leased（shutdown 时释放代理）。
    let mut acquired = Vec::new();
    for (i, px) in proxies.iter().enumerate() {
        let mut req = AcquireRequest::new(Window {
            id: format!("w_sd_{i}"),
            name: format!("sd-{i}"),
            ..Window::default()
        });
        req.proxy = Some(px.clone());
        req.ephemeral = Some(true);
        acquired.push(pool.acquire(req).await.expect("acquire"));
    }
    let eph_dirs: Vec<PathBuf> = acquired
        .iter()
        .filter_map(|s| s.ephemeral_dir.clone())
        .collect();
    assert_eq!(eph_dirs.len(), 8);
    for s in acquired.iter().take(4) {
        pool.release(&s.lease_id).await.expect("release to warm");
    }
    // 确认 shutdown 前 4 个 warm 代理已归零、4 个 leased 代理仍在占用。
    let before = pool.proxy_health_list();
    for i in 0..4 {
        let warm_h = before
            .iter()
            .find(|h| h.proxy_id == format!("px_sd_{i}"))
            .unwrap();
        assert_eq!(warm_h.in_use, 0, "released warm proxy should have in_use=0");
    }
    for i in 4..8 {
        let leased_h = before
            .iter()
            .find(|h| h.proxy_id == format!("px_sd_{i}"))
            .unwrap();
        assert_eq!(
            leased_h.in_use, 1,
            "active leased proxy should have in_use=1"
        );
    }

    let started = std::time::Instant::now();
    pool.shutdown().await.expect("shutdown");
    let elapsed = started.elapsed();
    responder.stop().await;

    assert!(mgr.list().is_empty(), "shutdown 后不得残留活跃会话");
    for h in pool.proxy_health_list() {
        assert_eq!(h.in_use, 0, "shutdown 后不得有未释放的代理: {}", h.proxy_id);
    }
    for dir in &eph_dirs {
        assert!(
            !dir.exists(),
            "shutdown 后不得残留临时目录: {}",
            dir.display()
        );
    }
    #[cfg(not(windows))]
    {
        // 8 × 250ms = 2000ms 串行基线；8 并发应远低于 1000ms（>= 3x 加速）。
        assert!(
            elapsed < Duration::from_millis(1000),
            "SessionPool::shutdown 应并发销毁 8 个慢会话，实际耗时 {elapsed:?}"
        );
    }
    #[cfg(windows)]
    let _ = elapsed;
}
