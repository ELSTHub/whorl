//! 平台标识、可执行名与可下载内核钉死清单（Go `manifest.go`；`download.go` 不在本轮范围）。

use serde::{Deserialize, Serialize};

/// 清单条目的平台标识：Linux。
pub const PLATFORM_LINUX: &str = "linux";
/// 清单条目的平台标识：Windows。
pub const PLATFORM_WINDOWS: &str = "windows";
/// 清单条目的平台标识：macOS。
pub const PLATFORM_MACOS: &str = "macos";

/// 跨平台目标标识：Windows x64。
pub const TARGET_WINDOWS_X64: &str = "windows-x64";
/// 跨平台目标标识：macOS arm64。
pub const TARGET_MACOS_ARM64: &str = "macos-arm64";
/// 跨平台目标标识：macOS x64。
pub const TARGET_MACOS_X64: &str = "macos-x64";
/// 跨平台目标标识：Linux x64。
pub const TARGET_LINUX_X64: &str = "linux-x64";

const EXEC_NAME_LINUX: &str = "chrome";
const EXEC_NAME_WINDOWS: &str = "chrome.exe";

/// macOS `.app` bundle 内常见的可执行文件相对路径（按探测顺序）。
pub const MACOS_EXEC_CANDIDATES: &[&str] = &[
    "Chromium.app/Contents/MacOS/Chromium",
    "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
];

/// 把 GOOS 折成清单里的平台标识：windows / macos 各自原名，其余一律 linux。
#[must_use]
pub fn platform_for(goos: &str) -> &'static str {
    match goos {
        PLATFORM_WINDOWS => PLATFORM_WINDOWS,
        PLATFORM_MACOS => PLATFORM_MACOS,
        _ => PLATFORM_LINUX,
    }
}

/// 把 (os, arch) 映射成跨平台目标标识；不认识的组合回退到 `linux-x64`。
#[must_use]
pub fn target_for(os: &str, arch: &str) -> &'static str {
    let os = platform_for(os);
    let arch = match arch {
        "aarch64" => "arm64",
        other => other,
    };
    match (os, arch) {
        (PLATFORM_WINDOWS, _) => TARGET_WINDOWS_X64,
        (PLATFORM_MACOS, "arm64") => TARGET_MACOS_ARM64,
        (PLATFORM_MACOS, _) => TARGET_MACOS_X64,
        _ => TARGET_LINUX_X64,
    }
}

/// 当前构建目标的跨平台目标标识（`windows-x64` / `macos-arm64` / `macos-x64` / `linux-x64`）。
#[must_use]
pub fn current_target() -> &'static str {
    target_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// 目标标识拆回 (os, arch)；不认识的返回 None。
fn split_target(target: &str) -> Option<(&'static str, &'static str)> {
    match target.trim() {
        TARGET_WINDOWS_X64 => Some((PLATFORM_WINDOWS, "x64")),
        TARGET_MACOS_ARM64 => Some((PLATFORM_MACOS, "arm64")),
        TARGET_MACOS_X64 => Some((PLATFORM_MACOS, "x64")),
        TARGET_LINUX_X64 => Some((PLATFORM_LINUX, "x64")),
        _ => None,
    }
}

/// 指定平台的主程序文件名。
#[must_use]
pub fn exec_name_for(platform: &str) -> &'static str {
    if platform == PLATFORM_WINDOWS {
        EXEC_NAME_WINDOWS
    } else if platform == PLATFORM_MACOS {
        "Chromium"
    } else {
        EXEC_NAME_LINUX
    }
}

/// 当前构建目标的平台标识（"linux" / "windows" / "macos"）。
#[must_use]
pub fn platform() -> &'static str {
    if cfg!(windows) {
        PLATFORM_WINDOWS
    } else if cfg!(target_os = "macos") {
        PLATFORM_MACOS
    } else {
        PLATFORM_LINUX
    }
}

/// 当前平台上内核主程序的文件名（linux "chrome" / windows "chrome.exe" / macOS "Chromium"）。
#[must_use]
pub fn exec_name() -> &'static str {
    exec_name_for(platform())
}

/// 另一个平台的主程序文件名。
#[must_use]
pub fn alt_exec_name() -> &'static str {
    if platform() == PLATFORM_WINDOWS {
        EXEC_NAME_LINUX
    } else {
        EXEC_NAME_WINDOWS
    }
}

/// 判定一个目录像不像装好的内核时依次尝试的主程序名：本平台在前，另一平台在后。
#[must_use]
pub fn exec_candidates() -> Vec<&'static str> {
    if cfg!(target_os = "macos") {
        let mut v = MACOS_EXEC_CANDIDATES.to_vec();
        v.push(exec_name());
        v.push(alt_exec_name());
        return v;
    }
    vec![exec_name(), alt_exec_name()]
}

/// 指定目标的可执行文件候选相对路径（按探测顺序）。
#[must_use]
pub fn exec_candidates_for_target(target: &str) -> Vec<&'static str> {
    match target.trim() {
        TARGET_MACOS_ARM64 | TARGET_MACOS_X64 => MACOS_EXEC_CANDIDATES
            .iter()
            .copied()
            .chain(["Chromium", EXEC_NAME_LINUX])
            .collect(),
        TARGET_WINDOWS_X64 => vec![EXEC_NAME_WINDOWS, EXEC_NAME_LINUX],
        TARGET_LINUX_X64 => vec![EXEC_NAME_LINUX, EXEC_NAME_WINDOWS],
        _ => exec_candidates(),
    }
}

fn find_exec_in(dir: &std::path::Path, candidates: &[&str]) -> Option<std::path::PathBuf> {
    for name in candidates {
        let p = dir.join(name);
        if let Ok(st) = std::fs::metadata(&p)
            && st.is_file()
            && st.len() > 0
        {
            return Some(absolutize(&p));
        }
    }
    None
}

/// 在 dir 下找主程序，找到返回绝对路径；找不到返回 None。
///
/// 顺序：当前平台主程序、另一平台主程序、macOS `.app` bundle 内可执行文件。
#[must_use]
pub fn find_installed_exec(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut cands = exec_candidates();
    cands.extend_from_slice(MACOS_EXEC_CANDIDATES);
    find_exec_in(dir, &cands)
}

/// 按目标标识在 dir 下找主程序；macOS 目标优先探测 `.app` bundle 内可执行文件。
#[must_use]
pub fn find_installed_exec_for(target: &str, dir: &std::path::Path) -> Option<std::path::PathBuf> {
    find_exec_in(dir, &exec_candidates_for_target(target))
}

fn absolutize(p: &std::path::Path) -> std::path::PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|c| c.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    }
}

/// 可下载内核版本的完整描述（Go `kernel.Entry`），json 名与 Go tag 一致。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default, rename = "url")]
    pub url: String,
    #[serde(default, rename = "sha256")]
    pub sha256: String,
    #[serde(default, rename = "sizeBytes")]
    pub size_bytes: i64,
    #[serde(default, rename = "dirName")]
    pub dir_name: String,
    #[serde(default, rename = "archiveName")]
    pub archive_name: String,
    #[serde(default, rename = "publishedAt")]
    pub published_at: String,
    #[serde(default, rename = "minMajor")]
    pub min_major: i64,
    #[serde(default, rename = "type")]
    pub kind_type: String,
    /// CPU 架构（如 `"x64"` / `"arm64"`）；旧式条目为空。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arch: String,
    /// 跨平台目标标识（如 `"windows-x64"` / `"macos-arm64"`）；旧式条目为空。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// 主程序相对解压目录的路径（macOS `.app` 内可执行文件用）。
    #[serde(
        default,
        rename = "execRelPath",
        skip_serializing_if = "String::is_empty"
    )]
    pub exec_rel_path: String,
}

/// 外部 `kernel-manifest.json` 的整体结构。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelManifest {
    #[serde(default, rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(default, rename = "updatedAt")]
    pub updated_at: String,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

fn valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn has_control_char(s: &str) -> bool {
    s.chars().any(|c| c == '\0' || c.is_control())
}

fn has_drive_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        || (b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':')
}

/// 校验 `execRelPath`（空值视为未设置，返回 Ok）。
///
/// 非空时必须是以 `/` 或 `\` 分隔的相对路径：禁止绝对路径、Windows 盘符前缀、
/// 控制字符，以及任何 `.` / `..` / 空分段。
pub fn validate_exec_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Ok(());
    }
    if has_control_char(rel) {
        return Err(format!("execRelPath 含控制字符: {rel:?}"));
    }
    if rel.starts_with('/') || rel.starts_with('\\') || has_drive_prefix(rel) {
        return Err(format!("execRelPath 不得是绝对路径: {rel:?}"));
    }
    for seg in rel.split(['/', '\\']) {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("execRelPath 含非法分段 {seg:?}: {rel:?}"));
        }
        if seg.contains(':') {
            return Err(format!("execRelPath 分段含盘符或冒号: {rel:?}"));
        }
    }
    Ok(())
}

/// 校验 `dirName`（空值视为未设置，返回 Ok）。
///
/// 非空时只允许单级安全目录名：禁止 `/`、`\`、`.`、`..`、盘符前缀与控制字符。
pub fn validate_dir_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Ok(());
    }
    if has_control_char(name) {
        return Err(format!("dirName 含控制字符: {name:?}"));
    }
    if name.contains('/') || name.contains('\\') {
        return Err(format!("dirName 不得含路径分隔符: {name:?}"));
    }
    if name == "." || name == ".." || name.contains("..") {
        return Err(format!("dirName 不得含上级或当前目录: {name:?}"));
    }
    if name.contains(':') || has_drive_prefix(name) {
        return Err(format!("dirName 含盘符或冒号: {name:?}"));
    }
    Ok(())
}

/// 解析外部清单 JSON：接受 `{ "entries": [...] }` 对象或裸 `[...]` 数组。
///
/// 每条必填项（`version` / `url` / `sha256` / `sizeBytes`）不合法时返回带条目下标的错误。
pub fn parse_manifest_json(raw: &str) -> Result<KernelManifest, String> {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("清单为空".to_string());
    }
    let mut m: KernelManifest = if trimmed.starts_with('[') {
        let entries: Vec<Entry> =
            serde_json::from_str(trimmed).map_err(|e| format!("解析清单数组失败: {e}"))?;
        KernelManifest {
            schema_version: 0,
            updated_at: String::new(),
            entries,
        }
    } else {
        serde_json::from_str(trimmed).map_err(|e| format!("解析清单对象失败: {e}"))?
    };
    for (i, e) in m.entries.iter().enumerate() {
        if e.version.trim().is_empty() {
            return Err(format!("entries[{i}]: 缺少 version"));
        }
        if e.url.trim().is_empty() {
            return Err(format!("entries[{i}]: 缺少 url"));
        }
        if !valid_sha256(e.sha256.trim()) {
            return Err(format!(
                "entries[{i}]: sha256 必须是 64 位十六进制字符串，实际为 {:?}",
                e.sha256
            ));
        }
        if e.size_bytes <= 0 {
            return Err(format!(
                "entries[{i}]: sizeBytes 必须大于 0，实际为 {}",
                e.size_bytes
            ));
        }
        if let Err(msg) = validate_exec_rel_path(&e.exec_rel_path) {
            return Err(format!("entries[{i}]: {msg}"));
        }
        if let Err(msg) = validate_dir_name(&e.dir_name) {
            return Err(format!("entries[{i}]: {msg}"));
        }
    }
    for e in &mut m.entries {
        e.sha256 = e.sha256.trim().to_ascii_lowercase();
    }
    Ok(m)
}

fn entry_matches_target(e: &Entry, target: &str, os: &str, arch: &str) -> u8 {
    if !e.target.is_empty() && e.target.trim().eq_ignore_ascii_case(target) {
        return 2;
    }
    let ep = if e.platform.is_empty() {
        PLATFORM_LINUX
    } else {
        e.platform.as_str()
    };
    if !e.arch.is_empty() {
        if ep.eq_ignore_ascii_case(os) && e.arch.eq_ignore_ascii_case(arch) {
            return 1;
        }
        return 0;
    }
    // 旧式条目只有 platform：仅 linux / windows 两种，缺省按 x64。
    if (ep == PLATFORM_LINUX || ep == PLATFORM_WINDOWS)
        && ep.eq_ignore_ascii_case(os)
        && arch.eq_ignore_ascii_case("x64")
    {
        return 1;
    }
    0
}

/// 按目标筛选条目：优先精确 `entry.target`，其次 `platform + arch`，最后旧式 `platform`。
///
/// `version` 为 Some 时只匹配该版本（去首尾空白后精确比较）；空字符串视为未指定。
#[must_use]
pub fn select_entry_for_target<'a>(
    entries: &'a [Entry],
    version: Option<&str>,
    target: &str,
) -> Option<&'a Entry> {
    let want_ver = version.map(str::trim).filter(|v| !v.is_empty());
    let (os, arch) = split_target(target)?;
    let mut best: Option<(u8, &'a Entry)> = None;
    for e in entries {
        if let Some(v) = want_ver
            && e.version.trim() != v
        {
            continue;
        }
        let rank = entry_matches_target(e, target.trim(), os, arch);
        if rank == 0 {
            continue;
        }
        if best.is_none_or(|(r, _)| rank > r) {
            best = Some((rank, e));
        }
    }
    best.map(|(_, e)| e)
}

/// 外部清单来源的环境变量名。
pub const ENV_KERNEL_MANIFEST: &str = "WHORL_KERNEL_MANIFEST";

/// 读取外部清单来源：本地文件路径、`file://` URL 或 `http(s)://` URL。
///
/// HTTP 走同步 reqwest 客户端（30 分钟整体超时，与下载一致），本地文件直接读 UTF-8。
pub fn load_manifest_source(src: &str) -> Result<KernelManifest, String> {
    let src = src.trim();
    if src.is_empty() {
        return Err("清单来源为空".to_string());
    }
    let raw = if let Some(rest) = src.strip_prefix("file://") {
        let path = file_url_to_path(rest);
        std::fs::read_to_string(&path)
            .map_err(|e| format!("读取清单文件 {} 失败: {e}", path.display()))?
    } else if src.starts_with("http://") || src.starts_with("https://") {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30 * 60))
            .build()
            .map_err(|e| format!("创建清单 HTTP 客户端失败: {e}"))?;
        let resp = client
            .get(src)
            .header(reqwest::header::USER_AGENT, "whorl-kernel-fetch/1")
            .send()
            .map_err(|e| format!("请求清单 {src} 失败: {e}"))?;
        if resp.status().as_u16() != 200 {
            return Err(format!(
                "下载清单 {src} 返回 HTTP {}",
                resp.status().as_u16()
            ));
        }
        resp.text()
            .map_err(|e| format!("读取清单 {src} 响应失败: {e}"))?
    } else {
        let path = strip_windows_file_url(src);
        std::fs::read_to_string(path).map_err(|e| format!("读取清单文件 {path} 失败: {e}"))?
    };
    parse_manifest_json(&raw)
}

fn file_url_to_path(rest: &str) -> std::path::PathBuf {
    let rest = rest
        .split(['?', '#'])
        .next()
        .unwrap_or(rest)
        .trim_start_matches("localhost");
    let decoded = percent_decode(rest);
    // Windows 的 file:///C:/x 去掉开头多余的 /。
    let decoded = if decoded.len() > 2
        && decoded.starts_with('/')
        && decoded.as_bytes()[1].is_ascii_alphabetic()
        && decoded.as_bytes()[2] == b':'
    {
        decoded[1..].to_string()
    } else {
        decoded
    };
    std::path::PathBuf::from(decoded)
}

fn strip_windows_file_url(src: &str) -> &str {
    src.strip_prefix("file:").unwrap_or(src)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 从 `WHORL_KERNEL_MANIFEST` 读取外部清单；未设置时回退到内置清单条目。
///
/// 环境变量设置但加载失败时返回错误，不静默回退。
pub fn load_manifest_from_env() -> Result<KernelManifest, String> {
    match std::env::var(ENV_KERNEL_MANIFEST) {
        Ok(src) if !src.trim().is_empty() => load_manifest_source(&src),
        _ => Ok(KernelManifest {
            schema_version: 1,
            updated_at: String::new(),
            entries: manifest_entries(),
        }),
    }
}

fn entry_platform(e: &Entry) -> &str {
    if e.platform.is_empty() {
        PLATFORM_LINUX
    } else {
        e.platform.as_str()
    }
}

/// 默认内核版本：`159.0.8154.113`（修复字宽与已知答案绘图；当前仅支持 Windows / Linux）。
pub const DEFAULT_KERNEL_VERSION: &str = "159.0.8154.113";
/// 上一版内核版本（保留用于已安装窗口重装原版本）。
pub const LEGACY_KERNEL_VERSION: &str = "159.0.8154.34";

/// 当前默认内核版本。
#[must_use]
pub fn default_version() -> &'static str {
    DEFAULT_KERNEL_VERSION
}

fn entry_win113() -> Entry {
    Entry {
        version: DEFAULT_KERNEL_VERSION.into(),
        platform: PLATFORM_WINDOWS.into(),
        url: "https://github.com/aliasmode/aliasmode-chromium/releases/download/v159.0.8154.113-aliasmode.1/aliasmode-chromium-159.0.8154.113-windows-x64.zip".into(),
        sha256: "dddc9f673a6acae1a00e5880fa202e474288ecaed7069d3ed3080daa28615274".into(),
        size_bytes: 215_743_913,
        dir_name: "aliasmode-chromium-159.0.8154.113-windows-x64".into(),
        archive_name: "aliasmode-chromium-159.0.8154.113-windows-x64.zip".into(),
        published_at: "2026-12-24".into(),
        min_major: 159,
        kind_type: "chrome".into(),
        arch: "x64".into(),
        target: TARGET_WINDOWS_X64.into(),
        exec_rel_path: "chrome.exe".into(),
    }
}

fn entry_linux113() -> Entry {
    Entry {
        version: DEFAULT_KERNEL_VERSION.into(),
        platform: PLATFORM_LINUX.into(),
        url: "https://github.com/aliasmode/aliasmode-chromium/releases/download/v159.0.8154.113-aliasmode.1/aliasmode-chromium-159.0.8154.113-linux-x64.tar.zst".into(),
        sha256: "b9a1c12c79291af87f0292566b69fa5ee208aa37f15a8ce7b509f6960ee25c6e".into(),
        size_bytes: 175_288_528,
        dir_name: "aliasmode-chromium-159.0.8154.113-linux-x64".into(),
        archive_name: "aliasmode-chromium-159.0.8154.113-linux-x64.tar.zst".into(),
        published_at: "2026-12-24".into(),
        min_major: 159,
        kind_type: "chrome".into(),
        arch: "x64".into(),
        target: TARGET_LINUX_X64.into(),
        exec_rel_path: "chrome".into(),
    }
}

fn entry_win34() -> Entry {
    Entry {
        version: LEGACY_KERNEL_VERSION.into(),
        platform: PLATFORM_WINDOWS.into(),
        url: "https://github.com/aliasmode/aliasmode-chromium/releases/download/v159.0.8154.34-aliasmode.1/aliasmode-chromium-159.0.8154.34-windows-x64.zip".into(),
        sha256: "eb6eb8dc1f11d728f7e4546fefd3433e23e367878c203ab4f2099a41d113b9c3".into(),
        size_bytes: 214_909_917,
        dir_name: "aliasmode-chromium-159.0.8154.34-windows-x64".into(),
        archive_name: "aliasmode-chromium-159.0.8154.34-windows-x64.zip".into(),
        published_at: "2026-11-29".into(),
        min_major: 159,
        kind_type: "chrome".into(),
        arch: "x64".into(),
        target: TARGET_WINDOWS_X64.into(),
        exec_rel_path: "chrome.exe".into(),
    }
}

fn entry_linux34() -> Entry {
    Entry {
        version: LEGACY_KERNEL_VERSION.into(),
        platform: PLATFORM_LINUX.into(),
        url: "https://github.com/aliasmode/aliasmode-chromium/releases/download/v159.0.8154.34-aliasmode.1/aliasmode-chromium-159.0.8154.34-linux-x64.tar.zst".into(),
        sha256: "bbc9a86fe2a0632fa79ba898e8834ec75769222c6bb31cee49191e2c3b864982".into(),
        size_bytes: 175_301_010,
        dir_name: "aliasmode-chromium-159.0.8154.34-linux-x64".into(),
        archive_name: "aliasmode-chromium-159.0.8154.34-linux-x64.tar.zst".into(),
        published_at: "2026-11-29".into(),
        min_major: 159,
        kind_type: "chrome".into(),
        arch: "x64".into(),
        target: TARGET_LINUX_X64.into(),
        exec_rel_path: "chrome".into(),
    }
}

/// 内置清单：默认 `159.0.8154.113`（2026-12-24），并保留 `159.0.8154.34` 供旧窗口重装。
#[must_use]
pub fn manifest_entries() -> Vec<Entry> {
    vec![
        entry_win113(),
        entry_linux113(),
        entry_win34(),
        entry_linux34(),
    ]
}

/// 按版本号精确匹配清单条目，优先当前构建目标（区分 macOS arm64 / x64）；找不到返回 None。
#[must_use]
pub fn lookup(version: &str) -> Option<Entry> {
    let v = version.trim();
    if v.is_empty() {
        return None;
    }
    let want = platform();
    let all = manifest_entries();
    if let Some(e) = select_entry_for_target(&all, Some(v), current_target()) {
        return Some(e.clone());
    }
    all.into_iter()
        .find(|e| e.version == v && entry_platform(e) == want)
}

/// 按平台 + 版本精确匹配（不依赖当前构建目标）。
#[must_use]
pub fn lookup_for(platform: &str, version: &str) -> Option<Entry> {
    let v = version.trim();
    if v.is_empty() {
        return None;
    }
    let p = platform_for(platform);
    manifest_entries()
        .into_iter()
        .find(|e| e.version == v && entry_platform(e) == p)
}

/// 按解压目录名反查（不按平台过滤）。
#[must_use]
pub fn lookup_dir(dir_name: &str) -> Option<Entry> {
    let d = dir_name.trim();
    if d.is_empty() {
        return None;
    }
    manifest_entries().into_iter().find(|e| e.dir_name == d)
}

/// 当前构建目标的清单条目（macOS 区分 arm64 / x64，绝不同时列两条同名条目）。
#[must_use]
pub fn entries() -> Vec<Entry> {
    let targeted = entries_for_target(current_target());
    if !targeted.is_empty() {
        return targeted;
    }
    entries_for(platform())
}

/// 指定跨平台目标（`macos-arm64` / `macos-x64` / `windows-x64` / `linux-x64`）的清单条目。
#[must_use]
pub fn entries_for_target(target: &str) -> Vec<Entry> {
    let t = target.trim();
    if t.is_empty() {
        return Vec::new();
    }
    let default_ver = default_version();
    manifest_entries()
        .into_iter()
        .filter(|e| {
            e.version == default_ver
                && select_entry_for_target(std::slice::from_ref(e), None, t).is_some()
        })
        .collect()
}

/// 指定平台的全部清单条目。
#[must_use]
pub fn entries_for(platform: &str) -> Vec<Entry> {
    let p = platform_for(platform);
    let default_ver = default_version();
    manifest_entries()
        .into_iter()
        .filter(|e| entry_platform(e) == p && e.version == default_ver)
        .collect()
}
