//! 假 chrome 进程 —— **只给 `whorl-launcher` 的单元测试用**，不进任何生产路径。
//!
//! 存在的唯一理由：`pid_is_chrome_for` 的判据是「进程镜像名（cmdline argv[0] 的 basename）
//! 含 `chrom` 且 cmdline 带 `--user-data-dir=<profile>`」。Go 用「复制测试二进制成 chrome.exe，
//! 再用 `-test.run` 挑一条 sleep 用例」造这个进程；Rust 的 libtest 会把 `--user-data-dir=...`
//! 当未知 flag 直接退出，所以单独给一个可执行文件：可执行名本身就含 `chrom`
//! （`fake-chrome.exe`），参数原样进 cmdline。
//!
//! 默认只按秒存活。指定 --fake-cdp-delay-ms 时，在调试端口延迟返回 HTTP 500，模拟关闭超时路径。
//!
//! 用法（由 `open.rs` 的 `FakeChrome::start` 拉起）：
//!
//! ```text
//! fake-chrome --user-data-dir=<profile> [--remote-debugging-port=<n>] [--fake-chrome-seconds=120]
//! ```
//!
//! 行为：
//! - 缺 `--user-data-dir=` → stderr 说明原因并以 2 退出（让测试立刻失败，而不是"看起来过了"）；
//! - 否则按 `--fake-chrome-seconds`（默认 120，夹在 1..=3600）存活后自杀 —— 这是测试进程被强杀、
//!   `ChildGuard` 的 Job 句柄没来得及关闭时的兜底，正常路径由测试收尾杀整棵树。

use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

/// 默认存活时长：够任何一条接管用例跑完（最慢的并发用例约 9s），又不会让孤儿挂一整天。
const DEFAULT_SECONDS: u64 = 120;
/// 上限：防止一个手滑的参数把假内核变成永久进程。
const MAX_SECONDS: u64 = 3600;

fn main() {
    let mut seconds = DEFAULT_SECONDS;
    let mut has_profile = false;
    let mut cdp_port: u16 = 0;
    let mut cdp_delay_ms: u64 = 0;
    for arg in std::env::args().skip(1) {
        if arg.starts_with("--user-data-dir=") {
            has_profile = true;
        } else if let Some(v) = arg.strip_prefix("--fake-chrome-seconds=")
            && let Ok(n) = v.parse::<u64>()
        {
            seconds = n.clamp(1, MAX_SECONDS);
        } else if let Some(v) = arg.strip_prefix("--remote-debugging-port=")
            && let Ok(p) = v.parse::<u16>()
        {
            cdp_port = p;
        } else if let Some(v) = arg.strip_prefix("--fake-cdp-delay-ms=")
            && let Ok(ms) = v.parse::<u64>()
        {
            cdp_delay_ms = ms.min(10_000);
        }
    }
    if !has_profile {
        eprintln!("fake-chrome: 必须带 --user-data-dir=<profile>（pid_is_chrome_for 的判据）");
        std::process::exit(2);
    }
    if cdp_port > 0 && cdp_delay_ms > 0 {
        let listener = TcpListener::bind(("127.0.0.1", cdp_port)).unwrap_or_else(|e| {
            eprintln!("fake-chrome: bind 127.0.0.1:{cdp_port} failed: {e}");
            std::process::exit(3);
        });
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut stream = stream;
                    std::thread::sleep(Duration::from_millis(cdp_delay_ms));
                    let _ = stream.write_all(
                        b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                });
            }
        });
    }
    std::thread::sleep(Duration::from_secs(seconds));
}
