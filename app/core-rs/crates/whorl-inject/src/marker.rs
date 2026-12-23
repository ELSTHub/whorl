//! 注入标记（Go `marker.go`）：随机标记名、`sourceURL` 身份标记的反解与校验。

use serde_json::Value;

use crate::config::{DEFAULT_MARKER_KEY, InjectConfig};

/// `MarkerKeyOf`：从已生成脚本里取回标记名（配置 JSON 的 `"markerKey":"` 后到下一个引号）。
#[must_use]
pub fn marker_key_of(script: &str) -> String {
    const KEY: &str = "\"markerKey\":\"";
    let Some(i) = script.find(KEY) else {
        return DEFAULT_MARKER_KEY.to_string();
    };
    let rest = &script[i + KEY.len()..];
    let Some(j) = rest.find('"') else {
        return DEFAULT_MARKER_KEY.to_string();
    };
    if j == 0 {
        return DEFAULT_MARKER_KEY.to_string();
    }
    let name = &rest[..j];
    if !valid_marker_key(name) {
        return DEFAULT_MARKER_KEY.to_string();
    }
    name.to_string()
}

/// `validMarkerKey`：只放行字母数字下划线、长度 1..=32。
#[must_use]
pub fn valid_marker_key(s: &str) -> bool {
    if s.is_empty() || s.len() > 32 {
        return false;
    }
    s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// `ConfigOf`：从脚本里反解配置 JSON（`var CFG = {...};`）。解析失败返回 `None`。
#[must_use]
pub fn config_of(script: &str) -> Option<InjectConfig> {
    const KEY: &str = "var CFG = ";
    let i = script.find(KEY)?;
    let rest = &script[i + KEY.len()..];
    let end = rest.find("};\n")?;
    serde_json::from_str::<InjectConfig>(&rest[..end + 1]).ok()
}

/// `SourceTagOf`：从脚本最后一行 `//# sourceURL=<tag>` 取回身份标记。
#[must_use]
pub fn source_tag_of(script: &str) -> String {
    const PREFIX: &str = "//# sourceURL=";
    let s = script.trim_end_matches('\n');
    let last = match s.rfind('\n') {
        Some(i) => &s[i + 1..],
        None => s,
    };
    let last = last.trim();
    let Some(rest) = last.strip_prefix(PREFIX) else {
        return String::new();
    };
    rest.trim().to_string()
}

/// `validSourceTag`：只放行 `nxsrc-[0-9a-f]{1,32}`。
#[must_use]
pub fn valid_source_tag(s: &str) -> bool {
    let Some(body) = s.strip_prefix("nxsrc-") else {
        return false;
    };
    if body.is_empty() || body.len() > 32 {
        return false;
    }
    body.bytes()
        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// `renderScript` 的兜底：非法 `sourceTag` 换成 `nxsrc-deadbeef`。
#[must_use]
pub fn normalize_source_tag(source_tag: &str) -> String {
    if valid_source_tag(source_tag) {
        source_tag.to_string()
    } else {
        "nxsrc-deadbeef".to_string()
    }
}

/// 供测试：把配置序列化成 `serde_json::Value`（按 Go 的键名），用于字段级比对。
#[must_use]
pub fn config_value(cfg: &InjectConfig) -> Value {
    cfg.to_json()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null)
}
