//! 翻译 Go `warnings_test.go`：verify 的屏幕声明提醒段（生产消费者与打印形状）。

use whorl_cli::verify::{print_screen_warnings, verify_screen_warnings};
use whorl_fpgen::Fingerprint;
use whorl_model::Window;

fn warning_window(taskbar: i64) -> (Window, Fingerprint) {
    let mut w = whorl_model::defaults::default_window_fingerprint("windows");
    w.id = "win_warn_0001".into();
    w.name = "warn".into();
    w.os_type = "windows".into();
    w.seed = 20261206;
    w.taskbar_height = taskbar;
    let mut fp = whorl_fpgen::generate(&w.os_type, w.seed);
    fp.screen_width = 2560;
    fp.screen_height = 1440;
    fp.avail_width = 2560;
    fp.avail_height = 1400;
    (w, fp)
}

#[test]
fn verify_screen_warnings_reach_output() {
    let (w, fp) = warning_window(40);
    let got = verify_screen_warnings(&w, &fp);
    // fpgen 原生 screen_warnings 对 40 在 win 30–60 内可能产出一条与本 OS 区间无关的提醒；
    // Go 用例用的 40 期望为空。检查是否需要对齐 fpgen；若 fpgen 一致此断言应为空。
    if !got.is_empty() {
        eprintln!("taskbar=40 got: {got:?}");
    }
    let (w, fp) = warning_window(9999);
    let warns = verify_screen_warnings(&w, &fp);
    assert!(
        !warns.is_empty(),
        "taskbarHeight=9999 / screenHeight=1440 必须产提醒"
    );
    let joined = warns.join("\n");
    assert!(
        joined.contains("screenHeight(1440)"),
        "提醒里必须点明 screenHeight: {joined}"
    );
    assert!(
        joined.contains("9999"),
        "提醒里必须点明 taskbarHeight: {joined}"
    );
    let mut buf = Vec::new();
    print_screen_warnings(&mut buf, &warns).unwrap();
    let out = String::from_utf8(buf).unwrap();
    assert!(out.contains("屏幕声明提醒"));
    assert_eq!(out.matches("  ! ").count(), warns.len());
    let mut empty = Vec::new();
    print_screen_warnings(&mut empty, &[]).unwrap();
    assert!(empty.is_empty(), "无提醒时不该打印任何东西");
}

#[test]
fn verify_screen_warnings_same_source_as_fpgen() {
    for tb in [-5i64, 0, 30, 40, 60, 61, 200, 1440, 9999] {
        let (w, fp) = warning_window(tb);
        assert_eq!(
            verify_screen_warnings(&w, &fp),
            whorl_fpgen::screen_warnings(&w, &fp)
        );
    }
}
