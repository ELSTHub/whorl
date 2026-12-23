//! CDP 的 HTTP 端点（`/json/version`、`/json/list`）。Go 侧是 cdphttp.go。
//!
//! Go 用 `http.Client{Timeout: 3 * time.Second}` + `io.LimitReader(resp.Body, 8192)`；
//! 这里用 reqwest 做同样的事：3s 超时、/json/version 只读前 8192 字节。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

use crate::error::CdpError;

/// Go：`http.Client{Timeout: 3 * time.Second}`
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(3);
/// Go：`io.LimitReader(resp.Body, 8192)`
pub const VERSION_BODY_LIMIT: usize = 8192;
/// `/json/list` 的读取上限（target 数量很多时也只有几十 KB）
pub const LIST_BODY_LIMIT: usize = 1 << 20;

/// 对应 Go `versionInfo`（launcher.go），JSON 字段名逐字一致。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    #[serde(rename = "Browser", default)]
    pub browser: String,
    #[serde(rename = "Protocol-Version", default)]
    pub protocol_version: String,
    #[serde(rename = "User-Agent", default)]
    pub user_agent: String,
    #[serde(rename = "webSocketDebuggerUrl", default)]
    pub web_socket_debugger_url: String,
}

/// 进程级单例：每次调用都新建 `reqwest::Client` 会丢掉连接池（Go 侧是复用同一个 http.Client）。
/// 构建失败（理论上不会）也缓存成错误，避免反复重试。
fn client() -> Result<&'static reqwest::Client, CdpError> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| CdpError::Http(e.clone()))
}

/// GET `http://127.0.0.1:<port><path>`，最多读 `limit` 字节。
///
/// 与 Go 一样**不看状态码**：非 200 时响应体不是合法 JSON，由上层按解析失败报错。
///
/// 流式读（`chunk()`）到 `limit` 即停，不受 `Content-Length` 约束 —— 对应 Go 的
/// `io.LimitReader(resp.Body, 8192)`；`resp.bytes()` 会把整个 body 读进内存。
async fn get_limited(port: u16, path: &str, limit: usize) -> Result<Vec<u8>, CdpError> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let mut resp = client()?
        .get(&url)
        .send()
        .await
        .map_err(|e| CdpError::Http(e.to_string()))?;
    let mut out: Vec<u8> = Vec::with_capacity(limit.min(4096));
    while out.len() < limit {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let take = (limit - out.len()).min(chunk.len());
                out.extend_from_slice(&chunk[..take]);
            }
            Ok(None) => break,
            Err(e) => return Err(CdpError::Http(e.to_string())),
        }
    }
    Ok(out)
}

/// 对应 Go `Version(ctx, port)`：读 `/json/version` 并反序列化。
pub async fn http_json_version(port: u16) -> Result<VersionInfo, CdpError> {
    let body = get_limited(port, "/json/version", VERSION_BODY_LIMIT).await?;
    serde_json::from_slice(&body).map_err(|e| CdpError::Json(e.to_string()))
}

/// 读 `/json/list`，返回 target 列表（每个元素含 `id / type / title / url / webSocketDebuggerUrl` 等）。
pub async fn http_json_list(port: u16) -> Result<Vec<Value>, CdpError> {
    let body = get_limited(port, "/json/list", LIST_BODY_LIMIT).await?;
    serde_json::from_slice(&body).map_err(|e| CdpError::Json(e.to_string()))
}

/// 对应 Go `httpClient.wsURL`：取浏览器级 WebSocket 地址。
///
/// 错误文案逐字对应：
///   - 请求失败 → `端口 %d 上没有 CDP: %w`
///   - 不是合法响应 / webSocketDebuggerUrl 为空 → `端口 %d 的 /json/version 不是合法 CDP 响应`
pub async fn ws_url(port: u16) -> Result<String, CdpError> {
    let body = match get_limited(port, "/json/version", VERSION_BODY_LIMIT).await {
        Ok(b) => b,
        Err(CdpError::Http(detail)) => {
            return Err(CdpError::NoCdp { port, detail });
        }
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<VersionInfo>(&body) {
        Ok(v) if !v.web_socket_debugger_url.is_empty() => Ok(v.web_socket_debugger_url),
        _ => Err(CdpError::BadVersion { port }),
    }
}

/// 对应 Go `wsURLPort`：从 `ws://127.0.0.1:9300/devtools/browser/xxx` 里取端口，取不到返回 0。
#[must_use]
pub fn ws_url_port(ws: &str) -> u32 {
    let Some(i) = ws.find("://") else {
        return 0;
    };
    let mut rest = &ws[i + 3..];
    if let Some(j) = rest.find('/') {
        rest = &rest[..j];
    }
    // [::1]:9300 / 127.0.0.1:9300
    let Some(k) = rest.rfind(':') else {
        return 0;
    };
    // 与 Go 的 strconv.Atoi 一致：允许前导 +/-，其余非数字即失败。
    let digits = &rest[k + 1..];
    match digits.strip_prefix('-') {
        Some(_) => 0,
        None => digits
            .strip_prefix('+')
            .unwrap_or(digits)
            .parse::<u32>()
            .unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_info_json_shape_matches_go_tags() {
        let v: VersionInfo = serde_json::from_str(
            r#"{"Browser":"Chrome/150.0.7871.186","Protocol-Version":"1.3","User-Agent":"ua","webSocketDebuggerUrl":"ws://127.0.0.1:9300/devtools/browser/abc"}"#,
        )
        .expect("parse");
        assert_eq!(v.browser, "Chrome/150.0.7871.186");
        assert_eq!(v.protocol_version, "1.3");
        assert_eq!(v.user_agent, "ua");
        assert_eq!(
            v.web_socket_debugger_url,
            "ws://127.0.0.1:9300/devtools/browser/abc"
        );
    }
}
