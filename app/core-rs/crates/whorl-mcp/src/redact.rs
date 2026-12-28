//! 凭据隔离脱敏器与安全视图（`pub(crate)`）。
//!
//! 强安全边界：所有 MCP 工具返回值与错误文案在离开 `McpService` 前均须经过脱敏，
//! 严禁泄漏代理密码、账号密码、`Settings.api_key`、`X-Whorl-Session`、Bearer token、
//! URL 凭据 `scheme://user:pass@host` 与 `main-store.key*` 路径。

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use whorl_model::{Proxy, Window};
use whorl_pool::ProxyHealth;
use whorl_store::Store;

const REDACTED: &str = "[REDACTED]";
const REDACTED_KEY_PATH: &str = "[REDACTED_KEY_PATH]";

/// 对外暴露的窗口安全视图（不含敏感凭据，URL 已脱敏）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SafeWindowView {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) group_id: String,
    pub(crate) proxy_id: String,
    pub(crate) status: String,
    pub(crate) os_type: String,
    pub(crate) startup_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) headless: Option<bool>,
    pub(crate) running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lease_id: Option<String>,
}

impl SafeWindowView {
    pub(crate) fn from_window(
        w: &Window,
        running: bool,
        lease_id: Option<String>,
        secrets: &[String],
    ) -> Self {
        Self {
            id: w.id.clone(),
            name: redact_text_with_secrets(&w.name, secrets),
            group_id: w.group_id.clone(),
            proxy_id: w.proxy_id.clone(),
            status: if running {
                "running".to_string()
            } else {
                w.status.clone()
            },
            os_type: w.os_type.clone(),
            startup_url: redact_text_with_secrets(&w.startup_url, secrets),
            headless: w.headless,
            running,
            lease_id,
        }
    }
}

/// 对外暴露的代理安全视图：彻底剥离 `password`，仅暴露 `has_password` 与健康指标。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SafeProxyView {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) scheme: String,
    pub(crate) host: String,
    pub(crate) port: i64,
    pub(crate) has_auth: bool,
    pub(crate) has_password: bool,
    pub(crate) country: String,
    pub(crate) exit_ip: String,
    pub(crate) latency_ms: i64,
    pub(crate) last_check_ok: bool,
    pub(crate) ok: bool,
    pub(crate) consecutive_failures: u32,
    pub(crate) cooldown_until_ms: i64,
    pub(crate) in_use: usize,
    pub(crate) last_checked_at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) last_error: String,
}

impl SafeProxyView {
    pub(crate) fn from_proxy(p: &Proxy, health: Option<&ProxyHealth>, secrets: &[String]) -> Self {
        let scheme = if p.protocol.is_empty() {
            "http".to_string()
        } else {
            p.protocol.clone()
        };
        let (
            ok,
            country,
            exit_ip,
            latency_ms,
            consecutive_failures,
            cooldown_until_ms,
            in_use,
            last_checked_at,
            last_error,
        ) = if let Some(h) = health {
            let country = if h.country.is_empty() {
                p.country.clone()
            } else {
                h.country.clone()
            };
            let exit_ip = if h.exit_ip.is_empty() {
                p.exit_ip.clone()
            } else {
                h.exit_ip.clone()
            };
            let err = if h.last_error.is_empty() {
                p.last_error.clone()
            } else {
                h.last_error.clone()
            };
            (
                h.ok,
                country,
                exit_ip,
                h.latency_ms,
                h.consecutive_failures,
                h.cooldown_until_ms,
                h.in_use,
                h.last_checked_at,
                err,
            )
        } else {
            (
                p.last_check_ok,
                p.country.clone(),
                p.exit_ip.clone(),
                p.latency_ms,
                0,
                0,
                0,
                p.last_check_at,
                p.last_error.clone(),
            )
        };
        Self {
            id: p.id.clone(),
            name: redact_text_with_secrets(&p.name, secrets),
            scheme,
            host: p.host.clone(),
            port: p.port,
            has_auth: p.has_auth() || !p.password.is_empty(),
            has_password: !p.password.is_empty(),
            country,
            exit_ip,
            latency_ms,
            last_check_ok: p.last_check_ok,
            ok,
            consecutive_failures,
            cooldown_until_ms,
            in_use,
            last_checked_at,
            last_error: redact_text_with_secrets(&last_error, secrets),
        }
    }
}

/// 采集 `Store` 中全部已知明文凭据（按长度降序去重，用于防御性零泄漏替换）。
pub(crate) fn collect_store_secrets(store: &Store, extra_token: Option<&str>) -> Vec<String> {
    let mut set = HashSet::new();
    let mut push = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.len() >= 3 {
            set.insert(trimmed.to_string());
        }
    };
    store.with_data(|d| {
        push(&d.settings.api_key);
        push(&d.mail.password);
        push(&d.network.relay.password);
        for p in &d.proxies {
            push(&p.password);
        }
        for a in &d.accounts {
            push(&a.password);
        }
    });
    if let Some(tok) = extra_token {
        push(tok);
    }
    let mut out: Vec<String> = set.into_iter().collect();
    out.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    out
}

/// 使用默认静态规则脱敏文本。
pub(crate) fn redact_text(raw: &str) -> String {
    let s = redact_url_credentials(raw);
    let s = redact_authorization_headers(&s);
    let s = redact_named_headers(&s, "x-whorl-session");
    let s = redact_credential_params(&s);
    let s = redact_whorl_api_keys(&s);
    redact_key_paths(&s)
}

/// 使用静态规则 + 动态明文凭据表脱敏文本。
pub(crate) fn redact_text_with_secrets(raw: &str, secrets: &[String]) -> String {
    let mut s = redact_text(raw);
    for secret in secrets {
        if secret.len() >= 3 && s.contains(secret.as_str()) {
            s = s.replace(secret.as_str(), REDACTED);
        }
    }
    s
}

/// 使用静态规则递归脱敏 JSON 值。
#[cfg(test)]
pub(crate) fn redact_json(value: &mut Value) {
    redact_json_with_secrets(value, &[]);
}

/// 使用静态规则 + 敏感键名校验 + 动态明文凭据表递归脱敏 JSON 值。
pub(crate) fn redact_json_with_secrets(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(s) => *s = redact_text_with_secrets(s, secrets),
        Value::Array(arr) => {
            for item in arr {
                redact_json_with_secrets(item, secrets);
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if is_sensitive_key(k) {
                    if !matches!(v, Value::Null | Value::Bool(_)) {
                        *v = Value::String(REDACTED.to_string());
                    }
                } else {
                    redact_json_with_secrets(v, secrets);
                }
            }
        }
        _ => {}
    }
}

/// 精确键名敏感判定：覆盖 `password` / `apiKey` / `api_key` / `secret` / `token` 等，
/// 同时避免误杀 `hasPassword`、`maxTokens`、`tokenCount`、`networkId`、`tabId` 等元数据键。
fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let compact: String = lower.chars().filter(|c| *c != '_' && *c != '-').collect();
    if compact.starts_with("has")
        || compact.starts_with("max")
        || compact.starts_with("min")
        || compact.starts_with("is")
        || compact.starts_with("total")
        || compact.ends_with("switch")
        || compact.ends_with("count")
        || compact.ends_with("createdat")
        || compact.ends_with("lastusedat")
        || compact.ends_with("updatedat")
        || compact.ends_with("length")
        || compact.ends_with("len")
    {
        return false;
    }
    matches!(
        compact.as_str(),
        "password"
            | "passwd"
            | "pwd"
            | "apikey"
            | "secret"
            | "token"
            | "authorization"
            | "xwhorlsession"
            | "privatekey"
    ) || compact.ends_with("password")
        || compact.ends_with("passwd")
        || compact.ends_with("apikey")
        || compact.ends_with("secret")
        || compact.ends_with("token")
        || compact.ends_with("privatekey")
}

/// `scheme://user:pass@host` → `scheme://<redacted>@host`。
fn redact_url_credentials(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while let Some(rel) = input[i..].find("://") {
        let sep = i + rel;
        let scheme_start = scan_scheme_start(bytes, sep);
        let auth_start = sep + 3;
        if scheme_start < sep && auth_start < bytes.len() {
            let auth_end = scan_authority_end(bytes, auth_start);
            let authority = &input[auth_start..auth_end];
            if let Some(at_pos) = authority.rfind('@') {
                let userinfo = &authority[..at_pos];
                if userinfo.contains(':') {
                    out.push_str(&input[i..auth_start]);
                    out.push_str("<redacted>@");
                    out.push_str(&authority[at_pos + 1..]);
                    i = auth_end;
                    continue;
                }
            }
        }
        out.push_str(&input[i..auth_start]);
        i = auth_start;
    }
    out.push_str(&input[i..]);
    out
}

fn scan_scheme_start(bytes: &[u8], sep: usize) -> usize {
    let mut s = sep;
    while s > 0 {
        let b = bytes[s - 1];
        if b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.') {
            s -= 1;
        } else {
            break;
        }
    }
    if s < sep && bytes[s].is_ascii_alphabetic() {
        s
    } else {
        sep
    }
}

fn scan_authority_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_whitespace()
            || matches!(
                b,
                b'/' | b'?' | b'#' | b'"' | b'\'' | b')' | b']' | b'}' | b'>' | b',' | b';'
            )
        {
            break;
        }
        end += 1;
    }
    end
}

/// 同时覆盖 Authorization 和 Proxy-Authorization 中的 Bearer 及 Basic 凭据。
fn redact_authorization_headers(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find("authorization") {
        let pos = i + rel;
        let after_name = pos + "authorization".len();
        let rest = &input[after_name..];
        let trimmed_ws = rest.trim_start_matches([' ', '\t']);
        if let Some(after_colon) = trimmed_ws.strip_prefix(':') {
            let after_colon_ws = after_colon.trim_start_matches([' ', '\t']);
            if let Some((scheme, _)) = after_colon_ws.split_once([' ', '\t'])
                && (scheme.eq_ignore_ascii_case("bearer") || scheme.eq_ignore_ascii_case("basic"))
            {
                let prefix_len = after_name + (rest.len() - after_colon_ws.len()) + scheme.len();
                let mut val_start = prefix_len;
                while val_start < input.len() && matches!(input.as_bytes()[val_start], b' ' | b'\t')
                {
                    val_start += 1;
                }
                let val_end = scan_token_end(input.as_bytes(), val_start);
                if val_end > val_start {
                    out.push_str(&input[i..val_start]);
                    out.push_str(REDACTED);
                    i = val_end;
                    continue;
                }
            }
        }
        out.push_str(&input[i..after_name]);
        i = after_name;
    }
    out.push_str(&input[i..]);
    out
}

/// 脱敏指定 HTTP 头的值（如 `X-Whorl-Session: <value>`）。
fn redact_named_headers(input: &str, header_lower: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find(header_lower) {
        let pos = i + rel;
        let after_name = pos + header_lower.len();
        let rest = &input[after_name..];
        let trimmed_ws = rest.trim_start_matches([' ', '\t']);
        if let Some(after_colon) = trimmed_ws.strip_prefix(':') {
            let ws_after = after_colon.len() - after_colon.trim_start_matches([' ', '\t']).len();
            let val_start = after_name + (rest.len() - after_colon.len()) + ws_after;
            let val_end = scan_token_end(input.as_bytes(), val_start);
            if val_end > val_start {
                out.push_str(&input[i..val_start]);
                out.push_str(REDACTED);
                i = val_end;
                continue;
            }
        }
        out.push_str(&input[i..after_name]);
        i = after_name;
    }
    out.push_str(&input[i..]);
    out
}

/// URL 参数沿用 JSON 敏感键规则，保留相邻的非敏感参数。
fn redact_credential_params(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while let Some(rel) = input[i..].find('=') {
        let pos = i + rel;
        let mut start = pos;
        while start > i
            && (bytes[start - 1].is_ascii_alphanumeric() || matches!(bytes[start - 1], b'_' | b'-'))
        {
            start -= 1;
        }
        let val_start = pos + 1;
        if start < pos && is_sensitive_key(&input[start..pos]) {
            let val_end = scan_param_end(bytes, val_start);
            if val_end > val_start {
                out.push_str(&input[i..val_start]);
                out.push_str(REDACTED);
                i = val_end;
                continue;
            }
        }
        out.push_str(&input[i..val_start]);
        i = val_start;
    }
    out.push_str(&input[i..]);
    out
}

/// `whorl_[0-9a-fA-F]{24,}` → `[REDACTED]`。
fn redact_whorl_api_keys(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find("whorl_") {
        let pos = i + rel;
        let hex_start = pos + "whorl_".len();
        let mut hex_end = hex_start;
        while hex_end < bytes.len() && bytes[hex_end].is_ascii_hexdigit() {
            hex_end += 1;
        }
        if hex_end - hex_start >= 24 {
            out.push_str(&input[i..pos]);
            out.push_str(REDACTED);
            i = hex_end;
        } else {
            out.push_str(&input[i..hex_start]);
            i = hex_start;
        }
    }
    out.push_str(&input[i..]);
    out
}

/// 脱敏 `main-store.key` / `main-store.key.dpapi` 及紧邻前缀路径。
fn redact_key_paths(input: &str) -> String {
    const NEEDLE: &str = "main-store.key";
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find(NEEDLE) {
        let pos = i + rel;
        let mut start = pos;
        while start > i && is_path_char(bytes[start - 1]) {
            start -= 1;
        }
        while start > i && !input.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = pos + NEEDLE.len();
        while end < bytes.len() && is_path_suffix_char(bytes[end]) {
            end += 1;
        }
        out.push_str(&input[i..start]);
        out.push_str(REDACTED_KEY_PATH);
        i = end;
    }
    out.push_str(&input[i..]);
    out
}

fn is_path_char(b: u8) -> bool {
    !b.is_ascii_whitespace()
        && !matches!(
            b,
            b'"' | b'\''
                | b'`'
                | b'<'
                | b'>'
                | b'|'
                | b';'
                | b','
                | b'('
                | b')'
                | b'['
                | b']'
                | b'{'
                | b'}'
        )
}

fn is_path_suffix_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')
}

fn scan_token_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_whitespace()
            || matches!(b, b'"' | b'\'' | b',' | b';' | b')' | b']' | b'}' | b'>')
        {
            break;
        }
        end += 1;
    }
    end
}

fn scan_param_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_whitespace() || matches!(b, b'&' | b'#' | b'"' | b'\'' | b')' | b'}' | b'>') {
            break;
        }
        end += 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn redact_credentials_in_query_and_proxy_headers() {
        let text = "Proxy-Authorization: Basic QTpC= https://example.org/?access_token=a%2Bb+c==&page=2&api_key=foobar&password=密码#ok";
        assert_eq!(
            redact_text(text),
            "Proxy-Authorization: Basic [REDACTED] https://example.org/?access_token=[REDACTED]&page=2&api_key=[REDACTED]&password=[REDACTED]#ok"
        );
    }

    #[test]
    fn redact_text_scrubs_all_credential_patterns() {
        let fake_key = format!("whorl_{}", "0123456789abcdef".repeat(2));
        let raw = format!(
            "proxy=http://alice:p@ss:123@10.0.0.1:8080/x Authorization: Bearer tok_abc123 \
             X-Whorl-Session: sess_999 ?token=deadbeef01234567 \
             key={fake_key} \
             file=C:\\Users\\demo\\main-store.key.dpapi"
        );
        let out = redact_text(&raw);
        assert!(out.contains("http://<redacted>@10.0.0.1:8080/x"), "{out}");
        assert!(out.contains("Authorization: Bearer [REDACTED]"), "{out}");
        assert!(out.contains("X-Whorl-Session: [REDACTED]"), "{out}");
        assert!(out.contains("?token=[REDACTED]"), "{out}");
        assert!(!out.contains("p@ss:123"));
        assert!(!out.contains("tok_abc123"));
        assert!(!out.contains("sess_999"));
        assert!(!out.contains("deadbeef01234567"));
        assert!(!out.contains(&fake_key));
        assert!(!out.contains("main-store.key"));
    }

    #[test]
    fn redact_text_handles_multibyte_utf8_after_authorization_without_panic() {
        let s1 = redact_text("Authorization: a认证失败");
        assert_eq!(s1, "Authorization: a认证失败");
        let s2 = redact_text("Authorization: 中文bearer令牌错误");
        assert_eq!(s2, "Authorization: 中文bearer令牌错误");
        let s3 = redact_text("错误路径=测试目录/main-store.key.dpapi 结束");
        assert!(!s3.contains("main-store.key"), "{s3}");
    }

    #[test]
    fn redact_json_preserves_non_sensitive_metadata_keys() {
        let mut v = json!({
            "hasPassword": true,
            "maxTokens": 4096,
            "password": "plain-password",
            "apiKey": "plain-api-key",
            "nested": { "access_token": "tok_secret", "safe": "ok" }
        });
        redact_json(&mut v);
        assert_eq!(v["hasPassword"], json!(true));
        assert_eq!(v["maxTokens"], json!(4096));
        assert_eq!(v["password"], json!("[REDACTED]"));
        assert_eq!(v["apiKey"], json!("[REDACTED]"));
        assert_eq!(v["nested"]["access_token"], json!("[REDACTED]"));
        assert_eq!(v["nested"]["safe"], json!("ok"));
    }
}
