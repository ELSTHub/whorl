//! 会话池内部实现（`pub(crate)`）：`Semaphore` 并发上限、临时目录生命周期、预热复用、
//! 风控冷却轮换与运行期 `ipLocationPauseSwitch` 漂移暂停。
//!
//! 直接显式组合 `Arc<Manager>`、`Store` 与 `Arc<ProxyScheduler>`，无 `SessionDriver` trait
//! 与隐式事件总线。

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinHandle;
use whorl_launcher::{Manager, OpenOptions, Session};
use whorl_model::{Proxy, Window, now_millis};
use whorl_store::Store;

use crate::proxy_scheduler::{ProxyScheduler, normalize_country};
use crate::types::{AcquireRequest, PoolConfig, PoolError, PoolStats, PooledSession, RiskTrigger};

const EPHEMERAL_ROOT_DIR: &str = "whorl-ephemeral";
const MIN_BG_INTERVAL: Duration = Duration::from_millis(50);
const ENV_IPCHECK_URL: &str = "WHORL_IPCHECK_URL";
const PROXY_ALIGN_PROBE_TIMEOUT: Duration = Duration::from_millis(3200);
static GLOBAL_LEASE_SEQ: AtomicU64 = AtomicU64::new(1);

struct ActiveLease {
    pooled: PooledSession,
    request: AcquireRequest,
    ephemeral: bool,
    ip_location_pause_switch: bool,
    _permit: OwnedSemaphorePermit,
}

struct WarmEntry {
    pooled: PooledSession,
    direct: bool,
    headless: bool,
    enable_control: bool,
}

#[derive(Default)]
struct PoolState {
    closed: bool,
    leased: HashMap<String, ActiveLease>,
    warm_queue: VecDeque<WarmEntry>,
    paused: HashMap<String, (RiskTrigger, i64)>,
    total_acquired: u64,
    total_released: u64,
    total_rotations: u64,
    total_restarts: u64,
}

struct BackgroundHandle {
    cancel_tx: watch::Sender<bool>,
    join: JoinHandle<()>,
}

pub(crate) struct SessionPool {
    manager: Arc<Manager>,
    _store: Store,
    config: Arc<PoolConfig>,
    scheduler: Arc<ProxyScheduler>,
    semaphore: Arc<Semaphore>,
    closed: AtomicBool,
    lease_seq: AtomicU64,
    state: Mutex<PoolState>,
    bg: Mutex<Option<BackgroundHandle>>,
}

impl SessionPool {
    pub(crate) fn new(
        manager: Arc<Manager>,
        store: Store,
        config: Arc<PoolConfig>,
        scheduler: Arc<ProxyScheduler>,
    ) -> Result<Self, PoolError> {
        if config.max_concurrency == 0 {
            return Err(PoolError::InvalidConfig("max_concurrency 必须 >= 1".into()));
        }
        if config.acquire_timeout.is_zero() {
            return Err(PoolError::InvalidConfig("acquire_timeout 必须 > 0".into()));
        }
        let max_c = config.max_concurrency;
        Ok(Self {
            manager,
            _store: store,
            config,
            scheduler,
            semaphore: Arc::new(Semaphore::new(max_c)),
            closed: AtomicBool::new(false),
            lease_seq: AtomicU64::new(1),
            state: Mutex::new(PoolState::default()),
            bg: Mutex::new(None),
        })
    }

    fn lock_state(&self) -> MutexGuard<'_, PoolState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// 幂等启动后台巡检、预热回收与运行期 `ipLocationPauseSwitch` 漂移检测任务。
    pub(crate) fn start_background(self: &Arc<Self>) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let mut bg = self.bg.lock().unwrap_or_else(|p| p.into_inner());
        if bg.is_some() {
            return;
        }
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let pool = Arc::clone(self);
        let interval = self.config.health_check_interval.max(MIN_BG_INTERVAL);
        let join = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    c = cancel_rx.changed() => if c.is_err() || *cancel_rx.borrow() { break; },
                    _ = ticker.tick() => {
                        if *cancel_rx.borrow() || pool.closed.load(Ordering::Acquire) { break; }
                        tokio::select! {
                            biased;
                            c = cancel_rx.changed() => if c.is_err() || *cancel_rx.borrow() { break; },
                            () = pool.maintenance_tick() => {}
                        }
                    }
                }
            }
        });
        *bg = Some(BackgroundHandle { cancel_tx, join });
    }

    /// 优雅关闭池：取消后台任务、关闭全部活跃与预热会话并彻底删除所有临时目录。
    pub(crate) async fn shutdown(&self) -> Result<(), PoolError> {
        self.closed.store(true, Ordering::Release);
        self.semaphore.close();
        let bg = self.bg.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(h) = bg {
            let _ = h.cancel_tx.send(true);
            let _ = h.join.await;
        }
        let (leased, warm) = {
            let mut st = self.lock_state();
            st.closed = true;
            (
                st.leased.drain().map(|(_, v)| v).collect::<Vec<_>>(),
                st.warm_queue.drain(..).collect::<Vec<_>>(),
            )
        };
        let targets: Vec<(PooledSession, bool)> = leased
            .into_iter()
            .map(|l| (l.pooled, true))
            .chain(warm.into_iter().map(|w| (w.pooled, false)))
            .collect();
        if !targets.is_empty() {
            const SHUTDOWN_CONCURRENCY: usize = 8;
            let sem = Arc::new(Semaphore::new(SHUTDOWN_CONCURRENCY));
            let mut set = tokio::task::JoinSet::new();
            for (pooled, release_proxy) in targets {
                let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                    break;
                };
                let manager = Arc::clone(&self.manager);
                let scheduler = Arc::clone(&self.scheduler);
                set.spawn(async move {
                    let _permit = permit;
                    destroy_pooled_parts(&manager, &scheduler, &pooled, release_proxy).await;
                });
            }
            while let Some(joined) = set.join_next().await {
                if let Err(e) = joined {
                    tracing::warn!(target: "whorl_pool", error = %e, "shutdown destroy task failed");
                }
            }
        }
        Ok(())
    }

    /// 申请健康会话：优先复用预热队列，遇死会话自愈回收，未命中则按代理策略启动新会话。
    pub(crate) async fn acquire(&self, req: AcquireRequest) -> Result<PooledSession, PoolError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(PoolError::Closed);
        }
        if req.direct && (req.proxy.is_some() || req.country_code.is_some()) {
            return Err(PoolError::InvalidConfig(
                "direct 与 proxy、countryCode 互斥".into(),
            ));
        }
        let permit = match tokio::time::timeout(
            self.config.acquire_timeout,
            Arc::clone(&self.semaphore).acquire_owned(),
        )
        .await
        {
            Ok(Ok(p)) => p,
            Ok(Err(_)) => return Err(PoolError::Closed),
            Err(_) => {
                return Err(PoolError::AcquireTimeout {
                    timeout_ms: u64::try_from(self.config.acquire_timeout.as_millis())
                        .unwrap_or(u64::MAX),
                });
            }
        };
        if self.closed.load(Ordering::Acquire) {
            return Err(PoolError::Closed);
        }
        let ephemeral = req.ephemeral.unwrap_or(self.config.ephemeral);
        let want_headless = req.headless.or(req.window.headless).unwrap_or(true);
        let want_country = req
            .country_code
            .as_deref()
            .or(self.config.country_code.as_deref())
            .map(normalize_country)
            .filter(|s| !s.is_empty());

        let (hit, dead) =
            self.pop_matching_warm(&req, ephemeral, want_headless, want_country.as_deref());
        for d in dead {
            self.destroy_pooled(&d.pooled, false).await;
        }
        if let Some(mut entry) = hit {
            if let Some(ref pid) = entry.pooled.proxy_id {
                self.scheduler.mark_in_use(pid);
            }
            entry.pooled.lease_id = self.next_lease_id();
            entry.pooled.acquired_at = now_millis();
            return match self.register_lease(entry.pooled, req, ephemeral, permit, false) {
                Ok(p) => Ok(p),
                Err(p) => {
                    self.destroy_pooled(&p, true).await;
                    Err(PoolError::Closed)
                }
            };
        }
        self.launch_fresh(req, ephemeral, &[], permit, false).await
    }

    /// 归还租约：健康且非临时且预热队列未满时放入复用队列，否则关闭并彻底清理临时目录。
    pub(crate) async fn release(&self, lease_id: &str) -> Result<(), PoolError> {
        let lease = {
            let mut st = self.lock_state();
            let l = st
                .leased
                .remove(lease_id)
                .ok_or_else(|| PoolError::LeaseNotFound(lease_id.to_string()))?;
            st.total_released = st.total_released.saturating_add(1);
            l
        };
        if let Some(ref pid) = lease.pooled.proxy_id {
            self.scheduler.release_proxy(pid);
        }
        let can_warm = !lease.ephemeral
            && self.config.warm_size > 0
            && !self.closed.load(Ordering::Acquire)
            && is_session_healthy(&lease.pooled.session, lease.request.enable_control);
        if can_warm {
            let mut st = self.lock_state();
            if !st.closed && st.warm_queue.len() < self.config.warm_size {
                st.warm_queue.push_back(WarmEntry {
                    pooled: lease.pooled,
                    direct: lease.request.direct,
                    headless: lease
                        .request
                        .headless
                        .or(lease.request.window.headless)
                        .unwrap_or(true),
                    enable_control: lease.request.enable_control,
                });
                return Ok(());
            }
        }
        self.destroy_pooled(&lease.pooled, false).await;
        Ok(())
    }

    /// 风控轮换：冷却旧代理、关闭旧会话并清理临时目录，排除旧代理拉起替代会话。
    pub(crate) async fn report_risk_and_rotate(
        &self,
        lease_id: &str,
        trigger: RiskTrigger,
    ) -> Result<PooledSession, PoolError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(PoolError::Closed);
        }
        let old = {
            let mut st = self.lock_state();
            if st.leased.get(lease_id).is_some_and(|l| l.request.direct) {
                return Err(PoolError::InvalidConfig("直连会话不能轮换代理".into()));
            }
            st.leased
                .remove(lease_id)
                .ok_or_else(|| PoolError::LeaseNotFound(lease_id.to_string()))?
        };
        let mut exclude_ids = Vec::new();
        if let Some(ref old_pid) = old.pooled.proxy_id {
            self.scheduler.report_risk(old_pid, &trigger);
            self.scheduler.release_proxy(old_pid);
            exclude_ids.push(old_pid.clone());
        }
        self.destroy_pooled(&old.pooled, false).await;
        let mut next_req = old.request;
        next_req.proxy = None;
        self.launch_fresh(next_req, old.ephemeral, &exclude_ids, old._permit, true)
            .await
    }

    pub(crate) fn stats(&self) -> PoolStats {
        let (healthy_proxies, total_proxies) = self.scheduler.healthy_and_total_counts();
        let st = self.lock_state();
        let (warm_idle, leased) = (st.warm_queue.len(), st.leased.len());
        PoolStats {
            active_sessions: warm_idle + leased,
            warm_idle,
            leased,
            max_concurrency: self.config.max_concurrency,
            total_acquired: st.total_acquired,
            total_released: st.total_released,
            total_rotations: st.total_rotations,
            total_restarts: st.total_restarts,
            paused_count: st.paused.len(),
            healthy_proxies,
            total_proxies,
        }
    }

    /// 同步替换活跃租约关联的底层 `Session`（如 HITL 人机接管重启后更新为新 PID 与 `ext_ctl`）。
    pub(crate) fn replace_session(&self, lease_id: &str, session: Session) -> bool {
        let mut st = self.lock_state();
        if let Some(entry) = st.leased.get_mut(lease_id) {
            entry.pooled.session = session;
            true
        } else {
            false
        }
    }

    pub(crate) fn paused_windows(&self) -> Vec<(String, RiskTrigger, i64)> {
        let mut out: Vec<_> = self
            .lock_state()
            .paused
            .iter()
            .map(|(wid, (tr, at))| (wid.clone(), tr.clone(), *at))
            .collect();
        out.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
        out
    }

    pub(crate) async fn maintenance_tick(&self) {
        let events = self.scheduler.refresh_once().await.unwrap_or_default();
        self.enforce_ip_location_pause(&events).await;
        self.reap_dead_warm_sessions().await;
    }

    /// 运行期 `ipLocationPauseSwitch` 联动：关闭受影响会话并清理临时目录后再写入暂停记录。
    pub(crate) async fn enforce_ip_location_pause(&self, events: &[(String, RiskTrigger)]) {
        let ev_map: HashMap<&str, &RiskTrigger> =
            events.iter().map(|(id, tr)| (id.as_str(), tr)).collect();
        let now = now_millis();
        let to_pause: Vec<(ActiveLease, RiskTrigger)> = {
            let mut st = self.lock_state();
            let matched: Vec<_> = st
                .leased
                .iter()
                .filter_map(|(id, l)| {
                    let pid = l
                        .ip_location_pause_switch
                        .then_some(l.pooled.proxy_id.as_deref())??;
                    let tr = ev_map
                        .get(pid)
                        .copied()
                        .filter(|t| {
                            matches!(
                                t,
                                RiskTrigger::IpCountryChanged { .. } | RiskTrigger::ProxyOffline
                            )
                        })
                        .cloned()
                        .or_else(|| self.detect_drift(pid, &l.pooled.country, now))?;
                    Some((id.clone(), tr))
                })
                .collect();
            matched
                .into_iter()
                .filter_map(|(id, tr)| st.leased.remove(&id).map(|l| (l, tr)))
                .collect()
        };
        for (lease, trigger) in to_pause {
            tracing::warn!(
                target: "whorl_pool",
                window_id = %lease.pooled.window_id,
                proxy_id = ?lease.pooled.proxy_id,
                "ipLocationPauseSwitch triggered: closing active session"
            );
            self.destroy_pooled(&lease.pooled, true).await;
            self.lock_state()
                .paused
                .insert(lease.pooled.window_id.clone(), (trigger, now));
        }
    }

    fn detect_drift(&self, pid: &str, expected: &str, now: i64) -> Option<RiskTrigger> {
        let h = self.scheduler.proxy_health(pid)?;
        if !h.ok && h.cooldown_until_ms > now {
            return Some(RiskTrigger::ProxyOffline);
        }
        if !expected.is_empty()
            && !h.country.is_empty()
            && !expected.eq_ignore_ascii_case(&h.country)
        {
            return Some(RiskTrigger::IpCountryChanged {
                expected: normalize_country(expected),
                actual: normalize_country(&h.country),
            });
        }
        None
    }

    async fn reap_dead_warm_sessions(&self) {
        let dead = {
            let mut st = self.lock_state();
            let (mut alive, mut dead) = (VecDeque::with_capacity(st.warm_queue.len()), Vec::new());
            while let Some(e) = st.warm_queue.pop_front() {
                if is_session_healthy(&e.pooled.session, e.enable_control) {
                    alive.push_back(e);
                } else {
                    st.total_restarts = st.total_restarts.saturating_add(1);
                    dead.push(e);
                }
            }
            st.warm_queue = alive;
            dead
        };
        for e in dead {
            self.destroy_pooled(&e.pooled, false).await;
        }
    }

    fn pop_matching_warm(
        &self,
        req: &AcquireRequest,
        ephemeral: bool,
        want_headless: bool,
        want_country: Option<&str>,
    ) -> (Option<WarmEntry>, Vec<WarmEntry>) {
        let mut st = self.lock_state();
        let (mut kept, mut dead, mut found) = (
            VecDeque::with_capacity(st.warm_queue.len()),
            Vec::new(),
            None,
        );
        while let Some(e) = st.warm_queue.pop_front() {
            if !is_session_healthy(&e.pooled.session, e.enable_control) {
                st.total_restarts = st.total_restarts.saturating_add(1);
                dead.push(e);
            } else if found.is_none()
                && warm_matches(
                    &e,
                    req,
                    ephemeral,
                    want_headless,
                    want_country,
                    &self.scheduler,
                )
            {
                found = Some(e);
            } else if e.pooled.window_id == req.window.id && (req.direct || e.direct) {
                // 同一窗口切换直连策略时，先关闭占用该 profile 的不兼容预热会话。
                dead.push(e);
            } else {
                kept.push_back(e);
            }
        }
        st.warm_queue = kept;
        (found, dead)
    }

    async fn launch_fresh(
        &self,
        req: AcquireRequest,
        ephemeral: bool,
        exclude_ids: &[String],
        permit: OwnedSemaphorePermit,
        is_rotation: bool,
    ) -> Result<PooledSession, PoolError> {
        let (selected_proxy, proxy_id, country) = self.resolve_proxy(&req, exclude_ids)?;
        let lease_id = self.next_lease_id();
        let ephemeral_dir = if ephemeral {
            create_ephemeral_dir(&lease_id)
                .inspect_err(|_| {
                    if let Some(ref pid) = proxy_id {
                        self.scheduler.release_proxy(pid);
                    }
                })?
                .into()
        } else {
            None
        };
        let mut window = req.window.clone();
        if window.id.trim().is_empty() {
            window.id = lease_id.clone();
        } else if ephemeral
            && self
                .lock_state()
                .leased
                .values()
                .any(|l| l.pooled.window_id == window.id)
        {
            window.id = format!("{}_{lease_id}", window.id);
        }
        if let Some(ref px) = selected_proxy {
            align_window_for_selected_proxy(&mut window, px, &proxy_probe_endpoint()).await;
        }
        let headless = req.headless.or(window.headless).unwrap_or(true);
        let mut opts = OpenOptions::default()
            .with_headless(headless)
            .with_control(req.enable_control)
            .with_no_activate(req.no_activate);
        if let Some(ref dir) = ephemeral_dir {
            opts = opts.with_ephemeral_profile_dir(dir);
        }
        let session = match self
            .manager
            .open(&window, selected_proxy.as_ref(), opts)
            .await
        {
            Ok(s) => s,
            Err(e) => {
                if let Some(ref dir) = ephemeral_dir {
                    remove_ephemeral_dir(dir).await;
                }
                if let Some(ref pid) = proxy_id {
                    self.scheduler.release_proxy(pid);
                }
                return Err(PoolError::LaunchFailed(e.to_string()));
            }
        };
        let pooled = PooledSession {
            lease_id,
            window_id: window.id,
            proxy_id,
            country,
            session,
            ephemeral_dir,
            acquired_at: now_millis(),
        };
        match self.register_lease(pooled, req, ephemeral, permit, is_rotation) {
            Ok(p) => Ok(p),
            Err(p) => {
                self.destroy_pooled(&p, true).await;
                Err(PoolError::Closed)
            }
        }
    }

    fn register_lease(
        &self,
        pooled: PooledSession,
        request: AcquireRequest,
        ephemeral: bool,
        permit: OwnedSemaphorePermit,
        is_rotation: bool,
    ) -> Result<PooledSession, Box<PooledSession>> {
        let ip_pause =
            self.config.ip_location_pause_switch || request.window.ip_location_pause_switch;
        let mut st = self.lock_state();
        if st.closed {
            return Err(Box::new(pooled));
        }
        st.leased.insert(
            pooled.lease_id.clone(),
            ActiveLease {
                pooled: pooled.clone(),
                request,
                ephemeral,
                ip_location_pause_switch: ip_pause,
                _permit: permit,
            },
        );
        st.total_acquired = st.total_acquired.saturating_add(1);
        if is_rotation {
            st.total_rotations = st.total_rotations.saturating_add(1);
        }
        Ok(pooled)
    }

    fn resolve_proxy(
        &self,
        req: &AcquireRequest,
        exclude_ids: &[String],
    ) -> Result<(Option<Proxy>, Option<String>, String), PoolError> {
        if req.direct {
            return Ok((None, None, String::new()));
        }
        if let Some(ref explicit) = req.proxy {
            let pid = explicit.id.clone();
            let country = if !explicit.country.is_empty() {
                normalize_country(&explicit.country)
            } else {
                self.scheduler
                    .proxy_health(&pid)
                    .map(|h| h.country)
                    .unwrap_or_default()
            };
            if !pid.is_empty() {
                self.scheduler.mark_in_use(&pid);
            }
            return Ok((
                Some(explicit.clone()),
                (!pid.is_empty()).then_some(pid),
                country,
            ));
        }
        let want = req
            .country_code
            .as_deref()
            .or(self.config.country_code.as_deref());
        if want.is_none() && exclude_ids.is_empty() && !self.scheduler.has_healthy_proxies() {
            return Ok((None, None, String::new()));
        }
        let chosen = self.scheduler.select_proxy(want, exclude_ids)?;
        let country = self
            .scheduler
            .proxy_health(&chosen.id)
            .map(|h| h.country)
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| normalize_country(&chosen.country));
        let pid = chosen.id.clone();
        Ok((Some(chosen), Some(pid), country))
    }

    async fn destroy_pooled(&self, pooled: &PooledSession, release_proxy: bool) {
        destroy_pooled_parts(&self.manager, &self.scheduler, pooled, release_proxy).await;
    }

    fn next_lease_id(&self) -> String {
        let local = self.lease_seq.fetch_add(1, Ordering::Relaxed);
        let global = GLOBAL_LEASE_SEQ.fetch_add(1, Ordering::Relaxed);
        format!(
            "lease_{}_{}_{}_{}",
            std::process::id(),
            now_millis(),
            global,
            local
        )
    }
}

async fn destroy_pooled_parts(
    manager: &Manager,
    scheduler: &ProxyScheduler,
    pooled: &PooledSession,
    release_proxy: bool,
) {
    let _ = manager.close(&pooled.window_id).await;
    if let Some(ref dir) = pooled.ephemeral_dir {
        remove_ephemeral_dir(dir).await;
    }
    if release_proxy && let Some(ref pid) = pooled.proxy_id {
        scheduler.release_proxy(pid);
    }
}

fn proxy_probe_endpoint() -> String {
    std::env::var(ENV_IPCHECK_URL)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| whorl_net::exit_probe::DEFAULT_EXIT_PROBE_URL.to_string())
}

/// 选出代理后、启动内核前把窗口代理引用、时区/语言与出口定位对齐到该代理。
/// 已知代理时区且无需 IP 定位时不发起任何网络探测。
async fn align_window_for_selected_proxy(window: &mut Window, px: &Proxy, probe_endpoint: &str) {
    window.proxy_id = px.id.clone();
    let mut effective_px = px.clone();
    let mut exit_coords: Option<(f64, f64)> = None;

    let need_tz = effective_px.timezone.trim().is_empty()
        && window.auto_timezone_on()
        && !window.timezone_manual;
    let need_geo =
        window.location == whorl_model::location::AUTO_IP && window.geolocation_override.is_none();

    if (need_tz || need_geo) && !effective_px.host.trim().is_empty() && effective_px.port > 0 {
        let proxy_url = effective_px.url();
        let (user, pass) = if effective_px.username.is_empty() {
            (None, None)
        } else {
            (
                Some(effective_px.username.as_str()),
                Some(effective_px.password.as_str()),
            )
        };
        if let Some(d) = whorl_net::exit_probe::probe_exit_details(
            Some(&proxy_url),
            user,
            pass,
            probe_endpoint,
            PROXY_ALIGN_PROBE_TIMEOUT,
        )
        .await
        {
            if effective_px.timezone.trim().is_empty() && !d.timezone.trim().is_empty() {
                effective_px.timezone = d.timezone;
            }
            if let (Some(lat), Some(lon)) = (d.latitude, d.longitude) {
                exit_coords = Some((lat, lon));
            }
        }
    }

    let _ = whorl_consistency::align(window, Some(&effective_px));
    if window.geolocation_override.is_none() {
        window.geolocation_override =
            whorl_model::location::launch_geolocation(window, true, exit_coords);
    }
}

fn warm_matches(
    e: &WarmEntry,
    req: &AcquireRequest,
    ephemeral: bool,
    want_headless: bool,
    want_country: Option<&str>,
    scheduler: &ProxyScheduler,
) -> bool {
    if e.headless != want_headless || e.enable_control != req.enable_control {
        return false;
    }
    if e.pooled.window_id != req.window.id && !(ephemeral && e.pooled.ephemeral_dir.is_some()) {
        return false;
    }
    if req.direct || e.direct {
        return req.direct && e.direct && !ephemeral;
    }
    if let Some(ref explicit) = req.proxy {
        return e.pooled.proxy_id.as_deref() == Some(explicit.id.as_str());
    }
    if let Some(country) = want_country
        && !e.pooled.country.eq_ignore_ascii_case(country)
    {
        return false;
    }
    match e.pooled.proxy_id.as_deref() {
        Some(pid) => scheduler.is_proxy_reusable(pid),
        None => want_country.is_none() && !scheduler.has_healthy_proxies(),
    }
}

pub(crate) fn is_session_healthy(session: &Session, require_control: bool) -> bool {
    if !session.pid_alive() {
        return false;
    }
    if require_control
        && let Some(ctl) = session.ext_ctl()
        && !ctl.is_control_connected()
    {
        return false;
    }
    true
}

fn create_ephemeral_dir(lease_id: &str) -> Result<PathBuf, PoolError> {
    let safe: String = lease_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let dir = std::env::temp_dir().join(EPHEMERAL_ROOT_DIR).join(safe);
    std::fs::create_dir_all(&dir)
        .map_err(|e| PoolError::Other(format!("创建临时目录失败 {}: {e}", dir.display())))?;
    Ok(dir)
}

async fn remove_ephemeral_dir(dir: &Path) {
    for attempt in 0..24 {
        if let Ok(false) = tokio::fs::try_exists(dir).await {
            return;
        }
        match tokio::fs::remove_dir_all(dir).await {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 23 => tokio::time::sleep(Duration::from_millis(50)).await,
            Err(e) => {
                tracing::warn!(target: "whorl_pool", dir = %dir.display(), error = %e, "failed to remove ephemeral dir");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shutdown_marks_state_closed_under_lock_and_blocks_warm_or_lease() {
        let tmp = tempfile::tempdir().expect("tmp");
        let store = Store::open(tmp.path()).expect("store");
        let mgr = Arc::new(Manager::new(tmp.path(), "no-such-kernel"));
        let cfg = Arc::new(PoolConfig::default());
        let sched = Arc::new(ProxyScheduler::new(store.clone(), Arc::clone(&cfg)).expect("sched"));
        let pool = SessionPool::new(mgr, store, cfg, sched).expect("pool");

        assert!(!pool.lock_state().closed);
        pool.shutdown().await.expect("shutdown");
        assert!(
            pool.lock_state().closed,
            "shutdown 必须在 state 锁内置位 closed"
        );
        assert!(pool.lock_state().leased.is_empty());
        assert!(pool.lock_state().warm_queue.is_empty());
    }

    fn proxy_with_tz(id: &str, tz: &str) -> Proxy {
        Proxy {
            id: id.to_string(),
            protocol: "http".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1,
            timezone: tz.to_string(),
            ..Proxy::default()
        }
    }

    #[tokio::test]
    async fn align_known_timezone_proxy_sets_tz_locale_and_proxy_id_without_probe() {
        let px = proxy_with_tz("px_tokyo", "Asia/Tokyo");
        let mut w = Window {
            timezone: "Asia/Shanghai".to_string(),
            language_view: "zh-CN".to_string(),
            location: "ask".to_string(),
            proxy_id: "px_old".to_string(),
            ..Window::default()
        };
        // endpoint 指向不可路由地址；因 px.timezone 已知且 location != AUTO_IP，绝不会发起连接。
        align_window_for_selected_proxy(&mut w, &px, "http://127.0.0.1:1/never").await;
        assert_eq!(w.proxy_id, "px_tokyo");
        assert_eq!(w.timezone, "Asia/Tokyo");
        assert_eq!(w.language_view, "ja-JP");
    }

    #[tokio::test]
    async fn align_respects_manual_timezone_and_auto_timezone_disabled() {
        let px = proxy_with_tz("px_tokyo", "Asia/Tokyo");

        let mut manual = Window {
            timezone: "America/New_York".to_string(),
            language_view: "en-US".to_string(),
            timezone_manual: true,
            location: "ask".to_string(),
            ..Window::default()
        };
        align_window_for_selected_proxy(&mut manual, &px, "http://127.0.0.1:1/never").await;
        assert_eq!(manual.timezone, "America/New_York");
        assert_eq!(manual.proxy_id, "px_tokyo");

        let mut auto_off = Window {
            timezone: "America/New_York".to_string(),
            language_view: "en-US".to_string(),
            auto_timezone_from_proxy: Some(false),
            location: "ask".to_string(),
            ..Window::default()
        };
        align_window_for_selected_proxy(&mut auto_off, &px, "http://127.0.0.1:1/never").await;
        assert_eq!(auto_off.timezone, "America/New_York");
        assert_eq!(auto_off.language_view, "en-US");
        assert_eq!(auto_off.proxy_id, "px_tokyo");
    }

    #[tokio::test]
    async fn align_probes_unknown_proxy_timezone_via_local_mock_proxy() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let body = r#"{"ip":"203.0.113.7","country":"Japan","timezone":"Asia/Tokyo","latitude":35.6762,"longitude":139.6503}"#;
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
        let port = listener.local_addr().expect("addr").port();
        let body_owned = body.to_string();
        let server = tokio::spawn(async move {
            // 本测试至少触发 1 次代理出口探测；关闭监听后任务结束。
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let resp_body = body_owned.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let px = Proxy {
            id: "px_probe".to_string(),
            protocol: "http".to_string(),
            host: "127.0.0.1".to_string(),
            port: i64::from(port),
            timezone: String::new(),
            ..Proxy::default()
        };
        // endpoint 用回环地址通过 endpoint_allowed 校验；代理服务器就是上面的本地 HTTP mock，
        // reqwest 会把绝对 URI 请求发给 mock 代理并拿到出口 JSON。
        let endpoint = format!("http://127.0.0.1:{port}/exit-json");
        let mut w = Window {
            timezone: "America/New_York".to_string(),
            language_view: "en-US".to_string(),
            location: whorl_model::location::AUTO_IP.to_string(),
            geolocation_override: None,
            ..Window::default()
        };
        align_window_for_selected_proxy(&mut w, &px, &endpoint).await;
        server.abort();

        assert_eq!(w.proxy_id, "px_probe");
        assert_eq!(w.timezone, "Asia/Tokyo");
        assert_eq!(w.language_view, "ja-JP");
        assert_eq!(
            w.geolocation_override,
            Some([35.6762, 139.6503]),
            "出口经纬度应回填到 geolocation_override"
        );
    }

    #[tokio::test]
    async fn align_rotating_window_realigns_from_new_york_to_tokyo() {
        let ny = proxy_with_tz("px_ny", "America/New_York");
        let jp = proxy_with_tz("px_jp", "Asia/Tokyo");
        let mut w = Window {
            timezone: "Asia/Shanghai".to_string(),
            language_view: "zh-CN".to_string(),
            location: "ask".to_string(),
            ..Window::default()
        };
        align_window_for_selected_proxy(&mut w, &ny, "http://127.0.0.1:1/never").await;
        assert_eq!(w.timezone, "America/New_York");
        assert_eq!(w.language_view, "en-US");
        assert_eq!(w.proxy_id, "px_ny");

        // 模拟风控轮换：基于租约保存的原始请求模板再对齐到新代理。
        align_window_for_selected_proxy(&mut w, &jp, "http://127.0.0.1:1/never").await;
        assert_eq!(w.timezone, "Asia/Tokyo");
        assert_eq!(w.language_view, "ja-JP");
        assert_eq!(w.proxy_id, "px_jp");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn remove_ephemeral_dir_offloads_off_current_thread_worker() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("ephemeral_profile");
        for sub in 0..8 {
            let sub_dir = target.join(format!("dir_{sub}"));
            std::fs::create_dir_all(&sub_dir).expect("mkdir");
            for i in 0..16 {
                std::fs::write(sub_dir.join(format!("f_{i}.dat")), vec![b'x'; 2048])
                    .expect("write");
            }
        }

        let heavy_done = Arc::new(AtomicBool::new(false));
        let heavy_done_flag = Arc::clone(&heavy_done);
        let dir_to_remove = target.clone();
        let heavy = tokio::spawn(async move {
            remove_ephemeral_dir(&dir_to_remove).await;
            heavy_done_flag.store(true, Ordering::SeqCst);
        });

        let probe_done = Arc::clone(&heavy_done);
        let probe = tokio::spawn(async move { !probe_done.load(Ordering::SeqCst) });

        let (heavy_res, probe_res) = tokio::join!(heavy, probe);
        heavy_res.expect("heavy task");
        assert!(
            probe_res.expect("probe task"),
            "remove_ephemeral_dir 在单线程 Tokio 运行时上应让出 worker 线程，不能同步阻塞"
        );
        assert!(!target.exists(), "ephemeral 目录应已彻底删除");
    }
}
