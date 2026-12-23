//! 独立「截当前页」入口：一次性 PNG 落盘，不复用 Runner 的 step 日志语义。

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use thiserror::Error;

use crate::cdp::{CdpClient, attach, first_page, ws_url_of};

/// 捕获所需的会话信息（只依赖端口与窗口 id，不持有 launcher 类型）。
#[derive(Debug, Clone)]
pub struct CaptureSession {
    pub port: i32,
    pub window_id: String,
}

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("会话为空")]
    EmptySession,
    #[error("会话没有 CDP 连接（端口 {0}）")]
    NoCdp(i32),
    #[error("找不到页面: {0}")]
    NoPage(String),
    #[error("attach 页面失败: {0}")]
    Attach(String),
    #[error("截图失败: {0}")]
    Screenshot(String),
    #[error("截图解码失败: {0}")]
    Decode(String),
    #[error("建目录失败: {0}")]
    CreateDir(String),
    #[error("写截图失败: {0}")]
    Write(String),
    #[error("CDP 失败: {0}")]
    Cdp(#[from] crate::cdp::CdpError),
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// 对运行中的会话截一张 PNG，落盘到 `dir`，返回文件路径。
pub async fn capture_png(sess: Option<&CaptureSession>, dir: &str) -> Result<String, CaptureError> {
    let sess = sess.ok_or(CaptureError::EmptySession)?;
    if sess.port <= 0 {
        return Err(CaptureError::NoCdp(sess.port));
    }
    let work = async {
        let ws = ws_url_of(sess.port).await?;
        let client = CdpClient::connect(&ws).await?;
        let result = capture_with(&client, sess, dir).await;
        client.close();
        result
    };
    tokio::time::timeout(Duration::from_secs(20), work)
        .await
        .map_err(|_| CaptureError::Screenshot("等待 CDP 响应超时（20s）".to_string()))?
}

async fn capture_with(
    client: &CdpClient,
    sess: &CaptureSession,
    dir: &str,
) -> Result<String, CaptureError> {
    let page = first_page(client)
        .await
        .map_err(|e| CaptureError::NoPage(e.to_string()))?;
    let sid = attach(client, &page.target_id)
        .await
        .map_err(|e| CaptureError::Attach(e.to_string()))?;
    let reply = client
        .call(
            "Page.captureScreenshot",
            Some(serde_json::json!({"format": "png", "captureBeyondViewport": false})),
            &sid,
        )
        .await
        .map_err(|e| CaptureError::Screenshot(e.to_string()))?;
    let data = reply.get("data").and_then(Value::as_str).unwrap_or("");
    let raw = STANDARD
        .decode(data)
        .map_err(|e| CaptureError::Decode(e.to_string()))?;
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|e| CaptureError::CreateDir(e.to_string()))?;
    let name = format!("{}-{}.png", safe_stamp(&sess.window_id), now_ms());
    let path: PathBuf = PathBuf::from(dir).join(name);
    tokio::fs::write(&path, raw)
        .await
        .map_err(|e| CaptureError::Write(e.to_string()))?;
    Ok(path.to_string_lossy().into_owned())
}

/// 把窗口 id 里的路径分隔符与控制字符换成 `_`；空串返回 `"win"`。
pub fn safe_stamp(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for r in s.chars() {
        match r {
            '/' | '\\' | ':' | '\0' => out.push('_'),
            _ => out.push(r),
        }
    }
    if out.is_empty() {
        "win".to_string()
    } else {
        out
    }
}
