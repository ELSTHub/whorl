//! IP 归属地保护（Go `risk.go`）：出口国家基线 / 变化事件落盘 `<home>/risk-events.json`。
//!
//! 由 `whorl-server::risk` 整体下沉到 `whorl-launcher`（供 HTTP API、MCP 与 CLI 共用）：
//! 通过 [`RiskEnv`] 只依赖纯数据（`Store`、数据目录与探测端点配置），不再依赖 HTTP 层 `App`。
//! 状态落盘是因为归属地变化跨会话；`WHORL_IPCHECK_URL` 是测试钩子（默认 HTTPS ipwho.is）。

use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use whorl_model::{Proxy, Window, location};

use whorl_model::country::country_code;

/// 默认出口探测地址（HTTPS，ipwho.is）。
pub const DEFAULT_IP_CHECK_URL: &str = "https://ipwho.is/";
/// 默认地址的有序单源回退端点组：先请求第 1 站，失败或超时才依次回退下一站（严格沿用同一出口路由，绝不回退直连）。
const PROBE_IP_CHECK_URLS: &[&str] = &[
    DEFAULT_IP_CHECK_URL,
    "https://api.ip.sb/geoip",
    "https://ipinfo.io/json",
];
/// 默认短时出口探测缓存 TTL（秒）：同一出口路由在 45 秒内连续开窗直接复用，手动 risk-check 不走缓存。
/// 可用 `WHORL_EXIT_PROBE_CACHE_SECS` 覆盖；设为 `0` 完全禁用缓存（适配轮换住宅代理）。
const EXIT_PROBE_CACHE_DEFAULT_SECS: u64 = 45;
/// 单窗口保留的事件条数上限。
pub const MAX_RISK_EVENTS: usize = 200;
const RISK_FILE_VERSION: i64 = 1;

/// 风险/出口对齐引擎的纯数据环境（原 `whorl-server::App` 中与 risk 相关的字段）。
///
/// HTTP 层的 `App` 通过 `whorl_server::risk::env_of(app)` 构造同一个视图；MCP / CLI 可直接构造。
#[derive(Debug, Clone)]
pub struct RiskEnv {
    /// 加密存储（与调用方共享同一句柄 / 互斥锁）。
    pub store: whorl_store::Store,
    /// 数据目录（`<home>/risk-events.json` 落盘位置）。
    pub home: std::path::PathBuf,
    /// 启动前按出口实时对齐时区/语言（对应原 `App::preopen_locale_align`，默认 `true` 与 CLI 一致）。
    pub preopen_locale_align: bool,
    /// 启动前对齐探测端点覆盖（空 = `WHORL_IPCHECK_URL` / 默认值）。
    pub preopen_align_endpoint: String,
    /// 出口归属地检测端点覆盖（空 = `WHORL_IPCHECK_URL` / 默认值）。
    pub risk_check_endpoint: String,
    /// 可选的 fail-closed 启动前一致性门禁（默认 `false` 保持向后兼容；开启时存在 `Error` 级自洽问题即拒绝启动）。
    pub strict_consistency_gate: bool,
}

impl RiskEnv {
    /// 以 `store` 的数据目录构造默认配置（`preopen_locale_align=true`，`strict_consistency_gate=false`，端点走环境变量/默认值）。
    #[must_use]
    pub fn new(store: whorl_store::Store) -> Self {
        let home = store.home().to_path_buf();
        Self {
            store,
            home,
            preopen_locale_align: true,
            preopen_align_endpoint: String::new(),
            risk_check_endpoint: String::new(),
            strict_consistency_gate: false,
        }
    }
}

/// 执行严格启动前一致性门禁检查：返回完整审计报告；若存在 `Error` 级阻断发现则返回 [`crate::LauncherError::ConsistencyGate`]。
///
/// # Errors
/// 审计报告包含至少一条 [`whorl_consistency::AuditSeverity::Error`] 时返回结构化阻断错误。
pub fn check_strict_consistency_gate(
    win: &Window,
    px: Option<&Proxy>,
    ctx: &whorl_consistency::AuditContext,
) -> Result<whorl_consistency::ConsistencyAuditReport, crate::LauncherError> {
    let report = whorl_consistency::audit_window(win, px, ctx);
    if report.has_errors() {
        return Err(crate::LauncherError::ConsistencyGate(
            report.format_blocking_error(),
        ));
    }
    Ok(report)
}

/// 一次出口归属地变化记录（Go `RiskEvent`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RiskEvent {
    #[serde(rename = "type")]
    pub kind: String,
    pub from: String,
    pub to: String,
    pub at: i64,
    #[serde(default, rename = "exitIp", skip_serializing_if = "String::is_empty")]
    pub exit_ip: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}

impl RiskEvent {
    fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// `riskWarning`：open 响应 `warning` 与 risk-check `warning` 的形状（Go `riskWarning`）。
///
/// 8 个参数逐个对应 Go `riskWarning(...)` 的形参，拆成结构体会偏离参照实现，
/// 并要改所有调用点与 golden 的字段顺序，所以只 allow 不改签名。
#[allow(clippy::too_many_arguments)]
pub fn exit_change_warning_value(
    from: &str,
    to: &str,
    from_ip: &str,
    to_ip: &str,
    message: &str,
    notice: bool,
) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("type".into(), json!("ip_exit_changed"));
    m.insert("from".into(), json!(from));
    m.insert("to".into(), json!(to));
    m.insert("at".into(), json!(whorl_model::now_millis()));
    if !from_ip.is_empty() {
        m.insert("fromIp".into(), json!(from_ip));
    }
    if !to_ip.is_empty() {
        m.insert("exitIp".into(), json!(to_ip));
    }
    m.insert("message".into(), json!(message));
    m.insert("notice".into(), json!(notice));
    Value::Object(m)
}

#[allow(clippy::too_many_arguments)]
fn warning_value(
    kind: &str,
    from: &str,
    to: &str,
    at: i64,
    exit_ip: &str,
    message: &str,
    notice: bool,
    baseline: bool,
) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("type".into(), json!(kind));
    m.insert("from".into(), json!(from));
    m.insert("to".into(), json!(to));
    m.insert("at".into(), json!(at));
    if !exit_ip.is_empty() {
        m.insert("exitIp".into(), json!(exit_ip));
    }
    m.insert("message".into(), json!(message));
    m.insert("notice".into(), json!(notice));
    if baseline {
        m.insert("baseline".into(), json!(true));
    }
    Value::Object(m)
}

/// Go `detectExitRisk`：纯逻辑。首次（last 空）→ changed=false 且 to 为出口国；
/// 相等（忽略大小写）→ 无事件；否则 changed=true。
#[must_use]
pub fn detect_exit_risk(
    last_country: &str,
    exit_country: &str,
    _exit_ip: &str,
) -> (bool, String, String) {
    let to = exit_country.trim().to_string();
    if to.is_empty() {
        return (false, String::new(), String::new());
    }
    let from = last_country.trim().to_string();
    if from.is_empty() {
        return (false, String::new(), to);
    }
    if from.eq_ignore_ascii_case(&to) {
        return (false, from, to);
    }
    (true, from, to)
}

/// 出口 IP 变化判定：首次无记录或本次 IP 为空/相同则 false。
#[must_use]
pub fn detect_exit_ip_change(last_exit_ip: &str, exit_ip: &str) -> bool {
    let prev = last_exit_ip.trim();
    let cur = exit_ip.trim();
    !prev.is_empty() && !cur.is_empty() && prev != cur
}

/// Go `normalizeCountry`：折成两位码；折不出来保留原样（中文国名等）。
#[must_use]
pub fn normalize_country(raw: &str) -> String {
    let c = raw.trim();
    if c.is_empty() {
        return String::new();
    }
    let code = country_code(c);
    if !code.is_empty() {
        return code;
    }
    c.to_string()
}

/// Go `ipCheckEndpoint`：`WHORL_IPCHECK_URL` 非空优先，否则默认地址。
#[must_use]
pub fn ip_check_endpoint() -> String {
    match std::env::var("WHORL_IPCHECK_URL") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => DEFAULT_IP_CHECK_URL.to_string(),
    }
}

/// `WHORL_IPCHECK_URL` 或默认地址；`override_url` 非空时优先（供 `App` / `Config` 注入本地 mock）。
#[must_use]
pub fn ip_check_endpoint_with(override_url: &str) -> String {
    if !override_url.trim().is_empty() {
        return override_url.trim().to_string();
    }
    ip_check_endpoint()
}

#[derive(Debug, Default, serde::Deserialize)]
struct ExitInfo {
    #[serde(default)]
    status: String,
    #[serde(default)]
    success: Option<bool>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    query: String,
    #[serde(default)]
    ip: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    timezone: Value,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
    #[serde(default)]
    lat: Option<f64>,
    #[serde(default)]
    lon: Option<f64>,
    #[serde(default)]
    loc: Option<String>,
    #[serde(default)]
    isp: String,
    #[serde(default)]
    organization: String,
    #[serde(default)]
    org: String,
    #[serde(default)]
    connection: Option<ExitConnection>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct ExitConnection {
    #[serde(default)]
    isp: String,
}

impl ExitInfo {
    fn exit_ip(&self) -> String {
        if self.ip.trim().is_empty() {
            self.query.trim().to_string()
        } else {
            self.ip.trim().to_string()
        }
    }

    fn timezone_str(&self) -> String {
        match &self.timezone {
            Value::String(s) => s.clone(),
            Value::Object(m) => m
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        }
    }

    fn isp_str(&self) -> String {
        if !self.isp.is_empty() {
            return self.isp.clone();
        }
        if let Some(c) = &self.connection
            && !c.isp.is_empty()
        {
            return c.isp.clone();
        }
        if !self.organization.is_empty() {
            return self.organization.clone();
        }
        self.org.clone()
    }

    fn into_probe(self, error: Option<String>) -> ExitProbe {
        let mut exit_ip = self.exit_ip();
        if !exit_ip.is_empty() && exit_ip.parse::<std::net::IpAddr>().is_err() {
            exit_ip.clear();
        }
        let timezone = self.timezone_str();
        let isp = self.isp_str();
        let latitude = self.latitude.or(self.lat);
        let longitude = self.longitude.or(self.lon);
        let coordinates = match (latitude, longitude) {
            (Some(lat), Some(lon)) => valid_probe_coords(lat, lon).map(|[la, lo]| (la, lo)),
            _ => self
                .loc
                .as_deref()
                .and_then(|s| s.split_once(','))
                .and_then(|(la, lo)| {
                    valid_probe_coords(la.trim().parse().ok()?, lo.trim().parse().ok()?)
                })
                .map(|[la, lo]| (la, lo)),
        };
        let (latitude, longitude) = coordinates.unzip();
        ExitProbe {
            country: self.country,
            exit_ip,
            city: self.city,
            timezone,
            latitude,
            longitude,
            isp,
            error,
        }
    }
}

fn valid_probe_coords(latitude: f64, longitude: f64) -> Option<[f64; 2]> {
    let point = [latitude, longitude];
    (latitude.is_finite()
        && longitude.is_finite()
        && whorl_model::location::valid_coordinates(point)
        && point != [0.0, 0.0])
    .then_some(point)
}

/// 一次出口探测的完整结果。
///
/// 失败时**也可能带着出口 IP**：Go `risk.go:190-199` 在「HTTP 200 + JSON 解析成功」之后的两条
/// 错误分支仍然返回 `r.Country` / `r.Query`，而 `riskDetect` 是先 `res.ExitIP = exitIP` 再判 err。
/// 请求压根没成功（配置无效 / 超时 / 非 200 / 解析失败）时一律是空 IP —— 不凭空造值。
#[derive(Debug, Clone, Default)]
pub struct ExitProbe {
    /// 探测响应里的国家名（未归一）。
    pub country: String,
    /// 探测响应里的 `query`（出口 IP）。
    pub exit_ip: String,
    /// 探测响应里的城市名。
    pub city: String,
    /// 探测响应里的 IANA 时区。
    pub timezone: String,
    /// 探测响应里的纬度（未提供或无效时为 None）。
    pub latitude: Option<f64>,
    /// 探测响应里的经度（未提供或无效时为 None）。
    pub longitude: Option<f64>,
    /// 探测响应里的 ISP。
    pub isp: String,
    /// `None` = 成功；`Some(文案)` = 失败。
    pub error: Option<String>,
}

/// Go `CheckExit`：经代理 `p` 请求 `endpoint` 取出口信息；8s 硬超时、不直连回退。
pub async fn probe_exit(p: &Proxy, endpoint: &str) -> ExitProbe {
    probe_exit_inner(
        Some(p),
        endpoint,
        Duration::from_secs(5),
        Duration::from_secs(8),
    )
    .await
}

/// 直连出口探测（显式 `.no_proxy()`）：用于未绑代理 / 全局直连模式下探测真实出口时区。
pub async fn probe_direct_exit(endpoint: &str) -> ExitProbe {
    probe_exit_inner(
        None,
        endpoint,
        Duration::from_secs(2),
        Duration::from_secs(3),
    )
    .await
}

/// 出口探测缓存 TTL（`WHORL_EXIT_PROBE_CACHE_SECS`，非法或未设置默认 45 秒；`0` = 禁用缓存）。
fn exit_probe_cache_ttl() -> Duration {
    let secs = std::env::var("WHORL_EXIT_PROBE_CACHE_SECS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(EXIT_PROBE_CACHE_DEFAULT_SECS);
    Duration::from_secs(secs)
}

/// `WHORL_ALIGN_FAIL_CLOSED`（`1` / `true` / `yes`，忽略大小写）开启出口时区 fail-closed 对齐。
#[must_use]
pub fn align_fail_closed_enabled() -> bool {
    align_fail_closed_from(std::env::var("WHORL_ALIGN_FAIL_CLOSED").ok().as_deref())
}

fn align_fail_closed_from(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes"
    )
}

fn url_has_userinfo(raw: &str) -> bool {
    let after_scheme = raw.split_once("://").map_or(raw, |(_, r)| r);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

/// 浏览器实际生效出口路由对应的 HTTP 客户端探测方式。
#[derive(Debug, Clone, PartialEq, Eq)]
enum EffectiveProbeTarget {
    /// 显式 `.no_proxy()` 直连（忽略环境与窗口代理）。
    Direct,
    /// 默认环境/系统代理（不调用 `.no_proxy()`），对应 `system` 且 `proxyServer` 为空。
    SystemEnv,
    /// 严格走指定代理 URL（已转 `socks5h`），不调用 `.no_proxy()`。
    ProxyUrl {
        url: String,
        username: String,
        password: String,
    },
}

impl EffectiveProbeTarget {
    fn from_px(px: Option<&Proxy>) -> Self {
        match px.filter(|p| !p.host.trim().is_empty() && p.port > 0) {
            Some(p) => Self::ProxyUrl {
                url: p.url(),
                username: p.username.clone(),
                password: p.password.clone(),
            },
            None => Self::Direct,
        }
    }

    fn from_route_px(route: Option<&whorl_net::Resolution>, px: Option<&Proxy>) -> Self {
        let Some(res) = route else {
            return Self::from_px(px);
        };
        if res.no_proxy {
            return Self::Direct;
        }
        let server = res.proxy_server.trim();
        if !server.is_empty() {
            let mut username = String::new();
            let mut password = String::new();
            if !url_has_userinfo(server)
                && let Some(p) = px
            {
                let is_bound = res.mode != whorl_model::network::RELAY
                    && (res.source == "bound-proxy" || server == p.url());
                if is_bound && !p.username.is_empty() {
                    username = p.username.clone();
                    password = p.password.clone();
                }
            }
            return Self::ProxyUrl {
                url: server.to_string(),
                username,
                password,
            };
        }
        if res.mode == whorl_model::network::SYSTEM {
            return Self::SystemEnv;
        }
        Self::from_px(px)
    }

    /// 是否为非直连代理出口路由（用于 fail-closed 判定）。
    fn is_proxied(&self) -> bool {
        matches!(self, Self::ProxyUrl { .. } | Self::SystemEnv)
    }

    fn cache_key(&self, endpoint: &str) -> String {
        match self {
            Self::Direct => format!("{endpoint}|direct"),
            Self::SystemEnv => format!("{endpoint}|system"),
            Self::ProxyUrl {
                url,
                username,
                password,
            } => format!("{endpoint}|route|{url}|{username}|{password}"),
        }
    }
}

fn exit_probe_cache() -> &'static Mutex<HashMap<String, (Instant, ExitProbe)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, ExitProbe)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn read_cached_probe(key: &str) -> Option<ExitProbe> {
    let ttl = exit_probe_cache_ttl();
    if ttl.is_zero() {
        return None;
    }
    let mut guard = exit_probe_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, probe)) = guard.get(key) {
        if at.elapsed() <= ttl {
            return Some(probe.clone());
        }
        guard.remove(key);
    }
    None
}

fn write_cached_probe(key: &str, probe: &ExitProbe) {
    if exit_probe_cache_ttl().is_zero() {
        return;
    }
    if probe.error.is_some() || probe.country.trim().is_empty() {
        return;
    }
    let ttl = exit_probe_cache_ttl();
    let mut guard = exit_probe_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard.retain(|_, (at, _)| at.elapsed() <= ttl);
    guard.insert(key.to_string(), (Instant::now(), probe.clone()));
}

async fn probe_exit_inner(
    p: Option<&Proxy>,
    endpoint: &str,
    connect_timeout: Duration,
    req_timeout: Duration,
) -> ExitProbe {
    let target = EffectiveProbeTarget::from_px(p);
    probe_exit_for_target(&target, endpoint, connect_timeout, req_timeout, false).await
}

async fn probe_exit_for_target(
    target: &EffectiveProbeTarget,
    endpoint: &str,
    connect_timeout: Duration,
    req_timeout: Duration,
    use_cache: bool,
) -> ExitProbe {
    probe_exit_for_target_with_urls(
        target,
        endpoint,
        PROBE_IP_CHECK_URLS,
        connect_timeout,
        req_timeout,
        use_cache,
    )
    .await
}

async fn probe_exit_for_target_with_urls(
    target: &EffectiveProbeTarget,
    endpoint: &str,
    default_urls: &[&str],
    connect_timeout: Duration,
    req_timeout: Duration,
    use_cache: bool,
) -> ExitProbe {
    let endpoint = if endpoint.trim().is_empty() {
        DEFAULT_IP_CHECK_URL
    } else {
        endpoint.trim()
    };
    // 默认端点组走 3 站有序单源回退与路由级缓存；自定义 endpoint（如 WHORL_IPCHECK_URL 钩子）不读写缓存。
    let use_default_group = endpoint == DEFAULT_IP_CHECK_URL;
    if use_cache
        && use_default_group
        && let Some(cached) = read_cached_probe(&target.cache_key(endpoint))
    {
        return cached;
    }

    let candidates: Vec<&str> = if endpoint == DEFAULT_IP_CHECK_URL {
        default_urls.to_vec()
    } else {
        vec![endpoint]
    };
    let result = probe_ordered_endpoints(target, &candidates, connect_timeout, req_timeout).await;
    if result.error.is_none() && use_default_group {
        write_cached_probe(&target.cache_key(endpoint), &result);
    }
    result
}

/// 有序单源回退：先请求第 1 站，失败或超时再依次回退下一站；首站成功绝不请求后续站点。
async fn probe_ordered_endpoints(
    target: &EffectiveProbeTarget,
    candidates: &[&str],
    connect_timeout: Duration,
    req_timeout: Duration,
) -> ExitProbe {
    if candidates.is_empty() {
        return ExitProbe {
            error: Some("请求失败: 出口探测未返回结果".to_string()),
            ..ExitProbe::default()
        };
    }
    let deadline = Instant::now() + req_timeout;
    let mut last: Option<ExitProbe> = None;
    for (idx, url) in candidates.iter().enumerate() {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline - now;
        let left = u32::try_from(candidates.len() - idx).unwrap_or(1);
        let budget = (remaining / left)
            .max(Duration::from_millis(50))
            .min(remaining);
        let res = probe_exit_single(
            target,
            url,
            connect_timeout.min(budget),
            budget.max(Duration::from_millis(50)),
        )
        .await;
        if res.error.is_none() {
            return res;
        }
        last = Some(res);
    }
    last.unwrap_or_else(|| ExitProbe {
        error: Some("请求失败: 出口探测未返回结果".to_string()),
        ..ExitProbe::default()
    })
}

async fn probe_exit_single(
    target: &EffectiveProbeTarget,
    endpoint: &str,
    connect_timeout: Duration,
    req_timeout: Duration,
) -> ExitProbe {
    let fail = |msg: String| ExitProbe {
        error: Some(msg),
        ..ExitProbe::default()
    };
    if !endpoint_scheme_allowed(endpoint) {
        return fail("出口探测端点必须使用 HTTPS".to_string());
    }
    let mut builder = reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .timeout(req_timeout);
    match target {
        EffectiveProbeTarget::Direct => {
            // 直连探测忽略环境代理，保证量到的是直连真实出口。
            builder = builder.no_proxy();
        }
        EffectiveProbeTarget::SystemEnv => {
            // 跟随系统/环境代理：绝不调用 `.no_proxy()`（它会清空全部代理配置）。
        }
        EffectiveProbeTarget::ProxyUrl {
            url,
            username,
            password,
        } => {
            let proxy_url = whorl_net::proxy::reqwest_proxy_url(url);
            let proxy = match reqwest::Proxy::all(&proxy_url) {
                Ok(px) => px.no_proxy(None),
                Err(e) => return fail(format!("代理配置无效: {e}")),
            };
            let mut proxy = proxy;
            if !username.is_empty() {
                proxy = proxy.basic_auth(username, password);
            }
            builder = builder.proxy(proxy);
        }
    }
    let client = match builder.build() {
        Ok(c) => c,
        Err(e) => return fail(format!("代理配置无效: {e}")),
    };
    let req = match client
        .get(endpoint)
        .header("User-Agent", whorl_net::proxy::DEFAULT_PROBE_USER_AGENT)
        .build()
    {
        Ok(r) => r,
        Err(e) => return fail(format!("构造请求失败: {e}")),
    };
    let mut resp = match tokio::time::timeout(req_timeout, client.execute(req)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            return fail(format!("请求失败: {}", whorl_net::proxy::error_chain(&e)));
        }
        Err(_) => return fail("请求失败: 操作超时".to_string()),
    };
    let status = resp.status().as_u16();
    let mut body: Vec<u8> = Vec::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(8), resp.chunk()).await {
            Ok(Ok(Some(chunk))) => {
                let room = 64 * 1024 - body.len();
                if room == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..chunk.len().min(room)]);
            }
            Ok(Ok(None)) => break,
            Ok(Err(e)) => return fail(format!("读响应失败: {e}")),
            Err(_) => return fail("读响应失败: 操作超时".to_string()),
        }
    }
    if status != 200 {
        return fail(format!("出口探测 HTTP {status}"));
    }
    let r: ExitInfo = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return fail(format!("解析响应失败: {e}")),
    };
    if (!r.status.is_empty() && r.status != "success") || r.success == Some(false) {
        let msg = if r.message.is_empty() {
            "探测服务返回失败".to_string()
        } else {
            r.message.clone()
        };
        return r.into_probe(Some(msg));
    }
    if r.country.trim().is_empty() {
        // Go `return "", r.Query, fmt.Errorf(...)`：国家空，但出口 IP 照样带。
        return r.into_probe(Some("探测响应没有 country 字段".to_string()));
    }
    r.into_probe(None)
}

/// 出口探测端点白名单：`https://`，或本机回环 `http://`（本地 mock 测试用）。
fn endpoint_scheme_allowed(endpoint: &str) -> bool {
    if endpoint.starts_with("https://") {
        return true;
    }
    let Some(rest) = endpoint.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(h) = hostport.strip_prefix('[') {
        h.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Go `CheckExit` 的 `Result` 形态（只需要成功/失败两态的调用方用这个）。
///
/// # Errors
/// 返回与 Go 逐字一致的中文错误文案（或底层 reqwest 错误串）。
pub async fn check_exit(p: &Proxy, endpoint: &str) -> Result<(String, String), String> {
    let r = probe_exit(p, endpoint).await;
    match r.error {
        Some(e) => Err(e),
        None => Ok((r.country, r.exit_ip)),
    }
}

// ---- 持久化 ----

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct WindowRisk {
    #[serde(
        default,
        rename = "lastCountry",
        skip_serializing_if = "String::is_empty"
    )]
    last_country: String,
    #[serde(
        default,
        rename = "lastExitIp",
        skip_serializing_if = "String::is_empty"
    )]
    last_exit_ip: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    events: Vec<RiskEvent>,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct RiskFile {
    #[serde(default)]
    version: i64,
    #[serde(default)]
    windows: HashMap<String, WindowRisk>,
}

/// 持久化的 risk 状态（每窗口 lastCountry/lastExitIP + events），落盘 `<home>/risk-events.json`。
#[derive(Debug)]
pub struct RiskStore {
    path: String,
    windows: Mutex<HashMap<String, WindowRisk>>,
}

impl RiskStore {
    /// Go `OpenRiskStore`：home 为空 → 纯内存；读盘失败按空状态继续；损坏文件改名 `.corrupt`。
    #[must_use]
    pub fn open(home: &str) -> Self {
        let mut store = Self {
            path: String::new(),
            windows: Mutex::new(HashMap::new()),
        };
        if home.is_empty() {
            return store;
        }
        let path = std::path::Path::new(home).join("risk-events.json");
        store.path = path.to_string_lossy().into_owned();
        let raw = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!("[whorl] 读 risk-events.json 失败（按空状态继续）: {e}");
                }
                return store;
            }
        };
        match serde_json::from_slice::<RiskFile>(&raw) {
            Ok(f) => {
                let mut g = store
                    .windows
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for (id, wr) in f.windows {
                    g.insert(id, wr);
                }
            }
            Err(e) => {
                tracing::warn!(
                    "[whorl] risk-events.json 解析失败（按空状态继续，原文件改名留档）: {e}"
                );
                let _ = fs::rename(&path, format!("{}.corrupt", path.display()));
            }
        }
        store
    }

    /// 取窗口的 `(lastCountry, lastExitIp, events)` 副本。
    #[must_use]
    pub fn snapshot(&self, window_id: &str) -> (String, String, Vec<RiskEvent>) {
        let g = self
            .windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match g.get(window_id) {
            Some(wr) => (
                wr.last_country.clone(),
                wr.last_exit_ip.clone(),
                wr.events.clone(),
            ),
            None => (String::new(), String::new(), Vec::new()),
        }
    }

    fn accept_exit(
        &self,
        window_id: &str,
        country: &str,
        exit_ip: &str,
        initial: bool,
    ) -> Result<(), String> {
        {
            let mut g = self
                .windows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let wr = g.entry(window_id.to_string()).or_default();
            if initial
                && !wr.last_country.is_empty()
                && (!wr.last_exit_ip.is_empty() || wr.last_country != country)
            {
                return Ok(());
            }
            wr.last_country = country.to_string();
            if !exit_ip.is_empty() {
                wr.last_exit_ip = exit_ip.to_string();
            }
        }
        self.save()
    }

    fn record_event(&self, window_id: &str, ev: RiskEvent) -> Result<(), String> {
        {
            let mut g = self
                .windows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let events = &mut g.entry(window_id.to_string()).or_default().events;
            events.push(ev);
            if events.len() > MAX_RISK_EVENTS {
                events.drain(0..events.len() - MAX_RISK_EVENTS);
            }
        }
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        if self.path.is_empty() {
            return Ok(());
        }
        let path = std::path::Path::new(&self.path);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let f = {
            let g = self
                .windows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            RiskFile {
                version: RISK_FILE_VERSION,
                windows: g.clone(),
            }
        };
        let body = serde_json::to_string_pretty(&f).map_err(|e| e.to_string())?;
        let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        let tmp = dir.join(format!(
            ".risk-events-{}-{}.tmp",
            std::process::id(),
            whorl_model::now_millis()
        ));
        fs::write(&tmp, body.as_bytes()).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            e.to_string()
        })
    }

    fn list(&self, window_id: &str) -> Vec<RiskEvent> {
        self.snapshot(window_id).2
    }

    /// 一次性在单把锁内汇总所有窗口的 `{"count": n, "last": event}`（空事件窗口不收录）。
    fn summary_map(&self) -> HashMap<String, Value> {
        let g = self
            .windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out = HashMap::new();
        for (id, wr) in g.iter() {
            if let Some(last) = wr.events.last() {
                out.insert(
                    id.clone(),
                    json!({"count": wr.events.len(), "last": last.to_value(), "changed": risk_changed(wr)}),
                );
            }
        }
        out
    }
}

/// 按 home 缓存 `RiskStore`（同一数据目录的多个 App 共享内存态）。
pub fn open_risk_store(home: &str) -> &'static RiskStore {
    static STORES: OnceLock<Mutex<HashMap<String, &'static RiskStore>>> = OnceLock::new();
    let reg = STORES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = reg
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(st) = g.get(home) {
        return st;
    }
    let leaked: &'static RiskStore = Box::leak(Box::new(RiskStore::open(home)));
    g.insert(home.to_string(), leaked);
    leaked
}

/// Go `s.riskStore()`：home = `app.home()`。
#[must_use]
pub fn risk_store(app: &RiskEnv) -> &'static RiskStore {
    open_risk_store(app.home.to_string_lossy().as_ref())
}

/// Go `riskSummary`：`{"count":n,"last":event}`；无事件返回 None（omitempty 缺省）。
#[must_use]
pub fn risk_summary(app: &RiskEnv, window_id: &str) -> Option<Value> {
    let events = risk_store(app).list(window_id);
    if events.is_empty() {
        return None;
    }
    let last_ref = events.last()?;
    let last_country = risk_store(app).snapshot(window_id).0;
    let changed = risk_changed_in(&last_country, last_ref);
    let last = last_ref.to_value();
    Some(json!({"count": events.len(), "last": last, "changed": changed}))
}

fn country_eq(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn risk_changed_in(last_country: &str, ev: &RiskEvent) -> bool {
    let from = ev.from.trim();
    let to = ev.to.trim();
    let cur = last_country.trim();
    if to.is_empty() {
        return false;
    }
    if !cur.is_empty() {
        return !country_eq(cur, to);
    }
    !country_eq(from, to)
}

fn risk_changed(wr: &WindowRisk) -> bool {
    wr.events
        .last()
        .is_some_and(|ev| risk_changed_in(&wr.last_country, ev))
}

/// 批量 `riskSummary` 映射（供列表接口一次加锁汇总，结果与逐条 [`risk_summary`] 一致）。
#[must_use]
pub fn risk_summaries(app: &RiskEnv) -> HashMap<String, Value> {
    risk_store(app).summary_map()
}

/// 首次采样只在启动成功后生效。丢弃失败或取消的请求不会改变出口基线。
#[derive(Debug, Clone)]
pub struct PendingBaseline {
    store: &'static RiskStore,
    window_id: String,
    country: String,
    exit_ip: String,
}

impl PendingBaseline {
    pub fn commit(self) {
        if let Err(e) = self
            .store
            .accept_exit(&self.window_id, &self.country, &self.exit_ip, true)
        {
            tracing::warn!(window = %self.window_id, "[whorl] risk 基线落盘失败: {e}");
        }
    }
}

/// 一次归属地检测的完整结果（Go `riskCheckResult`）。
#[derive(Debug, Clone, Default)]
pub struct RiskCheckResult {
    /// 这次是否真的检测了（开关没开 / 无代理 / 直连 → false）。
    pub checked: bool,
    /// 风险提示（`riskWarning` 形状）；无风险/基线以外为 None。
    pub warning: Option<Value>,
    /// 首次采样（只打基线）。
    pub baseline: bool,
    pub pending_baseline: Option<PendingBaseline>,
    /// 检测失败的错误文案。
    pub error: String,
    /// 上次记录的国家码。
    pub from: String,
    /// 上次记录的出口 IP。
    pub prev_exit_ip: String,
    /// 本次出口国家码。
    pub to: String,
    /// 出口 IP。
    pub exit_ip: String,
    /// 本次探测到的国家名（未归一，便于回写代理缓存）。
    pub country: String,
    /// 本次探测到的城市名。
    pub city: String,
    /// 本次探测到的 ISP。
    pub isp: String,
    /// 本次探测到的出口时区。
    pub exit_timezone: String,
    pub exit_latitude: Option<f64>,
    pub exit_longitude: Option<f64>,
    /// 本次出口探测完整结果（供 open 确认后复用，避免二次探测）。
    pub probe: Option<ExitProbe>,
}

/// Go `riskDetect`：open 前 / 手动重检的核心。
pub async fn risk_detect(app: &RiskEnv, win: &Window, px: Option<&Proxy>) -> RiskCheckResult {
    risk_detect_with_options(app, win, px, false).await
}

/// `risk_detect` 的可选忽略开关版本：`ignore_switch = true` 时（手动 `force` / `align` 核验）
/// 跳过 `ip_location_pause_switch`，未绑定代理或全局直连时也探测当前实际出口（兼容 TUN / 流量分流）。
pub async fn risk_detect_with_options(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
    ignore_switch: bool,
) -> RiskCheckResult {
    risk_detect_for_route(app, win, px, None, ignore_switch).await
}

/// 路由一致的出口归属地检测：`route` 为浏览器实际生效的 `Resolution`，避免 relay/direct/system 探测错配。
pub async fn risk_detect_for_route(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
    route: Option<&whorl_net::Resolution>,
    ignore_switch: bool,
) -> RiskCheckResult {
    let mut res = RiskCheckResult::default();
    if !ignore_switch && !win.ip_location_pause_switch {
        return res;
    }
    let target = EffectiveProbeTarget::from_route_px(route, px);
    // 未给出 route 时沿用旧逻辑（只有带有效 host 的绑定代理才探测，除非 ignore_switch）；
    // 给出 route 时以浏览器实际生效路由为准。
    if !ignore_switch {
        let eligible = match route {
            Some(_) => target.is_proxied() || px.is_some_and(|p| !p.host.trim().is_empty()),
            None => px.is_some_and(|p| !p.host.trim().is_empty()),
        };
        if !eligible {
            return res;
        }
    }
    res.checked = true;
    // Go `risk.go:428-433`：`res.ExitIP = exitIP` 先赋值、再判 err —— 探测失败（status 非
    // success / country 缺失）时响应里照样带 exitIp，UI 的「出口变化」事件表才拿得到出口 IP。
    // 手动 risk-check（ignore_switch=true）跳过缓存强制实时探测；open 启动闸门允许复用短缓存。
    let probe = probe_exit_for_target(
        &target,
        &ip_check_endpoint_with(&app.risk_check_endpoint),
        Duration::from_secs(5),
        Duration::from_secs(8),
        !ignore_switch,
    )
    .await;
    res.exit_ip = probe.exit_ip.clone();
    if let Some(e) = &probe.error {
        res.probe = Some(probe.clone());
        res.error = e.clone();
        return res;
    }
    res.probe = Some(probe.clone());
    res.country = probe.country.clone();
    res.city = probe.city;
    res.isp = probe.isp;
    res.exit_timezone = whorl_fpgen::canonical_timezone_name(&probe.timezone);
    res.exit_latitude = probe.latitude;
    res.exit_longitude = probe.longitude;
    let to = normalize_country(&probe.country);
    res.to = to.clone();
    let store = risk_store(app);
    let (last, last_ip, _) = store.snapshot(&win.id);
    res.from = last.clone();
    res.prev_exit_ip = last_ip.clone();
    if to.is_empty() {
        res.error = format!("出口归属地无法识别: {}", probe.country);
        return res;
    }
    let (changed, from, to_code) = detect_exit_risk(&last, &to, &res.exit_ip);
    if last.is_empty() || (!changed && last_ip.is_empty() && !res.exit_ip.is_empty()) {
        res.pending_baseline = Some(PendingBaseline {
            store,
            window_id: win.id.clone(),
            country: to_code.clone(),
            exit_ip: res.exit_ip.clone(),
        });
    }
    if last.is_empty() {
        res.baseline = true;
        res.warning = Some(warning_value(
            "ip_location_baseline",
            "",
            &to_code,
            whorl_model::now_millis(),
            &res.exit_ip,
            &format!("首次记录出口归属地：{to_code}"),
            win.ip_change_notice_switch,
            true,
        ));
        return res;
    }
    if !changed {
        if detect_exit_ip_change(&last_ip, &res.exit_ip) {
            res.warning = Some(exit_change_warning_value(
                &last_ip,
                &res.exit_ip,
                &last_ip,
                &res.exit_ip,
                "出口 IP 发生变化",
                win.ip_change_notice_switch,
            ));
        }
        res.to = to_code;
        return res;
    }
    let now = whorl_model::now_millis();
    let ev = RiskEvent {
        kind: "ip_country_changed".to_string(),
        from: from.clone(),
        to: to_code.clone(),
        at: now,
        exit_ip: res.exit_ip.clone(),
        message: format!("出口国家变化：{from} → {to_code}"),
    };
    if let Err(e) = store.record_event(&win.id, ev.clone()) {
        tracing::warn!(window = %win.id, "[whorl] risk 事件落盘失败: {e}");
    }
    res.from = from.clone();
    res.to = to_code.clone();
    res.warning = Some(warning_value(
        &ev.kind,
        &from,
        &to_code,
        ev.at,
        &res.exit_ip,
        &ev.message,
        win.ip_change_notice_switch,
        false,
    ));
    res
}

/// `startRiskScan` 的等待句柄：`wait().await` 最多等 10s，检测出错或超时 → None。
pub struct RiskWait {
    rx: Option<tokio::sync::oneshot::Receiver<Option<Value>>>,
}

impl RiskWait {
    /// 取回 `riskWarning`（open 路径在启动内核后顺手取）。
    pub async fn wait(self) -> Option<Value> {
        let rx = self.rx?;
        match tokio::time::timeout(Duration::from_secs(10), rx).await {
            Ok(Ok(v)) => v,
            _ => None,
        }
    }
}

/// Go `startRiskScan`：与内核启动并行跑一次 `risk_detect`（独立 8s+500ms 超时生命周期）。
#[must_use]
pub fn start_risk_scan(app: &Arc<RiskEnv>, win: &Window, px: Option<&Proxy>) -> RiskWait {
    spawn_risk_scan(app, win, px)
}

/// 启动前出口探测对齐：未手工锁定时区/语言时，按真实出口 IP 的时区写窗口时区与语言并落盘。
///
/// 与 `ip_location_pause_switch` 归属地闸门相互独立：本函数是 best-effort 对齐（总预算 ≤3.5s），
/// 探测失败或超时保留窗口原声明值，绝不阻断启动。
pub async fn align_for_launch(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
    _via_direct: bool,
) -> Window {
    align_for_launch_with_probe(app, win, px, _via_direct, None).await
}

/// 与 [`align_for_launch`] 相同，但允许复用刚在 `risk_detect` 中拿到的出口探测结果，
/// 避免单次 `open` 串行发两次重复出口请求。
pub async fn align_for_launch_with_probe(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
    _via_direct: bool,
    reused_probe: Option<&ExitProbe>,
) -> Window {
    align_for_launch_checked(app, win, px, None, reused_probe)
        .await
        .unwrap_or_else(|_| win.clone())
}

/// 路由一致的启动前对齐：严格按浏览器实际生效的 `route`（relay / system / direct / bound-proxy）探测出口，
/// 复用 `reused_probe` 对齐时区、语言与定位并回写 store。
///
/// # Errors
/// 严格模式下无法确定时区、探测期间绑定或代理变更、写入失败时返回错误。
pub async fn align_for_launch_checked(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
    route: Option<&whorl_net::Resolution>,
    reused_probe: Option<&ExitProbe>,
) -> Result<Window, String> {
    let target = EffectiveProbeTarget::from_route_px(route, px);
    // 定位几何：只要 route 指示非直连代理（或 px 可用）就允许注入出口坐标；
    // `res.no_proxy == true`（全局直连覆盖绑定代理）时不注入出口坐标。
    let has_proxy_exit = match route {
        Some(res) => !res.no_proxy && target.is_proxied(),
        None => has_usable_proxy(px),
    };
    if !app.preopen_locale_align {
        let exit_coords = exit_probe_coords(
            &probe_or_fetch_for_geo_only(app, win, &target, has_proxy_exit, reused_probe).await,
        );
        let mut out = win.clone();
        out.geolocation_override = location::launch_geolocation(win, has_proxy_exit, exit_coords);
        return Ok(out);
    }
    let tz_auto = win.auto_timezone_on() && !win.timezone_manual;
    let lang_auto = !win.language_manual;
    if !tz_auto && !lang_auto {
        let exit_coords = exit_probe_coords(
            &probe_or_fetch_for_geo_only(app, win, &target, has_proxy_exit, reused_probe).await,
        );
        let mut out = win.clone();
        out.geolocation_override = location::launch_geolocation(win, has_proxy_exit, exit_coords);
        return Ok(out);
    }
    let probe = if let Some(p) =
        reused_probe.filter(|p| p.error.is_none() && !p.timezone.trim().is_empty())
    {
        p.clone()
    } else {
        fetch_exit_probe_for_target(app, &target).await
    };

    // 实时探测失败或无时区时回退到代理缓存的时区（若有）。
    let mut exit_tz = whorl_fpgen::canonical_timezone_name(&probe.timezone);
    if probe.error.is_some() || !whorl_consistency::is_valid_timezone(&exit_tz) {
        exit_tz.clear();
    }
    if exit_tz.is_empty()
        && let Some(p) = px
    {
        let cached = whorl_fpgen::canonical_timezone_name(&p.timezone);
        if whorl_consistency::is_valid_timezone(&cached) {
            exit_tz = cached;
        }
    }
    if exit_tz.is_empty() {
        if align_fail_closed_enabled() && tz_auto && target.is_proxied() {
            return Err(
                "出口时区无法确定，已按 WHORL_ALIGN_FAIL_CLOSED 拒绝启动以防时区与出口不匹配"
                    .to_string(),
            );
        }
        let mut out = win.clone();
        out.geolocation_override =
            location::launch_geolocation(win, has_proxy_exit, exit_probe_coords(&probe));
        return Ok(out);
    }

    let mut updated = save_alignment(app, win, px, &probe, &exit_tz, false)?;
    updated.geolocation_override =
        location::launch_geolocation(win, has_proxy_exit, exit_probe_coords(&probe));
    Ok(updated)
}

// 在同一次写锁下核对探测时的绑定和连接信息，避免恢复已删代理或覆盖用户编辑。
fn save_alignment(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
    probe: &ExitProbe,
    exit_tz: &str,
    confirmed: bool,
) -> Result<Window, String> {
    use whorl_store::StoreError;
    let conflict = || StoreError::Other("出口探测期间代理或绑定已变更，请重新打开窗口".into());
    app.store
        .try_update(|data| {
            let w = data
                .windows
                .iter_mut()
                .find(|w| w.id == win.id)
                .ok_or_else(|| StoreError::Other("窗口不存在".into()))?;
            if w.proxy_id != win.proxy_id || w.proxy_id != px.map_or("", |p| p.id.as_str()) {
                return Err(conflict());
            }
            let now = whorl_model::now_millis();
            if let Some(snapshot) = px.filter(|p| !p.id.is_empty()) {
                let p = data
                    .proxies
                    .iter_mut()
                    .find(|p| p.id == snapshot.id)
                    .ok_or_else(conflict)?;
                if p.created_at != snapshot.created_at
                    || whorl_model::lock::proxy_endpoint_changed(p, snapshot)
                {
                    return Err(conflict());
                }
                if probe.error.is_none()
                    && (confirmed
                        || p.timezone != exit_tz
                        || (!probe.exit_ip.is_empty() && p.exit_ip != probe.exit_ip))
                {
                    p.timezone = exit_tz.to_string();
                    if probe.exit_ip.parse::<std::net::IpAddr>().is_ok() {
                        p.exit_ip.clone_from(&probe.exit_ip);
                    }
                    if !probe.country.is_empty() {
                        p.country.clone_from(&probe.country);
                    }
                    if confirmed {
                        if !probe.city.is_empty() {
                            p.city.clone_from(&probe.city);
                        }
                        if !probe.isp.is_empty() {
                            p.isp.clone_from(&probe.isp);
                        }
                        p.last_check_ok = true;
                        p.last_check_at = now;
                        p.last_error.clear();
                    }
                    p.updated_at = now;
                }
            }
            if confirmed {
                w.timezone_manual = false;
                w.language_manual = false;
                w.set_auto_timezone(true);
            }
            if w.auto_timezone_on() && !w.timezone_manual {
                w.timezone = exit_tz.to_string();
            }
            if !w.language_manual {
                let cands = whorl_fpgen::expected_locales_for(&w.timezone);
                if !cands.is_empty()
                    && (confirmed
                        || w.language_view.is_empty()
                        || !whorl_fpgen::locale_allowed_for_timezone(&w.language_view, &w.timezone))
                {
                    w.language_view = cands[0].clone();
                }
            }
            w.updated_at = now;
            Ok(w.clone())
        })
        .map_err(|e| e.to_string())
}

/// 用户确认出口变更后：强制按当前出口探测结果更新代理缓存与窗口时区/语言，落盘后再返回最新窗口。
pub async fn align_after_exit_confirmed(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
) -> Result<(Window, ExitProbe), String> {
    align_after_exit_confirmed_for_route(app, win, px, None).await
}

/// 路由一致的确认出口变更后对齐：严格按 `route` 探测出口并回写时区/语言。
pub async fn align_after_exit_confirmed_for_route(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
    route: Option<&whorl_net::Resolution>,
) -> Result<(Window, ExitProbe), String> {
    let endpoint = ip_check_endpoint_with(&app.risk_check_endpoint);
    let target = EffectiveProbeTarget::from_route_px(route, px);
    let probe = probe_exit_for_target(
        &target,
        &endpoint,
        Duration::from_secs(5),
        Duration::from_secs(8),
        false,
    )
    .await;
    if let Some(err) = &probe.error {
        return Err(format!("确认出口变化后重新探测失败: {err}"));
    }
    let exit_tz = whorl_fpgen::canonical_timezone_name(&probe.timezone);
    let exit_tz_valid = !exit_tz.is_empty() && whorl_consistency::is_valid_timezone(&exit_tz);
    if !exit_tz_valid {
        return Err(format!(
            "确认出口变化后未能识别出口时区（{}），已取消打开",
            probe.country
        ));
    }

    let updated = save_alignment(app, win, px, &probe, &exit_tz, true)?;

    let country = normalize_country(&probe.country);
    if !country.is_empty() {
        risk_store(app)
            .accept_exit(&win.id, &country, &probe.exit_ip, false)
            .map_err(|e| format!("保存已确认出口失败: {e}"))?;
    }

    Ok((updated, probe))
}

/// 计算当次启动的定位覆盖（供 CLI / MCP 等不走 HTTP open 的入口复用同一套规则）。
pub async fn resolve_launch_geolocation(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
) -> Option<[f64; 2]> {
    align_for_launch(app, win, px, false)
        .await
        .geolocation_override
}

fn has_usable_proxy(px: Option<&Proxy>) -> bool {
    px.is_some_and(|p| !p.host.trim().is_empty() && p.port > 0)
}

fn exit_probe_coords(probe: &ExitProbe) -> Option<(f64, f64)> {
    if probe.error.is_some() {
        return None;
    }
    match (probe.latitude, probe.longitude) {
        (Some(lat), Some(lon)) => Some((lat, lon)),
        _ => None,
    }
}

async fn fetch_exit_probe_for_target(app: &RiskEnv, target: &EffectiveProbeTarget) -> ExitProbe {
    let endpoint = ip_check_endpoint_with(&app.preopen_align_endpoint);
    probe_exit_for_target(
        target,
        &endpoint,
        Duration::from_secs(2),
        Duration::from_millis(3200),
        true,
    )
    .await
}

async fn probe_or_fetch_for_geo_only(
    app: &RiskEnv,
    win: &Window,
    target: &EffectiveProbeTarget,
    has_proxy_exit: bool,
    reused_probe: Option<&ExitProbe>,
) -> ExitProbe {
    if win.geolocation_override.is_some() || win.location != location::AUTO_IP || !has_proxy_exit {
        return ExitProbe::default();
    }
    if let Some(p) = reused_probe.filter(|p| p.error.is_none()) {
        return p.clone();
    }
    fetch_exit_probe_for_target(app, target).await
}

/// `risk_detect` 带独立超时的版本（Go 的 goroutine 里 `context.WithTimeout(8.5s)`）。
pub async fn risk_detect_with_timeout(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
) -> RiskCheckResult {
    risk_detect_with_options_timeout(app, win, px, false).await
}

/// `risk_detect_with_options` 带 8500ms 独立超时的版本。
pub async fn risk_detect_with_options_timeout(
    app: &RiskEnv,
    win: &Window,
    px: Option<&Proxy>,
    ignore_switch: bool,
) -> RiskCheckResult {
    match tokio::time::timeout(
        Duration::from_millis(8500),
        risk_detect_with_options(app, win, px, ignore_switch),
    )
    .await
    {
        Ok(r) => r,
        Err(_) => RiskCheckResult {
            checked: true,
            error: "操作超时".to_string(),
            ..RiskCheckResult::default()
        },
    }
}

/// 供 open 路径使用的异步扫描（spawn + 10s 等待，语义同 [`start_risk_scan`]）。
#[must_use]
pub fn spawn_risk_scan(app: &Arc<RiskEnv>, win: &Window, px: Option<&Proxy>) -> RiskWait {
    if !win.ip_location_pause_switch || px.is_none_or(|p| p.host.is_empty()) {
        return RiskWait { rx: None };
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return RiskWait { rx: None };
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app = Arc::clone(app);
    let win = win.clone();
    let px = px.cloned();
    handle.spawn(async move {
        let res = risk_detect_with_timeout(&app, &win, px.as_ref()).await;
        if res.error.is_empty() {
            let _ = tx.send(res.warning);
        } else {
            tracing::warn!(
                "[whorl] 窗口 {}: 出口归属地探测失败（不影响本次打开）: {}",
                win.id,
                res.error
            );
            let _ = tx.send(None);
        };
    });
    let _ = Instant::now();
    RiskWait { rx: Some(rx) }
}

/// 供 server-runtime 调用的默认入口：带独立超时、spawn 执行、10s 等待。
#[must_use]
pub fn risk_scan(app: &Arc<RiskEnv>, win: &Window, px: Option<&Proxy>) -> RiskWait {
    spawn_risk_scan(app, win, px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_exit_risk_pure() {
        assert_eq!(
            detect_exit_risk("", "US", "1.2.3.4"),
            (false, String::new(), "US".into())
        );
        assert_eq!(
            detect_exit_risk("US", "us", "1.2.3.4"),
            (false, "US".into(), "us".into())
        );
        assert_eq!(
            detect_exit_risk("US", "DE", "1.2.3.4"),
            (true, "US".into(), "DE".into())
        );
        assert_eq!(
            detect_exit_risk("US", "  ", "1.2.3.4"),
            (false, String::new(), String::new())
        );
    }

    #[test]
    fn normalize_country_maps_names() {
        assert_eq!(normalize_country("United States"), "US");
        assert_eq!(normalize_country("德国"), "DE");
        assert_eq!(normalize_country("US"), "US");
        assert_eq!(normalize_country("Atlantis"), "Atlantis");
        assert_eq!(normalize_country("  "), "");
    }

    #[test]
    fn store_persists_and_caps_events() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().to_string_lossy().into_owned();
        let st = RiskStore::open(&home);
        assert!(st.accept_exit("w1", "US", "1.1.1.1", true).is_ok());
        for i in 0..(MAX_RISK_EVENTS + 5) {
            let ev = RiskEvent {
                kind: "ip_country_changed".into(),
                from: "US".into(),
                to: "DE".into(),
                at: i as i64,
                exit_ip: String::new(),
                message: String::new(),
            };
            st.record_event("w1", ev).expect("record");
        }
        let again = RiskStore::open(&home);
        let (last, ip, events) = again.snapshot("w1");
        assert_eq!(last, "US");
        assert_eq!(ip, "1.1.1.1");
        assert_eq!(events.len(), MAX_RISK_EVENTS);
        assert_eq!(
            events.last().map(|e| e.at),
            Some((MAX_RISK_EVENTS + 4) as i64)
        );
    }

    #[test]
    fn corrupt_file_is_quarantined() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("risk-events.json"), b"{bad").expect("write");
        let st = RiskStore::open(dir.path().to_string_lossy().as_ref());
        assert!(st.snapshot("x").2.is_empty());
        assert!(dir.path().join("risk-events.json.corrupt").exists());
    }

    async fn spawn_mock_http_proxy(body: &'static str) -> (u16, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock proxy");
        let port = listener.local_addr().expect("local addr").port();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 1024];
                    loop {
                        match tokio::time::timeout(Duration::from_secs(5), sock.read(&mut tmp))
                            .await
                        {
                            Ok(Ok(n)) if n > 0 => {
                                buf.extend_from_slice(&tmp[..n]);
                                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                            _ => return,
                        }
                    }
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (port, handle)
    }

    #[tokio::test]
    async fn probe_and_detect_via_local_mock_proxy() {
        let body = r#"{"status":"success","country":"United States","query":"203.0.113.7","timezone":"America/Los_Angeles","city":"Los Angeles","isp":"Example Net"}"#;
        let (port, handle) = spawn_mock_http_proxy(body).await;
        let endpoint = format!("http://127.0.0.1:{port}/json");
        let px = Proxy {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: i64::from(port),
            ..Proxy::default()
        };
        let probed = probe_exit(&px, &endpoint).await;
        assert_eq!(probed.error, None);
        assert_eq!(probed.country, "United States");
        assert_eq!(probed.exit_ip, "203.0.113.7");
        assert_eq!(probed.city, "Los Angeles");
        assert_eq!(probed.timezone, "America/Los_Angeles");
        assert_eq!(probed.isp, "Example Net");

        let dir = tempfile::tempdir().expect("tempdir");
        let store = whorl_store::Store::open(dir.path()).expect("store");
        let app = RiskEnv {
            preopen_locale_align: false,
            risk_check_endpoint: endpoint,
            ..RiskEnv::new(store)
        };
        let win = Window {
            id: "w-risk-proxy".into(),
            ip_location_pause_switch: false,
            ..Window::default()
        };
        // 默认忽略开关=false：开关关闭时不探测。
        let skipped = risk_detect_with_options(&app, &win, Some(&px), false).await;
        assert!(!skipped.checked);
        // 只探测不更新已接受的基线。
        let res = risk_detect_with_options(&app, &win, Some(&px), true).await;
        assert!(risk_store(&app).snapshot(&win.id).0.is_empty());
        res.pending_baseline.expect("首次采样").commit();
        assert_eq!(risk_store(&app).snapshot(&win.id).1, "203.0.113.7");
        assert!(res.checked);
        assert!(res.error.is_empty(), "{}", res.error);
        assert_eq!(res.country, "United States");
        assert_eq!(res.city, "Los Angeles");
        assert_eq!(res.isp, "Example Net");
        assert_eq!(res.exit_timezone, "America/Los_Angeles");
        assert_eq!(res.to, "US");
        handle.abort();
    }

    #[tokio::test]
    async fn probe_exit_supports_ipwho_is_and_rejects_non_loopback_http() {
        assert_eq!(DEFAULT_IP_CHECK_URL, "https://ipwho.is/");
        let body = r#"{"ip":"198.51.100.23","success":true,"country":"Germany","city":"Berlin","timezone":{"id":"Europe/Berlin"},"connection":{"isp":"Example DE"}}"#;
        let (port, handle) = spawn_mock_http_proxy(body).await;
        let endpoint = format!("http://127.0.0.1:{port}/");
        let px = Proxy {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: i64::from(port),
            ..Proxy::default()
        };
        let probed = probe_exit(&px, &endpoint).await;
        assert_eq!(probed.error, None, "{probed:?}");
        assert_eq!(probed.exit_ip, "198.51.100.23");
        assert_eq!(probed.country, "Germany");
        assert_eq!(probed.city, "Berlin");
        assert_eq!(probed.timezone, "Europe/Berlin");
        assert_eq!(probed.isp, "Example DE");
        handle.abort();

        // 非回环 http:// 直接拒绝，不发请求。
        for bad in [
            "http://example.com/",
            "http://8.8.8.8/json",
            "http://127.0.0.1.evil.com/",
            "ftp://127.0.0.1/",
        ] {
            let p = probe_exit(&px, bad).await;
            assert_eq!(
                p.error.as_deref(),
                Some("出口探测端点必须使用 HTTPS"),
                "{bad}: {p:?}"
            );
        }
        // 字符串 timezone 与非 IP 字符串 exit_ip：timezone 兼容，exit_ip 置空。
        let body2 = r#"{"ip":"not-an-ip","success":true,"country":"Japan","timezone":"Asia/Tokyo","connection":{"isp":"X"}}"#;
        let (port2, handle2) = spawn_mock_http_proxy(body2).await;
        let endpoint2 = format!("http://localhost:{port2}/");
        let probed2 = probe_direct_exit(&endpoint2).await;
        assert_eq!(probed2.error, None, "{probed2:?}");
        assert_eq!(probed2.exit_ip, "");
        assert_eq!(probed2.timezone, "Asia/Tokyo");
        assert_eq!(probed2.isp, "X");
        handle2.abort();

        // success: false 视为失败。
        let body3 = r#"{"success":false,"message":"invalid query","ip":"192.0.2.1"}"#;
        let (port3, handle3) = spawn_mock_http_proxy(body3).await;
        let endpoint3 = format!("http://127.0.0.1:{port3}/");
        let probed3 = probe_direct_exit(&endpoint3).await;
        assert_eq!(probed3.error.as_deref(), Some("invalid query"));
        handle3.abort();
    }

    #[tokio::test]
    async fn align_for_launch_respects_manual_flags_and_fail_open() {
        let body = r#"{"status":"success","country":"Japan","query":"198.51.100.9","timezone":"Asia/Tokyo","city":"Tokyo","isp":"Example JP"}"#;
        let (port, handle) = spawn_mock_http_proxy(body).await;
        let endpoint = format!("http://127.0.0.1:{port}/json");

        let dir = tempfile::tempdir().expect("tempdir");
        let store = whorl_store::Store::open(dir.path()).expect("store");
        let app = RiskEnv {
            preopen_locale_align: true,
            preopen_align_endpoint: endpoint,
            ..RiskEnv::new(store.clone())
        };

        // 1) 自动时区 + 自动语言：按直连出口 Asia/Tokyo 对齐为 ja-JP。
        let w = store
            .add_window(whorl_model::defaults::default_window_fingerprint("windows"))
            .expect("add window");
        let aligned = align_for_launch(&app, &w, None, true).await;
        assert_eq!(aligned.timezone, "Asia/Tokyo", "{aligned:?}");
        assert_eq!(aligned.language_view, "ja-JP", "{aligned:?}");
        assert!(!aligned.timezone_manual);
        assert!(!aligned.language_manual);

        // 2) 手工时区 + 手工语言：即使出口在东京，两者都保持不动。
        let mut manual = w.clone();
        manual.timezone = "America/New_York".into();
        manual.timezone_manual = true;
        manual.language_view = "en-US".into();
        manual.language_manual = true;
        store
            .patch_window(&w.id, |x| {
                x.timezone = manual.timezone.clone();
                x.timezone_manual = true;
                x.language_view = manual.language_view.clone();
                x.language_manual = true;
            })
            .expect("patch");
        let aligned = align_for_launch(&app, &manual, None, true).await;
        assert_eq!(aligned.timezone, "America/New_York");
        assert_eq!(aligned.language_view, "en-US");

        // 3) 手工时区（东京）+ 自动语言（原先 en-US）：语言跟随手工时区变 ja-JP，时区保持手工声明。
        store
            .patch_window(&w.id, |x| {
                x.timezone = "Asia/Tokyo".into();
                x.timezone_manual = true;
                x.language_view = "en-US".into();
                x.language_manual = false;
            })
            .expect("patch");
        let cur = store.get_window(&w.id).unwrap();
        let aligned = align_for_launch(&app, &cur, None, true).await;
        assert_eq!(aligned.timezone, "Asia/Tokyo");
        assert_eq!(aligned.language_view, "ja-JP");
        assert!(aligned.timezone_manual);

        // 4) 代理模式：走绑定代理探测并顺手回填 Proxy.timezone。
        let px = store
            .add_proxy(Proxy {
                protocol: "http".into(),
                host: "127.0.0.1".into(),
                port: i64::from(port),
                ..Proxy::default()
            })
            .expect("add proxy");
        assert!(px.timezone.is_empty());
        store
            .patch_window(&w.id, |w| w.proxy_id = px.id.clone())
            .expect("bind proxy");
        let cur = store.get_window(&w.id).unwrap();
        let aligned = align_for_launch(&app, &cur, Some(&px), false).await;
        assert_eq!(aligned.timezone, "Asia/Tokyo");
        assert_eq!(
            store.get_proxy(&px.id).unwrap().timezone,
            "Asia/Tokyo",
            "代理库 timezone 应被探测回填"
        );

        // 5) 探测端点不可达且代理无缓存时区：fail-open 保留窗口原值，不阻断。
        let bad_app = RiskEnv {
            preopen_locale_align: true,
            preopen_align_endpoint: "http://127.0.0.1:1/dead".into(),
            ..RiskEnv::new(store.clone())
        };
        let mut orig = cur.clone();
        orig.timezone = "America/Chicago".into();
        orig.timezone_manual = true;
        orig.language_view = "en-US".into();
        orig.language_manual = true;
        let unchanged = align_for_launch(&bad_app, &orig, None, true).await;
        assert_eq!(unchanged.timezone, "America/Chicago");
        assert_eq!(unchanged.language_view, "en-US");

        handle.abort();
    }

    #[tokio::test]
    async fn probe_writeback_preserves_edits_and_rejects_stale_bindings() {
        let body = r#"{"status":"success","country":"Japan","query":"198.51.100.9","timezone":"Asia/Tokyo"}"#;
        let (port, handle) = spawn_mock_http_proxy(body).await;
        let dir = tempfile::tempdir().unwrap();
        let store = whorl_store::Store::open(dir.path()).unwrap();
        let app = RiskEnv {
            preopen_locale_align: true,
            preopen_align_endpoint: format!("http://127.0.0.1:{port}/json"),
            risk_check_endpoint: format!("http://127.0.0.1:{port}/json"),
            ..RiskEnv::new(store.clone())
        };
        let px = store
            .add_proxy(Proxy {
                protocol: "http".into(),
                host: "127.0.0.1".into(),
                port: i64::from(port),
                ..Proxy::default()
            })
            .unwrap();
        let mut w = whorl_model::defaults::default_window_fingerprint("windows");
        w.proxy_id = px.id.clone();
        let w = store.add_window(w).unwrap();
        let probe = ExitProbe {
            timezone: "Asia/Tokyo".into(),
            ..Default::default()
        };
        let align = || align_for_launch_checked(&app, &w, Some(&px), None, Some(&probe));
        let mut changed = px.clone();
        changed.name = "renamed".into();
        store.put_proxy(changed.clone()).unwrap();
        align().await.unwrap();
        let saved = store.get_proxy(&px.id).unwrap();
        assert_eq!(saved.name, "renamed");
        assert_eq!(saved.timezone, "Asia/Tokyo");

        changed.password = "new".into();
        store.put_proxy(changed.clone()).unwrap();
        assert!(align().await.is_err());
        assert!(
            align_after_exit_confirmed(&app, &w, Some(&px))
                .await
                .is_err()
        );
        assert_eq!(store.get_proxy(&px.id).unwrap().password, "new");
        assert!(risk_store(&app).snapshot(&w.id).0.is_empty());

        store.put_proxy(px.clone()).unwrap();
        store.patch_window(&w.id, |w| w.proxy_id.clear()).unwrap();
        assert!(align().await.is_err());
        assert!(store.get_proxy(&px.id).unwrap().timezone.is_empty());
        store.delete_proxy(&px.id).unwrap();
        assert!(align().await.is_err());
        assert!(store.get_proxy(&px.id).is_none());
        handle.abort();
    }

    #[test]
    fn launch_geolocation_priority_and_fail_closed_rules() {
        let mut w = whorl_model::defaults::default_window_fingerprint("windows");
        w.location = location::AUTO_IP.into();
        // 代理 + 自动模式：用出口坐标。
        assert_eq!(
            location::launch_geolocation(&w, true, Some((35.68, 139.76))),
            Some([35.68, 139.76])
        );
        // 直连（即使探测到真实位置）：不给坐标，避免暴露本机位置。
        assert_eq!(
            location::launch_geolocation(&w, false, Some((35.68, 139.76))),
            None
        );
        // 代理但探测失败或缺坐标：不给坐标。
        assert_eq!(location::launch_geolocation(&w, true, None), None);
        assert_eq!(
            location::launch_geolocation(&w, true, Some((0.0, 0.0))),
            None
        );
        assert_eq!(
            location::launch_geolocation(&w, true, Some((91.0, 0.0))),
            None
        );

        // 手工 location：只用 latitude/longitude。
        w.location = location::MANUAL.into();
        w.latitude = 48.85;
        w.longitude = 2.35;
        assert_eq!(
            location::launch_geolocation(&w, true, Some((35.68, 139.76))),
            Some([48.85, 2.35])
        );
        w.latitude = 0.0;
        w.longitude = 0.0;
        assert_eq!(
            location::launch_geolocation(&w, true, Some((35.68, 139.76))),
            None
        );

        // geolocationOverride 显式锁定优先于一切。
        w.geolocation_override = Some([37.77, -122.42]);
        assert_eq!(
            location::launch_geolocation(&w, false, Some((35.68, 139.76))),
            Some([37.77, -122.42])
        );
    }

    #[tokio::test]
    async fn align_for_launch_auto_geo_uses_proxy_exit_and_never_persists_auto_coords() {
        let body = r#"{"status":"success","country":"Japan","query":"198.51.100.9","timezone":"Asia/Tokyo","city":"Tokyo","latitude":35.68,"longitude":139.76}"#;
        let (port, handle) = spawn_mock_http_proxy(body).await;
        let endpoint = format!("http://127.0.0.1:{port}/json");

        let dir = tempfile::tempdir().expect("tempdir");
        let store = whorl_store::Store::open(dir.path()).expect("store");
        let app = RiskEnv {
            preopen_locale_align: true,
            preopen_align_endpoint: endpoint,
            ..RiskEnv::new(store.clone())
        };

        let mut w = whorl_model::defaults::default_window_fingerprint("windows");
        w.location = location::AUTO_IP.into();
        let w = store.add_window(w).expect("add window");
        let px = Proxy {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: i64::from(port),
            ..Proxy::default()
        };

        // 1) 挂代理且探测成功：本次启动拿到出口坐标，但不写回 DB 的 geolocation_override。
        let aligned = align_for_launch(&app, &w, Some(&px), false).await;
        assert_eq!(aligned.geolocation_override, Some([35.68, 139.76]));
        assert_eq!(store.get_window(&w.id).unwrap().geolocation_override, None);

        // 2) 直连：自动关闭定位覆盖。
        let direct = align_for_launch(&app, &w, None, true).await;
        assert_eq!(direct.geolocation_override, None);

        // 3) 代理出口探测失败（换一个不可达代理端口避开 45s 成功缓存）：不注入坐标。
        let dead_px = Proxy {
            port: 1,
            ..px.clone()
        };
        let bad_app = RiskEnv {
            preopen_locale_align: true,
            preopen_align_endpoint: "http://127.0.0.1:1/dead".into(),
            ..RiskEnv::new(store.clone())
        };
        let failed = align_for_launch(&bad_app, &w, Some(&dead_px), false).await;
        assert_eq!(failed.geolocation_override, None);

        handle.abort();
    }

    use std::sync::atomic::{AtomicUsize, Ordering};

    static ENV_MUTEX: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[allow(unsafe_code)]
    fn set_test_env(key: &str, val: Option<&str>) {
        match val {
            Some(v) => unsafe { std::env::set_var(key, v) },
            None => unsafe { std::env::remove_var(key) },
        }
    }

    struct MockServer {
        port: u16,
        hits: Arc<AtomicUsize>,
        uas: Arc<Mutex<Vec<String>>>,
        handle: tokio::task::JoinHandle<()>,
    }

    impl MockServer {
        fn stop(&self) {
            self.handle.abort();
        }
    }

    /// 启动一个回环 HTTP 服务（作为直连目标或 HTTP 代理均可），按路径返回预置响应。
    async fn spawn_counting_server(routes: Vec<(&'static str, u16, &'static str)>) -> MockServer {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock");
        let port = listener.local_addr().expect("local addr").port();
        let hits = Arc::new(AtomicUsize::new(0));
        let uas = Arc::new(Mutex::new(Vec::new()));
        let hits_srv = Arc::clone(&hits);
        let uas_srv = Arc::clone(&uas);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let hits = Arc::clone(&hits_srv);
                let uas = Arc::clone(&uas_srv);
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 1024];
                    loop {
                        match tokio::time::timeout(Duration::from_secs(3), sock.read(&mut tmp))
                            .await
                        {
                            Ok(Ok(n)) if n > 0 => {
                                buf.extend_from_slice(&tmp[..n]);
                                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                            _ => return,
                        }
                    }
                    hits.fetch_add(1, Ordering::SeqCst);
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    for line in text.lines() {
                        if line.to_ascii_lowercase().starts_with("user-agent:")
                            && let Some((_, v)) = line.split_once(':')
                        {
                            uas.lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push(v.trim().to_string());
                        }
                    }
                    let first = text.lines().next().unwrap_or("").to_string();
                    let mut chosen = routes
                        .first()
                        .map(|(_, c, b)| (*c, *b))
                        .unwrap_or((404, "{}"));
                    for (path, code, body) in &routes {
                        if first.contains(path) {
                            chosen = (*code, *body);
                            break;
                        }
                    }
                    let status = if chosen.0 == 200 {
                        "200 OK"
                    } else if chosen.0 == 500 {
                        "500 Internal Server Error"
                    } else {
                        "404 Not Found"
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        chosen.1.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(chosen.1.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        MockServer {
            port,
            hits,
            uas,
            handle,
        }
    }

    #[tokio::test]
    async fn probe_ordered_fallback_and_chrome_ua() {
        let ok_body = r#"{"status":"success","country":"Japan","query":"198.51.100.41","timezone":"Asia/Tokyo"}"#;
        let s1_ok = spawn_counting_server(vec![("", 200, ok_body)]).await;
        let s2 = spawn_counting_server(vec![("", 200, ok_body)]).await;
        let s3 = spawn_counting_server(vec![("", 200, ok_body)]).await;
        let urls_ok = [
            format!("http://127.0.0.1:{}/one", s1_ok.port),
            format!("http://127.0.0.1:{}/two", s2.port),
            format!("http://127.0.0.1:{}/three", s3.port),
        ];
        let target = EffectiveProbeTarget::Direct;
        let res = probe_exit_for_target_with_urls(
            &target,
            DEFAULT_IP_CHECK_URL,
            &urls_ok.iter().map(String::as_str).collect::<Vec<_>>(),
            Duration::from_secs(2),
            Duration::from_secs(3),
            false,
        )
        .await;
        assert_eq!(res.error, None, "{res:?}");
        assert_eq!(res.exit_ip, "198.51.100.41");
        assert_eq!(s1_ok.hits.load(Ordering::SeqCst), 1);
        assert_eq!(s2.hits.load(Ordering::SeqCst), 0, "首站成功绝不请求第 2 站");
        assert_eq!(s3.hits.load(Ordering::SeqCst), 0, "首站成功绝不请求第 3 站");
        let uas = s1_ok
            .uas
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        assert_eq!(uas.len(), 1);
        assert_eq!(uas[0], whorl_net::proxy::DEFAULT_PROBE_USER_AGENT);
        assert!(!uas[0].contains("curl"), "UA 不得含 curl: {}", uas[0]);

        // 第 1 站 500：回退第 2 站成功，第 3 站不请求。
        let s1_fail = spawn_counting_server(vec![("", 500, "{}")]).await;
        let urls_fail1 = [
            format!("http://127.0.0.1:{}/one", s1_fail.port),
            format!("http://127.0.0.1:{}/two", s2.port),
            format!("http://127.0.0.1:{}/three", s3.port),
        ];
        let res2 = probe_exit_for_target_with_urls(
            &target,
            DEFAULT_IP_CHECK_URL,
            &urls_fail1.iter().map(String::as_str).collect::<Vec<_>>(),
            Duration::from_secs(2),
            Duration::from_secs(3),
            false,
        )
        .await;
        assert_eq!(res2.error, None, "{res2:?}");
        assert_eq!(s1_fail.hits.load(Ordering::SeqCst), 1);
        assert_eq!(s2.hits.load(Ordering::SeqCst), 1);
        assert_eq!(s3.hits.load(Ordering::SeqCst), 0);

        s1_ok.stop();
        s1_fail.stop();
        s2.stop();
        s3.stop();
    }

    #[tokio::test]
    async fn exit_probe_cache_disabled_by_env_zero() {
        let _guard = ENV_MUTEX.lock().await;
        let body = r#"{"status":"success","country":"Germany","query":"203.0.113.88","timezone":"Europe/Berlin"}"#;
        let srv = spawn_counting_server(vec![("", 200, body)]).await;
        let endpoint = format!("http://127.0.0.1:{}/json", srv.port);
        let mock_urls = [endpoint.as_str(), endpoint.as_str(), endpoint.as_str()];
        let target = EffectiveProbeTarget::Direct;
        exit_probe_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();

        // 默认 45s 缓存：use_cache=true 连续两次只请求一次。
        set_test_env("WHORL_EXIT_PROBE_CACHE_SECS", None);
        assert_eq!(exit_probe_cache_ttl(), Duration::from_secs(45));
        let p1 = probe_exit_for_target_with_urls(
            &target,
            DEFAULT_IP_CHECK_URL,
            &mock_urls,
            Duration::from_secs(2),
            Duration::from_secs(3),
            true,
        )
        .await;
        let p2 = probe_exit_for_target_with_urls(
            &target,
            DEFAULT_IP_CHECK_URL,
            &mock_urls,
            Duration::from_secs(2),
            Duration::from_secs(3),
            true,
        )
        .await;
        assert!(p1.error.is_none() && p2.error.is_none());
        assert_eq!(
            srv.hits.load(Ordering::SeqCst),
            1,
            "默认缓存命中只请求 1 次"
        );

        // WHORL_EXIT_PROBE_CACHE_SECS=0：完全禁用缓存，两次都打到端点。
        set_test_env("WHORL_EXIT_PROBE_CACHE_SECS", Some("0"));
        assert!(exit_probe_cache_ttl().is_zero());
        let p3 = probe_exit_for_target_with_urls(
            &target,
            DEFAULT_IP_CHECK_URL,
            &mock_urls,
            Duration::from_secs(2),
            Duration::from_secs(3),
            true,
        )
        .await;
        let p4 = probe_exit_for_target_with_urls(
            &target,
            DEFAULT_IP_CHECK_URL,
            &mock_urls,
            Duration::from_secs(2),
            Duration::from_secs(3),
            true,
        )
        .await;
        assert!(p3.error.is_none() && p4.error.is_none());
        assert_eq!(
            srv.hits.load(Ordering::SeqCst),
            3,
            "禁用缓存后两次都请求端点"
        );

        set_test_env("WHORL_EXIT_PROBE_CACHE_SECS", None);
        srv.stop();
    }

    #[test]
    fn align_fail_closed_env_parsing() {
        for v in ["1", "true", "TRUE", "Yes", " true "] {
            assert!(align_fail_closed_from(Some(v)), "{v}");
        }
        for v in ["0", "false", "no", "", "off"] {
            assert!(!align_fail_closed_from(Some(v)), "{v}");
        }
        assert!(!align_fail_closed_from(None));
    }

    #[tokio::test]
    async fn align_fail_closed_blocks_when_proxy_tz_unknown() {
        let _guard = ENV_MUTEX.lock().await;
        let dir = tempfile::tempdir().expect("tempdir");
        let store = whorl_store::Store::open(dir.path()).expect("store");
        let app = RiskEnv {
            preopen_locale_align: true,
            preopen_align_endpoint: "http://127.0.0.1:1/dead".into(),
            ..RiskEnv::new(store.clone())
        };

        let px = Proxy {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: 1,
            timezone: String::new(),
            ..Proxy::default()
        };
        let mut w = whorl_model::defaults::default_window_fingerprint("windows");
        w.location = location::AUTO_IP.into();
        w.timezone = "Asia/Shanghai".into();
        w.timezone_manual = false;
        w.set_auto_timezone(true);
        let w = store.add_window(w).expect("add window");
        let route = whorl_net::Resolution {
            mode: whorl_model::network::SYSTEM.into(),
            proxy_server: px.url(),
            source: "bound-proxy".into(),
            no_proxy: false,
            ..whorl_net::Resolution::default()
        };

        // 开启 WHORL_ALIGN_FAIL_CLOSED=1 → 返回 Err。
        set_test_env("WHORL_ALIGN_FAIL_CLOSED", Some("1"));
        assert!(align_fail_closed_enabled());
        let err = align_for_launch_checked(&app, &w, Some(&px), Some(&route), None)
            .await
            .expect_err("代理探测失败且无缓存时区且 fail-closed 时必须拒绝");
        assert_eq!(
            err,
            "出口时区无法确定，已按 WHORL_ALIGN_FAIL_CLOSED 拒绝启动以防时区与出口不匹配"
        );

        // 关闭 fail-closed：保持 fail-open，保留原时区并返回 Ok。
        set_test_env("WHORL_ALIGN_FAIL_CLOSED", Some("0"));
        assert!(!align_fail_closed_enabled());
        let ok = align_for_launch_checked(&app, &w, Some(&px), Some(&route), None)
            .await
            .expect("fail-open 不应阻断");
        assert_eq!(ok.timezone, "Asia/Shanghai");

        set_test_env("WHORL_ALIGN_FAIL_CLOSED", None);
    }

    /// 最小 SOCKS5 服务端：支持无认证 CONNECT，把请求转发到本地回环代理或固定响应。
    async fn spawn_socks5_to_fixed_response(body: &'static str) -> MockServer {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind socks5");
        let port = listener.local_addr().expect("local addr").port();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);
        let handle = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let hits = Arc::clone(&hits_srv);
                tokio::spawn(async move {
                    let mut h = [0u8; 2];
                    if sock.read_exact(&mut h).await.is_err() {
                        return;
                    }
                    let mut methods = vec![0u8; usize::from(h[1])];
                    if sock.read_exact(&mut methods).await.is_err() {
                        return;
                    }
                    if sock.write_all(&[0x05, 0x00]).await.is_err() {
                        return;
                    }
                    let mut req = [0u8; 4];
                    if sock.read_exact(&mut req).await.is_err() {
                        return;
                    }
                    let host = match req[3] {
                        0x01 => {
                            let mut b = [0u8; 4];
                            let _ = sock.read_exact(&mut b).await;
                            format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
                        }
                        0x03 => {
                            let mut l = [0u8; 1];
                            let _ = sock.read_exact(&mut l).await;
                            let mut d = vec![0u8; usize::from(l[0])];
                            let _ = sock.read_exact(&mut d).await;
                            String::from_utf8_lossy(&d).into_owned()
                        }
                        _ => return,
                    };
                    let mut pb = [0u8; 2];
                    let _ = sock.read_exact(&mut pb).await;
                    let target_port = u16::from_be_bytes(pb);
                    let Ok(upstream) =
                        tokio::net::TcpStream::connect((host.as_str(), target_port)).await
                    else {
                        let _ = sock
                            .write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                            .await;
                        return;
                    };
                    drop(upstream);
                    if sock
                        .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0])
                        .await
                        .is_err()
                    {
                        return;
                    }
                    hits.fetch_add(1, Ordering::SeqCst);
                    let mut buf = [0u8; 2048];
                    let _ = tokio::time::timeout(Duration::from_secs(2), sock.read(&mut buf)).await;
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        MockServer {
            port,
            hits,
            uas: Arc::new(Mutex::new(Vec::new())),
            handle,
        }
    }

    #[tokio::test]
    async fn route_direct_and_relay_strictly_follow_resolution() {
        // route.direct (no_proxy=true) 且窗口带 px：即使 px 指向另一个服务器，也必须显式直连 endpoint。
        let direct_body = r#"{"status":"success","country":"Japan","query":"203.0.113.1","timezone":"Asia/Tokyo"}"#;
        let proxy_body = r#"{"status":"success","country":"Germany","query":"203.0.113.2","timezone":"Europe/Berlin"}"#;
        let direct_srv = spawn_counting_server(vec![("", 200, direct_body)]).await;
        let proxy_srv = spawn_counting_server(vec![("", 200, proxy_body)]).await;
        let px = Proxy {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: i64::from(proxy_srv.port),
            ..Proxy::default()
        };
        let endpoint = format!("http://127.0.0.1:{}/json", direct_srv.port);

        let direct_route = whorl_net::Resolution {
            mode: whorl_model::network::DIRECT.into(),
            proxy_server: String::new(),
            source: "direct".into(),
            no_proxy: true,
            ..whorl_net::Resolution::default()
        };
        let r_direct = probe_exit_for_target(
            &EffectiveProbeTarget::from_route_px(Some(&direct_route), Some(&px)),
            &endpoint,
            Duration::from_secs(2),
            Duration::from_secs(3),
            false,
        )
        .await;
        assert_eq!(r_direct.error, None, "{r_direct:?}");
        assert_eq!(r_direct.country, "Japan");
        assert_eq!(direct_srv.hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            proxy_srv.hits.load(Ordering::SeqCst),
            0,
            "direct 路由不得走 px 代理"
        );

        // route relay（本地 socks5://127.0.0.1:<port>）且 px 指向另一代理：必须严格走 relay 本地 socks5。
        let socks_body = r#"{"status":"success","country":"France","query":"203.0.113.3","timezone":"Europe/Paris"}"#;
        let socks_srv = spawn_socks5_to_fixed_response(socks_body).await;
        let relay_route = whorl_net::Resolution {
            mode: whorl_model::network::RELAY.into(),
            proxy_server: format!("socks5://127.0.0.1:{}", socks_srv.port),
            source: "relay-local".into(),
            no_proxy: false,
            ..whorl_net::Resolution::default()
        };
        let r_relay = probe_exit_for_target(
            &EffectiveProbeTarget::from_route_px(Some(&relay_route), Some(&px)),
            &endpoint,
            Duration::from_secs(2),
            Duration::from_secs(3),
            false,
        )
        .await;
        assert_eq!(r_relay.error, None, "{r_relay:?}");
        assert_eq!(r_relay.country, "France");
        assert_eq!(socks_srv.hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            direct_srv.hits.load(Ordering::SeqCst),
            1,
            "relay 路由不得绕过本地 socks5 直连目标"
        );
        assert_eq!(
            proxy_srv.hits.load(Ordering::SeqCst),
            0,
            "relay 路由不得错用窗口绑定代理 px"
        );

        // 不同 route 的缓存互不串用。
        let t_direct = EffectiveProbeTarget::from_route_px(Some(&direct_route), Some(&px));
        let t_relay = EffectiveProbeTarget::from_route_px(Some(&relay_route), Some(&px));
        assert_ne!(
            t_direct.cache_key(&endpoint),
            t_relay.cache_key(&endpoint),
            "direct 与 relay 缓存 key 必须隔离"
        );

        direct_srv.stop();
        proxy_srv.stop();
        socks_srv.stop();
    }

    #[test]
    fn risk_env_defaults_preopen_locale_align_true_and_strict_gate_false() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = whorl_store::Store::open(dir.path()).expect("store");
        let env = RiskEnv::new(store);
        assert!(
            env.preopen_locale_align,
            "RiskEnv::new 应默认开启 preopen_locale_align"
        );
        assert!(
            !env.strict_consistency_gate,
            "RiskEnv::new 应默认关闭 strict_consistency_gate 以保持向后兼容"
        );
    }

    #[test]
    fn strict_consistency_gate_blocks_errors_and_allows_clean_windows() {
        let mut w = whorl_model::defaults::default_window_fingerprint("windows");
        w.seed = 2026;
        let fp = whorl_fpgen::generate("windows", w.seed);
        whorl_fpgen::apply(&mut w, &fp);
        whorl_consistency::apply_high_risk_windows_preset(&mut w);
        w.timezone = "America/New_York".to_string();
        w.language_view = "en-US".to_string();
        w.geolocation_override = Some([40.7128, -74.0060]);

        let px = Proxy {
            id: "px-1".to_string(),
            exit_ip: "198.51.100.1".to_string(),
            country: "United States".to_string(),
            timezone: "America/New_York".to_string(),
            ..Proxy::default()
        };
        let ok_report = check_strict_consistency_gate(
            &w,
            Some(&px),
            &whorl_consistency::AuditContext::default(),
        )
        .expect("自洽窗口应通过严格一致性门禁");
        assert!(ok_report.passed);

        // 时区与出口不一致 → 阻断启动并返回结构化错误。
        let mut bad_px = px.clone();
        bad_px.timezone = "Asia/Tokyo".to_string();
        let err = check_strict_consistency_gate(
            &w,
            Some(&bad_px),
            &whorl_consistency::AuditContext::default(),
        )
        .expect_err("时区与代理出口矛盾时严格门禁必须阻断");
        assert!(err.is_consistency_gate());
        let msg = err.to_string();
        assert!(msg.contains("timezone_mismatch"), "msg={msg}");
    }
}
