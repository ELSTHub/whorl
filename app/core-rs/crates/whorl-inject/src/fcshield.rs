//! 字体层「身份一致」：fontconfig 屏蔽 + 三处改名（Go `fcshield.go` 的纯函数与分配/渲染/剔除）。
//!
//! `<match target="scan">` 在 fontconfig 建立索引时把 `family`/`fullname`/`postscriptname`
//! 三者一起改成目标族名：名字是 Windows 的、度量是宿主真实字面的、Linux 族名消失。
//! `<cachedir>` 必须每环境独立；`<include>` 只带 `conf.d`（不带宿主 cachedir）。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::render::{MONOSPACE_FAMILIES, PROPORTIONAL_FAMILIES, lower_ascii};

/// 每环境生成的 fontconfig 文件名。
pub const FC_SHIELD_FILE_NAME: &str = "whorl-fonts.conf";
/// 每环境独立的 fontconfig 缓存目录名。
pub const FC_CACHE_DIR_NAME: &str = "whorl-fc-cache";
/// 宿主字面探测结果的缓存文件名。
pub const HOST_FACES_CACHE_FILE: &str = "host-faces.json";
/// 按簇排除结论的缓存文件名。
pub const FC_CLASS_CACHE_FILE_NAME: &str = "cluster-cache.json";
/// 分配后剔除的声称面下限。
pub const FC_PRUNE_LOW_CLAIM_FLOOR: i64 = 20;
/// 测 fallback 基准用的、宿主上不存在的族名。
pub const FC_FALLBACK_PROBE_NAME: &str = "NoSuchFontZZZ";
/// 检测方最常用的「不存在族名」。
pub const FC_ABSENT_PROBE_NAME: &str = "__nx_absent_font__";
/// 宿主字面缓存口径版本。
pub const HOST_FACES_VERSION: i64 = 1;
/// 按簇排除缓存口径版本。
pub const FC_CLASS_CACHE_VERSION: i64 = 1;

/// 四个探针串：比例/等宽、大写宽字、真实文本、窄字符与标点。
pub const FC_PROBE_STRINGS: [&str; 4] = [
    "iiiiimmmmmm",
    "WWWWWWWWWW",
    "The quick brown fox 0123456789",
    "il1|.,;",
];

/// 四元宽度签名（12px 探测，归一化到 0.001px）。JSON 键名 = Go 字段名（无 tag）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct FcSig {
    /// `"iiiiimmmmmm"`。
    #[serde(rename = "IM")]
    pub im: f64,
    /// `"WWWWWWWWWW"`。
    #[serde(rename = "W")]
    pub w: f64,
    /// `"The quick brown fox 0123456789"`。
    #[serde(rename = "TQBF")]
    pub tqbf: f64,
    /// `"il1|.,;"`。
    #[serde(rename = "PUNC")]
    pub punc: f64,
}

impl FcSig {
    /// `%.3f|%.3f|%.3f|%.3f`。
    #[must_use]
    pub fn key(&self) -> String {
        format!(
            "{:.3}|{:.3}|{:.3}|{:.3}",
            self.im, self.w, self.tqbf, self.punc
        )
    }
    /// 零签名 = 没测到（不可用）。
    #[must_use]
    pub fn is_zero(&self) -> bool {
        *self == Self::default()
    }
}

/// 环境内四元宽度（72px、无后备后缀；Go 有 json tag）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct FcEnvSig {
    /// `"iiiiimmmmmm"`。
    #[serde(rename = "im")]
    pub im: f64,
    /// `"WWWWWWWWWW"`。
    #[serde(rename = "w")]
    pub w: f64,
    /// `"The quick brown fox 0123456789"`。
    #[serde(rename = "tqbf")]
    pub tqbf: f64,
    /// `"il1|.,;"`。
    #[serde(rename = "punc")]
    pub punc: f64,
}

impl FcEnvSig {
    /// 归一化到 0.001px。
    #[must_use]
    pub fn key(&self) -> String {
        format!(
            "{:.3}|{:.3}|{:.3}|{:.3}",
            self.im, self.w, self.tqbf, self.punc
        )
    }
    /// 0.001px 口径下相同。
    #[must_use]
    pub fn same(&self, o: &Self) -> bool {
        self.key() == o.key()
    }
    /// 没测到。
    #[must_use]
    pub fn is_zero(&self) -> bool {
        *self == Self::default()
    }
}

/// 一个宿主字面的探测结果（JSON 键名 = Go 字段名）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FcProbeFace {
    /// 宿主真实 family。
    #[serde(rename = "Family")]
    pub family: String,
    /// 字面所属文件。
    #[serde(rename = "File")]
    pub file: String,
    /// 四元签名。
    #[serde(rename = "Sig")]
    pub sig: FcSig,
    /// 真的有拉丁字形（读字体文件 cmap/hmtx，不来自浏览器读数）。
    #[serde(rename = "Latin")]
    pub latin: bool,
    /// i 与 m 等宽。
    #[serde(rename = "Mono")]
    pub mono: bool,
    /// 已被分配去冒充某个声称族名（reject 必须放过）。
    #[serde(rename = "Kept")]
    pub kept: bool,
    /// 「不存在族」的回退落点（留在栈里、不可分配）。
    #[serde(rename = "Reserved")]
    pub reserved: bool,
}

/// 「声称的族名 → 真正提供度量的宿主族名」（JSON 键名 = Go 字段名）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FcAssign {
    /// 对外声称的族名。
    #[serde(rename = "Claim")]
    pub claim: String,
    /// 宿主真实字面的 family。
    #[serde(rename = "Face")]
    pub face: String,
    /// 该字面所属文件。
    #[serde(rename = "File")]
    pub file: String,
    /// 该字面的四元宽度签名。
    #[serde(rename = "Sig")]
    pub sig: FcSig,
}

/// `fc-match` 对某个族名的解析结果。Go 里没有 json tag（写缓存用字段名）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FcResolveFace {
    /// 解析到的第一个 family 名（可能已被 scan 改名）。
    #[serde(rename = "Family")]
    pub family: String,
    /// 字面所在文件。
    #[serde(rename = "File")]
    pub file: String,
}

/// 一次环境内测量的结果（JSON 键名 = Go 字段名）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FcEnvMeasure {
    /// 页面真的跑起来了。
    #[serde(rename = "Present")]
    pub present: bool,
    /// `__nx_absent_font__` 的四元基线。
    #[serde(rename = "Absent")]
    pub absent: FcEnvSig,
    /// 每个被量族名的四元（没测到的不在表里）。
    #[serde(rename = "ByName")]
    pub by_name: BTreeMap<String, FcEnvSig>,
}

/// 分配后剔除的读数（JSON 键名 = Go 字段名）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FcPruneResult {
    /// 剔除后的分配（顺序与优先级保持）。
    #[serde(rename = "Assigned")]
    pub assigned: Vec<FcAssign>,
    /// 因为与不存在族基线同四元而被去掉的声称族名。
    #[serde(rename = "Pruned")]
    pub pruned: Vec<String>,
    /// 因为剔除而换用次选字面的族名。
    #[serde(rename = "Reassigned")]
    pub reassigned: Vec<String>,
    /// 本轮被钉成「不存在族回退落点」的宿主字面（累积）。
    #[serde(rename = "Reserved")]
    pub reserved: Vec<String>,
    /// 判到了撞车族但整段退回原样。
    #[serde(rename = "FloorBackoff")]
    pub floor_backoff: bool,
    /// 原始分配里活下来的族数。
    #[serde(rename = "Kept")]
    pub kept: i64,
}

/// `FcPruneByEnvAbsent` 的取舍选项。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FcEnvPruneOption {
    /// 声称面下限；0 = 用 [`FC_PRUNE_LOW_CLAIM_FLOOR`]；负数 = 不设下限。
    pub floor: i64,
}

/// 一次「按簇排除」收敛的读数（JSON 键名 = Go 字段名）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FcClassResult {
    /// 收敛后的分配。
    #[serde(rename = "Assigned")]
    pub assigned: Vec<FcAssign>,
    /// 被整簇排除的宿主族名。
    #[serde(rename = "Reserved")]
    pub reserved: Vec<String>,
    /// 被整簇排除的四元（去重后）。
    #[serde(rename = "ReservedClusters")]
    pub reserved_clusters: Vec<String>,
    /// 因撞簇而换用别的字面的声称族。
    #[serde(rename = "Reassigned")]
    pub reassigned: Vec<String>,
    /// 没有替身、不再声称的族名。
    #[serde(rename = "Pruned")]
    pub pruned: Vec<String>,
    /// 收敛轮数。
    #[serde(rename = "Iterations")]
    pub iterations: i64,
    /// 「不存在族」在最终 conf 下解析到的字面。
    #[serde(rename = "AbsentFamily")]
    pub absent_family: String,
    /// 该字面所属的四元簇大小。
    #[serde(rename = "AbsentCluster")]
    pub absent_cluster: i64,
    /// 收敛。
    #[serde(rename = "Ok")]
    pub ok: bool,
    /// `ok` 的持久化别名。
    #[serde(rename = "Converged")]
    pub converged: bool,
    /// 指定的「不存在族唯一落点」。
    #[serde(rename = "Landing")]
    pub landing: String,
    /// 落点所在文件。
    #[serde(rename = "LandingFile")]
    pub landing_file: String,
}

/// 一次字体屏蔽方案的完整产物。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FcShield {
    /// 写好的 fonts.conf 绝对路径。
    pub conf_path: String,
    /// 这份配置专属的 cachedir。
    pub cache_dir: String,
    /// 最终采用的映射，按族名排序。
    pub assigned: Vec<FcAssign>,
    /// 没能拿到互异字面的目标族名。
    pub dropped: Vec<String>,
    /// 探测到的可用宿主字面总数。
    pub pool: i64,
    /// 分配后因与不存在族同宽被去掉的声称族名。
    pub pruned: Vec<String>,
    /// 因剔除而换用次选字面的族名。
    pub reassigned: Vec<String>,
    /// 本环境不存在族基线的四元文本。
    pub env_absent: String,
    /// 环境基线是否真的量到了。
    pub env_pruned: bool,
    /// 被钉成回退落点的宿主字面。
    pub reserved: Vec<String>,
    /// 收敛循环轮数。
    pub env_iterations: i64,
    /// 剔除被下限挡住、整段回退。
    pub floor_backoff: bool,
    /// 被整簇排除的四元。
    pub reserved_clusters: Vec<String>,
    /// 不存在族在最终 conf 下解析到的字面。
    pub absent_family: String,
    /// 按簇排除收敛了。
    pub converged: bool,
    /// 唯一落点的宿主族名。
    pub landing: String,
}

/// `fcClaimFamilies`：各 OS 档「应该声称」的族名，按度量独特性优先排序。
#[must_use]
pub fn fc_claim_families(os_type: &str) -> Vec<String> {
    let list: &[&str] = match os_type {
        "macos" => &[
            "Helvetica",
            "Helvetica Neue",
            "Arial",
            "Times New Roman",
            "Courier New",
            "Georgia",
            "Verdana",
            "Tahoma",
            "Trebuchet MS",
            "Menlo",
            "Monaco",
            "Geneva",
            "Lucida Grande",
            "Futura",
            "Optima",
            "Baskerville",
            "Palatino",
            "Avenir",
            "Didot",
            "Gill Sans",
            "American Typewriter",
            "Andale Mono",
            "Rockwell",
            "Skia",
            "Copperplate",
        ],
        "windows" => &[
            "Segoe UI",
            "Arial",
            "Times New Roman",
            "Courier New",
            "Calibri",
            "Cambria Math",
            "Lucida Console",
            "Ink Free",
            "Bahnschrift",
            "Gadugi",
            "Nirmala UI",
            "Leelawadee UI",
            "Javanese Text",
            "Myanmar Text",
            "Aldhabi",
            "Segoe UI Emoji",
            "Tahoma",
            "Verdana",
            "Georgia",
            "Trebuchet MS",
            "Consolas",
            "Cambria",
            "Candara",
            "Corbel",
            "Constantia",
            "Impact",
            "Palatino Linotype",
            "Franklin Gothic Medium",
            "Comic Sans MS",
            "Segoe MDL2 Assets",
            "Segoe Print",
            "Segoe Script",
            "Sylfaen",
            "MV Boli",
            "Ebrima",
            "Sitka",
        ],
        _ => &[],
    };
    list.iter().map(|s| (*s).to_string()).collect()
}

/// `fcSymbolClaims`：本来就该是非拉丁 / 符号的族名集合。
const FC_SYMBOL_CLAIMS: &[&str] = &[
    "Segoe MDL2 Assets",
    "Segoe Fluent Icons",
    "HoloLens MDL2 Assets",
    "Segoe UI Emoji",
    "Marlett",
    "Webdings",
    "Wingdings",
    "Symbol",
    "Zapf Dingbats",
    "Apple Symbols",
    "Apple Color Emoji",
    "Nirmala UI",
    "Javanese Text",
    "Myanmar Text",
    "Aldhabi",
    "Leelawadee UI",
    "Malgun Gothic",
    "Microsoft Himalaya",
    "Mongolian Baiti",
    "MS Gothic",
    "Yu Gothic",
    "Microsoft YaHei",
    "微软雅黑",
    "SimSun",
    "宋体",
    "SimHei",
    "黑体",
    "Microsoft JhengHei",
    "MingLiU-ExtB",
];

/// 某声称族名是否属于符号族名集合。
#[must_use]
pub fn is_symbol_claim(claim: &str) -> bool {
    FC_SYMBOL_CLAIMS.contains(&claim)
}

/// `fcClaimIsMono`：按真机语义该族名是否等宽 → `(mono, known)`。
#[must_use]
pub fn fc_claim_is_mono(claim: &str) -> (bool, bool) {
    let k = lower_ascii(claim);
    if MONOSPACE_FAMILIES.contains(&k.as_str()) {
        return (true, true);
    }
    if PROPORTIONAL_FAMILIES.contains(&k.as_str()) {
        return (false, true);
    }
    (false, false)
}

/// `xmlEscape`：只处理 XML 必转义字符。
#[must_use]
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// `FcRenderXML`：把分配结果渲染成 fontconfig XML。
#[must_use]
pub fn fc_render_xml(cache_dir: &str, assigned: &[FcAssign], reject_paths: &[String]) -> String {
    use std::fmt::Write as _;
    let mut b = String::new();
    b.push_str("<?xml version=\"1.0\"?>\n");
    b.push_str("<!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n");
    b.push_str("<!-- generated by whorl inject.FcShield; do not edit -->\n");
    b.push_str("<fontconfig>\n");
    b.push_str("  <dir>/usr/share/fonts</dir>\n");
    b.push_str("  <dir>/usr/local/share/fonts</dir>\n");
    b.push_str("  <dir>~/.fonts</dir>\n");
    if !cache_dir.is_empty() {
        let _ = writeln!(b, "  <cachedir>{}</cachedir>", xml_escape(cache_dir));
    }
    b.push_str("  <include ignore_missing=\"yes\">/etc/fonts/conf.d</include>\n");
    if !reject_paths.is_empty() {
        b.push_str("  <selectfont><rejectfont>\n");
        for rp in reject_paths {
            let _ = writeln!(b, "    <glob>{}</glob>", xml_escape(rp));
        }
        b.push_str("  </rejectfont></selectfont>\n");
    }
    for a in assigned {
        b.push_str("  <match target=\"scan\">\n");
        let _ = writeln!(
            b,
            "    <test name=\"family\"><string>{}</string></test>",
            xml_escape(&a.face)
        );
        let _ = writeln!(
            b,
            "    <edit name=\"family\" mode=\"assign\" binding=\"same\"><string>{}</string></edit>",
            xml_escape(&a.claim)
        );
        let _ = writeln!(
            b,
            "    <edit name=\"fullname\" mode=\"assign\" binding=\"same\"><string>{}</string></edit>",
            xml_escape(&a.claim)
        );
        let _ = writeln!(
            b,
            "    <edit name=\"postscriptname\" mode=\"assign\" binding=\"same\"><string>{}</string></edit>",
            xml_escape(&a.claim)
        );
        b.push_str("  </match>\n");
    }
    b.push_str("</fontconfig>\n");
    b
}

/// Go `sort.SliceStable` 的语义（比较器只对同签名组给出严格序）：
/// 同组内按 `family` 升序，组间保持各组首次出现的相对顺序。
fn sort_by_sig_group(cands: &mut Vec<&FcProbeFace>) {
    let mut order: Vec<String> = Vec::new();
    let mut groups: BTreeMap<String, Vec<&FcProbeFace>> = BTreeMap::new();
    for c in cands.iter() {
        let k = c.sig.key();
        if !groups.contains_key(&k) {
            order.push(k.clone());
        }
        groups.entry(k).or_default().push(*c);
    }
    let mut out: Vec<&FcProbeFace> = Vec::with_capacity(cands.len());
    for k in order {
        if let Some(mut g) = groups.remove(&k) {
            g.sort_by(|a, b| a.family.cmp(&b.family));
            out.extend(g);
        }
    }
    *cands = out;
}

/// `FcAllocate`：claims 逐个分配到互异的宿主字面（同签名组内按族名排、跨组保持打乱顺序）。
#[must_use]
pub fn fc_allocate(probe: &[FcProbeFace], claims: &[String]) -> (Vec<FcAssign>, Vec<String>) {
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut used_face: BTreeSet<String> = BTreeSet::new();
    let mut assigned = Vec::new();
    let mut dropped = Vec::new();

    let mut cands: Vec<&FcProbeFace> = probe.iter().filter(|f| !f.sig.is_zero()).collect();
    sort_by_sig_group(&mut cands);

    for claim in claims {
        let want_symbol = is_symbol_claim(claim);
        let (want_mono, mut shape_known) = fc_claim_is_mono(claim);
        if want_symbol {
            shape_known = false;
        }
        let mut picked: Option<usize> = None;
        for (i, c) in cands.iter().enumerate() {
            let k = c.sig.key();
            if used.contains(&k) || used_face.contains(&c.family) {
                continue;
            }
            if !want_symbol && !c.latin {
                continue;
            }
            if c.reserved {
                continue;
            }
            if shape_known && want_mono != c.mono {
                continue;
            }
            picked = Some(i);
            used.insert(k);
            used_face.insert(c.family.clone());
            break;
        }
        match picked {
            None => dropped.push(claim.clone()),
            Some(i) => {
                let c = cands[i];
                assigned.push(FcAssign {
                    claim: claim.clone(),
                    face: c.family.clone(),
                    file: c.file.clone(),
                    sig: c.sig,
                });
            }
        }
    }
    (assigned, dropped)
}

/// `fcFallbackAnchorPath`：比例 CJK 面（absent 的回退锚点）必须留在栈里。
#[must_use]
pub fn fc_fallback_anchor_path(file: &str) -> bool {
    let l = file.to_ascii_lowercase();
    [
        "notosanscjk",
        "notoserifcjk",
        "notosansmonocjk",
        "sourcehansans",
        "sourcehanserif",
        "sourcehanmono",
    ]
    .iter()
    .any(|t| l.contains(t))
}

/// `fcForeignPath`：是不是带 Linux / 开源发行版专有标识的文件。
#[must_use]
pub fn fc_foreign_path(file: &str) -> bool {
    if fc_fallback_anchor_path(file) {
        return false;
    }
    let l = file.to_ascii_lowercase();
    [
        "/dejavu/",
        "/noto/",
        "/liberation",
        "/ubuntu/",
        "/arimo/",
        "/cousine/",
        "/chilanka/",
        "/jomolhari/",
        "/droid",
        "/roboto/",
        "/dancing",
        "/opensymbol",
        "/gentium",
        "/amiri",
        "/kacst",
        "/symbola",
        "/unifont",
        "/freefont/",
        "/freesans",
        "/freeserif",
        "/freemono",
        "/urw-base35/",
        "/wqy/",
        "/wenquanyi",
        "/lohit",
        "/source-han-cjk/",
        "/fonts-gb/",
        "/open-sans/",
        "/cantarell/",
    ]
    .iter()
    .any(|t| l.contains(t))
}

/// `FcDropFallbackSig`：剔除签名与合成 fallback 完全相同的字面。
#[must_use]
pub fn fc_drop_fallback_sig(probe: &[FcProbeFace], fallback: FcSig) -> (Vec<FcProbeFace>, i64) {
    if fallback.is_zero() {
        return (probe.to_vec(), 0);
    }
    let fb = fallback.key();
    let mut out = Vec::with_capacity(probe.len());
    let mut dropped = 0;
    for f in probe {
        if f.sig.key() == fb {
            dropped += 1;
            continue;
        }
        out.push(f.clone());
    }
    (out, dropped)
}

/// `FcRejectPaths`：没被领走且路径是 Linux 专有的文件 → 拒绝（排序去重）。
#[must_use]
pub fn fc_reject_paths(probe: &[FcProbeFace], all_files: &[String]) -> Vec<String> {
    let mut kept_file: BTreeSet<&str> = BTreeSet::new();
    for f in probe {
        if f.kept || f.reserved {
            kept_file.insert(f.file.as_str());
        }
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    for file in all_files {
        if file.is_empty() || kept_file.contains(file.as_str()) || seen.contains(file.as_str()) {
            continue;
        }
        if !fc_foreign_path(file) {
            continue;
        }
        seen.insert(file.as_str());
        out.push(file.clone());
    }
    out.sort();
    out
}

/// `FcRejectsWithLanding`：只留声称面 + 唯一落点的 reject 集（仍保留回退锚点）。
#[must_use]
pub fn fc_rejects_with_landing(
    assigned: &[FcAssign],
    keep_files: &[String],
    all_files: &[String],
) -> Vec<String> {
    let mut keep: BTreeSet<&str> = BTreeSet::new();
    for a in assigned {
        if !a.file.is_empty() {
            keep.insert(a.file.as_str());
        }
    }
    for f in keep_files {
        if !f.is_empty() {
            keep.insert(f.as_str());
        }
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    for f in all_files {
        if f.is_empty() || keep.contains(f.as_str()) || seen.contains(f.as_str()) {
            continue;
        }
        if fc_fallback_anchor_path(f) {
            continue;
        }
        seen.insert(f.as_str());
        out.push(f.clone());
    }
    out.sort();
    out
}

/// `markReserved`：给回退落点打 `reserved`。
#[must_use]
pub fn mark_reserved(probe: &[FcProbeFace], reserved: &BTreeSet<String>) -> Vec<FcProbeFace> {
    if reserved.is_empty() {
        return probe.to_vec();
    }
    probe
        .iter()
        .map(|p| {
            let mut q = p.clone();
            if reserved.contains(&p.family) {
                q.reserved = true;
            }
            q
        })
        .collect()
}

/// `markKept`：给被分配走的字面（`face + "\0" + file`）打 `kept`。
#[must_use]
pub fn mark_kept(probe: &[FcProbeFace], assigned: &[FcAssign]) -> Vec<FcProbeFace> {
    let kept: BTreeSet<String> = assigned
        .iter()
        .map(|a| format!("{}\0{}", a.face, a.file))
        .collect();
    probe
        .iter()
        .map(|p| {
            let mut q = p.clone();
            q.kept = kept.contains(&format!("{}\0{}", p.family, p.file));
            q
        })
        .collect()
}

/// `FcShuffle`：按 seed 重排候选池（splitmix64，不动 claims 的顺序）。
#[must_use]
pub fn fc_shuffle(probe: &[FcProbeFace], seed: i64) -> Vec<FcProbeFace> {
    if probe.len() < 2 {
        return probe.to_vec();
    }
    let mut out = probe.to_vec();
    const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
    const MUL: u64 = 0xC2B2_AE3D_27D4_EB4F;
    let salt: u64 = 0xF0C5;
    let mut s: u64 = (seed as u64).wrapping_mul(GOLDEN) ^ salt.wrapping_mul(MUL);
    let mut next = || -> u64 {
        s = s.wrapping_add(GOLDEN);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    for i in (1..out.len()).rev() {
        let j = (next() % (i as u64 + 1)) as usize;
        out.swap(i, j);
    }
    out
}

/// `FcShieldXML`：分配 + 渲染。
#[must_use]
pub fn fc_shield_xml(
    cache_dir: &str,
    probe: &[FcProbeFace],
    reject_paths: &[String],
    claims: &[String],
) -> (String, Vec<FcAssign>, Vec<String>) {
    let (assigned, dropped) = fc_allocate(probe, claims);
    (
        fc_render_xml(cache_dir, &assigned, reject_paths),
        assigned,
        dropped,
    )
}

/// `fcClassKey`：把一次收敛的全部输入折成内容哈希（sha256 小写十六进制）。
#[must_use]
pub fn fc_class_key(os_type: &str, claims: &[String], probe: &[FcProbeFace]) -> String {
    use sha2::{Digest, Sha256};
    let mut b = String::new();
    b.push_str(&format!("v{FC_CLASS_CACHE_VERSION}\0{os_type}\0"));
    for c in claims {
        b.push_str(c);
        b.push('\0');
    }
    let mut faces: Vec<&FcProbeFace> = probe.iter().collect();
    faces.sort_by(|a, b| a.family.cmp(&b.family));
    for f in faces {
        b.push_str(&format!(
            "{}\0{}\0{}{}{}\0",
            f.family,
            f.sig.key(),
            f.latin,
            f.mono,
            f.reserved
        ));
    }
    let mut h = Sha256::new();
    h.update(b.as_bytes());
    let d = h.finalize();
    let mut hex = String::with_capacity(64);
    for x in d {
        use std::fmt::Write as _;
        let _ = write!(hex, "{x:02x}");
    }
    hex
}

/// `fcMetricClusters`：按四元签名聚类（key = 签名，value = 同簇族名升序）。
#[must_use]
pub fn fc_metric_clusters(probe: &[FcProbeFace]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in probe {
        if f.sig.is_zero() {
            continue;
        }
        out.entry(f.sig.key()).or_default().push(f.family.clone());
    }
    for v in out.values_mut() {
        v.sort();
    }
    out
}

/// `FcPickLandingFace`：挑「落点字面」（拉丁、簇最小、非等宽优先；未被占用的签名）。
#[must_use]
pub fn fc_pick_landing_face(probe: &[FcProbeFace], assigned: &[FcAssign]) -> Option<FcProbeFace> {
    let clusters = fc_metric_clusters(probe);
    let used_sig: BTreeSet<String> = assigned.iter().map(|a| a.sig.key()).collect();
    let mut best: Option<FcProbeFace> = None;
    for f in probe {
        if f.sig.is_zero() || !f.latin || used_sig.contains(&f.sig.key()) {
            continue;
        }
        match &best {
            None => best = Some(f.clone()),
            Some(b) => {
                if clusters.get(&b.sig.key()).map_or(0, Vec::len) == 1 && !b.mono {
                    break;
                }
                let ca = clusters.get(&f.sig.key()).map_or(0, Vec::len);
                let cb = clusters.get(&b.sig.key()).map_or(0, Vec::len);
                let better = if ca != cb {
                    ca < cb
                } else if f.mono != b.mono {
                    !f.mono
                } else {
                    f.family < b.family
                };
                if better {
                    best = Some(f.clone());
                }
            }
        }
    }
    best
}

/// `FcLandingByScanOrder`：路径字典序最小的非零签名字面。
#[must_use]
pub fn fc_landing_by_scan_order(probe: &[FcProbeFace]) -> Option<FcProbeFace> {
    let mut best: Option<&FcProbeFace> = None;
    for f in probe {
        if f.sig.is_zero() || f.file.is_empty() {
            continue;
        }
        if best.is_none_or(|b| f.file < b.file) {
            best = Some(f);
        }
    }
    best.cloned()
}

/// `FcDefaultFontClaims`：各平台浏览器默认标准字体的族名集合（Linux 返回空）。
#[must_use]
pub fn fc_default_font_claims(os_type: &str) -> BTreeSet<String> {
    let list: &[&str] = match os_type {
        "windows" => &[
            "Times New Roman",
            "Arial",
            "Consolas",
            "Lucida Console",
            "MS Gothic",
            "Yu Gothic",
            "Segoe UI Emoji",
        ],
        "macos" => &["Times", "Helvetica", "Monaco", "Menlo", "Apple Color Emoji"],
        _ => &[],
    };
    list.iter().map(|s| (*s).to_string()).collect()
}

/// `FcClaimEnvNames`：一次环境测量应覆盖的族名（声称名 + 已分配字面 + 候选池拉丁字面）。
#[must_use]
pub fn fc_claim_env_names(assigned: &[FcAssign], probe: &[FcProbeFace]) -> Vec<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    let add = |seen: &mut BTreeSet<String>, out: &mut Vec<String>, s: &str| {
        if s.is_empty() || seen.contains(s) {
            return;
        }
        seen.insert(s.to_string());
        out.push(s.to_string());
    };
    for a in assigned {
        add(&mut seen, &mut out, &a.claim);
        add(&mut seen, &mut out, &a.face);
    }
    for f in probe {
        if f.latin && !f.sig.is_zero() {
            add(&mut seen, &mut out, &f.family);
        }
    }
    out
}

/// `FcPruneByEnvAbsent`：用环境内基线剔除「与不存在族逐位同宽」的声称族（先换字面、再移除）。
#[must_use]
pub fn fc_prune_by_env_absent(
    assigned: &[FcAssign],
    probe: &[FcProbeFace],
    env: &FcEnvMeasure,
    opt: FcEnvPruneOption,
) -> FcPruneResult {
    let mut res = FcPruneResult::default();
    if !env.present || env.absent.is_zero() || assigned.is_empty() {
        res.assigned = assigned.to_vec();
        res.kept = assigned.len() as i64;
        return res;
    }
    // 第一步：钉住「不存在族」的回退落点。
    for f in probe {
        if f.reserved {
            continue;
        }
        let Some(es) = env.by_name.get(&f.family) else {
            continue;
        };
        if es.is_zero() {
            continue;
        }
        if es.same(&env.absent) {
            res.reserved.push(f.family.clone());
        }
    }
    let mut reserved: BTreeSet<String> = res.reserved.iter().cloned().collect();
    for f in probe {
        if f.reserved {
            reserved.insert(f.family.clone());
        }
    }
    let mut floor = opt.floor;
    if floor == 0 {
        floor = FC_PRUNE_LOW_CLAIM_FLOOR;
    }
    if floor < 0 {
        floor = 0;
    }
    let mut used_face: BTreeSet<String> = assigned.iter().map(|a| a.face.clone()).collect();
    let mut used_sig: BTreeSet<String> = assigned.iter().map(|a| a.sig.key()).collect();

    let face_sig_ok = |f: &FcProbeFace| -> bool {
        match env.by_name.get(&f.family) {
            Some(s) if !s.is_zero() => !s.same(&env.absent),
            _ => false,
        }
    };
    let claim_bad = |a: &FcAssign| -> bool {
        if reserved.contains(&a.face) {
            return true;
        }
        if is_symbol_claim(&a.claim) {
            return false;
        }
        if let Some(s) = env.by_name.get(&a.claim)
            && !s.is_zero()
        {
            return s.same(&env.absent);
        }
        !face_sig_ok(&FcProbeFace {
            family: a.face.clone(),
            ..FcProbeFace::default()
        })
    };

    let mut out: Vec<FcAssign> = Vec::with_capacity(assigned.len());
    for a in assigned {
        if !claim_bad(a) {
            out.push(a.clone());
            continue;
        }
        // ① 换字面：未占用、本环境四元 OK 的字面。
        let mut replaced = false;
        let want_symbol = is_symbol_claim(&a.claim);
        let (want_mono, mut shape_known) = fc_claim_is_mono(&a.claim);
        if want_symbol {
            shape_known = false;
        }
        for c in probe {
            if c.sig.is_zero() || used_face.contains(&c.family) || used_sig.contains(&c.sig.key()) {
                continue;
            }
            if !want_symbol && !c.latin {
                continue;
            }
            if shape_known && want_mono != c.mono {
                continue;
            }
            if !face_sig_ok(c) {
                continue;
            }
            if !env.by_name.contains_key(&c.family) {
                continue;
            }
            let mut na = a.clone();
            na.face = c.family.clone();
            na.file = c.file.clone();
            na.sig = c.sig;
            out.push(na);
            used_face.insert(c.family.clone());
            used_sig.insert(c.sig.key());
            res.reassigned.push(a.claim.clone());
            replaced = true;
            break;
        }
        if replaced {
            continue;
        }
        // ② 移除
        res.pruned.push(a.claim.clone());
    }
    if (out.len() as i64) < floor && out.len() < assigned.len() {
        res.floor_backoff = true;
        res.assigned = assigned.to_vec();
        res.pruned.clear();
        res.reassigned.clear();
        res.kept = assigned.len() as i64;
        return res;
    }
    res.kept = out.len() as i64;
    res.assigned = out;
    res
}

/// `reorderByClaims`：按 claims 的优先级序重排分配（丢了的不补）。
#[must_use]
pub fn reorder_by_claims(assigned: &[FcAssign], claims: &[String]) -> Vec<FcAssign> {
    let mut by_claim: BTreeMap<String, FcAssign> = BTreeMap::new();
    for a in assigned {
        by_claim.insert(a.claim.clone(), a.clone());
    }
    let mut out = Vec::with_capacity(assigned.len());
    for c in claims {
        if let Some(a) = by_claim.remove(c) {
            out.push(a);
        }
    }
    out
}

/// `markReservedClass`：把整簇排除的族名打 `reserved`。
#[must_use]
pub fn mark_reserved_class(probe: &[FcProbeFace], families: &[String]) -> Vec<FcProbeFace> {
    if families.is_empty() {
        return probe.to_vec();
    }
    let set: BTreeSet<&str> = families.iter().map(String::as_str).collect();
    probe
        .iter()
        .map(|p| {
            let mut q = p.clone();
            if set.contains(p.family.as_str()) {
                q.reserved = true;
            }
            q
        })
        .collect()
}

/// `fc-match` 的解析入口（生产为 [`fc_match_resolve`]；测试可注入假表）。
pub type FcMatchFn = fn(&str, &str) -> Option<FcResolveFace>;

/// `fcMatchResolve`：在 `conf_path` 这份配置下解析 `name` 真正落到的字面。
#[must_use]
pub fn fc_match_resolve(conf_path: &str, name: &str) -> Option<FcResolveFace> {
    if conf_path.is_empty() || name.is_empty() {
        return None;
    }
    let out = std::process::Command::new("fc-match")
        .arg("-f")
        .arg("%{file}\x01%{family}")
        .arg("--")
        .arg(name)
        .env_clear()
        .env("FONTCONFIG_FILE", conf_path)
        .env("FONTCONFIG_PATH", "/etc/fonts")
        .env("HOME", std::env::var("HOME").unwrap_or_default())
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("LANG", "C")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let mut parts = s.splitn(2, '\x01');
    let file = parts.next().unwrap_or("").to_string();
    let fam_raw = parts.next()?;
    if file.is_empty() {
        return None;
    }
    let mut fam = fam_raw.to_string();
    if let Some(i) = fam.find(',')
        && i > 0
    {
        fam.truncate(i);
    }
    Some(FcResolveFace { family: fam, file })
}

/// `FcConvergeByClass`：按同度量簇整簇排除并用 `fc-match` 迭代到不动点（`max_iter<=0` → 4 轮）。
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[must_use]
pub fn fc_converge_by_class(
    profile_dir: &str,
    cache_dir: &str,
    claims: &[String],
    probe: &[FcProbeFace],
    assigned: &[FcAssign],
    all_files: &[String],
    max_iter: i64,
    matcher: FcMatchFn,
) -> FcClassResult {
    let mut res = FcClassResult {
        assigned: assigned.to_vec(),
        iterations: 0,
        ..FcClassResult::default()
    };
    if assigned.is_empty() || claims.is_empty() {
        res.ok = true;
        res.converged = true;
        return res;
    }
    let mut max_iter = max_iter;
    if max_iter <= 0 {
        max_iter = 4;
    }
    let clusters = fc_metric_clusters(probe);
    let mut face_of: BTreeMap<&str, &FcProbeFace> = BTreeMap::new();
    let mut face_by_file: BTreeMap<&str, &FcProbeFace> = BTreeMap::new();
    for f in probe {
        face_of.insert(f.family.as_str(), f);
        if !f.file.is_empty() && !f.sig.is_zero() {
            face_by_file.entry(f.file.as_str()).or_insert(f);
        }
    }
    let mut reserved_key: BTreeSet<String> = BTreeSet::new();
    let mut reserved_fam: BTreeSet<String> = BTreeSet::new();
    for f in probe {
        if f.reserved {
            reserved_fam.insert(f.family.clone());
        }
    }
    // 先钉落点：扫描顺序第一的字面，整簇不可分配。
    if let Some(lf) = fc_landing_by_scan_order(probe) {
        res.landing = lf.family.clone();
        res.landing_file = lf.file.clone();
        let k = lf.sig.key();
        reserved_key.insert(k.clone());
        if let Some(fams) = clusters.get(&k) {
            for fam in fams {
                if !reserved_fam.contains(fam) {
                    reserved_fam.insert(fam.clone());
                    res.reserved.push(fam.clone());
                }
            }
        }
    }
    let absent_probes = [FC_ABSENT_PROBE_NAME, "sans-serif", "serif", "monospace"];
    let sep = if cfg!(windows) { "\\" } else { "/" };
    let tmp_path = format!("{profile_dir}{sep}{FC_SHIELD_FILE_NAME}.class");
    let mut cur: Vec<FcAssign> = assigned.to_vec();
    for iter in 0..max_iter {
        res.reassigned.clear();
        res.pruned.clear();
        res.iterations = iter + 1;
        let doc = fc_render_xml(
            cache_dir,
            &cur,
            &fc_reject_paths(&mark_kept(probe, &cur), all_files),
        );
        if std::fs::write(&tmp_path, doc.as_bytes()).is_err() {
            break;
        }
        let mut grew = false;
        for n in absent_probes {
            let Some(rf) = matcher(&tmp_path, n) else {
                continue;
            };
            let f = face_by_file
                .get(rf.file.as_str())
                .or_else(|| face_of.get(rf.family.as_str()));
            let Some(f) = f else {
                continue;
            };
            if f.sig.is_zero() {
                continue;
            }
            let k = f.sig.key();
            if !reserved_key.contains(&k) {
                reserved_key.insert(k.clone());
                if let Some(fams) = clusters.get(&k) {
                    for fam in fams {
                        if !reserved_fam.contains(fam) {
                            reserved_fam.insert(fam.clone());
                            res.reserved.push(fam.clone());
                        }
                    }
                }
                grew = true;
            }
            if n == FC_ABSENT_PROBE_NAME {
                res.absent_family = rf.family.clone();
                res.absent_cluster = clusters.get(&k).map_or(0, |v| v.len() as i64);
            }
        }
        // 逐个 claim 解析：落到的字面在排除簇里、或不是分配的那个字面 → 必须换。
        let mut ok_assign: Vec<FcAssign> = Vec::new();
        let mut bad: Vec<FcAssign> = Vec::new();
        for a in &cur {
            let Some(rf) = matcher(&tmp_path, &a.claim) else {
                ok_assign.push(a.clone());
                continue;
            };
            let f = face_by_file
                .get(rf.file.as_str())
                .or_else(|| face_of.get(rf.family.as_str()));
            let Some(f) = f else {
                ok_assign.push(a.clone());
                continue;
            };
            if f.sig.is_zero() {
                ok_assign.push(a.clone());
                continue;
            }
            if reserved_key.contains(&f.sig.key()) {
                bad.push(a.clone());
                continue;
            }
            if !rf.file.is_empty() && !a.file.is_empty() && rf.file != a.file {
                bad.push(a.clone());
                continue;
            }
            ok_assign.push(a.clone());
        }
        if bad.is_empty() && !grew {
            res.assigned = ok_assign;
            res.ok = true;
            break;
        }
        // 给坏掉的 claim 找替身：未占用、非排除簇、形状匹配。
        let mut used_face: BTreeSet<String> = ok_assign.iter().map(|a| a.face.clone()).collect();
        let mut used_sig: BTreeSet<String> = ok_assign.iter().map(|a| a.sig.key()).collect();
        let mut out = ok_assign;
        for a in &bad {
            let want_symbol = is_symbol_claim(&a.claim);
            let (want_mono, mut shape_known) = fc_claim_is_mono(&a.claim);
            if want_symbol {
                shape_known = false;
            }
            let mut replaced = false;
            for c in probe {
                if c.sig.is_zero()
                    || used_face.contains(&c.family)
                    || used_sig.contains(&c.sig.key())
                {
                    continue;
                }
                if reserved_fam.contains(&c.family) || reserved_key.contains(&c.sig.key()) {
                    continue;
                }
                if !want_symbol && !c.latin {
                    continue;
                }
                if shape_known && want_mono != c.mono {
                    continue;
                }
                let mut na = a.clone();
                na.face = c.family.clone();
                na.file = c.file.clone();
                na.sig = c.sig;
                out.push(na);
                used_face.insert(c.family.clone());
                used_sig.insert(c.sig.key());
                res.reassigned.push(a.claim.clone());
                replaced = true;
                break;
            }
            if !replaced {
                res.pruned.push(a.claim.clone());
            }
        }
        cur = reorder_by_claims(&out, claims);
        res.assigned = cur.clone();
        if cur.is_empty() {
            break;
        }
    }
    let _ = std::fs::remove_file(&tmp_path);
    res.reserved.sort();
    res.reserved_clusters = reserved_key.into_iter().collect();
    res.reserved_clusters.sort();
    if res.assigned.is_empty() && res.pruned.is_empty() {
        res.assigned = assigned.to_vec();
    }
    res.converged = res.ok;
    res
}
