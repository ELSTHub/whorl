//! `whorl-pool`：爬虫会话池与代理健康轮换门面。
//!
//! 极窄公开面：仅导出 [`CrawlerPool`] 与 [`types`] 中的 8 个类型。
//! 直接显式组合 `Arc<whorl_launcher::Manager>`、`whorl_store::Store` 与 `whorl_net::proxy::check`，
//! 不定义 `SessionDriver` trait 或工厂包装，亦无隐式事件总线。

mod proxy_scheduler;
mod session_pool;
pub mod types;

pub use types::{
    AcquireRequest, PoolConfig, PoolError, PoolStats, PooledSession, ProxyHealth,
    ProxySelectPolicy, RiskTrigger,
};

use std::sync::Arc;

use proxy_scheduler::ProxyScheduler;
use session_pool::SessionPool;
use whorl_launcher::Manager;
use whorl_store::Store;

/// 爬虫会话池顶层门面（可 `Arc` 共享给 MCP / CLI 多客户端并发使用）。
pub struct CrawlerPool {
    inner: Arc<SessionPool>,
    scheduler: Arc<ProxyScheduler>,
}

impl std::fmt::Debug for CrawlerPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrawlerPool").finish_non_exhaustive()
    }
}

impl CrawlerPool {
    /// 创建会话池（不自动拉起后台任务，需显式调用 [`Self::start_background`]）。
    ///
    /// # Errors
    /// `config` 非法（如 `max_concurrency == 0`）时返回 [`PoolError::InvalidConfig`]。
    pub fn new(
        manager: Arc<Manager>,
        store: Store,
        config: PoolConfig,
    ) -> Result<Arc<Self>, PoolError> {
        let cfg = Arc::new(config);
        let scheduler = Arc::new(ProxyScheduler::new(store.clone(), Arc::clone(&cfg))?);
        let inner = Arc::new(SessionPool::new(
            manager,
            store,
            Arc::clone(&cfg),
            Arc::clone(&scheduler),
        )?);
        Ok(Arc::new(Self { inner, scheduler }))
    }

    /// 启动后台代理健康巡检、预热与运行期 `ipLocationPauseSwitch` 漂移检测任务。
    ///
    /// 返回的后台任务句柄在 [`Self::shutdown`] 时自动收敛退出。
    pub fn start_background(&self) {
        self.inner.start_background();
    }

    /// 优雅关闭池：停止后台巡检，关闭全部空闲/租出会话并清理一次性临时目录。
    ///
    /// # Errors
    /// 关闭过程 IO 异常时返回错误。
    pub async fn shutdown(&self) -> Result<(), PoolError> {
        self.inner.shutdown().await
    }

    /// 按 `req` 申请一个健康会话（优先复用匹配的空闲预热会话，否则启动新会话）。
    ///
    /// # Errors
    /// 池已关闭、无健康代理或等待/启动超时返回对应 [`PoolError`]。
    pub async fn acquire(&self, req: AcquireRequest) -> Result<PooledSession, PoolError> {
        self.inner.acquire(req).await
    }

    /// 归还租约：健康且非临时会话放回预热复用队列，否则关闭并彻底清理临时目录。
    ///
    /// # Errors
    /// `lease_id` 不存在或已释放时返回 [`PoolError::LeaseNotFound`]。
    pub async fn release(&self, lease_id: &str) -> Result<(), PoolError> {
        self.inner.release(lease_id).await
    }

    /// 获取池当前聚合统计快照。
    #[must_use]
    pub fn stats(&self) -> PoolStats {
        self.inner.stats()
    }

    /// 获取全部纳管代理的健康状态列表。
    #[must_use]
    pub fn proxy_health_list(&self) -> Vec<ProxyHealth> {
        self.scheduler.health_list()
    }

    /// 报告某租约命中风控/异常：将该租约所用代理置入冷却，关闭旧会话并换用健康代理拉起替代会话。
    ///
    /// # Errors
    /// `lease_id` 不存在、无可用替代代理或重启失败时返回对应 [`PoolError`]。
    pub async fn report_risk_and_rotate(
        &self,
        lease_id: &str,
        trigger: RiskTrigger,
    ) -> Result<PooledSession, PoolError> {
        self.inner.report_risk_and_rotate(lease_id, trigger).await
    }

    /// 同步更新活跃租约的底层 `Session`（如人机接管 `headless ↔ headful` 切换后）。
    pub fn replace_session(&self, lease_id: &str, session: whorl_launcher::Session) -> bool {
        self.inner.replace_session(lease_id, session)
    }

    /// 返回运行期因 `ipLocationPauseSwitch` 或风控被自动暂停的会话列表。
    ///
    /// 元组依次为 `(window_id, trigger, paused_at_unix_ms)`。
    #[must_use]
    pub fn paused_windows(&self) -> Vec<(String, RiskTrigger, i64)> {
        self.inner.paused_windows()
    }
}
