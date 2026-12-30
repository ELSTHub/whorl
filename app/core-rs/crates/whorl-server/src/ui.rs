//! `serve --ui` 静态托管（Go `server.go` 的 `Handler()` 静态分支 + `serveUIFile`）。
//!
//! 鉴权边界：**静态站点免鉴权**。auth 只拦 API —— 否则浏览器打开 `/index.html`
//! 就被 401，整个界面白屏，而 HTML/CSS/JS 本身不含任何秘密。
//!
//! 三条语义照抄 Go：
//! 1. API 优先（含 `/health` 与 `/openapi.json`），其余全部当静态资源。
//! 2. 存在的文件直接给；目录给目录下的 `index.html`；其余回根 `index.html`
//!    （SPA history 路由）。
//! 3. **不把 `/index.html` 301 到 `./`** —— 桌面壳与 e2e 直接打 `/index.html`
//!    时会拿到一个没有体的跳转。

use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// API 前缀（Go `isAPIPath`）。
///
/// 前缀匹配是有意的：`/apiKey/reset` 靠 `/apiKey` 覆盖，`/windows/{id}/bundle/export`
/// 靠 `/windows` 覆盖。**新增顶层端点时必须同步这个列表**，否则 `--ui` 模式下
/// 请求会拿到 `index.html`，前端 `r.json()` 当场炸。
const API_PREFIXES: &[&str] = &[
    "/windows",
    "/templates",
    "/proxies",
    "/groups",
    "/kernel",
    "/settings",
    "/export",
    "/import",
    "/apiKey",
    "/sync",
    "/network",
    "/extensions",
    "/accounts",
    "/scripts",
    "/runs",
    // 单机版的本地等价物：工作空间/角色、更新检查、Agent 接口、邮件
    "/workspaces",
    "/updates",
    "/agent",
    "/mail",
    // 内嵌 MCP Streamable HTTP 端点（与主 API 同样走 Host → CORS → Bearer 鉴权）。
    "/mcp",
];

/// 判定一个路径是不是 API（需要鉴权、不能被 SPA fallback 吞掉）。
#[must_use]
pub fn is_api_path(p: &str) -> bool {
    API_PREFIXES.iter().any(|pre| p.starts_with(pre))
}

/// 扩展名 → Content-Type。静态 UI 只用到这几种；未知一律 `application/octet-stream`。
fn content_type_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// 词法清理：消解 `.` / `..`，**绝不**让结果逃出根（Go `path.Clean("/" + p)`）。
fn safe_join(root: &Path, url_path: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for seg in url_path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                // 逃出根就拒绝，而不是回退到根（`..` 指向根之外没有意义）。
                if out == root {
                    return None;
                }
                out.pop();
            }
            s => {
                // Windows 上 `C:` / `\` 之类也要挡住。
                if s.contains(':') || s.contains('\\') || s.contains('\0') {
                    return None;
                }
                out.push(s);
            }
        }
    }
    // 二次校验：结果必须在 root 之下。
    if !out.starts_with(root) {
        return None;
    }
    // 规范化后再比一次，挡住符号链接以外的词法逃逸。
    let mut depth = 0i32;
    for c in out.strip_prefix(root).ok()?.components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => depth -= 1,
            Component::CurDir => {}
            _ => return None,
        }
        if depth < 0 {
            return None;
        }
    }
    Some(out)
}

/// 静态资源缓存策略：
/// - `/assets/` 目录下的非 HTML 静态资源（构建指纹命名的 js/css/svg/woff2/png 等）：
///   `public, max-age=31536000, immutable`；
/// - `.html`（含 `index.html` 与 SPA fallback）以及其它静态文件：`no-cache`。
fn cache_control_for(path: &Path) -> &'static str {
    let in_assets = path
        .components()
        .any(|c| matches!(c, Component::Normal(seg) if seg == "assets"));
    if !in_assets {
        return "no-cache";
    }
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "html" || ext == "htm" {
        "no-cache"
    } else {
        "public, max-age=31536000, immutable"
    }
}

/// 静态 HTML 响应的 CSP：限制 `connect-src` 仅允许同源与本机回环，防止被恶意参数外泄凭据。
const HTML_CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self' http://127.0.0.1:* http://localhost:*; object-src 'none'; base-uri 'self'; frame-ancestors 'none'";

/// 输出一个静态文件（不存在 → 404）。绕开 `ServeFile` 的 `/index.html` 301 行为。
async fn serve_file(path: &Path) -> Response {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return (StatusCode::NOT_FOUND, "404 page not found\n").into_response();
    };
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let content_type = content_type_of(&name);
    let mut resp = Response::new(Body::from(bytes));
    let headers = resp.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control_for(path)),
    );
    if content_type.starts_with("text/html") {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(HTML_CONTENT_SECURITY_POLICY),
        );
    }
    resp
}

/// 静态 handler：存在则直给，目录给 `index.html`，其余 SPA fallback 回根 `index.html`。
pub async fn serve_static(ui_dir: &str, url_path: &str) -> Response {
    let root = Path::new(ui_dir);
    let Some(candidate) = safe_join(root, url_path) else {
        // 路径穿越 / 非法段：一律按未知路径走 SPA fallback，不泄露目录结构。
        return serve_file(&root.join("index.html")).await;
    };

    match tokio::fs::metadata(&candidate).await {
        Ok(meta) if meta.is_file() => serve_file(&candidate).await,
        Ok(meta) if meta.is_dir() => {
            let idx = candidate.join("index.html");
            if tokio::fs::metadata(&idx).await.is_ok() {
                serve_file(&idx).await
            } else {
                serve_file(&root.join("index.html")).await
            }
        }
        _ => serve_file(&root.join("index.html")).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_prefixes_match_go() {
        for p in [
            "/windows",
            "/windows/win_1/args",
            "/proxies",
            "/apiKey/reset",
            "/workspaces/current",
            "/agent/execute",
            "/mail/inbox",
            "/updates",
        ] {
            assert!(is_api_path(p), "{p} 应判为 API");
        }
        for p in ["/", "/index.html", "/assets/app.js", "/favicon.ico", "/app"] {
            assert!(!is_api_path(p), "{p} 不应判为 API");
        }
    }

    #[test]
    fn safe_join_blocks_traversal() {
        let root = Path::new("/srv/ui");
        assert_eq!(
            safe_join(root, "/assets/app.js"),
            Some(PathBuf::from("/srv/ui/assets/app.js"))
        );
        assert_eq!(safe_join(root, "/"), Some(PathBuf::from("/srv/ui")));
        // `..` 逃出根必须拒绝，而不是回退到根。
        assert_eq!(safe_join(root, "/../../etc/passwd"), None);
        assert_eq!(safe_join(root, "/a/../../etc/passwd"), None);
        // Windows 盘符与反斜杠
        assert_eq!(safe_join(root, "/C:/Windows"), None);
        assert_eq!(safe_join(root, "/a\\b"), None);
    }

    #[test]
    fn content_types_cover_ui_assets() {
        assert_eq!(content_type_of("index.html"), "text/html; charset=utf-8");
        assert_eq!(content_type_of("app.js"), "text/javascript; charset=utf-8");
        assert_eq!(content_type_of("a.css"), "text/css; charset=utf-8");
        assert_eq!(content_type_of("x.woff2"), "font/woff2");
        assert_eq!(content_type_of("noext"), "application/octet-stream");
    }

    #[tokio::test]
    async fn serves_file_then_spa_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("index.html"), b"<html>root</html>").unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/app.js"), b"console.log(1)").unwrap();

        // 存在的文件直给。
        let r = serve_static(root.to_str().unwrap(), "/assets/app.js").await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(
            r.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/javascript; charset=utf-8"
        );

        // 根路径 → index.html（不 301）。
        let r = serve_static(root.to_str().unwrap(), "/").await;
        assert_eq!(r.status(), StatusCode::OK);

        // 未知路径 → SPA fallback 回根 index.html。
        let r = serve_static(root.to_str().unwrap(), "/windows/whatever").await;
        assert_eq!(r.status(), StatusCode::OK);
        let body = axum::body::to_bytes(r.into_body(), 4096).await.unwrap();
        assert_eq!(&body[..], b"<html>root</html>");

        // 穿越 → 也走 fallback，不给 404 泄露、不给目录外文件。
        let r = serve_static(root.to_str().unwrap(), "/../../etc/passwd").await;
        let body = axum::body::to_bytes(r.into_body(), 4096).await.unwrap();
        assert_eq!(&body[..], b"<html>root</html>");
    }

    #[test]
    fn cache_control_rules_match_asset_types() {
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/assets/app-8f3a2b.js")),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/assets/style-123.css")),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/assets/logo.svg")),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/assets/font.woff2")),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/assets/icon.png")),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/assets/inner/page.html")),
            "no-cache"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/index.html")),
            "no-cache"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/favicon.ico")),
            "no-cache"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/manifest.json")),
            "no-cache"
        );
        assert_eq!(
            cache_control_for(Path::new("/srv/ui/assetss/app.js")),
            "no-cache"
        );
    }

    #[tokio::test]
    async fn cache_control_headers_are_sent_on_static_and_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("index.html"), b"<html>root</html>").unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/app-abc123.js"), b"console.log(1)").unwrap();
        std::fs::write(root.join("assets/app.css"), b"body{}").unwrap();
        std::fs::write(root.join("favicon.ico"), b"ico").unwrap();

        let immutable = "public, max-age=31536000, immutable";
        for url in ["/assets/app-abc123.js", "/assets/app.css"] {
            let r = serve_static(root.to_str().unwrap(), url).await;
            assert_eq!(r.status(), StatusCode::OK);
            assert_eq!(
                r.headers().get(header::CACHE_CONTROL).unwrap(),
                immutable,
                "{url} 应带 immutable 缓存头"
            );
        }

        for url in [
            "/",
            "/index.html",
            "/favicon.ico",
            "/settings/anything",
            "/assets/nonexistent.js.map.deep/path",
        ] {
            let r = serve_static(root.to_str().unwrap(), url).await;
            assert_eq!(r.status(), StatusCode::OK);
            assert_eq!(
                r.headers().get(header::CACHE_CONTROL).unwrap(),
                "no-cache",
                "{url} 应为 no-cache"
            );
        }

        // 直接调 serve_file 验证 404 不误带缓存头。
        let r = serve_file(&root.join("missing.js")).await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
        assert!(r.headers().get(header::CACHE_CONTROL).is_none());
    }

    #[tokio::test]
    async fn missing_index_is_404() {
        let dir = tempfile::tempdir().unwrap();
        let r = serve_static(dir.path().to_str().unwrap(), "/nope").await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn html_responses_include_restrictive_csp_header() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("index.html"), b"<html>root</html>").unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/app.js"), b"console.log(1)").unwrap();
        std::fs::write(root.join("assets/app.css"), b"body{}").unwrap();

        for url in ["/", "/index.html", "/settings/security"] {
            let r = serve_static(root.to_str().unwrap(), url).await;
            assert_eq!(r.status(), StatusCode::OK);
            let csp = r
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .expect("HTML 响应应携带 Content-Security-Policy")
                .to_str()
                .unwrap();
            assert_eq!(csp, HTML_CONTENT_SECURITY_POLICY);
            assert!(csp.contains("connect-src 'self' http://127.0.0.1:* http://localhost:*"));
            assert!(csp.contains("default-src 'self'"));
            assert!(csp.contains("frame-ancestors 'none'"));
        }

        for url in ["/assets/app.js", "/assets/app.css"] {
            let r = serve_static(root.to_str().unwrap(), url).await;
            assert_eq!(r.status(), StatusCode::OK);
            assert!(
                r.headers().get(header::CONTENT_SECURITY_POLICY).is_none(),
                "{url} 非 HTML 静态资源不应附带 HTML CSP 头"
            );
        }

        let r = serve_file(&root.join("missing.html")).await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
        assert!(r.headers().get(header::CONTENT_SECURITY_POLICY).is_none());
    }
}
