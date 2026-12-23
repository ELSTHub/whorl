//! Go `encoding/json` 兼容的最小编码器。
//!
//! 只覆盖注入配置需要的形状：字符串（HTML 转义 `<` `>` `&` 与 U+2028/U+2029）、
//! 整数、bool、float（`strconv.FormatFloat(f, 'g', -1, 64)` 的最短表示）、
//! `Option`（`None` → `null`）与结构体（字段顺序 = 调用方给的顺序）。
//!
//! 为什么不用 serde_json：Go 默认把 `<>&` 写成 `\u003c\u003e\u0026`，把 `1.0` 写成 `1`；
//! serde_json 不转义且把 `1.0` 写成 `1.0` —— 脚本里的配置行必须逐字节一致。

use std::fmt::Write as _;

/// 字符串编码（Go `encoding/json` 默认 escapeHTML=true 口径）。
pub fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Go `encoding/json` 的 float 编码（`floatEncoder.encode`）：
/// 绝对值为 0 或落在 `[1e-6, 1e21)` 时用定点最短表示（`strconv.FormatFloat(f, 'f', -1, 64)`），
/// 否则用科学计数最短表示（`'e'`）并把负指数前导零去掉（`e-09` → `e-9`）。
#[must_use]
pub fn format_float_go(v: f64) -> String {
    if v.is_nan() || v.is_infinite() {
        // Go json.Marshal 对 NaN/Inf 返回错误；调用方应避免把这类值送进来。
        return "null".to_string();
    }
    let abs = v.abs();
    if abs == 0.0 || (1e-6..1e21).contains(&abs) {
        // Rust 的 Display 给最短往返的定点表示（不带指数）。
        return format!("{v}");
    }
    // Rust 的 `{:e}` 给规范科学计数 `d[.ddd]e±k`（不带 `+`、不补零）。
    let sci = format!("{v:e}");
    match sci.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => sci,
    }
}
/// `f64` 字段：Go 对 NaN/Inf 报错（`json: unsupported value`），这里返回 `false`。
pub fn write_float(out: &mut String, v: f64) -> bool {
    if v.is_nan() || v.is_infinite() {
        return false;
    }
    out.push_str(&format_float_go(v));
    true
}

/// 写入一个 JSON 字符串字段 `"key":"value"`。
pub fn field_str(out: &mut String, key: &str, val: &str) {
    write_string(out, key);
    out.push(':');
    write_string(out, val);
}

/// 写入整数字段。
pub fn field_int(out: &mut String, key: &str, val: i64) {
    write_string(out, key);
    out.push(':');
    let _ = write!(out, "{val}");
}

/// 写入 u32 字段。
pub fn field_u32(out: &mut String, key: &str, val: u32) {
    write_string(out, key);
    out.push(':');
    let _ = write!(out, "{val}");
}

/// 写入 bool 字段。
pub fn field_bool(out: &mut String, key: &str, val: bool) {
    write_string(out, key);
    out.push(':');
    out.push_str(if val { "true" } else { "false" });
}

/// 写入字符串数组（Go `nil` → `null`，空非 nil → `[]`）。
pub fn write_str_slice(out: &mut String, val: Option<&[String]>) {
    match val {
        None => out.push_str("null"),
        Some(items) => {
            out.push('[');
            for (i, s) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(out, s);
            }
            out.push(']');
        }
    }
}
