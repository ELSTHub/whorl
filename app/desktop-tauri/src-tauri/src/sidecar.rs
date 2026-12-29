//! Lifecycle guard for the embedded backend process.
//!
//! The unified `Whorl` executable contains both the Tauri desktop shell and the
//! backend/CLI. The shell re-launches *itself* in CLI mode
//! (`Whorl CLI serve --ipc <endpoint>`) as an independent process and only
//! tracks its own child PID. No separate sidecar binary is resolved or shipped.
//! The child is never attached to a kill-on-close Job Object and no process tree
//! is killed, so browser windows launched by the backend survive a shell exit.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, watch};

use crate::backend_proxy;

/// First argument that switches the unified executable into CLI mode.
pub const CLI_MODE_ARG: &str = whorl_cli::CLI_MODE_ARG;
/// Origins the backend must accept for Tauri webviews on all three platforms.
pub const ALLOWED_ORIGINS: &str =
    "tauri://localhost,http://tauri.localhost,https://tauri.localhost";
/// Vite dev server origins (port 15173) allowed in development builds.
pub const DEV_ORIGINS: [&str; 2] = ["http://localhost:15173", "http://127.0.0.1:15173"];
/// Environment variable injected into the backend for CORS.
pub const ENV_ALLOW_ORIGINS: &str = "WHORL_ALLOW_ORIGINS";
/// Legacy override for an external backend binary; ignored by the unified executable.
pub const ENV_WHORL_BIN: &str = "WHORL_BIN";
/// Environment variable pinning the backend data directory.
pub const ENV_WHORL_HOME: &str = "WHORL_HOME";
/// Managed kernel root override passed to the backend.
pub const ENV_WHORL_KERNEL_DIR: &str = "WHORL_KERNEL_DIR";
/// Optional loopback HTTP listener for external clients of the embedded backend.
pub const ENV_DESKTOP_HTTP_ADDR: &str = "WHORL_DESKTOP_HTTP_ADDR";

const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(250);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(15);
const APIKEY_TIMEOUT: Duration = Duration::from_secs(8);
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const WINDOWS_SIDECAR_FLAGS: u32 = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;

/// Path of the running executable, which is both the desktop host and the backend.
///
/// # Errors
/// Returns a short message when the OS cannot report the current image path.
pub fn current_executable() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("resolve current executable: {e}"))
}

/// Arguments that start the embedded backend over the private desktop transport.
///
/// Always enters CLI mode first (`CLI serve --ipc ...`); the backend never
/// receives business flags or `--debug-cdp` from the desktop shell.
#[must_use]
pub fn build_serve_args(endpoint: &Path, http_addr: Option<&str>) -> Vec<OsString> {
    let mut args = vec![
        OsString::from(CLI_MODE_ARG),
        OsString::from("serve"),
        OsString::from("--ipc"),
        endpoint.as_os_str().to_owned(),
    ];
    if let Some(addr) = http_addr.map(str::trim).filter(|addr| !addr.is_empty()) {
        args.extend([OsString::from("--ipc-http-addr"), addr.into()]);
    }
    args
}

/// Resolves the loopback HTTP listener for the embedded backend.
///
/// `WHORL_DESKTOP_HTTP_ADDR` has the highest priority; otherwise the persisted
/// shell setting binds strictly to `127.0.0.1:<port>`. Returns `(addr, from_env)`.
#[must_use]
pub fn resolve_http_addr(
    env_override: Option<&str>,
    enabled: bool,
    port: u16,
) -> (Option<String>, bool) {
    if let Some(addr) = env_override.map(str::trim).filter(|s| !s.is_empty()) {
        return (Some(addr.to_string()), true);
    }
    if enabled {
        return (Some(format!("127.0.0.1:{port}")), false);
    }
    (None, false)
}

/// Arguments for the one-shot `apikey --json` call, executed by the same image in CLI mode.
#[must_use]
pub fn build_apikey_args() -> Vec<OsString> {
    vec![
        OsString::from(CLI_MODE_ARG),
        OsString::from("apikey"),
        OsString::from("--json"),
    ]
}

/// Environment variables injected into the backend and the `apikey` CLI call.
///
/// Only CORS origins are added here. `spawn_child` and `fetch_api_key` pass `WHORL_HOME`
/// from `self.data_dir` when the parent process environment has not pinned it.
#[must_use]
pub fn build_serve_env() -> Vec<(String, String)> {
    vec![(
        ENV_ALLOW_ORIGINS.to_string(),
        webview_origins().collect::<Vec<_>>().join(","),
    )]
}

fn webview_origins() -> impl Iterator<Item = &'static str> {
    let dev = cfg!(dev).then_some(DEV_ORIGINS);
    ALLOWED_ORIGINS.split(',').chain(dev.into_iter().flatten())
}

pub(crate) fn allows_origin(origin: &str) -> bool {
    webview_origins().any(|allowed| allowed == origin)
}

/// Parsed payload of `whorl apikey --json`.
#[derive(Debug, Deserialize)]
struct ApikeyPayload {
    #[serde(rename = "apiKey", alias = "value", alias = "api_key")]
    key: String,
}

/// Extracts the API key from `whorl apikey --json` stdout.
///
/// Accepts `{"apiKey": "..."}` and the current core shape `{"value": "..."}`.
///
/// # Errors
/// Returns a short message when the payload is not JSON or has no non-empty key.
pub fn parse_api_key_json(stdout: &str) -> Result<String, String> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err("apikey output is empty".into());
    }
    let payload: ApikeyPayload =
        serde_json::from_str(trimmed).map_err(|_| "apikey output is not valid json".to_string())?;
    let key = payload.key.trim().to_string();
    if key.is_empty() {
        return Err("apikey output has empty key".into());
    }
    Ok(key)
}

/// Masks API keys in a log line. Never returns the plaintext key.
#[must_use]
pub fn redact_log_line(line: &str, known_key: Option<&str>) -> String {
    let mut text = line.to_string();
    if let Some(key) = known_key.filter(|k| !k.is_empty()) {
        text = text.replace(key, "<redacted>");
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        let rest = &text[i..];
        let prefix = rest.starts_with("whorl_").then_some(6);
        if let Some(len) = prefix {
            let hex_start = i + len;
            let mut j = hex_start;
            while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j - hex_start >= 8 {
                out.push_str(&text[i..hex_start]);
                out.push_str("<redacted>");
                i = j;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Resolves the backend data directory.
///
/// Precedence: `WHORL_HOME` > `exe_dir/whorl.portable` (`exe_dir/data`) > dev repo (`repo_root/data`)
/// > OS standard directory (`%LOCALAPPDATA%\Whorl` on Windows).
#[must_use]
pub fn resolve_data_dir(
    env_home: Option<&Path>,
    exe_dir: &Path,
    repo_root: Option<&Path>,
    local_app_data: Option<&Path>,
    home: Option<&Path>,
    xdg_data_home: Option<&Path>,
    target_os: &str,
) -> PathBuf {
    if let Some(dir) = env_home.filter(|p| !p.as_os_str().is_empty()) {
        return dir.to_path_buf();
    }
    if exe_dir.join("whorl.portable").is_file() {
        return exe_dir.join("data");
    }
    if let Some(root) = repo_root
        && root.join("start.sh").is_file()
        && root
            .join("app")
            .join("core-rs")
            .join("Cargo.toml")
            .is_file()
    {
        return root.join("data");
    }
    if target_os.eq_ignore_ascii_case("windows") {
        if let Some(local) = local_app_data.filter(|p| !p.as_os_str().is_empty()) {
            return local.join("Whorl");
        }
        return home.map_or_else(|| PathBuf::from(".whorl"), |h| h.join(".whorl"));
    }
    if target_os.eq_ignore_ascii_case("macos") {
        return home.map_or_else(
            || PathBuf::from(".whorl"),
            |h| h.join("Library").join("Application Support").join("Whorl"),
        );
    }
    if let Some(xdg) = xdg_data_home.filter(|p| !p.as_os_str().is_empty()) {
        return xdg.join("whorl");
    }
    home.map_or_else(
        || PathBuf::from(".whorl"),
        |h| h.join(".local").join("share").join("whorl"),
    )
}

/// Legacy default Windows data directory (`<install>/data`) used by older builds.
#[must_use]
pub fn windows_install_data_dir(exe_dir: &Path) -> PathBuf {
    install_root_for_exe_dir(exe_dir).join("data")
}

/// Managed kernel root directory: `<install_root>/kernel` beside the shell executable.
///
/// `WHORL_KERNEL_DIR` overrides the location when set explicitly.
#[must_use]
pub fn resolve_kernel_dir(exe_dir: &Path, env_override: Option<&Path>) -> PathBuf {
    if let Some(dir) = env_override.filter(|p| !p.as_os_str().is_empty()) {
        return dir.to_path_buf();
    }
    install_root_for_exe_dir(exe_dir).join("kernel")
}

/// Install root backing `exe_dir` (unwraps a legacy `binaries/` subdirectory).
#[must_use]
pub fn install_root_for_exe_dir(exe_dir: &Path) -> PathBuf {
    if exe_dir
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("binaries"))
        && let Some(parent) = exe_dir.parent()
        && parent.join("Whorl.exe").is_file()
    {
        return parent.to_path_buf();
    }
    exe_dir.to_path_buf()
}

/// Current-OS slug used by `resolve_data_dir`.
#[must_use]
pub fn current_os_slug() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// How a real shell quit treats the running backend child.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShutdownPolicy {
    /// Stop the tracked backend PID before exiting.
    Stop,
    /// Leave the backend and its browser windows running in the background.
    KeepRunning,
}

/// Snapshot returned to the UI through `backend_info`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackendInfo {
    pub base_url: String,
    pub api_key: String,
    pub port: u16,
    pub running: bool,
    pub error: Option<String>,
    pub local_api_active: bool,
    pub local_api_addr: Option<String>,
    pub local_api_from_env: bool,
}

struct Inner {
    child: Option<Child>,
    stderr: Option<watch::Receiver<String>>,
    api_key: Option<String>,
    running: bool,
    error: Option<String>,
    active_http_addr: Option<String>,
    http_addr_from_env: bool,
}

/// Runtime supervisor for the embedded backend (`Whorl CLI serve --ipc ...`) child.
pub struct Sidecar {
    endpoint: PathBuf,
    data_dir: Option<PathBuf>,
    kernel_dir: Option<PathBuf>,
    local_api: StdMutex<(bool, u16)>,
    inner: Mutex<Inner>,
}

impl Sidecar {
    /// Builds a supervisor; no process is started until [`Sidecar::start`].
    #[must_use]
    pub fn new(data_dir: Option<PathBuf>, kernel_dir: Option<PathBuf>) -> Self {
        Self {
            endpoint: backend_proxy::endpoint(data_dir.as_deref()),
            data_dir,
            kernel_dir,
            local_api: StdMutex::new((false, crate::config::DEFAULT_PORT)),
            inner: Mutex::new(Inner {
                child: None,
                stderr: None,
                api_key: None,
                running: false,
                error: None,
                active_http_addr: None,
                http_addr_from_env: false,
            }),
        }
    }

    /// Updates the desired loopback HTTP listener config for the next spawn.
    pub fn set_local_api_config(&self, enabled: bool, port: u16) {
        if let Ok(mut guard) = self.local_api.lock() {
            *guard = (enabled, port);
        }
    }

    /// Private webview protocol, forwarded over the OS-local connection.
    #[must_use]
    pub fn base_url(&self) -> &str {
        backend_proxy::BASE_URL
    }

    pub(crate) fn endpoint(&self) -> &Path {
        &self.endpoint
    }

    /// Backend data directory used for `WHORL_HOME`.
    #[must_use]
    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    /// Current status snapshot. API key stays in memory only.
    pub async fn status(&self) -> BackendInfo {
        let mut inner = self.inner.lock().await;
        refresh_running(&mut inner);
        self.snapshot(&inner)
    }

    /// Starts the backend child unless a health endpoint is already answering.
    ///
    /// # Errors
    /// Returns a short reason when the executable cannot be resolved, spawn fails,
    /// or the health check times out.
    pub async fn start(&self) -> Result<BackendInfo, String> {
        let mut inner = self.inner.lock().await;
        if self.health_ok().await {
            inner.running = true;
            inner.error = None;
            if inner.api_key.is_none() {
                match self.fetch_api_key().await {
                    Ok(key) => inner.api_key = Some(key),
                    Err(e) => {
                        tracing::warn!("sidecar: apikey unavailable: {}", redact_log_line(&e, None))
                    }
                }
            }
            return Ok(self.snapshot(&inner));
        }
        if inner.child.is_some() {
            refresh_running(&mut inner);
            if inner.child.is_some() {
                let error = inner
                    .error
                    .get_or_insert_with(|| "backend health check timed out".into());
                return Err(error.clone());
            }
        }
        let bin = match current_executable() {
            Ok(bin) => bin,
            Err(msg) => {
                inner.error = Some(msg.clone());
                inner.running = false;
                return Err(msg);
            }
        };
        let (stderr_tx, stderr_rx) = watch::channel(String::new());
        inner.stderr = Some(stderr_rx);
        let (enabled, port) = self
            .local_api
            .lock()
            .map(|guard| *guard)
            .unwrap_or((false, crate::config::DEFAULT_PORT));
        let env_override = std::env::var(ENV_DESKTOP_HTTP_ADDR).ok();
        let (http_addr, from_env) = resolve_http_addr(env_override.as_deref(), enabled, port);
        match self
            .spawn_child(&bin, stderr_tx, http_addr.as_deref())
            .await
        {
            Ok(child) => {
                inner.child = Some(child);
                inner.active_http_addr = http_addr;
                inner.http_addr_from_env = from_env;
                inner.error = None;
            }
            Err(e) => {
                inner.active_http_addr = None;
                inner.http_addr_from_env = false;
                inner.error = Some(e.clone());
                inner.running = false;
                return Err(e);
            }
        }
        let healthy = self.wait_healthy(&mut inner).await;
        if !healthy {
            refresh_running(&mut inner);
            inner.running = false;
            inner
                .error
                .get_or_insert_with(|| "backend health check timed out".into());
            return Err(self.snapshot(&inner).error.unwrap_or_default());
        }
        inner.running = true;
        match self.fetch_api_key().await {
            Ok(key) => inner.api_key = Some(key),
            Err(e) => {
                tracing::warn!("sidecar: apikey unavailable: {}", redact_log_line(&e, None));
                inner.error = Some(e);
            }
        }
        Ok(self.snapshot(&inner))
    }

    /// Stops the tracked child (when this shell spawned it), then starts a fresh one.
    ///
    /// # Errors
    /// Propagates [`Sidecar::start`] errors.
    pub async fn restart(&self) -> Result<BackendInfo, String> {
        self.shutdown(ShutdownPolicy::Stop).await;
        self.start().await
    }

    /// Applies the exit policy: stop only the tracked backend PID, or leave it running.
    pub async fn shutdown(&self, policy: ShutdownPolicy) {
        if policy == ShutdownPolicy::KeepRunning {
            return;
        }
        let mut inner = self.inner.lock().await;
        if let Some(child) = inner.child.as_mut() {
            if let Some(pid) = child.id() {
                tracing::info!(pid, "sidecar: stopping embedded whorl serve");
            }
            // Kill only this PID. No process tree, so env browser windows survive.
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
        }
        inner.child = None;
        inner.running = false;
        inner.active_http_addr = None;
        inner.http_addr_from_env = false;
    }

    /// Re-reads the API key from the backend store into the in-memory cache.
    ///
    /// # Errors
    /// Propagates [`Sidecar::fetch_api_key`] errors without logging plaintext keys.
    pub async fn refresh_api_key(&self) -> Result<BackendInfo, String> {
        let key = self.fetch_api_key().await?;
        let mut inner = self.inner.lock().await;
        refresh_running(&mut inner);
        inner.api_key = Some(key);
        Ok(self.snapshot(&inner))
    }

    fn snapshot(&self, inner: &Inner) -> BackendInfo {
        let error = inner.error.as_ref().map(|reason| {
            let detail = inner
                .stderr
                .as_ref()
                .map(|stderr| stderr.borrow().clone())
                .unwrap_or_default();
            if detail.is_empty() {
                reason.clone()
            } else {
                format!("{reason}: {detail}")
            }
        });
        BackendInfo {
            base_url: self.base_url().into(),
            api_key: inner.api_key.clone().unwrap_or_default(),
            port: 0,
            running: inner.running,
            error,
            local_api_active: inner.running && inner.active_http_addr.is_some(),
            local_api_addr: inner.active_http_addr.clone(),
            local_api_from_env: inner.http_addr_from_env,
        }
    }

    async fn spawn_child(
        &self,
        bin: &Path,
        stderr_tx: watch::Sender<String>,
        http_addr: Option<&str>,
    ) -> Result<Child, String> {
        let mut cmd = Command::new(bin);
        cmd.args(build_serve_args(self.endpoint(), http_addr));
        for (k, v) in build_serve_env() {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(false);
        // Detach from the shell's process group: no Windows Job Object, no Unix
        // session leader kill. Browser windows launched by the backend stay alive.
        #[cfg(unix)]
        {
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            cmd.creation_flags(WINDOWS_SIDECAR_FLAGS);
        }
        if let Some(dir) = self.data_dir.as_deref() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("create data dir {}: {e}", dir.display()))?;
            if std::env::var_os(ENV_WHORL_HOME).is_none_or(|v| v.is_empty()) {
                cmd.env(ENV_WHORL_HOME, dir);
            }
            cmd.current_dir(dir);
        }
        if let Some(dir) = self.kernel_dir.as_deref()
            && std::env::var_os(ENV_WHORL_KERNEL_DIR).is_none_or(|v| v.is_empty())
        {
            cmd.env(ENV_WHORL_KERNEL_DIR, dir);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
        if let Some(stdout) = child.stdout.take() {
            tokio::spawn(log_stream(stdout, "stdout", None));
        }
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(log_stream(stderr, "stderr", Some(stderr_tx)));
        }
        Ok(child)
    }

    async fn health_ok(&self) -> bool {
        let Ok(request) = tauri::http::Request::get("/health").body(Vec::new()) else {
            return false;
        };
        let exchange = backend_proxy::exchange(self.endpoint(), request, 4 << 10);
        matches!(tokio::time::timeout(Duration::from_secs(2), exchange).await, Ok(Ok(response)) if response.status().is_success())
    }

    async fn wait_healthy(&self, inner: &mut Inner) -> bool {
        let deadline = tokio::time::Instant::now() + HEALTH_TIMEOUT;
        while tokio::time::Instant::now() < deadline {
            if self.health_ok().await {
                return true;
            }
            refresh_running(inner);
            if inner.child.is_none() {
                return false;
            }
            tokio::time::sleep(HEALTH_POLL_INTERVAL).await;
        }
        false
    }

    async fn fetch_api_key(&self) -> Result<String, String> {
        let bin = current_executable()?;
        let mut cmd = Command::new(&bin);
        cmd.args(build_apikey_args());
        for (k, v) in build_serve_env() {
            cmd.env(k, v);
        }
        if let Some(dir) = self.data_dir.as_deref()
            && std::env::var_os(ENV_WHORL_HOME).is_none_or(|v| v.is_empty())
        {
            cmd.env(ENV_WHORL_HOME, dir);
        }
        cmd.stdin(Stdio::null());
        cmd.kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(WINDOWS_SIDECAR_FLAGS);
        }
        let fut = cmd.output();
        let out = match tokio::time::timeout(APIKEY_TIMEOUT, fut).await {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => return Err(format!("apikey spawn failed: {e}")),
            Err(_) => return Err("apikey CLI timed out".into()),
        };
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !out.status.success() {
            let detail = redact_log_line(stderr.trim(), None);
            return Err(format!("apikey exited with {}: {detail}", out.status));
        }
        parse_api_key_json(&stdout)
    }
}

fn refresh_running(inner: &mut Inner) {
    let Some(child) = inner.child.as_mut() else {
        return;
    };
    match child.try_wait() {
        Ok(Some(status)) => {
            inner.child = None;
            inner.running = false;
            inner.active_http_addr = None;
            inner.http_addr_from_env = false;
            inner.error = Some(format!("backend exited with {status}"));
        }
        Ok(None) => {}
        Err(e) => {
            inner.running = false;
            inner.error = Some(format!("child wait failed: {e}"));
        }
    }
}

async fn log_stream<R>(reader: R, stream: &'static str, stderr: Option<watch::Sender<String>>)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let safe = redact_log_line(&line, None);
        if let Some(stderr) = &stderr
            && !safe.trim().is_empty()
        {
            stderr.send_replace(safe.chars().take(512).collect());
        }
        tracing::debug!(sidecar = stream, "{safe}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&base).expect("create temp dir");
        base
    }

    #[test]
    fn backend_is_the_same_image_reentered_in_cli_mode() {
        let endpoint = whorl_proc::local_ipc::endpoint("test");
        assert_eq!(
            build_serve_args(&endpoint, None),
            vec![
                OsString::from("CLI"),
                OsString::from("serve"),
                OsString::from("--ipc"),
                endpoint.clone().into_os_string()
            ]
        );
        assert_eq!(
            build_serve_args(&endpoint, Some("  ")),
            build_serve_args(&endpoint, None)
        );
        let with_http = build_serve_args(&endpoint, Some(" 127.0.0.1:52800 "));
        assert_eq!(&with_http[4..], ["--ipc-http-addr", "127.0.0.1:52800"]);
        assert_eq!(
            build_apikey_args(),
            vec![
                OsString::from("CLI"),
                OsString::from("apikey"),
                OsString::from("--json")
            ]
        );
        // The exact argv handed to the child must route back into CLI mode.
        let mut argv: Vec<String> = vec!["Whorl.exe".into()];
        argv.extend(
            build_serve_args(&endpoint, None)
                .into_iter()
                .map(|a| a.to_string_lossy().into_owned()),
        );
        assert!(whorl_cli::is_cli_mode(&argv));
        assert_eq!(
            whorl_cli::normalize_mode_args(&argv),
            vec![
                "Whorl.exe".to_string(),
                "serve".to_string(),
                "--ipc".to_string(),
                endpoint.to_string_lossy().into_owned()
            ]
        );
    }

    #[test]
    fn current_executable_resolves_to_this_test_process() {
        let exe = current_executable().expect("current executable");
        assert!(exe.is_file(), "{} should exist", exe.display());
    }

    #[cfg(windows)]
    #[test]
    fn windows_sidecar_flags_hide_console_in_own_process_group() {
        assert_eq!(WINDOWS_SIDECAR_FLAGS, 0x0800_0200);
        assert_eq!(
            WINDOWS_SIDECAR_FLAGS & CREATE_NEW_PROCESS_GROUP,
            0x0000_0200
        );
        assert_eq!(WINDOWS_SIDECAR_FLAGS & CREATE_NO_WINDOW, 0x0800_0000);
    }

    #[test]
    fn serve_env_injects_only_tauri_origins() {
        let env = build_serve_env();
        assert_eq!(env.len(), 1);
        let map: std::collections::HashMap<_, _> = env.into_iter().collect();
        let expected = if cfg!(dev) {
            format!("{ALLOWED_ORIGINS},{}", DEV_ORIGINS.join(","))
        } else {
            ALLOWED_ORIGINS.to_string()
        };
        assert_eq!(
            map.get(ENV_ALLOW_ORIGINS).map(String::as_str),
            Some(expected.as_str())
        );
        assert!(!map.contains_key(ENV_WHORL_HOME));
    }

    #[test]
    fn api_key_parses_camel_case_and_core_value_shapes() {
        assert_eq!(
            parse_api_key_json(r#"{"apiKey":"whorl_abc123"}"#).unwrap(),
            "whorl_abc123"
        );
        assert_eq!(
            parse_api_key_json("{\n  \"value\": \"whorl_def456\"\n}\n").unwrap(),
            "whorl_def456"
        );
    }

    #[test]
    fn api_key_rejects_empty_and_malformed_output() {
        assert!(parse_api_key_json("").is_err());
        assert!(parse_api_key_json("not json").is_err());
        assert!(parse_api_key_json(r#"{"value":""}"#).is_err());
        assert!(parse_api_key_json(r#"{"other":"x"}"#).is_err());
    }

    #[test]
    fn redaction_masks_known_key_and_key_shaped_tokens() {
        let key = format!("whorl_{}", "0123456789abcdef".repeat(2));
        let second = format!("whorl_{}", "fedcba9876543210");
        let line = format!("api-key   {key} and {second}");
        let safe = redact_log_line(&line, Some(&key));
        assert!(!safe.contains(&key));
        assert!(safe.contains("<redacted>"));
        assert!(!safe.contains(&second));
    }

    #[test]
    fn redaction_leaves_normal_lines_untouched() {
        let line = "whorl serve 0.1.0 on http://127.0.0.1:52800";
        assert_eq!(redact_log_line(line, None), line);
    }

    #[test]
    fn redaction_masks_short_suffix_tokens_too() {
        let safe = redact_log_line("Bearer whorl_abcdef12", None);
        assert_eq!(safe, "Bearer whorl_<redacted>");
    }

    #[test]
    fn data_dir_prefers_env_home() {
        let p = resolve_data_dir(
            Some(Path::new("/env/home")),
            Path::new("/exe"),
            None,
            Some(Path::new("/local")),
            Some(Path::new("/home/u")),
            None,
            "linux",
        );
        assert_eq!(p, PathBuf::from("/env/home"));
    }

    #[test]
    fn windows_defaults_to_local_app_data_even_when_install_dir_writable() {
        let got = resolve_data_dir(
            None,
            Path::new("C:/Program Files/Whorl"),
            None,
            Some(Path::new("C:/Users/u/AppData/Local")),
            Some(Path::new("C:/Users/u")),
            None,
            "windows",
        );
        assert_eq!(got, PathBuf::from("C:/Users/u/AppData/Local/Whorl"));
    }

    #[test]
    fn windows_kernel_dir_lives_under_install_root() {
        let base = make_temp_dir("whorl-kdir-test");
        std::fs::create_dir_all(base.join("binaries")).expect("create binaries dir");
        std::fs::write(base.join("Whorl.exe"), b"stub").expect("write Whorl.exe");

        assert_eq!(resolve_kernel_dir(&base, None), base.join("kernel"));
        assert_eq!(
            resolve_kernel_dir(&base.join("binaries"), None),
            base.join("kernel")
        );
        assert_eq!(
            windows_install_data_dir(&base.join("binaries")),
            base.join("data")
        );
        assert_eq!(
            resolve_kernel_dir(&base, Some(Path::new("E:/custom-kernels"))),
            PathBuf::from("E:/custom-kernels")
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn windows_env_home_and_portable_still_override_default_data_dir() {
        let exe = Path::new("C:/Apps/Whorl");
        let env_wins = resolve_data_dir(
            Some(Path::new("D:/custom-home")),
            exe,
            None,
            Some(Path::new("C:/Local")),
            None,
            None,
            "windows",
        );
        assert_eq!(env_wins, PathBuf::from("D:/custom-home"));

        let mac = resolve_data_dir(
            None,
            Path::new("/Applications/Whorl.app/Contents/MacOS"),
            None,
            None,
            Some(Path::new("/Users/u")),
            None,
            "macos",
        );
        assert!(mac.ends_with(Path::new("Library/Application Support/Whorl")));
    }

    #[test]
    fn data_dir_uses_standard_locations_per_os() {
        let exe = Path::new("/nonexistent/exe");
        let win = resolve_data_dir(
            None,
            exe,
            None,
            Some(Path::new("C:/Local")),
            Some(Path::new("C:/Users/u")),
            None,
            "windows",
        );
        assert_eq!(win, PathBuf::from("C:/Local").join("Whorl"));
        let mac = resolve_data_dir(
            None,
            exe,
            None,
            None,
            Some(Path::new("/Users/u")),
            None,
            "macos",
        );
        assert!(mac.ends_with(Path::new("Library/Application Support/Whorl")));
        let linux = resolve_data_dir(
            None,
            exe,
            None,
            None,
            Some(Path::new("/home/u")),
            Some(Path::new("/xdg")),
            "linux",
        );
        assert_eq!(linux, PathBuf::from("/xdg").join("whorl"));
    }

    #[test]
    fn resolve_http_addr_env_override_wins_and_trims() {
        assert_eq!(
            resolve_http_addr(Some("  127.0.0.1:52999  "), false, 52_800),
            (Some("127.0.0.1:52999".to_string()), true)
        );
        assert_eq!(
            resolve_http_addr(Some("localhost:52998"), true, 53_000),
            (Some("localhost:52998".to_string()), true)
        );
    }

    #[test]
    fn resolve_http_addr_blank_env_falls_back_to_enabled_loopback() {
        assert_eq!(
            resolve_http_addr(Some("   "), true, 52_800),
            (Some("127.0.0.1:52800".to_string()), false)
        );
        assert_eq!(
            resolve_http_addr(None, true, 53_123),
            (Some("127.0.0.1:53123".to_string()), false)
        );
        let (addr, from_env) = resolve_http_addr(None, true, 52_800);
        assert!(addr.as_deref().is_some_and(|a| a.starts_with("127.0.0.1:")));
        assert!(!from_env);
    }

    #[test]
    fn resolve_http_addr_disabled_without_env_returns_none() {
        assert_eq!(resolve_http_addr(None, false, 52_800), (None, false));
        assert_eq!(resolve_http_addr(Some(""), false, 52_800), (None, false));
    }

    #[test]
    fn set_local_api_config_updates_desired_state() {
        let sidecar = Sidecar::new(None, None);
        assert_eq!(
            sidecar.local_api.lock().map(|g| *g).unwrap_or_default(),
            (false, crate::config::DEFAULT_PORT)
        );
        sidecar.set_local_api_config(true, 53_001);
        assert_eq!(
            sidecar.local_api.lock().map(|g| *g).unwrap_or_default(),
            (true, 53_001)
        );
    }

    #[test]
    fn backend_info_serializes_camel_case_local_api_fields() {
        let info = BackendInfo {
            base_url: "whorl-api://localhost".into(),
            api_key: String::new(),
            port: 0,
            running: true,
            error: None,
            local_api_active: true,
            local_api_addr: Some("127.0.0.1:52800".into()),
            local_api_from_env: false,
        };
        let value = serde_json::to_value(&info).expect("serialize");
        assert_eq!(value["localApiActive"], serde_json::json!(true));
        assert_eq!(value["localApiAddr"], serde_json::json!("127.0.0.1:52800"));
        assert_eq!(value["localApiFromEnv"], serde_json::json!(false));
        assert!(value.get("local_api_active").is_none());
    }
}
