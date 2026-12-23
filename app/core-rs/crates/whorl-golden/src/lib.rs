//! golden 夹具比对（dev 专用）。
//!
//! 协议：Go 侧每个包提供一个 `TestExportGolden`（只在 `WHORL_GOLDEN_OUT` 设置时写文件），
//! 把 Go 的真实输出写到 Rust crate 的 `testdata/` 下；Rust 测试用本 crate 比对。
//!
//! ```text
//! WHORL_GOLDEN_OUT=F:/.../app/core-rs/crates/whorl-fpgen/testdata go test ./internal/fpgen -run TestExportGolden
//! ```
//!
//! - `WHORL_GOLDEN_UPDATE=1` 时 Rust 测试**写入**夹具而不是比对（只用于本地首次生成，
//!   提交前必须用 Go 重新导出一遍，否则夹具就是"自己和自己比"）。
//! - 文本按字节比（注入脚本要求字节一致）；JSON 按解析后的值比（键序无关，等价于
//!   Go `reflect.DeepEqual` 于 `map[string]any`）。
//! - 夹具缺失 = 测试失败并指明导出命令，不跳过：跳过会让契约在无人察觉时漂移。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

fn update_mode() -> bool {
    static FLAG: AtomicBool = AtomicBool::new(false);
    static INIT: AtomicBool = AtomicBool::new(false);
    if !INIT.swap(true, Ordering::SeqCst) {
        FLAG.store(
            std::env::var_os("WHORL_GOLDEN_UPDATE").is_some(),
            Ordering::SeqCst,
        );
    }
    FLAG.load(Ordering::SeqCst)
}

/// 调用方 crate 的 `testdata/` 目录（基于该 crate 的 `CARGO_MANIFEST_DIR`）。
#[must_use]
pub fn testdata_dir(manifest_dir: &str) -> PathBuf {
    Path::new(manifest_dir).join("testdata")
}

fn write_or_compare(dir: &Path, name: &str, bytes: &[u8], render: &dyn Fn() -> String) {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create testdata dir");
    }
    if update_mode() {
        fs::write(&path, bytes).unwrap_or_else(|e| panic!("写入 golden {path:?} 失败: {e}"));
        return;
    }
    let expected = fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "缺少 golden 夹具 {path:?}（{e}）。先用 Go 导出：\n  \
             $env:WHORL_GOLDEN_OUT='{}'; go test ./internal/<pkg> -run TestExportGolden\n\
             或临时 WHORL_GOLDEN_UPDATE=1 生成后再用 Go 导出覆盖。",
            dir.display()
        )
    });
    if expected != bytes {
        panic!(
            "golden 不一致: {path:?}\n--- 期望 (Go) ---\n{}\n--- 实际 (Rust) ---\n{}",
            String::from_utf8_lossy(&expected),
            render()
        );
    }
}

/// 按字节比对文本夹具（注入脚本、argv 列表等要求字节一致的产物）。
pub fn assert_text(dir: &Path, name: &str, actual: &str) {
    write_or_compare(dir, name, actual.as_bytes(), &|| actual.to_string());
}

/// 按解析后的 JSON 值比对（键序无关；Go 的 `<>&` 转义、`1.0` vs `1` 差异不影响判定）。
pub fn assert_json(dir: &Path, name: &str, actual: &serde_json::Value) {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create testdata dir");
    }
    if update_mode() {
        let text = serde_json::to_string_pretty(actual).expect("serialize actual");
        fs::write(&path, text.as_bytes())
            .unwrap_or_else(|e| panic!("写入 golden {path:?} 失败: {e}"));
        return;
    }
    let expected_raw = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "缺少 golden 夹具 {path:?}（{e}）。先用 Go 导出：\n  \
             $env:WHORL_GOLDEN_OUT='{}'; go test ./internal/<pkg> -run TestExportGolden",
            dir.display()
        )
    });
    let expected: serde_json::Value = serde_json::from_str(&expected_raw)
        .unwrap_or_else(|e| panic!("golden {path:?} 不是合法 JSON: {e}"));
    if &expected != actual {
        let actual_text = serde_json::to_string_pretty(actual).expect("serialize actual");
        panic!(
            "golden 不一致: {path:?}\n--- 期望 (Go) ---\n{}\n--- 实际 (Rust) ---\n{}",
            serde_json::to_string_pretty(&expected).unwrap_or_else(|_| expected_raw.clone()),
            actual_text
        );
    }
}

/// 读取 Go 导出的 JSON 夹具。
pub fn load_json(dir: &Path, name: &str) -> serde_json::Value {
    let path = dir.join(name);
    let raw = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("读取 golden {path:?} 失败: {e}；先用 Go 导出（见 crate 文档）")
    });
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("golden {path:?} 不是合法 JSON: {e}"))
}

/// 读取 Go 导出的文本夹具。
pub fn load_text(dir: &Path, name: &str) -> String {
    let path = dir.join(name);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读取 golden {path:?} 失败: {e}；先用 Go 导出（见 crate 文档）"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_and_load_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");
        // 先手工写一份"Go 导出"的夹具，再走比对路径（不设 WHORL_GOLDEN_UPDATE）。
        fs::write(dir.path().join("a.txt"), "hello\n").expect("write fixture");
        assert_text(dir.path(), "a.txt", "hello\n");
        fs::write(dir.path().join("v.json"), r#"{"b":1,"a":[2,3]}"#).expect("write fixture");
        let actual = serde_json::json!({"a": [2, 3], "b": 1});
        assert_json(dir.path(), "v.json", &actual); // 键序不同也相等
        assert_eq!(load_text(dir.path(), "a.txt"), "hello\n");
        assert_eq!(load_json(dir.path(), "v.json")["b"], 1);
    }

    #[test]
    #[should_panic(expected = "缺少 golden 夹具")]
    fn missing_fixture_fails_loudly() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_text(dir.path(), "nope.txt", "x");
    }

    #[test]
    #[should_panic(expected = "golden 不一致")]
    fn mismatch_reports_both_sides() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("a.txt"), "go\n").expect("write fixture");
        assert_text(dir.path(), "a.txt", "rust\n");
    }
}
