//! 服务状态、配置与三层中间件（CORS → Bearer 鉴权 → 作用域/角色）。

use std::sync::{Arc, RwLock};

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use whorl_model::workspace::role;
use whorl_model::{has_permission, in_workspace, valid_role, workspace_of};
use whorl_store::{KEY_PREFIX, KEY_PREFIX_LEGACY, Store};

use crate::error::{AppError, codes};
use crate::runtime::{InjectionLostList, LauncherRuntime, VerifyLocks, WindowRuntime, record_of};
use crate::util::query_get;

/// 服务配置（Go `server.Config` 的本轮子集）。
#[derive(Clone)]
pub struct Config {
    /// 数据目录上的加密存储。
    pub store: Store,
    /// 构造时生效的 api-key（`POST /apiKey/reset` 会改写运行期的当前值）。
    pub api_key: String,
    /// 本机内核可执行文件路径（`GET /health`、`/settings` 回显用）。
    pub kernel_path: String,
    /// 是否接受 `X-Role` 头（演示矩阵）；环境变量 `WHORL_ALLOW_ROLE_HEADER` 亦可打开。
    pub allow_role_header: bool,
    /// 监听地址；只允许回环地址。默认 `127.0.0.1:52800`。
    pub addr: String,
    /// 运行时实现。`None`（[`Config::new`] 的默认）→ [`LauncherRuntime`]；
    /// 显式 `Some(Arc::new(NoopRuntime))` 得到不接运行时的桩。
    pub runtime: Option<Arc<dyn WindowRuntime>>,
    /// 启动时无法重新接管注入的存量窗口（Go `Config.InjectionLost`）。
    pub injection_lost: Vec<crate::runtime::InjectionLost>,
    /// 静态站点目录（`serve --ui`）；空 = 不托管静态资源。
    ///
    /// 非空时，非 API 路径全部交给免鉴权的静态 handler（存在则直给、目录给
    /// `index.html`、其余 SPA fallback 回 `index.html`），API 优先。
    pub ui_dir: String,
    /// 允许跨源读取响应的精确 Origin 白名单（含 scheme 与端口）。默认空 =
    /// 同源策略：不发 `Access-Control-Allow-Origin`。`*` 永不作为通配符。
    pub allowed_origins: Vec<String>,
    /// 显式打开 CDP 调试端口（验收/排障/RPA）；生产默认 false（零 CDP）。
    pub debug_cdp: bool,
}

impl Config {
    /// 以 store + api_key 起一份默认配置。
    pub fn new(store: Store, api_key: impl Into<String>) -> Self {
        Self {
            store,
            api_key: api_key.into(),
            kernel_path: String::new(),
            allow_role_header: false,
            addr: "127.0.0.1:52800".to_string(),
            runtime: None,
            injection_lost: Vec::new(),
            ui_dir: String::new(),
            allowed_origins: Vec::new(),
            debug_cdp: false,
        }
    }
}

/// 进程内共享状态。
pub struct App {
    pub store: Store,
    pub kernel_path: String,
    pub allow_role_header: bool,
    pub addr: String,
    /// 当前生效的 key（reset 会改写）。
    api_key: RwLock<String>,
    runtime: Arc<dyn WindowRuntime>,
    inject_lost: InjectionLostList,
    verify_locks: VerifyLocks,
    /// 静态站点目录（`serve --ui`）；空 = 不托管。
    pub ui_dir: String,
    /// CORS 精确 Origin 白名单；空 = 不发 ACAO。
    pub allowed_origins: std::collections::HashSet<String>,
    /// 显式打开 CDP 调试端口。
    pub debug_cdp: bool,
    /// 多窗口同步运行时控制器（1 主 N 从，`/sync/start|stop|status`）。
    pub sync_ctrl: Arc<crate::sync_ctrl::SyncController>,
}

/// 一次请求解析出来的身份上下文（Go `requestScope`）。
#[derive(Debug, Clone)]
pub struct RequestScope {
    pub workspace: String,
    pub role: String,
    pub role_source: String,
}

impl Default for RequestScope {
    fn default() -> Self {
        Self {
            workspace: whorl_model::WORKSPACE_DEFAULT_ID.to_string(),
            role: role::OWNER.to_string(),
            role_source: "default".to_string(),
        }
    }
}

impl RequestScope {
    /// Go `requestScope.can`：角色是否拥有权限点（空 perm = 读，恒 true）。
    pub fn can(&self, perm: &str) -> bool {
        has_permission(&self.role, perm)
    }
}

/// 取请求的作用域（中间件一定已放好；缺失时退回 default/owner/default）。
pub fn scope_of(req: &Request) -> RequestScope {
    req.extensions()
        .get::<RequestScope>()
        .cloned()
        .unwrap_or_default()
}

/// 全部权限点（顺序同 Go `allPerms`，即 `whorl_model::workspace::PERMISSIONS`）。
pub const ALL_PERMS: [&str; 9] = whorl_model::workspace::PERMISSIONS;

impl App {
    /// 由配置构造共享状态（Go `server.New`）。
    #[must_use]
    pub fn new(cfg: Config) -> Self {
        let runtime: Arc<dyn WindowRuntime> = cfg.runtime.unwrap_or_else(|| {
            Arc::new(LauncherRuntime::new(
                cfg.store.home(),
                &cfg.kernel_path,
                cfg.store.clone(),
            ))
        });
        Self {
            runtime,
            inject_lost: InjectionLostList::new(cfg.injection_lost),
            verify_locks: VerifyLocks::default(),
            store: cfg.store,
            kernel_path: cfg.kernel_path,
            allow_role_header: cfg.allow_role_header,
            addr: cfg.addr,
            api_key: RwLock::new(cfg.api_key),
            ui_dir: cfg.ui_dir,
            allowed_origins: cfg
                .allowed_origins
                .into_iter()
                .map(|o| o.trim().to_string())
                .filter(|o| !o.is_empty() && o != "*")
                .collect(),
            debug_cdp: cfg.debug_cdp,
            sync_ctrl: Arc::new(crate::sync_ctrl::SyncController::new()),
        }
    }

    /// 生效的运行时实现（默认 [`LauncherRuntime`]）。
    #[must_use]
    pub fn runtime(&self) -> &Arc<dyn WindowRuntime> {
        &self.runtime
    }

    /// 某窗口的 verify 互斥表（Go `Server.verifyLocks`）。
    #[must_use]
    pub fn verify_locks(&self) -> &VerifyLocks {
        &self.verify_locks
    }

    /// 追加"注入链无法恢复"的窗口（Go `SetInjectionLost`）。
    pub fn set_injection_lost(&self, list: Vec<crate::runtime::InjectionLost>) {
        self.inject_lost.append(list);
    }

    /// 某窗口是否"内核在跑、注入链已断"：内存清单 或 `runtime.json` 的 `injectionLost`。
    #[must_use]
    pub fn injection_lost(&self, window_id: &str) -> bool {
        if self.inject_lost.contains(window_id) {
            return true;
        }
        record_of(self, window_id).is_some_and(|r| r.injection_lost)
    }

    /// 某窗口在 `runtime.json` 里的记录是否指向存活进程（不读写内存 Session）。
    #[must_use]
    pub fn record_alive(&self, window_id: &str) -> bool {
        record_of(self, window_id).is_some_and(|r| whorl_launcher::runtime::pid_alive(r.pid))
    }

    /// 当前生效的 api-key。
    pub fn current_key(&self) -> String {
        self.api_key.read().map(|g| g.clone()).unwrap_or_default()
    }

    /// 改写当前生效的 api-key（`POST /apiKey/reset`）。
    pub fn set_key(&self, k: &str) {
        if let Ok(mut g) = self.api_key.write() {
            *g = k.to_string();
        }
    }

    /// 数据目录（≡ Go `Manager.Home`）。
    pub fn home(&self) -> &std::path::Path {
        self.store.home()
    }

    /// `X-Role` 演示矩阵是否打开：显式配置 > 环境变量 > 关闭。
    pub fn role_header_enabled(&self) -> bool {
        if self.allow_role_header {
            return true;
        }
        role_header_env_enabled(std::env::var("WHORL_ALLOW_ROLE_HEADER").ok().as_deref())
    }

    /// Go `handleQuota` 的权限检查：不通过时返回 403 `forbidden`。
    pub fn gate(&self, sc: &RequestScope, perm: &str) -> Result<(), AppError> {
        if sc.can(perm) {
            return Ok(());
        }
        Err(AppError::forbidden(format!(
            "角色 {:?} 没有 {} 权限（用 X-Role 头模拟角色）",
            sc.role, perm
        )))
    }

    /// Go `quotaExceeded`：403 + `quota_exceeded` + 原版文案 + 顶层 `quota`。
    pub fn quota_exceeded(&self, ws: &str) -> AppError {
        let mut e = AppError::new(
            StatusCode::FORBIDDEN,
            codes::QUOTA_EXCEEDED,
            whorl_model::QUOTA_EXCEEDED_MESSAGE,
        );
        if !ws.is_empty() {
            e = e.with("quota", crate::util::val(&self.store.quota_of(ws)));
        }
        e
    }
}

/// `WHORL_ALLOW_ROLE_HEADER` 的取值口径：只认 `1` / `true` / `yes` / `on`（忽略大小写与首尾空白）。
#[must_use]
pub fn role_header_env_enabled(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

/// 共享句柄。
pub type SharedApp = Arc<App>;

/// Go `apiKeyMatches`：按主体比对，兼容 `whorl_` / `whorl_` 两种前缀。
pub fn api_key_matches(cur: &str, tok: &str) -> bool {
    if tok == cur {
        return true;
    }
    if let Some(cb) = cur.strip_prefix(KEY_PREFIX) {
        if let Some(tb) = tok.strip_prefix(KEY_PREFIX_LEGACY) {
            return tb == cb;
        }
        return false;
    }
    if let Some(cb) = cur.strip_prefix(KEY_PREFIX_LEGACY)
        && let Some(tb) = tok.strip_prefix(KEY_PREFIX)
    {
        return tb == cb;
    }
    false
}

// ---- 中间件 ----

const EXPOSE_HEADERS: &str = "Content-Disposition, Content-Type, X-Whorl-Types, X-Whorl-Skipped, \
X-Whorl-Note, X-Whorl-Files, X-Whorl-Dirs, X-Whorl-Bytes, X-Whorl-Symlinks-Skipped";

/// 写默认（同源）响应头：不发 `Access-Control-Allow-Origin`，也不广告 `X-Role`。
/// OPTIONS 仍返回 204。
pub(crate) fn set_cors_headers(resp: &mut Response) {
    let h = resp.headers_mut();
    h.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET,POST,PUT,DELETE,OPTIONS"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Authorization,Content-Type,X-Workspace"),
    );
    h.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static(EXPOSE_HEADERS),
    );
    h.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
}

/// 请求 `Origin` 命中精确白名单时回显该 Origin（绝不回显 `*`）。
pub(crate) fn apply_cors_origin(
    resp: &mut Response,
    allowed: &std::collections::HashSet<String>,
    origin: Option<&str>,
) {
    set_cors_headers(resp);
    if let Some(origin) = origin
        && allowed.contains(origin)
        && let Ok(v) = HeaderValue::from_str(origin)
    {
        let h = resp.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        h.insert(
            header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
        h.append(header::VARY, HeaderValue::from_static("Origin"));
    }
}

/// CORS：默认同源，仅精确白名单内的 Origin 可获得跨源读取响应。OPTIONS 一律 204。
pub async fn cors_mw(State(app): State<SharedApp>, req: Request, next: Next) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        apply_cors_origin(&mut resp, &app.allowed_origins, origin.as_deref());
        return resp;
    }
    let mut resp = next.run(req).await;
    apply_cors_origin(&mut resp, &app.allowed_origins, origin.as_deref());
    resp
}

/// Bearer 鉴权：`/health` 与 `/openapi.json` 刻意免鉴权。
pub async fn auth_mw(State(app): State<SharedApp>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if path == "/health" || path == "/openapi.json" {
        return next.run(req).await;
    }
    let header_tok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("")
        .trim()
        .to_string();
    let tok = if header_tok.is_empty() {
        query_get(req.uri().query().unwrap_or(""), "api_key")
    } else {
        header_tok
    };
    let cur = app.current_key();
    if !cur.is_empty() && !api_key_matches(&cur, &tok) {
        return AppError::new(
            StatusCode::UNAUTHORIZED,
            codes::UNAUTHORIZED,
            "缺少或错误的 Bearer api-key",
        )
        .into_response();
    }
    next.run(req).await
}

fn is_write_method(m: &Method) -> bool {
    !matches!(*m, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Go `isReadOnlyPath`：看着像写、其实是查询的端点。
pub fn is_read_only_path(p: &str) -> bool {
    p.ends_with("/check")
        || p.ends_with("/verify")
        || p.ends_with("/args")
        || p == "/updates/check"
        || p == "/agent/execute"
        || p == "/mail/extract-code"
        || p == "/export"
        || p == "/mail/inbox"
}

/// Go `nonIDWindowSegments`：`/windows/<seg>` 里不是窗口 id 的那一段。
const NON_ID_WINDOW_SEGMENTS: [&str; 2] = ["batch-create", "stop-all"];

/// Go `guardScopedPath`：路径上的资源必须属于当前工作空间，否则按不存在处理（404）。
fn guard_scoped_path(app: &App, path: &str, ws: &str) -> Result<(), AppError> {
    let trimmed = path.trim_matches('/');
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() < 2 {
        return Ok(());
    }
    let id = parts[1];
    if id.is_empty() {
        return Ok(());
    }
    match parts[0] {
        "windows" => {
            if NON_ID_WINDOW_SEGMENTS.contains(&id) {
                return Ok(());
            }
            if let Some(win) = app.store.get_window(id)
                && !in_workspace(&win.workspace_id, ws)
            {
                return Err(AppError::not_found(format!("窗口不存在: {id}")));
            }
        }
        "proxies" => {
            if id == "import" {
                return Ok(());
            }
            if let Some(p) = app.store.get_proxy(id)
                && !in_workspace(&p.workspace_id, ws)
            {
                return Err(AppError::not_found(format!("代理不存在: {id}")));
            }
        }
        "groups" => {
            if let Some(g) = app.store.get_group(id)
                && !in_workspace(&g.workspace_id, ws)
            {
                return Err(AppError::not_found(format!("分组不存在: {id}")));
            }
        }
        _ => {}
    }
    Ok(())
}

fn header_trimmed(req: &Request, name: &str) -> String {
    req.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// 作用域中间件：解析工作空间与角色，工作空间不存在直接 404；viewer 粗粒度只读；路径级隔离。
pub async fn scope_mw(State(app): State<SharedApp>, mut req: Request, next: Next) -> Response {
    let mut sc = RequestScope::default();

    let mut ws = header_trimmed(&req, "x-workspace");
    if ws.is_empty() {
        ws = query_get(req.uri().query().unwrap_or(""), "workspace")
            .trim()
            .to_string();
    }
    if !ws.is_empty() {
        if app.store.get_workspace(&ws).is_none() {
            return AppError::new(
                StatusCode::NOT_FOUND,
                codes::WORKSPACE_NOT_FOUND,
                format!("工作空间不存在: {ws}"),
            )
            .into_response();
        }
        sc.workspace = workspace_of(&ws);
    }

    let role_hdr = header_trimmed(&req, "x-role");
    if !role_hdr.is_empty() {
        if !app.role_header_enabled() {
            sc.role = role::OWNER.to_string();
            sc.role_source = "default".to_string();
        } else {
            if !valid_role(&role_hdr) {
                return AppError::new(
                    StatusCode::BAD_REQUEST,
                    codes::INVALID_ROLE,
                    format!("X-Role 必须是 {:?} 之一", whorl_model::ROLES),
                )
                .into_response();
            }
            sc.role = role_hdr;
            sc.role_source = "header".to_string();
        }
    }

    let method = req.method().clone();
    let path = req.uri().path().to_string();
    if sc.role == role::VIEWER && is_write_method(&method) && !is_read_only_path(&path) {
        return AppError::forbidden(format!("viewer 角色是只读的：{method} {path} 被拒绝"))
            .into_response();
    }

    if let Err(e) = guard_scoped_path(&app, &path, &sc.workspace) {
        return e.into_response();
    }

    req.extensions_mut().insert(sc);
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_key_prefix_compat() {
        let body = "00112233445566778899aabbccddeeff0011223344556677";
        let new_key = format!("{KEY_PREFIX}{body}");
        let old_key = format!("{KEY_PREFIX_LEGACY}{body}");
        assert!(api_key_matches(&new_key, &new_key));
        assert!(api_key_matches(&new_key, &old_key));
        assert!(api_key_matches(&old_key, &old_key));
        assert!(api_key_matches(&old_key, &new_key));
        assert!(!api_key_matches(&new_key, &format!("{KEY_PREFIX}deadbeef")));
        assert!(!api_key_matches(&new_key, body));
        assert!(!api_key_matches(&new_key, ""));
        // Go：tok == cur 先判 → 两个空串算相等（调用侧另有 `cur != ""` 闸门）。
        assert!(api_key_matches("", ""));
        assert!(api_key_matches("opaque", "opaque"));
        assert!(!api_key_matches("opaque", "whorl_opaque"));
    }

    #[test]
    fn role_header_env_values() {
        for v in ["1", "true", "TRUE", " Yes ", "on"] {
            assert!(role_header_env_enabled(Some(v)), "{v}");
        }
        for v in ["0", "", "off", "false", "no", "2"] {
            assert!(!role_header_env_enabled(Some(v)), "{v}");
        }
        assert!(!role_header_env_enabled(None));
    }

    #[test]
    fn read_only_paths() {
        assert!(is_read_only_path("/proxies/x/check"));
        assert!(is_read_only_path("/windows/x/verify"));
        assert!(is_read_only_path("/windows/x/args"));
        assert!(is_read_only_path("/updates/check"));
        assert!(is_read_only_path("/agent/execute"));
        assert!(is_read_only_path("/mail/extract-code"));
        assert!(is_read_only_path("/export"));
        assert!(is_read_only_path("/mail/inbox"));
        assert!(!is_read_only_path("/windows"));
        assert!(!is_read_only_path("/windows/x/open"));
    }
}
