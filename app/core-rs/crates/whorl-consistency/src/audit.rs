//! 全链路启动前指纹自洽审计引擎（`audit_window` / `ConsistencyAuditReport`）。
//!
//! 在既有 [`crate::summarize`]（出口 IP ↔ 时区 ↔ 语言）基础上，统一覆盖：
//! 1. **Exit IP ↔ Timezone ↔ Locale**：代理未检测、时区不匹配、语言不在时区真值表。
//! 2. **Geolocation ↔ Timezone ↔ Exit IP**：经纬度推算太阳时区偏移与 IANA 时区偏移的合理性校验。
//! 3. **Locale ↔ Fonts & Speech Voices**：自定义字体/语音列表是否覆盖目标语言文字体系（CJK / 西里尔 / 阿拉伯等）。
//! 4. **Kernel Ignored Fields & `--apostate-profile` 互斥**：`aliasmode-chromium` 忽略字段与宿主设备模式互斥提示。
//! 5. **Headful Screen / DPI Risk**：有头模式 CSS `@media (device-width)` / Windows DPI 泄漏风险。
//! 6. **Anti-Tampering Risk**：`--fingerprint-noise` 对 `measureText()` 线性的影响、非宿主 GPU 的 WebGL/WebGPU 差异、WebRTC 真实 IP 泄漏风险。

use std::str::FromStr;

use chrono::{NaiveDate, Offset, TimeZone};
use serde::{Deserialize, Serialize};
use whorl_model::{Proxy, Window, location, webrtc};

use crate::{Summary, summarize};

/// 审计发现严重级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditSeverity {
    /// 阻断级矛盾（开启严格门禁 `strict_consistency_gate` 时会拒绝启动）。
    Error,
    /// 高风险配置或潜在一致性漂移（提示但不阻断默认启动）。
    Warning,
    /// 信息性提示（帮助了解当前运行假设与权衡）。
    Info,
}

impl AuditSeverity {
    /// 小写字符串标识。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

/// 单条结构化审计发现。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditFinding {
    pub severity: AuditSeverity,
    pub dimension: String,
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suggested_fix: String,
}

/// 启动前审计的可选环境上下文（无网络 IO，全部由调用方提供已有观测值）。
#[derive(Debug, Clone, Default)]
pub struct AuditContext {
    /// 可选：有头模式宿主显示器几何 `(actual_width, actual_height, known)`。
    pub headful_display: Option<(i64, i64, bool)>,
    /// 可选：自定义或观测到的语音合成列表（为空时不做自定义语音缺失告警）。
    pub custom_speech_voices: Vec<String>,
    /// 可选：代理出口探测得到的坐标 `(latitude, longitude)`（用于 `location=autoIpMatch` 预检）。
    pub exit_coords: Option<(f64, f64)>,
    /// 是否面向高风控抗篡改目标站点（如 Google / Outlook）；开启时将噪声与非宿主 GPU 风险升级为 Warning。
    pub high_risk_target: bool,
}

/// 全链路自洽审计报告。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsistencyAuditReport {
    pub summary: Summary,
    pub findings: Vec<AuditFinding>,
    pub passed: bool,
    pub error_count: usize,
    pub warning_count: usize,
    pub info_count: usize,
}

impl ConsistencyAuditReport {
    /// 是否存在阻断级 `Error` 发现。
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.error_count > 0
    }

    /// 返回全部阻断级 `Error` 发现。
    #[must_use]
    pub fn blocking_findings(&self) -> Vec<&AuditFinding> {
        self.findings
            .iter()
            .filter(|f| f.severity == AuditSeverity::Error)
            .collect()
    }

    /// 生成面向用户与调用方的结构化阻断错误文案。
    #[must_use]
    pub fn format_blocking_error(&self) -> String {
        let blockers = self.blocking_findings();
        if blockers.is_empty() {
            return String::new();
        }
        let mut lines = Vec::with_capacity(blockers.len() + 1);
        lines.push(format!(
            "严格一致性门禁拒绝启动：发现 {} 项阻断级自洽错误：",
            blockers.len()
        ));
        for (idx, f) in blockers.iter().enumerate() {
            if f.suggested_fix.is_empty() {
                lines.push(format!(
                    "  {}. [{}] {}（{}）",
                    idx + 1,
                    f.dimension,
                    f.message,
                    f.code
                ));
            } else {
                lines.push(format!(
                    "  {}. [{}] {}（{}）；建议修复：{}",
                    idx + 1,
                    f.dimension,
                    f.message,
                    f.code,
                    f.suggested_fix
                ));
            }
        }
        lines.join("\n")
    }
}

/// 经度太阳偏移与 IANA 时区偏移的最大允许误差（小时）：
/// - `> 4.5h` 判为 `Error`（例如纽约经度配东京时区，跨洲不可信）
/// - `> 3.5h` 判为 `Warning`（兼顾中国西疆/西班牙等大跨度合法政治时区）
const GEO_TZ_ERROR_HOURS: f64 = 4.5;
const GEO_TZ_WARN_HOURS: f64 = 3.5;

/// 对窗口执行全链路启动前自洽审计（纯计算，不发起网络请求）。
#[must_use]
pub fn audit_window(
    w: &Window,
    proxy: Option<&Proxy>,
    ctx: &AuditContext,
) -> ConsistencyAuditReport {
    let summary = summarize(w, proxy);
    let mut findings = Vec::new();
    let fp = whorl_fpgen::from_window(w);

    audit_exit_timezone_locale(w, proxy, &summary, &mut findings);
    audit_geolocation_timezone(w, proxy, &fp, ctx, &mut findings);
    audit_locale_fonts_and_voices(w, &fp, ctx, &mut findings);
    audit_kernel_flags(w, &mut findings);
    audit_headful_screen(w, &fp, ctx, &mut findings);
    audit_anti_tampering(w, ctx, &mut findings);

    let error_count = findings
        .iter()
        .filter(|f| f.severity == AuditSeverity::Error)
        .count();
    let warning_count = findings
        .iter()
        .filter(|f| f.severity == AuditSeverity::Warning)
        .count();
    let info_count = findings
        .iter()
        .filter(|f| f.severity == AuditSeverity::Info)
        .count();

    ConsistencyAuditReport {
        summary,
        findings,
        passed: error_count == 0,
        error_count,
        warning_count,
        info_count,
    }
}

fn push_finding(
    out: &mut Vec<AuditFinding>,
    severity: AuditSeverity,
    dimension: &str,
    code: &str,
    message: impl Into<String>,
    suggested_fix: impl Into<String>,
) {
    out.push(AuditFinding {
        severity,
        dimension: dimension.to_string(),
        code: code.to_string(),
        message: message.into(),
        suggested_fix: suggested_fix.into(),
    });
}

/// 1. 出口 IP ↔ 时区 ↔ 语言。
fn audit_exit_timezone_locale(
    w: &Window,
    proxy: Option<&Proxy>,
    summary: &Summary,
    out: &mut Vec<AuditFinding>,
) {
    const DIM: &str = "exit_timezone_locale";

    match proxy {
        None => {
            push_finding(
                out,
                AuditSeverity::Info,
                DIM,
                "no_proxy_bound",
                "窗口未绑定代理：出口 IP 线不参与自洽判定",
                "如需独立出口隔离，请为窗口绑定代理并在启动前启用自动时区对齐",
            );
        }
        Some(_) => {
            if summary.proxy_timezone.is_empty() {
                push_finding(
                    out,
                    AuditSeverity::Warning,
                    DIM,
                    "proxy_unchecked",
                    "绑定代理尚未检测出口时区（exitIp/timezone 为空）",
                    "请先检测代理（POST /proxies/{id}/check）或保持 preopen_locale_align=true 让启动前实时探测对齐",
                );
            } else if !summary.timezone_aligned {
                let reason = if !w.auto_timezone_on() {
                    "（autoTimezoneFromProxy=false）"
                } else if w.timezone_manual {
                    "（timezoneManual=true）"
                } else {
                    ""
                };
                push_finding(
                    out,
                    AuditSeverity::Error,
                    DIM,
                    "timezone_mismatch",
                    format!(
                        "窗口时区 {} 与代理出口时区 {} 不一致{reason}",
                        w.timezone, summary.proxy_timezone
                    ),
                    "开启 autoTimezoneFromProxy=true 并清空手工时区锁定，或将窗口时区改为代理出口时区",
                );
            }
        }
    }

    if w.language_view.is_empty() {
        push_finding(
            out,
            AuditSeverity::Warning,
            DIM,
            "locale_empty",
            "窗口语言（languageView）为空",
            "设置与目标时区匹配的语言（如 en-US / zh-CN）或重新执行 consistency::align",
        );
    } else if !summary.locale_allowed {
        let cands = whorl_fpgen::expected_locales_for(&w.timezone);
        if cands.is_empty() {
            push_finding(
                out,
                AuditSeverity::Info,
                DIM,
                "timezone_not_in_locale_table",
                format!(
                    "时区 {} 不在语言真值表覆盖范围内，无法判定语言 {} 是否自洽",
                    w.timezone, w.language_view
                ),
                "确认该时区与所选语言符合真实地区习惯",
            );
        } else {
            push_finding(
                out,
                AuditSeverity::Error,
                DIM,
                "locale_timezone_mismatch",
                format!(
                    "窗口语言 {} 不在时区 {} 的常见语言集合内（期望：{}）",
                    w.language_view,
                    w.timezone,
                    cands.join("/")
                ),
                format!(
                    "将 languageView 调整为 {} 之一，或取消 languageManual 由系统自动对齐",
                    cands.join("/")
                ),
            );
        }
    }
}

/// 2. 地理位置坐标 ↔ 时区 ↔ 出口 IP。
fn audit_geolocation_timezone(
    w: &Window,
    proxy: Option<&Proxy>,
    fp: &whorl_fpgen::Fingerprint,
    ctx: &AuditContext,
    out: &mut Vec<AuditFinding>,
) {
    const DIM: &str = "geolocation_timezone";

    if let Some(raw_point) = w.geolocation_override
        && !location::valid_coordinates(raw_point)
    {
        push_finding(
            out,
            AuditSeverity::Error,
            DIM,
            "geolocation_invalid",
            format!(
                "geolocationOverride 坐标无效：[{}, {}]（合法范围：纬度 -90..=90，经度 -180..=180）",
                raw_point[0], raw_point[1]
            ),
            "提供有效经纬度坐标，或改用 location=autoIpMatch 自动对齐代理出口坐标",
        );
        return;
    }

    let coords = location::launch_geolocation(w, proxy.is_some(), ctx.exit_coords);
    let Some([lat, lon]) = coords else {
        if w.location == location::AUTO_IP && proxy.is_some() {
            push_finding(
                out,
                AuditSeverity::Info,
                DIM,
                "geolocation_pending_probe",
                "location=autoIpMatch 尚未注入出口坐标，将在启动前出口探测阶段按代理 IP 自动填充",
                "保持 preopen_locale_align=true 并确保代理出口探测可达",
            );
        }
        return;
    };

    let effective_tz = if !w.timezone.trim().is_empty() {
        w.timezone.trim()
    } else {
        fp.timezone.trim()
    };
    if effective_tz.is_empty() {
        return;
    }
    let canon_tz = whorl_fpgen::canonical_timezone_name(effective_tz);
    let Ok(tz) = chrono_tz::Tz::from_str(&canon_tz) else {
        push_finding(
            out,
            AuditSeverity::Error,
            DIM,
            "timezone_invalid",
            format!(
                "窗口时区 {effective_tz} 不是合法 IANA 时区，无法与坐标 [{lat:.4}, {lon:.4}] 比对"
            ),
            "将 timezone 修改为合法 IANA 时区名（如 America/New_York、Asia/Tokyo）",
        );
        return;
    };

    let min_diff_hours = min_solar_timezone_diff_hours(lon, tz);
    let solar_offset = lon / 15.0;
    let (winter_h, summer_h) = tz_seasonal_offset_hours(tz);

    if min_diff_hours > GEO_TZ_ERROR_HOURS {
        push_finding(
            out,
            AuditSeverity::Error,
            DIM,
            "geolocation_timezone_offset_mismatch",
            format!(
                "地理坐标 [{lat:.4}, {lon:.4}] 对应太阳时区约为 UTC{solar_offset:+.1}，与声明时区 {canon_tz}（UTC{winter_h:+.1} / UTC{summer_h:+.1}）偏差达 {min_diff_hours:.1} 小时"
            ),
            "使用 location=autoIpMatch 自动对齐代理出口坐标，或修正 geolocationOverride / timezone 使两者属于同一地区",
        );
    } else if min_diff_hours > GEO_TZ_WARN_HOURS {
        push_finding(
            out,
            AuditSeverity::Warning,
            DIM,
            "geolocation_timezone_offset_drift",
            format!(
                "地理坐标 [{lat:.4}, {lon:.4}]（太阳偏移约 UTC{solar_offset:+.1}）与时区 {canon_tz}（UTC{winter_h:+.1} / UTC{summer_h:+.1}）偏差较大（{min_diff_hours:.1} 小时）"
            ),
            "核对经纬度是否与代理出口城市和时区匹配",
        );
    }
}

fn tz_seasonal_offset_hours(tz: chrono_tz::Tz) -> (f64, f64) {
    let jan = NaiveDate::from_ymd_opt(2026, 1, 15)
        .and_then(|d| d.and_hms_opt(12, 0, 0))
        .expect("valid date");
    let jul = NaiveDate::from_ymd_opt(2026, 7, 15)
        .and_then(|d| d.and_hms_opt(12, 0, 0))
        .expect("valid date");
    let jan_h = f64::from(tz.offset_from_utc_datetime(&jan).fix().local_minus_utc()) / 3600.0;
    let jul_h = f64::from(tz.offset_from_utc_datetime(&jul).fix().local_minus_utc()) / 3600.0;
    (jan_h, jul_h)
}

fn circular_hour_diff(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(24.0);
    d.min(24.0 - d)
}

fn min_solar_timezone_diff_hours(lon: f64, tz: chrono_tz::Tz) -> f64 {
    let solar_h = lon / 15.0;
    let (jan_h, jul_h) = tz_seasonal_offset_hours(tz);
    circular_hour_diff(jan_h, solar_h).min(circular_hour_diff(jul_h, solar_h))
}

/// 3. 语言 ↔ 字体列表 & 语音合成列表。
fn audit_locale_fonts_and_voices(
    w: &Window,
    fp: &whorl_fpgen::Fingerprint,
    ctx: &AuditContext,
    out: &mut Vec<AuditFinding>,
) {
    const DIM: &str = "locale_fonts_voices";

    let locale = if !w.language_view.trim().is_empty() {
        w.language_view.trim()
    } else {
        fp.locale.trim()
    };
    if locale.is_empty() {
        return;
    }
    let primary = primary_lang(locale);

    // 自定义本地字体白名单检查：若配置了 allowedLocalFonts，验证是否覆盖目标语言文字体系。
    if !w.allowed_local_fonts.is_empty()
        && let Some((script_label, hints)) = script_font_hints(primary)
    {
        let matched = w
            .allowed_local_fonts
            .iter()
            .any(|font| font_matches_hints(font, hints));
        if !matched {
            push_finding(
                out,
                AuditSeverity::Warning,
                DIM,
                "locale_fonts_mismatch",
                format!(
                    "窗口语言为 {locale}（需要 {script_label} 字体），但自定义 allowedLocalFonts（{} 项）中没有任何匹配该文字体系的字体",
                    w.allowed_local_fonts.len()
                ),
                format!(
                    "在 allowedLocalFonts 中加入至少一种 {script_label} 字体（如 {}），或清空 allowedLocalFonts 使用默认系统字体集",
                    hints
                        .iter()
                        .take(3)
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" / ")
                ),
            );
        }
    }

    // 自定义/观测语音列表检查：若调用方提供了 custom_speech_voices，验证是否包含目标语言语音。
    if !ctx.custom_speech_voices.is_empty() {
        let matched = ctx
            .custom_speech_voices
            .iter()
            .any(|voice| voice_matches_locale(voice, locale, primary));
        if !matched {
            push_finding(
                out,
                AuditSeverity::Warning,
                DIM,
                "locale_voices_mismatch",
                format!(
                    "窗口语言为 {locale}，但配置的 speechSynthesis 语音列表（{} 项）中没有匹配该语言的语音",
                    ctx.custom_speech_voices.len()
                ),
                format!(
                    "确保语音列表包含与 {locale}（主语言 {primary}）对应的系统语音，避免 navigator.languages 与 speechSynthesis.getVoices() 冲突"
                ),
            );
        }
    }
}

fn primary_lang(locale: &str) -> &str {
    locale.split(['-', '_']).next().unwrap_or(locale).trim()
}

fn script_font_hints(primary: &str) -> Option<(&'static str, &'static [&'static str])> {
    match primary.to_ascii_lowercase().as_str() {
        "zh" => Some((
            "中文/CJK",
            &[
                "yahei",
                "simsun",
                "simhei",
                "fangsong",
                "kaiti",
                "nsimsun",
                "mingliu",
                "pmingliu",
                "jhenghei",
                "pingfang",
                "heiti",
                "songti",
                "stheiti",
                "stsong",
                "stkaiti",
                "noto sans cjk",
                "noto serif cjk",
                "noto sans sc",
                "noto sans tc",
                "source han",
                "wenquanyi",
                "dengxian",
                "微软雅黑",
                "宋体",
                "黑体",
                "仿宋",
                "楷体",
                "思源",
            ],
        )),
        "ja" => Some((
            "日文/CJK",
            &[
                "meiryo",
                "yu gothic",
                "yu mincho",
                "yugothic",
                "yumincho",
                "ms gothic",
                "ms pgothic",
                "ms mincho",
                "ms pmincho",
                "hiragino",
                "noto sans jp",
                "noto serif jp",
                "noto sans cjk",
                "source han",
                "biz ud",
                "メイリオ",
                "游ゴシック",
            ],
        )),
        "ko" => Some((
            "韩文/Hangul",
            &[
                "malgun",
                "gulim",
                "dotum",
                "batang",
                "gungsuh",
                "apple sd gothic",
                "applegothic",
                "noto sans kr",
                "noto serif kr",
                "noto sans cjk",
                "source han",
                "nanum",
                "맑은 고딕",
            ],
        )),
        "ru" | "uk" | "bg" | "sr" | "be" | "kk" => Some((
            "西里尔文/Cyrillic",
            &[
                "segoe ui",
                "arial",
                "times new roman",
                "calibri",
                "cambria",
                "tahoma",
                "verdana",
                "consolas",
                "courier new",
                "georgia",
                "trebuchet ms",
                "dejavu",
                "liberation",
                "noto sans",
                "noto serif",
                "pt sans",
                "pt serif",
                "roboto",
                "ubuntu",
                "helvetica",
            ],
        )),
        "ar" | "fa" | "ur" => Some((
            "阿拉伯文/Arabic",
            &[
                "arabic",
                "sakkal majalla",
                "geeza",
                "damascus",
                "baghdad",
                "naskh",
                "amiri",
                "cairo",
                "tahoma",
                "segoe ui",
                "arial",
                "times new roman",
                "courier new",
                "noto sans arabic",
                "noto naskh arabic",
            ],
        )),
        "he" | "iw" => Some((
            "希伯来文/Hebrew",
            &[
                "hebrew",
                "david",
                "miriam",
                "frankruehl",
                "gisha",
                "levenim",
                "narkisim",
                "rod",
                "arial",
                "times new roman",
                "tahoma",
                "segoe ui",
                "noto sans hebrew",
            ],
        )),
        "th" => Some((
            "泰文/Thai",
            &[
                "leelawadee",
                "tahoma",
                "angsana",
                "cordia",
                "browallia",
                "dillenia",
                "eucrosia",
                "freesia",
                "iris",
                "jasmine",
                "kodchiang",
                "lily",
                "thonburi",
                "sukhumvit",
                "noto sans thai",
            ],
        )),
        "hi" | "mr" | "ne" => Some((
            "天城文/Devanagari",
            &[
                "nirmala",
                "mangal",
                "aparajita",
                "kokila",
                "utsaah",
                "devanagari",
                "kohinoor",
                "noto sans devanagari",
            ],
        )),
        _ => None,
    }
}

fn font_matches_hints(font: &str, hints: &[&str]) -> bool {
    let lower = font.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    hints.iter().any(|h| lower.contains(h) || font.contains(h))
}

fn voice_matches_locale(voice: &str, full_locale: &str, primary: &str) -> bool {
    let lower = voice.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    let full_lower = full_locale.to_ascii_lowercase();
    let full_underscore = full_lower.replace('-', "_");
    let primary_lower = primary.to_ascii_lowercase();

    if lower.contains(&full_lower) || lower.contains(&full_underscore) {
        return true;
    }
    // 检查独立的语言代码 token（如 "zh-CN", "ja", "(ru)"）。
    let tokens_match = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == primary_lower);
    if tokens_match {
        return true;
    }
    // 匹配该语言在 Windows / macOS 上的已知语音关键词与语言英文名。
    let keywords: &[&str] = match primary_lower.as_str() {
        "zh" => &[
            "chinese",
            "mandarin",
            "cantonese",
            "huihui",
            "yaoyao",
            "kangkang",
            "yating",
            "hanhan",
            "tracy",
            "danny",
            "ting-ting",
            "tingting",
            "mei-jia",
            "sin-ji",
            "xiaoxiao",
            "yunxi",
        ],
        "ja" => &[
            "japanese", "haruka", "ayumi", "ichiro", "sayaka", "kyoko", "otoya", "nanami",
        ],
        "ko" => &["korean", "heami", "yuna", "sora", "sun-hi", "sunhi"],
        "ru" => &["russian", "irina", "pavel", "milena", "yuri", "svetlana"],
        "uk" => &["ukrainian", "ostap", "lesya", "polina"],
        "ar" => &[
            "arabic", "naayf", "hala", "salma", "maged", "tarik", "laila", "zariyah",
        ],
        "he" | "iw" => &["hebrew", "asaf", "carmit", "hila"],
        "th" => &["thai", "pattara", "kanya", "premwadee"],
        "hi" => &["hindi", "hemant", "kalpana", "lekha", "swara"],
        "en" => &[
            "english",
            "david",
            "zira",
            "mark",
            "hazel",
            "george",
            "susan",
            "catherine",
            "alex",
            "samantha",
            "daniel",
            "karen",
            "moira",
            "aria",
            "jenny",
        ],
        "de" => &[
            "german", "hedda", "katja", "stefan", "michael", "karsten", "anna", "markus",
        ],
        "fr" => &[
            "french", "hortense", "paul", "julie", "thomas", "amelie", "arnaud", "claude",
        ],
        "es" => &[
            "spanish", "helena", "laura", "pablo", "sabina", "paula", "monica", "jorge",
        ],
        "pt" => &[
            "portuguese",
            "maria",
            "helia",
            "luciana",
            "joana",
            "francisca",
        ],
        "it" => &["italian", "elsa", "cosimo", "alice", "luca"],
        "nl" => &["dutch", "frank", "bart", "ellen", "xander"],
        "pl" => &["polish", "paulina", "adam", "zosia"],
        "tr" => &["turkish", "tolga", "yelda"],
        "vi" => &["vietnamese", "linh", "hoaimy", "namminh"],
        "id" => &["indonesian", "andika", "damayanti", "gadis"],
        _ => &[],
    };
    keywords.iter().any(|kw| lower.contains(kw))
}

/// 4. 内核忽略字段与 `--apostate-profile` 互斥检查。
fn audit_kernel_flags(w: &Window, out: &mut Vec<AuditFinding>) {
    const DIM: &str = "kernel_flags";

    for msg in whorl_kernel::ignored_window_fields_for_aliasmode(w) {
        push_finding(
            out,
            AuditSeverity::Warning,
            DIM,
            "kernel_ignored_field",
            msg,
            "移除或对齐被 aliasmode-chromium 忽略的窗口声明，避免预期与实际内核行为不一致",
        );
    }

    if !w.allowed_local_fonts.is_empty() || w.hide_media_devices {
        let mut triggers = Vec::new();
        if !w.allowed_local_fonts.is_empty() {
            triggers.push("allowedLocalFonts");
        }
        if w.hide_media_devices {
            triggers.push("hideMediaDevices");
        }
        push_finding(
            out,
            AuditSeverity::Warning,
            DIM,
            "apostate_profile_mutual_exclusion",
            format!(
                "窗口启用了 {}，内核将切换为宿主设备模式（--apostate-profile），从而丢弃基于种子的硬件核数/内存、虚拟屏幕/DPR、GPU 与 --fingerprint-noise 参数",
                triggers.join(" / ")
            ),
            "若需要完整的种子虚拟指纹隔离，请清空 allowedLocalFonts 并关闭 hideMediaDevices；若刻意使用宿主设备模式，请确认已知该互斥行为",
        );
    }
}

/// 5. 有头屏幕 / Windows DPI CSS 泄漏风险。
fn audit_headful_screen(
    w: &Window,
    fp: &whorl_fpgen::Fingerprint,
    ctx: &AuditContext,
    out: &mut Vec<AuditFinding>,
) {
    const DIM: &str = "headful_screen";

    let Some((actual_w, actual_h, known)) = ctx.headful_display else {
        return;
    };
    let leak = whorl_kernel::evaluate_headful_screen(w, fp, actual_w, actual_h, known);
    if leak.leaks {
        push_finding(
            out,
            AuditSeverity::Warning,
            DIM,
            "headful_screen_css_leak",
            format!(
                "{leak}（Windows 有头模式下若显示器分辨率/DPI 缩放与虚拟屏不一致，CSS @media (device-width) 会暴露真实屏幕）"
            ),
            "将窗口 screenPreset 调整为与宿主物理分辨率/DPI 匹配，或在无头（headless）模式下运行",
        );
    } else if !leak.known {
        push_finding(
            out,
            AuditSeverity::Info,
            DIM,
            "headful_screen_unknown",
            leak.to_string(),
            "确认宿主显示器分辨率与窗口屏幕配置一致，避免 CSS 媒体查询泄漏",
        );
    }
}

/// 6. 抗篡改风险（`--fingerprint-noise` 对 `measureText()` 线性影响、非宿主 GPU WebGL/WebGPU 差异、WebRTC 真实 IP 泄漏）。
fn audit_anti_tampering(w: &Window, ctx: &AuditContext, out: &mut Vec<AuditFinding>) {
    const DIM: &str = "anti_tampering";
    let host_device_mode = !w.allowed_local_fonts.is_empty() || w.hide_media_devices;
    let risk_severity = if ctx.high_risk_target {
        AuditSeverity::Warning
    } else {
        AuditSeverity::Info
    };

    if w.fingerprint_noise && !host_device_mode {
        push_finding(
            out,
            risk_severity,
            DIM,
            "fingerprint_noise_measure_text_risk",
            "已启用 --fingerprint-noise：aliasmode-chromium 159 在噪声开启时会对 Canvas/measureText() 施加非 1/256 px 线性缩放，在 Google / Outlook / FingerprintJS Pro 等高风控站点可能触发 fp-tampering 告警",
            "面向 Google / Outlook 等高风控目标时，建议关闭 fingerprintNoise 或直接套用 high-risk-windows 预设（零篡改模式）",
        );
    }

    if !w.host_gpu && !host_device_mode {
        push_finding(
            out,
            risk_severity,
            DIM,
            "spoofed_gpu_webgpu_parity_risk",
            "当前使用非宿主虚拟 GPU 伪装（hostGpu=false）：WebGL renderer 与 WebGPU adapter/limits 在高风控站点可能出现跨层不一致",
            "面向高风控站点建议开启 hostGpu=true（或套用 high-risk-windows 预设）以保证 WebGL 与 WebGPU 原生一致",
        );
    }

    if w.web_rtc == webrtc::REAL {
        push_finding(
            out,
            AuditSeverity::Warning,
            DIM,
            "webrtc_real_ip_leak_risk",
            "webRtc=webRtcReal 允许 WebRTC 暴露本机/真实公网 IP，可能与代理出口 IP 矛盾",
            "将 webRtc 设为 webRtcProxy（推荐，仅走代理）或 webRtcDisabled",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aligned_windows_window() -> (Window, Proxy) {
        let mut w = whorl_model::defaults::default_window_fingerprint("windows");
        w.seed = 424242;
        let fp = whorl_fpgen::generate("windows", w.seed);
        whorl_fpgen::apply(&mut w, &fp);
        w.timezone = "America/New_York".to_string();
        w.language_view = "en-US".to_string();
        w.host_gpu = true;
        w.fingerprint_noise = false;
        w.canvas_random_switch = false;
        w.web_gl_random_switch = false;
        w.web_rtc = webrtc::PROXY.to_string();
        w.location = location::AUTO_IP.to_string();
        w.geolocation_override = Some([40.7128, -74.0060]); // NYC

        let p = Proxy {
            id: "px-us".to_string(),
            exit_ip: "198.51.100.10".to_string(),
            country: "United States".to_string(),
            timezone: "America/New_York".to_string(),
            ..Proxy::default()
        };
        (w, p)
    }

    #[test]
    fn clean_aligned_window_passes_with_zero_errors() {
        let (w, p) = aligned_windows_window();
        let report = audit_window(&w, Some(&p), &AuditContext::default());
        assert!(report.passed, "findings: {:?}", report.findings);
        assert_eq!(report.error_count, 0);
        assert_eq!(report.warning_count, 0);
    }

    #[test]
    fn geo_timezone_offset_mismatch_flagged_as_error() {
        let (mut w, p) = aligned_windows_window();
        // 东京坐标配纽约时区（UTC-5/-4 vs 太阳偏移 UTC+9.3 → 偏差 ~10h）
        w.geolocation_override = Some([35.6762, 139.6503]);
        let report = audit_window(&w, Some(&p), &AuditContext::default());
        assert!(!report.passed);
        assert!(report.has_errors());
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == "geolocation_timezone_offset_mismatch"
                    && f.severity == AuditSeverity::Error),
            "findings: {:?}",
            report.findings
        );
    }

    #[test]
    fn geo_timezone_allows_large_legitimate_political_zones() {
        // 乌鲁木齐（87.6°E）使用 Asia/Shanghai（UTC+8）属于合法大跨度政治时区，不应误报。
        let (mut w, mut p) = aligned_windows_window();
        w.timezone = "Asia/Shanghai".to_string();
        w.language_view = "zh-CN".to_string();
        w.geolocation_override = Some([43.8256, 87.6168]);
        p.timezone = "Asia/Shanghai".to_string();
        let report = audit_window(&w, Some(&p), &AuditContext::default());
        assert!(report.passed, "findings: {:?}", report.findings);
        assert!(
            !report
                .findings
                .iter()
                .any(|f| f.dimension == "geolocation_timezone"),
            "findings: {:?}",
            report.findings
        );
    }

    #[test]
    fn locale_fonts_and_voices_mismatch_flagged() {
        let (mut w, mut p) = aligned_windows_window();
        w.timezone = "Asia/Shanghai".to_string();
        w.language_view = "zh-CN".to_string();
        w.geolocation_override = Some([31.2304, 121.4737]);
        w.allowed_local_fonts = vec!["Arial".to_string(), "Verdana".to_string()];
        p.timezone = "Asia/Shanghai".to_string();

        let ctx = AuditContext {
            custom_speech_voices: vec!["Microsoft David - English (United States)".to_string()],
            ..AuditContext::default()
        };
        let report = audit_window(&w, Some(&p), &ctx);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == "locale_fonts_mismatch" && f.severity == AuditSeverity::Warning),
            "findings: {:?}",
            report.findings
        );
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == "locale_voices_mismatch"
                    && f.severity == AuditSeverity::Warning),
            "findings: {:?}",
            report.findings
        );
    }

    #[test]
    fn locale_fonts_and_voices_pass_when_script_covered() {
        let (mut w, mut p) = aligned_windows_window();
        w.timezone = "Asia/Tokyo".to_string();
        w.language_view = "ja-JP".to_string();
        w.geolocation_override = Some([35.6762, 139.6503]);
        w.allowed_local_fonts = vec!["Arial".to_string(), "Meiryo".to_string()];
        p.timezone = "Asia/Tokyo".to_string();

        let ctx = AuditContext {
            custom_speech_voices: vec!["Microsoft Haruka - Japanese (Japan)".to_string()],
            ..AuditContext::default()
        };
        let report = audit_window(&w, Some(&p), &ctx);
        assert!(
            !report
                .findings
                .iter()
                .any(|f| f.dimension == "locale_fonts_voices"),
            "findings: {:?}",
            report.findings
        );
    }

    #[test]
    fn apostate_profile_mutual_exclusion_and_ignored_fields_surfaced() {
        let (mut w, p) = aligned_windows_window();
        w.hide_media_devices = true;
        w.user_agent_manual = true;
        w.user_agent = "CustomUA/1.0".to_string();

        let report = audit_window(&w, Some(&p), &AuditContext::default());
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == "apostate_profile_mutual_exclusion"
                    && f.severity == AuditSeverity::Warning),
            "findings: {:?}",
            report.findings
        );
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == "kernel_ignored_field" && f.severity == AuditSeverity::Warning),
            "findings: {:?}",
            report.findings
        );
    }

    #[test]
    fn headful_screen_leak_surfaced_in_audit() {
        let (w, p) = aligned_windows_window();
        let ctx = AuditContext {
            headful_display: Some((1366, 768, true)),
            ..AuditContext::default()
        };
        let report = audit_window(&w, Some(&p), &ctx);
        assert!(
            report.findings.iter().any(
                |f| f.code == "headful_screen_css_leak" && f.severity == AuditSeverity::Warning
            ),
            "findings: {:?}",
            report.findings
        );
    }

    #[test]
    fn anti_tampering_notes_surface_for_noise_and_spoofed_gpu() {
        let (mut w, p) = aligned_windows_window();
        w.fingerprint_noise = true;
        w.canvas_random_switch = true;
        w.host_gpu = false;

        let default_report = audit_window(&w, Some(&p), &AuditContext::default());
        assert!(
            default_report
                .findings
                .iter()
                .any(|f| f.code == "fingerprint_noise_measure_text_risk"
                    && f.severity == AuditSeverity::Info)
        );
        assert!(default_report.findings.iter().any(
            |f| f.code == "spoofed_gpu_webgpu_parity_risk" && f.severity == AuditSeverity::Info
        ));

        let high_risk_report = audit_window(
            &w,
            Some(&p),
            &AuditContext {
                high_risk_target: true,
                ..AuditContext::default()
            },
        );
        assert!(
            high_risk_report
                .findings
                .iter()
                .any(|f| f.code == "fingerprint_noise_measure_text_risk"
                    && f.severity == AuditSeverity::Warning)
        );
        assert!(
            high_risk_report
                .findings
                .iter()
                .any(|f| f.code == "spoofed_gpu_webgpu_parity_risk"
                    && f.severity == AuditSeverity::Warning)
        );
    }

    #[test]
    fn timezone_and_locale_mismatch_produce_blocking_error_message() {
        let (mut w, mut p) = aligned_windows_window();
        p.timezone = "Europe/London".to_string();
        w.language_view = "ja-JP".to_string();
        let report = audit_window(&w, Some(&p), &AuditContext::default());
        assert!(report.has_errors());
        assert_eq!(report.blocking_findings().len(), 2);
        let msg = report.format_blocking_error();
        assert!(msg.contains("timezone_mismatch"));
        assert!(msg.contains("locale_timezone_mismatch"));
    }
}
