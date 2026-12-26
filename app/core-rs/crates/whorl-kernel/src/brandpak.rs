//! Chromium PAK v5 解包/重打包与安装后品牌补丁。
//!
//! 上游 `aliasmode-chromium` 的 pak 布局（已在 159.0.8154.34 的 locales / resources.pak 实测往返一致）：
//! - 12 字节头：`version(u32=5)`、`encoding(u8)`、`reserved([u8;3])`、`entry_count(u16)`、`alias_count(u16)`。
//! - `entry_count` 个 `<id(u16), offset(u32)>` 主表项，紧跟 `<0(u16), end_offset(u32)>` 哨兵。
//! - `alias_count` 个 `<alias_id(u16), target_index(u16)>` 别名项（target_index 是主表下标）。
//! - 主表项数据按顺序紧密排列，无对齐间隙；未修改条目原样保留字节（包括 gzip 压缩条目）。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::KernelError;

fn io_err(e: std::io::Error) -> KernelError {
    KernelError::Other(format!("文件读写失败: {e}"))
}

const PAK_VERSION: u32 = 5;
const HEADER_LEN: usize = 12;
const BACKUP_SUFFIX: &str = ".whorl-bak";
const MARKER_FILE: &str = ".whorl-brand-patch.json";
/// 补丁规则变更时递增，使旧幂等标记自动失效并先还原再重打。
const PATCH_RULE_VERSION: u32 = 6;

/// 内置多尺寸透明任务栏图标（16/32/48/64/128/256），替换 `chrome.exe` 与 `chrome.dll` 的 PE 图标组。
const TASKBAR_ICO: &[u8] = include_bytes!("../assets/brand/browser-window.ico");

/// 默认替换前的内核完整产品名（`IDS_PRODUCT_NAME`）。
pub const DEFAULT_FROM_BRAND: &str = "AliasMode Chromium";
/// 默认目标品牌名（替换 `AliasMode Chromium` 与独立的 `Chromium` 文案）。
pub const DEFAULT_BRAND_NAME: &str = "Whorl";

/// 环境变量开关与自定义项。
pub const ENV_BRAND_PATCH: &str = "WHORL_BRAND_PATCH";
pub const ENV_BRAND_NAME: &str = "WHORL_BRAND_NAME";
pub const ENV_BRAND_FROM_NAME: &str = "WHORL_BRAND_FROM_NAME";
pub const ENV_BRAND_LOGO_24: &str = "WHORL_BRAND_LOGO_24";
pub const ENV_BRAND_LOGO_64: &str = "WHORL_BRAND_LOGO_64";

/// `current-channel-logo`（设置页左上、关于页卡片、工具栏共用）在 Chromium pak 里的资源 ID。
const LOGO_ICON_IDS: &[u16] = &[13303, 13305];

/// 内置 Whorl logo（来自 `whorl-logo-final.zip` 的透明底图，按像素尺寸缩放）。
const LOGO_16_PNG: &[u8] = include_bytes!("../assets/brand/whorl-logo-16.png");
const LOGO_32_PNG: &[u8] = include_bytes!("../assets/brand/whorl-logo-32.png");
const LOGO_64_PNG: &[u8] = include_bytes!("../assets/brand/whorl-logo-64.png");

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if !png.starts_with(PNG_MAGIC) || png.len() < 24 {
        return None;
    }
    Some((
        u32::from_be_bytes(png[16..20].try_into().ok()?),
        u32::from_be_bytes(png[20..24].try_into().ok()?),
    ))
}

fn builtin_logo_for_size(w: u32, h: u32) -> Option<&'static [u8]> {
    if w != h {
        return None;
    }
    match w {
        16 => Some(LOGO_16_PNG),
        32 => Some(LOGO_32_PNG),
        64 => Some(LOGO_64_PNG),
        _ => None,
    }
}

/// 一个已解析的 PAK v5 包；主表顺序保持不变以维持别名索引有效。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PakArchive {
    pub encoding: u8,
    pub entries: Vec<(u16, Vec<u8>)>,
    pub aliases: Vec<(u16, u16)>,
}

impl PakArchive {
    #[must_use]
    pub fn new(entries: Vec<(u16, Vec<u8>)>, aliases: Vec<(u16, u16)>) -> Self {
        Self {
            encoding: 1,
            entries,
            aliases,
        }
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, KernelError> {
        if bytes.len() < HEADER_LEN + 6 {
            return Err(KernelError::Other("pak 文件小于最小头部".into()));
        }
        let version = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        if version != PAK_VERSION {
            return Err(KernelError::Other(format!(
                "仅支持 PAK v{PAK_VERSION}，实际版本 {version}"
            )));
        }
        let encoding = bytes[4];
        let n = usize::from(u16::from_le_bytes(bytes[8..10].try_into().unwrap()));
        let na = usize::from(u16::from_le_bytes(bytes[10..12].try_into().unwrap()));
        let data_start = HEADER_LEN + (n + 1) * 6 + na * 4;
        if data_start > bytes.len() {
            return Err(KernelError::Other("pak 索引表越界".into()));
        }
        let mut offsets = Vec::with_capacity(n + 1);
        let mut ids = Vec::with_capacity(n);
        for i in 0..n {
            let pos = HEADER_LEN + i * 6;
            ids.push(u16::from_le_bytes(bytes[pos..pos + 2].try_into().unwrap()));
            offsets.push(u32::from_le_bytes(bytes[pos + 2..pos + 6].try_into().unwrap()) as usize);
        }
        let sentinel_off = u32::from_le_bytes(
            bytes[HEADER_LEN + n * 6 + 2..HEADER_LEN + n * 6 + 6]
                .try_into()
                .unwrap(),
        ) as usize;
        offsets.push(sentinel_off);
        if sentinel_off != bytes.len() || offsets[0] < data_start {
            return Err(KernelError::Other("pak 数据偏移不合法".into()));
        }
        for pair in offsets.windows(2) {
            if pair[1] < pair[0] || pair[1] > bytes.len() {
                return Err(KernelError::Other("pak 条目偏移非单调或越界".into()));
            }
        }
        let mut entries = Vec::with_capacity(n);
        for (i, id) in ids.into_iter().enumerate() {
            entries.push((id, bytes[offsets[i]..offsets[i + 1]].to_vec()));
        }
        let mut aliases = Vec::with_capacity(na);
        let alias_base = HEADER_LEN + (n + 1) * 6;
        for i in 0..na {
            let pos = alias_base + i * 4;
            let aid = u16::from_le_bytes(bytes[pos..pos + 2].try_into().unwrap());
            let target = u16::from_le_bytes(bytes[pos + 2..pos + 4].try_into().unwrap());
            if usize::from(target) >= n {
                return Err(KernelError::Other("pak 别名目标索引越界".into()));
            }
            aliases.push((aid, target));
        }
        Ok(Self {
            encoding,
            entries,
            aliases,
        })
    }

    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let n = self.entries.len();
        let na = self.aliases.len();
        let data_start = HEADER_LEN + (n + 1) * 6 + na * 4;
        let mut out = Vec::with_capacity(data_start + 64);
        out.extend_from_slice(&PAK_VERSION.to_le_bytes());
        out.push(self.encoding);
        out.extend_from_slice(&[0, 0, 0]);
        out.extend_from_slice(&(n as u16).to_le_bytes());
        out.extend_from_slice(&(na as u16).to_le_bytes());

        let mut cur = data_start;
        let mut chunks = Vec::with_capacity(n);
        for (id, data) in &self.entries {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&(cur as u32).to_le_bytes());
            cur += data.len();
            chunks.push(data.as_slice());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(cur as u32).to_le_bytes());
        for (aid, target) in &self.aliases {
            out.extend_from_slice(&aid.to_le_bytes());
            out.extend_from_slice(&target.to_le_bytes());
        }
        for c in chunks {
            out.extend_from_slice(c);
        }
        out
    }

    pub fn replace_entry(&mut self, id: u16, data: &[u8]) -> bool {
        if let Some(slot) = self.entries.iter_mut().find(|(k, _)| *k == id) {
            slot.1 = data.to_vec();
            true
        } else {
            false
        }
    }

    pub fn replace_text(&mut self, from: &str, to: &str, keep_copyright: bool) -> usize {
        let mut changed = 0;
        for (_, data) in &mut self.entries {
            let Ok(s) = std::str::from_utf8(data) else {
                continue;
            };
            if !s.contains(from) {
                continue;
            }
            if keep_copyright && (s.contains("chromium.org") || s.contains("The Chromium Authors"))
            {
                continue;
            }
            let next = replace_outside_links(s, from, to);
            if next == s {
                continue;
            }
            *data = next.into_bytes();
            changed += 1;
        }
        changed
    }
}

/// 替换正文品牌词，但保留 `<a ...>Chromium</a>` 等超链接标签内的文本（如开源项目链接）。
fn replace_outside_links(s: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut cursor = 0;
    while let Some(rel_start) = s[cursor..].find("<a ") {
        let a_start = cursor + rel_start;
        out.push_str(&s[cursor..a_start].replace(from, to));
        let after = &s[a_start..];
        let Some(rel_end) = after.find("</a>") else {
            out.push_str(after);
            return out;
        };
        let a_end = a_start + rel_end + "</a>".len();
        out.push_str(&s[a_start..a_end]);
        cursor = a_end;
    }
    out.push_str(&s[cursor..].replace(from, to));
    out
}

/// 品牌补丁参数。
#[derive(Debug, Clone)]
pub struct BrandPatchConfig {
    pub from_name: String,
    pub brand_name: String,
    pub logo_24: Option<Vec<u8>>,
    pub logo_64: Option<Vec<u8>>,
    /// 默认 true：把 `chrome_100_percent.pak` / `chrome_200_percent.pak` 里的 Chromium logo
    /// 替换为内置 Whorl 图标（Windows 下同时替换 `chrome.exe` / `chrome.dll` 的任务栏图标资源）。
    pub replace_logo: bool,
}

impl Default for BrandPatchConfig {
    fn default() -> Self {
        Self {
            from_name: DEFAULT_FROM_BRAND.to_string(),
            brand_name: DEFAULT_BRAND_NAME.to_string(),
            logo_24: None,
            logo_64: None,
            replace_logo: true,
        }
    }
}

impl BrandPatchConfig {
    /// 按环境变量读取配置；`WHORL_BRAND_PATCH=0/false/off` 时返回 `None`。
    #[must_use]
    pub fn from_env() -> Option<Self> {
        if std::env::var(ENV_BRAND_PATCH)
            .map(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "0" | "false" | "off" | "no"
                )
            })
            .unwrap_or(false)
        {
            return None;
        }
        let brand_name = std::env::var(ENV_BRAND_NAME)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_BRAND_NAME.to_string());
        let from_name = std::env::var(ENV_BRAND_FROM_NAME)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_FROM_BRAND.to_string());
        let read_logo = |key: &str| -> Option<Vec<u8>> {
            let p = std::env::var(key).ok()?;
            let p = p.trim();
            if p.is_empty() {
                return None;
            }
            fs::read(p).ok().filter(|b| b.starts_with(PNG_MAGIC))
        };
        Some(Self {
            from_name,
            brand_name,
            logo_24: read_logo(ENV_BRAND_LOGO_24),
            logo_64: read_logo(ENV_BRAND_LOGO_64),
            replace_logo: !std::env::var("WHORL_BRAND_LOGO")
                .map(|v| {
                    matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "0" | "false" | "off" | "no"
                    )
                })
                .unwrap_or(false),
        })
    }

    pub fn validate(&self) -> Result<(), KernelError> {
        if self.brand_name.trim().is_empty() {
            return Err(KernelError::Other("品牌名不能为空".into()));
        }
        for (label, logo) in [("logo_24", &self.logo_24), ("logo_64", &self.logo_64)] {
            if let Some(b) = logo
                && png_size(b).is_none()
            {
                return Err(KernelError::Other(format!("{label} 不是合法的 PNG 文件")));
            }
        }
        Ok(())
    }

    fn patch_key(&self) -> String {
        let mut h = Sha256::new();
        h.update(PATCH_RULE_VERSION.to_le_bytes());
        h.update(self.from_name.as_bytes());
        h.update(b"\0");
        h.update(self.brand_name.as_bytes());
        h.update(b"\0");
        if let Some(l) = &self.logo_24 {
            h.update(l);
        }
        h.update(b"\0");
        if let Some(l) = &self.logo_64 {
            h.update(l);
        }
        h.update(b"\0");
        h.update([u8::from(self.replace_logo)]);
        if self.replace_logo {
            h.update(LOGO_16_PNG);
            h.update(LOGO_32_PNG);
            h.update(LOGO_64_PNG);
            h.update(TASKBAR_ICO);
        }
        hex_lower(&h.finalize())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PatchMarker {
    key: String,
    brand_name: String,
    patched_files: Vec<String>,
}

/// 一次补丁/还原的结果摘要。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrandPatchReport {
    pub skipped: bool,
    pub restored: bool,
    pub patched_files: Vec<String>,
    pub strings_replaced: usize,
}

/// 在内核根目录执行品牌补丁。已存在备份时先还原再重打，保证换品牌名/改图标可重复执行。
pub fn apply_brand_patch(
    dir: &Path,
    cfg: &BrandPatchConfig,
) -> Result<BrandPatchReport, KernelError> {
    cfg.validate()?;
    let marker_path = dir.join(MARKER_FILE);
    let key = cfg.patch_key();
    if let Ok(raw) = fs::read_to_string(&marker_path)
        && let Ok(m) = serde_json::from_str::<PatchMarker>(&raw)
        && m.key == key
        && m.patched_files.iter().all(|rel| dir.join(rel).is_file())
    {
        return Ok(BrandPatchReport {
            skipped: true,
            restored: false,
            patched_files: m.patched_files,
            strings_replaced: 0,
        });
    }

    let mut targets: Vec<PathBuf> = Vec::new();
    let locales = dir.join("locales");
    if let Ok(rd) = fs::read_dir(&locales) {
        for ent in rd.flatten() {
            let p = ent.path();
            let Some(fname) = p.file_name().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            if !fname.ends_with(".pak") || is_gender_pak(&fname) {
                continue;
            }
            if fs::metadata(&p).map(|m| m.len() >= 18).unwrap_or(false) {
                targets.push(p);
            }
        }
    }
    for extra in [
        "resources.pak",
        "chrome_100_percent.pak",
        "chrome_200_percent.pak",
    ] {
        let p = dir.join(extra);
        if p.is_file() {
            targets.push(p);
        }
    }

    restore_backups(dir, &targets)?;

    let mut report = BrandPatchReport::default();
    for path in targets {
        let raw = fs::read(&path).map_err(io_err)?;
        let mut pak = PakArchive::parse(&raw)?;
        let fname = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut changed = false;

        if fname != "resources.pak"
            && fname != "chrome_100_percent.pak"
            && fname != "chrome_200_percent.pak"
        {
            let keep_copyright = cfg.brand_name != "Chromium";
            let n_full = pak.replace_text(&cfg.from_name, &cfg.brand_name, keep_copyright);
            let n_partial = pak.replace_text("Chromium", &cfg.brand_name, keep_copyright);
            if n_full + n_partial > 0 {
                report.strings_replaced += n_full + n_partial;
                changed = true;
            }
        }

        if fname == "chrome_100_percent.pak" || fname == "chrome_200_percent.pak" {
            let mut overrides: Vec<(usize, Vec<u8>)> = Vec::new();
            for (idx, (id, data)) in pak.entries.iter().enumerate() {
                if !LOGO_ICON_IDS.contains(id) {
                    continue;
                }
                if let Some((w, h)) = png_size(data) {
                    let custom = match (w, h) {
                        (16, 16) => cfg.logo_24.as_deref(),
                        (24, 24) => cfg.logo_24.as_deref(),
                        _ => cfg.logo_64.as_deref(),
                    };
                    if let Some(bytes) = custom {
                        overrides.push((idx, bytes.to_vec()));
                    } else if cfg.replace_logo
                        && let Some(def) = builtin_logo_for_size(w, h)
                    {
                        overrides.push((idx, def.to_vec()));
                    }
                }
            }
            for (idx, bytes) in overrides {
                pak.entries[idx].1 = bytes;
                changed = true;
            }
        }

        if !changed {
            continue;
        }
        let backup = backup_path(&path);
        if !backup.exists() {
            fs::copy(&path, &backup).map_err(io_err)?;
        }
        atomic_write(&path, &pak.to_bytes())?;
        if let Some(rel) = relative_slash(dir, &path) {
            report.patched_files.push(rel);
        }
    }

    let mut pe_incomplete = false;
    if cfg.replace_logo {
        pe_incomplete = !patch_pe_icons(dir, TASKBAR_ICO, &mut report.patched_files);
    }
    if !patch_pe_version_strings(
        dir,
        &cfg.brand_name,
        &cfg.from_name,
        &mut report.patched_files,
    ) {
        pe_incomplete = true;
    }

    if pe_incomplete {
        // 部分文件（如运行中被占用的 chrome.dll）未写入成功：不记录完成标记，
        // 让下次启动前检查或手动重跑继续补打剩余部分。
        let _ = fs::remove_file(&marker_path);
        return Ok(report);
    }

    let marker = PatchMarker {
        key,
        brand_name: cfg.brand_name.clone(),
        patched_files: report.patched_files.clone(),
    };
    atomic_write(
        &marker_path,
        serde_json::to_string_pretty(&marker)
            .map_err(|e| KernelError::Other(format!("序列化补丁标记失败: {e}")))?
            .as_bytes(),
    )?;
    Ok(report)
}

/// 从 `.whorl-bak` 备份还原全部被补丁改过的 pak 并删除标记文件。
pub fn restore_brand_patch(dir: &Path) -> Result<BrandPatchReport, KernelError> {
    let marker_path = dir.join(MARKER_FILE);
    let mut files: HashSet<PathBuf> = HashSet::new();
    if let Ok(raw) = fs::read_to_string(&marker_path)
        && let Ok(m) = serde_json::from_str::<PatchMarker>(&raw)
    {
        for rel in m.patched_files {
            files.insert(dir.join(rel));
        }
    }
    // 同时兜底扫描整个目录下残留的所有 .whorl-bak（包含标记损坏或手工改过的文件）。
    collect_backups(dir, dir, &mut files)?;

    let mut report = BrandPatchReport {
        restored: true,
        ..BrandPatchReport::default()
    };
    for target in files {
        let bak = backup_path(&target);
        if bak.is_file() {
            fs::copy(&bak, &target).map_err(io_err)?;
            let _ = fs::remove_file(&bak);
            if let Some(rel) = relative_slash(dir, &target) {
                report.patched_files.push(rel);
            }
        }
    }
    report.patched_files.sort();
    let _ = fs::remove_file(&marker_path);
    Ok(report)
}

fn is_gender_pak(fname: &str) -> bool {
    fname.ends_with("_FEMININE.pak")
        || fname.ends_with("_MASCULINE.pak")
        || fname.ends_with("_NEUTER.pak")
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_default();
    name.push(BACKUP_SUFFIX);
    path.with_file_name(name)
}

fn restore_backups(dir: &Path, targets: &[PathBuf]) -> Result<(), KernelError> {
    let mut all: HashSet<PathBuf> = targets.iter().cloned().collect();
    collect_backups(dir, dir, &mut all)?;
    for target in all {
        let bak = backup_path(&target);
        if bak.is_file() {
            fs::copy(&bak, &target).map_err(io_err)?;
            fs::remove_file(&bak).map_err(io_err)?;
        }
    }
    Ok(())
}

fn collect_backups(
    _root: &Path,
    dir: &Path,
    out: &mut HashSet<PathBuf>,
) -> Result<(), KernelError> {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => return Ok(()),
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let ft = match ent.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        if ft.is_dir() {
            if ent.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            collect_backups(_root, &p, out)?;
        } else if let Some(s) = p.to_str()
            && let Some(orig) = s.strip_suffix(BACKUP_SUFFIX)
        {
            out.insert(PathBuf::from(orig));
        }
    }
    Ok(())
}

fn relative_slash(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), KernelError> {
    let tmp = path.with_extension(format!(
        "{}.tmp-{}",
        path.extension()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default(),
        std::process::id()
    ));
    fs::write(&tmp, bytes).map_err(io_err)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(KernelError::Other(format!(
            "替换 {} 失败: {e}",
            path.display()
        )));
    }
    Ok(())
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// 快速判断目录是否需要打/补品牌补丁（不修改任何文件，供 launcher 启动前调用）。
#[must_use]
pub fn needs_brand_patch(dir: &Path, cfg: &BrandPatchConfig) -> bool {
    let Ok(raw) = fs::read_to_string(dir.join(MARKER_FILE)) else {
        return true;
    };
    let Ok(m) = serde_json::from_str::<PatchMarker>(&raw) else {
        return true;
    };
    if m.key != cfg.patch_key() {
        return true;
    }
    !m.patched_files.iter().all(|rel| dir.join(rel).is_file())
}

#[cfg(not(windows))]
fn patch_pe_icons(_dir: &Path, _ico: &[u8], _patched: &mut Vec<String>) -> bool {
    true
}

#[cfg(windows)]
fn patch_pe_icons(dir: &Path, ico: &[u8], patched: &mut Vec<String>) -> bool {
    let mut all_ok = true;
    for name in ["chrome.exe", "chrome.dll"] {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        let bak = backup_path(&path);
        if !bak.exists()
            && let Err(e) = fs::copy(&path, &bak)
        {
            tracing::warn!(path = %path.display(), error = %e, "备份 PE 文件失败，跳过图标替换");
            all_ok = false;
            continue;
        }
        match replace_pe_icon_groups(&path, ico) {
            Ok(()) => {
                if let Some(rel) = relative_slash(dir, &path)
                    && !patched.contains(&rel)
                {
                    patched.push(rel);
                }
            }
            Err(e) => {
                all_ok = false;
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "替换任务栏 PE 图标失败（关闭占用该内核的窗口后会自动补打）"
                );
            }
        }
    }
    all_ok
}

#[cfg(not(windows))]
fn patch_pe_version_strings(
    _dir: &Path,
    _brand_name: &str,
    _from_name: &str,
    _patched: &mut Vec<String>,
) -> bool {
    true
}

#[cfg(windows)]
fn patch_pe_version_strings(
    dir: &Path,
    brand_name: &str,
    from_name: &str,
    patched: &mut Vec<String>,
) -> bool {
    let mut all_ok = true;
    for name in ["chrome.exe", "chrome.dll"] {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        let bak = backup_path(&path);
        if !bak.exists()
            && let Err(e) = fs::copy(&path, &bak)
        {
            tracing::warn!(path = %path.display(), error = %e, "备份 PE 文件失败，跳过版本信息品牌替换");
            all_ok = false;
            continue;
        }
        match replace_pe_version_info(&path, brand_name, from_name) {
            Ok(n) => {
                if n > 0 {
                    tracing::info!(path = %path.display(), replaced = n, "PE 版本信息品牌替换完成");
                }
                if let Some(rel) = relative_slash(dir, &path)
                    && !patched.contains(&rel)
                {
                    patched.push(rel);
                }
            }
            Err(e) => {
                all_ok = false;
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "替换 PE 版本信息失败（关闭占用该内核的窗口后会自动补打）"
                );
            }
        }
    }
    all_ok
}

/// 读取 PE `RT_VERSION` 资源中的所有语言版本块，替换品牌字符串后写回。
#[cfg(windows)]
#[allow(unsafe_code)]
fn replace_pe_version_info(
    path: &Path,
    brand_name: &str,
    from_name: &str,
) -> Result<usize, KernelError> {
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows::Win32::System::LibraryLoader::{
        BeginUpdateResourceW, EndUpdateResourceW, EnumResourceLanguagesW, FindResourceExW,
        LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW, LoadResource, LockResource, SizeofResource,
        UpdateResourceW,
    };
    use windows::core::PCWSTR;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let hmod = unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_AS_DATAFILE) }
        .map_err(|e| KernelError::Other(format!("LoadLibraryExW(version) 失败: {e}")))?;

    unsafe extern "system" fn lang_cb(
        _h: HMODULE,
        _t: PCWSTR,
        _n: PCWSTR,
        lang: u16,
        lp: isize,
    ) -> windows::core::BOOL {
        // SAFETY: lp 指向调用栈上的 Vec<u16>，仅在枚举同步期间使用。
        let out = unsafe { &mut *(lp as *mut Vec<u16>) };
        out.push(lang);
        windows::core::BOOL(1)
    }
    unsafe extern "system" fn enum_names_cb(
        _h: HMODULE,
        _t: PCWSTR,
        name: PCWSTR,
        lp: isize,
    ) -> windows::core::BOOL {
        // SAFETY: lp 指向调用栈上的 Vec<Vec<u16>>，仅在枚举同步期间使用。
        let out = unsafe { &mut *(lp as *mut Vec<Vec<u16>>) };
        if (name.0 as usize) < 0x10000 {
            out.push(vec![0xFFFF, name.0 as usize as u16]);
        } else {
            let mut s = Vec::new();
            let mut p = name.0 as *const u16;
            unsafe {
                while *p != 0 {
                    s.push(*p);
                    p = p.add(1);
                }
                s.push(0);
            }
            out.push(s);
        }
        windows::core::BOOL(1)
    }
    use windows::Win32::System::LibraryLoader::EnumResourceNamesW;
    const RT_VERSION_PTR: PCWSTR = PCWSTR(16usize as *const u16);
    let mut names: Vec<Vec<u16>> = Vec::new();
    let _ = unsafe {
        EnumResourceNamesW(
            Some(hmod),
            RT_VERSION_PTR,
            Some(enum_names_cb),
            &mut names as *mut _ as isize,
        )
    };

    // 收集需要改写的资源：(name_id, lang, bytes)
    let mut updates: Vec<(usize, u16, Vec<u8>)> = Vec::new();
    let mut total_replaced = 0usize;
    for n in &names {
        let name_ptr = if n.len() == 2 && n[0] == 0xFFFF {
            PCWSTR(usize::from(n[1]) as *const u16)
        } else {
            PCWSTR(n.as_ptr())
        };
        let mut item_langs: Vec<u16> = Vec::new();
        let _ = unsafe {
            EnumResourceLanguagesW(
                Some(hmod),
                RT_VERSION_PTR,
                name_ptr,
                Some(lang_cb),
                &mut item_langs as *mut _ as isize,
            )
        };
        for lang in item_langs {
            let hres = unsafe { FindResourceExW(Some(hmod), RT_VERSION_PTR, name_ptr, lang) };
            if hres.is_invalid() {
                continue;
            }
            let size = unsafe { SizeofResource(Some(hmod), hres) } as usize;
            if size == 0 {
                continue;
            }
            let hg = match unsafe { LoadResource(Some(hmod), hres) } {
                Ok(g) => g,
                Err(_) => continue,
            };
            let ptr = unsafe { LockResource(hg) } as *const u8;
            if ptr.is_null() {
                continue;
            }
            let raw = unsafe { std::slice::from_raw_parts(ptr, size) };
            let (new_bytes, n_rep) =
                crate::version_info::rewrite_version_strings(raw, brand_name, from_name);
            if n_rep > 0 {
                total_replaced += n_rep;
                let name_id = if n.len() == 2 && n[0] == 0xFFFF {
                    usize::from(n[1])
                } else {
                    0
                };
                updates.push((name_id, lang, new_bytes));
            }
        }
    }
    unsafe {
        let _ = FreeLibrary(hmod);
    }

    if total_replaced == 0 {
        return Ok(0);
    }
    // 仅支持整数 name ID（PE 标准 VS_VERSION_INFO name 恒为 1）
    if updates.iter().any(|(id, _, _)| *id == 0) {
        return Err(KernelError::Other(
            "RT_VERSION 资源名不是标准整数 ID，跳过写入".into(),
        ));
    }

    let hupd = unsafe { BeginUpdateResourceW(PCWSTR(wide.as_ptr()), false) }.map_err(|e| {
        KernelError::Other(format!(
            "BeginUpdateResourceW(version) 失败（文件可能被占用）: {e}"
        ))
    })?;
    for (name_id, lang, bytes) in &updates {
        if let Err(e) = unsafe {
            UpdateResourceW(
                hupd,
                PCWSTR(16usize as *const u16),
                PCWSTR(*name_id as *const u16),
                *lang,
                Some(bytes.as_ptr() as *const core::ffi::c_void),
                bytes.len() as u32,
            )
        } {
            unsafe {
                let _ = EndUpdateResourceW(hupd, true);
            }
            return Err(KernelError::Other(format!(
                "UpdateResourceW(RT_VERSION) 失败: {e}"
            )));
        }
    }
    unsafe { EndUpdateResourceW(hupd, false) }
        .map_err(|e| KernelError::Other(format!("EndUpdateResourceW(version) 失败: {e}")))?;
    Ok(total_replaced)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn list_pe_icon_group_names(path: &Path) -> Result<Vec<Vec<u16>>, KernelError> {
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows::Win32::System::LibraryLoader::{
        EnumResourceNamesW, LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW,
    };
    use windows::core::PCWSTR;

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let hmod = unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_AS_DATAFILE) }
        .map_err(|e| KernelError::Other(format!("LoadLibraryExW 失败: {e}")))?;
    let mut names: Vec<Vec<u16>> = Vec::new();
    unsafe extern "system" fn enum_cb(
        _h: HMODULE,
        _t: PCWSTR,
        name: PCWSTR,
        lp: isize,
    ) -> windows::core::BOOL {
        // SAFETY: lp 是调用栈上的 Vec<Vec<u16>> 指针，仅在 EnumResourceNamesW 同步期间有效。
        let out = unsafe { &mut *(lp as *mut Vec<Vec<u16>>) };
        let raw = name.0 as usize;
        if raw < 0x10000 {
            // 用 [0xFFFF, id] 标记整型资源 ID（MAKEINTRESOURCE），与字符串名区分。
            out.push(vec![0xFFFF, raw as u16]);
        } else {
            let mut s = Vec::new();
            let mut p = name.0 as *const u16;
            unsafe {
                while *p != 0 {
                    s.push(*p);
                    p = p.add(1);
                }
                s.push(0);
            }
            out.push(s);
        }
        windows::core::BOOL(1)
    }
    unsafe {
        let _ = EnumResourceNamesW(
            Some(hmod),
            PCWSTR(14usize as *const u16),
            Some(enum_cb),
            &mut names as *mut _ as isize,
        );
        let _ = FreeLibrary(hmod);
    }
    Ok(names)
}

/// 将 PE 文件里全部 `RT_GROUP_ICON` 重定向到给定 `.ico`，并写入对应 `RT_ICON` 图像资源。
#[cfg(windows)]
#[allow(unsafe_code)]
fn replace_pe_icon_groups(path: &Path, ico: &[u8]) -> Result<(), KernelError> {
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::System::LibraryLoader::{
        BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
    };
    use windows::core::PCWSTR;

    if ico.len() < 6 {
        return Err(KernelError::Other("内置 ICO 数据为空".into()));
    }
    let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
    if count == 0 || 6 + count * 16 > ico.len() {
        return Err(KernelError::Other("ICO 目录不合法".into()));
    }

    const ICON_BASE_ID: u16 = 50000;
    let mut grp: Vec<u8> = Vec::with_capacity(6 + count * 14);
    grp.extend_from_slice(&0u16.to_le_bytes());
    grp.extend_from_slice(&1u16.to_le_bytes());
    grp.extend_from_slice(&(count as u16).to_le_bytes());
    let mut images: Vec<(u16, &[u8])> = Vec::with_capacity(count);
    for i in 0..count {
        let off = 6 + i * 16;
        let w = ico[off];
        let h = ico[off + 1];
        let colors = ico[off + 2];
        let planes_raw = u16::from_le_bytes([ico[off + 4], ico[off + 5]]);
        let planes = if planes_raw == 0 { 1 } else { planes_raw };
        let bitcount_raw = u16::from_le_bytes([ico[off + 6], ico[off + 7]]);
        let bitcount = if bitcount_raw == 0 { 32 } else { bitcount_raw };
        let size = u32::from_le_bytes(ico[off + 8..off + 12].try_into().unwrap());
        let image_off = u32::from_le_bytes(ico[off + 12..off + 16].try_into().unwrap()) as usize;
        let end = image_off.saturating_add(size as usize);
        if end > ico.len() {
            return Err(KernelError::Other("ICO 图像偏移越界".into()));
        }
        let id = ICON_BASE_ID + i as u16;
        grp.push(w);
        grp.push(h);
        grp.push(colors);
        grp.push(0);
        grp.extend_from_slice(&planes.to_le_bytes());
        grp.extend_from_slice(&bitcount.to_le_bytes());
        grp.extend_from_slice(&size.to_le_bytes());
        grp.extend_from_slice(&id.to_le_bytes());
        images.push((id, &ico[image_off..end]));
    }

    // 先枚举组名再关闭模块，避免枚举句柄与 BeginUpdateResourceW 冲突。
    let groups = list_pe_icon_group_names(path)?;
    if groups.is_empty() {
        return Err(KernelError::Other("PE 内没有 RT_GROUP_ICON 资源".into()));
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let hupd = unsafe { BeginUpdateResourceW(PCWSTR(wide.as_ptr()), false) }.map_err(|e| {
        KernelError::Other(format!("BeginUpdateResourceW 失败（文件可能被占用）: {e}"))
    })?;

    for (id, data) in &images {
        if let Err(e) = unsafe {
            UpdateResourceW(
                hupd,
                PCWSTR(3usize as *const u16),
                PCWSTR(usize::from(*id) as *const u16),
                1033,
                Some(data.as_ptr() as *const core::ffi::c_void),
                data.len() as u32,
            )
        } {
            unsafe {
                let _ = EndUpdateResourceW(hupd, true);
            }
            return Err(KernelError::Other(format!(
                "UpdateResourceW(RT_ICON) 失败: {e}"
            )));
        }
    }

    let mut ok_count = 0usize;
    for g in &groups {
        let name_ptr = if g.len() == 2 && g[0] == 0xFFFF {
            PCWSTR(usize::from(g[1]) as *const u16)
        } else {
            PCWSTR(g.as_ptr())
        };
        let res = unsafe {
            UpdateResourceW(
                hupd,
                PCWSTR(14usize as *const u16),
                name_ptr,
                1033,
                Some(grp.as_ptr() as *const core::ffi::c_void),
                grp.len() as u32,
            )
        };
        if res.is_ok() {
            ok_count += 1;
        }
    }
    if ok_count == 0 {
        unsafe {
            let _ = EndUpdateResourceW(hupd, true);
        }
        return Err(KernelError::Other("没有任何图标组写入成功".into()));
    }
    unsafe { EndUpdateResourceW(hupd, false) }
        .map_err(|e| KernelError::Other(format!("EndUpdateResourceW 失败: {e}")))?;
    Ok(())
}
