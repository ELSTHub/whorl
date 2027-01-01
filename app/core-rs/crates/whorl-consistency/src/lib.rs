//! 「四线自洽」的最后一条线：出口 ↔ 时区 ↔ 语言（Go `internal/consistency`）。
//!
//! 只有两个入口：`align`（把代理出口时区接到窗口，尊重 `timezone_manual` 与
//! `auto_timezone_from_proxy` 两个用户意图）与 `summarize`（只读摘要，不阻断）。
//! 两者都不做网络：数据全部来自已经归一到 `Proxy` 上的检测结果。

use serde::{Deserialize, Serialize};
use whorl_model::{Proxy, Window};

mod audit;
mod persona;
mod preset;
mod similarity;

pub use audit::{AuditContext, AuditFinding, AuditSeverity, ConsistencyAuditReport, audit_window};
pub use persona::{PersonaBaseline, PersonaHardware, PersonaObservation, PersonaScreen};
pub use preset::{HIGH_RISK_WINDOWS_PRESET, HighRiskPreset, apply_high_risk_windows_preset};
pub use similarity::{
    DEFAULT_SIMILARITY_THRESHOLD, FingerprintSimilarityReport, PairSimilarity,
    check_window_similarity, check_window_similarity_with_explain,
};

/// 一次对齐做了什么（也描述「为什么什么都没做」）。响应契约的一部分。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AlignResult {
    /// 这次真的写了 `w.timezone`（唯一判据）。
    #[serde(default)]
    pub applied: bool,
    /// 代理出口时区（`Proxy.timezone`），空串 = 还没检测过。
    #[serde(
        default,
        rename = "proxyTimezone",
        skip_serializing_if = "String::is_empty"
    )]
    pub proxy_timezone: String,
    /// 对齐前的窗口时区，只在 `applied` 时有意义。
    #[serde(
        default,
        rename = "oldTimezone",
        skip_serializing_if = "String::is_empty"
    )]
    pub old_timezone: String,
    /// 对齐后的窗口时区。
    #[serde(
        default,
        rename = "newTimezone",
        skip_serializing_if = "String::is_empty"
    )]
    pub new_timezone: String,
    /// **对齐之后**仍然「窗口 ≠ 出口」这一事实。
    #[serde(default, rename = "timezoneMismatch")]
    pub timezone_mismatch: bool,
    /// 重配前的语言。
    #[serde(
        default,
        rename = "oldLocale",
        skip_serializing_if = "String::is_empty"
    )]
    pub old_locale: String,
    /// 重配后的语言。
    #[serde(
        default,
        rename = "newLocale",
        skip_serializing_if = "String::is_empty"
    )]
    pub new_locale: String,
    /// 语言被重配过。
    #[serde(default, rename = "localeRepaired")]
    pub locale_repaired: bool,
    /// 人话原因：为什么没对齐（未检测 / 用户显式 / 已对齐 / 已关闭）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// 时区是否是合法 IANA 名：统一走 `whorl_model::valid_iana_timezone`，
/// 额外排除 `Local`（它依赖宿主本地时区，不是确定 IANA 名）。
fn valid_location(tz: &str) -> bool {
    tz != "Local" && whorl_model::valid_iana_timezone(tz)
}

/// `valid_location` 的公开入口：供 risk-check 在覆盖手工时区前校验出口时区。
#[must_use]
pub fn is_valid_timezone(tz: &str) -> bool {
    valid_location(tz)
}

/// 把代理出口时区接到窗口上，并按需重配语言。
#[must_use]
pub fn align(w: &mut Window, p: Option<&Proxy>) -> AlignResult {
    let mut res = AlignResult::default();
    let Some(p) = p else {
        res.note = "窗口没有绑定代理，时区保持窗口声明值".to_string();
        return res;
    };
    let raw_tz = p.timezone.trim();
    res.proxy_timezone = raw_tz.to_string();
    if raw_tz.is_empty() {
        res.note =
            "代理尚未检测（timezone 为空）；先 POST /proxies/{id}/check 或等下一次 open 的探测"
                .to_string();
        return res;
    }
    if !valid_location(raw_tz) {
        res.note = format!(
            "代理返回的时区 {raw_tz} 不是合法 IANA 名，拒绝写入窗口（保持 {}）",
            w.timezone
        );
        return res;
    }
    let canon_tz = whorl_fpgen::canonical_timezone_name(raw_tz);
    let tz = canon_tz.as_str();
    res.proxy_timezone = canon_tz.clone();
    if !w.auto_timezone_on() {
        repair_locale(w, &w.timezone.clone(), &mut res);
        res.timezone_mismatch = w.timezone != tz;
        res.note = "autoTimezoneFromProxy=false：按用户意愿保留窗口时区".to_string();
        return res;
    }
    if w.timezone_manual {
        repair_locale(w, &w.timezone.clone(), &mut res);
        res.timezone_mismatch = w.timezone != tz;
        res.note = if res.timezone_mismatch {
            "窗口时区是显式设置（timezoneManual=true），不覆盖；如需自动对齐请提交一次 {\"timezone\":\"\"} 取消手工值".to_string()
        } else {
            "窗口时区是显式设置，且与出口一致".to_string()
        };
        return res;
    }
    if w.timezone == tz {
        repair_locale(w, tz, &mut res);
        res.note = "窗口时区已等于出口时区，无需改动".to_string();
        return res;
    }
    res.old_timezone = w.timezone.clone();
    w.timezone = tz.to_string();
    res.new_timezone = tz.to_string();
    res.applied = true;
    res.timezone_mismatch = false;
    repair_locale(w, tz, &mut res);
    if res.note.is_empty() {
        res.note = "窗口时区已按代理出口自动对齐".to_string();
    }
    res
}

/// 保证 `(locale, tz)` 仍在真值表里：非手工锁定的语言在不合法时换成该时区第一顺位语言；表未覆盖时不动。
fn repair_locale(w: &mut Window, tz: &str, res: &mut AlignResult) {
    if w.language_manual {
        return;
    }
    if !w.language_view.is_empty() && whorl_fpgen::locale_allowed_for_timezone(&w.language_view, tz)
    {
        return;
    }
    let cands = whorl_fpgen::expected_locales_for(tz);
    if cands.is_empty() {
        if res.note.is_empty() {
            res.note = format!("时区 {tz} 不在语言真值表覆盖范围内，语言保持不变");
        }
        return;
    }
    res.old_locale = w.language_view.clone();
    w.language_view = cands[0].clone();
    res.new_locale = w.language_view.clone();
    res.locale_repaired = true;
}

/// 只读摘要：出口 / 时区 / 语言三线的现状与问题清单。不阻断任何动作。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Summary {
    #[serde(default, rename = "exitIp")]
    pub exit_ip: String,
    #[serde(default, rename = "proxyCountry")]
    pub proxy_country: String,
    #[serde(default, rename = "proxyTimezone")]
    pub proxy_timezone: String,
    #[serde(default, rename = "windowTimezone")]
    pub window_timezone: String,
    #[serde(default, rename = "windowLocale")]
    pub window_locale: String,
    #[serde(default, rename = "timezoneAligned")]
    pub timezone_aligned: bool,
    #[serde(default, rename = "localeAllowed")]
    pub locale_allowed: bool,
    #[serde(default)]
    pub issues: Vec<String>,
}

/// 计算某窗口相对其代理的自洽摘要。
#[must_use]
pub fn summarize(w: &Window, p: Option<&Proxy>) -> Summary {
    let mut s = Summary {
        window_timezone: w.timezone.clone(),
        window_locale: w.language_view.clone(),
        issues: Vec::new(),
        ..Summary::default()
    };
    let Some(p) = p else {
        s.timezone_aligned = true;
        s.locale_allowed = w.language_view.is_empty()
            || whorl_fpgen::locale_allowed_for_timezone(&w.language_view, &w.timezone);
        s.issues
            .push("窗口未绑定代理：出口线不参与自洽判定".to_string());
        if !s.locale_allowed {
            s.issues.push(format!(
                "语言 {} 不在时区 {} 的常见语言内",
                w.language_view, w.timezone
            ));
        }
        return s;
    };
    s.exit_ip = p.exit_ip.clone();
    s.proxy_country = p.country.clone();
    s.proxy_timezone = p.timezone.trim().to_string();
    if s.proxy_timezone.is_empty() {
        s.issues
            .push("代理尚未检测（exitIp/timezone 为空）".to_string());
        s.timezone_aligned = false;
    } else {
        s.timezone_aligned = w.timezone == s.proxy_timezone;
        if !s.timezone_aligned {
            s.issues.push(format!(
                "窗口时区 {} ≠ 出口时区 {}",
                w.timezone, s.proxy_timezone
            ));
        }
    }
    if w.language_view.is_empty() {
        s.locale_allowed = false;
        s.issues.push("窗口语言为空".to_string());
    } else {
        s.locale_allowed = whorl_fpgen::locale_allowed_for_timezone(&w.language_view, &w.timezone);
        if !s.locale_allowed {
            let cands = whorl_fpgen::expected_locales_for(&w.timezone);
            if cands.is_empty() {
                s.issues.push(format!(
                    "时区 {} 不在语言真值表覆盖范围内（known-gaps：表未收录），语言无法判定",
                    w.timezone
                ));
            } else {
                s.issues.push(format!(
                    "语言 {} 不在时区 {} 的常见语言内（应为 {}）",
                    w.language_view,
                    w.timezone,
                    cands.join("/")
                ));
            }
        }
    }
    if !s.proxy_timezone.is_empty() && w.timezone != s.proxy_timezone && !w.auto_timezone_on() {
        s.issues
            .push("autoTimezoneFromProxy=false：用户已显式关闭自动对齐".to_string());
    }
    if !s.proxy_timezone.is_empty() && w.timezone != s.proxy_timezone && w.timezone_manual {
        s.issues
            .push("timezoneManual=true：时区是用户显式值，自动对齐按设计不覆盖".to_string());
    }
    s
}

/// Go 的 `Summarize(w, p)` 是带指针的；Rust 侧用 `Option<&Proxy>` 表达 nil。
pub use align as align_window;
