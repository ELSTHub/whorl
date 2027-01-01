//! 内核版本查询与解析（Go `version.go`）。

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;

/// 在后台线程把管道读干净，避免写满管道缓冲区后子进程阻塞而死锁。
fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    })
}

/// 带超时地执行一个已配置好参数的命令，并返回 `(退出码, stdout, stderr)`。
///
/// `(退出码, stdout, stderr)` 捕获结果。
pub(crate) type CapturedOutput = (Option<i32>, Vec<u8>, Vec<u8>);

/// 必须在调用前把 stdin/stdout/stderr 配成 `Stdio::null()` / `Stdio::piped()`。
/// stdout/stderr 由后台线程持续读空，避免管道写满死锁。
/// 超时后 kill 并回收子进程，但不阻塞 join 后台读线程（孙进程可能仍持有管道句柄）。
pub(crate) fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

pub(crate) fn run_capture(
    cmd: &mut Command,
    timeout: Duration,
    label: &str,
) -> Result<CapturedOutput, String> {
    let mut child = cmd.spawn().map_err(|e| format!("执行 {label} 失败: {e}"))?;
    let h_out = drain(child.stdout.take());
    let h_err = drain(child.stderr.take());
    let status = {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        drop(h_out);
                        drop(h_err);
                        return Err(format!("执行 {label} 失败: 超时"));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    drop(h_out);
                    drop(h_err);
                    return Err(format!("执行 {label} 失败: {e}"));
                }
            }
        }
    };
    let out = h_out.join().unwrap_or_default();
    let err = h_err.join().unwrap_or_default();
    Ok((status.code(), out, err))
}

/// 执行 `<kernel> --version` 并返回原始输出行；失败返回错误文案。
///
/// 与 Go 行为对齐：非 Windows 宿主清掉 `DISPLAY`；20 秒超时；输出 trim 后为空算失败。
/// 退出码 0 且 stdout 为空时回落到 stderr 文本（部分内核把版本号写到 stderr）。
pub fn query_version(kernel_path: &str) -> Result<String, String> {
    if kernel_path.is_empty() {
        return Err("内核路径为空".to_string());
    }
    let mut cmd = Command::new(kernel_path);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut cmd);
    if !cfg!(windows) {
        cmd.env("DISPLAY", "");
    }
    let label = format!("{kernel_path} --version");
    let (code, out, err) = run_capture(&mut cmd, Duration::from_secs(20), &label)?;
    if code != Some(0) {
        return Err(format!(
            "执行 {label} 失败: exit status {}",
            code.unwrap_or(-1)
        ));
    }
    let mut v = String::from_utf8_lossy(&out).trim().to_string();
    if v.is_empty() {
        v = String::from_utf8_lossy(&err).trim().to_string();
    }
    if v.is_empty() {
        return Err("--version 无输出".to_string());
    }
    Ok(v)
}

/// 从版本输出里抽 `a.b.c.d`（`\b(\d+\.\d+\.\d+\.\d+)\b` 的最左匹配）；抽不到返回空串。
#[must_use]
pub fn parse_version(raw: &str) -> String {
    let b = raw.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        // 词边界：前一个字符不是 [A-Za-z0-9_]
        let boundary = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if boundary && b[i].is_ascii_digit() {
            let mut j = i;
            let mut ok = true;
            for part in 0..4 {
                let start = j;
                while j < n && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j == start {
                    ok = false;
                    break;
                }
                if part < 3 {
                    if j < n && b[j] == b'.' {
                        j += 1;
                    } else {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let end_boundary = j == n || !(b[j].is_ascii_alphanumeric() || b[j] == b'_');
                if end_boundary {
                    return raw[i..j].to_string();
                }
            }
        }
        i += 1;
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_script(dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
        let tmp = dir.join(format!("{name}.tmp"));
        let path = dir.join(name);
        std::fs::write(&tmp, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perm = std::fs::metadata(&tmp).unwrap().permissions();
            perm.set_mode(0o755);
            std::fs::set_permissions(&tmp, perm).unwrap();
        }
        std::fs::rename(&tmp, &path).unwrap();
        path
    }

    fn query_version_retry_busy(path: &str) -> Result<String, String> {
        let mut last_err = String::new();
        for attempt in 0..10u64 {
            match query_version(path) {
                Ok(out) => return Ok(out),
                Err(err) if err.contains("Text file busy") || err.contains("os error 26") => {
                    last_err = err;
                    std::thread::sleep(Duration::from_millis(10 * (attempt + 1)));
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err)
    }

    #[test]
    fn query_version_pipes_stdout_and_falls_back_to_stderr() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let (stdout_cmd, stderr_cmd) = (
            write_script(
                dir.path(),
                "v-out.cmd",
                "@echo off\r\necho Chromium 159.0.8154.34\r\n",
            ),
            write_script(
                dir.path(),
                "v-err.cmd",
                "@echo off\r\necho Chromium 159.0.8154.34 1>&2\r\n",
            ),
        );
        #[cfg(not(windows))]
        let (stdout_cmd, stderr_cmd) = (
            write_script(
                dir.path(),
                "v-out.sh",
                "#!/bin/sh\necho Chromium 159.0.8154.34\n",
            ),
            write_script(
                dir.path(),
                "v-err.sh",
                "#!/bin/sh\necho Chromium 159.0.8154.34 >&2\n",
            ),
        );
        let out = query_version_retry_busy(stdout_cmd.to_str().unwrap()).expect("stdout");
        assert!(out.contains("159.0.8154.34"), "stdout={out}");
        let err = query_version_retry_busy(stderr_cmd.to_str().unwrap()).expect("stderr fallback");
        assert!(err.contains("159.0.8154.34"), "stderr={err}");
        assert_eq!(parse_version(&out), "159.0.8154.34");
    }
}
