//! 不依赖真实浏览器的单测（对应 rpa_test.go）；需要 Chromium 内核的用 `#[ignore = "..."]` 标注。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tokio::sync::watch;
use whorl_model::{Account, LogEntry, Run, Script, Step};

use crate::*;

fn collector() -> (Runner, Arc<Mutex<Vec<LogEntry>>>) {
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&logs);
    let runner = Runner {
        port: 1,
        log: Some(Arc::new(move |e| {
            if let Ok(mut v) = sink.lock() {
                v.push(e);
            }
        })),
        ..Runner::default()
    };
    (runner, logs)
}

fn not_cancelled() -> watch::Receiver<bool> {
    let (_tx, rx) = watch::channel(false);
    rx
}

#[test]
fn selectors_for_locks_defaults() {
    let fb = selectors_for(PLATFORM_FACEBOOK);
    assert!(fb.username.contains("#email"));
    assert!(fb.password.contains("#pass"));
    let tw = selectors_for(PLATFORM_TWITTER);
    assert!(tw.username.contains(r#"input[name="text"]"#) || tw.username.contains("autocomplete"));
    let tt = selectors_for(PLATFORM_TIKTOK);
    assert!(tt.username.contains(r#"input[name="username"]"#));
    assert!(tt.password.contains("password"));
    let c = selectors_for("myspace");
    assert!(!c.username.is_empty() && !c.password.is_empty());
    assert_eq!(c, selectors_for(PLATFORM_CUSTOM));
    assert_eq!(
        login_url_for(PLATFORM_FACEBOOK),
        "https://www.facebook.com/login"
    );
    assert_eq!(
        login_url_for(PLATFORM_TWITTER),
        "https://x.com/i/flow/login"
    );
    assert_eq!(
        login_url_for(PLATFORM_TIKTOK),
        "https://www.tiktok.com/login"
    );
    assert_eq!(login_url_for(PLATFORM_CUSTOM), "");
    assert_eq!(login_url_for("myspace"), "");
}

#[test]
fn js_str_escapes_quotes_and_newlines() {
    for input in [
        r#"input[name="text"]"#,
        r#"a'b"c"#,
        "line\nbreak",
        r"back\slash",
        "$(rm -rf /)",
    ] {
        let out = js_str(input);
        assert!(
            out.starts_with('"') && out.ends_with('"'),
            "{input:?} -> {out:?}"
        );
        let body = &out[1..out.len() - 1];
        let bytes = body.as_bytes();
        for (i, b) in bytes.iter().enumerate() {
            if *b == b'"' {
                assert!(i > 0 && bytes[i - 1] == b'\\', "unescaped quote in {out}");
            }
        }
        let parsed: String = serde_json::from_str(&out).expect("valid JSON string");
        assert_eq!(parsed, input);
    }
}

#[test]
fn js_scripts_contain_visible_input_predicate() {
    let script = fillform::FILL_JS.as_str();
    for needle in [
        "tag!=='INPUT' && tag!=='TEXTAREA'",
        "el.disabled || el.readOnly",
        "st.visibility==='hidden'",
        "offsetParent===null",
        "HTMLInputElement.prototype",
        "autocomplete",
        "current-password",
        "input[type=\"email\"]",
        "fallback = true",
        "bubbles:true",
    ] {
        assert!(script.contains(needle), "fill JS missing {needle}");
    }
    assert!(!script.contains("__USABLE__"));
}

#[tokio::test]
async fn fill_rejects_missing_credentials_before_dial() {
    let mut opt = FillOptions {
        account: Account {
            id: "a1".into(),
            platform: PLATFORM_CUSTOM.into(),
            ..Account::default()
        },
        ..FillOptions::default()
    };
    let err = fill(None, 1, opt.clone()).await.unwrap_err().to_string();
    assert!(err.contains("用户名"), "{err}");
    opt.account.username = "u".into();
    let err = fill(None, 1, opt).await.unwrap_err().to_string();
    assert!(err.contains("密码"), "{err}");
}

#[tokio::test]
async fn fill_bad_port_is_readable() {
    let opt = FillOptions {
        account: Account {
            id: "a1".into(),
            username: "u".into(),
            password: "p".into(),
            platform: PLATFORM_CUSTOM.into(),
            ..Account::default()
        },
        timeout: Duration::from_secs(2),
        ..FillOptions::default()
    };
    let err = fill(None, 1, opt).await.unwrap_err().to_string();
    assert!(err.contains("CDP") || err.contains("端口"), "{err}");
}

#[tokio::test]
async fn fill_custom_errors_without_login_url_when_no_form() {
    // 真实浏览器回环：就地起一个 CDP /json/version + WebSocket，返回无表单页面。
    let (port, reply) = mock_cdp(false).await;
    let opt = FillOptions {
        account: Account {
            id: "a1".into(),
            username: "u".into(),
            password: "p".into(),
            platform: PLATFORM_CUSTOM.into(),
            ..Account::default()
        },
        timeout: Duration::from_secs(5),
        ..FillOptions::default()
    };
    let err = fill(None, port, opt).await.unwrap_err();
    let form = err.form_not_found().expect("FormNotFoundError");
    assert!(form.no_login);
    assert_eq!(form.url, "http://127.0.0.1:1/blank");
    assert!(form.to_string().contains("先在内核里打开登录页"));
    assert!(
        form.to_string()
            .contains("页面 URL=http://127.0.0.1:1/blank")
    );
    drop(reply);
}

#[test]
fn form_not_found_message_variants() {
    let a = FormNotFoundError {
        url: "https://x.test/login".into(),
        detail: "username 无".into(),
        no_login: false,
    };
    assert_eq!(
        a.to_string(),
        "页面里没有可填的登录表单（username 无）；页面 URL=https://x.test/login"
    );
    let b = FormNotFoundError {
        no_login: true,
        ..a.clone()
    };
    assert_eq!(
        b.to_string(),
        "页面里没有可填的登录表单（username 无）；先在内核里打开登录页，或在请求里给 loginUrl；页面 URL=https://x.test/login"
    );
}

#[tokio::test]
async fn runner_logs_failure_without_browser() {
    let (r, logs) = collector();
    let script = Script {
        name: "smoke".into(),
        steps: vec![Step {
            action: ACTION_NAVIGATE.into(),
            url: "http://127.0.0.1:1/".into(),
            ..Step::default()
        }],
        on_error: "stop".into(),
        ..Script::default()
    };
    let (status, msg) = r.run(not_cancelled(), &script, "win_x").await;
    assert_eq!(status, RUN_FAILED);
    assert!(!msg.is_empty());
    let logs = logs.lock().expect("logs").clone();
    assert!(logs.len() >= 2, "{logs:?}");
    assert!(logs[0].ok && logs[0].step_index == -1);
    assert!(!logs[logs.len() - 1].ok);
    for (i, e) in logs.iter().enumerate() {
        assert_eq!(e.seq, i as i64 + 1);
        assert_ne!(e.at, 0);
    }
    assert_eq!(logs[0].action, "run");
    assert!(
        logs[0]
            .message
            .starts_with("开始执行「smoke」于环境 win_x（1 步，失败策略 stop）")
    );
    assert!(logs[1].message.starts_with("连接环境失败: "));
}

#[tokio::test]
async fn runner_cancelled_before_start() {
    let (r, logs) = collector();
    let (_tx, rx) = watch::channel(true);
    let script = Script {
        name: "c".into(),
        steps: vec![Step {
            action: "wait".into(),
            value: "10".into(),
            ..Step::default()
        }],
        on_error: "stop".into(),
        ..Script::default()
    };
    let (status, msg) = r.run(rx, &script, "win_y").await;
    assert_eq!(status, RUN_CANCELLED);
    assert_eq!(msg, "用户取消");
    let logs = logs.lock().expect("logs").clone();
    assert!(!logs.is_empty());
    assert_eq!(logs.last().map(|l| l.message.as_str()), Some("已取消"));
}

#[tokio::test]
async fn runner_cancel_during_dial_returns_cancelled() {
    // 起一个接受 TCP 连接但不回包（模拟慢响应 CDP）的本地监听器，
    // 避免 Linux 下关闭端口毫秒级 ECONNREFUSED 在发送取消信号前就结束 dial。
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind stalling listener");
    let stall_port = listener.local_addr().expect("addr").port();
    let stall_task = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            held.push(sock);
        }
    });

    let (mut r, logs) = collector();
    r.port = i32::from(stall_port);
    let (tx, rx) = watch::channel(false);
    let script = Script {
        name: "c".into(),
        steps: vec![Step::default()],
        on_error: "stop".into(),
        ..Script::default()
    };
    let handle = tokio::spawn(async move { r.run(rx, &script, "win_y").await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    tx.send(true).expect("cancel");
    let (status, msg) = handle.await.expect("join");
    stall_task.abort();
    assert_eq!(status, RUN_CANCELLED);
    assert_eq!(msg, "用户取消");
    let logs = logs.lock().expect("logs").clone();
    assert!(logs.len() >= 2);
}

#[tokio::test]
async fn runner_continue_reports_partial_and_step_numbers() {
    // 假 CDP：Runtime.evaluate 返回 "(1)`a;2`b" 时触发 assert 失败，其余成功。
    let (port, server) = mock_cdp(true).await;
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&logs);
    let r = Runner {
        port,
        log: Some(Arc::new(move |e| {
            if let Ok(mut v) = sink.lock() {
                v.push(e);
            }
        })),
        ..Runner::default()
    };
    let script = Script {
        name: "partial".into(),
        steps: vec![
            Step {
                action: ACTION_EVAL.into(),
                value: "1".into(),
                ..Step::default()
            },
            Step {
                action: ACTION_ASSERT.into(),
                value: "false".into(),
                ..Step::default()
            },
            Step {
                action: ACTION_WAIT.into(),
                value: "1".into(),
                timeout: 100,
                ..Step::default()
            },
        ],
        on_error: "continue".into(),
        ..Script::default()
    };
    let (status, msg) = r.run(not_cancelled(), &script, "win_z").await;
    server.abort();
    assert_eq!(status, RUN_PARTIAL);
    assert!(
        msg.starts_with("1/3 步失败（策略 continue）：第 2 步：断言不成立（false 求值得到 false）"),
        "{msg}"
    );
    let logs = logs.lock().expect("logs").clone();
    let last = logs.last().expect("terminal log");
    assert!(!last.ok);
    assert!(
        last.message
            .starts_with("执行完成，共 3 步，其中 1 步失败（策略 continue）：第 2 步；耗时 "),
        "{}",
        last.message
    );
    assert!(last.message.ends_with("ms"), "{}", last.message);
    // 成功步骤的 eval 截断、wait 返回值、日志序号连续。
    let eval_log = logs.iter().find(|l| l.action == "eval").expect("eval log");
    assert!(eval_log.ok);
    let wait_log = logs.iter().find(|l| l.action == "wait").expect("wait log");
    assert_eq!(wait_log.value, "1ms");
    for (i, e) in logs.iter().enumerate() {
        assert_eq!(e.seq, i as i64 + 1);
    }
}

#[tokio::test]
async fn runner_step_validation_and_type_hides_value() {
    let (port, server) = mock_cdp(true).await;
    let (r, logs) = collector();
    let mut r = r;
    r.port = port;
    let script = Script {
        name: "validate".into(),
        steps: vec![
            Step {
                action: ACTION_NAVIGATE.into(),
                ..Step::default()
            },
            Step {
                action: ACTION_CLICK.into(),
                ..Step::default()
            },
            Step {
                action: ACTION_TYPE.into(),
                ..Step::default()
            },
            Step {
                action: ACTION_EVAL.into(),
                ..Step::default()
            },
            Step {
                action: ACTION_ASSERT.into(),
                ..Step::default()
            },
            Step {
                action: "hover".into(),
                ..Step::default()
            },
            Step {
                action: ACTION_TYPE.into(),
                selector: "#user".into(),
                value: "secret".into(),
                ..Step::default()
            },
        ],
        on_error: "continue".into(),
        ..Script::default()
    };
    let (status, msg) = r.run(not_cancelled(), &script, "win_v").await;
    server.abort();
    assert_eq!(status, RUN_PARTIAL);
    let logs = logs.lock().expect("logs").clone();
    let messages: Vec<_> = logs.iter().map(|l| l.message.as_str()).collect();
    assert!(messages.contains(&"navigate 缺 URL"));
    assert!(messages.contains(&"click 缺 selector"));
    assert!(messages.contains(&"type 缺 selector"));
    assert!(messages.contains(&"eval 缺表达式"));
    assert!(messages.contains(&"assert 缺表达式"));
    assert!(messages.iter().any(|m| {
        m.contains("未知动作: \"hover\"（支持 navigate/click/type/wait/eval/screenshot/assert）")
    }));
    let typed = logs
        .iter()
        .find(|l| l.action == "type" && l.ok)
        .expect("typed log");
    assert_eq!(typed.value, "6 字符");
    assert!(!typed.value.contains("secret"));
    assert!(
        msg.starts_with("6/7 步失败（策略 continue）：第 1,2,3,4,5,6 步：navigate 缺 URL"),
        "{msg}"
    );
}

#[tokio::test]
async fn runner_stop_policy_aborts_immediately() {
    let (port, server) = mock_cdp(true).await;
    let (mut r, logs) = collector();
    r.port = port;
    let script = Script {
        name: "stop".into(),
        steps: vec![
            Step {
                action: ACTION_CLICK.into(),
                ..Step::default()
            },
            Step {
                action: ACTION_EVAL.into(),
                value: "1".into(),
                ..Step::default()
            },
        ],
        on_error: "stop".into(),
        ..Script::default()
    };
    let (status, msg) = r.run(not_cancelled(), &script, "win_s").await;
    server.abort();
    assert_eq!(status, RUN_FAILED);
    assert_eq!(msg, "click 缺 selector");
    let logs = logs.lock().expect("logs").clone();
    let last = logs.last().expect("last");
    assert!(!last.ok);
    assert_eq!(last.action, "run");
    assert!(
        last.message
            .starts_with("第 1 步失败，按 stop 策略中止（耗时 "),
        "{}",
        last.message
    );
    assert!(last.message.ends_with("ms）"), "{}", last.message);
    assert_eq!(logs.iter().filter(|l| l.action == "eval").count(), 0);
}

#[tokio::test]
async fn runner_navigate_waits_for_ready_state() {
    let (port, server) = mock_cdp(true).await;
    let (mut r, logs) = collector();
    r.port = port;
    let script = Script {
        name: "nav".into(),
        steps: vec![Step {
            action: ACTION_NAVIGATE.into(),
            url: "https://example.test/login".into(),
            ..Step::default()
        }],
        on_error: "stop".into(),
        ..Script::default()
    };
    let (status, msg) = r.run(not_cancelled(), &script, "win_n").await;
    server.abort();
    assert_eq!(status, RUN_SUCCESS, "{msg}");
    let logs = logs.lock().expect("logs").clone();
    let nav = logs
        .iter()
        .find(|l| l.action == "navigate")
        .expect("nav log");
    assert!(nav.ok);
    assert_eq!(nav.value, "https://example.test/login");
}

#[test]
fn step_validation_actions() {
    assert!(valid_action("navigate"));
    assert!(!valid_action("hover"));
    for a in [
        "navigate",
        "click",
        "type",
        "wait",
        "eval",
        "screenshot",
        "assert",
    ] {
        assert!(valid_action(a));
    }
}

#[test]
fn join_ints_is_one_based_comma_list() {
    assert_eq!(join_ints(&[1]), "1");
    assert_eq!(join_ints(&[2, 4]), "2,4");
    assert_eq!(join_ints(&[1, 2, 3]), "1,2,3");
    assert_eq!(join_ints(&[]), "");
}

#[test]
fn truncate_respects_byte_budget_and_utf8_boundary() {
    assert_eq!(truncate("abc", 3), "abc");
    assert_eq!(truncate("abcd", 3), "abc…");
    assert_eq!(truncate("中文", 4), "中…");
    assert_eq!(truncate("中文", 6), "中文");
}

#[test]
fn run_partial_status_is_finished() {
    let r = Run {
        status: RUN_PARTIAL.into(),
        ..Run::default()
    };
    assert!(r.finished());
    for st in [RUN_SUCCESS, RUN_FAILED, RUN_CANCELLED, RUN_PARTIAL] {
        assert!(
            Run {
                status: st.into(),
                ..Run::default()
            }
            .finished(),
            "{st}"
        );
    }
    for st in ["pending", "running", "", "unknown"] {
        assert!(
            !Run {
                status: st.into(),
                ..Run::default()
            }
            .finished(),
            "{st}"
        );
    }
}

#[test]
fn safe_stamp_replaces_separators() {
    assert_eq!(safe_stamp("win/1\\a:b"), "win_1_a_b");
    assert_eq!(safe_stamp("ab\0cd"), "ab_cd");
    assert_eq!(safe_stamp(""), "win");
    assert_eq!(safe_stamp("env-01_ok"), "env-01_ok");
}

#[test]
fn same_page_compares_host_and_path_only() {
    assert!(same_page(
        "https://x.com/login?next=/feed",
        "https://x.com/login"
    ));
    assert!(same_page("https://X.COM/login", "https://x.com/login"));
    assert!(!same_page("https://x.com/login/", "https://x.com/login"));
    assert!(!same_page("chrome://new-tab-page", "https://x.com/login"));
    assert!(!same_page(
        "chrome-extension://abc/login",
        "https://x.com/login"
    ));
    assert!(!same_page("", "https://x.com/login"));
    assert!(!same_page("https://x.com/login", " "));
    assert!(same_page("https://x.com", "https://x.com/"));
    // Go splitURL 把 file:///tmp/a.html 切出 host=""，same_page 对空 host 一律 false。
    assert!(!same_page("file:///tmp/a.html", "file:///tmp/a.html"));
}

#[test]
fn split_url_keeps_path_and_strips_query() {
    assert_eq!(
        split_url("https://x.com/i/flow/login?next=a#b"),
        ("x.com".into(), "/i/flow/login".into())
    );
    assert_eq!(
        split_url("https://Example.COM"),
        ("example.com".into(), "/".into())
    );
    assert_eq!(
        split_url("file:///tmp/a.html"),
        ("".into(), "/tmp/a.html".into())
    );
    assert_eq!(
        split_url("http://u:p@Host:8080/a?b"),
        ("u:p@host:8080".into(), "/a".into())
    );
}

#[tokio::test]
async fn capture_rejects_missing_session() {
    assert!(matches!(
        capture_png(None, "x").await,
        Err(CaptureError::EmptySession)
    ));
    let sess = CaptureSession {
        port: 0,
        window_id: "w".into(),
    };
    assert!(matches!(
        capture_png(Some(&sess), "x").await,
        Err(CaptureError::NoCdp(0))
    ));
    let err = capture_png(Some(&sess), "x").await.unwrap_err().to_string();
    assert_eq!(err, "会话没有 CDP 连接（端口 0）");
}

#[tokio::test]
async fn capture_png_writes_screenshot_from_fake_cdp() {
    let (port, server) = mock_cdp(true).await;
    let dir = std::env::temp_dir().join(format!("whorl-rpa-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let sess = CaptureSession {
        port,
        window_id: "win/a:b".into(),
    };
    let path = capture_png(Some(&sess), &dir.to_string_lossy())
        .await
        .expect("capture");
    server.abort();
    let name = std::path::Path::new(&path)
        .file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned();
    assert!(
        name.starts_with("win_a_b-") && name.ends_with(".png"),
        "{name}"
    );
    let raw = std::fs::read(&path).expect("png bytes");
    assert_eq!(raw, b"\x89PNG\r\n\x1a\nFAKE");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn fill_and_detect_against_fake_cdp() {
    let (port, server) = mock_cdp(true).await;
    let (found, url) = detect_login_form(None, port, PLATFORM_FACEBOOK)
        .await
        .expect("detect");
    assert!(found);
    assert_eq!(url, "http://127.0.0.1:1/blank");

    let opt = FillOptions {
        account: Account {
            id: "a1".into(),
            username: "alice".into(),
            password: "hunter2".into(),
            platform: PLATFORM_CUSTOM.into(),
            ..Account::default()
        },
        submit: true,
        timeout: Duration::from_secs(5),
        ..FillOptions::default()
    };
    let res = fill(None, port, opt).await.expect("fill");
    server.abort();
    assert_eq!(res.platform, PLATFORM_CUSTOM);
    assert_eq!(res.filled, vec!["username", "password", "submit"]);
    assert_eq!(res.matched.get("username").map(String::as_str), Some("#u"));
    assert_eq!(res.matched.get("password").map(String::as_str), Some("#p"));
    assert_eq!(res.message, "已填入 username / password / submit");
    assert!(!res.navigated);
    let serialized = serde_json::to_string(&res).expect("json");
    assert!(!serialized.contains("alice"));
    assert!(!serialized.contains("hunter2"));
}

#[tokio::test]
async fn detect_login_form_reports_missing_with_url() {
    let (port, server) = mock_cdp(false).await;
    let (found, url) = detect_login_form(None, port, PLATFORM_CUSTOM)
        .await
        .expect("detect");
    server.abort();
    assert!(!found);
    assert_eq!(url, "http://127.0.0.1:1/blank");
}

#[test]
fn go_duration_formats_like_go() {
    assert_eq!(cdp::go_duration(Duration::from_millis(0)), "0s");
    assert_eq!(cdp::go_duration(Duration::from_millis(1)), "1ms");
    assert_eq!(cdp::go_duration(Duration::from_millis(1500)), "1.5s");
    assert_eq!(cdp::go_duration(Duration::from_millis(120)), "120ms");
    assert_eq!(cdp::go_duration(Duration::from_secs(15)), "15s");
}

/// 真实 Chromium 端到端：不依赖真实浏览器不可跑，故标 ignore；
/// 启动带 CDP 调试端口的环境后：`WHORL_RPA_PORT=9222 cargo test -p whorl-rpa -- --ignored`。
#[tokio::test]
#[ignore = "需要真实 Chromium 内核：设置 WHORL_RPA_PORT 指向已启动环境的 CDP 端口后加 --ignored 运行"]
async fn real_chromium_navigate_eval_assert_and_screenshot() {
    let port: i32 = std::env::var("WHORL_RPA_PORT")
        .expect("设置 WHORL_RPA_PORT")
        .parse()
        .expect("WHORL_RPA_PORT 应为整数");
    let dir = std::env::temp_dir().join(format!("whorl-rpa-real-{}", std::process::id()));
    let (mut runner, _logs) = collector();
    runner.port = port;
    runner.screenshot_dir = dir.to_string_lossy().into_owned();
    let script = Script {
        name: "real-smoke".into(),
        steps: vec![
            Step {
                action: ACTION_NAVIGATE.into(),
                url: "about:blank".into(),
                ..Step::default()
            },
            Step {
                action: ACTION_EVAL.into(),
                value: "1+1".into(),
                ..Step::default()
            },
            Step {
                action: ACTION_ASSERT.into(),
                value: "1+1===2".into(),
                ..Step::default()
            },
            Step {
                action: ACTION_SCREENSHOT.into(),
                ..Step::default()
            },
        ],
        on_error: "stop".into(),
        ..Script::default()
    };
    let (status, msg) = runner.run(not_cancelled(), &script, "real-win").await;
    assert_eq!(status, RUN_SUCCESS, "{msg}");
    let shots: Vec<_> = std::fs::read_dir(&dir)
        .expect("截图目录")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("shot-"))
        .collect();
    assert_eq!(shots.len(), 1);
    let png = std::fs::read(shots[0].path()).expect("读截图");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回环假 CDP：`/json/version` 指向同端口 WebSocket，脚本化 Target/Runtime/Page 应答。
/// `with_browser=true` 时提供可用于 Runner/Fill 的页面；false 时探测返回空表单。
async fn mock_cdp(with_browser: bool) -> (i32, tokio::task::JoinHandle<()>) {
    use futures_util::{SinkExt, StreamExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message;

    let http = TcpListener::bind("127.0.0.1:0").await.expect("bind http");
    let port = http.local_addr().expect("addr").port() as i32;
    let ws_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind ws");
    let ws_port = ws_listener.local_addr().expect("addr").port();
    let current_url = Arc::new(Mutex::new("http://127.0.0.1:1/blank".to_string()));
    let handle = tokio::spawn(async move {
        loop {
            tokio::select! {
                r = http.accept() => {
                    let Ok((mut stream, _)) = r else { break };
                    // 读完整个 HTTP 请求头再回包：Windows 环回上带未读数据的 close 会发 RST。
                    let mut req_buf = Vec::new();
                    let mut chunk = [0_u8; 1024];
                    loop {
                        match tokio::io::AsyncReadExt::read(&mut stream, &mut chunk).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                req_buf.extend_from_slice(&chunk[..n]);
                                if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    let body = json!({"webSocketDebuggerUrl": format!("ws://127.0.0.1:{ws_port}/devtools/browser/1")}).to_string();
                    let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                    let _ = tokio::io::AsyncWriteExt::write_all(&mut stream, resp.as_bytes()).await;
                    let _ = tokio::io::AsyncWriteExt::flush(&mut stream).await;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                r = ws_listener.accept() => {
                    let Ok((stream, _)) = r else { break };
                    let current_url = Arc::clone(&current_url);
                    tokio::spawn(async move {
                        let Ok(ws) = tokio_tungstenite::accept_async(stream).await else { return };
                        let (mut sink, mut source) = ws.split();
                        while let Some(Ok(msg)) = source.next().await {
                            let Message::Text(text) = msg else { continue };
                            let v: serde_json::Value = match serde_json::from_str(&text) { Ok(v) => v, Err(_) => continue };
                            let id = v.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
                            let method = v.get("method").and_then(|x| x.as_str()).unwrap_or("");
                            let params = v.get("params").cloned().unwrap_or(json!({}));
                            let result = match method {
                                "Target.getTargets" => json!({"targetInfos": [{"targetId": "t1", "type": "page", "title": "mock", "url": "https://example.test/"}]}),
                                "Target.attachToTarget" => json!({"sessionId": "s1"}),
                                "Target.createTarget" => json!({"targetId": "t2"}),
                                "Runtime.evaluate" => {
                                    let expr = params.get("expression").and_then(|x| x.as_str()).unwrap_or("");
                                    let here = current_url.lock().map(|u| u.clone()).unwrap_or_default();
                                    if expr == "document.readyState" {
                                        json!({"result": {"type": "string", "value": "complete"}})
                                    } else if expr == "location.href" {
                                        json!({"result": {"type": "string", "value": here}})
                                    } else if expr == "1" {
                                        json!({"result": {"type": "number", "value": 1}})
                                    } else if expr == "false" {
                                        json!({"result": {"type": "boolean", "value": false}})
                                    } else if expr == "throw new Error('boom')" {
                                        json!({"exceptionDetails": {"text": "Uncaught", "exception": {"description": "Error: boom"}}})
                                    } else if expr.starts_with("!!document.querySelector") {
                                        json!({"result": {"type": "boolean", "value": with_browser}})
                                    } else if expr.contains("findInput(u)") {
                                        json!({"result": {"type": "object", "value": {
                                            "username": with_browser, "password": with_browser,
                                            "userSel": if with_browser {"#u"} else {""},
                                            "passSel": if with_browser {"#p"} else {""},
                                            "url": here
                                        }}})
                                    } else if expr.contains("var el = findInput(sel)") || expr.contains("var b=document.querySelector(sel)") {
                                        let kind = if expr.ends_with(", \"username\")") { "username" }
                                            else if expr.ends_with(", \"password\")") { "password" }
                                            else if expr.ends_with(", \"type\")") { "type" }
                                            else { "submit" };
                                        if with_browser {
                                            let selector = if expr.contains("var b=document.querySelector(sel)") { "#submit" }
                                                else if kind == "username" { "#u" } else if kind == "password" { "#p" } else { "#user" };
                                            json!({"result": {"type": "object", "value": {"ok": true, "kind": kind, "len": 5, "selector": selector, "fallback": false, "tag": "INPUT"}}})
                                        } else {
                                            json!({"result": {"type": "object", "value": {"ok": false, "err": "no usable input"}}})
                                        }
                                    } else {
                                        json!({"result": {"type": "string", "value": format!("eval:{}", "x".repeat(600))}})
                                    }
                                }
                                "Page.captureScreenshot" => {
                                    use base64::Engine;
                                    json!({"data": base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nFAKE")})
                                }
                                "Page.navigate" => {
                                    if let Some(url) = params.get("url").and_then(|x| x.as_str())
                                        && let Ok(mut cur) = current_url.lock()
                                    {
                                        *cur = url.to_string();
                                    }
                                    json!({})
                                }
                                "Page.enable" => json!({}),
                                other => {
                                    let _ = sink.send(Message::Text(json!({"id": id, "error": {"code": -32601, "message": format!("'{other}' wasn't found")}}).to_string().into())).await;
                                    continue;
                                }
                            };
                            if sink.send(Message::Text(json!({"id": id, "result": result}).to_string().into())).await.is_err() {
                                break;
                            }
                        }
                    });
                }
            }
        }
    });
    (port, handle)
}
