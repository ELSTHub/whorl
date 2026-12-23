//! 测试 helper：spawn 一个 detach 的长命子进程（ping 约 6 次），打印子 pid 后立即退出。
//! 被 tests/proc.rs 的 `detached_child_does_not_hold_parent_stdout_pipe` 使用。

use std::time::Duration;

use whorl_proc::{ChildGuard, ChildSpec};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let spec = ChildSpec::new("ping", ["-n", "7", "127.0.0.1"]).detach(true);
    let g = ChildGuard::spawn(spec, Duration::from_millis(200))
        .await
        .expect("spawn detach helper child");
    println!("{}", g.pid().expect("pid"));
    // g 是 detached：drop 不会杀子进程，helper 退出后 ping 仍存活。
}
