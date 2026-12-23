//! 内核版本查询与解析（Go `version.go`）。

use std::time::Duration;

/// 执行 `<kernel> --version` 并返回原始输出行；失败返回错误文案。
///
/// 与 Go 行为对齐：非 Windows 宿主清掉 `DISPLAY`；20 秒超时；输出 trim 后为空算失败。
pub fn query_version(kernel_path: &str) -> Result<String, String> {
    if kernel_path.is_empty() {
        return Err("内核路径为空".to_string());
    }
    let mut cmd = std::process::Command::new(kernel_path);
    cmd.arg("--version");
    if !cfg!(windows) {
        cmd.env("DISPLAY", "");
    }
    // std 的 Command 无超时参数：用 spawn + 轮询 wait 实现 20s 超时，超时则 kill。
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("执行 {kernel_path} --version 失败: {e}"))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("执行 {kernel_path} --version 失败: 超时"));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("执行 {kernel_path} --version 失败: {e}")),
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("执行 {kernel_path} --version 失败: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "执行 {kernel_path} --version 失败: exit status {}",
            out.status.code().unwrap_or(-1)
        ));
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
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
