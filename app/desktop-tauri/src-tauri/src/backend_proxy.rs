//! Webview HTTP facade for the sidecar's OS-local stream.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256};
use tauri::http::{Method, Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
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

const STANDARD_ACTIVE_PERMITS: usize = 16;
const STANDARD_QUEUE_PERMITS: usize = 64;
const MAX_IDLE_CONNS: usize = 16;
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub(crate) fn endpoint(data_dir: Option<&Path>) -> PathBuf {
    let dir = data_dir.unwrap_or_else(|| Path::new(".whorl"));
    let absolute = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let digest = Sha256::digest(absolute.as_os_str().as_encoded_bytes());
    local_ipc::endpoint(&format!("{digest:x}")[..32])
}

struct IdleConnection {
    endpoint: PathBuf,
    sender: http1::SendRequest<Full<Bytes>>,
    last_used: Instant,
}

struct ConnectionPool {
    idle: Mutex<Vec<IdleConnection>>,
    max_idle: usize,
    idle_timeout: Duration,
}

impl ConnectionPool {
    fn new(max_idle: usize, idle_timeout: Duration) -> Self {
        Self {
            idle: Mutex::new(Vec::new()),
            max_idle,
            idle_timeout,
        }
    }

    fn prune_locked(idle: &mut Vec<IdleConnection>, now: Instant, timeout: Duration) {
        idle.retain(|entry| {
            now.saturating_duration_since(entry.last_used) < timeout && !entry.sender.is_closed()
        });
    }

    fn pop(&self, endpoint: &Path) -> Option<http1::SendRequest<Full<Bytes>>> {
        let now = Instant::now();
        let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        Self::prune_locked(&mut idle, now, self.idle_timeout);
        let idx = idle.iter().rposition(|entry| entry.endpoint == endpoint)?;
        Some(idle.remove(idx).sender)
    }

    async fn checkout_ready(&self, endpoint: &Path) -> Option<http1::SendRequest<Full<Bytes>>> {
        while let Some(mut sender) = self.pop(endpoint) {
            if sender.ready().await.is_ok() && !sender.is_closed() {
                return Some(sender);
            }
        }
        None
    }

    fn put(&self, endpoint: PathBuf, sender: http1::SendRequest<Full<Bytes>>) {
        if self.max_idle == 0 || sender.is_closed() {
            return;
        }
        let now = Instant::now();
        let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        Self::prune_locked(&mut idle, now, self.idle_timeout);
        if idle.len() >= self.max_idle {
            idle.remove(0);
        }
        idle.push(IdleConnection {
            endpoint,
            sender,
            last_used: now,
        });
    }

    #[cfg(test)]
    fn idle_len(&self) -> usize {
        let now = Instant::now();
        let mut idle = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        Self::prune_locked(&mut idle, now, self.idle_timeout);
        idle.len()
    }
}

struct ScheduledRequest {
    _admission_permit: OwnedSemaphorePermit,
    active: Option<Arc<Semaphore>>,
    request: Request<Vec<u8>>,
    limit: usize,
    timeout: Duration,
    origin: Option<header::HeaderValue>,
}

impl ScheduledRequest {
    async fn execute(self, pool: Arc<ConnectionPool>, endpoint: PathBuf) -> Response<Vec<u8>> {
        let Self {
            _admission_permit,
            active,
            request,
            limit,
            timeout,
            origin,
        } = self;
        match tokio::time::timeout(timeout, async {
            let _active_permit = match active {
                Some(semaphore) => Some(
                    semaphore
                        .acquire_owned()
                        .await
                        .map_err(|e| -> BoxError { Box::new(e) })?,
                ),
                None => None,
            };
            exchange_pooled(&pool, &endpoint, request, limit).await
        })
        .await
        {
            Ok(Ok(response)) => response,
            Ok(Err(e)) => {
                tracing::debug!(error = %e, "desktop backend request failed");
                error(StatusCode::BAD_GATEWAY, "无法连接本地服务", origin)
            }
            Err(_) => error(StatusCode::GATEWAY_TIMEOUT, "本地服务请求超时", origin),
        }
    }
}

pub(crate) struct BackendProxy {
    archive: Arc<Semaphore>,
    standard: Arc<Semaphore>,
    standard_queue: Arc<Semaphore>,
    pool: Arc<ConnectionPool>,
}

impl BackendProxy {
    pub(crate) fn new() -> Self {
        Self::with_limits(
            STANDARD_ACTIVE_PERMITS,
            STANDARD_QUEUE_PERMITS,
            MAX_IDLE_CONNS,
            IDLE_TIMEOUT,
        )
    }

    fn with_limits(
        standard_active: usize,
        standard_queue: usize,
        max_idle_conns: usize,
        idle_timeout: Duration,
    ) -> Self {
        Self {
            archive: Arc::new(Semaphore::new(1)),
            standard: Arc::new(Semaphore::new(standard_active)),
            standard_queue: Arc::new(Semaphore::new(standard_queue)),
            pool: Arc::new(ConnectionPool::new(max_idle_conns, idle_timeout)),
        }
    }

    fn prepare(&self, request: Request<Vec<u8>>) -> Result<ScheduledRequest, Response<Vec<u8>>> {
        let origin = match request.headers().get(header::ORIGIN) {
            Some(value) => match value.to_str() {
                Ok(origin) if sidecar::allows_origin(origin) => Some(value.clone()),
                _ => return Err(error(StatusCode::FORBIDDEN, "拒绝跨源请求", None)),
            },
            None if matches!(*request.method(), Method::GET | Method::HEAD) => None,
            None => return Err(error(StatusCode::FORBIDDEN, "缺少请求来源", None)),
        };
        let path = request.uri().path();
        let upload_extension = request.method() == Method::POST && path == "/extensions/upload";
        let archive = request.method() == Method::POST
            && (path.ends_with("/bundle/export") || path == "/windows/bundle/import");
        let (admission, active, limit, timeout) = if archive {
            (&self.archive, None, ARCHIVE_LIMIT, Duration::from_secs(180))
        } else if upload_extension {
            (
                &self.archive,
                None,
                EXTENSION_LIMIT,
                Duration::from_secs(30),
            )
        } else {
            (
                &self.standard_queue,
                Some(Arc::clone(&self.standard)),
                STANDARD_LIMIT,
                Duration::from_secs(30),
            )
        };
        if request.body().len() > limit {
            return Err(error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "请求超过本地传输大小上限",
                origin,
            ));
        }
        let Ok(admission_permit) = Arc::clone(admission).try_acquire_owned() else {
            return Err(error(
                StatusCode::SERVICE_UNAVAILABLE,
                "本地传输正忙，请重试",
                origin,
            ));
        };
        Ok(ScheduledRequest {
            _admission_permit: admission_permit,
            active,
            request,
            limit,
            timeout,
            origin,
        })
    }

    pub(crate) fn handle<R: Runtime>(
        &self,
        context: UriSchemeContext<'_, R>,
        request: Request<Vec<u8>>,
        responder: UriSchemeResponder,
    ) {
        let scheduled = match self.prepare(request) {
            Ok(scheduled) => scheduled,
            Err(response) => return responder.respond(response),
        };
        let Some(state) = context.app_handle().try_state::<AppState>() else {
            return responder.respond(error(
                StatusCode::SERVICE_UNAVAILABLE,
                "本地服务尚未启动",
                scheduled.origin,
            ));
        };
        let endpoint = state.sidecar().endpoint().to_path_buf();
        let pool = Arc::clone(&self.pool);
        tauri::async_runtime::spawn(async move {
            let response = scheduled.execute(pool, endpoint).await;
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

fn has_connection_token(headers: &header::HeaderMap, token: &str) -> bool {
    headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|tokens| tokens.split(','))
        .any(|part| part.trim().eq_ignore_ascii_case(token))
}

fn server_keeps_alive(version: hyper::Version, headers: &header::HeaderMap) -> bool {
    if has_connection_token(headers, "close") {
        return false;
    }
    match version {
        hyper::Version::HTTP_11 => true,
        hyper::Version::HTTP_10 => has_connection_token(headers, "keep-alive"),
        _ => false,
    }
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

fn prepare_wire_request(
    request: Request<Vec<u8>>,
    close: bool,
) -> Result<(tauri::http::request::Parts, Bytes), BoxError> {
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
    if close {
        parts.headers.insert(
            header::CONNECTION,
            header::HeaderValue::from_static("close"),
        );
    }
    Ok((parts, Bytes::from(body)))
}

fn clone_request_parts(parts: &tauri::http::request::Parts) -> tauri::http::request::Parts {
    let mut builder = Request::builder()
        .method(parts.method.clone())
        .uri(parts.uri.clone())
        .version(parts.version);
    if let Some(headers) = builder.headers_mut() {
        *headers = parts.headers.clone();
    }
    builder
        .body(())
        .expect("cloned request parts")
        .into_parts()
        .0
}

async fn read_response(
    response: hyper::Response<hyper::body::Incoming>,
    limit: usize,
) -> Result<(Response<Vec<u8>>, bool), BoxError> {
    let (mut parts, body) = response.into_parts();
    let keep_alive = server_keeps_alive(parts.version, &parts.headers);
    remove_hop_headers(&mut parts.headers);
    if parts
        .headers
        .contains_key(header::ACCESS_CONTROL_EXPOSE_HEADERS)
    {
        parts.headers.append(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            header::HeaderValue::from_static("X-Whorl-Format, X-Whorl-Cookies, X-Whorl-Has-Proxy"),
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
    Ok((Response::from_parts(parts, bytes), keep_alive))
}

async fn dial_pooled(endpoint: &Path) -> Result<http1::SendRequest<Full<Bytes>>, BoxError> {
    let stream = local_ipc::connect(endpoint).await?;
    let (sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::debug!(error = %err, "pooled local IPC connection closed");
        }
    });
    Ok(sender)
}

async fn exchange_pooled(
    pool: &ConnectionPool,
    endpoint: &Path,
    request: Request<Vec<u8>>,
    limit: usize,
) -> Result<Response<Vec<u8>>, BoxError> {
    let (parts, body_bytes) = prepare_wire_request(request, false)?;
    let idempotent = matches!(parts.method, Method::GET | Method::HEAD);

    let (sender, response) = if let Some(mut pooled) = pool.checkout_ready(endpoint).await {
        let retry_snapshot = idempotent.then(|| (clone_request_parts(&parts), body_bytes.clone()));
        let req = Request::from_parts(parts, Full::new(body_bytes));
        match pooled.send_request(req).await {
            Ok(response) => (pooled, response),
            Err(err) => {
                drop(pooled);
                if let Some((retry_parts, retry_body)) = retry_snapshot {
                    tracing::debug!(
                        error = %err,
                        "retrying idempotent request on fresh local IPC connection"
                    );
                    let mut fresh = dial_pooled(endpoint).await?;
                    fresh.ready().await?;
                    let retry_req = Request::from_parts(retry_parts, Full::new(retry_body));
                    let response = fresh.send_request(retry_req).await?;
                    (fresh, response)
                } else {
                    return Err(err.into());
                }
            }
        }
    } else {
        let mut fresh = dial_pooled(endpoint).await?;
        fresh.ready().await?;
        let req = Request::from_parts(parts, Full::new(body_bytes));
        let response = fresh.send_request(req).await?;
        (fresh, response)
    };

    let (response, keep_alive) = read_response(response, limit).await?;
    if keep_alive && !sender.is_closed() {
        pool.put(endpoint.to_path_buf(), sender);
    }
    Ok(response)
}

pub(crate) async fn exchange(
    endpoint: &Path,
    request: Request<Vec<u8>>,
    limit: usize,
) -> Result<Response<Vec<u8>>, BoxError> {
    let (parts, body_bytes) = prepare_wire_request(request, true)?;
    let request = Request::from_parts(parts, Full::new(body_bytes));

    let stream = local_ipc::connect(endpoint).await?;
    let (mut send, connection) = http1::handshake(TokioIo::new(stream)).await?;
    let reply = async move {
        let response = send.send_request(request).await?;
        let (response, _keep_alive) = read_response(response, limit).await?;
        Ok::<_, BoxError>(response)
    };
    let (response, ()) = tokio::try_join!(reply, async { Ok(connection.await?) })?;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::sync::Notify;

    fn test_address(tag: &str) -> PathBuf {
        local_ipc::endpoint(&format!("bp-{tag}-{}", std::process::id()))
    }

    async fn read_http_request(
        stream: &mut BufReader<local_ipc::AcceptedStream>,
    ) -> Option<(String, String, Vec<u8>)> {
        let mut request_line = String::new();
        let n = stream.read_line(&mut request_line).await.ok()?;
        if n == 0 {
            return None;
        }
        let mut headers = String::new();
        let mut content_length = 0usize;
        loop {
            let mut line = String::new();
            let n = stream.read_line(&mut line).await.ok()?;
            if n == 0 {
                return None;
            }
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line
                .split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .map(|(_, v)| v.trim())
                && let Ok(len) = value.parse::<usize>()
            {
                content_length = len;
            }
            headers.push_str(&line);
        }
        let mut body = vec![0u8; content_length];
        if content_length > 0 {
            stream.read_exact(&mut body).await.ok()?;
        }
        Some((request_line, headers, body))
    }

    async fn dispatch_test(
        proxy: &BackendProxy,
        endpoint: &Path,
        request: Request<Vec<u8>>,
    ) -> Response<Vec<u8>> {
        match proxy.prepare(request) {
            Ok(scheduled) => {
                scheduled
                    .execute(Arc::clone(&proxy.pool), endpoint.to_path_buf())
                    .await
            }
            Err(response) => response,
        }
    }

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

    #[tokio::test]
    async fn parallel_standard_burst_queues_without_503() {
        let address = test_address("conc");
        let mut listener = local_ipc::Listener::bind(&address).unwrap();
        let accepts = Arc::new(AtomicUsize::new(0));
        let accepts_server = Arc::clone(&accepts);

        let server_task = tokio::spawn(async move {
            while let Ok(stream) = listener.accept().await {
                accepts_server.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut stream = BufReader::new(stream);
                    while let Some((_line, _headers, _body)) = read_http_request(&mut stream).await
                    {
                        tokio::time::sleep(Duration::from_millis(15)).await;
                        if stream
                            .get_mut()
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                });
            }
        });

        let proxy = Arc::new(BackendProxy::new());
        let mut handles = Vec::with_capacity(20);
        for idx in 0..20 {
            let proxy = Arc::clone(&proxy);
            let address = address.clone();
            handles.push(tokio::spawn(async move {
                let req = Request::get(format!("{BASE_URL}/windows?req={idx}"))
                    .body(Vec::new())
                    .unwrap();
                dispatch_test(&proxy, &address, req).await
            }));
        }

        for handle in handles {
            let resp = tokio::time::timeout(Duration::from_secs(5), handle)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            assert_eq!(resp.body(), b"ok");
        }

        assert!(
            accepts.load(Ordering::SeqCst) <= STANDARD_ACTIVE_PERMITS,
            "expected at most {STANDARD_ACTIVE_PERMITS} IPC accepts, got {}",
            accepts.load(Ordering::SeqCst)
        );
        server_task.abort();
    }

    #[tokio::test]
    async fn sequential_requests_reuse_single_keep_alive_connection() {
        let address = test_address("ka");
        let mut listener = local_ipc::Listener::bind(&address).unwrap();
        let accepts = Arc::new(AtomicUsize::new(0));
        let accepts_server = Arc::clone(&accepts);

        let server_task = tokio::spawn(async move {
            while let Ok(stream) = listener.accept().await {
                accepts_server.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut stream = BufReader::new(stream);
                    while let Some((_line, _headers, _body)) = read_http_request(&mut stream).await
                    {
                        if stream
                            .get_mut()
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\npong")
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                });
            }
        });

        let proxy = BackendProxy::new();
        for idx in 0..5 {
            let req = Request::get(format!("{BASE_URL}/health?seq={idx}"))
                .body(Vec::new())
                .unwrap();
            let resp =
                tokio::time::timeout(Duration::from_secs(3), dispatch_test(&proxy, &address, req))
                    .await
                    .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            assert_eq!(resp.body(), b"pong");
        }

        assert_eq!(accepts.load(Ordering::SeqCst), 1);
        assert_eq!(proxy.pool.idle_len(), 1);
        server_task.abort();
    }

    #[tokio::test]
    async fn stale_idle_connection_reconnects_transparently_for_get() {
        let address = test_address("stale");
        let mut listener = local_ipc::Listener::bind(&address).unwrap();
        let accepts = Arc::new(AtomicUsize::new(0));
        let accepts_server = Arc::clone(&accepts);
        let first_closed = Arc::new(Notify::new());
        let first_closed_server = Arc::clone(&first_closed);

        let server_task = tokio::spawn(async move {
            // First connection: serve 1 request without Connection: close, then close abruptly.
            let stream1 = listener.accept().await.unwrap();
            accepts_server.fetch_add(1, Ordering::SeqCst);
            let mut stream1 = BufReader::new(stream1);
            assert!(read_http_request(&mut stream1).await.is_some());
            stream1
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nfirst")
                .await
                .unwrap();
            drop(stream1);
            first_closed_server.notify_one();

            // Second connection: serve the reconnected GET request cleanly.
            let stream2 = listener.accept().await.unwrap();
            accepts_server.fetch_add(1, Ordering::SeqCst);
            let mut stream2 = BufReader::new(stream2);
            assert!(read_http_request(&mut stream2).await.is_some());
            stream2
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nsecond")
                .await
                .unwrap();
        });

        let proxy = BackendProxy::new();
        let req1 = Request::get(format!("{BASE_URL}/windows"))
            .body(Vec::new())
            .unwrap();
        let resp1 = dispatch_test(&proxy, &address, req1).await;
        assert_eq!(resp1.status(), StatusCode::OK);
        assert_eq!(resp1.body(), b"first");

        first_closed.notified().await;
        tokio::time::sleep(Duration::from_millis(20)).await;

        let req2 = Request::get(format!("{BASE_URL}/windows"))
            .body(Vec::new())
            .unwrap();
        let resp2 = tokio::time::timeout(
            Duration::from_secs(3),
            dispatch_test(&proxy, &address, req2),
        )
        .await
        .unwrap();
        assert_eq!(resp2.status(), StatusCode::OK);
        assert_eq!(resp2.body(), b"second");
        assert_eq!(accepts.load(Ordering::SeqCst), 2);
        server_task.abort();
    }

    #[tokio::test]
    async fn mid_send_stale_connection_retries_get_but_not_post() {
        let address = test_address("retry");
        let mut listener = local_ipc::Listener::bind(&address).unwrap();
        let accepts = Arc::new(AtomicUsize::new(0));
        let accepts_server = Arc::clone(&accepts);

        let server_task = tokio::spawn(async move {
            // Connection 1: serve 1st GET, then drop right after reading 2nd GET without replying.
            let stream1 = listener.accept().await.unwrap();
            accepts_server.fetch_add(1, Ordering::SeqCst);
            let mut stream1 = BufReader::new(stream1);
            assert!(read_http_request(&mut stream1).await.is_some());
            stream1
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .await
                .unwrap();
            // Read the 2nd request on the same stream, then close without responding.
            let _ = read_http_request(&mut stream1).await;
            drop(stream1);

            // Connection 2: serves the retried GET, then drops after reading a POST without replying.
            let stream2 = listener.accept().await.unwrap();
            accepts_server.fetch_add(1, Ordering::SeqCst);
            let mut stream2 = BufReader::new(stream2);
            assert!(read_http_request(&mut stream2).await.is_some());
            stream2
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\nretried")
                .await
                .unwrap();
            let _ = read_http_request(&mut stream2).await;
            drop(stream2);
        });

        let proxy = BackendProxy::new();
        let warm = Request::get(format!("{BASE_URL}/ping"))
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            dispatch_test(&proxy, &address, warm).await.status(),
            StatusCode::OK
        );

        let get_retry = Request::get(format!("{BASE_URL}/ping"))
            .body(Vec::new())
            .unwrap();
        let resp = tokio::time::timeout(
            Duration::from_secs(3),
            dispatch_test(&proxy, &address, get_retry),
        )
        .await
        .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.body(), b"retried");
        assert_eq!(accepts.load(Ordering::SeqCst), 2);

        // Non-idempotent POST must NOT retry when connection drops after bytes are sent.
        let post_no_retry = Request::post(format!("{BASE_URL}/windows"))
            .header(header::ORIGIN, "http://tauri.localhost")
            .body(b"{}".to_vec())
            .unwrap();
        let resp = tokio::time::timeout(
            Duration::from_secs(3),
            dispatch_test(&proxy, &address, post_no_retry),
        )
        .await
        .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(accepts.load(Ordering::SeqCst), 2);
        server_task.abort();
    }

    #[tokio::test]
    async fn drops_connection_on_connection_close_or_oversized_response() {
        let address = test_address("drop");
        let mut listener = local_ipc::Listener::bind(&address).unwrap();

        let server_task = tokio::spawn(async move {
            // Request 1: responds with Connection: close.
            let mut stream1 = BufReader::new(listener.accept().await.unwrap());
            assert!(read_http_request(&mut stream1).await.is_some());
            stream1
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok")
                .await
                .unwrap();

            // Request 2: responds with body exceeding limit (16 bytes > 4 byte limit).
            let mut stream2 = BufReader::new(listener.accept().await.unwrap());
            assert!(read_http_request(&mut stream2).await.is_some());
            stream2
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\n\r\n0123456789abcdef")
                .await
                .unwrap();
        });

        let pool = ConnectionPool::new(MAX_IDLE_CONNS, IDLE_TIMEOUT);
        let req1 = Request::get(format!("{BASE_URL}/close"))
            .body(Vec::new())
            .unwrap();
        let resp1 = exchange_pooled(&pool, &address, req1, 64).await.unwrap();
        assert_eq!(resp1.status(), StatusCode::OK);
        assert_eq!(pool.idle_len(), 0);

        let req2 = Request::get(format!("{BASE_URL}/big"))
            .body(Vec::new())
            .unwrap();
        assert!(exchange_pooled(&pool, &address, req2, 4).await.is_err());
        assert_eq!(pool.idle_len(), 0);
        server_task.abort();
    }

    #[tokio::test]
    async fn enforces_standard_queue_bound_and_rejects_concurrent_archive_immediately() {
        let proxy = BackendProxy::with_limits(1, 2, 4, IDLE_TIMEOUT);

        // Two standard requests can be admitted (1 active + 1 queued), 3rd gets 503.
        let s1 = proxy
            .prepare(
                Request::get(format!("{BASE_URL}/a"))
                    .body(Vec::new())
                    .unwrap(),
            )
            .expect("first standard request admitted");
        let s2 = proxy
            .prepare(
                Request::get(format!("{BASE_URL}/b"))
                    .body(Vec::new())
                    .unwrap(),
            )
            .expect("second standard request admitted");
        let s3 = proxy
            .prepare(
                Request::get(format!("{BASE_URL}/c"))
                    .body(Vec::new())
                    .unwrap(),
            )
            .err()
            .expect("third standard request rejected when queue full");
        assert_eq!(s3.status(), StatusCode::SERVICE_UNAVAILABLE);
        drop(s1);
        drop(s2);

        // Archive request stays non-blocking single-permit without queuing.
        let a1 = proxy
            .prepare(
                Request::post(format!("{BASE_URL}/windows/bundle/import"))
                    .header(header::ORIGIN, "http://tauri.localhost")
                    .body(Vec::new())
                    .unwrap(),
            )
            .expect("first archive request admitted");
        let a2 = proxy
            .prepare(
                Request::post(format!("{BASE_URL}/windows/bundle/import"))
                    .header(header::ORIGIN, "http://tauri.localhost")
                    .body(Vec::new())
                    .unwrap(),
            )
            .err()
            .expect("second concurrent archive request rejected immediately");
        assert_eq!(a2.status(), StatusCode::SERVICE_UNAVAILABLE);
        drop(a1);
    }

    #[tokio::test]
    async fn burst_benchmark_20_requests_before_and_after() {
        let address = test_address("bench");
        let mut listener = local_ipc::Listener::bind(&address).unwrap();
        let accepts = Arc::new(AtomicUsize::new(0));
        let accepts_server = Arc::clone(&accepts);

        let server_task = tokio::spawn(async move {
            while let Ok(stream) = listener.accept().await {
                accepts_server.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut stream = BufReader::new(stream);
                    while let Some((_line, headers, _body)) = read_http_request(&mut stream).await {
                        let close = headers.to_ascii_lowercase().contains("connection: close");
                        let reply: &[u8] = if close {
                            b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok"
                        } else {
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"
                        };
                        if stream.get_mut().write_all(reply).await.is_err() || close {
                            break;
                        }
                    }
                });
            }
        });

        // Baseline ("before"): 20 requests via unpooled exchange() with Connection: close.
        let before_start = Instant::now();
        let mut before_handles = Vec::with_capacity(20);
        for idx in 0..20 {
            let address = address.clone();
            before_handles.push(tokio::spawn(async move {
                let req = Request::get(format!("{BASE_URL}/bench?before={idx}"))
                    .body(Vec::new())
                    .unwrap();
                exchange(&address, req, STANDARD_LIMIT).await.unwrap()
            }));
        }
        for handle in before_handles {
            assert_eq!(handle.await.unwrap().status(), StatusCode::OK);
        }
        let before_elapsed = before_start.elapsed();
        let before_accepts = accepts.swap(0, Ordering::SeqCst);

        // After (cold pool): 20 parallel requests via BackendProxy.
        let proxy = Arc::new(BackendProxy::new());
        let after_cold_start = Instant::now();
        let mut cold_handles = Vec::with_capacity(20);
        for idx in 0..20 {
            let proxy = Arc::clone(&proxy);
            let address = address.clone();
            cold_handles.push(tokio::spawn(async move {
                let req = Request::get(format!("{BASE_URL}/bench?cold={idx}"))
                    .body(Vec::new())
                    .unwrap();
                dispatch_test(&proxy, &address, req).await
            }));
        }
        for handle in cold_handles {
            assert_eq!(handle.await.unwrap().status(), StatusCode::OK);
        }
        let after_cold_elapsed = after_cold_start.elapsed();
        let after_cold_accepts = accepts.swap(0, Ordering::SeqCst);

        // After (warm pool): 2nd 20-request burst reuses pooled keep-alive connections.
        let after_warm_start = Instant::now();
        let mut warm_handles = Vec::with_capacity(20);
        for idx in 0..20 {
            let proxy = Arc::clone(&proxy);
            let address = address.clone();
            warm_handles.push(tokio::spawn(async move {
                let req = Request::get(format!("{BASE_URL}/bench?warm={idx}"))
                    .body(Vec::new())
                    .unwrap();
                dispatch_test(&proxy, &address, req).await
            }));
        }
        for handle in warm_handles {
            assert_eq!(handle.await.unwrap().status(), StatusCode::OK);
        }
        let after_warm_elapsed = after_warm_start.elapsed();
        let after_warm_accepts = accepts.swap(0, Ordering::SeqCst);

        eprintln!(
            "20-request burst benchmark: before={before_elapsed:?} ({before_accepts} accepts), \
             after_cold={after_cold_elapsed:?} ({after_cold_accepts} accepts), \
             after_warm={after_warm_elapsed:?} ({after_warm_accepts} accepts)"
        );

        assert_eq!(before_accepts, 20);
        assert!(after_cold_accepts <= STANDARD_ACTIVE_PERMITS);
        assert!(
            after_warm_accepts <= STANDARD_ACTIVE_PERMITS,
            "warm burst should reuse pooled connections, got {after_warm_accepts} new accepts"
        );
        assert!(
            after_warm_accepts < before_accepts,
            "warm burst accepts ({after_warm_accepts}) should be fewer than unpooled ({before_accepts})"
        );
        server_task.abort();
    }
}
