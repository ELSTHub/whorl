//! 小工具：HTTP JSON 响应、请求体读取/解析、Go 风格 raw 取值、查询串解码、RFC3339。

use axum::body::to_bytes;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{Local, SecondsFormat, TimeZone};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// 请求体读取上限（Go `io.LimitReader(r.Body, 4<<20)`）。
pub const BODY_LIMIT: usize = 4 << 20;

/// 写一个 JSON 响应：`Content-Type: application/json; charset=utf-8`，末尾带换行（同 Go json.Encoder）。
pub fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut text = serde_json::to_string(body).unwrap_or_else(|_| "null".to_string());
    text.push('\n');
    (
        status,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        text,
    )
        .into_response()
}

/// 200 + JSON。
pub fn ok(body: &Value) -> Response {
    json_response(StatusCode::OK, body)
}

/// 把 `Serialize` 结构转成 `Value`（失败给 `Null`，仅在响应投影里用）。
pub fn val<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// 毫秒时间戳 → Go `time.UnixMilli(ms).Format(time.RFC3339)` 形状（本地时区，零偏移输出 `Z`）。
pub fn rfc3339_from_millis(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.to_rfc3339_opts(SecondsFormat::Secs, true))
        .unwrap_or_default()
}

/// 当前时刻的 RFC3339（`/health` 的 `time`）。
pub fn now_rfc3339() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// 读取整个请求体（上限 4 MiB）。错误文案是传输层错误。
pub async fn read_body(req: axum::extract::Request) -> Result<Vec<u8>, String> {
    to_bytes(req.into_body(), BODY_LIMIT)
        .await
        .map(|b| b.to_vec())
        .map_err(|e| e.to_string())
}

/// 解析第一个 JSON 值（Go `json.Decoder.Decode`：只读第一个值；空 body 由调用方先处理）。
pub fn parse_first_value(body: &[u8]) -> Result<Value, String> {
    let mut de = serde_json::Deserializer::from_slice(body);
    Value::deserialize(&mut de).map_err(|e| e.to_string())
}

use serde::Deserialize as _;

/// `map[string]json.RawMessage` 入参（创建/更新窗口的补丁）：空 body → 空 map；
/// 非对象 → 错误；对象 → 原样保留每个键的值。
pub fn parse_raw_map(body: &[u8]) -> Result<Map<String, Value>, String> {
    if body.is_empty() {
        return Ok(Map::new());
    }
    match parse_first_value(body)? {
        Value::Object(m) => Ok(m),
        Value::Null => Ok(Map::new()),
        other => Err(format!(
            "json: cannot unmarshal {} into Go value of type map[string]json.RawMessage",
            json_kind(&other)
        )),
    }
}

/// Go 报错里的 JSON 值类别名。
pub fn json_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// 把请求体解成 wire DTO：键名先做 Go 风格大小写不敏感归一（[`whorl_model::canonicalize_keys`]），
/// 再拒绝未知字段（Go `dec.DisallowUnknownFields()`），最后 `from_value`。
///
/// 空 body 等价于 `{}`（Go：`Decode` 前 `len(body)==0` 直接返回 nil，结构体保持零值）。
pub fn decode_struct<T: DeserializeOwned + Default>(
    body: &[u8],
    keys: &'static [&'static str],
) -> Result<T, String> {
    let mut v = if body.is_empty() {
        json!({})
    } else {
        parse_first_value(body)?
    };
    if v.is_null() {
        // Go：`json.Decode` 把 null 解进结构体是 no-op，保持零值。
        v = json!({});
    }
    whorl_model::canonicalize_keys(&mut v, keys);
    if let Value::Object(map) = &v
        && let Some(bad) = map.keys().find(|k| !keys.contains(&k.as_str()))
    {
        return Err(format!("json: unknown field {bad:?}"));
    }
    serde_json::from_value::<T>(v).map_err(|e| e.to_string())
}

// ---- Go fsutil.go 的 raw* 取值助手：类型不对一律当没填 ----

/// `rawStr`：取字符串，缺失或类型不符给空串。
pub fn raw_str(m: &Map<String, Value>, key: &str) -> String {
    match m.get(key) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// `rawBool`：取布尔，缺失或类型不符给 `false`。
pub fn raw_bool(m: &Map<String, Value>, key: &str) -> bool {
    match m.get(key) {
        Some(Value::Bool(b)) => *b,
        _ => false,
    }
}

/// `rawInt64`：取 int64，缺失或类型不符（含 `1.0` 这种浮点写法）给 0。
pub fn raw_i64(m: &Map<String, Value>, key: &str) -> i64 {
    match m.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        _ => 0,
    }
}

/// `rawInt(m, key, def)`。
pub fn raw_int(m: &Map<String, Value>, key: &str, def: i64) -> i64 {
    match m.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(def),
        _ => def,
    }
}

/// `rawStrings`：取 `[]string`；任何元素不是字符串即整体当没填（`None`）。
/// `null` 元素按 Go 语义变成空串。
pub fn raw_strings(m: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    let Some(Value::Array(arr)) = m.get(key) else {
        return None;
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        match item {
            Value::String(s) => out.push(s.clone()),
            Value::Null => out.push(String::new()),
            _ => return None,
        }
    }
    Some(out)
}

// ---- 查询串 ----

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `application/x-www-form-urlencoded` 解码（`+` → 空格；非法 `%` 原样保留）。
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => match (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push((h << 4) | l);
                    i += 3;
                }
                _ => {
                    out.push(b'%');
                    i += 1;
                }
            },
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 解析查询串为有序 `(key, value)` 对（键值都已解码；无 `=` 的值给空串）。
pub fn query_pairs(query: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = match part.split_once('=') {
            Some((k, v)) => (k, v),
            None => (part, ""),
        };
        out.push((percent_decode(k), percent_decode(v)));
    }
    out
}

/// Go `r.URL.Query().Get(key)`：第一个匹配值，缺失给空串。
pub fn query_get(query: &str, key: &str) -> String {
    query_pairs(query)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
        .unwrap_or_default()
}

/// 取路径里第 `idx` 段（按 `/` 切，去掉首尾 `/`；百分号编码解码，同 Go `r.PathValue`）。
/// 越界给空串；`{id}`/`{mid}` 在 Go 里是单段通配，axum 用 `{*rest}` 兜底，所以这里手动切。
pub fn path_segment(path: &str, idx: usize) -> String {
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .split('/')
        .nth(idx)
        .map(percent_decode)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_segments() {
        assert_eq!(path_segment("/workspaces/ws_1/members/mem_2", 1), "ws_1");
        assert_eq!(path_segment("/workspaces/ws_1/members/mem_2", 3), "mem_2");
        assert_eq!(path_segment("/windows/a%20b", 1), "a b");
        assert_eq!(path_segment("/windows", 1), "");
    }

    #[test]
    fn query_decodes_plus_and_percent() {
        assert_eq!(
            query_get("a=1&workspace=ws_ab%20c&x", "workspace"),
            "ws_ab c"
        );
        assert_eq!(
            query_get("workspace=a+b&workspace=second", "workspace"),
            "a b"
        );
        assert_eq!(query_get("q=100%25", "q"), "100%");
        assert_eq!(query_get("", "q"), "");
    }

    #[test]
    fn raw_accessors_ignore_wrong_types() {
        let m = match json!({"s":"x","i":3,"f":1.5,"b":true,"arr":["a",null],"mix":["a",1],"n":null})
        {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        assert_eq!(raw_str(&m, "s"), "x");
        assert_eq!(raw_str(&m, "i"), "");
        assert_eq!(raw_int(&m, "i", 9), 3);
        assert_eq!(raw_int(&m, "f", 9), 9);
        assert_eq!(raw_i64(&m, "f"), 0);
        assert!(raw_bool(&m, "b"));
        assert_eq!(
            raw_strings(&m, "arr"),
            Some(vec!["a".to_string(), String::new()])
        );
        assert_eq!(raw_strings(&m, "mix"), None);
        assert_eq!(raw_strings(&m, "n"), None);
    }
}
