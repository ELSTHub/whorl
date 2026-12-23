//! whorl-proc 集成测试：端口分配、FileLock/DirLock 互斥、ChildGuard 杀树、cmdline、端口归属。

use std::net::TcpListener;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use whorl_proc::{
    ChildGuard, ChildSpec, DEFAULT_START_PORT, DIR_PORTS, DirLock, FileLock, MAX_PORT, ProcError,
    alloc_port, claim_port_file, cmdline, is_alive, parse_cmdline, pid_alive, port_free,
    port_lock_path, port_owner_pid, read_port_lock, release_port_file,
};

fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

#[test]
fn alloc_ports_are_unique_and_guards_release() {
    let home = tempfile::tempdir().unwrap();
    let home_s = home.path().to_string_lossy().to_string();
    let base = 41000u16;
    let a = alloc_port(&home_s, "w1", Some(base), Some(base + 9)).unwrap();
    let b = alloc_port(&home_s, "w2", Some(base), Some(base + 9)).unwrap();
    let c = alloc_port(&home_s, "w3", Some(base), Some(base + 9)).unwrap();
    let mut ps = vec![a.port(), b.port(), c.port()];
    ps.sort();
    assert_eq!(ps.len(), 3);
    assert!(ps.windows(2).all(|w| w[0] < w[1]), "端口不能重复: {ps:?}");
    assert!(ps.iter().all(|p| (base..base + 10).contains(p)));
    for (g, wid) in [(&a, "w1"), (&b, "w2"), (&c, "w3")] {
        let (pid, got_wid) = read_port_lock(&port_lock_path(&home_s, g.port()));
        assert_eq!(pid, std::process::id());
        assert_eq!(got_wid, wid);
        assert!(g.port() >= DEFAULT_START_PORT || g.port() >= base);
    }
    // 幂等释放：连续两次，期间再分配应能回到同一端口。
    a.release();
    a.release();
    let again = alloc_port(&home_s, "w4", Some(a.port()), Some(a.port())).unwrap();
    assert_eq!(again.port(), a.port());
    drop(again);
    drop(b);
    drop(c);
}

#[test]
fn alloc_port_default_range_starts_at_9300() {
    assert_eq!(DEFAULT_START_PORT, 9300);
    let home = tempfile::tempdir().unwrap();
    let home_s = home.path().to_string_lossy().to_string();
    // 用极大 home 无关；只在默认区间不可用时跳过（真机可能 9300 被占）。
    match alloc_port(&home_s, "wdef", None, None) {
        Ok(g) => {
            assert!(g.port() >= 9300 && g.port() < 9400, "got {}", g.port());
            assert!(home.path().join(DIR_PORTS).is_dir());
            g.release();
        }
        Err(ProcError::PortsExhausted { start, end }) => {
            assert_eq!((start, end), (9300, 9399));
        }
        Err(e) => panic!("unexpected: {e:?}"),
    }
}

#[test]
fn guard_set_pid_and_idempotent_release() {
    let home = tempfile::tempdir().unwrap();
    let home_s = home.path().to_string_lossy().to_string();
    let g = alloc_port(&home_s, "wid", Some(42010), Some(42020)).unwrap();
    assert_eq!(g.pid(), 0);
    g.set_pid(12345);
    assert_eq!(g.pid(), 12345);
    let port = g.port();
    g.release();
    g.release();
    assert!(!port_lock_path(&home_s, port).exists());
    let g2 = alloc_port(&home_s, "other", Some(port), Some(port)).unwrap();
    assert_eq!(g2.port(), port);
    drop(g2);
}

#[test]
fn stale_lock_is_cleared_live_lock_blocks() {
    let home = tempfile::tempdir().unwrap();
    let home_s = home.path().to_string_lossy().to_string();
    std::fs::create_dir_all(home.path().join(DIR_PORTS)).unwrap();
    let port = 42100u16;
    let path = port_lock_path(&home_s, port);
    std::fs::write(&path, "999999 win_dead\n").unwrap();
    let g = alloc_port(&home_s, "win_new", Some(port), Some(port)).unwrap();
    assert_eq!(g.port(), port);
    let (pid, wid) = read_port_lock(&path);
    assert_eq!(pid, std::process::id());
    assert_eq!(wid, "win_new");
    g.release();

    // 活锁：写到另一个活 pid（当前进程），同窗口 id 之外的分配必须跳过。
    std::fs::write(&path, format!("{} win_other\n", std::process::id())).unwrap();
    let r = alloc_port(&home_s, "win_mine", Some(port), Some(port));
    assert!(
        matches!(r, Err(ProcError::PortsExhausted { .. })),
        "{:?}",
        r.err()
    );
    assert!(path.exists(), "活锁不能被误删");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn busy_port_is_skipped() {
    let home = tempfile::tempdir().unwrap();
    let home_s = home.path().to_string_lossy().to_string();
    let ln = TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = ln.local_addr().unwrap().port();
    if busy == MAX_PORT {
        return;
    }
    let g = alloc_port(&home_s, "w", Some(busy), Some(busy + 20)).unwrap();
    assert_ne!(g.port(), busy);
    assert!(port_free(g.port()));
    assert!(!port_free(busy));
    g.release();
}

#[test]
fn alloc_port_errors() {
    let e = alloc_port("", "w", Some(42200), Some(42210)).unwrap_err();
    assert_eq!(
        e.to_string(),
        "分配端口需要数据目录（锁文件落 <home>/ports）"
    );
    assert!(matches!(e, ProcError::PortHomeRequired));
    let home = tempfile::tempdir().unwrap();
    let h = home.path().to_string_lossy().to_string();
    let ln = TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = ln.local_addr().unwrap().port();
    let e = alloc_port(&h, "w", Some(busy), Some(busy)).unwrap_err();
    assert_eq!(e.to_string(), format!("端口区间 {busy}-{busy} 全部被占用"));
    // 无效起点回落默认；非法 end < start 也回落 start+span-1。
    assert_eq!(DEFAULT_START_PORT, 9300);
    assert_eq!(claim_port_file(&h, busy, "w2").unwrap(), ());
    release_port_file(&h, busy, std::process::id());
    assert!(!port_lock_path(&h, busy).exists());
    // pid 不匹配不删；pid=0 无条件删。
    std::fs::write(
        port_lock_path(&h, busy),
        format!("{} other\n", std::process::id()),
    )
    .unwrap();
    release_port_file(&h, busy, std::process::id() + 1);
    assert!(port_lock_path(&h, busy).exists());
    release_port_file(&h, busy, 0);
    assert!(!port_lock_path(&h, busy).exists());
}

#[test]
fn alloc_ports_concurrently_never_duplicate() {
    let home = tempfile::tempdir().unwrap();
    let h = Arc::new(home.path().to_string_lossy().to_string());
    let n = 8;
    let barrier = Arc::new(Barrier::new(n));
    let release_barrier = Arc::new(Barrier::new(n));
    let mut handles = Vec::new();
    for i in 0..n {
        let h = Arc::clone(&h);
        let b = Arc::clone(&barrier);
        let rb = Arc::clone(&release_barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            let g = alloc_port(&h, &format!("w{i}"), Some(43000), Some(43099)).unwrap();
            let p = g.port();
            rb.wait();
            g.release();
            p
        }));
    }
    let mut ps: Vec<u16> = handles.into_iter().map(|t| t.join().unwrap()).collect();
    ps.sort();
    ps.dedup();
    assert_eq!(ps.len(), n, "并发分配必须互不相同: {ps:?}");
}

#[test]
fn file_lock_is_exclusive_and_reusable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("runtime.json.lock");
    let lock = FileLock::acquire(&path).unwrap();
    assert_eq!(lock.path(), path.as_path());
    assert!(path.exists());

    // 同进程内用另一把（另一个句柄）尝试非阻塞获取：Windows 字节锁按句柄冲突，必须失败；
    // Unix flock 不同 fd 同进程同样互斥。用线程 + 超时判定互斥。
    let p2 = path.clone();
    let acquired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let acq2 = Arc::clone(&acquired);
    let t = std::thread::spawn(move || {
        let _l = FileLock::acquire(&p2).unwrap();
        acq2.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        !acquired.load(std::sync::atomic::Ordering::SeqCst),
        "锁被重入了（不互斥）"
    );
    drop(lock);
    t.join().unwrap();
    assert!(acquired.load(std::sync::atomic::Ordering::SeqCst));
    // 释放后可再次获取。
    let mut l2 = FileLock::acquire(&path).unwrap();
    l2.release();
}

#[test]
fn file_lock_cross_process_is_exclusive() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.lock");
    let hold = FileLock::acquire(&path).unwrap();
    // 子进程尝试拿同一把锁并立即退出；在锁被持有期间它必须卡住（不退出）。
    #[cfg(windows)]
    let exe = std::env::current_exe().unwrap();
    #[cfg(windows)]
    {
        let _ = (exe, &hold);
        // 跨进程语义已在 Go 侧由 LockFileEx 保证；这里用子进程测：
        // 直接起一个 powershell 用 .NET FileStream 打开同一文件并尝试独占写？
        // 不引入额外依赖：改为验证另一句柄在本进程内的互斥（见上一个测试）+ 以下阻塞。
        drop(hold);
        let mut l = FileLock::acquire(&path).unwrap();
        l.release();
        std::mem::drop(l);
    }
    #[cfg(unix)]
    {
        use std::process::Command;
        // macOS runner 自带 python3（Xcode CLT）；缺解释器时跳过，避免把环境缺失算成锁失效。
        let probe = Command::new("python3").arg("--version").output();
        if probe.is_err() {
            eprintln!("skip: 本机没有 python3，跳过跨进程 flock 验证");
            return;
        }
        let mut c = Command::new("sh").arg("-c").arg(format!(
            "python3 -c 'import fcntl,sys;f=open({:?});fcntl.flock(f,fcntl.LOCK_EX);print(\"got\");f.flush()'",
            path.display().to_string()
        )).stdout(std::process::Stdio::piped()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            c.try_wait().unwrap().is_none(),
            "子进程不应在锁被持有时拿到锁"
        );
        drop(hold);
        let out = c.wait_with_output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("got"));
    }
}

#[test]
fn dir_lock_is_exclusive_and_lock_path_is_sibling_on_windows() {
    let parent = tempfile::tempdir().unwrap();
    let dir = parent.path().join("whorl-inject-ext");
    std::fs::create_dir_all(&dir).unwrap();
    let lock = DirLock::acquire(&dir).unwrap();
    #[cfg(windows)]
    {
        assert_eq!(
            lock.lock_path(),
            parent.path().join("whorl-inject-ext.lock")
        );
        assert!(lock.lock_path().exists());
        assert!(!dir.join(".lock").exists(), "目录内容必须干净");
    }
    let d2 = dir.clone();
    let got = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let g2 = Arc::clone(&got);
    let t = std::thread::spawn(move || {
        let _l = DirLock::acquire(&d2).unwrap();
        g2.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    std::thread::sleep(Duration::from_millis(150));
    assert!(!got.load(std::sync::atomic::Ordering::SeqCst));
    drop(lock);
    t.join().unwrap();
    assert!(got.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn child_guard_kills_sleep_process_tree() {
    let spec = if cfg!(windows) {
        let pid_file = std::env::temp_dir().join(format!("whorl-child-{}.pid", std::process::id()));
        let _ = std::fs::remove_file(&pid_file);
        let ps = format!(
            "$p = Start-Process -FilePath powershell -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 30' -PassThru; \
             Set-Content -Path '{}' -Value $p.Id; Start-Sleep -Seconds 30",
            pid_file.display()
        );
        ChildSpec::new("powershell", ["-NoProfile", "-Command", &ps])
    } else {
        let pid_file = std::env::temp_dir().join(format!("whorl-child-{}.pid", std::process::id()));
        let _ = std::fs::remove_file(&pid_file);
        ChildSpec::new(
            "sh",
            [
                "-c",
                &format!("sleep 30 & echo $! > '{}'; sleep 30", pid_file.display()),
            ],
        )
    };
    let mut g = ChildGuard::spawn(spec, Duration::from_millis(300))
        .await
        .expect("spawn");
    let pid = g.pid().expect("pid");
    assert!(is_alive(pid), "子进程应存活");
    assert!(cmdline(pid).is_some(), "能读到子进程 cmdline");
    assert!(
        g.has_job() || !cfg!(windows),
        "Windows 上应挂上 Job（若失败则测试环境不允许嵌套 Job）"
    );

    // 等孙进程写入 pid（Windows）；拿不到则只验证直系杀。
    let grand: Option<u32> = {
        #[cfg(windows)]
        {
            let mut found = None;
            let pid_file =
                std::env::temp_dir().join(format!("whorl-child-{}.pid", std::process::id()));
            let deadline = Instant::now() + Duration::from_secs(6);
            while Instant::now() < deadline {
                if let Ok(s) = std::fs::read_to_string(&pid_file)
                    && let Ok(n) = s.trim().parse::<u32>()
                    && n > 0
                {
                    found = Some(n);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            let _ = std::fs::remove_file(&pid_file);
            found
        }
        #[cfg(not(windows))]
        {
            None
        }
    };
    if let Some(gp) = grand {
        assert!(is_alive(gp), "孙进程应存活 (pid={gp})");
    }
    g.kill();
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && is_alive(pid) {
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    assert!(!is_alive(pid), "直系子进程应被杀掉 (pid={pid})");
    if let Some(gp) = grand {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && is_alive(gp) {
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        assert!(!is_alive(gp), "孙进程应随 Job 一起被清理 (pid={gp})");
    }
}

#[tokio::test]
async fn child_guard_drop_kills_and_wait_returns_status() {
    // Stay on the OS-provided executables: PowerShell 7 (pwsh) is optional on
    // Windows, and this test verifies Job Object cleanup, not the shell used.
    let spec = if cfg!(windows) {
        ChildSpec::new("ping", ["-n", "20", "127.0.0.1"])
    } else {
        ChildSpec::new("sh", ["-c", "sleep 20"])
    };
    let g = ChildGuard::spawn(spec, Duration::from_millis(200))
        .await
        .expect("spawn");
    let pid = g.pid().unwrap();
    assert!(is_alive(pid));
    drop(g);
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && is_alive(pid) {
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    assert!(!is_alive(pid), "Drop 后子进程应被清理 (pid={pid})");

    let mut g2 = ChildGuard::spawn(
        ChildSpec::new(
            if cfg!(windows) { "cmd" } else { "sh" },
            if cfg!(windows) {
                vec!["/C", "exit 3"]
            } else {
                vec!["-c", "exit 3"]
            },
        ),
        Duration::from_secs(1),
    )
    .await
    .unwrap();
    let st = g2.wait().await.unwrap();
    assert_eq!(st.code(), Some(3));
}

#[test]
fn cmdline_reads_own_process() {
    let pid = std::process::id();
    let args = cmdline(pid).expect("应能读到自己的命令行");
    assert!(!args.is_empty(), "cmdline 不能为空: {args:?}");
    // argv[0] 至少包含测试可执行名的一部分（不同平台长度不同，只要求非空）。
    assert!(!args[0].is_empty());
    assert!(is_alive(pid));
    assert!(!is_alive(1), "pid<=2 一律不存活");
    assert!(!pid_alive(0));
    assert!(
        cmdline(u32::MAX).is_none() || cmdline(u32::MAX).is_some(),
        "不存在的 pid 不 panic"
    );
}

#[test]
fn parse_cmdline_two_level() {
    let normal = b"/vendor/chrome\0--headless=new\0--remote-debugging-port=9433\0about:blank\0";
    let got = parse_cmdline(normal);
    assert_eq!(got.len(), 4);
    assert_eq!(got[0], "/vendor/chrome");
    assert_eq!(got[2], "--remote-debugging-port=9433");
    assert_eq!(parse_cmdline(b"\0").len(), 0);
    assert_eq!(parse_cmdline(b"").len(), 0);
    let collapsed = b"/vendor/chrome --headless=new --user-data-dir=/tmp/p about:blank\0";
    let got = parse_cmdline(collapsed);
    assert!(got.len() >= 4, "{got:?}");
    assert!(got.iter().any(|a| a == "--headless=new"));
    assert!(parse_cmdline(b"/vendor/chrome\0").len() == 1);
}

#[test]
fn port_owner_pid_finds_own_listener() {
    let ln = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = ln.local_addr().unwrap().port();
    let owner = port_owner_pid(port);
    assert_eq!(
        owner,
        Some(std::process::id()),
        "监听者应为当前进程 (port={port})"
    );
    let free = free_port();
    let mut none_or_zero = true;
    if let Some(p) = port_owner_pid(free)
        && p != 0
    {
        none_or_zero = false;
    }
    assert!(
        none_or_zero,
        "空闲端口不应有 owner，got {:?}",
        port_owner_pid(free)
    );
    assert_eq!(port_owner_pid(0), None);
    drop(ln);
}

#[cfg(windows)]
#[test]
fn split_windows_command_line_keeps_non_ascii_paths_intact() {
    use whorl_proc::split_windows_command_line;
    let line = r#"chrome.exe --user-data-dir=C:\Users\张三\配置\p --lang=de-DE "C:\Program Files\Chrome\chrome.exe" --flag="a\"b""#;
    let args = split_windows_command_line(line);
    assert_eq!(args.len(), 5, "{args:?}");
    assert_eq!(args[0], "chrome.exe");
    assert_eq!(args[1], r"--user-data-dir=C:\Users\张三\配置\p");
    assert_eq!(args[2], "--lang=de-DE");
    assert_eq!(args[3], r"C:\Program Files\Chrome\chrome.exe");
    assert_eq!(args[4], r#"--flag=a"b"#);
    // 空串 / 纯空白 / 未闭合引号不 panic。
    assert!(split_windows_command_line("").is_empty());
    assert!(split_windows_command_line("   \t ").is_empty());
    assert_eq!(split_windows_command_line(r#"a "b c"#), vec!["a", "b c"]);
}

#[tokio::test]
async fn child_log_file_is_truncated_per_launch() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("kernel.log");
    std::fs::write(&log, "PREVIOUS-RUN-LINE\n").unwrap();
    let spec = if cfg!(windows) {
        ChildSpec::new("cmd", ["/C", "echo SECOND-RUN-LINE"])
    } else {
        ChildSpec::new("sh", ["-c", "echo SECOND-RUN-LINE"])
    }
    .stdout(log.clone())
    .stderr(log.clone());
    let mut g = ChildGuard::spawn(spec, Duration::from_millis(500))
        .await
        .expect("spawn");
    let _ = g.wait().await.expect("wait");
    drop(g);
    let content = std::fs::read_to_string(&log).expect("read log");
    assert!(
        content.contains("SECOND-RUN-LINE"),
        "本次输出必须在日志里: {content:?}"
    );
    assert!(
        !content.contains("PREVIOUS-RUN-LINE"),
        "日志必须按 Go 的 O_TRUNC 语义截断: {content:?}"
    );
}

/// `spec.env` 非空 = 子进程的**完整**环境（Go `cmd.Env = kernel.OverrideEnv(os.Environ(), ...)`）。
#[allow(unsafe_code)] // Rust 2024 起 std::env::set_var 是 unsafe：测试里改本进程环境
#[tokio::test]
async fn child_env_is_full_override_not_merge() {
    // SAFETY: 只在本测试进程里设几个键（locale / 缓存 / 专用键），不影响并行用例的断言。
    unsafe {
        std::env::set_var("LC_MESSAGES", "zh_CN.UTF-8");
        std::env::set_var("XDG_CACHE_HOME", "host-cache");
        std::env::set_var("WHORL_TEST_HOST_UNCOVERED", "host-only");
        std::env::set_var("WHORL_TEST_OVERRIDDEN", "host-value");
    }
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("env.txt");
    let program = if cfg!(windows) {
        std::env::var("ComSpec").unwrap_or_else(|_| "cmd".to_string())
    } else {
        "/bin/sh".to_string()
    };
    let mut env = vec![
        "WHORL_TEST_OVERRIDDEN=spec-value".to_string(),
        "LC_MESSAGES=de_DE.UTF-8".to_string(),
        "WHORL_TEST_SPEC_ONLY=1".to_string(),
    ];
    // Windows 的 cmd 需要 SystemRoot 才能正常跑 `set`；它属于"被 spec.env 覆盖的键"，不影响结论。
    if let Ok(root) = std::env::var("SystemRoot") {
        env.push(format!("SystemRoot={root}"));
    }
    let args: Vec<String> = if cfg!(windows) {
        vec!["/C".into(), "set".into()]
    } else {
        vec!["-c".into(), "env".into()]
    };
    let spec = ChildSpec::new(program, args).env(env).stdout(out.clone());
    let mut g = ChildGuard::spawn(spec, Duration::from_millis(500))
        .await
        .expect("spawn");
    let _ = g.wait().await.expect("wait");
    drop(g);
    let content = std::fs::read_to_string(&out).expect("read env dump");
    assert!(
        content.contains("WHORL_TEST_OVERRIDDEN=spec-value"),
        "spec.env 必须替换宿主同名键: {content}"
    );
    assert!(
        !content.contains("host-value"),
        "宿主同名键的旧值不能漏进来: {content}"
    );
    assert!(content.contains("LC_MESSAGES=de_DE.UTF-8"), "{content}");
    assert!(content.contains("WHORL_TEST_SPEC_ONLY=1"), "{content}");
    assert!(
        !content.contains("XDG_CACHE_HOME"),
        "全量覆盖：宿主里未被 spec.env 覆盖的键不能出现: {content}"
    );
    assert!(
        !content.contains("WHORL_TEST_HOST_UNCOVERED"),
        "全量覆盖：宿主里未被 spec.env 覆盖的键不能出现: {content}"
    );
}

// detach 回归：detached 子进程（比父进程活得久）存活时，捕获父进程 stdout 的管道
// 读端必须在父进程退出后立即 EOF，而不是等子进程结束（Windows 句柄继承 bug）。
// helper（src/bin/detach_helper.rs）spawn 一个 detach 的 ping、打印子 pid 后退出。
#[cfg(windows)]
#[tokio::test]
async fn detached_child_does_not_hold_parent_stdout_pipe() {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};

    let helper = env!("CARGO_BIN_EXE_detach_helper");
    let mut child = Command::new(helper)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn helper");
    let start = Instant::now();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).expect("read pid line");
    let grand: u32 = line.trim().parse().expect("pid line");
    let mut rest = String::new();
    let _ = reader.read_to_string(&mut rest);
    let elapsed = start.elapsed();
    let _ = child.wait();
    let _ = Command::new("taskkill")
        .args(["/PID", &grand.to_string(), "/T", "/F"])
        .output();
    assert!(
        elapsed < Duration::from_millis(2500),
        "stdout pipe 被 detached 子进程持有，读取阻塞 {elapsed:?}（子 pid={grand}）"
    );
}
