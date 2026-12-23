//! 关窗口前先请内核自己退出（CDP `Browser.close`），超时再强杀（Go `graceful.go`）。
//!
//! 失败不报错：内核可能已经死了、CDP 端口可能已经关了，这些都意味着"它已经不在了"
//! 或"这条路径走不通"，调用方继续走原来的 kill 兜底。

use std::time::Duration;

use serde_json::Value;

use crate::deps::proc_;

/// pid 是否存活：非正数 / 超过 u32 的 pid 一律不存活（Go `processAlive` 的边界）。
fn process_alive(pid: i64) -> bool {
    u32::try_from(pid).is_ok_and(proc_::is_alive)
}

/// 等 `/json/version` 的上限（Go `2*time.Second`）。
pub const WS_URL_TIMEOUT: Duration = Duration::from_secs(2);
/// `wait_gone` 的轮询间隔（Go `100 * time.Millisecond`）。
pub const WAIT_GONE_POLL: Duration = Duration::from_millis(100);

/// 通过 CDP 请内核自己关闭，最多等 `wait`（Go `gracefulCDPClose`）。
///
/// 返回 `true` 表示发出成功且进程在 `wait` 内退出（或已经不可达）。
pub async fn graceful_cdp_close(port: i64, wait: Duration) -> bool {
    if port <= 0 || port > i64::from(u16::MAX) {
        return false;
    }
    let Ok(port_u16) = u16::try_from(port) else {
        return false;
    };
    let ws = match tokio::time::timeout(WS_URL_TIMEOUT, whorl_cdp::ws_url(port_u16)).await {
        Ok(Ok(u)) => u,
        _ => return false, // 端口上没有 CDP：内核不在或已死
    };
    let Ok(client) = tokio::time::timeout(WS_URL_TIMEOUT, whorl_cdp::Client::connect(&ws)).await
    else {
        return false;
    };
    let Ok(client) = client else {
        return false;
    };

    // 调用被内核关闭连接也是预期结果（它正在退出），不区分。
    let _ = tokio::time::timeout(wait, client.send(None, "Browser.close", Value::Null)).await;

    // 等连接断开或等待时长耗尽。
    tokio::select! {
        () = client.done() => true,
        () = tokio::time::sleep(wait) => false,
    }
}

/// 等 pid 退出，最多 `wait`；`wait <= 0` 时只探一次（Go `waitGone`）。
///
/// 返回 `true` 表示进程已不在。
///
/// **同步阻塞**（`std::thread::sleep` 轮询）：async 上下文里必须包
/// `tokio::task::spawn_blocking`，否则 close / kill 期间会占死 tokio worker 线程。
pub fn wait_gone(pid: i64, wait: Duration) -> bool {
    if pid <= 0 {
        return true;
    }
    if wait.is_zero() {
        return !process_alive(pid);
    }
    let deadline = std::time::Instant::now() + wait;
    loop {
        if !process_alive(pid) {
            return true;
        }
        if std::time::Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(WAIT_GONE_POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_gone_short_circuits_non_positive_pid() {
        assert!(wait_gone(0, Duration::ZERO));
        assert!(wait_gone(-5, Duration::from_secs(1)));
    }

    #[tokio::test]
    async fn graceful_close_rejects_bad_port_and_dead_endpoint() {
        assert!(!graceful_cdp_close(0, Duration::from_millis(10)).await);
        assert!(!graceful_cdp_close(-1, Duration::from_millis(10)).await);
        // 拿一个刚释放的本地端口：上面没有 CDP，必须返回 false 而不是报错/挂住。
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let started = std::time::Instant::now();
        assert!(!graceful_cdp_close(i64::from(port), Duration::from_millis(50)).await);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "死端口应在超时内返回"
        );
    }
}
