//! 第三方检测站实跑套件：对运行中的 whorl 窗口通过 CDP 打开外部检测站，把站点自己的
//! 判读读回并映射成红绿项。
//!
//! 与 `run.rs` 的自写探针互补：probe 回答"我们的期望值有没有落地"，本模块回答
//! "第三方站眼里的结果是什么"。所有判读都来自站点页面自身（`window.Fingerprint` /
//! DOM 卡片 / 表格），不在本 crate 里重新实现检测算法。
//!
//! 站点 DOM 随站点改版可能变化：脚本在结构不匹配时返回 `null`，由调用方重试直到超时；
//! 超时报 `Timeout` 并带站点名，绝不把"读不到"报成"通过"。

use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::cdp::{Client, ClientError};
use crate::report::{Item, Summary, summarize};

/// 每个站点等待出结论的默认上限（秒），`--timeout` 可覆盖。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// 轮询页面就绪状态的间隔。
pub const POLL_INTERVAL: Duration = Duration::from_millis(1000);
/// creepjs `fonts.fontFaceLoadFonts` 的 Windows 裸核基线（`load (N/51)` 的 N）。
///
/// 2026-12-22 在 Windows 本机以裸 vendor Chromium 150.0.7871.186 实测：
/// `document.fonts.check('0px "任意不存在名"')` 返回 `true`，creepjs 的
/// `fontsChecked` 分支不进入，只统计 `new FontFace(font, 'local("font")').load()`
/// 成功 fulfilled 的族。creepjs 的 51 个名字是跨平台列表，本机实际安装的
/// 仅 13 个字面：Cambria Math、Gadugi、Ink Free、Javanese Text、Leelawadee UI、
/// Lucida Console、MS Outlook、Myanmar Text、Nirmala UI、Bahnschrift、
/// Segoe Fluent Icons、Segoe MDL2 Assets、Segoe UI Emoji；其余 38 个未安装、
/// 原生 `local()` 以 NetworkError 拒绝。裸 Google Chrome 159 同样 13/51。
/// 因此 `13/51` 是本机原生基线而不是 whorl 注入退化；低于基线才是回归。
pub const CREEPJS_FONTS_WINDOWS_BASELINE: i64 = 13;
/// creepjs 固定跨平台列表长度（站点 `FONT_LIST.length`）。
pub const CREEPJS_FONTS_TOTAL: i64 = 51;

/// 一个第三方站点的定义。
#[derive(Debug)]
pub struct SiteDef {
    pub id: &'static str,
    pub label: &'static str,
    pub url: &'static str,
    /// 读取站点判读的 JS：未就绪/结构不符时返回 `null`，就绪时返回 JSON 字符串。
    pub script: &'static str,
    /// 把站点判读 JSON 映射成红绿项。
    evaluate: fn(&Value, &SiteDef) -> Vec<Item>,
    pub limits: &'static [&'static str],
}

const SITES: &[SiteDef] = &[
    SiteDef {
        id: "creepjs",
        label: "creepjs",
        url: "https://abrahamjuliot.github.io/creepjs/",
        script: include_str!("sites/creepjs.js"),
        evaluate: evaluate_creepjs,
        limits: &[
            "creepjs 的判读取自页面暴露的 window.Fingerprint / window.Creep；站点改版时脚本可能读不到（会报超时，不会报通过）。",
            "likeHeadless 是 0-100 的启发式评分而非真值；headless/stealth 分数才是站点的两项结论。",
            "fonts 项以本机裸 Windows Chromium 基线 13/51（且分母须为站点 FONT_LIST 的 51）判绿：creepjs 的 51 个名字是跨平台表，本机只安装了其中 13 个，裸核/裸 Chrome 亦为 13/51；低于 13/51、分母不符或报告数与实际加载数组长度不一致才判红。",
        ],
    },
    SiteDef {
        id: "pixelscan",
        label: "pixelscan",
        url: "https://pixelscan.net/fingerprint-check",
        script: include_str!("sites/pixelscan.js"),
        evaluate: evaluate_pixelscan,
        limits: &[
            "pixelscan 的 Location / Proxy 卡取决于出口 IP 与时区是否对齐，不一定归因于注入层；Browser 卡是 UA-OS 形状。",
            "Fingerprint 卡在部分平台/档位可能长时间不 resolve（显示 Collecting Data…），超时即未出结论，不等于通过。",
            "总论 consistent/inconsistent 是 5 张卡的逻辑与；本报告按卡列出，不以总论单独下结论。",
        ],
    },
    SiteDef {
        id: "sannysoft",
        label: "sannysoft",
        url: "https://bot.sannysoft.com/",
        script: include_str!("sites/sannysoft.js"),
        evaluate: evaluate_sannysoft,
        limits: &["sannysoft 对裸内核也常全绿，区分力弱；它只说明常规自动化特征没有露馅。"],
    },
    SiteDef {
        id: "browserleaks-canvas",
        label: "browserleaks-canvas",
        url: "https://browserleaks.com/canvas",
        script: include_str!("sites/browserleaks_canvas.js"),
        evaluate: evaluate_browserleaks_canvas,
        limits: &[
            "canvas 单环境只能看是否出签名；'唯一' 不等于 '被识破'，抗关联要看多环境之间签名是否互异。",
            "站点改版可能改表头文案，脚本读不到会报超时。",
        ],
    },
    SiteDef {
        id: "browserleaks-webrtc",
        label: "browserleaks-webrtc",
        url: "https://browserleaks.com/webrtc",
        script: include_str!("sites/browserleaks_webrtc.js"),
        evaluate: evaluate_browserleaks_webrtc,
        limits: &[
            "只覆盖站点页面读回的 candidate 汇总（Leak Test / Local IP / Public IP），不测 TURN/TCP 等其它路径。",
            "站点改版可能改表头文案，脚本读不到会报超时。",
        ],
    },
];

/// 全部内置站点 id，按固定顺序。
#[must_use]
pub fn site_ids() -> Vec<&'static str> {
    SITES.iter().map(|s| s.id).collect()
}

/// 全部站点（给 CLI 列清单）。
#[must_use]
pub fn site_defs() -> &'static [SiteDef] {
    SITES
}

/// 把某站点的判读 JSON 映射成红绿项（供测试与调用方单测站点判读）。
#[must_use]
pub fn evaluate_payload(def: &SiteDef, payload: &Value) -> Vec<Item> {
    (def.evaluate)(payload, def)
}

/// `run_sites` / `select_sites` 的错误。
#[derive(Debug)]
pub enum SitesError {
    InvalidPort(i32),
    UnknownSite(String),
    Dial(ClientError),
    CreateTarget { site: String, source: ClientError },
    Attach { site: String, source: ClientError },
    Eval { site: String, source: ClientError },
    Timeout { site: String },
    Closed { site: String },
}

impl std::fmt::Display for SitesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPort(p) => write!(f, "无效的 CDP 端口: {p}"),
            Self::UnknownSite(s) => write!(f, "未知检测站: {s}（可用: {}）", site_ids().join(", ")),
            Self::Dial(e) => e.fmt(f),
            Self::CreateTarget { site, source } => write!(f, "{site}: 创建检测页失败: {source}"),
            Self::Attach { site, source } => write!(f, "{site}: attach 检测页失败: {source}"),
            Self::Eval { site, source } => write!(f, "{site}: 读取判读失败: {source}"),
            Self::Timeout { site } => {
                write!(f, "{site}: 等待站点出结论超时（站点未加载或结构未匹配）")
            }
            Self::Closed { site } => write!(f, "{site}: 检测期间 CDP 连接被关闭"),
        }
    }
}

impl std::error::Error for SitesError {}

/// 单个站点的实跑结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteResult {
    pub site: String,
    pub url: String,
    pub duration_ms: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<String>,
    pub items: Vec<Item>,
    pub summary: Summary,
}

/// 一次多站检测的汇总报告。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitesReport {
    pub tool: String,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub port: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub started_at: String,
    pub duration_ms: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    pub sites: Vec<SiteResult>,
    pub summary: Summary,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

/// 解析站点选择：空 = 全部；支持按 id 或下标（1 起）选；未知 id 报错。
pub fn select_sites(spec: &[String]) -> Result<Vec<&'static SiteDef>, SitesError> {
    if spec.is_empty() {
        return Ok(SITES.iter().collect());
    }
    let mut out: Vec<&'static SiteDef> = Vec::new();
    for raw in spec {
        for s in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let def = match s.parse::<usize>() {
                Ok(n) if (1..=SITES.len()).contains(&n) => &SITES[n - 1],
                _ => SITES
                    .iter()
                    .find(|d| d.id == s)
                    .ok_or_else(|| SitesError::UnknownSite(s.to_string()))?,
            };
            if !out.iter().any(|d| d.id == def.id) {
                out.push(def);
            }
        }
    }
    if out.is_empty() {
        return Err(SitesError::UnknownSite(spec.join(",")));
    }
    Ok(out)
}

async fn read_site_value(
    c: &Client,
    session_id: &str,
    site: &SiteDef,
    deadline: Instant,
) -> Result<Value, SitesError> {
    loop {
        match c.eval(session_id, site.script).await {
            Ok(Value::String(s)) if !s.is_empty() => {
                if let Ok(v) = serde_json::from_str::<Value>(&s) {
                    return Ok(v);
                }
            }
            Ok(_) => {}
            Err(ClientError::Closed) => {
                return Err(SitesError::Closed {
                    site: site.id.to_string(),
                });
            }
            Err(ClientError::JsException(_)) => {}
            Err(e) => {
                return Err(SitesError::Eval {
                    site: site.id.to_string(),
                    source: e,
                });
            }
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(SitesError::Timeout {
                site: site.id.to_string(),
            });
        }
        tokio::time::sleep(POLL_INTERVAL.min(deadline - now)).await;
    }
}

/// 对一个运行中的窗口跑选中的第三方检测站；站点级失败记入 `errors`，其余站点继续。
pub async fn run_sites(
    port: i32,
    selected: &[String],
    timeout: Duration,
) -> Result<SitesReport, SitesError> {
    if !(1..=65535).contains(&port) {
        return Err(SitesError::InvalidPort(port));
    }
    let defs = select_sites(selected)?;
    let started = std::time::SystemTime::now();
    let started_instant = Instant::now();
    let c = Client::dial(port).await.map_err(SitesError::Dial)?;
    let mut sites_out = Vec::new();
    let mut errors = Vec::new();
    for def in defs {
        let site_started = Instant::now();
        let deadline = site_started + timeout;
        let target_id = match c.create_target(def.url).await {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!(
                    "{}",
                    SitesError::CreateTarget {
                        site: def.id.to_string(),
                        source: e
                    }
                ));
                continue;
            }
        };
        let session_id = match c.attach(&target_id).await {
            Ok(s) => s,
            Err(e) => {
                errors.push(format!(
                    "{}",
                    SitesError::Attach {
                        site: def.id.to_string(),
                        source: e
                    }
                ));
                let _ = tokio::time::timeout(
                    Duration::from_secs(3),
                    c.call(
                        "Target.closeTarget",
                        Some(json!({ "targetId": target_id })),
                        "",
                    ),
                )
                .await;
                continue;
            }
        };
        let outcome = read_site_value(&c, &session_id, def, deadline).await;
        let _ = tokio::time::timeout(
            Duration::from_secs(3),
            c.call(
                "Target.closeTarget",
                Some(json!({ "targetId": target_id })),
                "",
            ),
        )
        .await;
        match outcome {
            Ok(v) => {
                let items = (def.evaluate)(&v, def);
                if items.is_empty() {
                    errors.push(format!("{}: 判读结果为空", def.id));
                    continue;
                }
                let summary = summarize(&items);
                sites_out.push(SiteResult {
                    site: def.id.to_string(),
                    url: def.url.to_string(),
                    duration_ms: i64::try_from(site_started.elapsed().as_millis())
                        .unwrap_or(i64::MAX),
                    limits: def.limits.iter().map(|s| (*s).to_string()).collect(),
                    items,
                    summary,
                });
            }
            Err(e) => errors.push(e.to_string()),
        }
    }
    c.close();
    let mut all_items: Vec<Item> = Vec::new();
    for s in &sites_out {
        all_items.extend(s.items.iter().cloned());
    }
    let started_at =
        chrono::DateTime::<Utc>::from(started).to_rfc3339_opts(SecondsFormat::Secs, true);
    Ok(SitesReport {
        tool: "detectprobe-sites".to_string(),
        port,
        started_at,
        duration_ms: i64::try_from(started_instant.elapsed().as_millis()).unwrap_or(i64::MAX),
        errors,
        summary: summarize(&all_items),
        sites: sites_out,
    })
}

// ---------------------------------------------------------------------------
// 站点判读 → 红绿项
// ---------------------------------------------------------------------------

fn num(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn item(id: String, ok: bool, detail: String) -> Item {
    Item { id, ok, detail }
}

fn evaluate_creepjs(v: &Value, _site: &SiteDef) -> Vec<Item> {
    let mut items = Vec::new();
    let total = num(v, "totalLies").unwrap_or(-1);
    items.push(item(
        "creepjs.lies".into(),
        total == 0,
        format!("totalLies={total}（站点自报）"),
    ));
    let h = v.get("headless").cloned().unwrap_or(Value::Null);
    let hr = num(&h, "headlessRating").unwrap_or(-1);
    let sr = num(&h, "stealthRating").unwrap_or(-1);
    let lr = num(&h, "likeHeadlessRating").unwrap_or(-1);
    let sl = |key: &str| -> Vec<String> {
        h.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let flags = sl("trueFlags");
    items.push(item(
        "creepjs.headless".into(),
        hr == 0 && sr == 0,
        format!(
            "headless={hr}% stealth={sr}% likeHeadless={lr}% trueFlags=[{}]",
            flags.join(",")
        ),
    ));
    let like_true = sl("likeHeadlessTrue");
    items.push(item(
        "creepjs.likeheadless".into(),
        true,
        format!(
            "likeHeadless={lr}% hits=[{}]（站点启发式信号，不单独判红）",
            like_true.join(",")
        ),
    ));
    let lied = v.get("liedFlags").cloned().unwrap_or(Value::Null);
    let bad: Vec<&str> = [
        "screen",
        "canvas2d",
        "canvasWebgl",
        "timezone",
        "offlineAudioContext",
    ]
    .into_iter()
    .filter(|k| lied.get(*k).and_then(Value::as_bool).unwrap_or(true))
    .collect();
    items.push(item(
        "creepjs.lied".into(),
        bad.is_empty(),
        if bad.is_empty() {
            "page-level lied flags all false".to_string()
        } else {
            format!("lied=true in [{}]", bad.join(","))
        },
    ));
    let f = v.get("fonts").cloned().unwrap_or(Value::Null);
    let loaded = num(&f, "reportedLoaded").unwrap_or(-1);
    let total_f = num(&f, "reportedTotal").unwrap_or(-1);
    let loaded_list = num(&f, "loaded").unwrap_or(-1);
    let fonts_ok = total_f == CREEPJS_FONTS_TOTAL
        && loaded >= CREEPJS_FONTS_WINDOWS_BASELINE
        && loaded_list == loaded;
    let why = if total_f != CREEPJS_FONTS_TOTAL {
        format!("分母不是站点 FONT_LIST 的 {CREEPJS_FONTS_TOTAL}，不适用本机基线")
    } else if loaded_list != loaded {
        format!("fontFaceLoadFonts 实际长度 {loaded_list} 与页面自报 {loaded} 不一致")
    } else if loaded < CREEPJS_FONTS_WINDOWS_BASELINE {
        format!("低于本机裸核 Windows 基线 {CREEPJS_FONTS_WINDOWS_BASELINE}/51")
    } else {
        format!("达到本机裸核 Windows 基线 {CREEPJS_FONTS_WINDOWS_BASELINE}/51")
    };
    items.push(item(
        "creepjs.fonts".into(),
        fonts_ok,
        format!("load {loaded}/{total_f}（站点自报的 FontFaceSet 加载数；{why}）"),
    ));
    let ext = v
        .get("resistance")
        .and_then(|r| r.get("extension"))
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    items.push(item(
        "creepjs.resistance".into(),
        true,
        format!("extension={ext}（站点对扩展的识别结果，仅记录）"),
    ));
    items
}

fn evaluate_pixelscan(v: &Value, _site: &SiteDef) -> Vec<Item> {
    let mut items = Vec::new();
    let status = text(v, "status");
    let cards = v
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (label, id) in [
        ("Browser", "browser"),
        ("Location", "location"),
        ("Proxy", "proxy"),
        ("Fingerprint", "fingerprint"),
        ("Bot check", "bot"),
    ] {
        let found = cards.iter().find(|c| {
            c.get("label")
                .and_then(Value::as_str)
                .map(|l| l.eq_ignore_ascii_case(label))
                .unwrap_or(false)
        });
        match found {
            Some(c) => {
                let failed = c.get("failed").and_then(Value::as_bool).unwrap_or(true);
                let body = c.get("text").and_then(Value::as_str).unwrap_or("");
                items.push(item(
                    format!("pixelscan.{id}"),
                    !failed,
                    format!("{}: {body}", if failed { "RED" } else { "green" }),
                ));
            }
            None => items.push(item(
                format!("pixelscan.{id}"),
                false,
                format!("卡片缺失: {label}"),
            )),
        }
    }
    items.push(item(
        "pixelscan.verdict".into(),
        status == "consistent",
        format!("总论={status}（5 张卡的逻辑与）"),
    ));
    items
}

fn evaluate_sannysoft(v: &Value, _site: &SiteDef) -> Vec<Item> {
    let failed = num(v, "failed").unwrap_or(-1);
    let warn = num(v, "warn").unwrap_or(0);
    let passed = num(v, "passed").unwrap_or(-1);
    let bad: Vec<String> = v
        .get("rows")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|r| r.get("status").and_then(Value::as_str) != Some("passed"))
                .filter_map(|r| r.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    vec![item(
        "sannysoft.summary".into(),
        failed == 0,
        format!(
            "passed={passed} failed={failed} warn={warn}{}",
            if bad.is_empty() {
                String::new()
            } else {
                format!(" bad=[{}]", bad.join(","))
            }
        ),
    )]
}

fn evaluate_browserleaks_canvas(v: &Value, _site: &SiteDef) -> Vec<Item> {
    let sig = text(v, "signature");
    let uniqueness = text(v, "uniqueness");
    let file_size = text(v, "fileSize");
    let colors = text(v, "colors");
    vec![item(
        "browserleaks_canvas.signature".into(),
        sig.len() == 32 && sig.chars().all(|c| c.is_ascii_hexdigit()),
        format!("signature={sig} fileSize={file_size} colors={colors} uniqueness={uniqueness}"),
    )]
}

fn evaluate_browserleaks_webrtc(v: &Value, _site: &SiteDef) -> Vec<Item> {
    let leak = text(v, "leakTest");
    let local = text(v, "localIp");
    let public = text(v, "publicIp");
    // 站点 Leak Test 自身判无泄漏（代理路径显示 "No Leak"，直连公网 srflx 路径显示 "No Local IP Leak"），
    // 且本机内网 IP 为 "-" 即未泄漏局域网地址；直连出口的 public srflx 是正常公网地址（docs/VERIFICATION.md L1.3.7）。
    let leak_lc = leak.to_lowercase();
    let ok = (leak_lc.contains("no leak") || leak_lc.contains("no local ip leak")) && local == "-";
    vec![item(
        "browserleaks_webrtc.leak".into(),
        ok,
        format!("leakTest={leak} local={local} public={public}"),
    )]
}
