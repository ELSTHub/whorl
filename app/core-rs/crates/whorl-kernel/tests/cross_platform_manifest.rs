//! 跨平台 `kernel-manifest.json` 解析、目标筛选、macOS `.app` 探测与 SHA256 拒绝路径。

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use whorl_kernel::download::{file_sha256, verify_file};
use whorl_kernel::{
    Entry, InstallOptions, KERNEL_MAJOR_CURRENT, KernelError, MACOS_EXEC_CANDIDATES,
    PLATFORM_LINUX, PLATFORM_MACOS, PLATFORM_WINDOWS, TARGET_LINUX_X64, TARGET_MACOS_ARM64,
    TARGET_MACOS_X64, TARGET_WINDOWS_X64, current_target, exec_candidates_for_target,
    find_installed_exec, find_installed_exec_for, install, load_manifest_source,
    parse_manifest_json, platform_for, select_entry_for_target, target_for,
};

const ALL_TARGETS: [&str; 4] = [
    TARGET_WINDOWS_X64,
    TARGET_MACOS_ARM64,
    TARGET_MACOS_X64,
    TARGET_LINUX_X64,
];

fn example_manifest_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("docs")
        .join("kernel-manifest.example.json")
}

fn sha_of(bytes: &[u8]) -> String {
    whorl_kernel::download::sha256_reader(bytes).expect("sha256")
}

struct FakeServer {
    addr: String,
    hits: Arc<AtomicUsize>,
}

impl FakeServer {
    fn start(status: u16, body: Vec<u8>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { break };
                hits_bg.fetch_add(1, Ordering::SeqCst);
                {
                    let Ok(clone) = s.try_clone() else { continue };
                    let mut reader = BufReader::new(clone);
                    let mut line = String::new();
                    while reader.read_line(&mut line).unwrap_or(0) > 0 {
                        if line == "\r\n" || line == "\n" {
                            break;
                        }
                        line.clear();
                    }
                }
                let reason = if status == 200 { "OK" } else { "ERR" };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
                let _ = s.flush();
            }
        });
        Self { addr, hits }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

#[test]
fn example_manifest_parses_and_covers_all_targets() {
    let raw = fs::read_to_string(example_manifest_path()).expect("read example manifest");
    let m = parse_manifest_json(&raw).expect("example manifest must be valid");
    assert_eq!(m.schema_version, 1);
    assert!(!m.updated_at.is_empty());
    assert_eq!(m.entries.len(), 4);
    for t in ALL_TARGETS {
        let e = select_entry_for_target(&m.entries, Some("150.0.7871.186"), t)
            .unwrap_or_else(|| panic!("missing target {t}"));
        assert_eq!(e.target, t);
        assert!(e.url.starts_with("https://releases.example.com/"));
        assert_eq!(e.sha256.len(), 64);
        assert_eq!(e.min_major, KERNEL_MAJOR_CURRENT);
    }
    let mac = select_entry_for_target(&m.entries, None, TARGET_MACOS_ARM64).expect("mac arm64");
    assert_eq!(mac.exec_rel_path, "Chromium.app/Contents/MacOS/Chromium");
    let mac_x = select_entry_for_target(&m.entries, None, TARGET_MACOS_X64).expect("mac x64");
    assert_eq!(mac_x.arch, "x64");
    let win = select_entry_for_target(&m.entries, None, TARGET_WINDOWS_X64).expect("win");
    assert_eq!(win.arch, "x64");
    let lin = select_entry_for_target(&m.entries, None, TARGET_LINUX_X64).expect("linux");
    assert_eq!(lin.platform, "linux");
    // 不存在的版本返回 None，而不是回退到别的版本。
    assert!(select_entry_for_target(&m.entries, Some("999.0.0.0"), TARGET_WINDOWS_X64).is_none());
    // 不存在的目标返回 None。
    assert!(select_entry_for_target(&m.entries, None, "freebsd-x64").is_none());
}

#[test]
fn load_manifest_source_supports_local_path_and_file_url() {
    let p = example_manifest_path();
    let from_path = load_manifest_source(&p.to_string_lossy()).expect("local path");
    assert_eq!(from_path.entries.len(), 4);
    let url = format!("file:///{}", p.to_string_lossy().replace('\\', "/"));
    let from_url = load_manifest_source(&url).expect("file url");
    assert_eq!(from_path, from_url);
    assert!(load_manifest_source("  ").is_err());
    let missing = p.with_file_name("definitely-missing.json");
    assert!(load_manifest_source(&missing.to_string_lossy()).is_err());
}

#[test]
fn parse_manifest_accepts_bare_array_and_normalizes_sha() {
    let raw = r#"[
        {
            "version": "1.0.0.0",
            "platform": "linux",
            "url": "https://releases.example.com/a.zip",
            "sha256": "0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF",
            "sizeBytes": 10
        }
    ]"#;
    let m = parse_manifest_json(raw).expect("bare array");
    assert_eq!(m.schema_version, 0);
    assert_eq!(m.entries.len(), 1);
    assert_eq!(
        m.entries[0].sha256,
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    );
    // 旧式条目（platform=linux）能按 linux-x64 命中，但不会被别的架构命中。
    assert!(select_entry_for_target(&m.entries, None, TARGET_LINUX_X64).is_some());
    assert!(!select_entry_for_target(&m.entries, None, TARGET_WINDOWS_X64).is_some());
    assert!(!select_entry_for_target(&m.entries, None, TARGET_MACOS_ARM64).is_some());
}

#[test]
fn parse_manifest_rejects_bad_fields_with_index() {
    let good_sha = "a".repeat(64);
    let base = |sha: &str, url: &str, size: i64| {
        format!(
            r#"{{"entries":[{{"version":"1.0.0.0","platform":"linux","url":"{url}","sha256":"{sha}","sizeBytes":{size}}}]}}"#
        )
    };
    let err = parse_manifest_json(&base(
        &"a".repeat(63),
        "https://releases.example.com/a.zip",
        1,
    ))
    .expect_err("short sha");
    assert!(err.starts_with("entries[0]:"), "unexpected: {err}");
    assert!(err.contains("sha256"), "unexpected: {err}");

    let err = parse_manifest_json(&base(
        &"g".repeat(64),
        "https://releases.example.com/a.zip",
        1,
    ))
    .expect_err("non-hex sha");
    assert!(err.starts_with("entries[0]:"), "unexpected: {err}");
    assert!(err.contains("sha256"), "unexpected: {err}");

    let err = parse_manifest_json(&base(&good_sha, "", 1)).expect_err("empty url");
    assert!(err.starts_with("entries[0]:"), "unexpected: {err}");
    assert!(err.contains("url"), "unexpected: {err}");

    let err = parse_manifest_json(&base(&good_sha, "https://releases.example.com/a.zip", 0))
        .expect_err("zero size");
    assert!(err.starts_with("entries[0]:"), "unexpected: {err}");
    assert!(err.contains("sizeBytes"), "unexpected: {err}");

    let err = parse_manifest_json(&base(&good_sha, "https://releases.example.com/a.zip", -5))
        .expect_err("negative size");
    assert!(err.contains("sizeBytes"), "unexpected: {err}");

    let err = parse_manifest_json(r#"{"entries":[{"version":"","url":"u"}]}"#)
        .expect_err("missing version takes precedence");
    assert!(err.contains("version"), "unexpected: {err}");

    let err = parse_manifest_json(
        r#"{"entries":[
            {"version":"1.0.0.0","url":"https://releases.example.com/a.zip","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","sizeBytes":1},
            {"version":"1.0.0.1","url":"https://releases.example.com/b.zip","sha256":"bad","sizeBytes":1}
        ]}"#,
    )
    .expect_err("second entry invalid");
    assert!(err.starts_with("entries[1]:"), "unexpected: {err}");
    assert!(parse_manifest_json("").is_err());
    assert!(parse_manifest_json("not json").is_err());
}

#[test]
fn select_prefers_exact_target_over_platform_arch_and_legacy() {
    let entries = vec![
        Entry {
            version: "2.0.0.0".into(),
            platform: PLATFORM_MACOS.into(),
            arch: String::new(),
            target: String::new(),
            url: "https://releases.example.com/legacy.tar.gz".into(),
            sha256: "1".repeat(64),
            size_bytes: 1,
            ..Entry::default()
        },
        Entry {
            version: "2.0.0.0".into(),
            platform: PLATFORM_MACOS.into(),
            arch: "arm64".into(),
            target: String::new(),
            url: "https://releases.example.com/arch.tar.gz".into(),
            sha256: "2".repeat(64),
            size_bytes: 1,
            ..Entry::default()
        },
        Entry {
            version: "2.0.0.0".into(),
            platform: PLATFORM_MACOS.into(),
            arch: "arm64".into(),
            target: TARGET_MACOS_ARM64.into(),
            url: "https://releases.example.com/exact.tar.gz".into(),
            sha256: "3".repeat(64),
            size_bytes: 1,
            ..Entry::default()
        },
    ];
    let got = select_entry_for_target(&entries, None, TARGET_MACOS_ARM64).expect("select");
    assert_eq!(got.url, "https://releases.example.com/exact.tar.gz");

    // 去掉精确 target 条目后落在 platform+arch 上；只有旧式条目时也能按 os 命中。
    let without_exact = &entries[..2];
    let got = select_entry_for_target(without_exact, None, TARGET_MACOS_ARM64).expect("arch");
    assert_eq!(got.url, "https://releases.example.com/arch.tar.gz");
    // 只有旧式条目（platform=linux）时按 linux-x64 命中，macos 旧式条目不参与回退。
    let legacy_linux = vec![Entry {
        version: "2.0.0.0".into(),
        platform: PLATFORM_LINUX.into(),
        url: "https://releases.example.com/legacy-linux.tar.xz".into(),
        sha256: "4".repeat(64),
        size_bytes: 1,
        ..Entry::default()
    }];
    let got = select_entry_for_target(&legacy_linux, None, TARGET_LINUX_X64).expect("legacy");
    assert_eq!(got.url, "https://releases.example.com/legacy-linux.tar.xz");
    let legacy_only = &entries[..1];
    assert!(select_entry_for_target(legacy_only, None, TARGET_MACOS_X64).is_none());
    assert!(select_entry_for_target(legacy_only, None, TARGET_MACOS_ARM64).is_none());
}

#[test]
fn target_and_platform_helpers() {
    assert_eq!(platform_for("macos"), PLATFORM_MACOS);
    assert_eq!(platform_for("windows"), PLATFORM_WINDOWS);
    assert_eq!(platform_for("linux"), PLATFORM_LINUX);
    assert_eq!(platform_for("freebsd"), PLATFORM_LINUX);
    assert_eq!(target_for("windows", "x86_64"), TARGET_WINDOWS_X64);
    assert_eq!(target_for("macos", "arm64"), TARGET_MACOS_ARM64);
    assert_eq!(target_for("macos", "aarch64"), TARGET_MACOS_ARM64);
    assert_eq!(target_for("macos", "x86_64"), TARGET_MACOS_X64);
    assert_eq!(target_for("linux", "x86_64"), TARGET_LINUX_X64);
    assert_eq!(target_for("freebsd", "x86_64"), TARGET_LINUX_X64);
    let cur = current_target();
    assert!(
        ALL_TARGETS.contains(&cur),
        "unexpected current target {cur}"
    );
    assert_eq!(
        cur,
        target_for(std::env::consts::OS, std::env::consts::ARCH)
    );
    let mac_cands = exec_candidates_for_target(TARGET_MACOS_ARM64);
    assert_eq!(mac_cands[0], MACOS_EXEC_CANDIDATES[0]);
    assert!(mac_cands.contains(&"chrome"));
}

#[test]
fn macos_app_bundle_exec_discovery() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("kernel");
    let app_exec = root
        .join("Chromium.app")
        .join("Contents")
        .join("MacOS")
        .join("Chromium");
    fs::create_dir_all(app_exec.parent().expect("parent")).expect("mkdir");
    fs::write(&app_exec, b"macho-binary\n").expect("write exec");

    let found = find_installed_exec(&root).expect("find .app exec");
    assert_eq!(found, app_exec);
    let found_for = find_installed_exec_for(TARGET_MACOS_ARM64, &root).expect("find for arm64");
    assert_eq!(found_for, app_exec);
    let found_x64 = find_installed_exec_for(TARGET_MACOS_X64, &root).expect("find for x64");
    assert_eq!(found_x64, app_exec);
    // Windows 目标不认 .app，返回 None。
    assert!(find_installed_exec_for(TARGET_WINDOWS_X64, &root).is_none());
    assert!(!found_for.is_relative());

    // Google Chrome for Testing 的 .app 也能识别。
    let other = tmp.path().join("ct");
    let gct = other
        .join("Google Chrome for Testing.app")
        .join("Contents")
        .join("MacOS")
        .join("Google Chrome for Testing");
    fs::create_dir_all(gct.parent().expect("parent")).expect("mkdir");
    fs::write(&gct, b"gct-binary\n").expect("write");
    assert_eq!(
        find_installed_exec_for(TARGET_MACOS_ARM64, &other).expect("find gct"),
        gct
    );

    // 空文件不算数。
    let empty = tmp.path().join("empty");
    fs::create_dir_all(&empty).expect("mkdir");
    fs::write(empty.join("chrome"), b"").expect("write empty");
    assert!(find_installed_exec(&empty).is_none());
    assert!(find_installed_exec_for(TARGET_LINUX_X64, &empty).is_none());
}

#[test]
fn macos_app_sha256_mismatch_is_rejected() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("installed");
    let app_exec = root
        .join("Chromium.app")
        .join("Contents")
        .join("MacOS")
        .join("Chromium");
    fs::create_dir_all(app_exec.parent().expect("parent")).expect("mkdir");
    fs::write(&app_exec, b"macho-binary\n").expect("write exec");
    let got = file_sha256(&app_exec).expect("sha");
    verify_file(&app_exec, &got).expect("matching sha");

    let err = verify_file(&app_exec, &"0".repeat(64)).expect_err("mismatch must fail");
    match err {
        KernelError::VerifyFile { expected, got: g } => {
            assert_eq!(expected, "0".repeat(64));
            assert_eq!(g, got);
        }
        other => panic!("expected VerifyFile, got {other:?}"),
    }
    // 长度不对的 sha 也拒绝。
    assert!(verify_file(&app_exec, "abc").is_err());
}

#[test]
fn install_from_external_entry_installs_macos_app_bundle() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let archive = tmp.path().join("kernel-macos.tar.gz");
    let top = "chromium-150.0.7871.186-macos-arm64";
    let src = tmp.path().join(top);
    let exec = src
        .join("Chromium.app")
        .join("Contents")
        .join("MacOS")
        .join("Chromium");
    fs::create_dir_all(exec.parent().expect("parent")).expect("mkdir");
    fs::write(&exec, b"arm64-macho\n").expect("write exec");
    let st = std::process::Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(tmp.path())
        .arg(top)
        .status();
    match st {
        Ok(s) if s.success() => {}
        other => {
            eprintln!("系统 tar 不可用或不支持 -czf（{other:?}），跳过 tar.gz 安装用例");
            return;
        }
    }
    let bytes = fs::read(&archive).expect("read archive");
    let sum = sha_of(&bytes);
    let srv = FakeServer::start(200, bytes.clone());
    let entry = Entry {
        version: "150.0.7871.186".into(),
        platform: PLATFORM_MACOS.into(),
        arch: "arm64".into(),
        target: TARGET_MACOS_ARM64.into(),
        url: srv.url("/kernel-macos.tar.gz"),
        sha256: sum.clone(),
        size_bytes: bytes.len() as i64,
        dir_name: top.into(),
        archive_name: "kernel-macos.tar.gz".into(),
        exec_rel_path: "Chromium.app/Contents/MacOS/Chromium".into(),
        ..Entry::default()
    };
    let root = tmp.path().join("root");
    let got = install(&InstallOptions {
        version: entry.version.clone(),
        kernel_root: root.clone(),
        entry: Some(entry.clone()),
        target: TARGET_MACOS_ARM64.into(),
        ..InstallOptions::default()
    })
    .expect("install macos app");
    let want = root
        .join(top)
        .join("Chromium.app")
        .join("Contents")
        .join("MacOS")
        .join("Chromium");
    assert_eq!(got.chrome_path, want.to_string_lossy());
    assert!(want.is_file());
    assert_eq!(fs::read(&want).expect("read installed"), b"arm64-macho\n");
    assert_eq!(got.sha256, sum);
    assert_eq!(srv.hits(), 1);

    // 同样的条目换成错误 sha256：下载被拒绝，且不留安装目录。
    let srv_bad = FakeServer::start(200, bytes.clone());
    let mut bad = entry;
    bad.url = srv_bad.url("/kernel-macos.tar.gz");
    bad.sha256 = "0".repeat(64);
    let root_bad = tmp.path().join("root-bad");
    let err = install(&InstallOptions {
        version: bad.version.clone(),
        kernel_root: root_bad.clone(),
        entry: Some(bad),
        target: TARGET_MACOS_ARM64.into(),
        ..InstallOptions::default()
    })
    .expect_err("sha mismatch must fail");
    assert!(matches!(err, KernelError::Verify { .. }), "got {err:?}");
    assert!(!root_bad.join(top).exists());
}

#[test]
fn manifest_rejects_unsafe_exec_rel_path_and_dir_name() {
    let good_sha = "a".repeat(64);
    let entry_json = |exec_rel: &str, dir_name: &str| {
        serde_json::json!({
            "entries": [{
                "version": "1.0.0.0",
                "platform": "macos",
                "target": "macos-arm64",
                "url": "https://releases.example.com/a.tar.gz",
                "sha256": good_sha,
                "sizeBytes": 1,
                "dirName": dir_name,
                "execRelPath": exec_rel
            }]
        })
        .to_string()
    };
    for bad in [
        "../evil",
        "Chromium.app/../../evil",
        "Chromium.app/./Chromium",
        "/abs/path",
        "\\abs\\path",
        "C:\\evil\\chrome.exe",
        "C:evil",
        "/C:/evil",
        "Chromium.app/Contents\\MacOS\\Chromium\n",
        "Chromium.app//Chromium",
    ] {
        let err = parse_manifest_json(&entry_json(bad, "kernel-1.0.0.0"))
            .expect_err(&format!("execRelPath must be rejected: {bad:?}"));
        assert!(err.starts_with("entries[0]:"), "unexpected: {err}");
        assert!(err.contains("execRelPath"), "unexpected: {err}");
    }
    for bad in [
        "..",
        ".",
        "../x",
        "a/b",
        "a\\b",
        "C:evil",
        "evil\u{0000}name",
    ] {
        let err = parse_manifest_json(&entry_json("Chromium.app/Contents/MacOS/Chromium", bad))
            .expect_err(&format!("dirName must be rejected: {bad:?}"));
        assert!(err.starts_with("entries[0]:"), "unexpected: {err}");
        assert!(err.contains("dirName"), "unexpected: {err}");
    }
    // 合法值（包含 macOS .app 嵌套路径）照常通过。
    parse_manifest_json(&entry_json(
        "Chromium.app/Contents/MacOS/Chromium",
        "kernel-1.0.0.0",
    ))
    .expect("valid entry");
    // 空值是允许的（表示未设置）。
    parse_manifest_json(&entry_json("", "")).expect("empty optional fields");
}

#[test]
fn install_rejects_unsafe_exec_rel_path_without_parser() {
    // 绕过 parse_manifest_json 直接构造 InstallOptions 时，install 也必须兜底拒绝。
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("root");
    let err = install(&InstallOptions {
        version: "1.2.3.4".into(),
        url: "http://127.0.0.1:1/x.zip".into(),
        sha256: "a".repeat(64),
        kernel_root: root,
        entry: Some(Entry {
            version: "1.2.3.4".into(),
            platform: PLATFORM_MACOS.into(),
            url: "http://127.0.0.1:1/x.zip".into(),
            sha256: "a".repeat(64),
            size_bytes: 1,
            dir_name: "kernel-1.2.3.4".into(),
            exec_rel_path: "../../evil".into(),
            ..Entry::default()
        }),
        target: TARGET_MACOS_ARM64.into(),
        ..InstallOptions::default()
    })
    .expect_err("unsafe execRelPath must fail");
    assert!(err.to_string().contains("execRelPath"), "got: {err}");

    let root2 = tmp.path().join("root2");
    let err = install(&InstallOptions {
        version: "1.2.3.4".into(),
        url: "http://127.0.0.1:1/x.zip".into(),
        sha256: "a".repeat(64),
        kernel_root: root2,
        entry: Some(Entry {
            version: "1.2.3.4".into(),
            url: "http://127.0.0.1:1/x.zip".into(),
            sha256: "a".repeat(64),
            size_bytes: 1,
            dir_name: "../escape".into(),
            ..Entry::default()
        }),
        ..InstallOptions::default()
    })
    .expect_err("unsafe dirName must fail");
    assert!(err.to_string().contains("dirName"), "got: {err}");
}
