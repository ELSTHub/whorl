//! 生产默认零 CDP 启动路径的辅助函数（Rust 目标实现）。
//!
//! 设计对应：extctl（本机回环就绪通道）+ bridge.js（ISOLATED world 直接 fetch 上报）。
//! 本文件只放纯函数，流程逻辑留在 open.rs。

use std::path::Path;

/// 不启动内核进程读版本：优先 `kernel.json` 的 `version`，其次目录名/文件名里的四点版本。
#[must_use]
pub fn zero_cdp_version(kernel_path: &Path) -> String {
    let dir = kernel_path.parent().unwrap_or_else(|| Path::new("."));
    if let Ok(b) = std::fs::read(dir.join("kernel.json"))
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b)
        && let Some(ver) = v.get("version").and_then(|x| x.as_str())
        && !ver.is_empty()
    {
        return ver.to_string();
    }
    // 目录名形如 ungoogled-chromium_150.0.7871.186-1.1_windows_x64：`_` 后没有词边界，
    // 所以先按分隔符切段再逐段 parse_version。
    let segs = |s: &str| -> String {
        for part in s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')) {
            let v = whorl_kernel::parse_version(part);
            if !v.is_empty() {
                return v;
            }
        }
        String::new()
    };
    if let Some(d) = dir.file_name().and_then(|n| n.to_str()) {
        let v = segs(d);
        if !v.is_empty() {
            return v;
        }
    }
    if let Some(f) = kernel_path.file_name().and_then(|n| n.to_str()) {
        let v = segs(f);
        if !v.is_empty() {
            return v;
        }
    }
    "whorl-chromium".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_from_kernel_json_wins() {
        let d = std::env::temp_dir().join(format!("whorl-ver-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("kernel.json"), r#"{"version":"150.0.7871.186"}"#).unwrap();
        assert_eq!(zero_cdp_version(&d.join("chrome.exe")), "150.0.7871.186");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn version_from_dir_name_fallback() {
        let p = Path::new("/vendor/ungoogled-chromium_150.0.7871.186-1.1_windows_x64/chrome.exe");
        assert_eq!(zero_cdp_version(p), "150.0.7871.186");
    }
}
