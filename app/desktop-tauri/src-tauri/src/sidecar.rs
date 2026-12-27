//! Sidecar lifecycle guard for the `whorl` service binary.
//!
//! The shell spawns `whorl serve --ipc <endpoint>` as an independent process and
//! only tracks its own child PID. It never attaches the child to a kill-on-close
//! Job Object or kills a process tree, so browser windows launched by the
//! backend survive a shell exit.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, watch};

use crate::backend_proxy;

/// Origins the backend must accept for Tauri webviews on all three platforms.
pub const ALLOWED_ORIGINS: &str =
    "tauri://localhost,http://tauri.localhost,https://tauri.localhost";
/// Environment variable injected into `whorl serve` for CORS.
pub const ENV_ALLOW_ORIGINS: &str = "WHORL_ALLOW_ORIGINS";
/// Environment variable overriding the sidecar binary path.
pub const ENV_WHORL_BIN: &str = "WHORL_BIN";
/// Environment variable pinning the backend data directory.
pub const ENV_WHORL_HOME: &str = "WHORL_HOME";
/// Managed kernel root override passed to the sidecar.
pub const ENV_WHORL_KERNEL_DIR: &str = "WHORL_KERNEL_DIR";
/// Optional loopback HTTP listener for external clients of the desktop sidecar.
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

/// Current executable suffix for the given OS family.
#[must_use]
pub fn exe_suffix_for(target_os: &str) -> &'static str {
    if target_os.eq_ignore_ascii_case("windows") {
        ".exe"
    } else {
        ""
    }
}

/// Platform executable name: `whorl` or `whorl.exe`.
#[must_use]
pub fn binary_name(target_os: &str) -> String {
    format!("whorl{}", exe_suffix_for(target_os))
}

/// Tripled binary name used by Tauri `externalBin`: `whorl-<triple>(.exe)`.
#[must_use]
pub fn triple_binary_name(triple: &str, target_os: &str) -> String {
    format!("whorl-{triple}{}", exe_suffix_for(target_os))
}

/// Ordered candidate paths for the `whorl` binary.
///
/// Order: `WHORL_BIN` → next to the shell executable (`whorl`, `whorl-<triple>`,
/// `binaries/whorl-<triple>`) → dev repo `app/core-rs/target/{release,debug}`.
///
/// A candidate can name the shell executable itself on case-insensitive file systems
/// (`<exe_dir>/whorl.exe` is `<exe_dir>/Whorl.exe` on Windows), so callers must pair
/// this list with [`usable_binary_predicate`] instead of a plain `is_file` check.
#[must_use]
pub fn binary_candidates(
    env_override: Option<&Path>,
    exe_dir: &Path,
    triple: &str,
    target_os: &str,
    repo_dev_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = env_override.filter(|p| !p.as_os_str().is_empty()) {
        out.push(p.to_path_buf());
    }
    out.push(exe_dir.join(binary_name(target_os)));
    out.push(exe_dir.join(triple_binary_name(triple, target_os)));
    out.push(
        exe_dir
            .join("binaries")
            .join(triple_binary_name(triple, target_os)),
    );
    if let Some(dev) = repo_dev_dir {
        out.push(
            dev.join("target")
                .join("release")
                .join(binary_name(target_os)),
        );
        out.push(
            dev.join("target")
                .join("debug")
                .join(binary_name(target_os)),
        );
    }
    out
}

/// Resolves the first candidate for which `exists` reports a file.
#[must_use]
pub fn resolve_binary<F: Fn(&Path) -> bool>(
    env_override: Option<&Path>,
    exe_dir: &Path,
    triple: &str,
    target_os: &str,
    repo_dev_dir: Option<&Path>,
    exists: F,
) -> Option<PathBuf> {
    binary_candidates(env_override, exe_dir, triple, target_os, repo_dev_dir)
        .into_iter()
        .find(|p| exists(p))
}

/// `exists` predicate for [`resolve_binary`]: a regular file that is not the shell itself.
///
/// The shell executable must never be spawned as its own backend. A shell named
/// `Whorl.exe` answers to the first candidate `<exe_dir>/whorl.exe` on Windows (and on
/// any other case-insensitive volume); the resulting second shell instance is ended by
/// the single-instance lock with exit code 0 before any backend is listening.
#[must_use = "the predicate must be passed to resolve_binary"]
pub fn usable_binary_predicate(self_exe: Option<PathBuf>) -> impl Fn(&Path) -> bool {
    move |candidate| {
        candidate.is_file()
            && !self_exe
                .as_deref()
                .is_some_and(|shell| is_same_file(candidate, shell))
    }
}

/// True when both paths name the same existing file.
///
/// Both sides are canonicalized first, so Windows casing, 8.3 short names and symlinks
/// fold into one comparable path. A path that cannot be canonicalized (missing file,
/// denied access) never matches.
#[must_use]
pub fn is_same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Locates the dev workspace `app/core-rs` relative to the shell executable.
#[must_use]
pub fn dev_core_rs_dir(exe_dir: &Path) -> Option<PathBuf> {
    for anc in exe_dir.ancestors() {
        let candidate = anc.join("app").join("core-rs");
        if candidate.join("Cargo.toml").is_file() {
            return Some(candidate);
        }
    }
    None
}

/// `whorl serve` arguments. Kept minimal on purpose: no `--debug-cdp`, no business flags.
#[must_use]
pub fn build_serve_args(endpoint: &Path, http_addr: Option<&str>) -> Vec<OsString> {
    let mut args = vec![
        "serve".into(),
        "--ipc".into(),
        endpoint.as_os_str().to_owned(),
    ];
    if let Some(addr) = http_addr.map(str::trim).filter(|addr| !addr.is_empty()) {
        args.extend([OsString::from("--ipc-http-addr"), addr.into()]);
    }
    args
}

/// Environment variables injected into the sidecar and the `apikey` CLI call.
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
    let dev = cfg!(dev).then_some(["http://localhost:5173", "http://127.0.0.1:5173"]);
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

/// Install root backing `exe_dir` (unwraps a Tauri `binaries/` subdirectory).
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

/// How a real shell quit treats the running sidecar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShutdownPolicy {
    /// Stop the tracked `whorl serve` process before exiting.
    Stop,
    /// Leave `whorl serve` and its browser windows running in the background.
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
}

struct Inner {
    child: Option<Child>,
    stderr: Option<watch::Receiver<String>>,
    api_key: Option<String>,
    running: bool,
    error: Option<String>,
}

/// Runtime supervisor for one `whorl serve` child process.
pub struct Sidecar {
    endpoint: PathBuf,
    binary: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    kernel_dir: Option<PathBuf>,
    inner: Mutex<Inner>,
}

impl Sidecar {
    /// Builds a supervisor; no process is started until [`Sidecar::start`].
    #[must_use]
    pub fn new(
        binary: Option<PathBuf>,
        data_dir: Option<PathBuf>,
        kernel_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            endpoint: backend_proxy::endpoint(data_dir.as_deref()),
            binary,
            data_dir,
            kernel_dir,
            inner: Mutex::new(Inner {
                child: None,
                stderr: None,
                api_key: None,
                running: false,
                error: None,
            }),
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

    /// Resolved sidecar binary, if any.
    #[must_use]
    pub fn binary(&self) -> Option<&Path> {
        self.binary.as_deref()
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

    /// Starts the sidecar unless a health endpoint is already answering.
    ///
    /// # Errors
    /// Returns a short reason when no binary exists, spawn fails, or health check times out.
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
        let Some(bin) = self.binary.clone() else {
            let msg = "whorl binary not found".to_string();
            inner.error = Some(msg.clone());
            inner.running = false;
            return Err(msg);
        };
        let (stderr_tx, stderr_rx) = watch::channel(String::new());
        inner.stderr = Some(stderr_rx);
        match self.spawn_child(&bin, stderr_tx).await {
            Ok(child) => {
                inner.child = Some(child);
                inner.error = None;
            }
            Err(e) => {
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

    /// Applies the exit policy: stop only the tracked `whorl serve` PID, or leave it running.
    pub async fn shutdown(&self, policy: ShutdownPolicy) {
        if policy == ShutdownPolicy::KeepRunning {
            return;
        }
        let mut inner = self.inner.lock().await;
        if let Some(child) = inner.child.as_mut() {
            if let Some(pid) = child.id() {
                tracing::info!(pid, "sidecar: stopping whorl serve");
            }
            // Kill only this PID. No process tree, so env browser windows survive.
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
        }
        inner.child = None;
        inner.running = false;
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
        }
    }

    async fn spawn_child(
        &self,
        bin: &Path,
        stderr_tx: watch::Sender<String>,
    ) -> Result<Child, String> {
        let mut cmd = Command::new(bin);
        let http_addr = std::env::var(ENV_DESKTOP_HTTP_ADDR).ok();
        cmd.args(build_serve_args(self.endpoint(), http_addr.as_deref()));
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
        let Some(bin) = self.binary.clone() else {
            return Err("whorl binary not found".into());
        };
        let mut cmd = Command::new(&bin);
        cmd.args(["apikey", "--json"]);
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

    fn exists_only(allowed: &[PathBuf]) -> impl Fn(&Path) -> bool + '_ {
        move |p: &Path| allowed.iter().any(|a| a == p)
    }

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
    fn binary_name_and_triple_follow_os_suffix() {
        assert_eq!(binary_name("windows"), "whorl.exe");
        assert_eq!(binary_name("linux"), "whorl");
        assert_eq!(
            triple_binary_name("x86_64-pc-windows-msvc", "windows"),
            "whorl-x86_64-pc-windows-msvc.exe"
        );
        assert_eq!(
            triple_binary_name("aarch64-apple-darwin", "macos"),
            "whorl-aarch64-apple-darwin"
        );
    }

    #[test]
    fn candidate_order_matches_priority_chain() {
        let exe = Path::new("/opt/whorl");
        let dev = Path::new("/src/app/core-rs");
        let env_bin = Path::new("/custom/whorl");
        let list = binary_candidates(
            Some(env_bin),
            exe,
            "x86_64-unknown-linux-gnu",
            "linux",
            Some(dev),
        );
        let expected = vec![
            PathBuf::from("/custom/whorl"),
            PathBuf::from("/opt/whorl/whorl"),
            PathBuf::from("/opt/whorl/whorl-x86_64-unknown-linux-gnu"),
            PathBuf::from("/opt/whorl/binaries/whorl-x86_64-unknown-linux-gnu"),
            PathBuf::from("/src/app/core-rs/target/release/whorl"),
            PathBuf::from("/src/app/core-rs/target/debug/whorl"),
        ];
        assert_eq!(list, expected);
    }

    #[test]
    fn env_override_wins_when_present() {
        let env_bin = PathBuf::from("/custom/whorl");
        let exe_dir = PathBuf::from("/opt/whorl");
        let exe_bin = exe_dir.join("whorl");
        let got = resolve_binary(
            Some(&env_bin),
            &exe_dir,
            "triple",
            "linux",
            None,
            exists_only(&[env_bin.clone(), exe_bin]),
        );
        assert_eq!(got, Some(env_bin));
    }

    #[test]
    fn skips_absent_env_and_uses_exe_neighbor() {
        let env_bin = PathBuf::from("/custom/missing");
        let exe_dir = PathBuf::from("/opt/whorl");
        let triple_bin = exe_dir.join("whorl-triple");
        let got = resolve_binary(
            Some(&env_bin),
            &exe_dir,
            "triple",
            "linux",
            None,
            exists_only(std::slice::from_ref(&triple_bin)),
        );
        assert_eq!(got, Some(triple_bin));
    }

    #[test]
    fn bundled_binaries_dir_comes_before_dev_targets() {
        let exe_dir = PathBuf::from("/opt/whorl");
        let dev = PathBuf::from("/repo/app/core-rs");
        let bundled = exe_dir.join("binaries").join("whorl-triple.exe");
        let release = dev.join("target").join("release").join("whorl.exe");
        let got = resolve_binary(
            None,
            &exe_dir,
            "triple",
            "windows",
            Some(&dev),
            exists_only(&[bundled.clone(), release]),
        );
        assert_eq!(got, Some(bundled));
    }

    #[test]
    fn dev_release_precedes_dev_debug() {
        let exe_dir = PathBuf::from("/opt/whorl");
        let dev = PathBuf::from("/repo/app/core-rs");
        let release = dev.join("target").join("release").join("whorl");
        let debug = dev.join("target").join("debug").join("whorl");
        let got = resolve_binary(
            None,
            &exe_dir,
            "triple",
            "linux",
            Some(&dev),
            exists_only(&[debug, release.clone()]),
        );
        assert_eq!(got, Some(release));
    }

    #[test]
    fn missing_everywhere_returns_none() {
        let got = resolve_binary(
            None,
            Path::new("/opt/whorl"),
            "triple",
            "linux",
            None,
            |_| false,
        );
        assert_eq!(got, None);
    }

    #[test]
    fn same_file_matches_only_identical_existing_files() {
        let base = make_temp_dir("whorl-same-file");
        let shell = base.join("Whorl.exe");
        let backend = base.join("whorl-x86_64-pc-windows-msvc.exe");
        std::fs::write(&shell, b"shell").expect("write shell stub");
        std::fs::write(&backend, b"backend").expect("write backend stub");

        assert!(is_same_file(&shell, &shell));
        assert!(!is_same_file(&shell, &backend));
        assert!(!is_same_file(&base.join("missing.exe"), &shell));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn same_file_ignores_windows_path_casing() {
        let base = make_temp_dir("whorl-same-file-case");
        let shell = base.join("Whorl.exe");
        let backend = base.join("whorl-x86_64-pc-windows-msvc.exe");
        std::fs::write(&shell, b"shell").expect("write shell stub");
        std::fs::write(&backend, b"backend").expect("write backend stub");

        assert!(is_same_file(&base.join("whorl.exe"), &shell));
        assert!(is_same_file(&base.join("WHORL.EXE"), &shell));
        assert!(!is_same_file(&base.join("whorl.exe"), &backend));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn usable_binary_predicate_skips_the_shell_executable() {
        let base = make_temp_dir("whorl-sidecar-self");
        let shell = base.join("Whorl.exe");
        let backend = base.join(triple_binary_name("x86_64-pc-windows-msvc", "windows"));
        std::fs::write(&shell, b"shell").expect("write shell stub");
        std::fs::write(&backend, b"backend").expect("write backend stub");

        let predicate = usable_binary_predicate(Some(shell.clone()));
        assert!(!predicate(&shell));
        assert!(!predicate(&base.join("missing.exe")));
        assert!(predicate(&backend));
        #[cfg(windows)]
        assert!(!predicate(&base.join("whorl.exe")));
        assert!(usable_binary_predicate(None)(&shell));

        // The plain `whorl.exe` candidate is the shell itself on Windows; resolution
        // must land on the triple-named backend instead of spawning the shell.
        let resolved = resolve_binary(
            None,
            &base,
            "x86_64-pc-windows-msvc",
            "windows",
            None,
            usable_binary_predicate(Some(shell)),
        );
        assert_eq!(resolved, Some(backend));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn serve_args_are_minimal_and_ipc_scoped() {
        let endpoint = whorl_proc::local_ipc::endpoint("test");
        assert_eq!(
            build_serve_args(&endpoint, None),
            vec![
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
        assert_eq!(&with_http[3..], ["--ipc-http-addr", "127.0.0.1:52800"]);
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
            "tauri://localhost,http://tauri.localhost,https://tauri.localhost,http://localhost:5173,http://127.0.0.1:5173"
        } else {
            "tauri://localhost,http://tauri.localhost,https://tauri.localhost"
        };
        assert_eq!(
            map.get(ENV_ALLOW_ORIGINS).map(String::as_str),
            Some(expected)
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
        let base = std::env::temp_dir().join(format!(
            "whorl-kdir-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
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
}
