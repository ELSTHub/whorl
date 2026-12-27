//! Webview HTTP facade for the sidecar's OS-local stream.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256};
use tauri::http::{Method, Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};
use tokio::sync::Semaphore;
use whorl_proc::local_ipc;

use crate::{sidecar, state::AppState};

pub(crate) const SCHEME: &str = "whorl-api";
#[cfg(windows)]
pub(crate) const BASE_URL: &str = "http://whorl-api.localhost";
#[cfg(not(windows))]
pub(crate) const BASE_URL: &str = "whorl-api://localhost";

// Match the API's 512 MiB archive cap plus its 2 MiB multipart allowance. The
// custom protocol buffers messages, so keep only one archive in flight.
const ARCHIVE_LIMIT: usize = 514 << 20;
const EXTENSION_LIMIT: usize = (61 << 20) + 1;
const STANDARD_LIMIT: usize = 32 << 20;

pub(crate) fn endpoint(data_dir: Option<&Path>) -> PathBuf {
    let dir = data_dir.unwrap_or_else(|| Path::new(".whorl"));
    let absolute = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let digest = Sha256::digest(absolute.as_os_str().as_encoded_bytes());
    local_ipc::endpoint(&format!("{digest:x}")[..32])
}

pub(crate) struct BackendProxy {
    archive: Arc<Semaphore>,
    standard: Arc<Semaphore>,
}

impl BackendProxy {
    pub(crate) fn new() -> Self {
        Self {
            archive: Arc::new(Semaphore::new(1)),
            standard: Arc::new(Semaphore::new(8)),
        }
    }

    pub(crate) fn handle<R: Runtime>(
        &self,
        context: UriSchemeContext<'_, R>,
        request: Request<Vec<u8>>,
        responder: UriSchemeResponder,
    ) {
        let origin = match request.headers().get(header::ORIGIN) {
            Some(value) => match value.to_str() {
                Ok(origin) if sidecar::allows_origin(origin) => Some(value.clone()),
                _ => return responder.respond(error(StatusCode::FORBIDDEN, "拒绝跨源请求", None)),
            },
            None if matches!(*request.method(), Method::GET | Method::HEAD) => None,
            None => return responder.respond(error(StatusCode::FORBIDDEN, "缺少请求来源", None)),
        };
        let path = request.uri().path();
        let upload_extension = request.method() == Method::POST && path == "/extensions/upload";
        let archive = request.method() == Method::POST
            && (path.ends_with("/bundle/export") || path == "/windows/bundle/import");
        let (semaphore, limit, timeout) = if archive {
            (&self.archive, ARCHIVE_LIMIT, Duration::from_secs(180))
        } else if upload_extension {
            (&self.archive, EXTENSION_LIMIT, Duration::from_secs(30))
        } else {
            (&self.standard, STANDARD_LIMIT, Duration::from_secs(30))
        };
        if request.body().len() > limit {
            return responder.respond(error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "请求超过本地传输大小上限",
                origin,
            ));
        }
        let Ok(permit) = Arc::clone(semaphore).try_acquire_owned() else {
            return responder.respond(error(
                StatusCode::SERVICE_UNAVAILABLE,
                "本地传输正忙，请重试",
                origin,
            ));
        };
        let Some(state) = context.app_handle().try_state::<AppState>() else {
            return responder.respond(error(
                StatusCode::SERVICE_UNAVAILABLE,
                "本地服务尚未启动",
                origin,
            ));
        };
        let sidecar = state.sidecar();
        tauri::async_runtime::spawn(async move {
            let _permit = permit;
            let response =
                match tokio::time::timeout(timeout, exchange(sidecar.endpoint(), request, limit))
                    .await
                {
                    Ok(Ok(response)) => response,
                    Ok(Err(e)) => {
                        tracing::debug!(error = %e, "desktop backend request failed");
                        error(StatusCode::BAD_GATEWAY, "无法连接本地服务", origin)
                    }
                    Err(_) => error(StatusCode::GATEWAY_TIMEOUT, "本地服务请求超时", origin),
                };
            responder.respond(response);
        });
    }
}

fn error(
    status: StatusCode,
    message: &str,
    origin: Option<header::HeaderValue>,
) -> Response<Vec<u8>> {
    let mut response = Response::new(message.as_bytes().to_vec());
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if let Some(origin) = origin {
        response
            .headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    }
    response
}

fn remove_hop_headers(headers: &mut header::HeaderMap) {
    let named: Vec<_> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|tokens| tokens.split(','))
        .filter_map(|token| header::HeaderName::from_bytes(token.trim().as_bytes()).ok())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in [
        header::CONNECTION,
        header::TRANSFER_ENCODING,
        header::TE,
        header::TRAILER,
        header::UPGRADE,
    ] {
        headers.remove(name);
    }
}

pub(crate) async fn exchange(
    endpoint: &Path,
    request: Request<Vec<u8>>,
    limit: usize,
) -> Result<Response<Vec<u8>>, Box<dyn std::error::Error + Send + Sync>> {
    let (mut parts, body) = request.into_parts();
    parts.uri = parts
        .uri
        .path_and_query()
        .map_or("/", |target| target.as_str())
        .parse()?;
    parts.version = hyper::Version::HTTP_11;
    remove_hop_headers(&mut parts.headers);
    parts.headers.remove(header::CONTENT_LENGTH);
    parts
        .headers
        .insert(header::HOST, header::HeaderValue::from_static("localhost"));
    parts.headers.insert(
        header::CONNECTION,
        header::HeaderValue::from_static("close"),
    );
    let request = Request::from_parts(parts, Full::new(Bytes::from(body)));

    let stream = local_ipc::connect(endpoint).await?;
    let (mut send, connection) = http1::handshake(TokioIo::new(stream)).await?;
    let reply = async move {
        let response = send.send_request(request).await?;
        let (mut parts, body) = response.into_parts();
        remove_hop_headers(&mut parts.headers);
        if parts
            .headers
            .contains_key(header::ACCESS_CONTROL_EXPOSE_HEADERS)
        {
            parts.headers.append(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                header::HeaderValue::from_static(
                    "X-Whorl-Format, X-Whorl-Cookies, X-Whorl-Has-Proxy",
                ),
            );
        }
        let mut body = Limited::new(body, limit);
        let mut bytes = Vec::new();
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame?.into_data() {
                let size = bytes.len() + data.len();
                if size > bytes.capacity() {
                    let capacity = bytes.capacity().saturating_mul(2).max(size).min(limit);
                    bytes.reserve_exact(capacity - bytes.len());
                }
                bytes.extend_from_slice(&data);
            }
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Response::from_parts(parts, bytes))
    };
    let (response, ()) = tokio::try_join!(reply, async { Ok(connection.await?) })?;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    #[tokio::test]
    async fn forwards_http_metadata_and_binary_body_over_local_ipc() {
        let address = local_ipc::endpoint(&format!("webview-test-{}", std::process::id()));
        let mut listener = local_ipc::Listener::bind(&address).unwrap();
        let server = async {
            let mut stream = BufReader::new(listener.accept().await.unwrap());
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line);
            }
            assert!(headers.starts_with("POST /windows/bundle/import?keep=1 HTTP/1.1\r\n"));
            let headers = headers.to_ascii_lowercase();
            assert!(headers.contains("host: localhost\r\n"));
            assert!(headers.contains("content-type: multipart/form-data; boundary=unit-test\r\n"));
            let mut bytes = [0; 3];
            stream.read_exact(&mut bytes).await.unwrap();
            assert_eq!(bytes, [0, 0xfe, 0x0a]);
            stream.get_mut().write_all(b"HTTP/1.1 201 Created\r\nContent-Type: application/octet-stream\r\nX-Whorl-Note: test\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n\x00\xfe\x0a\r\n0\r\n\r\n").await.unwrap();
        };
        let request = Request::post(format!("{BASE_URL}/windows/bundle/import?keep=1"))
            .header(
                header::CONTENT_TYPE,
                "multipart/form-data; boundary=unit-test",
            )
            .body(vec![0, 0xfe, 0x0a])
            .unwrap();
        let ((), response) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(server, exchange(&address, request, 64))
        })
        .await
        .unwrap();
        let response = response.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        assert_eq!(response.headers()["x-whorl-note"], "test");
        assert_eq!(response.body(), &[0, 0xfe, 0x0a]);
        assert!(!response.headers().contains_key(header::TRANSFER_ENCODING));
    }
}
