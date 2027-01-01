//! aliasmode-chromium `--fingerprint-explain`：原生 persona 的**唯一可信来源**。
//!
//! `whorl verify` 比对 CDP 读回值、`whorl fingerprint` 展示摘要都从这里解析，
//! 不再依赖 Whorl 旧版 `fpgen` 合成的 GPU / 屏幕 / core 表。

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

const EXPLAIN_TIMEOUT: Duration = Duration::from_secs(10);

/// `--fingerprint-explain` 的结构化结果。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NativePersona {
    /// Chromium 版本号（`159.0.8154.34`）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chromium: String,
    /// persona 平台：`windows` / `macos` / `linux`。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub platform_persona: String,
    /// 宿主平台描述。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host_platform: String,
    /// 指纹种子。
    #[serde(default)]
    pub seed: i64,
    /// WebGL vendor（若 `--fingerprint-explain` 显式输出）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub webgl_vendor: String,
    /// GPU identity（WebGL renderer 来源）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gpu_identity: String,
    /// WebGPU adapter / 能力描述（WebGL renderer 校验的 persona 真源）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub webgpu: String,
    /// CPU 核心数。
    #[serde(default)]
    pub cpu_cores: i64,
    /// 设备内存（GiB）。
    #[serde(default)]
    pub memory_gib: i64,
    /// 面板规格（如 `1920x1080`）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub panel: String,
    /// `locale.application`。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub locale_application: String,
    /// `locale.timezone`。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub locale_timezone: String,
    /// `screen.width`。
    #[serde(default)]
    pub screen_width: i64,
    /// `screen.height`。
    #[serde(default)]
    pub screen_height: i64,
    /// 设备像素比（若 `--fingerprint-explain` 显式输出）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_pixel_ratio: Option<f64>,
    /// 内核实际暴露的 User-Agent（若 `--fingerprint-explain` 显式输出）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user_agent: String,
    /// 已知限制条目。
    #[serde(default)]
    pub limitations: Vec<String>,
}

impl NativePersona {
    /// 是否解析到任何有效字段。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chromium.is_empty()
            && self.platform_persona.is_empty()
            && self.seed == 0
            && self.cpu_cores == 0
            && self.memory_gib == 0
            && self.screen_width == 0
            && self.screen_height == 0
            && self.device_pixel_ratio.is_none()
            && self.webgl_vendor.is_empty()
            && self.gpu_identity.is_empty()
            && self.webgpu.is_empty()
            && self.user_agent.is_empty()
    }

    /// 期望的 `navigator.platform`：windows → `Win32`，macos → `MacIntel`。
    #[must_use]
    pub fn navigator_platform(&self) -> &'static str {
        match self.platform_persona.trim().to_ascii_lowercase().as_str() {
            "macos" | "mac" => "MacIntel",
            "linux" => "Linux",
            _ => "Win32",
        }
    }

    /// 期望的 Chrome 主版本号（`chromium` 的点分第一段）。
    #[must_use]
    pub fn major_version(&self) -> Option<i64> {
        self.chromium
            .split('.')
            .next()
            .and_then(|s| s.trim().parse::<i64>().ok())
    }

    /// WebGL renderer 校验栈：优先 `webgpu`，其次 `gpu_identity`。
    #[must_use]
    pub fn webgl_hint(&self) -> &str {
        if !self.webgpu.is_empty() {
            &self.webgpu
        } else {
            &self.gpu_identity
        }
    }
}

/// 把一行 key 归一成 `lowercase` + 单空格（`platform persona` / `platform_persona` 同键）。
fn norm_key(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(['-', '*', '•'])
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn first_i64(s: &str) -> i64 {
    let mut digits = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else if !digits.is_empty() {
            break;
        }
    }
    digits.parse().unwrap_or(0)
}

fn first_f64(s: &str) -> Option<f64> {
    let mut token = String::new();
    let mut seen_dot = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            token.push(c);
        } else if c == '.' && !seen_dot && !token.is_empty() {
            seen_dot = true;
            token.push(c);
        } else if !token.is_empty() {
            break;
        }
    }
    token
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

fn first_u2(s: &str) -> Option<(i64, i64)> {
    let lower = s.to_lowercase();
    for part in lower.split(|c: char| !c.is_ascii_digit() && c != 'x') {
        if let Some((a, b)) = part.split_once('x')
            && let (Ok(w), Ok(h)) = (a.parse::<i64>(), b.parse::<i64>())
            && w > 0
            && h > 0
        {
            return Some((w, h));
        }
    }
    None
}

/// 按连续两个以上空格（或制表符）切列；兼容真实 `aliasmode-chromium --fingerprint-explain`
/// 的对齐表格式（`key   value` 与 `surface   layer   evidence   value`）。
fn split_aligned_columns(s: &str) -> Vec<&str> {
    let mut cols = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut start = 0;
    while i < bytes.len() {
        let is_gap =
            bytes[i] == b'\t' || (bytes[i] == b' ' && i + 1 < bytes.len() && bytes[i + 1] == b' ');
        if is_gap {
            let part = s[start..i].trim();
            if !part.is_empty() {
                cols.push(part);
            }
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                i += 1;
            }
            start = i;
            continue;
        }
        i += 1;
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        cols.push(tail);
    }
    cols
}

/// 解析 `--fingerprint-explain` 的输出。
///
/// 同时兼容：
/// - 真实 `aliasmode-chromium 159` 的空格对齐表（2 列头字段 + 4 列 surface 表 + `limitations` 列表）
/// - 简单 `key: value` / `key = value` 行格式
///
/// 缺失的字段保留零值；一条可识别字段都没有时返回 `Err`。
///
/// # Errors
/// 输出为空或不含任何可识别字段。
pub fn parse_fingerprint_explain(raw: &str) -> Result<NativePersona, String> {
    let mut out = NativePersona::default();
    let mut in_limitations = false;
    let mut recognized = 0usize;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            in_limitations = false;
            continue;
        }
        // 跳过 `! ...` 操作说明行与表头。
        if trimmed.starts_with('!') {
            continue;
        }
        if in_limitations {
            if let Some(item) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
            {
                let item = item.trim();
                if !item.is_empty() {
                    out.limitations.push(item.to_string());
                }
                continue;
            }
            in_limitations = false;
        }
        if norm_key(trimmed) == "limitations" || norm_key(trimmed) == "limitation" {
            in_limitations = true;
            continue;
        }

        // 先按对齐多列拆（仅当确实是无 `:`/`=` 的真实 table 行时取首尾列），
        // 否则按 `key: value` / `key = value` 解析。
        let aligned = split_aligned_columns(trimmed);
        let (k_raw, v_raw) = if aligned.len() >= 2 && !aligned[0].contains([':', '=']) {
            (aligned[0], aligned[aligned.len() - 1])
        } else if let Some(pair) = trimmed.split_once(':').or_else(|| trimmed.split_once('=')) {
            pair
        } else {
            continue;
        };
        let key = norm_key(k_raw);
        if key == "surface" {
            continue;
        }
        let value = v_raw.trim().trim_matches('"').trim();
        let mut hit = true;
        match key.as_str() {
            "chromium" | "chromium version" | "version" => out.chromium = value.to_string(),
            "platform persona" | "persona" | "fingerprint platform" => {
                out.platform_persona = value.to_ascii_lowercase();
            }
            "host platform" | "host os" | "host" => out.host_platform = value.to_string(),
            "seed" | "fingerprint seed" => out.seed = first_i64(value),
            "gpu vendor" | "webgl vendor" => out.webgl_vendor = value.to_string(),
            "gpu identity" | "gpu" | "gpu renderer" | "webgl renderer" => {
                out.gpu_identity = value.to_string();
            }
            "webgpu" | "webgpu info" | "webgpu adapter" => out.webgpu = value.to_string(),
            "user agent" | "ua" => out.user_agent = value.to_string(),
            "cpu" | "cpu cores" | "cores" | "hardware concurrency" => {
                out.cpu_cores = first_i64(value);
            }
            "memory" | "memory gib" | "ram" | "device memory" => {
                let v = first_i64(value);
                // aliasmode-chromium 在命令行显式指定 --fingerprint-device-memory 时
                // 可能在 memory 行输出字节数（如 `8589934592`），换算回 GiB。
                out.memory_gib = if v >= (1 << 30) { v / (1 << 30) } else { v };
            }
            "panel" | "screen" => {
                out.panel = value.to_string();
                if let Some((w, h)) = first_u2(value) {
                    if out.screen_width == 0 {
                        out.screen_width = w;
                    }
                    if out.screen_height == 0 {
                        out.screen_height = h;
                    }
                }
            }
            "locale application" | "locale app" | "application locale" => {
                out.locale_application = value.to_string();
            }
            "locale timezone" | "timezone" => out.locale_timezone = value.to_string(),
            "screen width" | "width" => out.screen_width = first_i64(value),
            "screen height" | "height" => out.screen_height = first_i64(value),
            "dpr"
            | "device pixel ratio"
            | "screen dpr"
            | "screen device pixel ratio"
            | "scale factor" => {
                out.device_pixel_ratio = first_f64(value);
            }
            "limitations" | "limitation" => {
                if value.is_empty() {
                    in_limitations = true;
                } else {
                    out.limitations.extend(
                        value
                            .split(',')
                            .map(|s| s.trim().trim_start_matches(['-', '*', '•']).trim())
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                    );
                }
            }
            _ => hit = false,
        }
        if hit && !value.is_empty() {
            recognized += 1;
        }
    }
    if recognized == 0 {
        return Err("无法解析 --fingerprint-explain 输出（没有可识别字段）".to_string());
    }
    Ok(out)
}

/// 运行 `<bin> <fingerprint args> --fingerprint-explain` 并解析结果；10 秒超时。
///
/// # Errors
/// 启动失败、非零退出、超时或输出无法解析。
pub fn query_native_persona(bin: &Path, args: &[String]) -> Result<NativePersona, String> {
    if bin.as_os_str().is_empty() {
        return Err("内核路径为空".to_string());
    }
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .arg("--fingerprint-explain")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if !cfg!(windows) {
        cmd.env("DISPLAY", "");
    }
    crate::version::hide_console(&mut cmd);
    let label = format!("{} --fingerprint-explain", bin.display());
    let (code, out, err) = crate::version::run_capture(&mut cmd, EXPLAIN_TIMEOUT, &label)?;
    if code != Some(0) {
        return Err(format!(
            "执行 {label} 失败: exit status {}",
            code.unwrap_or(-1)
        ));
    }
    let text = String::from_utf8_lossy(&out);
    let fallback = String::from_utf8_lossy(&err);
    match parse_fingerprint_explain(&text) {
        Ok(p) => Ok(p),
        Err(e) if fallback.trim().is_empty() => Err(e),
        Err(_) => parse_fingerprint_explain(&fallback),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
chromium: 159.0.8154.34
platform persona: windows
host platform: Windows 11 24H2
seed: 880303
gpu_identity: ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)
webgpu: NVIDIA GeForce RTX 3060
cpu: 8 cores
memory: 8 GiB
panel: 1920x1080
locale.application: fr-FR
locale.timezone: Europe/Paris
screen.width: 1920
screen.height: 1080
limitations:
  - WebGL renderer 不含 D3D11 子串
  - Widevine 缺失
";

    #[test]
    fn parses_full_explain_output() {
        let p = parse_fingerprint_explain(SAMPLE).expect("parse");
        assert_eq!(p.chromium, "159.0.8154.34");
        assert_eq!(p.platform_persona, "windows");
        assert_eq!(p.host_platform, "Windows 11 24H2");
        assert_eq!(p.seed, 880303);
        assert!(p.gpu_identity.contains("RTX 3060"));
        assert_eq!(p.webgpu, "NVIDIA GeForce RTX 3060");
        assert_eq!(p.cpu_cores, 8);
        assert_eq!(p.memory_gib, 8);
        assert_eq!(p.panel, "1920x1080");
        assert_eq!(p.locale_application, "fr-FR");
        assert_eq!(p.locale_timezone, "Europe/Paris");
        assert_eq!(p.screen_width, 1920);
        assert_eq!(p.screen_height, 1080);
        assert_eq!(p.limitations.len(), 2);
        assert_eq!(p.major_version(), Some(159));
        assert_eq!(p.navigator_platform(), "Win32");
    }

    #[test]
    fn parses_real_aliasmode_columnar_output() {
        let raw = "\
apostate fingerprint composition

  chromium            159.0.8154.34
  profile schema      3
  platform persona    windows
  host platform       windows
  seed                100001

surface                                       layer             evidence               value
gpu_identity                                  dispersion        catalogue-value        d3d11-nvidia-geforce-gtx-1050-ti
webgpu                                        anchor            physical-ground-truth  NVIDIA GeForce GTX 1050 Ti
cpu                                           dispersion        public-corpus          cores-4
memory                                        dispersion        catalogue-value        gib-8
panel                                         dispersion        public-corpus          fhd-1080p
locale.application                            command-line      operator               en-US
  ! explanatory note ignored
locale.timezone                               command-line      operator               America/New_York
  ! locale.timezone was set from the command line
screen.width                                  command-line      operator               1366
screen.height                                 command-line      operator               768

limitations
  - the host graphics backend was inferred to be d3d11
  - screen.width: overridden by operator
";
        let p = parse_fingerprint_explain(raw).expect("parse real output");
        assert_eq!(p.memory_gib, 8);
        assert_eq!(p.chromium, "159.0.8154.34");
        // 显式传 --fingerprint-device-memory=8 时 aliasmode 会输出字节数 8589934592。
        let bytes_raw = "chromium  159.0.8154.34\nmemory  command-line  operator  8589934592\n";
        assert_eq!(parse_fingerprint_explain(bytes_raw).unwrap().memory_gib, 8);
        assert_eq!(p.platform_persona, "windows");
        assert_eq!(p.host_platform, "windows");
        assert_eq!(p.seed, 100001);
        assert_eq!(p.gpu_identity, "d3d11-nvidia-geforce-gtx-1050-ti");
        assert_eq!(p.webgpu, "NVIDIA GeForce GTX 1050 Ti");
        assert_eq!(p.cpu_cores, 4);
        assert_eq!(p.memory_gib, 8);
        assert_eq!(p.panel, "fhd-1080p");
        assert_eq!(p.locale_application, "en-US");
        assert_eq!(p.locale_timezone, "America/New_York");
        assert_eq!(p.screen_width, 1366);
        assert_eq!(p.screen_height, 768);
        assert_eq!(p.limitations.len(), 2);
        assert_eq!(p.webgl_hint(), "NVIDIA GeForce GTX 1050 Ti");
    }

    #[test]
    fn accepts_equals_and_underscore_keys_and_macos_platform() {
        let raw = "platform_persona = macos\ncpu_cores=10\nmemory_gib=16 GiB\nscreen_width=1440\nscreen_height=900\n";
        let p = parse_fingerprint_explain(raw).expect("parse");
        assert_eq!(p.platform_persona, "macos");
        assert_eq!(p.navigator_platform(), "MacIntel");
        assert_eq!(p.cpu_cores, 10);
        assert_eq!(p.memory_gib, 16);
        assert_eq!(p.screen_width, 1440);
        assert_eq!(p.screen_height, 900);
    }

    #[test]
    fn rejects_empty_or_unknown_output() {
        assert!(parse_fingerprint_explain("").is_err());
        assert!(parse_fingerprint_explain("nothing useful here\n").is_err());
    }

    #[test]
    fn parses_vendor_dpr_and_user_agent_fields() {
        let raw = "\
webgl vendor: Google Inc. (NVIDIA)
webgl renderer: ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)
device pixel ratio: 1.5
user agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.8154.113 Safari/537.36
";
        let p = parse_fingerprint_explain(raw).expect("parse");
        assert_eq!(p.webgl_vendor, "Google Inc. (NVIDIA)");
        assert!(p.gpu_identity.contains("RTX 4070"));
        assert_eq!(p.device_pixel_ratio, Some(1.5));
        assert!(p.user_agent.contains("Chrome/159.0.8154.113"));
        assert!(!p.is_empty());
    }

    #[test]
    fn query_against_fake_script_when_supported() {
        // Windows 上直接 spawn .cmd 需要 cmd 壳；这里用 cfg 守卫，保证 CI 跨平台一致。
        #[cfg(target_os = "macos")]
        let (path, body) = {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.keep().join("fake-kernel.sh");
            (
                p,
                "#!/bin/sh\nprintf 'chromium: 159.0.8154.34\\nplatform persona: macos\\ncpu: 8\\n'\n",
            )
        };
        #[cfg(target_os = "linux")]
        let (path, body) = {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.keep().join("fake-kernel.sh");
            (
                p,
                "#!/bin/sh\nprintf 'chromium: 159.0.8154.34\\nplatform persona: linux\\ncpu: 8\\n'\n",
            )
        };
        #[cfg(windows)]
        let (path, body) = {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.keep().join("fake-kernel.cmd");
            (
                p,
                "@echo off\r\necho chromium: 159.0.8154.34\r\necho platform persona: windows\r\necho cpu: 8\r\n",
            )
        };
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&path, body).unwrap();
            let mut perm = std::fs::metadata(&path).unwrap().permissions();
            perm.set_mode(0o755);
            std::fs::set_permissions(&path, perm).unwrap();
        }
        #[cfg(windows)]
        {
            std::fs::write(&path, body).unwrap();
        }
        let p = query_native_persona(&path, &["--fingerprint=1".to_string()]).expect("query");
        assert_eq!(p.chromium, "159.0.8154.34");
        assert_eq!(p.cpu_cores, 8);
        #[cfg(windows)]
        assert_eq!(p.platform_persona, "windows");
        #[cfg(target_os = "macos")]
        assert_eq!(p.platform_persona, "macos");
        #[cfg(target_os = "linux")]
        assert_eq!(p.platform_persona, "linux");
    }
}
