//! `.whorl` 明文 tar.gz 归档：manifest、Cookie 列表与白名单离线 profile 文件。

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::http::StatusCode;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use tar::{Builder, EntryType, Header};

use crate::error::{AppError, codes};

/// manifest 的 `format` 字段值。
pub const BUNDLE_FORMAT: &str = "whorl-bundle";
/// manifest 版本。
pub const BUNDLE_MANIFEST_VERSION: u32 = 1;

/// 单个文件最大字节数（128 MiB）。
pub const MAX_SINGLE_FILE: u64 = 128 << 20;
/// tar 条目最大条数。
pub const MAX_ENTRIES: usize = 20_000;
/// 解包写入磁盘的总字节上限（1 GiB）。
pub const MAX_TOTAL_EXTRACT: u64 = 1 << 30;
/// gzip 解压流字节上限（防解压炸弹，含未落盘条目与 tar 块头余量）。
pub const MAX_DECOMPRESSED_BYTES: u64 = MAX_TOTAL_EXTRACT + (64 << 20);
/// `manifest.json` 最大字节数。
pub const MAX_MANIFEST_BYTES: u64 = 4 << 20;
/// `cookies.json` 最大字节数。
pub const MAX_COOKIES_BYTES: u64 = 32 << 20;

const PASSWORDS_SKIP_REASON: &str = "Login Data 受系统 os_crypt 保护，跨机加密包不支持明文导出";
const SWITCH_OFF_REASON: &str = "窗口开关关闭";

/// 一种可导出/导入的数据类型。
pub struct BundleType {
    pub name: &'static str,
    pub paths: &'static [&'static str],
    pub portable: bool,
    pub virtual_entry: bool,
    pub enabled: fn(&whorl_model::Window) -> bool,
}

/// 8 类窗口数据定义（`passwords` 因 DPAPI/os_crypt 不可跨机，`portable = false`；`cookies` 走控制面虚拟条目）。
pub const BUNDLE_TYPES: &[BundleType] = &[
    BundleType {
        name: "bookmarks",
        paths: &["Default/Bookmarks", "Default/Bookmarks.bak"],
        portable: true,
        virtual_entry: false,
        enabled: |w| w.book_sync_switch,
    },
    BundleType {
        name: "history",
        paths: &[
            "Default/History",
            "Default/History-journal",
            "Default/History-wal",
            "Default/History-shm",
            "Default/Visited Links",
        ],
        portable: true,
        virtual_entry: false,
        enabled: |w| w.history_sync_switch,
    },
    BundleType {
        name: "tabs",
        paths: &[
            "Default/Sessions",
            "Default/Current Session",
            "Default/Current Tabs",
            "Default/Last Session",
            "Default/Last Tabs",
        ],
        portable: true,
        virtual_entry: false,
        enabled: |w| w.label_sync_switch,
    },
    BundleType {
        name: "cookies",
        paths: &[],
        portable: true,
        virtual_entry: true,
        enabled: |w| w.cookie_sync_switch,
    },
    BundleType {
        name: "passwords",
        paths: &[
            "Default/Login Data",
            "Default/Login Data-journal",
            "Default/Login Data For Account",
        ],
        portable: false,
        virtual_entry: false,
        enabled: |w| w.password_sync_switch,
    },
    BundleType {
        name: "indexeddb",
        paths: &["Default/IndexedDB"],
        portable: true,
        virtual_entry: false,
        enabled: |w| w.db_sync_switch,
    },
    BundleType {
        name: "storage",
        paths: &["Default/Local Storage"],
        portable: true,
        virtual_entry: false,
        enabled: |w| w.storage_sync_switch,
    },
    BundleType {
        name: "session",
        paths: &["Default/Session Storage", "Default/WebStorage"],
        portable: true,
        virtual_entry: false,
        enabled: |w| w.session_sync_switch,
    },
];

/// 离线收集到的单个文件/目录条目。
pub struct OfflineEntry {
    pub type_name: &'static str,
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
    pub is_dir: bool,
    pub is_file: bool,
}

/// `manifest.json` 内容。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleManifest {
    pub format: String,
    pub version: u32,
    pub window: whorl_model::Window,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<whorl_model::Proxy>,
    pub types: Vec<String>,
    pub skipped: Vec<String>,
    #[serde(default)]
    pub skipped_reasons: BTreeMap<String, String>,
    pub cookie_count: usize,
    pub has_browser_data: bool,
    pub generated_at: String,
    pub source_os: String,
    pub note: String,
}

/// 解包 tar.gz 的结果统计与内容。
#[derive(Debug, Clone)]
pub struct ExtractedBundle {
    pub manifest: BundleManifest,
    pub cookies: Vec<whorl_extctl::CookieItem>,
    pub files: i64,
    pub bytes: u64,
    pub skipped: i64,
    pub traversal_blocked: i64,
    pub extracted_types: BTreeMap<String, i64>,
}

/// 按名称查找类型定义。
pub fn bundle_type(name: &str) -> Option<&'static BundleType> {
    let key = name.trim().to_ascii_lowercase();
    BUNDLE_TYPES.iter().find(|t| t.name == key)
}

/// 选择本次包含的类型，返回 `(included, skipped, skipped_reasons, unknown)`（顺序同 `BUNDLE_TYPES`）。
///
/// - `requested` 为 `None`：按窗口开关 `(t.enabled)(win)` 选择默认包含类型，关闭或非便携类型进 `skipped` 并附原因。
/// - `requested` 为 `Some(list)`（`"all"` 展开为全部 8 类）：显式列表是调用方的精确选择，只要 `portable`
///   就纳入 `included`（忽略 `enabled` 开关，避免 UI 勾选后被窗口开关静默丢弃）；`passwords` 即使显式请求也
///   绝不包含，始终进 `skipped` 并附 `os_crypt` 原因；未知名称去重排序后进 `unknown`。
pub fn select_bundle_types(
    win: &whorl_model::Window,
    requested: Option<&[String]>,
) -> (
    Vec<&'static BundleType>,
    Vec<String>,
    BTreeMap<String, String>,
    Vec<String>,
) {
    let (mut included, mut skipped, mut reasons, mut unknown) =
        (Vec::new(), Vec::new(), BTreeMap::new(), Vec::new());
    match requested {
        None => {
            for t in BUNDLE_TYPES {
                if !(t.enabled)(win) {
                    skipped.push(t.name.to_string());
                    reasons.insert(t.name.to_string(), SWITCH_OFF_REASON.to_string());
                } else if !t.portable {
                    skipped.push(t.name.to_string());
                    reasons.insert(t.name.to_string(), PASSWORDS_SKIP_REASON.to_string());
                } else {
                    included.push(t);
                }
            }
        }
        Some(list) => {
            let mut want: HashSet<String> = list
                .iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            let all = want.remove("all");
            for name in &want {
                if bundle_type(name).is_none() {
                    unknown.push(name.clone());
                }
            }
            unknown.sort();
            unknown.dedup();
            for t in BUNDLE_TYPES {
                if !all && !want.contains(t.name) {
                    continue;
                }
                if t.portable {
                    included.push(t);
                } else {
                    skipped.push(t.name.to_string());
                    reasons.insert(t.name.to_string(), PASSWORDS_SKIP_REASON.to_string());
                }
            }
        }
    }
    (included, skipped, reasons, unknown)
}

/// 收集白名单离线条目，返回 `(entries, symlinks_skipped)`。
/// 未生成的白名单根路径允许缺失。已发现的子项若无法读取则中止导出。
pub fn collect_offline_entries(
    profile_dir: &Path,
    types: &[&'static BundleType],
) -> Result<(Vec<OfflineEntry>, usize), AppError> {
    let (mut out, mut links, mut seen) = (Vec::new(), 0usize, HashSet::new());
    for t in types.iter().filter(|t| t.portable && !t.virtual_entry) {
        for root in t.paths {
            let rel = root.replace('\\', "/");
            let abs = profile_dir.join(root);
            if !abs.starts_with(profile_dir) {
                return Err(fs_err(&format!("超出 Profile 目录: {rel}")));
            }
            if seen.insert(abs.clone()) {
                collect_path(&abs, &rel, t.name, true, &mut out, &mut links)?;
            }
        }
    }
    Ok((out, links))
}

fn collect_path(
    abs: &Path,
    rel: &str,
    type_name: &'static str,
    optional_root: bool,
    out: &mut Vec<OfflineEntry>,
    links: &mut usize,
) -> Result<(), AppError> {
    let md = match fs::symlink_metadata(abs) {
        Ok(md) => md,
        Err(e) if optional_root && e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(fs_err(&format!("检查 {rel} 失败: {e}"))),
    };
    let ft = md.file_type();
    if ft.is_symlink() {
        *links += 1;
        return Ok(());
    }
    if !ft.is_dir() && !ft.is_file() {
        return Err(fs_err(&format!("不支持的文件类型: {rel}")));
    }
    if ft.is_file() && md.len() > MAX_SINGLE_FILE {
        return Err(too_large_err(&format!("{rel} 超过 {MAX_SINGLE_FILE} 字节")));
    }
    if out.len() >= MAX_ENTRIES - 1 {
        return Err(too_many_err());
    }
    out.push(OfflineEntry {
        type_name,
        rel: rel.to_string(),
        abs: abs.to_path_buf(),
        size: md.len(),
        is_dir: ft.is_dir(),
        is_file: ft.is_file(),
    });
    if ft.is_dir() {
        let mut children = fs::read_dir(abs)
            .and_then(|dir| dir.collect::<io::Result<Vec<_>>>())
            .map_err(|e| fs_err(&format!("遍历 {rel} 失败: {e}")))?;
        children.sort_by_key(|ent| ent.file_name());
        for child in children {
            let name = child
                .file_name()
                .into_string()
                .map_err(|_| fs_err(&format!("{rel} 下有非 UTF-8 文件名")))?;
            collect_path(
                &child.path(),
                &format!("{rel}/{name}"),
                type_name,
                false,
                out,
                links,
            )?;
        }
    }
    Ok(())
}

// 计量实际 tar 流，包含长路径扩展头、块填充与结尾，和导入的解压上限一致。
struct TarSink {
    gz: GzEncoder<Vec<u8>>,
    bytes: u64,
}

impl Write for TarSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.gz.write(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.gz.flush()
    }
}

/// 写入 tar.gz（`manifest.json` 打头 + 尾部换行、可选 `cookies.json`、白名单离线条目）。
/// 发现超限或文件变化时中止，避免返回不完整或无法导入的备份。
pub fn write_bundle_tar_gz(
    manifest: &BundleManifest,
    cookies: Option<&[whorl_extctl::CookieItem]>,
    entries: &[OfflineEntry],
    mtime: u64,
) -> Result<Vec<u8>, AppError> {
    if entries.len() > MAX_ENTRIES - 1 - usize::from(cookies.is_some()) {
        return Err(too_many_err());
    }
    let mut total = 0u64;
    for e in entries.iter().filter(|e| e.is_file) {
        if e.size > MAX_SINGLE_FILE {
            return Err(too_large_err(&format!(
                "{} 超过 {MAX_SINGLE_FILE} 字节",
                e.rel
            )));
        }
        total += e.size;
        if total > MAX_TOTAL_EXTRACT {
            return Err(too_large_err(&format!(
                "文件总量超过 {MAX_TOTAL_EXTRACT} 字节"
            )));
        }
    }
    let mut manifest_bytes = serde_json::to_vec_pretty(manifest)
        .map_err(|e| fs_err(&format!("序列化 manifest 失败: {e}")))?;
    manifest_bytes.push(b'\n');
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(too_large_err(&format!(
            "manifest.json 超过 {MAX_MANIFEST_BYTES} 字节"
        )));
    }
    let mut tw = Builder::new(TarSink {
        gz: GzEncoder::new(Vec::new(), Compression::default()),
        bytes: 0,
    });
    append_bytes(&mut tw, "manifest.json", &manifest_bytes, mtime)?;
    if let Some(list) = cookies {
        let b =
            serde_json::to_vec(list).map_err(|e| fs_err(&format!("序列化 cookies 失败: {e}")))?;
        if b.len() as u64 > MAX_COOKIES_BYTES {
            return Err(too_large_err(&format!(
                "cookies.json 超过 {MAX_COOKIES_BYTES} 字节"
            )));
        }
        append_bytes(&mut tw, "cookies.json", &b, mtime)?;
    }

    for e in entries {
        let mut name = format!("{}/{}", e.type_name, e.rel);
        if e.is_dir == e.is_file
            || clean_safe_tar_name(&name).is_none()
            || !bundle_type(e.type_name).is_some_and(|t| {
                t.portable && !t.virtual_entry && path_allowed_for_type(t, &e.rel, e.is_dir)
            })
        {
            return Err(fs_err(&format!("无法恢复的归档路径: {name}")));
        }
        let md = fs::symlink_metadata(&e.abs)
            .map_err(|err| fs_err(&format!("检查 {} 失败: {err}", e.rel)))?;
        if md.is_dir() != e.is_dir || md.is_file() != e.is_file || (e.is_file && md.len() != e.size)
        {
            return Err(fs_err(&format!("导出时文件发生变化: {}", e.rel)));
        }
        if e.is_dir && !name.ends_with('/') {
            name.push('/');
        }
        let mut h = Header::new_gnu();
        h.set_mtime(mtime);
        if e.is_dir {
            h.set_entry_type(EntryType::Directory);
            h.set_size(0);
            h.set_mode(0o700);
            if let Err(err) = tw.append_data(&mut h, &name, io::empty()) {
                return Err(fs_err(&format!("写目录条目失败: {err}")));
            }
            continue;
        }
        let file =
            File::open(&e.abs).map_err(|err| fs_err(&format!("打开 {} 失败: {err}", e.rel)))?;
        let mut reader = file.take(e.size);
        h.set_entry_type(EntryType::Regular);
        h.set_size(e.size);
        h.set_mode(0o600);
        if let Err(err) = tw.append_data(&mut h, &name, &mut reader) {
            return Err(fs_err(&format!("写文件条目失败: {err}")));
        }
        let end_size = reader
            .get_ref()
            .metadata()
            .map_err(|err| fs_err(&format!("检查 {} 失败: {err}", e.rel)))?
            .len();
        if reader.limit() != 0 || end_size != e.size {
            return Err(fs_err(&format!("导出时文件大小发生变化: {}", e.rel)));
        }
    }
    let sink = tw
        .into_inner()
        .map_err(|e| fs_err(&format!("结束 tar 失败: {e}")))?;
    if sink.bytes > MAX_DECOMPRESSED_BYTES {
        return Err(too_large_err(&format!(
            "tar 总量超过 {MAX_DECOMPRESSED_BYTES} 字节"
        )));
    }
    sink.gz
        .finish()
        .map_err(|e| fs_err(&format!("结束 gzip 失败: {e}")))
}

fn append_bytes(
    tw: &mut Builder<impl Write>,
    name: &str,
    bytes: &[u8],
    mtime: u64,
) -> Result<(), AppError> {
    let mut h = Header::new_gnu();
    h.set_entry_type(EntryType::Regular);
    h.set_size(bytes.len() as u64);
    h.set_mode(0o600);
    h.set_mtime(mtime);
    h.set_path(name)
        .map_err(|e| fs_err(&format!("tar 路径失败: {e}")))?;
    h.set_cksum();
    tw.append(&h, bytes)
        .map_err(|e| fs_err(&format!("写 {name} 失败: {e}")))
}

/// 只读取 tar.gz 中的 manifest 与 Cookie 列表（不落盘离线文件）。
pub fn read_bundle_manifest(
    tar_gz: &[u8],
) -> Result<(BundleManifest, Vec<whorl_extctl::CookieItem>), AppError> {
    let (manifest, cookies) = scan_metadata(tar_gz)?;
    Ok((manifest, cookies.unwrap_or_default()))
}

/// 解包 tar.gz 到目标 profile 目录，拒绝路径穿越、符号链接与非白名单条目。
/// 先完整扫描并校验 manifest/cookies（不落盘），再按白名单写离线文件（绝不写 `manifest.json` / `cookies.json`）。
pub fn extract_bundle_tar_gz(
    tar_gz: &[u8],
    profile_dir: &Path,
) -> Result<ExtractedBundle, AppError> {
    let (manifest, cookies_opt) = scan_metadata(tar_gz)?;
    let mut out = ExtractedBundle {
        manifest,
        cookies: cookies_opt.unwrap_or_default(),
        files: 0,
        bytes: 0,
        skipped: 0,
        traversal_blocked: 0,
        extracted_types: BTreeMap::new(),
    };
    let exceeded = Arc::new(AtomicBool::new(false));
    let mut ar = tar::Archive::new(limited_gz(tar_gz, &exceeded));
    for entry_res in ar.entries().map_err(|e| map_tar_err(&exceeded, e))? {
        let mut entry = entry_res.map_err(|e| map_tar_err(&exceeded, e))?;
        let raw_name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let stripped = raw_name
            .strip_prefix("./")
            .unwrap_or(&raw_name)
            .trim_end_matches('/');
        if matches!(stripped, "manifest.json" | "cookies.json") {
            continue;
        }

        let etype = entry.header().entry_type();
        let is_dir = etype.is_dir();
        let is_file = etype.is_file() || etype == EntryType::Continuous;
        if !is_dir && !is_file {
            out.skipped += 1;
            continue;
        }
        let Some(name) = clean_safe_tar_name(&raw_name) else {
            out.skipped += 1;
            out.traversal_blocked += 1;
            continue;
        };
        let Some((type_part, rel)) = name.split_once('/') else {
            out.skipped += 1;
            continue;
        };
        let Some(tt) = bundle_type(type_part).filter(|t| t.portable && !t.virtual_entry) else {
            out.skipped += 1;
            continue;
        };
        let abs = profile_dir.join(rel);
        if !path_allowed_for_type(tt, rel, is_dir) || !abs.starts_with(profile_dir) {
            out.skipped += 1;
            out.traversal_blocked += 1;
            continue;
        }

        if is_dir {
            create_dirs_safe(profile_dir, &abs)?;
            continue;
        }
        let size = entry.size();
        if size > MAX_SINGLE_FILE {
            out.skipped += 1;
            continue;
        }
        if out.bytes.saturating_add(size) > MAX_TOTAL_EXTRACT {
            return Err(too_large_err(&format!(
                "解包总量超过 {MAX_TOTAL_EXTRACT} 字节"
            )));
        }
        if let Some(parent) = abs.parent() {
            create_dirs_safe(profile_dir, parent)?;
        }
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&abs)
            .map_err(|e| fs_err(&format!("写文件 {} 失败: {e}", abs.display())))?;
        let copied = io::copy(&mut entry.by_ref().take(size), &mut f)
            .map_err(|e| fs_err(&format!("写入 {} 失败: {e}", abs.display())))?;
        f.flush().map_err(|e| fs_err(&format!("flush 失败: {e}")))?;
        out.files += 1;
        out.bytes += copied;
        *out.extracted_types.entry(tt.name.to_string()).or_insert(0) += 1;
    }
    if exceeded.load(Ordering::Relaxed) {
        return Err(too_large_err(&format!(
            "解压总字节超过 {MAX_DECOMPRESSED_BYTES}"
        )));
    }
    Ok(out)
}

/// 第一遍扫描：验证 gzip 可解压、条目数与解压字节上限，读 `manifest.json` / `cookies.json` 并校验格式与版本。
fn scan_metadata(
    tar_gz: &[u8],
) -> Result<(BundleManifest, Option<Vec<whorl_extctl::CookieItem>>), AppError> {
    let exceeded = Arc::new(AtomicBool::new(false));
    let mut ar = tar::Archive::new(limited_gz(tar_gz, &exceeded));
    let (mut manifest_bytes, mut cookies_bytes, mut count) = (None, None, 0usize);
    for entry_res in ar.entries().map_err(|e| map_tar_err(&exceeded, e))? {
        let mut entry = entry_res.map_err(|e| map_tar_err(&exceeded, e))?;
        count += 1;
        if count > MAX_ENTRIES {
            return Err(too_many_err());
        }
        let raw = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let clean = raw.strip_prefix("./").unwrap_or(&raw).trim_end_matches('/');
        let cap = match clean {
            "manifest.json" => MAX_MANIFEST_BYTES,
            "cookies.json" => MAX_COOKIES_BYTES,
            _ => continue,
        };
        let buf = read_capped_entry(&mut entry, cap, clean, &exceeded)?;
        if clean == "manifest.json" {
            manifest_bytes = Some(buf);
        } else {
            cookies_bytes = Some(buf);
        }
    }
    if exceeded.load(Ordering::Relaxed) {
        return Err(too_large_err(&format!(
            "解压总字节超过 {MAX_DECOMPRESSED_BYTES}"
        )));
    }
    let manifest =
        parse_manifest(&manifest_bytes.ok_or_else(|| invalid_bundle_err("缺少 manifest.json"))?)?;
    let cookies = match cookies_bytes {
        Some(b) => Some(
            serde_json::from_slice::<Vec<whorl_extctl::CookieItem>>(&b)
                .map_err(|e| invalid_bundle_err(&format!("cookies.json 解析失败: {e}")))?,
        ),
        None => None,
    };
    Ok((manifest, cookies))
}

fn read_capped_entry<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    cap: u64,
    label: &str,
    exceeded: &AtomicBool,
) -> Result<Vec<u8>, AppError> {
    if entry.size() > cap {
        return Err(too_large_err(&format!("{label} 超过 {cap} 字节")));
    }
    let mut buf = Vec::new();
    entry
        .by_ref()
        .take(cap + 1)
        .read_to_end(&mut buf)
        .map_err(|e| {
            if exceeded.load(Ordering::Relaxed) {
                map_tar_err(exceeded, e)
            } else {
                bad_tar_err(&format!("读取 {label} 失败: {e}"))
            }
        })?;
    if buf.len() as u64 > cap {
        return Err(too_large_err(&format!("{label} 超过 {cap} 字节")));
    }
    Ok(buf)
}

fn create_dirs_safe(base: &Path, target: &Path) -> Result<(), AppError> {
    let mut cur = PathBuf::new();
    for comp in target.components() {
        cur.push(comp.as_os_str());
        if !cur.starts_with(base) {
            continue;
        }
        if let Ok(md) = fs::symlink_metadata(&cur) {
            if md.file_type().is_symlink() || !md.is_dir() {
                return Err(fs_err(&format!(
                    "目标路径含非目录或符号链接: {}",
                    cur.display()
                )));
            }
        } else {
            fs::create_dir(&cur)
                .map_err(|e| fs_err(&format!("建目录 {} 失败: {e}", cur.display())))?;
        }
    }
    Ok(())
}

/// 严格 tar 路径清洗：拒绝绝对路径、反斜杠、盘符冒号、NUL、空段、`.` 与 `..`（目录尾部 `/` 先剥离）。
fn clean_safe_tar_name(raw: &str) -> Option<String> {
    let raw = raw.strip_suffix('/').unwrap_or(raw);
    if raw.starts_with(['/', '\\']) || raw.contains(['\\', '\0', ':']) {
        return None;
    }
    let parts: Vec<&str> = raw.split('/').collect();
    if parts.len() < 2
        || parts
            .iter()
            .any(|s| s.is_empty() || *s == "." || *s == "..")
    {
        None
    } else {
        Some(parts.join("/"))
    }
}

/// 白名单匹配：精确匹配 `tt.paths`、位于其子树内，或（目录）为白名单祖先目录。
/// 显式拦截 `Local State`、`Default/Preferences`、`Default/Extensions`、`Default/Network/Cookies*`、
/// `Default/Cookies*`、`Default/Login Data*` 等敏感路径。
fn path_allowed_for_type(tt: &BundleType, rel: &str, is_dir: bool) -> bool {
    for bad in [
        "Local State",
        "Default/Preferences",
        "Default/Extensions",
        "Default/Network/Cookies",
        "Default/Cookies",
        "Default/Login Data",
    ] {
        if rel == bad || rel.starts_with(&format!("{bad}/")) || rel.starts_with(&format!("{bad}-"))
        {
            return false;
        }
    }
    tt.paths.iter().any(|p| {
        rel == *p
            || rel.starts_with(&format!("{p}/"))
            || (is_dir && p.starts_with(&format!("{rel}/")))
    })
}

fn parse_manifest(bytes: &[u8]) -> Result<BundleManifest, AppError> {
    let m: BundleManifest = serde_json::from_slice(bytes)
        .map_err(|e| invalid_bundle_err(&format!("manifest.json 解析失败: {e}")))?;
    if m.format != BUNDLE_FORMAT || m.version != BUNDLE_MANIFEST_VERSION {
        return Err(invalid_bundle_err(&format!(
            "不支持的 bundle format={} version={}",
            m.format, m.version
        )));
    }
    Ok(m)
}

struct LimitedRead<R> {
    inner: R,
    max: u64,
    read: u64,
    exceeded: Arc<AtomicBool>,
}

fn limited_gz<'a>(
    tar_gz: &'a [u8],
    exceeded: &Arc<AtomicBool>,
) -> LimitedRead<GzDecoder<&'a [u8]>> {
    LimitedRead {
        inner: GzDecoder::new(tar_gz),
        max: MAX_DECOMPRESSED_BYTES,
        read: 0,
        exceeded: Arc::clone(exceeded),
    }
}

impl<R: Read> Read for LimitedRead<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        let next = self.read.saturating_add(n as u64);
        if next > self.max {
            self.exceeded.store(true, Ordering::Relaxed);
            return Err(io::Error::other("decompressed stream limit exceeded"));
        }
        self.read = next;
        Ok(n)
    }
}

fn map_tar_err(exceeded: &AtomicBool, e: io::Error) -> AppError {
    if exceeded.load(Ordering::Relaxed) {
        too_large_err(&format!("解压总字节超过 {MAX_DECOMPRESSED_BYTES}"))
    } else {
        bad_tar_err(&format!("解析 tar/gzip 失败: {e}"))
    }
}

fn invalid_bundle_err(msg: &str) -> AppError {
    AppError::new(
        StatusCode::BAD_REQUEST,
        codes::INVALID_BUNDLE,
        msg.to_string(),
    )
}

fn bad_tar_err(msg: &str) -> AppError {
    AppError::new(StatusCode::BAD_REQUEST, codes::BAD_TAR, msg.to_string())
}

fn too_large_err(msg: &str) -> AppError {
    AppError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        codes::TOO_LARGE,
        msg.to_string(),
    )
}

fn too_many_err() -> AppError {
    AppError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        codes::TOO_MANY_ENTRIES,
        format!("tar 条目超过 {MAX_ENTRIES} 条"),
    )
}

fn fs_err(msg: &str) -> AppError {
    AppError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        codes::FS_ERROR,
        msg.to_string(),
    )
}
