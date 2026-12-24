//! 字体表与只读字体探针模板装配（Linux fcshield 与 verify 只读字体探测共用）。
//!
//! 本模块只保留四张字体族名表和 `font_probe.js` 骨架，不再包含任何 monkey-patch 模板。

/// `FontProbeJS` 的骨架（四张表的位置是 `@@NXTABLE_*@@`）。
pub const FONT_PROBE_TEMPLATE: &str = include_str!("../templates/font_probe.js");

/// `MonospaceFamilies`：名字说自己是等宽的族。
pub const MONOSPACE_FAMILIES: &[&str] = &[
    "courier new",
    "courier",
    "courier prime",
    "lucida console",
    "lucida sans typewriter",
    "monaco",
    "menlo",
    "consolas",
    "andale mono",
    "dejavu sans mono",
    "liberation mono",
    "nimbus mono ps",
    "freemono",
    "bitstream vera sans mono",
    "ubuntu mono",
    "noto sans mono",
    "noto sans mono cjk sc",
    "cascadia mono",
    "cascadia code",
    "sf mono",
    "source code pro",
    "jetbrains mono",
    "fira code",
    "inconsolata",
    "hack",
    "ibm plex mono",
    "roboto mono",
    "ocr a std",
    "letter gothic",
    "terminal",
];

/// `ProportionalFamilies`：名字说自己是比例的族（含 CJK 与 macOS/Linux 真族）。
pub const PROPORTIONAL_FAMILIES: &[&str] = &[
    // Windows 正文 / 标题族
    "arial",
    "arial narrow",
    "arial black",
    "times new roman",
    "georgia",
    "verdana",
    "tahoma",
    "segoe ui",
    "calibri",
    "cambria",
    "candara",
    "corbel",
    "constantia",
    "impact",
    "trebuchet ms",
    "franklin gothic medium",
    "palatino linotype",
    "book antiqua",
    "century schoolbook",
    "century gothic",
    "comic sans ms",
    "rockwell",
    "ink free",
    "segoe script",
    "segoe print",
    "gabriola",
    "sitka",
    "mv boli",
    "ebrima",
    "gadugi",
    "leelawadee ui",
    "sylfaen",
    "nirmala ui",
    "javanese text",
    "myanmar text",
    "microsoft himalaya",
    "mongolian baiti",
    "mingliu-extb",
    // CJK（拉丁字形全是比例）
    "microsoft yahei",
    "微软雅黑",
    "simsun",
    "宋体",
    "simhei",
    "黑体",
    "ms gothic",
    "yu gothic",
    "microsoft jhenghei",
    "malgun gothic",
    "pingfang sc",
    "pingfang hk",
    "noto sans cjk sc",
    "noto serif cjk sc",
    "wenquanyi micro hei",
    "droid sans fallback",
    // macOS 正文 / 标题族
    "helvetica",
    "helvetica neue",
    "times",
    "palatino",
    "geneva",
    "lucida grande",
    "lucida sans unicode",
    "futura",
    "optima",
    "baskerville",
    "didot",
    "avenir",
    "avenir next",
    "gill sans",
    "skia",
    "copperplate",
    "chalkboard",
    "marker felt",
    "papyrus",
    "american typewriter",
    "apple chancery",
    "chalkduster",
    "noteworthy",
    "phosphate",
    "trattatello",
    "brush script mt",
    "snell roundhand",
    "savoye let",
    "signpainter",
    "stereo gothic",
    "herculanum",
    "luminari",
    "cochin",
    "damase",
    "charcoal",
    "al bayan",
    "hoefler text",
    "apple sd gothic neo",
    "applegothic",
    "applemyungjo",
    // Linux 侧真族（宿主对照；不参与 Windows 档的声称）
    "dejavu sans",
    "dejavu serif",
    "liberation sans",
    "liberation serif",
    "nimbus sans",
    "nimbus roman",
    "p052",
    "c059",
    "urw bookman",
    "cantarell",
    "ubuntu",
    "freesans",
    "freeserif",
    "noto sans",
    "noto serif",
];

/// `SymbolOnlyFamilies`：没有拉丁字形的图标 / 符号 / emoji 族（无条件砍）。
pub const SYMBOL_ONLY_FAMILIES: &[&str] = &[
    "marlett",
    "webdings",
    "wingdings",
    "wingdings 2",
    "wingdings 3",
    "symbol",
    "segoe mdl2 assets",
    "segoe ui symbol",
    "segoe ui emoji",
    "segoe fluent icons",
    "apple symbols",
    "apple color emoji",
    "noto color emoji",
    "emoji",
    "dingbats",
    "zapf dingbats",
];

/// `CanonicalOrder`：同档并列时的次级优先序（越小越优先留）。
pub const CANONICAL_ORDER: &[&str] = &[
    "arial",
    "helvetica",
    "segoe ui",
    "times new roman",
    "times",
    "georgia",
    "verdana",
    "courier new",
    "courier",
    "tahoma",
    "calibri",
    "cambria",
    "impact",
    "trebuchet ms",
    "consolas",
    "palatino linotype",
    "constantia",
    "franklin gothic medium",
    "microsoft yahei",
    "simsun",
    "ms gothic",
    "yu gothic",
    "malgun gothic",
    "dejavu sans",
    "liberation sans",
    "liberation serif",
    "liberation mono",
    "dejavu sans mono",
];

/// `fontTableJS`：`{'a':1,'b':1}`（单引号转义、跳过控制字符）。
#[must_use]
pub fn font_table_js(names: &[&str]) -> String {
    let mut b = String::with_capacity(names.len() * 12);
    b.push('{');
    for (i, n) in names.iter().enumerate() {
        if i > 0 {
            b.push(',');
        }
        b.push('\'');
        for c in n.chars() {
            if c == '\'' || c == '\\' {
                b.push('\\');
            }
            if (c as u32) < 0x20 {
                continue;
            }
            b.push(c);
        }
        b.push_str("':1");
    }
    b.push('}');
    b
}

/// `CanonicalTableJS`：`{'arial':0,'helvetica':1,...}`（值是序号）。
#[must_use]
pub fn canonical_table_js() -> String {
    let mut b = String::with_capacity(CANONICAL_ORDER.len() * 16);
    b.push('{');
    for (i, n) in CANONICAL_ORDER.iter().enumerate() {
        if i > 0 {
            b.push(',');
        }
        b.push('\'');
        for c in n.chars() {
            if c == '\'' || c == '\\' {
                b.push('\\');
            }
            if (c as u32) < 0x20 {
                continue;
            }
            b.push(c);
        }
        b.push_str("':");
        b.push_str(&i.to_string());
    }
    b.push('}');
    b
}

/// `MonospaceTableJS`。
#[must_use]
pub fn monospace_table_js() -> String {
    font_table_js(MONOSPACE_FAMILIES)
}

/// `SymbolOnlyTableJS`。
#[must_use]
pub fn symbol_only_table_js() -> String {
    font_table_js(SYMBOL_ONLY_FAMILIES)
}

/// `ProportionalTableJS`。
#[must_use]
pub fn proportional_table_js() -> String {
    font_table_js(PROPORTIONAL_FAMILIES)
}

/// `FontProbeJS`：把四张表填进骨架。
#[must_use]
pub fn font_probe_js() -> String {
    let mut out = String::with_capacity(FONT_PROBE_TEMPLATE.len() + 4096);
    out.push_str(FONT_PROBE_TEMPLATE);
    for (key, val) in [
        ("@@NXTABLE_MONO@@", monospace_table_js()),
        ("@@NXTABLE_PROP@@", proportional_table_js()),
        ("@@NXTABLE_CANON@@", canonical_table_js()),
        ("@@NXTABLE_SYMBOL@@", symbol_only_table_js()),
    ] {
        if let Some(pos) = out.find(key) {
            // 只用 `replace_range` 替换第一处（与 Go strings.Replace(..., 1) 一致）。
            out.replace_range(pos..pos + key.len(), &val);
        }
    }
    out
}

/// `lowerASCII`：只把 ASCII 大写字母降为小写（Unicode 原样）。
#[must_use]
pub fn lower_ascii(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect()
}
