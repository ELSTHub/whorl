//! 服务状态、配置与中间件（CORS → Bearer 鉴权）。

use std::sync::{Arc, Mutex, RwLock};

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};
use whorl_store::Store;

use crate::error::{AppError, codes};
use crate::runtime::{InjectionLostList, LauncherRuntime, VerifyLocks, WindowRuntime, record_of};

/// 服务配置（Go `server.Config` 的本轮子集）。
#[derive(Clone)]
pub struct Config {
    /// 数据目录上的加密存储。
    pub store: Store,
    /// 构造时生效的 api-key（`POST /apiKey/reset` 会改写运行期的当前值）。
    pub api_key: String,
    /// serve 使用存储中的当前密钥，跟随其他进程的重置。嵌入调用默认沿用显式配置。
    pub follow_store_api_key: bool,
    /// 本机内核可执行文件路径（`/settings` 回显用）。
    pub kernel_path: String,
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
    /// 启动窗口前实时探测出口 IP 并按需对齐时区/语言；默认开启（与 CLI 一致），避免服务端/嵌入式调用静默跳过对齐。
    pub preopen_locale_align: bool,
    /// 启动前对齐探测地址覆盖（空 = `WHORL_IPCHECK_URL` 或默认 `DEFAULT_IP_CHECK_URL`）；供测试注入本地 mock。
    pub preopen_align_endpoint: String,
    /// 出口风险检测的端点覆盖（空 = `WHORL_IPCHECK_URL` 或默认 `DEFAULT_IP_CHECK_URL`）；供测试注入本地 mock。
    pub risk_check_endpoint: String,
    /// 可选 fail-closed 启动前一致性门禁（默认 false 保持向后兼容；开启时存在 `Error` 级自洽问题即阻断启动）。
    pub strict_consistency_gate: bool,
}

impl Config {
    /// 以 store + api_key 起一份默认配置。
    pub fn new(store: Store, api_key: impl Into<String>) -> Self {
        Self {
            store,
            api_key: api_key.into(),
            follow_store_api_key: false,
            kernel_path: String::new(),
            addr: "127.0.0.1:52800".to_string(),
            runtime: None,
            injection_lost: Vec::new(),
            ui_dir: String::new(),
            allowed_origins: Vec::new(),
            debug_cdp: false,
            preopen_locale_align: true,
            preopen_align_endpoint: String::new(),
            risk_check_endpoint: String::new(),
            strict_consistency_gate: false,
        }
    }
}

/// 进程内共享状态。
pub struct App {
    pub store: Store,
    /// 也用于串行化自动入库和删除，避免已在途的上报恢复刚删掉的扩展。
    pub(crate) extension_changes: Mutex<crate::extwatch::ExtensionChanges>,
    pub kernel_path: RwLock<String>,
    pub addr: String,
    /// 当前生效的 key（reset 会改写）。
    api_key: RwLock<String>,
    follow_store_api_key: bool,
    runtime: Arc<dyn WindowRuntime>,
    inject_lost: InjectionLostList,
    verify_locks: VerifyLocks,
    /// 静态站点目录（`serve --ui`）；空 = 不托管。
    pub ui_dir: String,
    /// CORS 精确 Origin 白名单；空 = 不发 ACAO。
    pub allowed_origins: std::collections::HashSet<String>,
    /// 显式打开 CDP 调试端口。
    pub debug_cdp: bool,
    /// 启动窗口前按出口 IP 自动对齐非手工时区/语言（来自 `Config::preopen_locale_align`）。
    pub preopen_locale_align: bool,
    pub preopen_align_endpoint: String,
    pub risk_check_endpoint: String,
    /// 可选 fail-closed 启动前一致性门禁（来自 `Config::strict_consistency_gate`）。
    pub strict_consistency_gate: bool,
    /// 内嵌 MCP 服务的 Streamable HTTP 端点（首次 `/mcp` 请求时惰性装配，进程内单例）。
    mcp: std::sync::OnceLock<Result<whorl_mcp::StreamableHttpEndpoint, String>>,
}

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
            extension_changes: Mutex::default(),
            kernel_path: RwLock::new(cfg.kernel_path),
            addr: cfg.addr,
            api_key: RwLock::new(cfg.api_key),
            follow_store_api_key: cfg.follow_store_api_key,
            ui_dir: cfg.ui_dir,
            allowed_origins: cfg
                .allowed_origins
                .into_iter()
                .map(|o| o.trim().to_string())
                .filter(|o| !o.is_empty() && o != "*" && !o.eq_ignore_ascii_case("null"))
                .collect(),
            debug_cdp: cfg.debug_cdp,
            preopen_locale_align: cfg.preopen_locale_align,
            preopen_align_endpoint: cfg.preopen_align_endpoint,
            risk_check_endpoint: cfg.risk_check_endpoint,
            strict_consistency_gate: cfg.strict_consistency_gate,
            mcp: std::sync::OnceLock::new(),
        }
    }

    /// 生效的运行时实现（默认 [`LauncherRuntime`]）。
    #[must_use]
    pub fn runtime(&self) -> &Arc<dyn WindowRuntime> {
        &self.runtime
    }

    /// 内嵌 MCP 端点（惰性初始化一次；同一 `App` 的所有 `/mcp` 请求共享会话表与租约）。
    ///
    /// # Errors
    /// 爬虫会话池初始化失败时返回原因（该失败会被缓存，后续请求复用同一错误）。
    pub fn mcp_endpoint(&self) -> Result<&whorl_mcp::StreamableHttpEndpoint, String> {
        self.mcp
            .get_or_init(|| crate::mcp::build_endpoint(self))
            .as_ref()
            .map_err(Clone::clone)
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

    /// 内存 `injectionLost` 清单里的全部窗口 id（供批量列表一次取集合，避免逐窗口查盘）。
    #[must_use]
    pub fn in_memory_injection_lost_ids(&self) -> std::collections::HashSet<String> {
        self.inject_lost.ids()
    }

    /// 某窗口在 `runtime.json` 里的记录是否指向存活进程（不读写内存 Session）。
    #[must_use]
    pub fn record_alive(&self, window_id: &str) -> bool {
        record_of(self, window_id).is_some_and(|r| whorl_launcher::runtime::pid_alive(r.pid))
    }

    /// 当前生效的 api-key。
    pub fn current_key(&self) -> String {
        if self.follow_store_api_key {
            return self.store.auth_api_key().unwrap_or_default();
        }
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

    /// 当前配置的 `kernel_path`（不触发热发现）。
    #[must_use]
    pub fn configured_kernel_path(&self) -> String {
        self.kernel_path
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// 热更新 `kernel_path`（同步到底层 `WindowRuntime`）。
    pub fn set_kernel_path(&self, path: impl Into<String>) {
        let p = path.into();
        if let Ok(mut g) = self.kernel_path.write() {
            *g = p.clone();
        }
        self.runtime.set_kernel_path(&p);
    }

    /// 当前生效的内核路径：优先非空配置（指向文件已不存在但 `<home>/kernel` 下有新内核时自动切换）；
    /// 为空时查 `store.settings().kernel_path` 与 `<home>/kernel`，都不中返回空串。
    #[must_use]
    pub fn effective_kernel_path(&self) -> String {
        let cur = self.configured_kernel_path();
        if !cur.is_empty() {
            if !std::path::Path::new(&cur).exists() {
                let found = self.scan_home_kernel();
                if !found.is_empty() {
                    self.set_kernel_path(&found);
                    return found;
                }
            }
            return cur;
        }
        let st_kp = self.store.settings().kernel_path;
        if !st_kp.trim().is_empty() && std::path::Path::new(&st_kp).is_file() {
            self.set_kernel_path(&st_kp);
            return st_kp;
        }
        let found = self.scan_home_kernel();
        if !found.is_empty() {
            self.set_kernel_path(&found);
            return found;
        }
        String::new()
    }

    /// 查询默认内核版本相对当前生效内核的升级状态（纯只读，绝不修改当前内核路径）：
    /// - 当前路径不是可识别的托管内核（外部自定义路径 / 未安装）时不提示升级；
    /// - `installed` 为 true 表示新版内核已下载到本地，只差用户确认切换。
    pub fn kernel_update_info(&self) -> serde_json::Value {
        let default_ver = whorl_kernel::default_version();
        let cur = self.effective_kernel_path();
        let mut current_ver = String::new();
        let mut managed = false;
        if !cur.is_empty() {
            let root_dir = whorl_kernel::kernel_root_dir_from_exec(std::path::Path::new(&cur));
            current_ver = root_dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .and_then(|name| whorl_kernel::lookup_dir(&name).map(|e| e.version))
                .unwrap_or_default();
            if !current_ver.is_empty() {
                let managed_root =
                    std::fs::canonicalize(whorl_kernel::kernel_root_dir(self.home()))
                        .unwrap_or_else(|_| whorl_kernel::kernel_root_dir(self.home()));
                managed = root_dir
                    .parent()
                    .and_then(|p| std::fs::canonicalize(p).ok())
                    .is_some_and(|p| p == managed_root);
            }
        }
        let available = managed
            && !current_ver.is_empty()
            && crate::routes_misc::compare_version(default_ver, &current_ver) > 0;
        let mut downloaded = false;
        if available
            && let Some(entry) = whorl_kernel::lookup_for(whorl_kernel::platform(), default_ver)
        {
            let dir = whorl_kernel::kernel_root_dir(self.home()).join(&entry.dir_name);
            downloaded = whorl_kernel::find_installed_exec_for(&entry.target, &dir)
                .is_some_and(|p| p.is_file());
        }
        serde_json::json!({
            "currentVersion": current_ver,
            "targetVersion": default_ver,
            "available": available,
            "downloaded": downloaded,
        })
    }

    fn scan_home_kernel(&self) -> String {
        let root = whorl_kernel::kernel_root_dir(self.home())
            .to_string_lossy()
            .into_owned();
        let found = whorl_launcher::kernelpath::chrome_in(&root);
        if !found.is_empty() && std::path::Path::new(&found).is_file() {
            found
        } else {
            String::new()
        }
    }
}

/// 共享句柄。
pub type SharedApp = Arc<App>;

/// 常量时间比对 api-key（先算 SHA-256 再逐字节 XOR，合并长度差，不提前退出）。
pub fn api_key_matches(cur: &str, tok: &str) -> bool {
    let a = Sha256::digest(cur.as_bytes());
    let b = Sha256::digest(tok.as_bytes());
    let mut diff = cur.len() ^ tok.len();
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

/// 判断 Host 头（可带端口）是否指向本机回环（`localhost` / `127.0.0.1` / `[::1]`）。
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim();
    if h.is_empty() {
        return false;
    }
    let valid_port = |p: &str| p.parse::<u16>().is_ok();
    if let Some(rest) = h.strip_prefix('[') {
        let Some(port) = rest.strip_prefix("::1]") else {
            return false;
        };
        return if port.is_empty() {
            true
        } else {
            port.strip_prefix(':').is_some_and(valid_port)
        };
    }
    if let Some((name, port)) = h.rsplit_once(':') {
        (name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1") && valid_port(port)
    } else {
        h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1"
    }
}

/// 防 DNS Rebinding：携带 `Host` 头时必须指向回环（未携带则放行本地 oneshot 测试）。
pub async fn host_mw(req: Request, next: Next) -> Response {
    if let Some(value) = req.headers().get(header::HOST) {
        let ok = value.to_str().ok().is_some_and(is_loopback_host);
        if !ok {
            return AppError::new(
                StatusCode::FORBIDDEN,
                codes::UNAUTHORIZED,
                "拒绝非回环 Host 头",
            )
            .into_response();
        }
    }
    next.run(req).await
}

// ---- 中间件 ----

const EXPOSE_HEADERS: &str = "Content-Disposition, Content-Type, X-Whorl-Types, X-Whorl-Skipped, \
X-Whorl-Note, X-Whorl-Files, X-Whorl-Dirs, X-Whorl-Bytes, X-Whorl-Symlinks-Skipped, Mcp-Session-Id";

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
        HeaderValue::from_static("Authorization,Content-Type,X-Workspace,Mcp-Session-Id"),
    );
    h.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static(EXPOSE_HEADERS),
    );
    h.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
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
    if req.method() != Method::GET
        && req.method() != Method::HEAD
        && let Some(origin_val) = req.headers().get(header::ORIGIN)
    {
        let allowed = origin_val.to_str().ok().is_some_and(|o| {
            if app.allowed_origins.contains(o) {
                return true;
            }
            req.headers()
                .get(header::HOST)
                .and_then(|h| h.to_str().ok())
                .is_some_and(|host| {
                    is_loopback_host(host)
                        && (o == format!("http://{host}") || o == format!("https://{host}"))
                })
        });
        if !allowed {
            return AppError::new(StatusCode::FORBIDDEN, codes::UNAUTHORIZED, "拒绝跨源写请求")
                .into_response();
        }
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
    let tok = header_tok;
    let cur = if app.follow_store_api_key {
        tokio::task::spawn_blocking(move || app.current_key())
            .await
            .unwrap_or_default()
    } else {
        let key = app.current_key();
        if key.is_empty() {
            return next.run(req).await;
        }
        key
    };
    if cur.is_empty() || !api_key_matches(&cur, &tok) {
        return AppError::new(
            StatusCode::UNAUTHORIZED,
            codes::UNAUTHORIZED,
            "缺少或错误的 Bearer api-key",
        )
        .into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use whorl_store::KEY_PREFIX;

    #[test]
    fn api_key_requires_exact_match() {
        let body = "00112233445566778899aabbccddeeff0011223344556677";
        let new_key = format!("{KEY_PREFIX}{body}");
        assert!(api_key_matches(&new_key, &new_key));
        assert!(!api_key_matches(&new_key, body));
        assert!(!api_key_matches(
            &new_key,
            &format!("{KEY_PREFIX}{body}extra")
        ));
        assert!(!api_key_matches(&new_key, &format!("{KEY_PREFIX}deadbeef")));
        assert!(!api_key_matches(&new_key, body));
        assert!(!api_key_matches(&new_key, ""));
        // Go：tok == cur 先判 → 两个空串算相等（调用侧另有 `cur != ""` 闸门）。
        assert!(api_key_matches("", ""));
        assert!(api_key_matches("opaque", "opaque"));
        assert!(!api_key_matches("opaque", "whorl_opaque"));
    }
}
