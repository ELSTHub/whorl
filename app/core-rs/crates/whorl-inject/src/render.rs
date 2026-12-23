//! 模板装配（Go `inject.go` 的 `scriptTemplate` / `renderScript` / `fonts.go` / `fonttables.go`）。
//!
//! 大段 JS 原样存放在 `templates/*.js`（由 Go 源码的原始字符串逐字节抽出），Rust 只做
//! 占位符替换与四张族名表的生成 —— 生成的脚本与 Go 逐字节一致。

use crate::backend::{Fingerprint, Window};
use crate::config::{InjectConfig, config_for};
use crate::marker::normalize_source_tag;

/// 主模板（Go `scriptTemplate`）。
pub const SCRIPT_TEMPLATE: &str = include_str!("../templates/script.js");
/// `patchSpeechJS`。
pub const PATCH_SPEECH_JS: &str = include_str!("../templates/patch_speech.js");
/// `patchWebGPUJS`。
pub const PATCH_WEBGPU_JS: &str = include_str!("../templates/patch_webgpu.js");
/// `patchFontsJS`。
pub const PATCH_FONTS_JS: &str = include_str!("../templates/patch_fonts.js");
/// `patchGeoJS`。
pub const PATCH_GEO_JS: &str = include_str!("../templates/patch_geo.js");
/// `patchStorageJS`。
pub const PATCH_STORAGE_JS: &str = include_str!("../templates/patch_storage.js");
/// `patchTouchJS`。
pub const PATCH_TOUCH_JS: &str = include_str!("../templates/patch_touch.js");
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

/// 拼出 `fontsJS = FontProbeJS() + "\n" + patchFontsJS`。
#[must_use]
fn fonts_js() -> String {
    let mut s = font_probe_js();
    s.push('\n');
    s.push_str(PATCH_FONTS_JS);
    s
}

/// 对 `out` 中的第一个 `key` 做一次替换（Go `strings.Replace(out, key, val, 1)`）。
fn replace_first(out: &mut String, key: &str, val: &str) {
    if let Some(pos) = out.find(key) {
        out.replace_range(pos..pos + key.len(), val);
    }
}

/// Go `renderScript(cfgJSON, sourceTag)`：把配置 JSON 与各段补丁填进模板。
#[must_use]
pub fn render_script(cfg_json: &str, source_tag: &str) -> String {
    let mut out = SCRIPT_TEMPLATE.to_string();
    let tag = normalize_source_tag(source_tag);
    let fonts = fonts_js();
    let repl: [(&str, &str); 8] = [
        ("@@NXCFG@@", cfg_json),
        ("@@NXSPEECH@@", PATCH_SPEECH_JS),
        ("@@NXWEBGPU@@", PATCH_WEBGPU_JS),
        ("@@NXFONTS@@", fonts.as_str()),
        ("@@NXTOUCH@@", PATCH_TOUCH_JS),
        ("@@NXGEO@@", PATCH_GEO_JS),
        ("@@NXSTORAGE@@", PATCH_STORAGE_JS),
        ("@@NXSRC@@", tag.as_str()),
    ];
    for (key, val) in repl {
        replace_first(&mut out, key, val);
    }
    out
}

/// `render_with_marker(cfg, marker, source_tag, session_salt)`：
///
/// 把三处随机值钉死（`marker_key` / `source_tag` / `session_salt`），序列化配置后
/// 走与 Go `ScriptForGeo` 完全相同的 `renderScript(json.Marshal(cfg), cfg.SourceTag)`。
/// 返回 `(脚本, 实际采用的配置)`；配置里的 `source_tag` 也按 `validSourceTag` 规范化。
#[must_use]
pub fn render_with_marker(
    cfg: &InjectConfig,
    marker: &str,
    source_tag: &str,
    session_salt: u32,
) -> (String, InjectConfig) {
    let mut c = cfg.clone();
    c.marker_key = marker.to_string();
    c.source_tag = normalize_source_tag(source_tag);
    c.session_salt = session_salt;
    let raw = c.to_json().unwrap_or_else(|| "{}".to_string());
    let js = render_script(&raw, &c.source_tag);
    (js, c)
}

/// 从 `Window + Fingerprint` 直接生成确定性脚本：三处随机值（`marker` / `source_tag` /
/// `session_salt`）全部由调用方钉死，时区偏移用显式 `now`（unix 秒）。
///
/// `marker` 为空时现场生成一个（`_nx` + 12 hex）；`source_tag` 非法时按 Go 的兜底换成
/// `nxsrc-deadbeef`；`session_salt` 原样写入（`canvasRandomSwitch=false` 时应传 0）。
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn script_for_pinned(
    w: &Window,
    fp: &Fingerprint,
    proxy_exit_ip: &str,
    geo: crate::config::GeoPoint,
    now: i64,
    marker: &str,
    source_tag: &str,
    session_salt: u32,
) -> (String, InjectConfig) {
    let cfg = crate::config::config_for_geo(w, fp, proxy_exit_ip, geo, now);
    let marker = if marker.is_empty() {
        crate::config::new_marker_key()
    } else {
        marker.to_string()
    };
    render_with_marker(&cfg, &marker, source_tag, session_salt)
}
/// Go `ScriptForGeo(p, fp, proxyExitIP, geo)`：真实时钟 + 随机值。
#[must_use]
pub fn script_for_geo(
    w: &Window,
    fp: &Fingerprint,
    proxy_exit_ip: &str,
    geo: crate::config::GeoPoint,
) -> String {
    let cfg = crate::config::build_config_with_geo(w, fp, proxy_exit_ip, geo);
    let raw = cfg.to_json().unwrap_or_else(|| "{}".to_string());
    render_script(&raw, &cfg.source_tag)
}

/// Go `ScriptFor(p, fp, proxyExitIP)`。
#[must_use]
pub fn script_for(w: &Window, fp: &Fingerprint, proxy_exit_ip: &str) -> String {
    script_for_geo(w, fp, proxy_exit_ip, crate::config::GeoPoint::default())
}

/// Go `ScriptForFor`（保留短名的别名）。
#[must_use]
pub fn script_for_for(w: &Window, fp: &Fingerprint, proxy_exit_ip: &str) -> String {
    script_for(w, fp, proxy_exit_ip)
}

/// Go `Script(p)`。
#[must_use]
pub fn script(w: &Window) -> String {
    script_for(w, &crate::backend::from_window(w), "")
}

/// Go `Scripts(p)`：`{"all": Script(p)}`。
#[must_use]
pub fn scripts(w: &Window) -> std::collections::BTreeMap<String, String> {
    let mut m = std::collections::BTreeMap::new();
    m.insert("all".to_string(), script(w));
    m
}

/// Go `Preview(p, fp)`：人类可读摘要（CLI `inject` 子命令先打印它）。
#[must_use]
pub fn preview(w: &Window, fp: &Fingerprint) -> String {
    use std::fmt::Write as _;
    let cfg = config_for(w, fp, 0);
    let mut b = String::new();
    let _ = writeln!(
        b,
        "platform={} ua={}",
        cfg.platform,
        truncate(&cfg.user_agent, 70)
    );
    let _ = writeln!(
        b,
        "screen={}x{}@{} avail={}x{} colorDepth={}",
        cfg.screen_width,
        cfg.screen_height,
        rust_g(cfg.device_pixel_ratio),
        cfg.avail_width,
        cfg.avail_height,
        cfg.color_depth
    );
    let _ = writeln!(
        b,
        "hwc={} mem={} langs=[{}] tz={}(offset={})",
        cfg.hardware_concurrency,
        cfg.device_memory,
        cfg.languages.join(" "),
        cfg.timezone,
        cfg.timezone_offset
    );
    let _ = writeln!(
        b,
        "gpu={} | {}",
        cfg.gpu_vendor,
        truncate(&cfg.gpu_renderer, 70)
    );
    let _ = writeln!(
        b,
        "seeds canvas={} audio={} rects={} noise={} webrtc={}",
        cfg.canvas_seed, cfg.audio_seed, cfg.rects_seed, cfg.canvas_noise, cfg.web_rtc_mode
    );
    let _ = writeln!(
        b,
        "fonts={} speechVoices={}",
        cfg.fonts.len(),
        cfg.speech_voices.len()
    );
    if cfg.storage_estimate_on {
        let _ = writeln!(
            b,
            "storage quota={}MB usage={}MB",
            cfg.storage_quota_bytes / (1024 * 1024),
            cfg.storage_usage_bytes / (1024 * 1024)
        );
    }
    b
}

/// Go `%g` 对 float64 的默认格式：指数 < -4 或 >= 精度（最短表示时按最短位数）…
/// Preview 只用于 `DevicePixelRatio`：Go `%g` 在指数 ≥ 6 或 < -4 时用科学计数，并去掉
/// 指数前导零；这里复用 `gofmt` 的定点最短 + 大/小指数规则。
fn rust_g(v: f64) -> String {
    crate::gofmt::format_float_go(v)
}

fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    // Go 的 `s[:n]` 按字节切（这里按 UTF-8 字符边界取不超过 n 字节的前缀，避免 panic；
    // UA/GPU 串是纯 ASCII，两者结果相同）。
    let mut end = n;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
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
