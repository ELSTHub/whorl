//! End-to-end checks for the unified `Whorl` executable.
//!
//! The same image must act as the backend CLI when invoked as
//! `Whorl CLI <command>` (case-insensitive marker) without starting a desktop
//! window or requiring any sidecar binary.

use std::io::BufRead as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn unified() -> &'static str {
    env!("CARGO_BIN_EXE_Whorl")
}

fn run_cli(home: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(unified())
        .args(args)
        .env("WHORL_HOME", home)
        .env_remove("WHORL_KERNEL_DIR")
        .env_remove("WHORL_DESKTOP_HTTP_ADDR")
        .stdin(Stdio::null())
        .output()
        .expect("spawn unified Whorl executable")
}

fn isolated_home() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "whorl-unified-it-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).expect("create temp home");
    dir
}

fn free_loopback_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

/// 桌面壳、CLI 与 installer 共用的包版本，必须与仓库 tag 一致。
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[test]
fn cli_marker_prints_version_and_propagates_exit_codes() {
    for argv in [
        &["CLI", "--version"][..],
        &["CLI", "version"],
        &["cli", "--version"],
    ] {
        let started = Instant::now();
        let out = run_cli(std::env::temp_dir().as_path(), argv);
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "CLI mode must not fall back to the desktop event loop: {argv:?} took {:?}",
            started.elapsed()
        );
        assert_eq!(out.status.code(), Some(0), "argv={argv:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("whorl {}\n", app_version())
        );
        assert!(
            out.stderr.is_empty(),
            "unexpected stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let help = run_cli(std::env::temp_dir().as_path(), &["CLI", "--help"]);
    assert_eq!(help.status.code(), Some(0));
    let help_text = String::from_utf8_lossy(&help.stderr);
    assert!(help_text.contains("用法: whorl <命令> [参数]"));
    assert!(help_text.contains("Whorl CLI <命令> [参数]"));
    assert!(help.stdout.is_empty(), "help goes to stderr by contract");

    let bogus = run_cli(std::env::temp_dir().as_path(), &["CLI", "bogus"]);
    assert_eq!(bogus.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&bogus.stderr).starts_with("未知子命令: bogus"),
        "stderr={}",
        String::from_utf8_lossy(&bogus.stderr)
    );
}

#[test]
fn cli_mode_drives_the_same_embedded_backend_against_isolated_home() {
    let home = isolated_home();

    let key_out = run_cli(&home, &["CLI", "apikey", "--json"]);
    assert_eq!(key_out.status.code(), Some(0));
    let key_json: serde_json::Value =
        serde_json::from_slice(&key_out.stdout).expect("apikey --json must be pure JSON");
    let key = key_json["value"].as_str().expect("value field");
    assert!(key.starts_with("whorl_"), "unexpected key shape");

    let create = run_cli(
        &home,
        &[
            "CLI",
            "create",
            "--name",
            "unified-it",
            "--os",
            "windows",
            "--count",
            "2",
        ],
    );
    assert_eq!(
        create.status.code(),
        Some(0),
        "create failed: {}",
        String::from_utf8_lossy(&create.stderr)
    );

    let list = run_cli(&home, &["CLI", "list", "--json"]);
    assert_eq!(list.status.code(), Some(0));
    let list_json: serde_json::Value =
        serde_json::from_slice(&list.stdout).expect("list --json must be pure JSON");
    assert_eq!(list_json["total"], 2);

    assert!(
        home.join("main-store.json").is_file(),
        "CLI must use the isolated WHORL_HOME store"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn internal_miniblink_host_routes_to_cli_without_marker_or_window() {
    let out = run_cli(std::env::temp_dir().as_path(), &["__miniblink-host"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("miniblink-host:") && stderr.contains("--config"),
        "expected MiniBlink host usage error, got: {stderr}"
    );
}

#[test]
fn cli_serve_mode_starts_standalone_loopback_http_server() {
    let home = isolated_home();
    let port = free_loopback_port();
    let mut child = Command::new(unified())
        .args(["CLI", "serve", "--port", &port.to_string(), "--home"])
        .arg(&home)
        .env_remove("WHORL_KERNEL_DIR")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn Whorl CLI serve");

    // The banner precedes listener startup. Keep draining stdout after the URL
    // so the child can finish printing without a broken pipe.
    let stdout = child.stdout.take().expect("piped stdout");
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut sent = false;
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            if !sent
                && let Some(url) = line
                    .split_whitespace()
                    .find(|token| token.starts_with("http://127.0.0.1:"))
            {
                let _ = tx.send(url.to_string());
                sent = true;
            }
        }
    });

    let url = rx
        .recv_timeout(Duration::from_secs(30))
        .unwrap_or_else(|e| {
            let _ = child.kill();
            let _ = child.wait();
            panic!("CLI serve did not print its loopback address: {e}");
        });
    assert!(
        url.ends_with(&format!(":{port}")),
        "unexpected bound URL {url} (wanted port {port})"
    );

    let status = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
        .block_on(async {
            let client = reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(3))
                .build()
                .expect("http client");
            let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
            loop {
                if child.try_wait().ok().flatten().is_some() {
                    break None;
                }
                if let Ok(resp) = client.get(format!("{url}/health")).send().await
                    && resp.status().is_success()
                {
                    break Some(resp.status().as_u16());
                }
                if tokio::time::Instant::now() >= deadline {
                    break None;
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        });
    let _ = child.kill();
    let _ = child.wait();
    reader.join().expect("drain CLI stdout");
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(status, Some(200), "standalone /health failed");
}
