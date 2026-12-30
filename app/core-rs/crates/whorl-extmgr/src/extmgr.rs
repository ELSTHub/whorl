//! 扩展包的落盘：解包、校验、crx 解析、商店下载（Go `internal/extmgr/extmgr.go` 的直译）。
//!
//! 为什么集中在一个模块：解包是"处理不受信任的字节"，安全约束（路径穿越 / zip bomb /
//! 扩展名白名单 / 符号链接 / manifest 校验）必须在一处，且能单测。

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use whorl_model::Extension;
use whorl_model::ext_source;

/// 解压后的总字节上限（zip bomb 防护）。100 MiB。
pub const MAX_UNPACKED_BYTES: usize = 100 << 20;
/// 上传/下载的包体上限。60 MiB。
pub const MAX_PACKAGE_BYTES: usize = 60 << 20;
/// 条目数上限（防"几百万个空文件"拖死 inode）。
pub const MAX_ENTRIES: usize = 5000;
/// 单条路径长度上限（字节）。
pub const MAX_PATH_LEN: usize = 512;
/// 扩展库目录名（相对 home）。
pub const DIR_NAME: &str = "extensions";
/// 包体不合法的统一错误文案前缀。
pub const ERR_BAD_PACKAGE: &str = "扩展包不合法";

/// Web Store CRX 直链模板（`%s` 为扩展 id；Go 常量里 `%%` 转义后的结果）。
pub const WEBSTORE_URL: &str = "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=150.0.0.0&acceptformat=crx2,crx3&x=id%3D%s%26uc";
/// 商店详情页（回给 UI 当"去商店看看"）。
pub const WEBSTORE_DETAIL_URL: &str = "https://chrome.google.com/webstore/detail/%s";
/// 商店下载请求的 UA（与 Go 的固定串一致）。
pub const WEBSTORE_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36";
/// 商店下载超时。
pub const WEBSTORE_TIMEOUT_SECS: u64 = 30;

/// 可解包的文件扩展名白名单（与 Go `allowedExt` 逐项一致）。
pub const ALLOWED_EXT: &[&str] = &[
    ".json",
    ".js",
    ".mjs",
    ".cjs",
    ".css",
    ".html",
    ".htm",
    ".txt",
    ".md",
    ".xml",
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".svg",
    ".webp",
    ".ico",
    ".bmp",
    ".avif",
    ".apng",
    ".woff",
    ".woff2",
    ".ttf",
    ".otf",
    ".eot",
    ".mp3",
    ".wav",
    ".ogg",
    ".mp4",
    ".webm",
    ".m4a",
    ".opus",
    ".map",
    ".wasm",
    ".csv",
    ".vue",
    ".ts",
    ".tsx",
    ".jsx",
    ".svelte",
    // 本地化文件
    ".properties",
    ".po",
    ".mo",
    // 第三方资源/动画/数据（实测在商店包里真实出现）
    ".riv",
    ".lottie",
    ".bin",
    ".dat",
    ".pem",
    ".crt",
    ".key",
    ".pub",
    ".sig",
    ".yaml",
    ".yml",
    ".toml",
    ".ini",
    ".cfg",
    ".gz",
    ".zip",
    ".br",
    ".zst",
    ".ttc",
    ".otc",
    ".woff3",
    // 图标字体常带
    ".svgz",
    ".pjpeg",
];

/// 明确危险的后缀（会被内核或 shell 执行/加载）（与 Go `blockedExt` 逐项一致）。
pub const BLOCKED_EXT: &[&str] = &[
    ".so", ".node", ".exe", ".dll", ".dylib", ".sh", ".bat", ".cmd", ".ps1", ".py", ".pyc", ".php",
    ".pl", ".rb", ".jar", ".class", ".msi", ".deb", ".rpm", ".dmg", ".app", ".scr", ".com", ".pif",
    ".vbs", ".elf", ".out", ".ko", ".o", ".a",
];

fn is_blocked(ext: &str) -> bool {
    BLOCKED_EXT.contains(&ext)
}
fn is_allowed(ext: &str) -> bool {
    ALLOWED_EXT.contains(&ext)
}

/// 扩展包错误（文案与 Go 的 `fmt.Errorf("%w: ...", ErrBadPackage)` 对齐）。
#[derive(Debug, thiserror::Error)]
pub enum ExtError {
    /// 包体不合法（不是 zip / crx 头坏 / 没有 manifest / 穿越 / 白名单 …）。
    #[error("{ERR_BAD_PACKAGE}: {0}")]
    BadPackage(String),
    /// 扩展库目录层错误（建目录/写文件/落盘失败）。
    #[error("扩展库: {0}")]
    Store(String),
    /// 删除扩展目录失败。
    #[error("删扩展目录失败: {0}")]
    Remove(String),
    /// 扩展 id 不合法（`Remove` 的文案不带 `扩展包不合法:` 前缀）。
    #[error("扩展 id 不合法: {0:?}")]
    InvalidId(String),
    /// 下载阶段错误。
    #[error("{0}")]
    Download(String),
}

/// `ErrBadPackage` 的标记类型（go 的 sentinel error，Rust 侧用匹配 `ExtError::BadPackage` 承担）。
#[derive(Debug, Clone, Copy, Default)]
pub struct ErrBadPackage;

fn bad(msg: impl Into<String>) -> ExtError {
    ExtError::BadPackage(msg.into())
}

/// 我们关心的 manifest.json 子集（与 Go `Manifest` 字段一一对应）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "manifest_version")]
    pub manifest_version: i64,
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
    /// 这个扩展会碰哪些站点（不参与校验，但 UI 要显示）。
    #[serde(default)]
    pub content_scripts: Vec<ContentScript>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub host_permissions: Vec<String>,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub default_locale: String,
    #[serde(default)]
    pub action: serde_json::Value,
    #[serde(default)]
    pub browser_action: serde_json::Value,
    #[serde(default)]
    pub background: serde_json::Value,
}

/// `content_scripts[].matches`。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentScript {
    #[serde(default)]
    pub matches: Vec<String>,
}

/// 解包时的附加信息（来源标记）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options {
    /// upload | crx | webstore
    #[serde(default)]
    pub source: String,
    #[serde(default, rename = "sourceUrl")]
    pub source_url: String,
    /// 指定解包目录名；空则由 name+version 哈希派生。
    #[serde(default, rename = "id")]
    pub id: String,
}

/// 一次成功解包的结果。
#[derive(Debug, Clone, PartialEq)]
pub struct Unpacked {
    pub extension: Extension,
    pub files: usize,
    pub declared: Manifest,
}

/// 扩展库根目录（不存在则创建，权限 0700）。
pub fn home(home_dir: &str) -> Result<PathBuf, ExtError> {
    if home_dir.is_empty() {
        return Err(ExtError::Store("home 为空".into()));
    }
    let dir = Path::new(home_dir).join(DIR_NAME);
    fs::create_dir_all(&dir).map_err(|e| ExtError::Store(format!("建目录失败: {e}")))?;
    Ok(dir)
}

/// 某个扩展 id 的解包目录。
#[must_use]
pub fn dir_for(home_dir: &str, id: &str) -> PathBuf {
    Path::new(home_dir).join(DIR_NAME).join(id)
}

// ---------------------------------------------------------------------------
// crx 解析
// ---------------------------------------------------------------------------

/// 把 crx2/crx3 剥成裸 zip。不是 crx（没有 `Cr24` magic）时原样返回 `(raw, 0)`。
///
/// CRX3：`"Cr24" | ver=3(u32 LE) | header_len(u32 LE) | header | zip`
/// CRX2：`"Cr24" | ver=2(u32 LE) | pk_len(u32 LE) | sig_len(u32 LE) | pubkey | sig | zip`
///
/// 不解析/不校验签名：只需按 header_len 跳过。
pub fn strip_crx(raw: &[u8]) -> Result<(Vec<u8>, i32), ExtError> {
    if raw.len() < 4 || &raw[0..4] != b"Cr24" {
        // 不是 crx：当裸 zip 处理（上传 zip 走这条路）。
        return Ok((raw.to_vec(), 0));
    }
    // 认了 magic 之后就必须是真 crx：截断的头不能"退化当 zip"。
    if raw.len() < 12 {
        return Err(bad(format!("crx 头被截断（只有 {} 字节）", raw.len())));
    }
    let le = |o: usize| -> u32 { u32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]) };
    let ver = le(4);
    match ver {
        3 => {
            let hlen = le(8);
            let avail = (raw.len() - 12) as u64;
            if u64::from(hlen) > avail {
                return Err(bad(format!(
                    "crx3 header_len={hlen} 超出包体 {}",
                    raw.len()
                )));
            }
            let off = 12 + hlen as usize;
            Ok((raw[off..].to_vec(), 3))
        }
        2 => {
            if raw.len() < 16 {
                return Err(bad("crx2 头被截断"));
            }
            let pk_len = le(8);
            let sig_len = le(12);
            let off = 16usize
                .saturating_add(pk_len as usize)
                .saturating_add(sig_len as usize);
            if off >= raw.len() {
                return Err(bad(format!(
                    "crx2 头长度越界（pk={pk_len} sig={sig_len} total={}）",
                    raw.len()
                )));
            }
            Ok((raw[off..].to_vec(), 2))
        }
        _ => Err(bad(format!("未知 crx 版本 {ver}"))),
    }
}

// ---------------------------------------------------------------------------
// 解包
// ---------------------------------------------------------------------------

/// 把包体解到 `<home>/extensions/<id>/` 并返回元数据。
///
/// 安全约束：路径穿越/绝对路径/反斜杠/NUL/盘符整包拒绝；symlink 拒绝；危险后缀黑名单优先、
/// 白名单兜底；解压后累计字节 > [`MAX_UNPACKED_BYTES`] 拒绝；条目数 > [`MAX_ENTRIES`] 拒绝；
/// manifest 必须有 name / version / manifest_version ∈ {2,3}。先解到 `.unpack-*` 再 rename。
pub fn unpack(home_dir: &str, raw: &[u8], opt: &Options) -> Result<Unpacked, ExtError> {
    if raw.is_empty() {
        return Err(bad("包体为空"));
    }
    if raw.len() > MAX_PACKAGE_BYTES {
        return Err(bad(format!(
            "包体 {} 字节超过上限 {MAX_PACKAGE_BYTES}",
            raw.len()
        )));
    }
    let (zip_bytes, crx_ver) = strip_crx(raw)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
        .map_err(|e| bad(format!("不是合法的 zip/crx（{e}）")))?;
    if archive.len() > MAX_ENTRIES {
        return Err(bad(format!(
            "条目数 {} 超过上限 {MAX_ENTRIES}",
            archive.len()
        )));
    }

    // ---- 第一遍：只校验，不落盘。任何一条不合格就整包拒绝。----
    let mut names: Vec<String> = Vec::with_capacity(archive.len());
    let mut manifest_idx: Option<usize> = None;
    let mut manifest_depth: usize = 1 << 30;
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let f = archive
            .by_index_raw(i)
            .map_err(|e| bad(format!("读取 zip 目录失败（{e}）")))?;
        let name = f
            .name()
            .map_err(|e| bad(format!("条目名不是合法 UTF-8（{e}）")))?
            .into_owned();
        let is_dir = f.is_dir();
        let is_symlink = f.is_symlink();
        let declared = f.size();
        names.push(name.clone());
        check_entry_name(&name)?;
        if is_symlink {
            return Err(bad(format!("条目 {name:?} 是符号链接，拒绝解包")));
        }
        if !is_dir {
            let ext = ext_of(&name);
            if is_blocked(&ext) {
                return Err(bad(format!(
                    "条目 {name:?} 的扩展名 {ext:?} 是可执行/原生库，拒绝解包"
                )));
            }
            if !ext.is_empty() && !is_allowed(&ext) {
                return Err(bad(format!("条目 {name:?} 的扩展名 {ext:?} 不在白名单内")));
            }
            total = total.saturating_add(declared);
            if total > MAX_UNPACKED_BYTES as u64 {
                return Err(bad(format!(
                    "解压后大小超过 {MAX_UNPACKED_BYTES} 字节（zip bomb 防护）"
                )));
            }
        }
        // manifest 允许在顶层，也允许包在子目录里；有多个时取最浅的那个。
        let base = name.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
        if base == "manifest.json" && !is_dir {
            let depth = name.matches('/').count();
            if depth < manifest_depth {
                manifest_depth = depth;
                manifest_idx = Some(i);
            }
        }
    }
    let Some(manifest_idx) = manifest_idx else {
        return Err(bad("包里没有 manifest.json（顶层或子目录内都找过）"));
    };

    // ---- 读 manifest ----
    let mf = read_manifest(&mut archive, manifest_idx)?;
    let mut display_name = mf.name.clone();
    let mut display_desc = mf.description.clone();
    if let Ok(loc) = load_locale(&mut archive, &names, &mf) {
        display_name = resolve_msg(&display_name, &loc);
        display_desc = resolve_msg(&display_desc, &loc);
    }
    if display_name.trim().is_empty() {
        return Err(bad("manifest.json 缺少 name"));
    }
    if mf.version.trim().is_empty() {
        return Err(bad("manifest.json 缺少 version"));
    }
    if mf.manifest_version != 2 && mf.manifest_version != 3 {
        return Err(bad(format!(
            "manifest_version={}（只支持 2 或 3）",
            mf.manifest_version
        )));
    }

    // 内容包在顶层子目录里（xxx/manifest.json）时把那层剥掉。
    let manifest_name_lower = names[manifest_idx].to_ascii_lowercase();
    let prefix = match manifest_name_lower.rfind('/') {
        Some(i) => manifest_name_lower[..=i].to_string(),
        None => String::new(),
    };

    // ---- 决定 id：由 name + version 派生（同扩展改无关文件重传仍覆盖原条目；升版本得新 id）。----
    let mut id = opt.id.clone();
    if id.is_empty() {
        let mut h = Sha256::new();
        h.update(display_name.as_bytes());
        h.update(b"\x00");
        h.update(mf.version.as_bytes());
        let sum = h.finalize();
        id = format!("ext_{}", hex(&sum[..6]));
    }
    if !valid_id(&id) {
        return Err(bad(format!(
            "扩展 id {id:?} 不合法（只允许字母数字下划线短横）"
        )));
    }

    let base = home(home_dir)?;
    let final_dir = base.join(&id);
    if let Ok(st) = fs::symlink_metadata(&final_dir) {
        if st.is_dir() {
            fs::remove_dir_all(&final_dir)
                .map_err(|e| ExtError::Store(format!("清理旧目录失败: {e}")))?;
        } else {
            fs::remove_file(&final_dir)
                .map_err(|e| ExtError::Store(format!("清理旧目录失败: {e}")))?;
        }
    }
    let tmp_dir = make_temp_dir(&base, &format!(".unpack-{id}-"))?;

    // ---- 第二遍：真正解包 ----
    let mut files: usize = 0;
    let mut remaining: u64 = MAX_UNPACKED_BYTES as u64;
    for (i, orig_name) in names.iter().enumerate() {
        let mut f = match archive.by_index(i) {
            Ok(f) => f,
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(bad(format!("打开条目失败: {e}")));
            }
        };
        let mut name = orig_name.clone();
        if !prefix.is_empty() {
            if !name.to_ascii_lowercase().starts_with(&prefix) {
                continue; // 子目录之外的杂项（如 __MACOSX/）丢掉
            }
            name = name[prefix.len()..].to_string();
        }
        if name.is_empty() {
            continue;
        }
        // "__MACOSX/<x>" 是 macOS 打包残留；.DS_Store 同理。
        if name.starts_with("__MACOSX/") || name.ends_with(".DS_Store") {
            continue;
        }
        if let Err(e) = check_entry_name(&name) {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
        // 双重保险：按纯词法归一后再验一次是否越出 tmp_dir（check_entry_name 已挡 ..，这里是兜底）。
        let rel = match safe_relative_path(&name) {
            Some(r) => r,
            None => {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(bad(format!("条目 {name:?} 解包后越界")));
            }
        };
        let dst = tmp_dir.join(&rel);
        if !path_within(&tmp_dir, &dst) {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(bad(format!("条目 {name:?} 解包后越界")));
        }
        if f.is_dir() {
            if let Err(e) = fs::create_dir_all(&dst) {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(ExtError::Store(format!("建目录 {name} 失败: {e}")));
            }
            continue;
        }
        if let Some(parent) = dst.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(ExtError::Store(format!("建目录失败: {e}")));
        }
        if let Err(e) = extract_one(&mut f, &dst, &name, &mut remaining) {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
        files += 1;
    }
    if files == 0 {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(bad("解包后没有任何文件"));
    }
    // icon 必须在 rename 之前读（rename 之后 tmp_dir 已不存在）。
    let icon = pick_icon(&tmp_dir, &mf.icons);
    if let Err(e) = fs::rename(&tmp_dir, &final_dir) {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(ExtError::Store(format!("落盘失败: {e}")));
    }
    let size = dir_size(&final_dir);
    let mut src = opt.source.clone();
    if src.is_empty() {
        src = ext_source::UPLOAD.to_string();
    }
    if crx_ver > 0 && src == ext_source::UPLOAD {
        src = ext_source::CRX.to_string();
    }
    let ext = Extension {
        id,
        name: display_name.trim().to_string(),
        version: mf.version.trim().to_string(),
        description: display_desc.trim().to_string(),
        manifest_version: mf.manifest_version,
        path: final_dir.to_string_lossy().into_owned(),
        source: src,
        source_url: opt.source_url.clone(),
        enabled: true,
        size_bytes: size,
        created_at: now_millis(),
        icon_url: icon,
        origin_path: String::new(),
        crx_id: if valid_web_store_id(&opt.id) {
            opt.id.to_ascii_lowercase()
        } else {
            crx_id_for_dir(&final_dir, manifest_key_of(&mf))
        },
    };
    Ok(Unpacked {
        extension: ext,
        files,
        declared: mf,
    })
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// 建临时目录（0700）：`<base>/.unpack-<id>-<随机>`。
fn make_temp_dir(base: &Path, prefix: &str) -> Result<PathBuf, ExtError> {
    for attempt in 0..32u32 {
        let mut rnd = [0u8; 8];
        if getrandom::fill(&mut rnd).is_err() {
            // 极端情况：用时间与尝试次数兜底（仅用于临时目录名的唯一性）
            let t = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            rnd = ((t as u64) ^ (u64::from(attempt) << 32)).to_le_bytes();
        }
        let dir = base.join(format!("{prefix}{}", hex(&rnd)));
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(ExtError::Store(format!("建临时目录失败: {e}"))),
        }
    }
    Err(ExtError::Store("建临时目录失败: 尝试次数耗尽".into()))
}

/// 取扩展名（含点，小写），口径同 Go `path.Ext`：最后一个 `/` 之后的最后一个 `.` 起。
fn ext_of(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) => base[i..].to_ascii_lowercase(),
        None => String::new(),
    }
}

/// 路径穿越防护的核心：空名/超长/反斜杠或 NUL/绝对路径/盘符/任何 `..` 成分一律整包拒绝。
pub fn check_entry_name(name: &str) -> Result<(), ExtError> {
    if name.is_empty() {
        return Err(bad("空条目名"));
    }
    if name.len() > MAX_PATH_LEN {
        return Err(bad(format!("条目名过长（{} 字节）", name.len())));
    }
    if name.contains('\\') || name.contains('\0') {
        return Err(bad(format!("条目名 {name:?} 含反斜杠或 NUL")));
    }
    if name.starts_with('/') {
        return Err(bad(format!("条目名 {name:?} 是绝对路径")));
    }
    if name.contains(':') || (name.len() > 1 && name.as_bytes()[1] == b':') {
        return Err(bad(format!("条目名 {name:?} 含盘符")));
    }
    for part in name.split('/') {
        if part == ".." {
            return Err(bad(format!("条目名 {name:?} 含路径穿越（..）")));
        }
    }
    Ok(())
}

/// 扩展 id：非空、≤64 字节，只允许字母数字下划线短横。
#[must_use]
pub fn valid_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 64 {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 把 zip 条目名（已通过 `check_entry_name`）转成纯词法相对路径；含 `..` / 根 / 前缀成分返回 None。
fn safe_relative_path(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

/// dst 词法上是 `root` 的后代（`root` 自身不算）。
fn path_within(root: &Path, dst: &Path) -> bool {
    let Ok(rel) = dst.strip_prefix(root) else {
        return false;
    };
    let mut has_normal = false;
    for c in rel.components() {
        match c {
            Component::Normal(_) => has_normal = true,
            _ => return false,
        }
    }
    has_normal
}

/// 解一条文件，边解边数（不信 zip 里声明的 size，脚本可以填假值），累计消耗剩余配额。
fn extract_one(
    f: &mut zip::read::ZipFile<'_, std::io::Cursor<Vec<u8>>>,
    dst: &Path,
    name: &str,
    remaining: &mut u64,
) -> Result<(), ExtError> {
    let mut out = fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(dst)
        .map_err(|e| ExtError::Store(format!("建文件 {} 失败: {e}", dst.display())))?;
    // 多读 1 字节：读满上限还读得动就说明实际累计解压大小超过配额。
    let limit = *remaining;
    let mut limited = f.take(limit.saturating_add(1));
    let mut buf = vec![0u8; 64 * 1024];
    let mut n: u64 = 0;
    loop {
        let k = match limited.read(&mut buf) {
            Ok(k) => k,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(dst);
                return Err(bad(format!("解 {name:?} 时出错: {e}")));
            }
        };
        if k == 0 {
            break;
        }
        n = n.saturating_add(k as u64);
        if n > limit {
            drop(out);
            let _ = fs::remove_file(dst);
            return Err(bad(format!(
                "条目 {name:?} 解压后累计超过 {MAX_UNPACKED_BYTES} 字节"
            )));
        }
        if let Err(e) = out.write_all(&buf[..k]) {
            drop(out);
            let _ = fs::remove_file(dst);
            return Err(ExtError::Store(format!("写入 {} 失败: {e}", dst.display())));
        }
    }
    if let Err(e) = out.flush() {
        drop(out);
        let _ = fs::remove_file(dst);
        return Err(ExtError::Store(format!("关闭 {} 失败: {e}", dst.display())));
    }
    drop(out);
    *remaining -= n;
    Ok(())
}

fn read_manifest(
    archive: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
    idx: usize,
) -> Result<Manifest, ExtError> {
    let f = archive
        .by_index(idx)
        .map_err(|e| bad(format!("打开 manifest.json 失败: {e}")))?;
    let mut b = Vec::new();
    f.take(4 << 20)
        .read_to_end(&mut b)
        .map_err(|e| bad(format!("读 manifest.json 失败: {e}")))?;
    match serde_json::from_slice::<Manifest>(&b) {
        Ok(m) => Ok(m),
        Err(first_err) => {
            // Chrome 自己会去掉整行注释；标准解析失败时退化一次：去注释再试。
            let b2 = strip_json_comments(&b);
            if b2.len() != b.len()
                && let Ok(m) = serde_json::from_slice::<Manifest>(&b2)
            {
                return Ok(m);
            }
            Err(bad(format!("manifest.json 不是合法 JSON: {first_err}")))
        }
    }
}

/// 去掉 `//` 与 `/* */` 注释（字符串内的不动）。
#[must_use]
pub fn strip_json_comments(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut in_str = false;
    let mut esc = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < b.len() {
            if b[i + 1] == b'/' {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                if i < b.len() {
                    out.push(b'\n');
                    i += 1;
                }
                continue;
            }
            if b[i + 1] == b'*' {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                // Go 版此处 `i++` 落在 `*` 上，下一轮循环再 `i++` 跳过 `/`；若到末尾则 i 停在 len-1
                i = (i + 1).min(b.len());
                if i < b.len() && b[i] == b'/' {
                    i += 1;
                }
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 从 manifest.icons 里挑最大的那张，转成 data URI（≤64 KiB）。找不到返回空串。
#[must_use]
pub fn pick_icon(dir: &Path, icons: &BTreeMap<String, String>) -> String {
    if icons.is_empty() {
        return String::new();
    }
    let mut sizes: Vec<i64> = Vec::new();
    for k in icons.keys() {
        let mut n: i64 = 0;
        let mut ok = true;
        for r in k.chars() {
            if !r.is_ascii_digit() {
                ok = false;
                break;
            }
            n = n * 10 + i64::from(r as u8 - b'0');
        }
        if ok && n > 0 {
            sizes.push(n);
        }
    }
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    for n in sizes {
        let Some(rel) = icons.get(&n.to_string()) else {
            continue;
        };
        // 拒绝反斜杠 / 盘符或冒号 / NUL / 绝对路径 / `..`：防 Windows 下 `C:\...`、`\Windows\...`
        // 与 UNC `\\host\share`（NTLM 凭据外发）绕过目录约束，其余口径与 zip 条目名校验一致。
        if check_entry_name(rel).is_err() {
            continue;
        }
        let Some(relp) = safe_relative_path(rel) else {
            continue;
        };
        let p = dir.join(&relp);
        if !path_within(dir, &p) {
            continue;
        }
        // `symlink_metadata` 不跟随链接，避免图标符号链接指向目录外文件。
        let Ok(st) = fs::symlink_metadata(&p) else {
            continue;
        };
        if !st.is_file() || st.len() > 64 << 10 || st.len() == 0 {
            continue;
        }
        let Ok(bytes) = fs::read(&p) else { continue };
        let mime = mime_by_ext(&ext_of(&p.to_string_lossy()));
        return format!("data:{mime};base64,{}", B64.encode(bytes));
    }
    String::new()
}

/// Go `mime.TypeByExtension` 的常用子集（扩展库图标/资源里会出现的类型）；未知回退 `image/png`。
#[must_use]
pub fn mime_by_ext(ext: &str) -> &'static str {
    match ext {
        ".png" => "image/png",
        ".jpg" | ".jpeg" | ".pjpeg" => "image/jpeg",
        ".gif" => "image/gif",
        ".svg" | ".svgz" => "image/svg+xml",
        ".webp" => "image/webp",
        ".ico" => "image/x-icon",
        ".bmp" => "image/bmp",
        ".avif" => "image/avif",
        ".apng" => "image/apng",
        _ => "image/png",
    }
}

/// 目录内所有普通文件大小之和（errors ignored，对应 Go `dirSize` 的 `err != nil → return nil`）。
#[must_use]
pub fn dir_size(dir: &Path) -> i64 {
    let mut total: i64 = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_dir() {
                stack.push(ent.path());
            } else if ft.is_file()
                && let Ok(md) = ent.metadata()
            {
                total = total.saturating_add(md.len() as i64);
            }
        }
    }
    total
}

// ---------------------------------------------------------------------------
// Web Store 下载
// ---------------------------------------------------------------------------

/// 校验商店扩展 id：32 位 a-p 字母（大小写不敏感）。
#[must_use]
pub fn valid_web_store_id(id: &str) -> bool {
    if id.len() != 32 {
        return false;
    }
    id.bytes()
        .all(|b| (b'a'..=b'p').contains(&b.to_ascii_lowercase()))
}

/// 一次商店下载的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadResult {
    #[serde(default)]
    pub bytes: Vec<u8>,
    #[serde(default, rename = "httpStatus")]
    pub http_status: u16,
    /// 最终地址（跟随重定向后）。
    #[serde(default, rename = "url")]
    pub url: String,
    #[serde(default)]
    pub note: String,
}

/// 非 200 状态码 → 给用户看的说明（文案与 Go `webStoreStatusNote` 逐字一致）。
#[must_use]
pub fn webstore_status_note(code: u16) -> String {
    match code {
        204 => "商店没有返回包体（HTTP 204）：该扩展可能已下架、限定区域，或需要登录商店账号；可以直接上传本地 crx/zip".to_string(),
        404 => "扩展 id 在商店不存在（HTTP 404）".to_string(),
        403 => "商店拒绝访问（HTTP 403）".to_string(),
        429 => "商店限流（HTTP 429），稍后再试".to_string(),
        c => format!("商店返回 HTTP {c}"),
    }
}

fn webstore_client() -> Result<reqwest::Client, ExtError> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(WEBSTORE_TIMEOUT_SECS))
        .build()
        .map_err(|e| ExtError::Download(format!("下载 crx 失败: {e}")))
}

/// 从商店拉 crx（async；调用方在 tokio 上 poll）。
///
/// 行为：跟随重定向（302 → googleusercontent）；204/404 不当网络错误，把状态码带回去；
/// 包体上限 [`MAX_PACKAGE_BYTES`]；固定 30s 超时。
pub async fn download_web_store(id: &str) -> Result<DownloadResult, ExtError> {
    if !valid_web_store_id(id) {
        return Err(ExtError::Download(format!(
            "扩展 id 不合法（应为 32 位 a-p 字母）: {id:?}"
        )));
    }
    let client = webstore_client()?;
    let url = webstore_url(id);
    download_url(&client, &url, MAX_PACKAGE_BYTES).await
}

/// 模板展开：`WEBSTORE_URL` 里唯一的 `%s` 换成 id（id 已校验为 [a-p]{32}，无需转义）。
#[must_use]
pub fn webstore_url(id: &str) -> String {
    WEBSTORE_URL.replace("%s", id)
}

/// 详情页 URL。
#[must_use]
pub fn webstore_detail_url(id: &str) -> String {
    WEBSTORE_DETAIL_URL.replace("%s", id)
}

/// 下载实现本体（可对任意 URL 调用，便于本地 mock 测试各状态码分支）。
pub async fn download_url(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
) -> Result<DownloadResult, ExtError> {
    let req = client
        .get(url)
        .header("User-Agent", WEBSTORE_USER_AGENT)
        .header("Accept", "*/*")
        .build()
        .map_err(|e| ExtError::Download(format!("下载 crx 失败: {e}")))?;
    let mut resp = client
        .execute(req)
        .await
        .map_err(|e| ExtError::Download(format!("下载 crx 失败: {e}")))?;
    let status = resp.status().as_u16();
    let mut res = DownloadResult {
        http_status: status,
        url: resp.url().to_string(),
        bytes: Vec::new(),
        note: String::new(),
    };
    if status != 200 {
        // 204：商店没有这个包（下架 / 区域限制 / 需要登录）；404：id 不存在。
        res.note = webstore_status_note(status);
        return Ok(res);
    }
    let mut body: Vec<u8> = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                body.extend_from_slice(&chunk);
                if body.len() > max_bytes {
                    return Err(ExtError::Download(format!("crx 超过上限 {max_bytes} 字节")));
                }
            }
            Ok(None) => break,
            Err(e) => return Err(ExtError::Download(format!("读 crx 响应失败: {e}"))),
        }
    }
    if body.is_empty() {
        res.note = "服务端返回 200 但包体为空".to_string();
        return Ok(res);
    }
    res.bytes = body;
    Ok(res)
}

// ---------------------------------------------------------------------------
// Remove
// ---------------------------------------------------------------------------

/// 删除某个扩展的解包目录（不存在不报错）。
pub fn remove(home_dir: &str, id: &str) -> Result<(), ExtError> {
    if !valid_id(id) {
        return Err(ExtError::InvalidId(id.to_string()));
    }
    let dir = dir_for(home_dir, id);
    if dir == Path::new(home_dir).join(DIR_NAME) || dir == Path::new(home_dir) {
        return Err(ExtError::Remove("拒绝删除扩展库根目录".into()));
    }
    // Go 的 os.RemoveAll 对不存在的路径返回 nil（幂等）；Rust 的 remove_dir_all 会报 NotFound，这里对齐。
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(ExtError::Remove(e.to_string())),
    }
}

// ---------------------------------------------------------------------------
// i18n（__MSG_xxx__ 解析）
// ---------------------------------------------------------------------------

/// 一条本地化消息（只用 message 字段）。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LocaleMsg {
    #[serde(default)]
    pub message: String,
}

type Locale = std::collections::HashMap<String, LocaleMsg>;

fn open_limited(
    archive: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
    idx: usize,
    limit: u64,
) -> Option<Vec<u8>> {
    let f = archive.by_index(idx).ok()?;
    let mut b = Vec::new();
    f.take(limit).read_to_end(&mut b).ok()?;
    Some(b)
}

/// 读 `<default_locale>/messages.json`。查找顺序：default_locale → en → en_us；全缺失返回 Err（调用方保留原样）。
fn load_locale(
    archive: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
    names: &[String],
    mf: &Manifest,
) -> Result<Locale, String> {
    let mut cands: Vec<String> = Vec::new();
    if !mf.default_locale.is_empty() {
        cands.push(mf.default_locale.to_ascii_lowercase());
    }
    cands.push("en".into());
    cands.push("en_us".into());
    // zip 里目录名大小写不定（_locales/EN/messages.json 也见过），统一小写比对。
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (i, n) in names.iter().enumerate() {
        let low = n.to_ascii_lowercase();
        if low.starts_with("_locales/") && low.ends_with("/messages.json") {
            index.insert(low, i);
        }
    }
    if index.is_empty() {
        return Err("没有 _locales".into());
    }
    for c in cands {
        let Some(&idx) = index.get(&format!("_locales/{c}/messages.json")) else {
            continue;
        };
        let Some(b) = open_limited(archive, idx, 1 << 20) else {
            continue;
        };
        if let Ok(m) = serde_json::from_slice::<Locale>(&b) {
            return Ok(m);
        }
    }
    Err("messages.json 都读不了".into())
}

fn msg_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"__MSG_([A-Za-z0-9_@]+)__").ok())
        .as_ref()
}

/// 把 `"__MSG_extName__"` 换成 locale 里的 message。未命中的占位原样保留。
#[must_use]
pub fn resolve_msg(s: &str, loc: &Locale) -> String {
    if !s.contains("__MSG_") {
        return s.to_string();
    }
    let Some(re) = msg_re() else {
        return s.to_string();
    };
    re.replace_all(s, |caps: &regex::Captures<'_>| {
        let tok = caps.get(0).map_or("", |m| m.as_str());
        let key = caps.get(1).map_or("", |m| m.as_str());
        if let Some(m) = loc.get(key)
            && !m.message.trim().is_empty()
        {
            return m.message.clone();
        }
        // key 大小写不一致时再试一次（Chrome 大小写敏感，但打包工具有时改大小写）。
        for (k, v) in loc {
            if k.eq_ignore_ascii_case(key) && !v.message.trim().is_empty() {
                return v.message.clone();
            }
        }
        tok.to_string()
    })
    .into_owned()
}

fn manifest_key_of(mf: &Manifest) -> Option<&str> {
    let k = mf.key.trim();
    if k.is_empty() { None } else { Some(k) }
}

fn hex_to_crx(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(32);
    for b in bytes.iter().take(16) {
        for nib in [b >> 4, b & 0x0f] {
            out.push(char::from(b'a' + nib));
        }
    }
    out
}

/// Chromium `GenerateIdForPath`：对规范路径（Windows 盘符大写 + 反斜杠）的 UTF-16LE 字节做 SHA-256，
/// 前 16 字节每个 nibble 映射到 a-p。命令行 `--load-extension` 无 manifest key 时用此 id。
#[must_use]
pub fn id_for_path(dir: &Path) -> String {
    let abs = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut s = abs.to_string_lossy().replace('/', "\\");
    #[cfg(windows)]
    {
        s = s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s);
        let bytes = s.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_lowercase() {
            s.replace_range(0..1, &(bytes[0] as char).to_ascii_uppercase().to_string());
        }
    }
    let wide: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let sum = Sha256::digest(&wide);
    hex_to_crx(&sum)
}

/// Chromium 扩展 id：manifest 带 key 时用公钥 SHA-256，否则用路径哈希。
#[must_use]
pub fn crx_id_for_dir(dir: &Path, manifest_key: Option<&str>) -> String {
    if let Some(k) = manifest_key {
        let clean: String = k.chars().filter(|c| !c.is_whitespace()).collect();
        if let Ok(der) = B64.decode(clean.as_bytes())
            && !der.is_empty()
        {
            return hex_to_crx(&Sha256::digest(der));
        }
    }
    id_for_path(dir)
}

fn copy_local_dir(src: &Path, dst: &Path) -> Result<(usize, i64), ExtError> {
    fn walk(
        base: &Path,
        cur: &Path,
        dst: &Path,
        files: &mut usize,
        bytes: &mut u64,
    ) -> Result<(), ExtError> {
        for ent in
            fs::read_dir(cur).map_err(|e| bad(format!("读目录失败 {}: {e}", cur.display())))?
        {
            let ent = ent.map_err(|e| bad(format!("读目录项失败: {e}")))?;
            let name = ent.file_name().to_string_lossy().into_owned();
            if name == ".git" || name == ".DS_Store" {
                continue;
            }
            let ft = ent
                .file_type()
                .map_err(|e| bad(format!("读文件类型失败: {e}")))?;
            if ft.is_symlink() {
                continue;
            }
            let src_p = ent.path();
            let rel = src_p
                .strip_prefix(base)
                .map_err(|_| bad("目录遍历越界"))?
                .to_string_lossy()
                .replace('\\', "/");
            let dst_p = dst.join(&rel);
            if ft.is_dir() {
                fs::create_dir_all(&dst_p)
                    .map_err(|e| ExtError::Store(format!("建目录 {rel} 失败: {e}")))?;
                walk(base, &src_p, dst, files, bytes)?;
            } else if ft.is_file() {
                let ext = ext_of(&rel);
                if is_blocked(&ext) {
                    return Err(bad(format!(
                        "条目 {rel:?} 的扩展名 {ext:?} 是可执行/原生库，拒绝导入"
                    )));
                }
                let len = ent.metadata().map(|m| m.len()).unwrap_or(0);
                *bytes = bytes.saturating_add(len);
                if *bytes > MAX_UNPACKED_BYTES as u64 || *files >= MAX_ENTRIES {
                    return Err(bad(format!(
                        "目录文件数或大小超过上限（{} 文件 / {} 字节）",
                        MAX_ENTRIES, MAX_UNPACKED_BYTES
                    )));
                }
                if let Some(parent) = dst_p.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| ExtError::Store(format!("建目录失败: {e}")))?;
                }
                fs::copy(&src_p, &dst_p)
                    .map_err(|e| ExtError::Store(format!("复制 {rel} 失败: {e}")))?;
                *files += 1;
            }
        }
        Ok(())
    }
    let mut files = 0usize;
    let mut bytes = 0u64;
    fs::create_dir_all(dst).map_err(|e| ExtError::Store(format!("建目录失败: {e}")))?;
    walk(src, src, dst, &mut files, &mut bytes)?;
    if files == 0 {
        return Err(bad("目录为空"));
    }
    Ok((files, bytes as i64))
}

fn load_local_locale(dir: &Path, mf: &Manifest) -> Option<Locale> {
    let mut cands = Vec::new();
    if !mf.default_locale.is_empty() {
        cands.push(mf.default_locale.to_ascii_lowercase());
    }
    cands.push("en".into());
    cands.push("en_us".into());
    for c in cands {
        let p = dir.join("_locales").join(&c).join("messages.json");
        let Ok(b) = fs::read(&p) else { continue };
        if let Ok(m) = serde_json::from_slice::<Locale>(&b) {
            return Some(m);
        }
    }
    None
}

#[derive(Debug)]
pub struct LocalImport {
    pub extension: Extension,
    pub files: usize,
}

/// 把本地未打包扩展目录复制进 `<home>/extensions/<crxId>/` 并生成元数据。
/// 目录名直接用 Chromium 扩展 id（32 位 a-p），所有窗口加载同一份目录。
pub fn import_local_dir(home_dir: &str, raw_path: &str) -> Result<LocalImport, ExtError> {
    let trimmed = raw_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err(bad("目录路径为空"));
    }
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return Err(bad("不支持 UNC 网络路径"));
    }
    let src_canon =
        fs::canonicalize(trimmed).map_err(|e| bad(format!("目录不存在或不可读: {e}")))?;
    let src_display = src_canon
        .to_string_lossy()
        .strip_prefix(r"\\?\")
        .map(str::to_string)
        .unwrap_or_else(|| src_canon.to_string_lossy().into_owned());
    let src = PathBuf::from(&src_display);
    if !src.is_dir() {
        return Err(bad("路径不是目录"));
    }
    let mf_path = src.join("manifest.json");
    let raw_mf =
        fs::read(&mf_path).map_err(|e| bad(format!("目录下缺少可读的 manifest.json: {e}")))?;
    let mf: Manifest = serde_json::from_slice(&raw_mf)
        .or_else(|_| serde_json::from_slice(&strip_json_comments(&raw_mf)))
        .map_err(|e| bad(format!("manifest.json 不是合法 JSON: {e}")))?;
    if mf.manifest_version != 2 && mf.manifest_version != 3 {
        return Err(bad(format!(
            "manifest_version={}（只支持 2 或 3）",
            mf.manifest_version
        )));
    }
    if mf.version.trim().is_empty() {
        return Err(bad("manifest.json 缺少 version"));
    }
    let mut display_name = mf.name.clone();
    let mut display_desc = mf.description.clone();
    if let Some(loc) = load_local_locale(&src, &mf) {
        display_name = resolve_msg(&display_name, &loc);
        display_desc = resolve_msg(&display_desc, &loc);
    }
    if display_name.trim().is_empty() {
        return Err(bad("manifest.json 缺少 name"));
    }
    let crx_id = crx_id_for_dir(&src, manifest_key_of(&mf));
    let base = home(home_dir)?;
    let final_dir = base.join(&crx_id);
    if let Ok(st) = fs::symlink_metadata(&final_dir)
        && (st.is_symlink() || !st.is_dir())
    {
        return Err(bad("目标扩展目录已被占用"));
    }
    let tmp_dir = make_temp_dir(&base, ".local-import-")?;
    let (files, _declared_bytes) = match copy_local_dir(&src, &tmp_dir) {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    };
    let icon = pick_icon(&tmp_dir, &mf.icons);
    if let Ok(st) = fs::symlink_metadata(&final_dir)
        && st.is_dir()
        && fs::remove_dir_all(&final_dir).is_err()
    {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(ExtError::Store("清理旧目录失败".into()));
    }
    fs::rename(&tmp_dir, &final_dir).map_err(|e| {
        let _ = fs::remove_dir_all(&tmp_dir);
        ExtError::Store(format!("落盘失败: {e}"))
    })?;
    let ext = Extension {
        id: crx_id.clone(),
        name: display_name.trim().to_string(),
        version: mf.version.trim().to_string(),
        description: display_desc.trim().to_string(),
        manifest_version: mf.manifest_version,
        path: final_dir.to_string_lossy().into_owned(),
        source: ext_source::LOCAL.to_string(),
        source_url: String::new(),
        enabled: true,
        size_bytes: dir_size(&final_dir),
        created_at: now_millis(),
        icon_url: icon,
        origin_path: src_display,
        crx_id,
    };
    Ok(LocalImport {
        extension: ext,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    const TEST_MANIFEST: &str = r#"{"manifest_version":3,"name":"Budget Test","version":"1.0.0"}"#;

    /// Patch the uncompressed size of a named entry in both the Local File Header and
    /// Central Directory Header (including ZIP64 extended information extra field if present).
    fn patch_entry_uncompressed_size(zip_bytes: &mut [u8], target_name: &str, new_size: u64) {
        let name_bytes = target_name.as_bytes();
        let mut patched_cd = false;

        // Patch Central Directory Header(s) (signature 0x02014b50).
        let mut i = 0;
        while i + 46 <= zip_bytes.len() {
            if &zip_bytes[i..i + 4] == b"PK\x01\x02" {
                let fname_len = u16::from_le_bytes([zip_bytes[i + 28], zip_bytes[i + 29]]) as usize;
                let extra_len = u16::from_le_bytes([zip_bytes[i + 30], zip_bytes[i + 31]]) as usize;
                let name_start = i + 46;
                let extra_start = name_start + fname_len;
                if extra_start + extra_len <= zip_bytes.len()
                    && &zip_bytes[name_start..extra_start] == name_bytes
                {
                    if new_size >= u64::from(u32::MAX) {
                        zip_bytes[i + 24..i + 28].copy_from_slice(&u32::MAX.to_le_bytes());
                        // Patch ZIP64 extra field (header id 0x0001): first 8 bytes of payload
                        // are uncompressed_size when CDH uncompressed_size == 0xFFFF_FFFF.
                        let mut ex = extra_start;
                        let ex_end = extra_start + extra_len;
                        while ex + 4 <= ex_end {
                            let tag = u16::from_le_bytes([zip_bytes[ex], zip_bytes[ex + 1]]);
                            let sz =
                                u16::from_le_bytes([zip_bytes[ex + 2], zip_bytes[ex + 3]]) as usize;
                            if tag == 0x0001 && sz >= 8 && ex + 4 + sz <= ex_end {
                                zip_bytes[ex + 4..ex + 12].copy_from_slice(&new_size.to_le_bytes());
                                patched_cd = true;
                                break;
                            }
                            ex += 4 + sz;
                        }
                    } else {
                        zip_bytes[i + 24..i + 28].copy_from_slice(&(new_size as u32).to_le_bytes());
                        patched_cd = true;
                    }
                }
            }
            i += 1;
        }
        assert!(
            patched_cd,
            "failed to locate central directory entry for {target_name:?}"
        );

        // Patch Local File Header(s) (signature 0x04034b50) when not using ZIP64.
        if new_size < u64::from(u32::MAX) {
            let mut j = 0;
            while j + 30 <= zip_bytes.len() {
                if &zip_bytes[j..j + 4] == b"PK\x03\x04" {
                    let fname_len =
                        u16::from_le_bytes([zip_bytes[j + 26], zip_bytes[j + 27]]) as usize;
                    let name_start = j + 30;
                    if name_start + fname_len <= zip_bytes.len()
                        && &zip_bytes[name_start..name_start + fname_len] == name_bytes
                    {
                        zip_bytes[j + 22..j + 26].copy_from_slice(&(new_size as u32).to_le_bytes());
                    }
                }
                j += 1;
            }
        }
    }

    #[test]
    fn unpack_rejects_zip64_declared_size_overflow() {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let normal = SimpleFileOptions::default();
        let zip64 = SimpleFileOptions::default().large_file(true);

        zw.start_file("manifest.json", normal)
            .expect("start manifest");
        zw.write_all(TEST_MANIFEST.as_bytes())
            .expect("write manifest");
        zw.start_file("overflow.js", zip64).expect("start overflow");
        zw.write_all(b"console.log(1);").expect("write overflow");
        let mut raw = zw.finish().expect("finish zip").into_inner();

        // Choose a declared size that would wrap `total` below MAX_UNPACKED_BYTES under
        // unchecked u64 addition in release builds (and panic in debug builds).
        let wrap_size = u64::MAX - (TEST_MANIFEST.len() as u64) + 10;
        patch_entry_uncompressed_size(&mut raw, "overflow.js", wrap_size);

        let home = tempfile::tempdir().expect("tempdir");
        let home_s = home.path().to_string_lossy().into_owned();
        let err = unpack(&home_s, &raw, &Options::default())
            .expect_err("ZIP64 declared size overflow must be rejected");
        assert!(
            matches!(err, ExtError::BadPackage(_)),
            "unexpected err: {err:?}"
        );
        assert!(
            err.to_string().contains("zip bomb 防护"),
            "unexpected err message: {err}"
        );
        let ext_dir = home.path().join(DIR_NAME);
        assert!(
            !ext_dir.exists() || fs::read_dir(&ext_dir).expect("read_dir").count() == 0,
            "rejected archive must not leave files in extensions dir"
        );
    }

    #[test]
    fn unpack_rejects_cumulative_multi_entry_budget_exceeded() {
        // Two 51 MiB entries: each individually < MAX_UNPACKED_BYTES (100 MiB),
        // cumulatively 102 MiB > MAX_UNPACKED_BYTES.
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = SimpleFileOptions::default().compression_level(Some(1));

        zw.start_file("manifest.json", opts)
            .expect("start manifest");
        zw.write_all(TEST_MANIFEST.as_bytes())
            .expect("write manifest");

        let chunk = vec![0u8; 1 << 20];
        for name in ["part1.js", "part2.js"] {
            zw.start_file(name, opts).expect("start part");
            for _ in 0..51 {
                zw.write_all(&chunk).expect("write part");
            }
        }
        let raw_honest = zw.finish().expect("finish zip").into_inner();
        assert!(
            raw_honest.len() <= MAX_PACKAGE_BYTES,
            "test zip {} bytes exceeds MAX_PACKAGE_BYTES",
            raw_honest.len()
        );

        // 1) Honest headers: rejected in Pass 1 before any extraction.
        let home1 = tempfile::tempdir().expect("tempdir");
        let home1_s = home1.path().to_string_lossy().into_owned();
        let err = unpack(&home1_s, &raw_honest, &Options::default())
            .expect_err("honest cumulative multi-entry overflow must be rejected");
        assert!(
            matches!(err, ExtError::BadPackage(_)),
            "unexpected err: {err:?}"
        );
        assert!(
            err.to_string().contains("zip bomb 防护"),
            "unexpected err message: {err}"
        );
        let ext_dir1 = home1.path().join(DIR_NAME);
        assert!(
            !ext_dir1.exists() || fs::read_dir(&ext_dir1).expect("read_dir").count() == 0,
            "rejected archive must not leave files in extensions dir"
        );

        // 2) Spoofed small declared sizes: bypasses Pass 1, rejected in Pass 2 with tmp_dir cleaned up.
        let mut raw_spoofed = raw_honest;
        patch_entry_uncompressed_size(&mut raw_spoofed, "part1.js", 1);
        patch_entry_uncompressed_size(&mut raw_spoofed, "part2.js", 1);

        let home2 = tempfile::tempdir().expect("tempdir");
        let home2_s = home2.path().to_string_lossy().into_owned();
        let err = unpack(&home2_s, &raw_spoofed, &Options::default())
            .expect_err("spoofed multi-entry archive must be rejected in Pass 2");
        assert!(
            matches!(err, ExtError::BadPackage(_)),
            "unexpected err: {err:?}"
        );
        let ext_dir2 = home2.path().join(DIR_NAME);
        assert_eq!(
            fs::read_dir(&ext_dir2).expect("read_dir").count(),
            0,
            "tmp_dir must be cleaned up on Pass 2 failure"
        );
    }

    #[test]
    fn extract_one_enforces_cumulative_budget_and_zero_remaining_edge_case() {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = SimpleFileOptions::default();
        zw.start_file("a.js", opts).expect("start a");
        zw.write_all(b"123456").expect("write a");
        zw.start_file("b.js", opts).expect("start b");
        zw.write_all(b"abcdef").expect("write b");
        zw.start_file("c.js", opts).expect("start c");
        zw.write_all(b"wxyz").expect("write c");
        zw.start_file("empty.js", opts).expect("start empty");
        zw.start_file("one.js", opts).expect("start one");
        zw.write_all(b"x").expect("write one");
        let raw = zw.finish().expect("finish zip").into_inner();

        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(raw)).expect("open zip");
        let dir = tempfile::tempdir().expect("tempdir");
        let mut remaining: u64 = 10;

        // 1) First 6-byte entry fits within 10-byte budget -> remaining becomes 4.
        let a_dst = dir.path().join("a.js");
        {
            let mut f = archive.by_index(0).expect("by_index 0");
            extract_one(&mut f, &a_dst, "a.js", &mut remaining).expect("a.js should succeed");
        }
        assert_eq!(remaining, 4);
        assert_eq!(fs::read(&a_dst).expect("read a"), b"123456");

        // 2) Second 6-byte entry fits individually (6 <= 10) but exceeds cumulative budget (12 > 10).
        let b_dst = dir.path().join("b.js");
        {
            let mut f = archive.by_index(1).expect("by_index 1");
            let err = extract_one(&mut f, &b_dst, "b.js", &mut remaining)
                .expect_err("b.js must fail cumulative budget");
            assert!(matches!(err, ExtError::BadPackage(_)));
            assert!(
                err.to_string().contains("累计超过"),
                "unexpected err message: {err}"
            );
        }
        assert_eq!(remaining, 4);
        assert!(
            !b_dst.exists(),
            "dst must be removed on cumulative budget failure"
        );

        // 3) 4-byte entry consumes the exact remaining budget -> remaining becomes 0.
        let c_dst = dir.path().join("c.js");
        {
            let mut f = archive.by_index(2).expect("by_index 2");
            extract_one(&mut f, &c_dst, "c.js", &mut remaining).expect("c.js should succeed");
        }
        assert_eq!(remaining, 0);
        assert_eq!(fs::read(&c_dst).expect("read c"), b"wxyz");

        // 4) 0-byte entry must succeed when remaining == 0.
        let empty_dst = dir.path().join("empty.js");
        {
            let mut f = archive.by_index(3).expect("by_index 3");
            extract_one(&mut f, &empty_dst, "empty.js", &mut remaining)
                .expect("empty file should succeed with remaining == 0");
        }
        assert_eq!(remaining, 0);
        assert!(empty_dst.exists());

        // 5) 1-byte entry must fail when remaining == 0 and delete dst.
        let one_dst = dir.path().join("one.js");
        {
            let mut f = archive.by_index(4).expect("by_index 4");
            let err = extract_one(&mut f, &one_dst, "one.js", &mut remaining)
                .expect_err("1-byte file must fail with remaining == 0");
            assert!(matches!(err, ExtError::BadPackage(_)));
        }
        assert_eq!(remaining, 0);
        assert!(!one_dst.exists(), "dst must be removed on budget failure");
    }
}
