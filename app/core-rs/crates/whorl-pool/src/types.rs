//! `whorl-pool` 公共类型契约（FROZEN）。
//!
//! 仅这 8 个类型对外公开；内部 `SessionPool` / `ProxyScheduler` 均不暴露。

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use whorl_launcher::Session;
use whorl_model::{Proxy, Window};

/// 代理选择策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxySelectPolicy {
    /// 轮询可用代理。
    #[default]
    RoundRobin,
    /// 优先选择延迟最低的健康代理。
    LeastLatency,
    /// 在健康代理中随机挑选。
    Random,
}

/// 代理池全局配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolConfig {
    /// 最大并发存活会话数（`Semaphore` 许可数）。
    pub max_concurrency: usize,
    /// 预热空闲会话数量目标（0 = 不预热）。
    pub warm_size: usize,
    /// 同一代理同时最多承载的会话数。
    pub max_sessions_per_proxy: usize,
    /// `acquire` 等待空闲许可 / 启动新会话的总超时。
    pub acquire_timeout: Duration,
    /// 后台代理健康巡检间隔。
    pub health_check_interval: Duration,
    /// 触发风控后代理冷却时长。
    pub cooldown_duration: Duration,
    /// 连续失败达到该次数后摘除代理进入冷却。
    pub max_consecutive_failures: u32,
    /// 代理选择策略。
    pub policy: ProxySelectPolicy,
    /// 默认地域过滤（ISO 两字母国家码，如 `US`；None = 不限地域）。
    pub country_code: Option<String>,
    /// 运行期 `ipLocationPauseSwitch`：代理出口国家漂移或失联时自动暂停/关闭受管会话。
    pub ip_location_pause_switch: bool,
    /// 默认使用一次性临时 profile 目录，会话释放/销毁时彻底清理。
    pub ephemeral: bool,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            max_concurrency: 8,
            warm_size: 2,
            max_sessions_per_proxy: 1,
            acquire_timeout: Duration::from_secs(60),
            health_check_interval: Duration::from_secs(60),
            cooldown_duration: Duration::from_secs(300),
            max_consecutive_failures: 3,
            policy: ProxySelectPolicy::default(),
            country_code: None,
            ip_location_pause_switch: false,
            ephemeral: true,
        }
    }
}

/// 单次 `acquire` 请求。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcquireRequest {
    /// 环境指纹与窗口配置（克隆进池，不要求与存储中的窗口 id 一致）。
    pub window: Window,
    /// 显式直连，跳过代理调度和池默认地区；与 proxy、country_code 互斥。
    #[serde(default)]
    pub direct: bool,
    /// 显式指定代理；未指定且未要求直连时由调度器自动选择。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<Proxy>,
    /// 本次请求期望的出口国家码（覆盖 `PoolConfig::country_code`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country_code: Option<String>,
    /// 本次会话是否使用一次性临时 profile 目录（None 用 `PoolConfig::ephemeral`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ephemeral: Option<bool>,
    /// 是否无头（None 用 `window.headless` / `PoolConfig` 默认）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headless: Option<bool>,
    /// 有头时是否后台无焦点启动。
    #[serde(default)]
    pub no_activate: bool,
    /// 是否启用增强双向控制面扩展（默认 true，池化会话需供 MCP/自动化控制）。
    #[serde(default = "default_enable_control")]
    pub enable_control: bool,
}

fn default_enable_control() -> bool {
    true
}

impl AcquireRequest {
    /// 基于窗口模型构造默认请求（无显式代理、启用控制面、默认临时 profile）。
    #[must_use]
    pub fn new(window: Window) -> Self {
        Self {
            window,
            direct: false,
            proxy: None,
            country_code: None,
            ephemeral: None,
            headless: None,
            no_activate: false,
            enable_control: true,
        }
    }
}

/// 从池里租出的一次会话（含租约标识与关联代理信息）。
#[derive(Debug, Clone)]
pub struct PooledSession {
    /// 本次租约唯一标识（release / report_risk_and_rotate 凭据）。
    pub lease_id: String,
    /// 会话对应的窗口 id。
    pub window_id: String,
    /// 实际使用的代理 id（直连为 None）。
    pub proxy_id: Option<String>,
    /// 启动时记录的代理出口国家码（用于运行期漂移检测）。
    pub country: String,
    /// 底层 launcher 会话句柄。
    pub session: Session,
    /// 一次性临时 profile 目录（会话销毁时需彻底删除；非临时会话为 None）。
    pub ephemeral_dir: Option<PathBuf>,
    /// 租出时间（unix 毫秒）。
    pub acquired_at: i64,
}

/// 单个代理的健康状态快照。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyHealth {
    pub proxy_id: String,
    pub ok: bool,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub exit_ip: String,
    pub latency_ms: i64,
    pub consecutive_failures: u32,
    /// 冷却截止时间（unix 毫秒；0 表示未冷却）。
    pub cooldown_until_ms: i64,
    /// 当前正在使用该代理的会话数。
    pub in_use: usize,
    pub last_checked_at: i64,
    #[serde(default)]
    pub last_error: String,
}

/// 池聚合统计快照。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolStats {
    /// 当前活跃会话总数（运行中 + 空闲复用）。
    pub active_sessions: usize,
    /// 已预热待复用的空闲会话数。
    pub warm_idle: usize,
    /// 已租出的会话数。
    pub leased: usize,
    /// 当前并发上限。
    pub max_concurrency: usize,
    /// 累计租出次数。
    pub total_acquired: u64,
    /// 累计归还次数。
    pub total_released: u64,
    /// 风控/故障触发自动轮换次数。
    pub total_rotations: u64,
    /// 健康探活异常自动重启会话次数。
    pub total_restarts: u64,
    /// 运行期 `ipLocationPauseSwitch` 触发暂停的会话数。
    pub paused_count: usize,
    /// 当前健康代理数。
    pub healthy_proxies: usize,
    /// 纳管代理总数。
    pub total_proxies: usize,
}

/// 风控/异常触发原因（`report_risk_and_rotate` 入参，亦记入暂停摘要）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RiskTrigger {
    /// 命中验证码 / 人机验证挑战。
    Captcha,
    /// 命中风控 HTTP 状态码（如 403 / 429）。
    HttpStatus { status: u16 },
    /// 运行期出口国家漂移（原国家 → 现国家）。
    IpCountryChanged { expected: String, actual: String },
    /// 代理失联 / 连续健康检查失败。
    ProxyOffline,
    /// 页面加载超时。
    Timeout,
    /// 其他业务风控特征描述。
    Other { reason: String },
}

/// `whorl-pool` 错误枚举。
#[derive(Debug, thiserror::Error)]
pub enum PoolError {
    /// 配置非法（如 `max_concurrency == 0`）。
    #[error("无效的池配置: {0}")]
    InvalidConfig(String),
    /// 池已关闭，拒绝新的 acquire / 后台任务。
    #[error("会话池已关闭")]
    Closed,
    /// 没有满足地域/健康条件的可用代理。
    #[error("无可用健康代理: {0}")]
    NoHealthyProxy(String),
    /// 获取会话超时。
    #[error("acquire 超时（等待 {timeout_ms} ms）")]
    AcquireTimeout {
        /// 等待超时毫秒数。
        timeout_ms: u64,
    },
    /// 底层 launcher 启动失败。
    #[error("会话启动失败: {0}")]
    LaunchFailed(String),
    /// 指定 lease_id 不在池内。
    #[error("租约不存在或已释放: {0}")]
    LeaseNotFound(String),
    /// 会话因风控已被暂停（`ipLocationPauseSwitch` 等）。
    #[error("会话已被风控暂停（{window_id}）: {reason}")]
    RiskPaused {
        /// 窗口 id。
        window_id: String,
        /// 暂停原因。
        reason: String,
    },
    /// 存储读取失败。
    #[error("读取存储失败: {0}")]
    Store(String),
    /// 其他内部错误。
    #[error("池内部错误: {0}")]
    Other(String),
}
