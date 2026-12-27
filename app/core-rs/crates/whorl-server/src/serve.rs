//! 监听与运行（Go `ListenAndServe`）：**只允许回环地址**，默认 `127.0.0.1:52800`。

use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use whorl_proc::local_ipc;

use crate::app::SharedApp;
use crate::router::build_router;

/// 默认监听地址（Go `server.New`：`cfg.Addr == ""` → `127.0.0.1:52800`）。
pub const DEFAULT_ADDR: &str = "127.0.0.1:52800";

/// 解析监听地址并强制回环：`127.0.0.1:52800` / `[::1]:52800` / `localhost:52800` 可接受；
/// 空串取默认；任何非回环地址（`0.0.0.0:52800`、`192.168.1.2:52800`、主机名）一律拒绝。
///
/// # Errors
/// 地址语法错误或不是回环地址时返回可读文案。
pub fn loopback_addr(addr: &str) -> Result<SocketAddr, String> {
    let raw = addr.trim();
    let raw = if raw.is_empty() { DEFAULT_ADDR } else { raw };
    // `localhost:port` → 先按主机名解析（只认 localhost 这个名字）。
    if let Some(rest) = raw.strip_prefix("localhost:") {
        let port: u16 = rest
            .parse()
            .map_err(|_| format!("监听地址端口不合法: {raw:?}"))?;
        return Ok(SocketAddr::new(IpAddr::from([127, 0, 0, 1]), port));
    }
    let sa: SocketAddr = raw
        .parse()
        .map_err(|e| format!("监听地址不合法 {raw:?}: {e}"))?;
    if !sa.ip().is_loopback() {
        return Err(format!(
            "只允许监听回环地址（127.0.0.1 / ::1），收到 {raw:?}"
        ));
    }
    Ok(sa)
}

/// 绑定回环监听并运行（阻塞）。日志打印：`[whorl] API 就绪 http://<addr>  (Bearer <safe_key 脱敏结果>)`。
///
/// # Errors
/// 地址被拒、绑定失败或服务异常退出。
fn wire_window_ext_hook(app: &SharedApp) {
    let weak = std::sync::Arc::downgrade(app);
    app.runtime().add_extension_event_hook(std::sync::Arc::new(
        move |window_id, ext_id, ext_type, event| {
            let Some(app) = weak.upgrade() else {
                return Ok(());
            };
            crate::extwatch::handle_window_extension(&app, window_id, ext_id, ext_type, event)
        },
    ));
}

pub async fn serve(app: SharedApp) -> Result<(), String> {
    wire_window_ext_hook(&app);
    let listener = bind_tcp(&app).await?;
    axum::serve(listener, build_router(app))
        .await
        .map_err(|e| format!("服务退出: {e}"))
}

async fn bind_tcp(app: &SharedApp) -> Result<TcpListener, String> {
    let sa = loopback_addr(&app.addr)?;
    let listener = TcpListener::bind(sa)
        .await
        .map_err(|e| format!("监听 {sa} 失败: {e}"))?;
    let bound = listener
        .local_addr()
        .map_err(|e| format!("读取监听地址失败: {e}"))?;
    tracing::info!(
        "[whorl] API 就绪 http://{bound}  (Bearer {}…)",
        safe_key(&app.current_key())
    );
    Ok(listener)
}

/// Run the API over a private stream. An explicitly enabled loopback HTTP
/// listener uses the same authenticated router and runtime state.
pub async fn serve_ipc(app: SharedApp, endpoint: &Path, enable_http: bool) -> Result<(), String> {
    wire_window_ext_hook(&app);
    let listener = local_ipc::Listener::bind(endpoint)
        .map_err(|e| format!("本地 IPC {}: {e}", endpoint.display()))?;
    let http = if enable_http {
        Some(bind_tcp(&app).await?)
    } else {
        None
    };
    let router = build_router(app);
    tracing::info!("[whorl] 本地 IPC 就绪");
    let ipc_server = axum::serve(IpcListener(listener), router.clone());
    if let Some(http) = http {
        let http_server = axum::serve(http, router);
        tokio::select! {
            result = async { ipc_server.await } => result.map_err(|e| format!("本地 IPC 服务退出: {e}")),
            result = async { http_server.await } => result.map_err(|e| format!("服务退出: {e}")),
        }
    } else {
        ipc_server
            .await
            .map_err(|e| format!("本地 IPC 服务退出: {e}"))
    }
}

struct IpcListener(local_ipc::Listener);

impl axum::serve::Listener for IpcListener {
    type Io = local_ipc::AcceptedStream;
    type Addr = ();

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.0.accept().await {
                Ok(stream) => return (stream, ()),
                Err(e) => tracing::warn!(error = %e, "本地 IPC 暂时无法接收连接"),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(())
    }
}

/// 日志脱敏：空串留空，≤10 字符全遮为 `***`，更长只露前 6 字符加 `***`。
#[must_use]
pub fn safe_key(k: &str) -> String {
    let count = k.chars().count();
    if count == 0 {
        return String::new();
    }
    if count <= 10 {
        return "***".to_string();
    }
    let prefix: String = k.chars().take(6).collect();
    format!("{prefix}***")
}

/// 应用句柄 → axum Router（与 `build_router` 同）。
pub fn handler(app: SharedApp) -> axum::Router {
    build_router(Arc::clone(&app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_is_allowed() {
        assert_eq!(
            loopback_addr("").unwrap(),
            "127.0.0.1:52800".parse().unwrap()
        );
        assert_eq!(
            loopback_addr("127.0.0.1:0").unwrap().ip().to_string(),
            "127.0.0.1"
        );
        assert_eq!(
            loopback_addr("[::1]:52800").unwrap().ip().to_string(),
            "::1"
        );
        assert_eq!(
            loopback_addr("localhost:52801").unwrap().to_string(),
            "127.0.0.1:52801"
        );
        for bad in [
            "0.0.0.0:52800",
            "192.168.1.2:52800",
            "example.com:52800",
            "[::]:52800",
            "127.0.0.1",
        ] {
            assert!(loopback_addr(bad).is_err(), "{bad} 应被拒");
        }
        assert!(loopback_addr("127.0.0.1:99999").is_err());
    }

    #[test]
    fn safe_key_masks_short_and_prefixes_long() {
        assert_eq!(safe_key("whorl_0123456789abcdef"), "whorl_***");
        assert_eq!(safe_key("short"), "***");
        assert_eq!(safe_key("0123456789"), "***");
        assert_eq!(safe_key("0123456789a"), "012345***");
        assert_eq!(safe_key(""), "");
        // 多字节字符不切坏
        assert_eq!(safe_key("一二三四五六七八九十十一"), "一二三四五六***");
    }
}
