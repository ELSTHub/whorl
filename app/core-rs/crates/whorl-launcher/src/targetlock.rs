//! 按 windowId 的 CDP target 互斥（Go `targetlock.go`）。
//!
//! verify 与 arrange 都会在同一个内核上开 target；两条路径都是"读一个 target →
//! 若干 CDP 调用 → 关掉"，靠一把按窗口的互斥串起来。粒度是 windowId 而非全局：
//! 一个窗口的 verify 不该阻塞另一个窗口的排列。`window_id` 为空退化成全局锁。
//!
//! ## 为什么是 async 锁
//!
//! 旧实现是 `std::sync::Mutex<bool>` + `Condvar`：`acquire()` 会**阻塞当前 OS 线程**。
//! 两个调用点（`whorl-server` 的 `arrange_windows`、`whorl-launcher` 的 `verify_session`）
//! 都在 async 上下文里拿到 guard 之后**跨 await 持有**它（等 CDP 响应）。由于
//! `TargetGuard` 只含 `Arc`，future 仍是 `Send`、编译通过，但运行时：并发数 ≥ tokio
//! worker 数时，其余请求把 worker 全部堵死在 `cv.wait()` 上，而持锁者等的那条 CDP
//! 读循环任务排不上 worker → 锁永不释放 → 整个服务永久卡死（`GET /health` 也不响应）。
//!
//! 换成 `tokio::sync::Mutex` 后，等待让出 worker，不再占用事件循环线程。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

/// [`target_lock`] 的 RAII 句柄：Drop 即解锁（对应 Go 的 `defer unlock()`）。
pub struct TargetGuard {
    _guard: OwnedMutexGuard<()>,
}

impl std::fmt::Debug for TargetGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TargetGuard").finish_non_exhaustive()
    }
}

/// 表锁是 `std::sync::Mutex`：只在"取/建 Arc"这一小段持有，**不跨 await**，
/// 因此不会阻塞事件循环，也不会与内层的 async 锁形成死锁。
fn table() -> &'static Mutex<HashMap<String, Arc<AsyncMutex<()>>>> {
    static TABLE: OnceLock<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 取该窗口的 CDP target 互斥锁（Go `TargetLock`）。
///
/// 进程级、永不清空：清空反而会造出"同一窗口两把锁"的洞。
///
/// 等待期间让出 tokio worker —— 调用方必须在 async 上下文里 `.await`，
/// 且拿到 guard 之后可以安全地跨 await 持有。
pub async fn target_lock(window_id: &str) -> TargetGuard {
    let cell = {
        let mut t = table()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(
            t.entry(window_id.to_string())
                .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
        )
    };
    TargetGuard {
        _guard: cell.lock_owned().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Go TestTargetLockIsPerWindow：不同 windowId 互不阻塞。
    #[tokio::test]
    async fn different_windows_do_not_block_each_other() {
        let _a = target_lock("win_a").await;
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _b = target_lock("win_b").await;
            let _ = tx.send(());
        });
        tokio::time::timeout(Duration::from_secs(2), rx)
            .await
            .expect("不同 windowId 的锁互相阻塞了")
            .expect("发送端被丢弃");
    }

    /// Go TestTargetLockSerializesSameWindow：同一窗口第二把锁必须等第一把释放。
    #[tokio::test]
    async fn same_window_is_serialized_in_order() {
        let g = target_lock("win_same").await;
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _u = target_lock("win_same").await;
            let _ = tx.send(());
        });
        // 第一把还握着：第二把必须拿不到。
        assert!(
            tokio::time::timeout(Duration::from_millis(80), rx)
                .await
                .is_err(),
            "同一 windowId 的第二把锁没有被互斥"
        );
        drop(g);
        // 第一把释放后第二把必须拿到（复用同一个 receiver 已被 timeout 消费，
        // 这里重新起一次验证可获取性）。
        let (tx2, rx2) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _u = target_lock("win_same").await;
            let _ = tx2.send(());
        });
        tokio::time::timeout(Duration::from_secs(2), rx2)
            .await
            .expect("第一把锁释放后第二把没能拿到")
            .expect("发送端被丢弃");
    }

    #[tokio::test]
    async fn empty_window_id_shares_one_global_lock() {
        let g = target_lock("").await;
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _g = target_lock("").await;
            let _ = tx.send(());
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(80), rx)
                .await
                .is_err(),
            "空 windowId 应退化成全局锁"
        );
        drop(g);
        let (tx2, rx2) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _g = target_lock("").await;
            let _ = tx2.send(());
        });
        tokio::time::timeout(Duration::from_secs(2), rx2)
            .await
            .expect("释放后应可获取")
            .expect("发送端被丢弃");
    }

    /// 关键回归：等待锁的 future 不能占死 worker。
    ///
    /// 旧实现下，若持锁者跨 await 等一个"需要别的 worker 才能推进"的任务，
    /// 而其余 worker 又全被 `cv.wait()` 堵住，就会死锁。这里用单线程 runtime
    /// 复现该形状：持锁者 await 一个 `spawn` 出去的任务，等待者排在后面。
    #[tokio::test(flavor = "current_thread")]
    async fn waiter_does_not_block_the_only_worker() {
        let g = target_lock("win_deadlock").await;
        let (tx, rx) = tokio::sync::oneshot::channel();

        // 等待者：拿不到锁就挂起（必须让出 worker，而不是阻塞它）。
        tokio::spawn(async move {
            let _u = target_lock("win_deadlock").await;
            let _ = tx.send(());
        });

        // 持锁者跨 await 等一个 spawn 出去的任务 —— 单线程 runtime 下，
        // 只有等待者让出了 worker，这个任务才排得上。
        let (inner_tx, inner_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _ = inner_tx.send(());
        });
        tokio::time::timeout(Duration::from_secs(2), inner_rx)
            .await
            .expect("持锁者 await 的任务排不上 worker —— 等待者占死了唯一 worker")
            .expect("发送端被丢弃");

        drop(g);
        tokio::time::timeout(Duration::from_secs(2), rx)
            .await
            .expect("锁释放后等待者仍拿不到")
            .expect("发送端被丢弃");
    }
}
