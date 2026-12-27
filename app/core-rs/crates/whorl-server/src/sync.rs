//! Separate, opt-in storage service for opaque `.whorl` envelopes.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Path as RoutePath, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use http_body_util::BodyExt as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::Semaphore;
use tokio_util::io::ReaderStream;
use zeroize::Zeroizing;

use crate::bundle_crypto::{MAX_BUNDLE_BYTES, MAX_BUNDLE_HEADER_BYTES, parse_header_prefix};

pub const PARENT_HEADER: &str = "x-whorl-parent";

#[derive(Clone)]
struct SyncState {
    root: PathBuf,
    token: Arc<Zeroizing<String>>,
    uploads: Arc<Semaphore>,
}

/// Immutable encrypted revision. Multiple heads represent concurrent changes.
#[derive(Debug, Serialize, Deserialize)]
pub struct Revision {
    pub id: String,
    pub parent: Option<String>,
    pub bytes: u64,
    pub created_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Revisions {
    pub revisions: Vec<Revision>,
    pub heads: Vec<String>,
}

#[derive(Deserialize)]
struct PushQuery {
    parent: Option<String>,
}

type SyncError = (StatusCode, &'static str);

/// Start only on loopback. Put an HTTPS reverse proxy in front for remote clients.
pub async fn serve(addr: SocketAddr, root: PathBuf, token: String) -> std::io::Result<()> {
    if !addr.ip().is_loopback() || !valid_token(&token) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "同步服务需要回环地址和至少 32 字符的独立访问令牌",
        ));
    }
    tokio::fs::create_dir_all(&root).await?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("Whorl 同步服务监听 http://{}", listener.local_addr()?);
    axum::serve(listener, router(root, token)).await
}

#[must_use]
pub fn valid_token(token: &str) -> bool {
    (32..=512).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

fn router(root: PathBuf, token: String) -> Router {
    let state = SyncState {
        root,
        token: Arc::new(Zeroizing::new(token)),
        uploads: Arc::new(Semaphore::new(4)),
    };
    Router::new()
        .route(
            "/v1/collections/{collection}/versions",
            get(list).post(push),
        )
        .route("/v1/collections/{collection}/versions/{version}", get(pull))
        .layer(middleware::from_fn_with_state(state.clone(), authorize))
        .with_state(state)
}

async fn authorize(State(state): State<SyncState>, req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if token.is_some_and(|token| crate::api_key_matches(&state.token, token)) {
        return next.run(req).await;
    }
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
    )
        .into_response()
}

#[must_use]
pub fn valid_collection(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[must_use]
pub fn valid_revision(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn revision_hasher(parent: Option<&str>) -> Sha256 {
    let mut hash = Sha256::new();
    hash.update(parent.unwrap_or_default().as_bytes());
    hash.update(b"\0");
    hash
}

/// Compute the revision ID for encrypted bytes and their optional parent.
pub fn revision_id(
    parent: Option<&str>,
    ciphertext: &mut impl std::io::Read,
) -> std::io::Result<String> {
    let mut hash = revision_hasher(parent);
    std::io::copy(ciphertext, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn collection_dir(state: &SyncState, collection: &str) -> Result<PathBuf, SyncError> {
    if !valid_collection(collection) {
        return Err((StatusCode::BAD_REQUEST, "无效的同步集合名称"));
    }
    // Prefix even valid identifiers to avoid Windows reserved device names.
    Ok(state.root.join(format!("collection-{collection}")))
}

fn version_filename(version: &str, parent: Option<&str>) -> String {
    parent.map_or_else(
        || format!("{version}.whorl"),
        |parent| format!("{version}~{parent}.whorl"),
    )
}

fn parse_version_filename(name: &str) -> Option<(&str, Option<&str>)> {
    let stem = name.strip_suffix(".whorl")?;
    if let Some((revision, parent)) = stem.split_once('~') {
        (valid_revision(revision) && valid_revision(parent)).then_some((revision, Some(parent)))
    } else {
        valid_revision(stem).then_some((stem, None))
    }
}

fn storage_error(e: std::io::Error) -> SyncError {
    tracing::error!(error = %e, "同步存储操作失败");
    (StatusCode::INTERNAL_SERVER_ERROR, "同步存储操作失败")
}

async fn open_dir(dir: &Path) -> Result<Option<tokio::fs::ReadDir>, SyncError> {
    match tokio::fs::read_dir(dir).await {
        Ok(entries) => Ok(Some(entries)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(storage_error(e)),
    }
}

async fn version_path(dir: &Path, id: &str) -> Result<(PathBuf, Option<String>), SyncError> {
    if !valid_revision(id) {
        return Err((StatusCode::BAD_REQUEST, "无效的同步版本 ID"));
    }
    if let Some(mut entries) = open_dir(dir).await? {
        while let Some(entry) = entries.next_entry().await.map_err(storage_error)? {
            let filename = entry.file_name();
            if let Some((version, parent)) = filename.to_str().and_then(parse_version_filename)
                && version == id
                && entry.file_type().await.map_err(storage_error)?.is_file()
            {
                return Ok((entry.path(), parent.map(str::to_owned)));
            }
        }
    }
    Err((StatusCode::NOT_FOUND, "同步版本不存在"))
}

fn revision(id: &str, parent: Option<&str>, metadata: &std::fs::Metadata) -> Revision {
    let created_ms = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        .unwrap_or_default();
    Revision {
        id: id.to_owned(),
        parent: parent.map(str::to_owned),
        bytes: metadata.len(),
        created_ms,
    }
}

async fn list(
    State(state): State<SyncState>,
    RoutePath(collection): RoutePath<String>,
) -> Result<Json<Revisions>, SyncError> {
    let mut revisions = Vec::new();
    if let Some(mut entries) = open_dir(&collection_dir(&state, &collection)?).await? {
        while let Some(entry) = entries.next_entry().await.map_err(storage_error)? {
            let filename = entry.file_name();
            let Some((id, parent)) = filename.to_str().and_then(parse_version_filename) else {
                continue;
            };
            let metadata = entry.metadata().await.map_err(storage_error)?;
            if metadata.is_file() {
                revisions.push(revision(id, parent, &metadata));
            }
        }
    }
    revisions.sort_unstable_by(|a, b| (b.created_ms, &b.id).cmp(&(a.created_ms, &a.id)));
    let parents: HashSet<_> = revisions
        .iter()
        .filter_map(|r| r.parent.as_deref())
        .collect();
    let heads = revisions
        .iter()
        .filter(|r| !parents.contains(r.id.as_str()))
        .map(|r| r.id.clone())
        .collect();
    Ok(Json(Revisions { revisions, heads }))
}

async fn push(
    State(state): State<SyncState>,
    RoutePath(collection): RoutePath<String>,
    Query(query): Query<PushQuery>,
    mut body: Body,
) -> Result<(StatusCode, Json<Revision>), SyncError> {
    let dir = collection_dir(&state, &collection)?;
    let parent = query.parent.as_deref();
    if let Some(parent) = parent {
        version_path(&dir, parent).await?;
    }
    let _permit = state
        .uploads
        .try_acquire()
        .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "同步上传繁忙"))?;
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(storage_error)?;
    let temporary = tempfile::NamedTempFile::new_in(&dir).map_err(storage_error)?;
    let (file, temporary) = temporary.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let mut hash = revision_hasher(parent);
    let mut size = 0usize;
    let mut prefix = Vec::with_capacity(MAX_BUNDLE_HEADER_BYTES);
    while let Some(frame) = tokio::time::timeout(Duration::from_secs(30), body.frame())
        .await
        .map_err(|_| (StatusCode::REQUEST_TIMEOUT, "同步上传超时"))?
    {
        let frame = frame.map_err(|_| (StatusCode::BAD_REQUEST, "同步上传中断"))?;
        let Ok(chunk) = frame.into_data() else {
            continue;
        };
        size = size.saturating_add(chunk.len());
        if size > MAX_BUNDLE_BYTES {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "加密包超过 512 MiB"));
        }
        prefix.extend_from_slice(&chunk[..chunk.len().min(MAX_BUNDLE_HEADER_BYTES - prefix.len())]);
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(storage_error)?;
    }
    parse_header_prefix(&prefix, size).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            "需要完整且格式有效的 .whorl 加密包",
        )
    })?;
    file.flush().await.map_err(storage_error)?;
    file.sync_all().await.map_err(storage_error)?;
    drop(file);

    let id = format!("{:x}", hash.finalize());
    let target = dir.join(version_filename(&id, parent));
    let status = match temporary.persist_noclobber(&target) {
        Ok(()) => StatusCode::CREATED,
        Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => StatusCode::OK,
        Err(err) => return Err(storage_error(err.error)),
    };
    let metadata = tokio::fs::metadata(target).await.map_err(storage_error)?;
    Ok((status, Json(revision(&id, parent, &metadata))))
}

async fn pull(
    State(state): State<SyncState>,
    RoutePath((collection, id)): RoutePath<(String, String)>,
) -> Result<Response, SyncError> {
    let (path, parent) = version_path(&collection_dir(&state, &collection)?, &id).await?;
    let file = tokio::fs::File::open(path).await.map_err(storage_error)?;
    let size = file.metadata().await.map_err(storage_error)?.len();
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
            (header::CONTENT_LENGTH, size.to_string()),
            (
                header::HeaderName::from_static(PARENT_HEADER),
                parent.unwrap_or_default(),
            ),
        ],
        Body::from_stream(ReaderStream::new(file)),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use tower::ServiceExt as _;

    const TOKEN: &str = "test-only-token-for-ciphertext-sync-0001";
    const COLLECTION: &str = "/v1/collections/work/versions";
    const PASSPHRASE: &str = "test-only-archive-passphrase";

    async fn request(
        app: &Router,
        method: &str,
        url: &str,
        body: Vec<u8>,
        authorized: bool,
    ) -> Response {
        let mut builder = Request::builder().method(method).uri(url);
        if authorized {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
        }
        app.clone()
            .oneshot(builder.body(Body::from(body)).unwrap())
            .await
            .unwrap()
    }

    async fn decode<T: serde::de::DeserializeOwned>(response: Response) -> T {
        serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn keeps_immutable_versions_and_concurrent_heads() {
        let root = tempfile::tempdir().unwrap();
        let app = router(root.path().into(), TOKEN.to_owned());
        let initial = crate::bundle_crypto::encrypt_bundle(b"before", PASSPHRASE).unwrap();
        let left_bundle = crate::bundle_crypto::encrypt_bundle(b"left", PASSPHRASE).unwrap();
        let right_bundle = crate::bundle_crypto::encrypt_bundle(b"right", PASSPHRASE).unwrap();

        let denied = request(&app, "POST", COLLECTION, initial.clone(), false).await;
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        let plain = request(&app, "POST", COLLECTION, b"plaintext".to_vec(), true).await;
        assert_eq!(plain.status(), StatusCode::BAD_REQUEST);

        let created = request(&app, "POST", COLLECTION, initial.clone(), true).await;
        assert_eq!(created.status(), StatusCode::CREATED);
        let initial_revision: Revision = decode(created).await;
        let retry = request(&app, "POST", COLLECTION, initial.clone(), true).await;
        assert_eq!(retry.status(), StatusCode::OK);
        assert_eq!(decode::<Revision>(retry).await.id, initial_revision.id);

        let branch = format!("{COLLECTION}?parent={}", initial_revision.id);
        let (left, right) = tokio::join!(
            request(&app, "POST", &branch, left_bundle, true),
            request(&app, "POST", &branch, right_bundle, true),
        );
        assert_eq!(left.status(), StatusCode::CREATED);
        assert_eq!(right.status(), StatusCode::CREATED);
        let left: Revision = decode(left).await;
        let right: Revision = decode(right).await;

        let versions = request(&app, "GET", COLLECTION, vec![], true).await;
        let versions: Revisions = decode(versions).await;
        assert_eq!(versions.revisions.len(), 3);
        assert_eq!(versions.heads.len(), 2);
        assert!(versions.heads.contains(&left.id) && versions.heads.contains(&right.id));
        assert!(!versions.heads.contains(&initial_revision.id));

        let old_url = format!("{COLLECTION}/{}", initial_revision.id);
        let old = request(&app, "GET", &old_url, vec![], true).await;
        assert_eq!(old.status(), StatusCode::OK);
        let ciphertext = to_bytes(old.into_body(), MAX_BUNDLE_BYTES).await.unwrap();
        assert_eq!(ciphertext.as_ref(), initial);
        assert_eq!(
            crate::bundle_crypto::decrypt_bundle(&ciphertext, PASSPHRASE).unwrap(),
            b"before"
        );
    }
}
