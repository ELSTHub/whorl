//! `src/download.rs` 的集成测试：本地假 HTTP（`std::net::TcpListener`）、zip / tar 夹具、
//! 安装全流程、完整性往返，以及与 Go 导出夹具
//! （`app/core/internal/kernel/export_golden_download_test.go`）的按值比对。
//!
//! 夹具路径：`<crate>/testdata/kernel/download-*.json`。

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use whorl_golden::{load_json, testdata_dir};
use whorl_kernel::download::{
    Cancel, FetchOptions, InstallOptions, KERNEL_MANIFEST_FILE, KernelError, KernelMeta,
    PROGRESS_EVERY, StageFn, default_archive_name, expected_digest, extract_archive,
    extract_tar_gz, extract_tar_xz, fetch, file_name_of, file_sha256, install, integrity_of,
    normalize_sha256, sha256_reader, verify_file, version_from_meta, within_dir, write_kernel_meta,
};
use whorl_kernel::{alt_exec_name, exec_name};

fn golden_dir() -> PathBuf {
    testdata_dir(env!("CARGO_MANIFEST_DIR"))
}

// ---------------------------------------------------------------------------------------------
// 本地假 HTTP
// ---------------------------------------------------------------------------------------------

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
                // 读掉请求头（到空行为止），reqwest 不发 body。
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
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    _ => "Status",
                };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
                let _ = s.flush();
                drop(s);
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

fn sha_of(bytes: &[u8]) -> String {
    sha256_reader(bytes).expect("sha256")
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let f = File::create(path).expect("create zip");
    let mut zw = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        zw.start_file(*name, opts).expect("start_file");
        zw.write_all(data).expect("write entry");
    }
    zw.finish().expect("finish zip");
}

fn dir_entries(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .expect("read_dir")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn norm(msg: &str, tmp: &Path) -> String {
    msg.replace(&tmp.to_string_lossy().into_owned(), "<TMP>")
}

// ---------------------------------------------------------------------------------------------
// fetch
// ---------------------------------------------------------------------------------------------

#[test]
fn fetch_ok_writes_final_file_and_returns_sha() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let body = b"hello kernel".to_vec();
    let sum = sha_of(&body);
    let srv = FakeServer::start(200, body.clone());
    let dest = tmp.path().join("dl");
    let opt = FetchOptions {
        url: srv.url("/pkg/kernel-1.2.3.4.zip"),
        sha256: sum.clone(),
        size_bytes: body.len() as i64,
        dest_dir: dest.clone(),
        ..FetchOptions::default()
    };
    let (path, got) = fetch(&opt).expect("fetch");
    assert_eq!(got, sum);
    assert_eq!(path, dest.join("kernel-1.2.3.4.zip"));
    assert_eq!(fs::read(&path).expect("read"), body);
    assert_eq!(dir_entries(&dest), vec!["kernel-1.2.3.4.zip".to_string()]);
    assert_eq!(srv.hits(), 1);
}

#[test]
fn fetch_404_reports_status_and_leaves_nothing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let srv = FakeServer::start(404, b"nope".to_vec());
    let dest = tmp.path().join("dl");
    let opt = FetchOptions {
        url: srv.url("/missing.zip"),
        sha256: "0".repeat(64),
        size_bytes: 0,
        dest_dir: dest.clone(),
        ..FetchOptions::default()
    };
    let err = fetch(&opt).expect_err("404 必须报错");
    assert!(
        err.to_string().contains("返回 HTTP 404"),
        "unexpected: {err}"
    );
    assert!(dir_entries(&dest).is_empty(), "失败后不应留下临时文件");
}

#[test]
fn fetch_progress_is_throttled_and_ends_at_total() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let body: Vec<u8> = (0..(2 * 1024 * 1024 + 12))
        .map(|i| (i % 251) as u8)
        .collect();
    let sum = sha_of(&body);
    let srv = FakeServer::start(200, body.clone());
    let seen = Arc::new(Mutex::new(Vec::<(i64, i64)>::new()));
    let seen_bg = seen.clone();
    let opt = FetchOptions {
        url: srv.url("/big.zip"),
        sha256: sum,
        size_bytes: body.len() as i64,
        dest_dir: tmp.path().join("dl"),
        progress: Some(Arc::new(move |done, total| {
            seen_bg.lock().expect("lock").push((done, total));
        })),
        ..FetchOptions::default()
    };
    let (path, _) = fetch(&opt).expect("fetch");
    let calls = seen.lock().expect("lock").clone();
    assert!(calls.len() >= 2, "2MiB+ 应至少回两次: {calls:?}");
    assert_eq!(
        calls.last().copied(),
        Some((body.len() as i64, body.len() as i64))
    );
    assert!(
        calls[0].0 >= PROGRESS_EVERY,
        "首次回调应已满 1MiB: {calls:?}"
    );
    assert!(
        calls.windows(2).all(|w| w[0].0 <= w[1].0),
        "进度必须单调: {calls:?}"
    );
    assert!(calls.iter().all(|(_, total)| *total == body.len() as i64));
    assert_eq!(fs::metadata(&path).expect("meta").len(), body.len() as u64);
}

#[test]
fn fetch_verify_failure_deletes_temp_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let body = b"hello kernel".to_vec();
    let srv = FakeServer::start(200, body.clone());
    let dest = tmp.path().join("dl");
    let opt = FetchOptions {
        url: srv.url("/kernel.zip"),
        sha256: "a".repeat(64),
        size_bytes: body.len() as i64,
        dest_dir: dest.clone(),
        ..FetchOptions::default()
    };
    match fetch(&opt) {
        Err(KernelError::Verify { expected, got }) => {
            assert_eq!(expected, "a".repeat(64));
            assert_eq!(got, sha_of(&body));
        }
        other => panic!("期望 Verify 错误，实际 {other:?}"),
    }
    assert!(dir_entries(&dest).is_empty(), "校验失败必须删临时文件");
}

#[test]
fn fetch_size_mismatch_reports_expected_and_got() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let body = b"hello kernel".to_vec();
    let srv = FakeServer::start(200, body.clone());
    let opt = FetchOptions {
        url: srv.url("/kernel.zip"),
        sha256: sha_of(&body),
        size_bytes: body.len() as i64 + 1,
        dest_dir: tmp.path().join("dl"),
        ..FetchOptions::default()
    };
    let err = fetch(&opt).expect_err("大小不符");
    assert_eq!(
        err.to_string(),
        format!("大小不符: expected={} got={}", body.len() + 1, body.len())
    );
}

#[test]
fn fetch_oversize_aborts_early_and_cleans_part() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let body: Vec<u8> = (0..(2 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
    let srv = FakeServer::start(200, body);
    let dest = tmp.path().join("dl");
    let expected = 64 * 1024;
    let opt = FetchOptions {
        url: srv.url("/oversize.zip"),
        sha256: "0".repeat(64),
        size_bytes: expected,
        dest_dir: dest.clone(),
        ..FetchOptions::default()
    };
    let err = fetch(&opt).expect_err("超过 size_bytes 必须报错");
    let msg = err.to_string();
    assert!(
        msg.starts_with(&format!("大小不符: expected={expected} got=")),
        "unexpected: {msg}"
    );
    let got: i64 = msg
        .rsplit('=')
        .next()
        .and_then(|s| s.parse().ok())
        .expect("got 数字");
    assert!(
        got > expected && got < 2 * 1024 * 1024,
        "应提前熔断: got={got}"
    );
    assert!(dest.exists(), "下载目录应已创建");
    assert!(
        dir_entries(&dest).is_empty(),
        "失败后 .part 必须清理: {:?}",
        dir_entries(&dest)
    );
}

#[test]
fn fetch_canceled_before_request() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cancel = Arc::new(Cancel::new());
    cancel.cancel();
    let opt = FetchOptions {
        url: "http://127.0.0.1:1/never.zip".to_string(),
        sha256: "0".repeat(64),
        size_bytes: 0,
        dest_dir: tmp.path().join("dl"),
        cancel: Some(cancel),
        ..FetchOptions::default()
    };
    assert!(matches!(fetch(&opt), Err(KernelError::Canceled)));
}

#[test]
fn fetch_rejects_empty_inputs() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let e1 = fetch(&FetchOptions::default()).expect_err("空 URL");
    assert_eq!(e1.to_string(), "下载 URL 为空");
    let e2 = fetch(&FetchOptions {
        url: "http://127.0.0.1:1/x.zip".into(),
        ..FetchOptions::default()
    })
    .expect_err("空 sha");
    assert_eq!(e2.to_string(), "缺少期望 sha256，拒绝无校验下载");
    let e3 = fetch(&FetchOptions {
        url: "http://127.0.0.1:1/x.zip".into(),
        sha256: "abc".into(),
        ..FetchOptions::default()
    })
    .expect_err("空目录");
    assert_eq!(e3.to_string(), "下载目录为空");
    let _ = tmp;
}

// ---------------------------------------------------------------------------------------------
// 解压
// ---------------------------------------------------------------------------------------------

#[test]
fn extract_zip_single_top_dir() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let archive = tmp.path().join("kernel-1.2.3.4.zip");
    let top = "kernel-1.2.3.4";
    let exec = exec_name();
    write_zip(
        &archive,
        &[
            (&format!("{top}/{exec}"), b"kernel-binary\n"),
            (&format!("{top}/locales/en.pak"), b"pak\n"),
        ],
    );
    let parent = tmp.path().join("out");
    let got = extract_archive(&archive, &parent).expect("extract");
    // Go 的返回值就是"临时壳目录里的顶层目录"（未做 realpath），壳由 Install 收尾清掉。
    assert_eq!(got.file_name().expect("name").to_string_lossy(), top);
    let shell = got.parent().expect("shell");
    assert_eq!(shell.parent().expect("shell parent"), parent);
    assert!(
        shell
            .file_name()
            .expect("shell name")
            .to_string_lossy()
            .starts_with(".whorl-extract-"),
        "壳目录应带 .whorl-extract- 前缀: {}",
        shell.display()
    );
    assert_eq!(
        fs::read(got.join(exec)).expect("read exec"),
        b"kernel-binary\n"
    );
    assert_eq!(
        fs::read(got.join("locales").join("en.pak")).expect("read pak"),
        b"pak\n"
    );
    // 父目录里只有那一个临时壳目录。
    assert_eq!(dir_entries(&parent).len(), 1);
}

#[test]
fn extract_zip_rejects_traversal_and_absolute() {
    let tmp = tempfile::tempdir().expect("tempdir");
    for (member, want) in [
        (
            "../evil.txt",
            "zip 成员路径含上级目录，拒绝解压: ../evil.txt",
        ),
        ("/abs.txt", "zip 成员使用绝对路径，拒绝解压: /abs.txt"),
        ("C:/x.txt", "zip 成员使用绝对路径，拒绝解压: C:/x.txt"),
        (
            "top/../../evil.txt",
            "zip 成员路径含上级目录，拒绝解压: top/../../evil.txt",
        ),
    ] {
        let archive = tmp.path().join("bad.zip");
        write_zip(&archive, &[(member, b"x")]);
        let err = extract_archive(&archive, &tmp.path().join("out")).expect_err(member);
        assert_eq!(err.to_string(), want);
    }
    assert!(!tmp.path().join("evil.txt").exists(), "穿越成员不得落盘");
}

#[test]
fn extract_zip_requires_single_top_dir() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let archive = tmp.path().join("two.zip");
    write_zip(
        &archive,
        &[("a/x.txt", b"x"), ("b/y.txt", b"y"), ("c.txt", b"z")],
    );
    let err = extract_archive(&archive, &tmp.path().join("out")).expect_err("两个顶层目录");
    assert_eq!(
        err.to_string(),
        "解压结果顶层必须是唯一目录，实际 dirs=[a b] files=[c.txt]"
    );

    let empty = tmp.path().join("empty.zip");
    write_zip(&empty, &[]);
    let err = extract_archive(&empty, &tmp.path().join("out2")).expect_err("空包");
    assert_eq!(
        err.to_string(),
        "解压结果顶层必须是唯一目录，实际 dirs=[] files=[]"
    );
}

#[test]
fn extract_unknown_suffix_and_missing_archive() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let bad = tmp.path().join("bad.rar");
    fs::write(&bad, b"nope").expect("write");
    let err = extract_archive(&bad, &tmp.path().join("out")).expect_err("未知后缀");
    assert_eq!(
        err.to_string(),
        "不认识的归档格式（只支持 .zip / .tar.zst / .tar.xz / .tar.gz）: bad.rar"
    );

    let err = extract_archive(Path::new(""), Path::new("")).expect_err("空参数");
    assert_eq!(
        err.to_string(),
        "不认识的归档格式（只支持 .zip / .tar.zst / .tar.xz / .tar.gz）: ."
    );

    let dir_zip = tmp.path().join("dir.zip");
    fs::create_dir_all(&dir_zip).expect("mkdir");
    let err = extract_archive(&dir_zip, &tmp.path().join("out")).expect_err("归档是目录");
    assert_eq!(
        err.to_string(),
        format!("归档路径是目录: {}", dir_zip.display())
    );

    let missing = tmp.path().join("missing.zip");
    let err = extract_archive(&missing, &tmp.path().join("out")).expect_err("归档不存在");
    assert!(
        err.to_string().starts_with("归档不存在: "),
        "unexpected: {err}"
    );
}

#[test]
fn extract_tar_xz_via_system_tar() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let top = "kernel-1.2.3.4";
    fs::create_dir_all(src.join(top).join("locales")).expect("mkdir");
    fs::write(src.join(top).join(exec_name()), b"kernel-binary\n").expect("write exec");
    fs::write(src.join(top).join("locales").join("en.pak"), b"pak\n").expect("write pak");
    let archive = tmp.path().join("kernel.tar.xz");
    let st = Command::new("tar")
        .arg("-cJf")
        .arg(&archive)
        .arg("-C")
        .arg(&src)
        .arg(top)
        .status();
    match st {
        Ok(s) if s.success() => {}
        other => {
            eprintln!("系统 tar 不可用或不支持 -cJf（{other:?}），跳过 tar.xz 用例");
            return;
        }
    }
    let parent = tmp.path().join("out");
    let got = extract_tar_xz(&archive, &parent).expect("extract tar.xz");
    assert_eq!(got.file_name().expect("name").to_string_lossy(), top);
    assert_eq!(
        fs::read(got.join(exec_name())).expect("read exec"),
        b"kernel-binary\n"
    );

    // 坏包：文案必须带 tar 的 stderr 尾巴。
    let bad = tmp.path().join("bad.tar.xz");
    fs::write(&bad, b"this is not a tar.xz archive at all").expect("write bad");
    let err = extract_tar_xz(&bad, &tmp.path().join("out2")).expect_err("坏 tar.xz");
    assert!(
        err.to_string().starts_with("tar 解压失败: "),
        "unexpected: {err}"
    );
}

/// 纯手写 ustar 头拼 `.tar`（支持任意 typeflag，无需建符号链接权限），再用 `gzip -c` 压成 `.tar.gz`。
fn write_tar_gz_entries(path: &Path, entries: &[(&str, u8, &str, &[u8])]) -> bool {
    let mut raw = Vec::new();
    for (name, typeflag, link, data) in entries {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        let mode = if *typeflag == b'5' {
            b"0000755\0"
        } else {
            b"0000644\0"
        };
        h[100..108].copy_from_slice(mode);
        h[108..116].copy_from_slice(b"0000000\0");
        h[116..124].copy_from_slice(b"0000000\0");
        h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
        h[136..148].copy_from_slice(b"00000000000\0");
        h[148..156].copy_from_slice(b"        ");
        h[156] = *typeflag;
        if !link.is_empty() {
            h[157..157 + link.len()].copy_from_slice(link.as_bytes());
        }
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        raw.extend_from_slice(&h);
        raw.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        raw.resize(raw.len() + pad, 0);
    }
    raw.resize(raw.len() + 1024, 0);
    let tmp_tar = path.with_extension("raw.tar");
    if fs::write(&tmp_tar, &raw).is_err() {
        return false;
    }
    let Ok(out) = File::create(path) else {
        return false;
    };
    let st = Command::new("gzip")
        .arg("-c")
        .arg(&tmp_tar)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(std::process::Stdio::null())
        .status();
    let _ = fs::remove_file(&tmp_tar);
    matches!(st, Ok(s) if s.success())
}

#[test]
fn extract_tar_gz_rejects_symlink_hardlink_and_traversal() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let parent = tmp.path().join("out");

    // 正常普通文件 + 目录：不误拒（顺带确认路径含空格/点号但不是 `..` 分段时正常放行）。
    let ok_archive = tmp.path().join("ok.tar.gz");
    if write_tar_gz_entries(
        &ok_archive,
        &[
            ("kernel-1.0/", b'5', "", b""),
            ("kernel-1.0/a b.txt", b'0', "", b"hi"),
        ],
    ) {
        let got = extract_tar_gz(&ok_archive, &parent).expect("正常 tar.gz 不应被误拒");
        assert_eq!(fs::read(got.join("a b.txt")).unwrap(), b"hi");
    } else {
        eprintln!("gzip 不可用，跳过 tar.gz 正向用例");
        return;
    }

    // 符号链接条目：预检直接拒绝，不落盘、不留临时壳目录。
    let sl_archive = tmp.path().join("symlink.tar.gz");
    assert!(write_tar_gz_entries(
        &sl_archive,
        &[
            ("kernel-1.0/", b'5', "", b""),
            ("kernel-1.0/evil", b'2', "../../../../Windows/win.ini", b""),
        ],
    ));
    let err = extract_tar_gz(&sl_archive, &parent).expect_err("symlink 必须拒绝");
    assert!(err.to_string().contains("符号链接"), "unexpected: {err}");
    assert!(!tmp.path().join("Windows").exists());

    // 硬链接条目同样拒绝。
    let hl_archive = tmp.path().join("hardlink.tar.gz");
    assert!(write_tar_gz_entries(
        &hl_archive,
        &[("kernel-1.0/hl", b'1', "target.txt", b"")],
    ));
    let err = extract_tar_gz(&hl_archive, &parent).expect_err("hardlink 必须拒绝");
    assert!(err.to_string().contains("硬链接"), "unexpected: {err}");

    // 穿越 / 绝对路径 / 盘符路径全部拒绝。
    for (fname, member) in [
        ("trav.tar.gz", "../evil-out.txt"),
        ("abs.tar.gz", "/evil-abs.txt"),
        ("drive.tar.gz", "C:/evil-drive.txt"),
    ] {
        let arc = tmp.path().join(fname);
        assert!(write_tar_gz_entries(&arc, &[(member, b'0', "", b"evil")]));
        extract_tar_gz(&arc, &parent).expect_err(member);
    }
    assert!(
        !tmp.path().join("evil-out.txt").exists(),
        "穿越成员不得写出解压目录"
    );
    let left = dir_entries(&parent);
    assert_eq!(left.len(), 1, "拒绝后不得残留新临时壳目录: {left:?}");
    assert!(left[0].starts_with(".whorl-extract-"));
}

#[test]
fn within_dir_is_lexical_prefix() {
    let base = PathBuf::from("a").join("b");
    assert!(within_dir(&base, &base));
    assert!(within_dir(&base, &base.join("c")));
    assert!(within_dir(&base, &base.join("c").join("d")));
    assert!(!within_dir(&base, &PathBuf::from("a").join("bc")));
    assert!(!within_dir(&base, &PathBuf::from("a")));
    assert!(within_dir(&base, &base.join("..").join("b").join("c")));
}

// ---------------------------------------------------------------------------------------------
// install
// ---------------------------------------------------------------------------------------------

fn install_fixture(tmp: &Path) -> (PathBuf, Vec<u8>, String) {
    let archive = tmp.join("kernel-1.2.3.4.zip");
    let top = "kernel-1.2.3.4";
    let exec = exec_name();
    write_zip(
        &archive,
        &[
            (&format!("{top}/{exec}"), b"kernel-binary\n"),
            (&format!("{top}/locales/en.pak"), b"pak\n"),
        ],
    );
    let bytes = fs::read(&archive).expect("read zip");
    let sum = sha_of(&bytes);
    (archive, bytes, sum)
}

#[test]
fn install_full_flow_then_already_installed_then_force() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (_, bytes, sum) = install_fixture(tmp.path());
    let srv = FakeServer::start(200, bytes.clone());
    let root = tmp.path().join("root");
    let stages = Arc::new(Mutex::new(Vec::<String>::new()));
    let stages_bg = stages.clone();
    let on_stage: StageFn = Arc::new(move |s: &str| {
        stages_bg.lock().expect("lock").push(s.to_string());
    });
    let opt = InstallOptions {
        version: "1.2.3.4".into(),
        url: srv.url("/kernel-1.2.3.4.zip"),
        sha256: sum.clone(),
        size_bytes: bytes.len() as i64,
        kernel_root: root.clone(),
        on_stage: Some(on_stage),
        ..InstallOptions::default()
    };
    let res = install(&opt).expect("install");
    assert_eq!(res.version, "1.2.3.4");
    assert_eq!(res.dir_name, "kernel-1.2.3.4");
    assert_eq!(res.sha256, sum);
    assert_eq!(res.size_bytes, bytes.len() as i64);
    assert_eq!(res.dir, root.join("kernel-1.2.3.4").to_string_lossy());
    assert_eq!(
        res.chrome_path,
        root.join("kernel-1.2.3.4")
            .join(exec_name())
            .to_string_lossy()
    );
    assert!(res.replaced.is_empty());
    assert!(Path::new(&res.chrome_path).is_file());
    assert_eq!(
        *stages.lock().expect("lock"),
        vec![
            "downloading".to_string(),
            "verifying".to_string(),
            "extracting".to_string(),
            "installing".to_string()
        ]
    );

    // kernel.json 落盘且内容自洽。
    let meta_raw =
        fs::read_to_string(Path::new(&res.dir).join(KERNEL_MANIFEST_FILE)).expect("meta");
    let meta: KernelMeta = serde_json::from_str(&meta_raw).expect("parse meta");
    assert_eq!(meta.version, "1.2.3.4");
    assert_eq!(meta.sha256, sum);
    assert_eq!(meta.dir_name, "kernel-1.2.3.4");
    assert_eq!(meta.size_bytes, bytes.len() as i64);
    assert!(
        meta.installed_at.ends_with('Z'),
        "installedAt 应为 UTC: {}",
        meta.installed_at
    );
    assert!(meta_raw.ends_with("}\n"), "kernel.json 应以换行结尾");

    // 安装目录里只剩顶层目录，临时壳与下载缓存都清掉了。
    assert_eq!(dir_entries(&root), vec!["kernel-1.2.3.4".to_string()]);

    // 完整性往返。
    let iv = integrity_of(Path::new(&res.dir)).expect("integrity");
    assert!(iv.ok);
    assert_eq!(iv.version, "1.2.3.4");
    assert_eq!(iv.files, 3);
    assert_eq!(
        iv.chrome_sha256,
        sha_of(b"kernel-binary\n"),
        "chrome 摘要应等于文件摘要"
    );
    assert!(!iv.digest.is_empty());

    // 再装一次：未开 force 必须 AlreadyInstalled。
    match install(&opt) {
        Err(KernelError::AlreadyInstalled(p)) => {
            assert_eq!(p, root.join("kernel-1.2.3.4").to_string_lossy());
        }
        other => panic!("期望 AlreadyInstalled，实际 {other:?}"),
    }

    // force：旧目录改名留档后删除，replaced 记下旧路径。
    let forced = InstallOptions {
        force: true,
        ..InstallOptions {
            version: opt.version.clone(),
            url: opt.url.clone(),
            sha256: opt.sha256.clone(),
            size_bytes: opt.size_bytes,
            kernel_root: root.clone(),
            ..InstallOptions::default()
        }
    };
    let res3 = install(&forced).expect("force install");
    assert!(
        res3.replaced.starts_with(&format!("{}.old-", res3.dir)),
        "replaced 应带 .old- 时间戳: {}",
        res3.replaced
    );
    assert!(!Path::new(&res3.replaced).exists(), "旧目录应已删除");
    assert!(Path::new(&res3.chrome_path).is_file());
    assert_eq!(dir_entries(&root), vec!["kernel-1.2.3.4".to_string()]);
}

#[test]
fn install_reuses_cached_archive_without_http() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (_, bytes, sum) = install_fixture(tmp.path());
    let root = tmp.path().join("root");
    let dl = root.join(".downloads");
    fs::create_dir_all(&dl).expect("mkdir");
    fs::write(dl.join("kernel-1.2.3.4.zip"), &bytes).expect("write cache");
    let srv = FakeServer::start(500, b"should not be hit".to_vec());
    let progress = Arc::new(Mutex::new(Vec::<(i64, i64)>::new()));
    let progress_bg = progress.clone();
    let opt = InstallOptions {
        version: "1.2.3.4".into(),
        url: srv.url("/kernel-1.2.3.4.zip"),
        sha256: sum,
        size_bytes: bytes.len() as i64,
        kernel_root: root.clone(),
        on_progress: Some(Arc::new(move |done, total| {
            progress_bg.lock().expect("lock").push((done, total));
        })),
        ..InstallOptions::default()
    };
    let res = install(&opt).expect("install");
    assert_eq!(srv.hits(), 0, "缓存命中时不该打 HTTP");
    assert_eq!(
        *progress.lock().expect("lock"),
        vec![(bytes.len() as i64, bytes.len() as i64)]
    );
    assert!(Path::new(&res.chrome_path).is_file());
}

#[test]
fn install_rejects_bad_arguments() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let e = install(&InstallOptions {
        version: "0.0.0.0".into(),
        kernel_root: tmp.path().join("root"),
        ..InstallOptions::default()
    })
    .expect_err("清单里没有该版本");
    assert_eq!(
        e.to_string(),
        "清单里没有版本 \"0.0.0.0\"，且未显式提供 URL/SHA256"
    );

    let e = install(&InstallOptions {
        version: "159.0.8154.34".into(),
        ..InstallOptions::default()
    })
    .expect_err("空安装根");
    assert_eq!(e.to_string(), "安装根目录为空");

    // 目标已存在但不是目录。
    let root = tmp.path().join("root2");
    fs::create_dir_all(&root).expect("mkdir");
    let target = root.join("kernel-1.2.3.4");
    fs::write(&target, b"file").expect("write");
    let e = install(&InstallOptions {
        version: "1.2.3.4".into(),
        url: "http://127.0.0.1:1/kernel-1.2.3.4.zip".into(),
        sha256: "0".repeat(64),
        kernel_root: root.clone(),
        ..InstallOptions::default()
    })
    .expect_err("目标不是目录");
    assert_eq!(
        e.to_string(),
        format!("安装目标已存在且不是目录: {}", target.display())
    );
}

#[test]
fn install_rejects_dir_name_mismatch() {
    let tmp = tempfile::tempdir().expect("tempdir");
    // 归档顶层目录叫别的名字：必须报"解压目录名与清单不符"，且不留壳目录。
    let archive = tmp.path().join("other.zip");
    write_zip(&archive, &[("wrong-name/x.txt", b"x")]);
    let bytes = fs::read(&archive).expect("read");
    let srv = FakeServer::start(200, bytes.clone());
    let root = tmp.path().join("root");
    let e = install(&InstallOptions {
        version: "1.2.3.4".into(),
        url: srv.url("/other.zip"),
        sha256: sha_of(&bytes),
        size_bytes: bytes.len() as i64,
        kernel_root: root.clone(),
        ..InstallOptions::default()
    })
    .expect_err("目录名不符");
    assert_eq!(
        e.to_string(),
        "解压目录名与清单不符: expected=kernel-1.2.3.4 got=wrong-name"
    );
    assert!(
        dir_entries(&root).iter().all(|n| n == ".downloads"),
        "失败后只剩下载缓存: {:?}",
        dir_entries(&root)
    );
}

// ---------------------------------------------------------------------------------------------
// 完整性 / 元数据
// ---------------------------------------------------------------------------------------------

fn build_tree(root: &Path) {
    let mk = |rel: &str, data: &[u8]| {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        fs::write(p, data).expect("write");
    };
    mk("a.txt", b"hello\n");
    mk(exec_name(), &(0u8..=255).collect::<Vec<u8>>());
    let bin: Vec<u8> = (0..1024).map(|i| ((i * 7) % 251) as u8).collect();
    mk("sub/b.bin", &bin);
    mk("sub/deep/c.txt", "深度\n".as_bytes());
}

#[test]
fn integrity_digest_is_reproducible_and_sensitive() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("tree");
    fs::create_dir_all(&root).expect("mkdir");
    build_tree(&root);

    let a = integrity_of(&root).expect("integrity");
    let b = integrity_of(&root).expect("integrity again");
    assert_eq!(a.digest, b.digest, "同一目录两次摘要必须相同");
    assert_eq!(a.files, 4);
    assert_eq!(a.size_bytes, 6 + 256 + 1024 + 7);
    assert!(a.ok);
    assert_eq!(a.chrome_sha256, sha_of(&(0u8..=255).collect::<Vec<u8>>()));
    assert_eq!(a.path, root.to_string_lossy());
    assert!(a.elapsed >= 0);

    // 改一个字节 → 摘要变。
    fs::write(root.join("a.txt"), b"hellp\n").expect("rewrite");
    let c = integrity_of(&root).expect("integrity after edit");
    assert_ne!(a.digest, c.digest);
    assert_eq!(c.files, 4);

    // 加一个文件 → files +1，摘要变。
    fs::write(root.join("extra.bin"), b"x").expect("write extra");
    let d = integrity_of(&root).expect("integrity after add");
    assert_eq!(d.files, 5);
    assert_ne!(c.digest, d.digest);
}

#[test]
fn integrity_ok_needs_non_empty_exec_and_falls_back_to_alt_name() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("noexec");
    fs::create_dir_all(&root).expect("mkdir");
    fs::write(root.join("a.txt"), b"hello\n").expect("write");
    let iv = integrity_of(&root).expect("integrity");
    assert!(!iv.ok);
    assert!(iv.version.is_empty());
    assert!(iv.chrome_sha256.is_empty());
    assert_eq!(iv.files, 1);

    // 另一平台的主程序名也算数（跨平台核对已装内核）。
    fs::write(root.join(alt_exec_name()), b"alt-binary\n").expect("write alt");
    let iv2 = integrity_of(&root).expect("integrity alt");
    assert!(iv2.ok);
    assert_eq!(iv2.chrome_sha256, sha_of(b"alt-binary\n"));

    // 空文件不算数。
    let empty = tmp.path().join("emptyexec");
    fs::create_dir_all(&empty).expect("mkdir");
    fs::write(empty.join(exec_name()), b"").expect("write empty exec");
    let iv3 = integrity_of(&empty).expect("integrity empty exec");
    assert!(!iv3.ok);
}

#[test]
fn integrity_and_verify_error_paths() {
    let tmp = tempfile::tempdir().expect("tempdir");
    assert_eq!(
        integrity_of(Path::new("")).expect_err("空目录").to_string(),
        "完整性检查目录为空"
    );
    let f = tmp.path().join("file.txt");
    fs::write(&f, b"hello\n").expect("write");
    assert_eq!(
        integrity_of(&f).expect_err("不是目录").to_string(),
        format!("内核路径不是目录: {}", f.display())
    );
    assert_eq!(
        verify_file(&f, "").expect_err("空期望").to_string(),
        "expected sha256 为空"
    );
    let got = sha_of(b"hello\n");
    assert_eq!(
        verify_file(&f, &"0".repeat(64))
            .expect_err("不匹配")
            .to_string(),
        format!("sha256 不匹配: expected={} got={got}", "0".repeat(64))
    );
    assert_eq!(
        verify_file(&f, &got.to_uppercase()).expect("大小写无关"),
        got
    );
    assert_eq!(file_sha256(&f).expect("file sha"), got);
}

#[test]
fn write_kernel_meta_is_atomic_and_round_trips() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("k");
    fs::create_dir_all(&dir).expect("mkdir");
    let meta = KernelMeta {
        version: "1.2.3.4".into(),
        sha256: "ab".repeat(32),
        size_bytes: 42,
        installed_at: "2026-01-02T03:04:05Z".into(),
        dir_name: "kernel-1.2.3.4".into(),
        url: "https://x/y.zip".into(),
        flavor: "aliasmode-chromium".into(),
    };
    write_kernel_meta(&dir, &meta).expect("write meta");
    let raw = fs::read_to_string(dir.join(KERNEL_MANIFEST_FILE)).expect("read meta");
    assert!(raw.ends_with("}\n"));
    let back: KernelMeta = serde_json::from_str(&raw).expect("parse");
    assert_eq!(back, meta);
    assert_eq!(dir_entries(&dir), vec![KERNEL_MANIFEST_FILE.to_string()]);
    assert_eq!(version_from_meta(&dir), "1.2.3.4");
}

// ---------------------------------------------------------------------------------------------
// golden：与 Go 导出逐项比对
// ---------------------------------------------------------------------------------------------

#[test]
fn golden_names() {
    let want = load_json(&golden_dir(), "kernel/download-names.json");
    let mut actual = json!({});
    let fn_cases: Vec<_> = want["fileNameOf"]
        .as_array()
        .expect("fileNameOf")
        .iter()
        .map(|c| {
            let inp = c["in"].as_str().expect("in");
            json!({"in": inp, "out": file_name_of(inp)})
        })
        .collect();
    actual["fileNameOf"] = json!(fn_cases);
    let sha_cases: Vec<_> = want["normalizeSHA"]
        .as_array()
        .expect("normalizeSHA")
        .iter()
        .map(|c| {
            let inp = c["in"].as_str().expect("in");
            json!({"in": inp, "out": normalize_sha256(inp)})
        })
        .collect();
    actual["normalizeSHA"] = json!(sha_cases);
    actual["defaultArchiveName"] = json!(default_archive_name());
    let digest_cases: Vec<_> = want["expectedDigest"]
        .as_array()
        .expect("expectedDigest")
        .iter()
        .map(|c| {
            let inp = c["in"].as_str().expect("in");
            json!({"in": inp, "out": expected_digest(inp)})
        })
        .collect();
    actual["expectedDigest"] = json!(digest_cases);

    let tmp = tempfile::tempdir().expect("tempdir");
    let vm_cases: Vec<_> = want["versionFromMeta"]
        .as_array()
        .expect("versionFromMeta")
        .iter()
        .map(|c| {
            let base = c["in"].as_str().expect("in");
            let d = tmp.path().join(base);
            fs::create_dir_all(&d).expect("mkdir");
            if base == "vm-with-meta" {
                fs::write(d.join(KERNEL_MANIFEST_FILE), r#"{"version":"9.9.9.9"}"#)
                    .expect("write kernel.json");
            }
            json!({"in": base, "out": version_from_meta(&d)})
        })
        .collect();
    actual["versionFromMeta"] = json!(vm_cases);

    let mut want = want;
    if !cfg!(windows) {
        let def = default_archive_name();
        if let Some(obj) = want.as_object_mut() {
            obj.insert("defaultArchiveName".into(), json!(def));
            if let Some(arr) = obj
                .get_mut("fileNameOf")
                .and_then(serde_json::Value::as_array_mut)
            {
                for item in arr {
                    if item.get("in").and_then(serde_json::Value::as_str) == Some("") {
                        item["out"] = json!(def);
                    }
                }
            }
        }
    }
    assert_eq!(actual, want);
}

// `download-integrity.json` 含 Windows 下的 `chrome.exe` 文件名与整目录 digest。
#[cfg(windows)]
#[test]
fn golden_integrity() {
    let want = load_json(&golden_dir(), "kernel/download-integrity.json");
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp
        .path()
        .join("aliasmode-chromium-159.0.8154.34-windows-x64");
    fs::create_dir_all(&root).expect("mkdir");
    build_tree(&root);

    let mut sums = serde_json::Map::new();
    for rel in want["tree"].as_array().expect("tree") {
        let rel = rel.as_str().expect("rel");
        sums.insert(
            rel.to_string(),
            json!(file_sha256(&root.join(rel)).expect("file sha")),
        );
    }
    let iv = integrity_of(&root).expect("integrity");
    let actual = json!({
        "tree": want["tree"],
        "fileSha256": sums,
        "ok": iv.ok,
        "version": iv.version,
        "digest": iv.digest,
        "files": iv.files,
        "sizeBytes": iv.size_bytes,
        "chromeSha256": iv.chrome_sha256,
    });
    assert_eq!(actual, want);
}

#[test]
fn golden_errors() {
    let want = load_json(&golden_dir(), "kernel/download-errors.json");
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut got: Vec<serde_json::Value> = Vec::new();
    let mut push = |name: &str, err: KernelError| {
        got.push(json!({"name": name, "msg": norm(&err.to_string(), tmp.path())}));
    };

    push(
        "fetch-empty-url",
        fetch(&FetchOptions::default()).expect_err("空 URL"),
    );
    push(
        "fetch-empty-sha",
        fetch(&FetchOptions {
            url: "http://127.0.0.1:1/x.zip".into(),
            ..FetchOptions::default()
        })
        .expect_err("空 sha"),
    );
    push(
        "fetch-empty-dest",
        fetch(&FetchOptions {
            url: "http://127.0.0.1:1/x.zip".into(),
            sha256: "abc".into(),
            ..FetchOptions::default()
        })
        .expect_err("空目录"),
    );

    push(
        "extract-args-empty",
        extract_archive(Path::new(""), Path::new("")).expect_err("空参数"),
    );
    let dir_zip = tmp.path().join("dir.zip");
    fs::create_dir_all(&dir_zip).expect("mkdir");
    push(
        "extract-archive-is-dir",
        extract_archive(&dir_zip, &tmp.path().join("out")).expect_err("归档是目录"),
    );
    let bad_rar = tmp.path().join("bad.rar");
    fs::write(&bad_rar, b"nope").expect("write");
    push(
        "extract-unknown-suffix",
        extract_archive(&bad_rar, &tmp.path().join("out")).expect_err("未知后缀"),
    );

    for (name, member) in [
        ("zip-traversal", "../evil.txt"),
        ("zip-absolute", "/abs.txt"),
        ("zip-drive", "C:/x.txt"),
    ] {
        let p = tmp.path().join(format!("{name}.zip"));
        write_zip(&p, &[(member, b"x")]);
        push(
            name,
            extract_archive(&p, &tmp.path().join("out")).expect_err(name),
        );
    }
    let two = tmp.path().join("zip-two-tops.zip");
    write_zip(
        &two,
        &[("a/x.txt", b"x"), ("b/y.txt", b"y"), ("c.txt", b"z")],
    );
    push(
        "zip-two-tops",
        extract_archive(&two, &tmp.path().join("out")).expect_err("两个顶层"),
    );
    let empty = tmp.path().join("zip-empty.zip");
    write_zip(&empty, &[]);
    push(
        "zip-empty",
        extract_archive(&empty, &tmp.path().join("out")).expect_err("空包"),
    );

    push(
        "integrity-empty-dir",
        integrity_of(Path::new("")).expect_err("空目录"),
    );
    let not_dir = tmp.path().join("file.txt");
    fs::write(&not_dir, b"hello\n").expect("write");
    push(
        "integrity-not-dir",
        integrity_of(&not_dir).expect_err("不是目录"),
    );
    push(
        "verify-empty-sha",
        verify_file(&not_dir, "").expect_err("空期望"),
    );
    push(
        "verify-mismatch",
        verify_file(&not_dir, &"0".repeat(64)).expect_err("不匹配"),
    );

    push(
        "install-no-version",
        install(&InstallOptions {
            version: "0.0.0.0".into(),
            kernel_root: tmp.path().join("root"),
            ..InstallOptions::default()
        })
        .expect_err("清单无版本"),
    );
    push(
        "install-empty-root",
        install(&InstallOptions {
            version: "159.0.8154.34".into(),
            ..InstallOptions::default()
        })
        .expect_err("空安装根"),
    );

    let mut want = want;
    if !cfg!(windows)
        && let Some(arr) = want.as_array_mut()
    {
        for item in arr {
            if let Some(msg) = item
                .get("msg")
                .and_then(serde_json::Value::as_str)
                .map(|s| s.replace('\\', "/"))
            {
                item["msg"] = json!(msg);
            }
        }
    }
    assert_eq!(json!(got), want);
}

#[test]
fn golden_install() {
    let want = load_json(&golden_dir(), "kernel/download-install.json");
    let tmp = tempfile::tempdir().expect("tempdir");
    let (_, bytes, sum) = install_fixture(tmp.path());
    let srv = FakeServer::start(200, bytes.clone());
    let root = tmp.path().join("root");
    let url = srv.url("/kernel-1.2.3.4.zip");
    let opt = InstallOptions {
        version: "1.2.3.4".into(),
        url: url.clone(),
        sha256: sum.clone(),
        size_bytes: bytes.len() as i64,
        kernel_root: root.clone(),
        ..InstallOptions::default()
    };
    let res = install(&opt).expect("install");
    let meta_raw =
        fs::read_to_string(Path::new(&res.dir).join(KERNEL_MANIFEST_FILE)).expect("meta");
    let meta: KernelMeta = serde_json::from_str(&meta_raw).expect("parse meta");
    let iv = integrity_of(Path::new(&res.dir)).expect("integrity");

    let already = install(&opt).expect_err("已安装");
    let replaced_prefix = {
        let forced = InstallOptions {
            force: true,
            ..InstallOptions {
                version: opt.version.clone(),
                url: opt.url.clone(),
                sha256: opt.sha256.clone(),
                size_bytes: opt.size_bytes,
                kernel_root: root.clone(),
                ..InstallOptions::default()
            }
        };
        let res3 = install(&forced).expect("force install");
        assert!(res3.replaced.starts_with(&format!("{}.old-", res3.dir)));
        norm(&format!("{}.old-", res3.dir), tmp.path())
    };

    let base = url.trim_end_matches("/kernel-1.2.3.4.zip");
    let actual = json!({
        "version": res.version,
        "dirName": res.dir_name,
        "chromePathRel": Path::new(&res.chrome_path)
            .strip_prefix(Path::new(&res.dir))
            .expect("strip dir")
            .to_string_lossy(),
        "metaVersion": meta.version,
        "metaDirName": meta.dir_name,
        "metaUrlSuffix": meta.url.trim_start_matches(base),
        "integrityOk": iv.ok,
        "integrityVersion": iv.version,
        "integrityFiles": iv.files,
        "integrityChromeSha256": iv.chrome_sha256,
        "alreadyInstalled": norm(&already.to_string(), tmp.path()),
        "replacedPrefix": replaced_prefix,
    });
    let mut want = want;
    if !cfg!(windows)
        && let Some(obj) = want.as_object_mut()
    {
        if obj.get("chromePathRel").and_then(serde_json::Value::as_str) == Some("chrome.exe") {
            obj.insert("chromePathRel".into(), json!(exec_name()));
        }
        for key in ["alreadyInstalled", "replacedPrefix"] {
            if let Some(s) = obj.get(key).and_then(serde_json::Value::as_str) {
                obj.insert(key.into(), json!(s.replace('\\', "/")));
            }
        }
    }
    assert_eq!(actual, want);
}
