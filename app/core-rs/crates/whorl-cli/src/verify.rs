//! `verify` 的 CLI 判据与输出形状（不依赖真实内核），直接复用 whorl-launcher 的
//! `Row` / `Summary` / `Actual` 类型，避免两套判定分叉。

use std::fmt::Write as _;
use std::io::Write;

use serde_json::{Map, Value, json};
use whorl_fpgen::Fingerprint;
use whorl_launcher::{Actual, Row, Summary};
use whorl_model::Window;

// 保留启动参数作为期望值，只把独立 Chrome 的实测核数交给相同判定器。
pub(crate) fn cpu_control(w: &Window, fp: &Fingerprint, actual: &Actual, cpu: i64) -> Row {
    let mut control = actual.clone();
    control
        .values
        .insert("hardwareConcurrency".into(), json!(cpu));
    let check = whorl_launcher::compare(w, fp, &control)
        .into_iter()
        .find(|r| r.field == "hardwareConcurrency" && r.hard && !r.info);
    let expected = check.as_ref().and_then(|r| r.expected.parse::<i64>().ok());
    Row {
        field: "unconfiguredChromeCpu".into(),
        expected: expected.map_or_else(|| "缺少明确的 CPU 期望值".into(), |n| format!("≠ {n}")),
        actual: cpu.to_string(),
        pass: cpu > 0
            && expected.is_some_and(|n| n > 0 && n != cpu)
            && check.is_some_and(|r| !r.pass),
        hard: true,
        info: false,
        note: "未配置 Chrome 的核数必须与窗口配置不同且被判定器拒绝".into(),
    }
}

#[test]
fn cpu_control_requires_a_real_difference() {
    let w = Window::default();
    let fp = whorl_fpgen::from_window(&w);
    let actual = Actual {
        launched_args: vec!["--fingerprint-hardware-concurrency=4".into()],
        ..Actual::default()
    };
    assert!(cpu_control(&w, &fp, &actual, 8).pass);
    assert!(!cpu_control(&w, &fp, &actual, 4).pass);
    assert!(!cpu_control(&w, &fp, &actual, 0).pass);
}

/// Go `verifyExitError`：唯一退出码判据，只看硬指标失败数。
pub fn verify_exit_error(hard_fail: usize) -> Result<(), String> {
    if hard_fail > 0 {
        Err(format!("{hard_fail} 项硬指标不一致"))
    } else {
        Ok(())
    }
}

/// 返回 Go `verifySoftHint` 将输出的一行提示；不该提示时返回 None。
#[must_use]
pub fn verify_soft_hint_text(hard_fail: usize, sum: &Summary) -> Option<String> {
    if hard_fail > 0 {
        return None;
    }
    let soft = sum.fail.checked_sub(hard_fail)?;
    if soft == 0 {
        return None;
    }
    Some(format!(
        "提示: 有 {soft} 项软判据未通过（不影响退出码；硬指标 {}/{} 全过，明细见 summary.fail）\n",
        sum.hard_pass, sum.hard_total
    ))
}

/// Go `verifySoftHint`：只在硬绿 + 软红时向 out 写一行。
///
/// # Errors
/// out 写入失败时原样返回。
pub fn verify_soft_hint(
    out: &mut dyn Write,
    hard_fail: usize,
    sum: &Summary,
) -> std::io::Result<()> {
    if let Some(line) = verify_soft_hint_text(hard_fail, sum) {
        out.write_all(line.as_bytes())?;
    }
    Ok(())
}

fn actual_json(actual: &Actual) -> Value {
    let mut m = Map::new();
    m.insert(
        "errors".to_string(),
        serde_json::to_value(&actual.errors).unwrap_or(Value::Null),
    );
    m.insert(
        "values".to_string(),
        serde_json::to_value(&actual.values).unwrap_or(Value::Null),
    );
    Value::Object(m)
}

/// Go `verifyJSONPayload`。顶层键按 Go map 的字典序排列；
/// fail/hardFail 同值（硬指标失败数），summary.fail 含软项。
#[must_use]
#[allow(clippy::too_many_arguments)] // 对应 Go verifyJSONPayload 的签名，保持映射直观
pub fn verify_json_payload(
    window_id: &str,
    pid: i64,
    port: i64,
    open_ms: i64,
    rows: &[Row],
    fail_n: usize,
    total: usize,
    sum: &Summary,
    warns: &[String],
    actual: &Actual,
) -> Value {
    let mut m = Map::new();
    m.insert("actual".to_string(), actual_json(actual));
    m.insert("fail".to_string(), json!(fail_n));
    m.insert("hardFail".to_string(), json!(fail_n));
    m.insert("openMs".to_string(), json!(open_ms));
    m.insert("pid".to_string(), json!(pid));
    m.insert("port".to_string(), json!(port));
    m.insert(
        "rows".to_string(),
        serde_json::to_value(rows).unwrap_or_else(|_| Value::Array(Vec::new())),
    );
    m.insert("summary".to_string(), Value::Object(sum.map()));
    m.insert("total".to_string(), json!(total));
    m.insert(
        "warnings".to_string(),
        serde_json::to_value(warns).unwrap_or_else(|_| Value::Array(Vec::new())),
    );
    m.insert("windowId".to_string(), json!(window_id));
    Value::Object(m)
}

/// Go `verifyScreenWarnings`：直接转交 fpgen，不另立判据；空也返回非 nil 语义的 Vec。
#[must_use]
pub fn verify_screen_warnings(w: &Window, fp: &Fingerprint) -> Vec<String> {
    whorl_fpgen::screen_warnings(w, fp)
}

/// Go `printScreenWarnings`：空列表不输出任何字节。
///
/// # Errors
/// out 写入失败时原样返回。
pub fn print_screen_warnings(out: &mut dyn Write, warns: &[String]) -> std::io::Result<()> {
    if warns.is_empty() {
        return Ok(());
    }
    let mut text = format!(
        "\n屏幕声明提醒（{} 条，不阻断；不改退出码）：\n",
        warns.len()
    );
    for warn in warns {
        let _ = writeln!(text, "  ! {warn}");
    }
    out.write_all(text.as_bytes())
}

/// Go `cmdVerify` 的人类可读表格（stdout）。
///
/// # Errors
/// out 写入失败时原样返回。
pub fn print_verify_rows(out: &mut dyn Write, rows: &[Row]) -> std::io::Result<()> {
    let mut text = format!("{:<26} {:<42} {:<42} {}\n", "字段", "期望", "实际", "结果");
    let _ = writeln!(text, "{}", "-".repeat(130));
    for r in rows {
        let mark = if r.pass {
            "PASS"
        } else if r.hard {
            "FAIL"
        } else {
            "fail"
        };
        let _ = writeln!(
            text,
            "{:<26} {:<42} {:<42} {}",
            r.field,
            crate::app::trunc_display(&r.expected, 40),
            crate::app::trunc_display(&r.actual, 40),
            mark
        );
        if !r.pass && r.hard && !r.note.is_empty() {
            let _ = writeln!(text, "{:<26} ↳ {}", "", r.note);
        }
    }
    out.write_all(text.as_bytes())
}
