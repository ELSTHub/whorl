//! 代理健康巡检与调度器（`pub(crate)`）。
//!
//! 维护从 `Store` 同步的内存代理健康表，支持最多 4 并发探测、地域/配额过滤、
//! `RoundRobin`/`LeastLatency`/`Random` 策略、风控冷却与国家漂移/失联事件产出。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use whorl_model::{Proxy, now_millis};
use whorl_net::proxy::CheckResult;
use whorl_store::Store;

use crate::types::{PoolConfig, PoolError, ProxyHealth, ProxySelectPolicy, RiskTrigger};

const MAX_CHECK_CONCURRENCY: usize = 4;
const HTTP_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HTTP_PROBE_BYTES: u64 = 64 * 1024;
const ENV_IPCHECK_URL: &str = "WHORL_IPCHECK_URL";

const COUNTRY_ALIASES: &[(&str, &str)] = &[
    ("united states", "US"),
    ("united states of america", "US"),
    ("usa", "US"),
    ("united kingdom", "GB"),
    ("great britain", "GB"),
    ("uk", "GB"),
    ("japan", "JP"),
    ("china", "CN"),
    ("hong kong", "HK"),
    ("taiwan", "TW"),
    ("singapore", "SG"),
    ("south korea", "KR"),
    ("korea", "KR"),
    ("germany", "DE"),
    ("france", "FR"),
    ("canada", "CA"),
    ("australia", "AU"),
    ("netherlands", "NL"),
];

#[derive(Default)]
struct SchedulerState {
    health: HashMap<String, ProxyHealth>,
    proxies: HashMap<String, Proxy>,
}

pub(crate) struct ProxyScheduler {
    store: Store,
    config: Arc<PoolConfig>,
    state: Mutex<SchedulerState>,
    rr_cursor: AtomicUsize,
    rand_state: AtomicU64,
    ipcheck_url: Option<String>,
    check_semaphore: Arc<Semaphore>,
}

impl ProxyScheduler {
    pub(crate) fn new(store: Store, config: Arc<PoolConfig>) -> Result<Self, PoolError> {
        let url = std::env::var(ENV_IPCHECK_URL)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self::new_with_ipcheck_url(store, config, url)
    }

    pub(crate) fn new_with_ipcheck_url(
        store: Store,
        config: Arc<PoolConfig>,
        ipcheck_url: Option<String>,
    ) -> Result<Self, PoolError> {
        let s = Self {
            store,
            config,
            state: Mutex::new(SchedulerState::default()),
            rr_cursor: AtomicUsize::new(0),
            rand_state: AtomicU64::new((now_millis() as u64).max(1)),
            ipcheck_url,
            check_semaphore: Arc::new(Semaphore::new(MAX_CHECK_CONCURRENCY)),
        };
        s.sync_from_store();
        Ok(s)
    }

    fn lock_state(&self) -> MutexGuard<'_, SchedulerState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn sync_from_store(&self) -> Vec<Proxy> {
        let list = self.store.list_proxies();
        let live: HashSet<&str> = list.iter().map(|p| p.id.as_str()).collect();
        let mut st = self.lock_state();
        st.proxies.retain(|id, _| live.contains(id.as_str()));
        st.health
            .retain(|id, h| live.contains(id.as_str()) || h.in_use > 0);
        for p in &list {
            st.proxies.insert(p.id.clone(), p.clone());
            st.health
                .entry(p.id.clone())
                .or_insert_with(|| init_health(p));
        }
        list
    }

    /// 受控并发探测全部代理（上限 4 并发），返回本轮国家漂移或失联事件。
    pub(crate) async fn refresh_once(&self) -> Result<Vec<(String, RiskTrigger)>, PoolError> {
        let proxies = self.sync_from_store();
        if proxies.is_empty() {
            return Ok(Vec::new());
        }
        let mut set = JoinSet::new();
        for proxy in proxies {
            let (sem, url) = (Arc::clone(&self.check_semaphore), self.ipcheck_url.clone());
            set.spawn(async move {
                let Ok(_permit) = sem.acquire_owned().await else {
                    return (proxy.id, failed_check(0, "health check semaphore closed"));
                };
                let res = match url.as_deref() {
                    Some(ep) => probe_via_http_endpoint(&proxy, ep).await,
                    None => whorl_net::proxy::check(&proxy).await,
                };
                (proxy.id, res)
            });
        }
        let mut results = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok(item) = res {
                results.push(item);
            }
        }
        let (now, cooldown_ms, max_fail) = (
            now_millis(),
            duration_ms_i64(self.config.cooldown_duration),
            self.config.max_consecutive_failures,
        );
        let mut events = Vec::new();
        let mut st = self.lock_state();
        for (id, res) in results {
            let entry = st.health.entry(id.clone()).or_insert_with(|| ProxyHealth {
                proxy_id: id.clone(),
                ok: true,
                ..ProxyHealth::default()
            });
            if let Some(tr) = apply_probe_result(entry, &res, now, max_fail, cooldown_ms) {
                events.push((id, tr));
            }
        }
        Ok(events)
    }

    /// 过滤健康/冷却/配额/地域并按策略挑选代理，选中后递增 `in_use`。
    pub(crate) fn select_proxy(
        &self,
        country_code: Option<&str>,
        exclude_ids: &[String],
    ) -> Result<Proxy, PoolError> {
        self.sync_from_store();
        let now = now_millis();
        let want = country_code
            .or(self.config.country_code.as_deref())
            .map(normalize_country)
            .filter(|s| !s.is_empty());
        let max_per = self.config.max_sessions_per_proxy;
        let mut st = self.lock_state();
        let mut cands: Vec<(String, i64)> = st
            .proxies
            .values()
            .filter_map(|p| {
                let h = st.health.get(&p.id)?;
                (!exclude_ids.iter().any(|x| x == &p.id)
                    && eligible(h, p, now, max_per, want.as_deref()))
                .then(|| (p.id.clone(), h.latency_ms))
            })
            .collect();
        if cands.is_empty() {
            let filter = want.unwrap_or_else(|| "ANY".into());
            return Err(PoolError::NoHealthyProxy(format!(
                "无可用代理（total={}, country={filter}, excluded={}）",
                st.proxies.len(),
                exclude_ids.len()
            )));
        }
        cands.sort_by(|a, b| a.0.cmp(&b.0));
        let chosen_id = match self.config.policy {
            ProxySelectPolicy::RoundRobin => cands
                [self.rr_cursor.fetch_add(1, Ordering::Relaxed) % cands.len()]
            .0
            .clone(),
            ProxySelectPolicy::LeastLatency => cands
                .iter()
                .min_by_key(|(id, ms)| (if *ms <= 0 { i64::MAX } else { *ms }, id.as_str()))
                .map_or_else(|| cands[0].0.clone(), |x| x.0.clone()),
            ProxySelectPolicy::Random => cands[(self.next_rand() as usize) % cands.len()].0.clone(),
        };
        if let Some(h) = st.health.get_mut(&chosen_id) {
            h.in_use = h.in_use.saturating_add(1);
        }
        st.proxies
            .get(&chosen_id)
            .cloned()
            .ok_or_else(|| PoolError::NoHealthyProxy(format!("代理 {chosen_id} 已被移除")))
    }

    pub(crate) fn mark_in_use(&self, proxy_id: &str) {
        if let Some(h) = self.lock_state().health.get_mut(proxy_id) {
            h.in_use = h.in_use.saturating_add(1);
        }
    }

    pub(crate) fn release_proxy(&self, proxy_id: &str) {
        if let Some(h) = self.lock_state().health.get_mut(proxy_id) {
            h.in_use = h.in_use.saturating_sub(1);
        }
    }

    pub(crate) fn report_risk(&self, proxy_id: &str, trigger: &RiskTrigger) {
        let (now, cd) = (now_millis(), duration_ms_i64(self.config.cooldown_duration));
        let mut st = self.lock_state();
        let e = st
            .health
            .entry(proxy_id.to_string())
            .or_insert_with(|| ProxyHealth {
                proxy_id: proxy_id.to_string(),
                ..ProxyHealth::default()
            });
        e.ok = false;
        e.cooldown_until_ms = now.saturating_add(cd);
        e.last_checked_at = now;
        e.last_error = format_risk_trigger(trigger);
    }

    pub(crate) fn health_list(&self) -> Vec<ProxyHealth> {
        self.sync_from_store();
        let mut out: Vec<_> = self.lock_state().health.values().cloned().collect();
        out.sort_by(|a, b| a.proxy_id.cmp(&b.proxy_id));
        out
    }

    pub(crate) fn proxy_health(&self, proxy_id: &str) -> Option<ProxyHealth> {
        self.lock_state().health.get(proxy_id).cloned()
    }

    pub(crate) fn is_proxy_reusable(&self, proxy_id: &str) -> bool {
        let (now, max_per) = (now_millis(), self.config.max_sessions_per_proxy);
        self.lock_state().health.get(proxy_id).is_some_and(|h| {
            h.ok && h.cooldown_until_ms <= now && (max_per == 0 || h.in_use < max_per)
        })
    }

    pub(crate) fn has_healthy_proxies(&self) -> bool {
        self.sync_from_store();
        let now = now_millis();
        self.lock_state()
            .health
            .values()
            .any(|h| h.ok && h.cooldown_until_ms <= now)
    }

    pub(crate) fn healthy_and_total_counts(&self) -> (usize, usize) {
        let now = now_millis();
        let st = self.lock_state();
        let ok = st
            .health
            .values()
            .filter(|h| h.ok && h.cooldown_until_ms <= now)
            .count();
        (ok, st.health.len())
    }

    fn next_rand(&self) -> u64 {
        let mut x = self
            .rand_state
            .fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed)
            ^ (now_millis() as u64);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
}

fn init_health(p: &Proxy) -> ProxyHealth {
    let checked = p.last_check_at > 0;
    ProxyHealth {
        proxy_id: p.id.clone(),
        // 未探测过的代理不得假定健康，避免死代理在未显式指定代理时劫持直连会话。
        ok: checked && p.last_check_ok,
        country: normalize_country(&p.country),
        exit_ip: p.exit_ip.clone(),
        latency_ms: p.latency_ms,
        consecutive_failures: u32::from(checked && !p.last_check_ok),
        cooldown_until_ms: 0,
        in_use: 0,
        last_checked_at: p.last_check_at,
        last_error: p.last_error.clone(),
    }
}

fn eligible(h: &ProxyHealth, p: &Proxy, now: i64, max_per: usize, want: Option<&str>) -> bool {
    if h.cooldown_until_ms > now || !h.ok || (max_per > 0 && h.in_use >= max_per) {
        return false;
    }
    want.is_none_or(|w| {
        let c = if h.country.is_empty() {
            &p.country
        } else {
            &h.country
        };
        normalize_country(c).eq_ignore_ascii_case(w)
    })
}

pub(crate) fn apply_probe_result(
    e: &mut ProxyHealth,
    res: &CheckResult,
    now_ms: i64,
    max_fail: u32,
    cooldown_ms: i64,
) -> Option<RiskTrigger> {
    e.last_checked_at = now_ms;
    if res.ok {
        let (prev, next) = (
            normalize_country(&e.country),
            normalize_country(&res.country),
        );
        e.ok = true;
        if !next.is_empty() {
            e.country = next.clone();
        }
        e.exit_ip.clone_from(&res.exit_ip);
        e.latency_ms = res.latency_ms;
        e.consecutive_failures = 0;
        e.last_error.clear();
        if e.cooldown_until_ms > 0 && e.cooldown_until_ms <= now_ms {
            e.cooldown_until_ms = 0;
        }
        return (!prev.is_empty() && !next.is_empty() && !prev.eq_ignore_ascii_case(&next))
            .then_some(RiskTrigger::IpCountryChanged {
                expected: prev,
                actual: next,
            });
    }
    e.consecutive_failures = e.consecutive_failures.saturating_add(1);
    e.last_error = if res.error.is_empty() {
        "proxy health check failed".into()
    } else {
        res.error.clone()
    };
    if e.consecutive_failures >= max_fail.max(1) {
        e.ok = false;
        e.cooldown_until_ms = now_ms.saturating_add(cooldown_ms);
        return Some(RiskTrigger::ProxyOffline);
    }
    None
}

pub(crate) fn normalize_country(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.len() == 2 && t.is_ascii() {
        return t.to_ascii_uppercase();
    }
    let lower = t.to_ascii_lowercase();
    COUNTRY_ALIASES
        .iter()
        .find_map(|(k, v)| (*k == lower).then(|| (*v).to_string()))
        .unwrap_or_else(|| t.to_ascii_uppercase())
}

fn format_risk_trigger(trigger: &RiskTrigger) -> String {
    match trigger {
        RiskTrigger::Captcha => "risk: captcha".into(),
        RiskTrigger::HttpStatus { status } => format!("risk: http status {status}"),
        RiskTrigger::IpCountryChanged { expected, actual } => {
            format!("risk: ip country changed ({expected} -> {actual})")
        }
        RiskTrigger::ProxyOffline => "risk: proxy offline".into(),
        RiskTrigger::Timeout => "risk: timeout".into(),
        RiskTrigger::Other { reason } => format!("risk: {reason}"),
    }
}

fn duration_ms_i64(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

fn failed_check(latency_ms: i64, msg: impl Into<String>) -> CheckResult {
    CheckResult {
        latency_ms,
        error: msg.into(),
        ..CheckResult::default()
    }
}

#[derive(Default, Deserialize)]
struct IpCheckBody {
    success: Option<bool>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    country_code: String,
    #[serde(default, rename = "countryCode")]
    country_code_camel: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    ip: String,
    #[serde(default)]
    query: String,
}

async fn probe_via_http_endpoint(proxy: &Proxy, endpoint: &str) -> CheckResult {
    let start = Instant::now();
    let elapsed = || i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
    let addr = format!("{}:{}", proxy.host, proxy.port);
    let Ok(Ok(mut stream)) =
        tokio::time::timeout(HTTP_PROBE_TIMEOUT, TcpStream::connect(&addr)).await
    else {
        return failed_check(elapsed(), format!("connect proxy {addr} failed"));
    };
    let host = endpoint
        .strip_prefix("http://")
        .or_else(|| endpoint.strip_prefix("https://"))
        .and_then(|r| r.split('/').next())
        .unwrap_or("localhost");
    let req = format!("GET {endpoint} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    if tokio::time::timeout(HTTP_PROBE_TIMEOUT, stream.write_all(req.as_bytes()))
        .await
        .is_err()
    {
        return failed_check(elapsed(), "write probe request failed");
    }
    let mut raw = Vec::new();
    let res = tokio::time::timeout(
        HTTP_PROBE_TIMEOUT,
        stream.take(MAX_HTTP_PROBE_BYTES).read_to_end(&mut raw),
    )
    .await;
    let latency = elapsed();
    if !matches!(res, Ok(Ok(_))) {
        return failed_check(latency, "read probe response failed");
    }
    let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return failed_check(latency, "invalid http response");
    };
    let status = String::from_utf8_lossy(&raw[..pos])
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    if status != 200 {
        return failed_check(latency, format!("probe http status {status}"));
    }
    let Ok(b) = serde_json::from_slice::<IpCheckBody>(&raw[pos + 4..]) else {
        return failed_check(latency, "invalid probe json");
    };
    if !b.success.unwrap_or(b.status == "success") {
        return failed_check(
            latency,
            if b.message.is_empty() {
                "probe failed"
            } else {
                &b.message
            },
        );
    }
    let country = [b.country_code, b.country_code_camel, b.country]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    let exit_ip = if b.ip.is_empty() { b.query } else { b.ip };
    CheckResult {
        ok: true,
        exit_ip,
        country: normalize_country(&country),
        latency_ms: latency,
        ..CheckResult::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn refresh_once_detects_country_drift_and_offline() {
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = ln.local_addr().unwrap().port();
        let seq = Arc::new(AtomicUsize::new(0));
        let seq_bg = Arc::clone(&seq);
        let srv = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut s, _) = ln.accept().await.unwrap();
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf).await;
                let body = if seq_bg.fetch_add(1, Ordering::SeqCst) == 0 {
                    r#"{"success":true,"country_code":"US","ip":"1.1.1.1"}"#
                } else {
                    r#"{"success":true,"country_code":"DE","ip":"2.2.2.2"}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        let dead = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        for (id, p) in [("px_live", port), ("px_dead", dead)] {
            store
                .put_proxy(Proxy {
                    id: id.into(),
                    protocol: "http".into(),
                    host: "127.0.0.1".into(),
                    port: i64::from(p),
                    country: "US".into(),
                    last_check_ok: true,
                    last_check_at: 1,
                    ..Proxy::default()
                })
                .unwrap();
        }
        let sched = ProxyScheduler::new_with_ipcheck_url(
            store,
            Arc::new(PoolConfig {
                max_consecutive_failures: 1,
                cooldown_duration: Duration::from_secs(60),
                policy: ProxySelectPolicy::Random,
                ..PoolConfig::default()
            }),
            Some(format!("http://127.0.0.1:{port}/check")),
        )
        .unwrap();
        assert_eq!(sched.select_proxy(Some("us"), &[]).unwrap().country, "US");
        let ev1 = sched.refresh_once().await.unwrap();
        assert!(ev1.contains(&("px_dead".into(), RiskTrigger::ProxyOffline)));
        let ev2 = sched.refresh_once().await.unwrap();
        assert!(ev2.contains(&(
            "px_live".into(),
            RiskTrigger::IpCountryChanged {
                expected: "US".into(),
                actual: "DE".into()
            }
        )));
        srv.abort();
    }

    #[test]
    fn unchecked_proxy_is_not_treated_as_healthy() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .put_proxy(Proxy {
                id: "px_unchecked".into(),
                protocol: "http".into(),
                host: "198.51.100.10".into(),
                port: 8080,
                last_check_at: 0,
                last_check_ok: false,
                ..Proxy::default()
            })
            .unwrap();
        let sched = ProxyScheduler::new(store, Arc::new(PoolConfig::default())).unwrap();
        assert!(!sched.has_healthy_proxies());
        assert!(sched.select_proxy(None, &[]).is_err());
    }
}
