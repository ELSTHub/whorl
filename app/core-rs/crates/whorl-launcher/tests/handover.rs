//! T-03 集成测试：`filter_handover_tabs`、`--start-minimized`、临时 profile 路径解析与关闭清理、
//! 以及 `whorl-proc` 窗口焦点函数对无效句柄的错误处理。

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use whorl_extctl::TabInfo;
use whorl_launcher::handover::filter_handover_tabs;
use whorl_launcher::{DIR_PROFILES, LaunchOpts, Manager, OpenOptions, plan_launch};
use whorl_model::Window;

fn make_window(id: &str) -> Window {
    Window {
        id: id.to_string(),
        name: "handover-test".to_string(),
        os_type: "windows".to_string(),
        language_view: "en-US".to_string(),
        timezone: "UTC".to_string(),
        startup_url: "about:blank".to_string(),
        ..Window::default()
    }
}

fn tab(id: i64, index: i64, url: &str, active: bool) -> TabInfo {
    TabInfo {
        id,
        window_id: 1,
        index,
        url: url.to_string(),
        title: String::new(),
        active,
    }
}

fn fake_chrome_exe() -> PathBuf {
    let cur = std::env::current_exe().expect("current_exe");
    let names: [&str; 2] = if cfg!(windows) {
        ["fake-chrome.exe", "fake_chrome.exe"]
    } else {
        ["fake-chrome", "fake_chrome"]
    };
    for anc in cur.ancestors().skip(1) {
        let mut dirs = vec![anc.join("examples"), anc.to_path_buf()];
        if let Ok(rd) = std::fs::read_dir(anc.join("build")) {
            for e in rd.flatten() {
                let out = e.path().join("out");
                if out.is_dir() {
                    dirs.push(out);
                }
            }
        }
        let mut best: Option<(SystemTime, PathBuf)> = None;
        for dir in &dirs {
            for n in names {
                let p = dir.join(n);
                if let Ok(md) = std::fs::metadata(&p) {
                    let t = md.modified().unwrap_or(UNIX_EPOCH);
                    if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                        best = Some((t, p));
                    }
                }
            }
        }
        if let Some((_, p)) = best {
            return p;
        }
    }
    panic!("找不到 fake-chrome 可执行文件（运行 cargo test -p whorl-launcher 且勿加 --lib）");
}

#[test]
fn filter_handover_tabs_drops_probe_preserves_order_and_adjusts_active_index() {
    // 乱序 index 输入 + 混入本机 /probe、空串、about:blank：应按 index 排序并修正 active_index。
    let tabs = vec![
        tab(3, 3, "https://c.example/path", true),
        tab(1, 0, "http://127.0.0.1:54321/probe", false),
        tab(2, 1, "https://a.example/", false),
        tab(4, 2, "about:blank", false),
        tab(5, 4, "", false),
        tab(6, 5, "https://d.example/probe", false),
    ];
    let (urls, active) = filter_handover_tabs(&tabs, "https://fallback.example/");
    assert_eq!(
        urls,
        vec![
            "https://a.example/",
            "https://c.example/path",
            "https://d.example/probe",
        ]
    );
    assert_eq!(active, 1, "原 index=3 激活页过滤后应落在 index=1");
}

#[test]
fn filter_handover_tabs_active_on_probe_resets_to_zero() {
    let tabs = vec![
        tab(1, 0, "http://localhost:8080/probe?t=1", true),
        tab(2, 1, "https://keep.example/", false),
    ];
    let (urls, active) = filter_handover_tabs(&tabs, "https://fallback.example/");
    assert_eq!(urls, vec!["https://keep.example/"]);
    assert_eq!(active, 0);
}

#[test]
fn filter_handover_tabs_all_filtered_falls_back_to_startup_or_about_blank() {
    let empty_like = vec![
        tab(1, 0, "http://127.0.0.1:12345/probe", true),
        tab(2, 1, "about:blank", false),
        tab(3, 2, "   ", false),
        tab(4, 3, "/probe", false),
    ];

    let (urls, active) = filter_handover_tabs(&empty_like, "https://startup.example/");
    assert_eq!(urls, vec!["https://startup.example/"]);
    assert_eq!(active, 0);

    let (urls_blank, active_blank) = filter_handover_tabs(&empty_like, "about:blank");
    assert_eq!(urls_blank, vec!["about:blank"]);
    assert_eq!(active_blank, 0);

    let (urls_empty, active_empty) = filter_handover_tabs(&[], "");
    assert_eq!(urls_empty, vec!["about:blank"]);
    assert_eq!(active_empty, 0);
}

#[test]
fn start_minimized_only_emitted_when_no_activate_and_headful() {
    let home = tempfile::tempdir().expect("tempdir");
    let w = make_window("win_focus");
    let bin = home
        .path()
        .join("aliasmode-chromium-159.0.8154.34-windows-x64")
        .join("chrome.exe");

    // 1. 默认（no_activate=false, headless=false）：不输出 --start-minimized。
    let default_plan = plan_launch(
        home.path(),
        &w,
        &LaunchOpts {
            bin: Some(bin.clone()),
            headless: false,
            ..LaunchOpts::default()
        },
    )
    .expect("default headful plan");
    assert!(
        !default_plan.args.iter().any(|a| a == "--start-minimized"),
        "默认 headful 不应包含 --start-minimized: {:?}",
        default_plan.args
    );

    // 2. no_activate=true && headless=false：输出 --start-minimized。
    let headful_no_activate = plan_launch(
        home.path(),
        &w,
        &LaunchOpts {
            bin: Some(bin.clone()),
            headless: false,
            no_activate: true,
            ..LaunchOpts::default()
        },
    )
    .expect("headful no_activate plan");
    assert!(
        headful_no_activate
            .args
            .iter()
            .any(|a| a == "--start-minimized"),
        "headful + no_activate 必须输出 --start-minimized: {:?}",
        headful_no_activate.args
    );
    let explained = whorl_kernel::explain(&headful_no_activate.args);
    assert!(
        explained
            .iter()
            .any(|e| e.name == "start-minimized" && e.live && e.note != "标准 Chromium 开关"),
        "start-minimized 应具备中文说明且标记生效"
    );

    // 3. no_activate=true && headless=true：无头模式不输出 --start-minimized。
    let headless_no_activate = plan_launch(
        home.path(),
        &w,
        &LaunchOpts {
            bin: Some(bin),
            headless: true,
            no_activate: true,
            ..LaunchOpts::default()
        },
    )
    .expect("headless no_activate plan");
    assert!(
        !headless_no_activate
            .args
            .iter()
            .any(|a| a == "--start-minimized"),
        "headless 模式不得输出 --start-minimized: {:?}",
        headless_no_activate.args
    );
}

#[test]
fn ephemeral_profile_dir_overrides_plan_launch_user_data_dir() {
    let home = tempfile::tempdir().expect("tempdir");
    let eph = tempfile::tempdir().expect("eph tempdir");
    let eph_dir = eph.path().join("ephemeral_sess_1");
    let w = make_window("win_eph_plan");
    let bin = home
        .path()
        .join("aliasmode-chromium-159.0.8154.34-windows-x64")
        .join("chrome.exe");

    let plan = plan_launch(
        home.path(),
        &w,
        &LaunchOpts {
            bin: Some(bin),
            headless: true,
            ephemeral_profile_dir: Some(eph_dir.clone()),
            ..LaunchOpts::default()
        },
    )
    .expect("ephemeral plan");

    assert_eq!(plan.profile_dir, eph_dir);
    assert_eq!(plan.user_data_dir, eph_dir);
    assert_eq!(plan.cwd, eph_dir);
    let expected_flag = format!("--user-data-dir={}", eph_dir.to_string_lossy());
    assert!(
        plan.args.iter().any(|a| a == &expected_flag),
        "argv 应使用临时目录 {expected_flag}: {:?}",
        plan.args
    );
    assert!(
        !home.path().join(DIR_PROFILES).exists(),
        "使用 ephemeral_profile_dir 不应创建 <home>/profiles"
    );
}

#[tokio::test]
async fn ephemeral_profile_dir_is_cleaned_up_on_session_teardown() {
    let home = tempfile::tempdir().expect("home tempdir");
    let eph_root = tempfile::tempdir().expect("eph root");
    let eph_dir = eph_root.path().join("ephemeral_cleanup_case");
    let w = make_window("win_eph_cleanup");
    let mgr = Manager::new(home.path(), fake_chrome_exe());

    // fake-chrome 不跑扩展/CDP；without_extension() 会快速进入 InjectionUnavailable 销毁路径，
    // 触发 kill_session：杀掉子进程并彻底删除 ephemeral_profile_dir，不污染 <home>/profiles/。
    let err = mgr
        .open(
            &w,
            None,
            OpenOptions::default()
                .with_headless(true)
                .without_extension()
                .with_ready_timeout(Duration::from_millis(200))
                .with_ephemeral_profile_dir(&eph_dir),
        )
        .await
        .expect_err("fake-chrome 无扩展握手应进入销毁路径");
    assert!(err.is_injection_unavailable(), "unexpected error: {err}");
    assert!(
        !eph_dir.exists(),
        "销毁后临时 profile 目录应已递归删除: {}",
        eph_dir.display()
    );
    assert!(
        !home.path().join(DIR_PROFILES).exists(),
        "临时会话不得在 <home>/profiles 下留下任何目录"
    );
}

#[test]
fn proc_window_focus_functions_reject_invalid_handles() {
    assert!(
        whorl_proc::window::send_window_to_background(0).is_err(),
        "handle 0 必须返回 Err"
    );
    assert!(
        whorl_proc::window::bring_window_to_front(0).is_err(),
        "handle 0 必须返回 Err"
    );

    let bogus = u64::MAX - 1;
    assert!(
        whorl_proc::window::send_window_to_background(bogus).is_err(),
        "无效句柄必须返回清晰 Err"
    );
    assert!(
        whorl_proc::window::bring_window_to_front(bogus).is_err(),
        "无效句柄必须返回清晰 Err"
    );
}

#[tokio::test]
async fn ephemeral_profile_dir_is_cleaned_up_when_spawn_fails_midway() {
    let home = tempfile::tempdir().expect("home tempdir");
    let eph_root = tempfile::tempdir().expect("eph root");
    let eph_dir = eph_root.path().join("ephemeral_midway_fail");
    // 用一个实际存在但不可执行的目录作为 kernel 路径，穿过前序文件存在检查后在 ChildGuard::spawn 失败。
    let fake_bin = home.path().join("not-executable-kernel");
    std::fs::write(&fake_bin, b"not a valid binary").expect("write fake bin");

    let w = make_window("win_eph_midway_fail");
    let mgr = Manager::new(home.path(), &fake_bin);
    let err = mgr
        .open(
            &w,
            None,
            OpenOptions::default()
                .with_headless(true)
                .with_control(true)
                .with_ephemeral_profile_dir(&eph_dir),
        )
        .await
        .expect_err("不可执行内核必须在 spawn 阶段报错");
    assert!(
        err.to_string().contains("启动内核失败"),
        "unexpected error: {err}"
    );
    assert!(
        !eph_dir.exists(),
        "spawn 失败早退时也必须清理临时 profile 目录: {}",
        eph_dir.display()
    );
}
