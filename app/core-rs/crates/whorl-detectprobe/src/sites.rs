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
use tokio::time::{Instant, timeout_at};

use crate::cdp::{Client, ClientError};
use crate::report::{Item, Summary, summarize};

/// 单站总预算（含重试、导航诊断和关页），`--timeout` 可覆盖。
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
/// 但实测新起 Chromium 进程时 Windows DirectWrite 对 `Segoe Fluent Icons` / `MS Outlook`
/// 会偶发 `NetworkError`（裸 `about:blank` 也稳定复现 11/51、12/51，进程内重试不恢复），
/// 因此静态下限取 `9/51` 容忍冷僻字体抖动；本地 pre-push 另在现场以「不低于现场裸核」兜底。
pub const CREEPJS_FONTS_WINDOWS_BASELINE: i64 = 9;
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

/// 默认站点集（原有 5 站，保持固定顺序与数量不变）。
pub static DEFAULT_SITES: [SiteDef; 5] = [
    SiteDef {
        id: "creepjs",
        label: "creepjs",
        url: "https://abrahamjuliot.github.io/creepjs/",
        script: include_str!("sites/creepjs.js"),
        evaluate: evaluate_creepjs,
        limits: &[
            "creepjs 的判读取自页面暴露的 window.Fingerprint / window.Creep；站点改版时脚本可能读不到（会报超时，不会报通过）。",
            "likeHeadless 是 0-100 的启发式评分而非真值；headless/stealth 分数才是站点的两项结论。",
            "fonts 项以 Windows 原生基线下限 9/51（且分母须为站点 FONT_LIST 的 51）判绿：creepjs 的 51 个名字是跨平台表，本机约装 13 个，DirectWrite 偶发对个别冷僻字体报 NetworkError 致裸核在 11~13/51 波动；低于 9/51、分母不符或报告数与实际加载数组长度不一致才判红（本地 pre-push 现场不低于裸核亦可豁免）。",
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

const BROWSERLEAKS_TLS_SITE: SiteDef = SiteDef {
    id: "browserleaks-tls",
    label: "browserleaks-tls",
    url: "https://tls.browserleaks.com/json",
    script: include_str!("sites/browserleaks_tls.js"),
    evaluate: evaluate_browserleaks_tls,
    limits: &[
        "TLS 指纹与真实出口路径强相关：直接打开 `https://tls.browserleaks.com/json` 观测的是到达该站那一跳（直连或 HTTP 代理）的 TLS 栈；若代理只做 CONNECT 透传，看到的即本机内核 ClientHello。",
        "判定只核对站点 JSON：tls_version 非空时须含 1.3（真实站不返回该键，不强制）、ja4 以 t13 开头且第一段含 h2、akamai_hash 与 user_agent 非空，不替代逐字节 ClientHello 一致性核验。",
    ],
};

/// 额外注册的可选站点（不在默认 5 站中自动运行，可按 id 显式选择）。
pub static EXTRA_SITES: [SiteDef; 1] = [BROWSERLEAKS_TLS_SITE];

/// 全部已注册站点（默认 5 站 + 可选扩展站 `browserleaks-tls`）。
pub static SITES: [SiteDef; 6] = [
    SiteDef {
        id: "creepjs",
        label: "creepjs",
        url: "https://abrahamjuliot.github.io/creepjs/",
        script: include_str!("sites/creepjs.js"),
        evaluate: evaluate_creepjs,
        limits: &[
            "creepjs 的判读取自页面暴露的 window.Fingerprint / window.Creep；站点改版时脚本可能读不到（会报超时，不会报通过）。",
            "likeHeadless 是 0-100 的启发式评分而非真值；headless/stealth 分数才是站点的两项结论。",
            "fonts 项以 Windows 原生基线下限 9/51（且分母须为站点 FONT_LIST 的 51）判绿：creepjs 的 51 个名字是跨平台表，本机约装 13 个，DirectWrite 偶发对个别冷僻字体报 NetworkError 致裸核在 11~13/51 波动；低于 9/51、分母不符或报告数与实际加载数组长度不一致才判红（本地 pre-push 现场不低于裸核亦可豁免）。",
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
    BROWSERLEAKS_TLS_SITE,
];

/// 默认 5 站 id，按固定顺序。
#[must_use]
pub fn site_ids() -> Vec<&'static str> {
    DEFAULT_SITES.iter().map(|s| s.id).collect()
}

/// 全部已注册站点定义（含可选扩展站 `browserleaks-tls`）。
#[must_use]
pub fn site_defs() -> &'static [SiteDef] {
    &SITES
}

/// 全部已知站点引用列表。
#[must_use]
pub fn all_site_defs() -> Vec<&'static SiteDef> {
    SITES.iter().collect()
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
    EmptyResult { site: String },
    InvalidResult { site: String },
    Timeout { site: String, unreachable: bool },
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
            Self::EmptyResult { site } => write!(f, "{site}: 判读结果为空"),
            Self::InvalidResult { site } => write!(f, "{site}: 判读脚本未返回有效 JSON 对象"),
            Self::Timeout { site, .. } => {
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

/// 解析站点选择：空 = 默认 5 站；支持按默认站下标（1..5）或全部站点 id 选择；未知 id 报错。
pub fn select_sites(spec: &[String]) -> Result<Vec<&'static SiteDef>, SitesError> {
    if spec.is_empty() {
        return Ok(DEFAULT_SITES.iter().collect());
    }
    let all = all_site_defs();
    let mut out: Vec<&'static SiteDef> = Vec::new();
    for raw in spec {
        for s in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let def = match s.parse::<usize>() {
                Ok(n) if (1..=DEFAULT_SITES.len()).contains(&n) => &DEFAULT_SITES[n - 1],
                _ => all
                    .iter()
                    .copied()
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
            Ok(Value::Null) => {}
            Ok(v) => {
                return v
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .filter(|v| v.as_object().is_some_and(|obj| !obj.is_empty()))
                    .ok_or_else(|| SitesError::InvalidResult {
                        site: site.id.to_string(),
                    });
            }
            Err(ClientError::Closed) => {
                return Err(SitesError::Closed {
                    site: site.id.to_string(),
                });
            }
            Err(e) => {
                return Err(SitesError::Eval {
                    site: site.id.to_string(),
                    source: e,
                });
            }
        }
        let now = Instant::now();
        if now >= deadline {
            // 只有 Chromium 明确报告主框架导航失败才可豁免，DOM 未匹配仍是硬错误。
            let frame = c
                .call("Page.getFrameTree", None, session_id)
                .await
                .map_err(|source| SitesError::Eval {
                    site: site.id.to_string(),
                    source,
                })?;
            let unreachable = frame
                .pointer("/frameTree/frame/unreachableUrl")
                .and_then(Value::as_str)
                .is_some_and(|url| !url.is_empty());
            return Err(SitesError::Timeout {
                site: site.id.to_string(),
                unreachable,
            });
        }
        tokio::time::sleep(POLL_INTERVAL.min(deadline - now)).await;
    }
}

/// 连续两次主框架导航失败的前缀，供门禁脚本降级为警告。
pub const UNREACHABLE_ERROR_PREFIX: &str = "unreachable: navigation_failed: ";

async fn run_one_site_attempt(
    c: &Client,
    def: &SiteDef,
    deadline: Instant,
    site_started: Instant,
) -> Result<SiteResult, SitesError> {
    // 预留导航诊断和关页时间。命令本身无响应不能作为站点不可达的证据。
    let reserve = deadline.saturating_duration_since(Instant::now()) / 8;
    let read_end = deadline - reserve.min(Duration::from_secs(3));
    let poll_end = read_end - reserve.min(Duration::from_secs(1));
    let timed_out = |_| SitesError::Timeout {
        site: def.id.to_string(),
        unreachable: false,
    };
    let target_id = timeout_at(poll_end, c.create_target(def.url))
        .await
        .map_err(timed_out)?
        .map_err(|source| SitesError::CreateTarget {
            site: def.id.to_string(),
            source,
        })?;
    let outcome = timeout_at(read_end, async {
        let session_id = c
            .attach(&target_id)
            .await
            .map_err(|source| SitesError::Attach {
                site: def.id.to_string(),
                source,
            })?;
        read_site_value(c, &session_id, def, poll_end).await
    })
    .await;
    // 取消 attach/read 后也要尽力关页，不能让关页额外占用下一站的预算。
    let _ = timeout_at(
        deadline.min(Instant::now() + Duration::from_secs(3)),
        c.call(
            "Target.closeTarget",
            Some(json!({ "targetId": target_id })),
            "",
        ),
    )
    .await;
    let v = outcome.map_err(timed_out)??;
    let items = (def.evaluate)(&v, def);
    if items.is_empty() {
        return Err(SitesError::EmptyResult {
            site: def.id.to_string(),
        });
    }
    let summary = summarize(&items);
    Ok(SiteResult {
        site: def.id.to_string(),
        url: def.url.to_string(),
        duration_ms: i64::try_from(site_started.elapsed().as_millis()).unwrap_or(i64::MAX),
        limits: def.limits.iter().map(|s| (*s).to_string()).collect(),
        items,
        summary,
    })
}

/// 站点执行顺序：把 `creepjs` 放到其他站点之后执行，保留 `(原索引, 站点定义)`，
/// 其余站点保持相对顺序，单站列表保持原样。
///
/// Windows 冷启动干净 profile 时，Chromium 后台异步构建 DirectWrite `local()`
/// 字体查找表（DWriteFontLookupTableBuilder），首站直接开 creepjs 可能尚未索引到
/// MS Outlook / Segoe Fluent Icons；先跑其他站点自然预热后再跑 creepjs。
#[must_use]
pub fn execution_order(defs: &[&'static SiteDef]) -> Vec<(usize, &'static SiteDef)> {
    let mut out: Vec<(usize, &'static SiteDef)> = defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.id != "creepjs")
        .map(|(orig_idx, d)| (orig_idx, *d))
        .collect();
    out.extend(
        defs.iter()
            .enumerate()
            .filter(|(_, d)| d.id == "creepjs")
            .map(|(orig_idx, d)| (orig_idx, *d)),
    );
    out
}

/// 对一个运行中的窗口跑选中的第三方检测站；站点级失败记入 `errors`，其余站点继续。
/// 首次最多占单站预算的 2/3，超时后用剩余时间换页重试 1 次。
/// 仅两次均确认主框架不可达时标记为 `unreachable:`。
/// 实际执行按 `execution_order`（creepjs 最后跑以预热字体表），报告的 `sites` 与
/// `errors` 恢复为调用方请求顺序，`summary` 也按该顺序汇总。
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
    let mut indexed_sites: Vec<(usize, SiteResult)> = Vec::new();
    let mut indexed_errors: Vec<(usize, String)> = Vec::new();
    for (orig_idx, def) in execution_order(&defs) {
        let site_started = Instant::now();
        let deadline = site_started + timeout;
        let first = run_one_site_attempt(&c, def, deadline - timeout / 3, site_started).await;
        let mut first_unreachable = false;
        let outcome = match first {
            Err(SitesError::Timeout { unreachable, .. }) if Instant::now() < deadline => {
                first_unreachable = unreachable;
                run_one_site_attempt(&c, def, deadline, site_started).await
            }
            other => other,
        };
        match outcome {
            Ok(res) => indexed_sites.push((orig_idx, res)),
            Err(
                e @ SitesError::Timeout {
                    unreachable: true, ..
                },
            ) if first_unreachable => {
                let msg = format!("{UNREACHABLE_ERROR_PREFIX}{e}");
                indexed_errors.push((orig_idx, msg));
            }
            Err(e) => indexed_errors.push((orig_idx, e.to_string())),
        }
    }
    c.close();
    indexed_sites.sort_by_key(|(orig_idx, _)| *orig_idx);
    indexed_errors.sort_by_key(|(orig_idx, _)| *orig_idx);
    let sites_out: Vec<SiteResult> = indexed_sites.into_iter().map(|(_, s)| s).collect();
    let errors: Vec<String> = indexed_errors.into_iter().map(|(_, e)| e).collect();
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

fn evaluate_browserleaks_tls(v: &Value, _site: &SiteDef) -> Vec<Item> {
    let tls_version = text(v, "tls_version");
    let ja4 = text(v, "ja4");
    let ua = text(v, "user_agent");
    let ja3_hash = text(v, "ja3_hash");
    let akamai_hash = text(v, "akamai_hash");
    // 真实站不返回 tls_version，TLS 1.3 与 ALPN h2 由 JA4 前缀（如 t13d1517h2_...）证实。
    let tls_ok = tls_version.is_empty() || tls_version.contains("1.3");
    let ja4_first = ja4.split('_').next().unwrap_or("");
    let ja4_ok = ja4.starts_with("t13") && ja4_first.contains("h2");
    let ok = tls_ok && ja4_ok && !akamai_hash.trim().is_empty() && !ua.trim().is_empty();
    let tls_part = if tls_version.is_empty() {
        String::new()
    } else {
        format!("tls_version={tls_version} ")
    };
    vec![item(
        "browserleaks_tls.fingerprint".into(),
        ok,
        format!(
            "{tls_part}ja4={ja4} ja3_hash={ja3_hash} akamai_hash={akamai_hash} user_agent={ua}"
        ),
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

#[cfg(test)]
mod browserleaks_tls_tests {
    use super::*;

    fn tls_def() -> &'static SiteDef {
        EXTRA_SITES
            .iter()
            .find(|d| d.id == "browserleaks-tls")
            .expect("browserleaks-tls registered")
    }

    #[test]
    fn default_sites_keep_original_five() {
        assert_eq!(DEFAULT_SITES.len(), 5);
        assert_eq!(site_ids().len(), 5);
        assert_eq!(select_sites(&[]).unwrap().len(), 5);
        assert!(DEFAULT_SITES.iter().all(|s| s.id != "browserleaks-tls"));
        assert!(site_ids().contains(&"browserleaks-canvas"));
    }

    #[test]
    fn selectable_by_id_and_index_stays_on_default_five() {
        let selected = select_sites(&["browserleaks-tls".to_string()]).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].id, "browserleaks-tls");
        assert_eq!(selected[0].url, "https://tls.browserleaks.com/json");
        assert!(!selected[0].script.is_empty());
        assert!(!selected[0].limits.is_empty());
        assert!(site_defs().iter().any(|d| d.id == "browserleaks-tls"));
        assert!(select_sites(&["7".to_string()]).is_err());
    }

    #[test]
    fn evaluate_rules_for_tls13_ja4_and_ua() {
        let real_site_shape = json!({
            "user_agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/159.0.0.0",
            "ja4": "t13d1517h2_8daaf6152771_cb7bf5808d99",
            "ja4_r": "t13d1517h2_002f,0035,009c,009d,1301,1302,1303_8daaf6152771_cb7bf5808d99",
            "ja3_hash": "d9326ec0df1d6609fea7f652c6ef97c4",
            "akamai_hash": "52d84b11737d980aef856699f885ca86"
        });
        let real_items = evaluate_payload(tls_def(), &real_site_shape);
        assert_eq!(real_items.len(), 1);
        assert!(real_items[0].ok, "{}", real_items[0].detail);
        assert_eq!(real_items[0].id, "browserleaks_tls.fingerprint");
        assert!(!real_items[0].detail.contains("tls_version="));
        assert!(real_items[0].detail.contains("t13d1517h2"));
        assert!(
            real_items[0]
                .detail
                .contains("d9326ec0df1d6609fea7f652c6ef97c4")
        );
        assert!(
            real_items[0]
                .detail
                .contains("52d84b11737d980aef856699f885ca86")
        );

        let mut with_tls = real_site_shape.clone();
        with_tls["tls_version"] = json!("TLS 1.3");
        let tls_items = evaluate_payload(tls_def(), &with_tls);
        assert!(tls_items[0].ok, "{}", tls_items[0].detail);
        assert!(tls_items[0].detail.contains("tls_version=TLS 1.3 "));
        assert!(tls_items[0].detail.contains("ja4=t13d1517h2_"));
        assert!(tls_items[0].detail.contains("ja3_hash="));
        assert!(tls_items[0].detail.contains("akamai_hash=52d84b"));
        assert!(tls_items[0].detail.contains("user_agent=Mozilla/5.0"));

        let mut bad_tls = real_site_shape.clone();
        bad_tls["tls_version"] = json!("TLS 1.2");
        let mut bad_t12 = real_site_shape.clone();
        bad_t12["ja4"] = json!("t12d1517h2_8daaf6152771_cb7bf5808d99");
        let mut bad_h1 = real_site_shape.clone();
        bad_h1["ja4"] = json!("t13d2013h1_a09f3c656075_7f0f34a4126d");
        let mut bad_akamai = real_site_shape.clone();
        bad_akamai["akamai_hash"] = json!("");
        let mut bad_ua = real_site_shape.clone();
        bad_ua["user_agent"] = json!("");
        let mut bad_empty_ja4 = real_site_shape.clone();
        bad_empty_ja4["ja4"] = json!("");

        for bad in [
            bad_tls,
            bad_t12,
            bad_h1,
            bad_akamai,
            bad_ua,
            bad_empty_ja4,
            json!({"ja4": "t13d2013h1_aaa_bbb", "akamai_hash": "52d84b", "user_agent": "UA"}),
            json!({"tls_version": "TLS 1.3", "ja4": "t12d1516h2_aaa_bbb", "akamai_hash": "52d84b", "user_agent": "UA"}),
            json!({"tls_version": "TLS 1.3", "ja4": "t13d1516h2_aaa_bbb", "akamai_hash": "52d84b", "user_agent": ""}),
            json!({"tls_version": "TLS 1.3", "ja4": "", "akamai_hash": "52d84b", "user_agent": "UA"}),
        ] {
            let items = evaluate_payload(tls_def(), &bad);
            assert!(!items[0].ok, "应当判红: {bad}");
        }
    }
}

#[cfg(test)]
mod execution_order_tests {
    use std::sync::{Arc, Mutex};

    use futures_util::{SinkExt, StreamExt};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_tungstenite::tungstenite::Message;

    use super::*;

    fn ids(pairs: &[(usize, &'static SiteDef)]) -> (Vec<usize>, Vec<&'static str>) {
        (
            pairs.iter().map(|(i, _)| *i).collect(),
            pairs.iter().map(|(_, d)| d.id).collect(),
        )
    }

    fn def_by_id(id: &str) -> &'static SiteDef {
        SITES.iter().find(|d| d.id == id).expect("known site id")
    }

    #[test]
    fn execution_order_moves_creepjs_last_and_keeps_orig_index() {
        let all: Vec<&'static SiteDef> = DEFAULT_SITES.iter().collect();
        let order = execution_order(&all);
        assert_eq!(
            ids(&order),
            (
                vec![1, 2, 3, 4, 0],
                vec![
                    "pixelscan",
                    "sannysoft",
                    "browserleaks-canvas",
                    "browserleaks-webrtc",
                    "creepjs",
                ],
            )
        );

        let custom = vec![
            def_by_id("sannysoft"),
            def_by_id("creepjs"),
            def_by_id("pixelscan"),
        ];
        assert_eq!(
            ids(&execution_order(&custom)),
            (vec![0, 2, 1], vec!["sannysoft", "pixelscan", "creepjs"])
        );
    }

    #[test]
    fn execution_order_single_or_empty_list_unchanged() {
        let single_creep = vec![def_by_id("creepjs")];
        assert_eq!(
            ids(&execution_order(&single_creep)),
            (vec![0], vec!["creepjs"])
        );
        let single_other = vec![def_by_id("sannysoft")];
        assert_eq!(
            ids(&execution_order(&single_other)),
            (vec![0], vec!["sannysoft"])
        );
        assert!(execution_order(&[]).is_empty());
    }

    type Handler =
        Arc<dyn Fn(&str, &Value) -> Result<Value, (i64, String)> + Send + Sync + 'static>;

    async fn handle_ws_conn(stream: TcpStream, port: u16, handler: Handler) {
        let mut head: Vec<u8> = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            match stream.peek(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    head.extend_from_slice(&buf[..n]);
                    if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() > 16 * 1024 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        }
        let text = String::from_utf8_lossy(&head);
        let mut stream = stream;
        if text.starts_with("GET /json/version ") {
            let mut sink = [0u8; 4096];
            let _ = stream.read(&mut sink).await;
            let body = format!(
                r#"{{"Browser":"fake","webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/browser/fake"}}"#
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
            return;
        }
        let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
            return;
        };
        while let Some(Ok(Message::Text(t))) = ws.next().await {
            let Ok(req) = serde_json::from_str::<Value>(t.as_str()) else {
                return;
            };
            let id = req.get("id").cloned().unwrap_or(json!(0));
            let method = req.get("method").and_then(Value::as_str).unwrap_or("");
            let mut params = req.get("params").cloned().unwrap_or_else(|| json!({}));
            if let Some(sid) = req.get("sessionId").cloned()
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("sessionId".to_string(), sid);
            }
            let frame = match handler(method, &params) {
                Ok(res) => json!({"id": id, "result": res}),
                Err((code, msg)) => json!({"id": id, "error": {"code": code, "message": msg}}),
            };
            if ws
                .send(Message::Text(frame.to_string().into()))
                .await
                .is_err()
            {
                return;
            }
        }
    }

    async fn spawn_fake_cdp<F>(handler: F) -> (i32, tokio::task::JoinHandle<()>)
    where
        F: Fn(&str, &Value) -> Result<Value, (i64, String)> + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handler: Handler = Arc::new(handler);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let h = handler.clone();
                tokio::spawn(async move { handle_ws_conn(stream, port, h).await });
            }
        });
        (i32::from(port), task)
    }

    fn ok_eval(v: Value) -> Value {
        json!({"result": {"type": "object", "value": Value::String(v.to_string())}})
    }

    #[tokio::test]
    async fn run_sites_opens_creepjs_last_but_reports_in_caller_order() {
        let created_urls = Arc::new(Mutex::new(Vec::<String>::new()));
        let created_for_handler = created_urls.clone();
        let (port, task) = spawn_fake_cdp(move |method, params| match method {
            "Target.createTarget" => {
                let url = params["url"].as_str().unwrap_or("").to_string();
                let mut urls = created_for_handler.lock().unwrap();
                if url.starts_with("https://pixelscan.net/") {
                    return Err((-32000, "mock pixelscan create failure".to_string()));
                }
                let tid = format!("T{}", urls.len() + 1);
                urls.push(url);
                Ok(json!({"targetId": tid}))
            }
            "Target.attachToTarget" => {
                let tid = params["targetId"].as_str().unwrap_or("");
                Ok(json!({"sessionId": format!("S-{tid}")}))
            }
            "Target.closeTarget" => Ok(json!({"success": true})),
            "Runtime.evaluate" => {
                let expr = params["expression"].as_str().unwrap_or("");
                if expr.contains("window.Fingerprint") {
                    Ok(ok_eval(json!({
                        "totalLies": 0,
                        "headless": {"headlessRating": 0, "stealthRating": 0, "likeHeadlessRating": 25},
                        "liedFlags": {"screen": false, "canvas2d": false, "canvasWebgl": false, "timezone": false, "offlineAudioContext": false},
                        "fonts": {"loaded": 13, "reportedLoaded": 13, "reportedTotal": 51}
                    })))
                } else if expr.contains("VIDEO_CODECS") {
                    Ok(ok_eval(json!({"passed": 31, "failed": 0, "warn": 0, "rows": []})))
                } else {
                    Ok(ok_eval(json!({
                        "signature": "72F256F852229AD05AC3C98D9ADA58B4",
                        "uniqueness": "100%", "fileSize": "5545 bytes", "colors": "225"
                    })))
                }
            }
            _ => Ok(json!({})),
        })
        .await;

        // 调用方顺序：sannysoft(0)、creepjs(1)、pixelscan(2，模拟 createTarget 失败)、browserleaks-canvas(3)。
        // 执行顺序：pixelscan(2) 先失败 → sannysoft(0) → browserleaks-canvas(3) → creepjs(1)。
        let requested = ["sannysoft", "creepjs", "pixelscan", "browserleaks-canvas"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let rep = run_sites(port, &requested, Duration::from_secs(5))
            .await
            .unwrap();
        task.abort();

        assert_eq!(
            *created_urls.lock().unwrap(),
            vec![
                def_by_id("sannysoft").url,
                def_by_id("browserleaks-canvas").url,
                def_by_id("creepjs").url,
            ],
            "非 creepjs 站先按相对顺序打开，creepjs 目标最后创建"
        );
        let reported: Vec<&str> = rep.sites.iter().map(|s| s.site.as_str()).collect();
        assert_eq!(
            reported,
            vec!["sannysoft", "creepjs", "browserleaks-canvas"],
            "sites_out 必须恢复为调用方 orig_idx 升序"
        );
        assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
        assert!(rep.errors[0].contains("pixelscan"), "{:?}", rep.errors);
        let items: Vec<&Item> = rep.sites.iter().flat_map(|s| s.items.iter()).collect();
        assert_eq!(items[0].id, "sannysoft.summary");
        assert_eq!(items[1].id, "creepjs.lies");
        assert_eq!(
            items.last().map(|i| i.id.as_str()),
            Some("browserleaks_canvas.signature")
        );
        let owned_items: Vec<Item> = items.into_iter().cloned().collect();
        assert_eq!(rep.summary, summarize(&owned_items));
    }

    #[tokio::test]
    async fn run_sites_all_success_keeps_default_report_order() {
        let created_urls = Arc::new(Mutex::new(Vec::<String>::new()));
        let created_for_handler = created_urls.clone();
        let (port, task) = spawn_fake_cdp(move |method, params| match method {
            "Target.createTarget" => {
                let url = params["url"].as_str().unwrap_or("").to_string();
                let mut urls = created_for_handler.lock().unwrap();
                let tid = format!("T{}", urls.len() + 1);
                urls.push(url);
                Ok(json!({"targetId": tid}))
            }
            "Target.attachToTarget" => {
                let tid = params["targetId"].as_str().unwrap_or("");
                Ok(json!({"sessionId": format!("S-{tid}")}))
            }
            "Target.closeTarget" => Ok(json!({"success": true})),
            "Runtime.evaluate" => {
                let expr = params["expression"].as_str().unwrap_or("");
                if expr.contains("window.Fingerprint") {
                    Ok(ok_eval(json!({
                        "totalLies": 0,
                        "headless": {"headlessRating": 0, "stealthRating": 0, "likeHeadlessRating": 25},
                        "liedFlags": {"screen": false, "canvas2d": false, "canvasWebgl": false, "timezone": false, "offlineAudioContext": false},
                        "fonts": {"loaded": 13, "reportedLoaded": 13, "reportedTotal": 51}
                    })))
                } else if expr.contains("VIDEO_CODECS") {
                    Ok(ok_eval(json!({"passed": 31, "failed": 0, "warn": 0, "rows": []})))
                } else if expr.contains("pxlscn") {
                    Ok(ok_eval(json!({
                        "status": "consistent",
                        "cards": [
                            {"label": "Browser", "failed": false, "text": "ok"},
                            {"label": "Location", "failed": false, "text": "ok"},
                            {"label": "Proxy", "failed": false, "text": "ok"},
                            {"label": "Fingerprint", "failed": false, "text": "ok"},
                            {"label": "Bot check", "failed": false, "text": "ok"}
                        ]
                    })))
                } else {
                    Ok(ok_eval(json!({
                        "signature": "72F256F852229AD05AC3C98D9ADA58B4",
                        "uniqueness": "100%", "fileSize": "5545 bytes", "colors": "225"
                    })))
                }
            }
            _ => Ok(json!({})),
        })
        .await;

        let rep = run_sites(port, &[], Duration::from_secs(5)).await.unwrap();
        task.abort();
        assert!(rep.errors.is_empty(), "{:?}", rep.errors);
        assert_eq!(
            rep.sites
                .iter()
                .map(|s| s.site.as_str())
                .collect::<Vec<_>>(),
            site_ids()
        );
        let urls = created_urls.lock().unwrap();
        assert_eq!(
            urls.last().map(String::as_str),
            Some(def_by_id("creepjs").url)
        );
    }
}
