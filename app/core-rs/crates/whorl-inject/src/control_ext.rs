//! 按需启用的增强型 MV3 控制面扩展写入器。
//!
//! 仅在 `OpenOptions.enable_control = true` 时调用；普通日常窗口继续使用
//! `write_native_handshake_extension`（仅 `scripting` 权限 + 一次性握手）。
//!
//! 在 `<profile_dir>/whorl-inject-ext/` 下写入：
//! - `manifest.json`：MV3 清单（`scripting`/`tabs`/`webNavigation`/`cookies`/`downloads`/`alarms` 权限）
//! - `inject.js`：空操作原生占位（零 JS 指纹 monkey-patch）
//! - `bridge.js`：零 CDP native 握手校验上报
//! - 会话专用 Worker：保留握手和 `ws://127.0.0.1:<port>/v1/control/ws` 持久控制通道
//! - `dom_ops.js`：供 `chrome.scripting.executeScript` 按需注入的快照与交互助手

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::InjectError;
use crate::extinject::{
    DIR_INJECT_EXT, INJECT_BRIDGE_NATIVE_TEMPLATE, NATIVE_INJECT_JS, session_manifest,
};

const CONTROL_SW_TEMPLATE: &str = concat!(
    include_str!("../templates/control_sw.js"),
    include_str!("../templates/extension_sync.js"),
    "\nwhorlStartExtensionSync(() => ({ url: activeCtrlUrl, token: activeToken }));\n",
);
const CONTROL_DOM_JS: &str = include_str!("../templates/control_dom.js");

/// 增强型控制面 MV3 清单：按需开启 `tabs`/`cookies`/`downloads`/`alarms` 与 `scripting`。
const CONTROL_EXT_MANIFEST: &str = r#"{
  "manifest_version": 3,
  "name": "WhorlInject",
  "version": "1.4",
  "permissions": ["scripting", "tabs", "webNavigation", "cookies", "downloads", "alarms", "management"],
  "host_permissions": ["<all_urls>", "http://127.0.0.1/*"],
  "background": {
    "service_worker": "whorl_control_sw.js"
  },
  "content_scripts": [{
    "matches": ["<all_urls>", "http://*/*", "https://*/*", "file:///*"],
    "js": ["inject.js"],
    "run_at": "document_start",
    "all_frames": true,
    "match_about_blank": true,
    "match_origin_as_fallback": true,
    "world": "MAIN"
  }, {
    "matches": ["<all_urls>", "http://*/*", "https://*/*", "file:///*"],
    "js": ["bridge.js"],
    "run_at": "document_start",
    "all_frames": false,
    "match_about_blank": true,
    "match_origin_as_fallback": true,
    "world": "ISOLATED"
  }]
}
"#;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 校验控制通道地址：必须严格为 `http://127.0.0.1:<port>`（无路径/查询串/非回环主机）。
fn validate_ctrl_url(ctrl_url: &str) -> Result<(), InjectError> {
    const PREFIX: &str = "http://127.0.0.1:";
    let Some(port_str) = ctrl_url.strip_prefix(PREFIX) else {
        return Err(InjectError::io(
            "控制面扩展: ctrl_url 必须为 http://127.0.0.1:<port>",
            ctrl_url,
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "ctrl_url must match http://127.0.0.1:<port>",
            ),
        ));
    };
    let valid_port = !port_str.is_empty()
        && !port_str.starts_with('0')
        && port_str.bytes().all(|b| b.is_ascii_digit())
        && port_str.parse::<u16>().is_ok_and(|p| p > 0);
    if !valid_port {
        return Err(InjectError::io(
            "控制面扩展: ctrl_url 端口非法",
            ctrl_url,
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "ctrl_url port must be 1..=65535 without trailing path",
            ),
        ));
    }
    Ok(())
}

/// 用 `serde_json::to_string` 安全替换 `@@NXCTRL@@` / `@@NXTOKEN@@`（同时兼容带引号与裸占位符）。
fn render_with_ctrl(template: &str, ctrl_url: &str, token: &str) -> Result<String, InjectError> {
    let ctrl_json = serde_json::to_string(ctrl_url).map_err(|e| {
        InjectError::io(
            "控制面扩展: 编码 ctrl_url 失败",
            ctrl_url,
            std::io::Error::new(std::io::ErrorKind::InvalidInput, e),
        )
    })?;
    let token_json = serde_json::to_string(token).map_err(|e| {
        InjectError::io(
            "控制面扩展: 编码 token 失败",
            "<token>",
            std::io::Error::new(std::io::ErrorKind::InvalidInput, e),
        )
    })?;
    Ok(template
        .replace("\"@@NXCTRL@@\"", &ctrl_json)
        .replace("\"@@NXTOKEN@@\"", &token_json)
        .replace("@@NXCTRL@@", &ctrl_json)
        .replace("@@NXTOKEN@@", &token_json))
}

/// 在目标同目录建唯一临时文件、落盘并原子替换目标路径。
fn write_file_atomic(path: &Path, data: &[u8]) -> Result<(), InjectError> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let base = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let mut last_err: Option<std::io::Error> = None;
    for _ in 0..16 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(
            ".{base}.ctl.{}.{}.tmp",
            std::process::id(),
            seq ^ (crate::hash::rand_hex6().len() as u64 * 0x9e37)
        ));
        let mut f = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(e);
                continue;
            }
            Err(e) => {
                return Err(InjectError::io(
                    "控制面扩展: 建临时文件失败",
                    tmp.display().to_string(),
                    e,
                ));
            }
        };
        let cleanup = |p: &Path| {
            let _ = std::fs::remove_file(p);
        };
        if let Err(e) = f.write_all(data) {
            drop(f);
            cleanup(&tmp);
            return Err(InjectError::io(
                "控制面扩展: 写临时文件失败",
                tmp.display().to_string(),
                e,
            ));
        }
        if let Err(e) = f.sync_all() {
            drop(f);
            cleanup(&tmp);
            return Err(InjectError::io(
                "控制面扩展: 刷新临时文件失败",
                tmp.display().to_string(),
                e,
            ));
        }
        drop(f);
        if let Err(e) = std::fs::rename(&tmp, path) {
            cleanup(&tmp);
            return Err(InjectError::io(
                "控制面扩展: 替换目标失败",
                path.display().to_string(),
                e,
            ));
        }
        return Ok(());
    }
    Err(InjectError::io(
        "控制面扩展: 建临时文件失败",
        path.display().to_string(),
        last_err.unwrap_or_else(|| std::io::Error::other("temp name exhausted")),
    ))
}

/// 在 `<profile_dir>/whorl-inject-ext/` 写入增强型 MV3 控制面扩展，返回扩展目录路径。
///
/// # Errors
/// `profile_dir`、`ctrl_url` 或 `token` 非法，或文件写入失败时返回 [`InjectError`]。
pub fn write_native_control_extension(
    profile_dir: &str,
    ctrl_url: &str,
    token: &str,
) -> Result<PathBuf, InjectError> {
    if profile_dir.trim().is_empty() || token.trim().is_empty() {
        return Err(InjectError::EmptyExtInput);
    }
    validate_ctrl_url(ctrl_url)?;

    let dir = Path::new(profile_dir).join(DIR_INJECT_EXT);
    std::fs::create_dir_all(&dir)
        .map_err(|e| InjectError::io("控制面扩展: 建目录失败", dir.display().to_string(), e))?;

    let bridge_js = render_with_ctrl(INJECT_BRIDGE_NATIVE_TEMPLATE, ctrl_url, token)?;
    let sw_js = render_with_ctrl(CONTROL_SW_TEMPLATE, ctrl_url, token)?;

    write_file_atomic(&dir.join("inject.js"), NATIVE_INJECT_JS.as_bytes())?;
    write_file_atomic(&dir.join("bridge.js"), bridge_js.as_bytes())?;
    let (manifest, worker) = session_manifest(CONTROL_EXT_MANIFEST);
    write_file_atomic(&dir.join(worker), sw_js.as_bytes())?;
    write_file_atomic(&dir.join("dom_ops.js"), CONTROL_DOM_JS.as_bytes())?;
    write_file_atomic(&dir.join("manifest.json"), manifest.as_bytes())?;

    Ok(dir)
}
