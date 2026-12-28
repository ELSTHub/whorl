//! 代理的 CRUD 辅助 + 连通性检测 + 批量导入解析（Go `internal/proxy` 的直译）。
//!
//! 检测走 `https://ipwho.is/`（HTTPS、免费、无需 key），同时兼容解析 `ip-api.com` JSON，
//! 能一次拿到出口 IP / 归属地 / 时区 / ISP。代理时区必须和环境时区对得上，否则是硬矛盾。

use std::future::Future;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use regex::Regex;
use serde::{Deserialize, Serialize};
use whorl_model::Proxy;

/// 一次出口检测的结果（json 键与 Go `proxy.CheckResult` 逐字一致）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CheckResult {
    pub ok: bool,
    #[serde(rename = "exitIp")]
    pub exit_ip: String,
    pub country: String,
    pub region: String,
    pub city: String,
    pub timezone: String,
    pub isp: String,
    /// 出口 IP 的粗略纬度（ip-api 的 lat 字段，城市级精度）。0 = 没拿到。
    pub lat: f64,
    /// 出口 IP 的粗略经度。0 = 没拿到。
    pub lon: f64,
    #[serde(rename = "latencyMs")]
    pub latency_ms: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// 出口探测返回结构：同时兼容 `ipwho.is` 与 `ip-api.com` 两种 JSON。
#[derive(Debug, Default, Deserialize)]
struct IpApiResponse {
    #[serde(default)]
    success: Option<bool>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    country: String,
    #[serde(default, rename = "regionName")]
    region_name: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    timezone: serde_json::Value,
    #[serde(default)]
    ip: String,
    #[serde(default)]
    query: String,
    #[serde(default)]
    isp: String,
    #[serde(default)]
    organization: String,
    #[serde(default)]
    org: String,
    #[serde(default)]
    connection: Option<IpApiConnection>,
    #[serde(default)]
    lat: f64,
    #[serde(default)]
    lon: f64,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
struct IpApiConnection {
    #[serde(default)]
    isp: String,
}

impl IpApiResponse {
    /// `ipwho.is` 的 `timezone` 是 `{"id": "..."}` 对象，`ip-api` 是字符串。
    fn timezone_str(&self) -> String {
        match &self.timezone {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Object(m) => m
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
            _ => String::new(),
        }
    }

    fn into_check_result(self, latency_ms: i64) -> CheckResult {
        let implicit_ok = self.success.is_none()
            && self.status.is_empty()
            && !self.ip.trim().is_empty()
            && !self.country.trim().is_empty();
        let ok = self
            .success
            .unwrap_or_else(|| self.status == "success" || implicit_ok);
        if !ok {
            let error = if self.message.is_empty() {
                "ip-api 返回失败".to_string()
            } else {
                self.message
            };
            return CheckResult {
                latency_ms,
                error,
                ..CheckResult::default()
            };
        }
        let raw_ip = if self.ip.trim().is_empty() {
            self.query.trim()
        } else {
            self.ip.trim()
        };
        let exit_ip = if raw_ip.is_empty() || raw_ip.parse::<std::net::IpAddr>().is_ok() {
            raw_ip.to_string()
        } else {
            String::new()
        };
        let timezone = self.timezone_str();
        let region = if self.region_name.is_empty() {
            self.region
        } else {
            self.region_name
        };
        let isp = if !self.isp.is_empty() {
            self.isp
        } else if let Some(c) = self.connection
            && !c.isp.is_empty()
        {
            c.isp
        } else if !self.organization.is_empty() {
            self.organization
        } else {
            self.org
        };
        CheckResult {
            ok: true,
            exit_ip,
            country: self.country,
            region,
            city: self.city,
            timezone,
            isp,
            lat: self.latitude.unwrap_or(self.lat),
            lon: self.longitude.unwrap_or(self.lon),
            latency_ms,
            error: String::new(),
        }
    }
}

/// 检测地址：默认走 HTTPS `ipwho.is`。
pub const CHECK_URL: &str = "https://ipwho.is/";
/// 默认探测 User-Agent：普通桌面 Chrome UA，不向出口服务暴露 `curl/` 客户端标识。
pub const DEFAULT_PROBE_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";

/// 默认探测端点组：按序单源请求，前一个失败/超时再回退下一个。
pub(crate) const PROBE_CHECK_URLS: &[&str] = &[
    CHECK_URL,
    "https://api.ip.sb/geoip",
    "https://ipinfo.io/json",
];

/// 单次检测超时（Go `context.WithTimeout(ctx, 15*time.Second)`）。
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// 单端点单次请求预算：总预算切分给 3 个候选端点，避免单端点挂死拖满整轮。
const PER_ENDPOINT_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// 两次尝试之间的退避（Go `time.After(time.Second)`）。
pub const RETRY_DELAY: Duration = Duration::from_secs(1);
/// 响应体读取上限（Go `io.LimitReader(resp.Body, 64*1024)`）。
pub const MAX_BODY_BYTES: usize = 64 * 1024;

/// `Check` 通过该代理请求 `CHECK_URL`，返回出口信息。超时 15s，失败重试 1 次。
pub async fn check(p: &Proxy) -> CheckResult {
    check_cancellable(p, std::future::pending::<()>()).await
}

/// 与 [`check`] 相同，但外部 `cancel` future 完成时立即返回最近一次结果
/// （对应 Go 里 `ctx.Done()` 触发的提前返回）。
pub async fn check_cancellable<F: Future<Output = ()>>(p: &Proxy, cancel: F) -> CheckResult {
    tokio::pin!(cancel);
    let mut last = CheckResult::default();
    for attempt in 0..2 {
        if attempt > 0 {
            tokio::select! {
                () = &mut cancel => return last,
                () = tokio::time::sleep(RETRY_DELAY) => {}
            }
        }
        last = tokio::select! {
            r = check_once(p) => r,
            () = &mut cancel => return last,
        };
        if last.ok {
            return last;
        }
        // 4xx/配置错误不重试（代理地址本身不对，重试无意义）
        if last.error.contains("代理配置") {
            return last;
        }
    }
    last
}

async fn check_once(p: &Proxy) -> CheckResult {
    check_endpoints(PROBE_CHECK_URLS, |url| async move {
        check_once_at(p, url).await
    })
    .await
}

/// 按序单源请求：前一个失败/超时才请求下一个，首个成功立即返回。
async fn check_endpoints<F, Fut>(urls: &[&'static str], mut run: F) -> CheckResult
where
    F: FnMut(&'static str) -> Fut,
    Fut: Future<Output = CheckResult>,
{
    let mut last = CheckResult::default();
    for (idx, &url) in urls.iter().enumerate() {
        let budget = if idx + 1 == urls.len() {
            CHECK_TIMEOUT
        } else {
            PER_ENDPOINT_CHECK_TIMEOUT
        };
        let res = tokio::time::timeout(budget, run(url))
            .await
            .unwrap_or_else(|_| CheckResult {
                error: "请求失败: deadline exceeded".to_string(),
                ..CheckResult::default()
            });
        if res.ok || res.error.contains("代理配置") {
            return res;
        }
        last = res;
    }
    last
}

/// 检测实现本体：`url` 可注入，便于用本地 mock 服务器验证各响应分支。
pub(crate) async fn check_once_at(p: &Proxy, url: &str) -> CheckResult {
    let start = Instant::now();
    let proxy = match reqwest::Proxy::all(reqwest_proxy_url(&p.url())) {
        Ok(px) => {
            if p.username.is_empty() {
                px
            } else {
                px.basic_auth(&p.username, &p.password)
            }
        }
        Err(e) => {
            return CheckResult {
                error: format!("构造请求失败: {}", error_chain(&e)),
                ..CheckResult::default()
            };
        }
    };
    let client = match reqwest::Client::builder()
        .proxy(proxy)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(0)
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return CheckResult {
                error: format!("构造请求失败: {}", error_chain(&e)),
                ..CheckResult::default()
            };
        }
    };
    let req = match client
        .get(url)
        .header("User-Agent", DEFAULT_PROBE_USER_AGENT)
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            return CheckResult {
                error: format!("构造请求失败: {}", error_chain(&e)),
                ..CheckResult::default()
            };
        }
    };
    let sent = tokio::time::timeout(CHECK_TIMEOUT, client.execute(req)).await;
    let latency = elapsed_ms(start);
    let mut resp = match sent {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            // 「请求失败: 」前缀是前端依赖的契约，后面补 source chain + 代理地址：
            // Go 的 net.OpError 会带 `proxyconnect tcp: dial tcp 127.0.0.1:11082: connectex: ...`，
            // reqwest 的 Display 只给最外层，不补的话看不到「连不上哪个地址、什么原因」。
            return CheckResult {
                latency_ms: latency,
                error: format!("请求失败: {} [代理 {}:{}]", error_chain(&e), p.host, p.port),
                ..Default::default()
            };
        }
        Err(_) => {
            return CheckResult {
                latency_ms: latency,
                error: "请求失败: deadline exceeded".into(),
                ..Default::default()
            };
        }
    };

    let mut body: Vec<u8> = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let room = MAX_BODY_BYTES.saturating_sub(body.len());
                body.extend_from_slice(&chunk[..chunk.len().min(room)]);
                if body.len() >= MAX_BODY_BYTES {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                return CheckResult {
                    latency_ms: elapsed_ms(start),
                    error: format!("读响应失败: {}", error_chain(&e)),
                    ..Default::default()
                };
            }
        }
    }
    let latency = elapsed_ms(start);
    let status = resp.status().as_u16();
    if status != 200 {
        return CheckResult {
            latency_ms: latency,
            error: format!("代理配置异常，HTTP {status}"),
            ..Default::default()
        };
    }
    let r: IpApiResponse = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            return CheckResult {
                latency_ms: latency,
                error: format!("解析响应失败: {e}"),
                ..Default::default()
            };
        }
    };
    r.into_check_result(latency)
}

fn elapsed_ms(start: Instant) -> i64 {
    i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX)
}

/// 将代理 URL 转为适合 `reqwest::Proxy::all` 的形式。
///
/// Chromium 将 `socks5://` 视为远端 DNS 解析，而 reqwest 的 `socks5://` 默认本地解析域名，
/// 既泄漏 DNS 又会在本地 DNS 污染/分流下导致握手失败；转为 `socks5h://` 可强制远端解析。
#[must_use]
pub fn reqwest_proxy_url(url: &str) -> String {
    const SOCKS5: &str = "socks5://";
    if url.len() >= SOCKS5.len()
        && url.as_bytes()[..SOCKS5.len()].eq_ignore_ascii_case(SOCKS5.as_bytes())
    {
        return format!("socks5h://{}", &url[SOCKS5.len()..]);
    }
    url.to_string()
}

/// 把错误的 source chain 逐层拼出来：reqwest 的 `Display` 只给最外层
/// （`error sending request for url (...)`），而 Go 的 `net.OpError` 会把底层带出来
/// （`proxyconnect tcp: dial tcp 127.0.0.1:11082: connectex: ...`）。
/// 这里按 `source()` 逐层展开，重复片段只拼一次。
pub fn error_chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut out = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        let text = s.to_string();
        if !text.is_empty() && !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        src = s.source();
    }
    out
}

/// 把检测结果写回代理记录（Go `ApplyResult`）。
pub fn apply_result(p: &mut Proxy, r: &CheckResult) {
    p.last_check_at = whorl_model::now_millis();
    p.last_check_ok = r.ok;
    p.latency_ms = r.latency_ms;
    if r.ok {
        if r.exit_ip.is_empty() || r.exit_ip.parse::<std::net::IpAddr>().is_ok() {
            p.exit_ip.clone_from(&r.exit_ip);
        } else {
            p.exit_ip.clear();
        }
        p.country.clone_from(&r.country);
        p.region.clone_from(&r.region);
        p.city.clone_from(&r.city);
        let tz = r.timezone.trim();
        if tz != "Local" && whorl_model::valid_iana_timezone(tz) {
            p.timezone = tz.to_string();
        }
        p.isp.clone_from(&r.isp);
        p.lat = r.lat;
        p.lon = r.lon;
        p.last_error.clear();
    } else {
        p.last_error.clone_from(&r.error);
    }
}

// ---- 批量导入解析 ----

/// 匹配 `scheme://user:pass@host:port 备注`，scheme 与认证段可选（Go `lineRe` 逐字）。
const LINE_RE: &str = r"^(?:(?P<scheme>https?|socks5h?|socks4)://)?(?:(?P<user>[^:@\s]+):(?P<pass>[^@\s]*)@)?(?P<host>[A-Za-z0-9._-]+):(?P<port>\d{1,5})(?:\s+(?P<remark>.+))?$";

fn line_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(LINE_RE).ok()).as_ref()
}

/// 一行解析结果（json 键与 Go `proxy.ImportLine` 一致）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportLine {
    pub raw: String,
    pub ok: bool,
    pub proxy: Proxy,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

fn cap<'a>(c: &'a regex::Captures<'a>, name: &str) -> &'a str {
    c.name(name).map_or("", |m| m.as_str())
}

/// 解析单行。支持：
///
/// ```text
/// http://user:pass@1.2.3.4:8080 备注
/// socks5://1.2.3.4:1080
/// 1.2.3.4:8080
/// 1.2.3.4:8080 备注文字
/// ```
#[must_use]
pub fn parse_line(line: &str, default_scheme: &str) -> ImportLine {
    let raw = line.to_string();
    let s = line.trim();
    if s.is_empty() || s.starts_with('#') {
        return ImportLine {
            raw,
            error: "空行或注释".into(),
            ..ImportLine::default()
        };
    }
    let Some(re) = line_re() else {
        return ImportLine {
            raw,
            error: "格式不匹配，期望 scheme://user:pass@host:port 备注".into(),
            ..ImportLine::default()
        };
    };
    let Some(c) = re.captures(s) else {
        return ImportLine {
            raw,
            error: "格式不匹配，期望 scheme://user:pass@host:port 备注".into(),
            ..ImportLine::default()
        };
    };
    let port_txt = cap(&c, "port");
    let port: i64 = match port_txt.parse::<i64>() {
        Ok(n) if (1..=65535).contains(&n) => n,
        _ => {
            return ImportLine {
                raw,
                error: "端口非法".into(),
                ..ImportLine::default()
            };
        }
    };
    let mut scheme = cap(&c, "scheme");
    if scheme.is_empty() {
        scheme = default_scheme;
    }
    if scheme.is_empty() {
        scheme = "http";
    }
    let mut scheme = scheme.to_ascii_lowercase();
    // socks5h 与 socks5 对 Chromium 等价
    if scheme == "socks5h" {
        scheme = "socks5".to_string();
    }
    let remark = cap(&c, "remark").trim().to_string();
    let host = cap(&c, "host").to_string();
    let mut name = format!("{host}:{}", cap(&c, "port"));
    if !remark.is_empty() {
        name.clone_from(&remark);
    }
    ImportLine {
        raw,
        ok: true,
        proxy: Proxy {
            name,
            protocol: scheme,
            host,
            port,
            username: cap(&c, "user").to_string(),
            password: cap(&c, "pass").to_string(),
            remark,
            ..Proxy::default()
        },
        error: String::new(),
    }
}

/// 解析多行文本，返回 `(成功列表, 失败行)`。空行与 `#` 注释不计入失败。
#[must_use]
pub fn parse_batch(text: &str, default_scheme: &str) -> (Vec<Proxy>, Vec<ImportLine>) {
    let mut ok = Vec::new();
    let mut failed = Vec::new();
    for line in text.split('\n') {
        let r = parse_line(line, default_scheme);
        if r.ok {
            ok.push(r.proxy.clone());
        } else {
            let t = line.trim();
            if !t.is_empty() && !t.starts_with('#') {
                failed.push(r);
            }
        }
    }
    (ok, failed)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod remote_dns_tests {
    use super::reqwest_proxy_url;

    #[test]
    fn upgrades_socks5_to_socks5h_without_touching_other_schemes() {
        assert_eq!(
            reqwest_proxy_url("socks5://127.0.0.1:7897"),
            "socks5h://127.0.0.1:7897"
        );
        assert_eq!(
            reqwest_proxy_url("SOCKS5://proxy.example.com:1080"),
            "socks5h://proxy.example.com:1080"
        );
        assert_eq!(
            reqwest_proxy_url("socks5h://127.0.0.1:7897"),
            "socks5h://127.0.0.1:7897"
        );
        assert_eq!(
            reqwest_proxy_url("http://127.0.0.1:8080"),
            "http://127.0.0.1:8080"
        );
        assert_eq!(reqwest_proxy_url("中文代理"), "中文代理");
    }
}
