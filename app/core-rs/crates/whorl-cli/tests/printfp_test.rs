//! 翻译 Go `printfp_test.go`：printFingerprint / screenOf 走 ExpectedFor。

use whorl_cli::app::{go_float_g, screen_of};
use whorl_cli::commands::print_fingerprint;

fn make(os: &str, seed: i64) -> (whorl_model::Window, whorl_fpgen::Fingerprint) {
    let mut w = whorl_model::defaults::default_window_fingerprint(os);
    w.name = "printfp".into();
    let fp = whorl_fpgen::generate(os, seed);
    whorl_fpgen::apply(&mut w, &fp);
    (w, fp)
}

#[test]
fn print_fingerprint_uses_expected() {
    let (mut w, fp) = make("windows", 20261205);
    w.timezone = "Europe/Paris".into();
    w.language_view = "fr-FR".into();
    if fp.timezone == "Europe/Paris" {
        w.timezone = "Asia/Tokyo".into();
        w.language_view = "ja-JP".into();
    }
    let mut buf = Vec::new();
    print_fingerprint(&mut buf, &w, &fp).unwrap();
    let out = String::from_utf8(buf).unwrap();
    assert!(
        out.contains(&format!("{} / {}", w.timezone, w.language_view)),
        "打印里没有窗口声明值，实际输出：\n{out}"
    );
    assert!(
        out.contains("期望值来自窗口显式字段"),
        "没有标注期望值来源:\n{out}"
    );
    for line in out.lines() {
        if line.trim_start().starts_with("时区 / 语言") {
            assert!(
                !line.contains(&format!("{} / {}", fp.timezone, fp.locale)),
                "时区/语言行仍是 seed 派生值：{line}"
            );
        }
    }
}

#[test]
fn print_fingerprint_cpu_memory_from_window() {
    let (mut w, fp) = make("macos", 987654);
    w.device_cpu = 16;
    w.device_memory = 8;
    let mut buf = Vec::new();
    print_fingerprint(&mut buf, &w, &fp).unwrap();
    let out = String::from_utf8(buf).unwrap();
    assert!(out.contains("16 核"), "打印的核数不是窗口声明值 16:\n{out}");
}

#[test]
fn screen_of_uses_expected() {
    let mut w = whorl_model::defaults::default_window_fingerprint("windows");
    w.name = "screenof".into();
    let fp = whorl_fpgen::generate("linux", 4242);
    whorl_fpgen::apply(&mut w, &fp);
    w.os_type = "windows".into();
    let exp = whorl_fpgen::expected_for(&w);
    let want = format!(
        "{}x{}@{}",
        exp.screen_width,
        exp.screen_height,
        go_float_g(exp.device_pixel_ratio)
    );
    assert_eq!(screen_of(&w), want);
}
