//! 阻塞文件/归档/删除操作卸载回归测试（独立进程，避免与 routes_misc 中全局 kernel_jobs 状态互相干扰）。

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::{call, new_test_server};
use serde_json::json;

#[tokio::test(flavor = "current_thread")]
async fn kernel_remove_offloads_off_current_thread_worker() {
    let s = Arc::new(new_test_server());
    let kernel_dir = whorl_kernel::kernel_root_dir(s.app.home()).join("managed-chromium");
    for sub in 0..8 {
        let dir = kernel_dir.join(format!("chunk_{sub}"));
        std::fs::create_dir_all(&dir).expect("mkdir");
        for i in 0..16 {
            std::fs::write(dir.join(format!("blob_{i}.bin")), vec![0xABu8; 4096]).expect("write");
        }
    }

    let heavy_done = Arc::new(AtomicBool::new(false));
    let heavy_done_flag = Arc::clone(&heavy_done);
    let s_heavy = Arc::clone(&s);
    let heavy = tokio::spawn(async move {
        let r = call(&s_heavy, "DELETE", "/kernel", None).await;
        heavy_done_flag.store(true, Ordering::SeqCst);
        r
    });

    let s_probe = Arc::clone(&s);
    let probe_done = Arc::clone(&heavy_done);
    let probe = tokio::spawn(async move {
        let ran_while_in_flight = !probe_done.load(Ordering::SeqCst);
        let r = call(&s_probe, "GET", "/apiKey", None).await;
        assert_eq!(r.code(), 200, "{}", r.raw);
        ran_while_in_flight
    });

    let (heavy_res, probe_res) = tokio::join!(heavy, probe);
    let r = heavy_res.expect("heavy task");
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], json!(true));
    assert_eq!(r.json["removed"], json!(["managed-chromium"]));
    assert!(
        probe_res.expect("probe task"),
        "DELETE /kernel 在单线程 Tokio 运行时上应让出 worker 线程，不能同步阻塞"
    );
}
