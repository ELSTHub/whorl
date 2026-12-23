//! 枚举宿主字体（family → 文件）并给出字体目录清单指纹（Go `fchost.go`）。
//!
//! 只读 `<dir>` 下的字体文件 + 最小 TTF/OTF/TTC `name` 表解析；名字只用于构造候选清单，
//! 宽度签名一律以浏览器实测为准。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// 要枚举的字体目录（与 `FcRenderXML` 的 `<dir>` 分开：扫描的是宿主真实字体）。
#[must_use]
pub fn default_fc_scan_dirs() -> Vec<String> {
    if cfg!(windows) {
        let mut dirs = Vec::new();
        match std::env::var("WINDIR") {
            Ok(w) if !w.is_empty() => dirs.push(
                PathBuf::from(w)
                    .join("Fonts")
                    .to_string_lossy()
                    .into_owned(),
            ),
            _ => dirs.push(r"C:\Windows\Fonts".to_string()),
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.is_empty()
        {
            dirs.push(
                PathBuf::from(local)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        return dirs;
    }
    if cfg!(target_os = "macos") {
        let mut dirs = vec![
            "/System/Library/Fonts".to_string(),
            "/Library/Fonts".to_string(),
        ];
        if let Ok(home) = std::env::var("HOME")
            && !home.is_empty()
        {
            dirs.push(
                PathBuf::from(home)
                    .join("Library/Fonts")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        return dirs;
    }
    vec![
        "/usr/share/fonts".to_string(),
        "/usr/local/share/fonts".to_string(),
    ]
}

/// 递归收集字体文件（`.ttf/.otf/.ttc/.otc/.pfb`，扩展名大小写不敏感）。
#[must_use]
pub fn collect_font_files_in(roots: &[String]) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return; // 无权限的子目录跳过
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for ent in entries {
            let p = ent.path();
            let Ok(ft) = ent.file_type() else {
                continue;
            };
            if ft.is_dir() {
                walk(&p, out);
            } else {
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "otc" | "pfb") {
                    out.push(p.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut out = Vec::new();
    for root in roots {
        walk(Path::new(root), &mut out);
    }
    out
}

/// `FcHostFiles`：宿主字体目录下的全部字体文件。
#[must_use]
pub fn fc_host_files() -> Vec<String> {
    collect_font_files_in(&default_fc_scan_dirs())
}

/// `isRegularWeight`：文件名不含字重/变体关键词的视为常规字重。
#[must_use]
pub fn is_regular_weight(path: &str) -> bool {
    let base = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_ascii_lowercase();
    const WEIGHTS: [&str; 11] = [
        "bold",
        "italic",
        "oblique",
        "light",
        "thin",
        "black",
        "heavy",
        "extrabold",
        "semibold",
        "condensed",
        "narrow",
    ];
    !WEIGHTS.iter().any(|t| base.contains(t))
}

/// `preferFile`：Regular/Book/Normal/Medium 优先于其它字重；同级按路径字典序。
#[must_use]
pub fn prefer_file(candidate: &str, existing: &str) -> bool {
    let cr = is_regular_weight(candidate);
    let er = is_regular_weight(existing);
    if cr != er {
        return cr;
    }
    candidate < existing
}

/// `hostFontFingerprint` → `(字体目录清单指纹, family→文件)`。
/// 指纹 = sha256 of `"%s|%d|%d\n"`（路径、字节数、mtime unix 纳秒），文件按路径字典序。
#[must_use]
pub fn host_font_fingerprint_in(roots: &[String]) -> (String, BTreeMap<String, String>) {
    host_font_fingerprint_of(&collect_font_files_in(roots))
}

/// 对给定的文件清单计算指纹与族名映射（`hostFontFingerprint` 的可注入版本）。
#[must_use]
pub fn host_font_fingerprint_of(files_in: &[String]) -> (String, BTreeMap<String, String>) {
    let mut files: Vec<String> = files_in.to_vec();
    if files.is_empty() {
        return (String::new(), BTreeMap::new());
    }
    files.sort();
    let mut h = Sha256::new();
    let mut fam_files: BTreeMap<String, String> = BTreeMap::new();
    for f in &files {
        let Ok(meta) = std::fs::metadata(f) else {
            continue;
        };
        let size = meta.len();
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| i128::from(d.as_secs()) * 1_000_000_000 + i128::from(d.subsec_nanos()))
            .unwrap_or(0);
        h.update(format!("{f}|{size}|{mtime_ns}\n").as_bytes());
        for fam in families_in_file(Path::new(f)) {
            if let Some(prev) = fam_files.get(&fam)
                && !prefer_file(f, prev)
            {
                continue;
            }
            fam_files.insert(fam, f.clone());
        }
    }
    let digest = h.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    (hex, fam_files)
}

/// `hostFontFingerprint()`（宿主默认目录）。
#[must_use]
pub fn host_font_fingerprint() -> (String, BTreeMap<String, String>) {
    host_font_fingerprint_in(&default_fc_scan_dirs())
}

/// 读字体文件的 name 表，返回其中所有合法 family 名（typographic ID 16 优先）。
#[must_use]
pub fn families_in_file(path: &Path) -> Vec<String> {
    let Ok(data) = std::fs::read(path) else {
        return Vec::new();
    };
    if data.len() < 12 {
        return Vec::new();
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "ttc" || ext == "otc" {
        return families_in_collection(&data);
    }
    families_in_sfnt(&data)
}

fn be16(data: &[u8], off: usize) -> u16 {
    match data.get(off..off + 2) {
        Some(s) => u16::from_be_bytes([s[0], s[1]]),
        None => 0,
    }
}

fn be32(data: &[u8], off: usize) -> u32 {
    match data.get(off..off + 4) {
        Some(s) => u32::from_be_bytes([s[0], s[1], s[2], s[3]]),
        None => 0,
    }
}

/// `familiesInCollection`：遍历 ttc 头里的每个 face 偏移。
#[must_use]
pub fn families_in_collection(data: &[u8]) -> Vec<String> {
    if data.len() < 12 || &data[0..4] != b"ttcf" {
        return Vec::new();
    }
    let num = be32(data, 8) as usize;
    if num == 0 || num > 64 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..num {
        let off = 12 + i * 4;
        if off + 4 > data.len() {
            break;
        }
        let o = be32(data, off) as usize;
        if o == 0 || o >= data.len() {
            continue;
        }
        out.extend(families_in_sfnt(&data[o..]));
    }
    out
}

/// `familiesInSFNT`：解析单个 sfnt 的 name 表。
#[must_use]
pub fn families_in_sfnt(data: &[u8]) -> Vec<String> {
    if data.len() < 12 {
        return Vec::new();
    }
    let num_tables = usize::from(be16(data, 4));
    if num_tables == 0 || num_tables > 512 {
        return Vec::new();
    }
    let mut name_off = 0usize;
    let mut name_len = 0usize;
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        if rec + 16 > data.len() {
            return Vec::new();
        }
        if &data[rec..rec + 4] == b"name" {
            name_off = be32(data, rec + 8) as usize;
            name_len = be32(data, rec + 12) as usize;
            break;
        }
    }
    if name_off == 0 || name_off + name_len > data.len() || name_len < 6 {
        return Vec::new();
    }
    let t = &data[name_off..name_off + name_len];
    let count = usize::from(be16(t, 2));
    let str_off = usize::from(be16(t, 4));
    if count == 0 || count > 4096 || str_off > t.len() {
        return Vec::new();
    }
    let mut typographic = std::collections::BTreeSet::new();
    let mut plain = std::collections::BTreeSet::new();
    for i in 0..count {
        let r = 6 + i * 12;
        if r + 12 > t.len() {
            break;
        }
        let platform_id = be16(t, r);
        let encoding_id = be16(t, r + 2);
        let name_id = be16(t, r + 6);
        let length = usize::from(be16(t, r + 8));
        let offset = usize::from(be16(t, r + 10));
        if name_id != 1 && name_id != 16 {
            continue;
        }
        let s = str_off + offset;
        if s + length > t.len() {
            continue;
        }
        let raw = &t[s..s + length];
        // (platform, encoding) → 解码器。platform 3 / encoding 10 是 **UCS-4**（4 字节/码位），
        // 当成 UTF-16BE 解会得到乱码族名 → XML 非法 → fontconfig 整份拒绝。
        let name = match (platform_id, encoding_id) {
            (3, 10) => decode_utf32_be(raw),
            (3, 0 | 1) => decode_utf16_be(raw),
            (0, _) => decode_utf16_be(raw),
            (1, 0) => String::from_utf8_lossy(raw).into_owned(), // MacRoman：只信 ASCII
            _ => continue,
        };
        let name = name.trim().to_string();
        if !valid_family_name(&name) {
            continue;
        }
        if name_id == 16 {
            typographic.insert(name);
        } else {
            plain.insert(name);
        }
    }
    if !typographic.is_empty() {
        typographic.into_iter().collect()
    } else {
        plain.into_iter().collect()
    }
}

/// `validFamilyName`：能安全进 XML 且能被 fontconfig 当族名匹配的判据。
///
/// `unicode.IsGraphic` 类别（L/M/N/P/S/Zs）用 Rust 标准库近似：字母数字、非控制字符、
/// 非替代字符、首字符为字母。与 Go 的差异只在极小众组合字符上（记入已知差异）。
#[must_use]
pub fn valid_family_name(s: &str) -> bool {
    if s.is_empty() || s.len() > 64 {
        return false;
    }
    if s.contains([',', '<', '>', '"', '\'', '&']) {
        return false;
    }
    for c in s.chars() {
        let u = c as u32;
        if u < 0x20 || (0x7F..=0x9F).contains(&u) {
            return false;
        }
        if u == 0xFFFD {
            return false;
        }
        if c.is_control()
            || (!c.is_alphanumeric()
                && !c.is_ascii_punctuation()
                && c != ' '
                && !is_graphic_symbol(c))
        {
            return false;
        }
    }
    match s.chars().next() {
        Some(first) => first.is_alphabetic(),
        None => false,
    }
}

/// 非 ASCII 的常见图形字符（符号 / 组合记号 / CJK 标点）近似。
fn is_graphic_symbol(c: char) -> bool {
    let u = c as u32;
    (0x0300..=0x036F).contains(&u) // combining marks
        || (0x2000..=0x206F).contains(&u) && c != '\u{2028}' && c != '\u{2029}' // general punctuation / spaces
        || (0x3000..=0x303F).contains(&u) // CJK symbols & punctuation
        || (0xFF00..=0xFFEF).contains(&u) // fullwidth forms (FFFD 已在上面排除)
        || (0x2010..=0x2BFF).contains(&u) // symbols
        || (0x1F000..=0x1FAFF).contains(&u) // emoji
        || (0xFE00..=0xFE0F).contains(&u) // variation selectors
        || c == '\u{00A0}'
}

/// `decodeUTF32BE`：跳过 0 与超出 Unicode 范围的值。
#[must_use]
pub fn decode_utf32_be(b: &[u8]) -> String {
    let mut s = String::new();
    let mut i = 0;
    while i + 3 < b.len() {
        let r = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        i += 4;
        if r == 0 || r > 0x10FFFF {
            continue;
        }
        s.push(char::from_u32(r).unwrap_or('\u{FFFD}'));
    }
    s
}

/// `decodeUTF16BE`：按 16 位码元拼接（代理对由 `char::decode_utf16` 合并），跳过 NUL。
#[must_use]
pub fn decode_utf16_be(b: &[u8]) -> String {
    let n = b.len() - (b.len() % 2);
    let units: Vec<u16> = (0..n)
        .step_by(2)
        .map(|i| u16::from_be_bytes([b[i], b[i + 1]]))
        .filter(|u| *u != 0)
        .collect();
    char::decode_utf16(units)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}
