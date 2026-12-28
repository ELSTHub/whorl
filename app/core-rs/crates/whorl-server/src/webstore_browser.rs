//! 商店安装：拉起一个较小且桌面居中的真实 Chromium 临时窗口打开 Chrome 网上应用店，
//! 跟随桌面端语言；扩展库已有的扩展直接热加载库目录并勾选，不重复下载 CRX；
//! 新扩展安装入库后自动关闭窗口并删除临时 profile。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex as AsyncMutex, oneshot};
use whorl_cdp::PipeCdp;
use whorl_extmgr as extmgr;
use whorl_model::{Extension, ext_source};
use whorl_proc::window::WindowRect;
use whorl_proc::{ChildGuard, ChildSpec};

use crate::app::SharedApp;
use crate::error::{AppError, codes};
use crate::util::ok;
use axum::extract::State;
use axum::response::{IntoResponse, Response};

const STORE_WINDOW_W: i32 = 960;
const STORE_WINDOW_H: i32 = 700;
const STORE_WINDOW_MAX_RATIO: f32 = 0.78;

/// 单个会话状态：前端可轮询进度，拿到安装完成的扩展后自动关闭窗口。
#[derive(Clone)]
enum SessionState {
    Running,
    Installed(Box<Extension>),
    Failed(String),
}

pub struct WebstoreBrowserSession {
    target_window_id: String,
    state: std::sync::Mutex<SessionState>,
    child: std::sync::Mutex<Option<Arc<AsyncMutex<ChildGuard>>>>,
    profile_dir: PathBuf,
    cancel_tx: std::sync::Mutex<Option<oneshot::Sender<()>>>,
    proxy_bridge: std::sync::Mutex<Option<Arc<whorl_proxybridge::Bridge>>>,
}

static SESSIONS: std::sync::OnceLock<
    std::sync::Mutex<HashMap<String, Arc<WebstoreBrowserSession>>>,
> = std::sync::OnceLock::new();

fn registry() -> &'static std::sync::Mutex<HashMap<String, Arc<WebstoreBrowserSession>>> {
    SESSIONS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

/// 商店专用浏览器的 profile 根目录：`<home>/webstore-browser/<sessionId>`。
pub fn session_profile_dir(home: &Path, id: &str) -> PathBuf {
    home.join("webstore-browser").join(id)
}

pub(crate) const IGNORED_BUILTIN_IDS: &[&str] = &[
    "nmmhkkegccagdldgiimedpiccmgmieda",
    "ahfgeienlihckogmohjhadlkjgocpleb",
    "mgndgikekgjfcpckkfioiadnlibdjbkf",
];

fn snapshot_dirs(dir: &Path) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for ent in rd.flatten() {
        if !ent.path().is_dir() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if IGNORED_BUILTIN_IDS.contains(&name.as_str()) {
            continue;
        }
        if extmgr::valid_web_store_id(&name) {
            out.insert(name, ent.path());
        }
    }
    out
}

/// 把一个已安装的扩展目录（`Default/Extensions/<id>/<version>`）打成 zip 字节。
fn zip_installed_dir(dir: &Path) -> Result<Vec<u8>, String> {
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut cur);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        fn add_dir<W: std::io::Write + std::io::Seek>(
            zw: &mut zip::ZipWriter<W>,
            base: &Path,
            cur: &Path,
            opts: zip::write::SimpleFileOptions,
        ) -> Result<(), String> {
            let rd = std::fs::read_dir(cur).map_err(|e| e.to_string())?;
            for ent in rd {
                let ent = ent.map_err(|e| e.to_string())?;
                let path = ent.path();
                let rel = path
                    .strip_prefix(base)
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/");
                if ent.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    zw.add_directory(format!("{rel}/"), opts)
                        .map_err(|e| e.to_string())?;
                    add_dir(zw, base, &path, opts)?;
                } else {
                    zw.start_file(&rel, opts).map_err(|e| e.to_string())?;
                    let mut f = std::fs::File::open(&path).map_err(|e| e.to_string())?;
                    let mut buf = Vec::new();
                    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                    zw.write_all(&buf).map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        }
        let mf_dir =
            find_manifest_dir(dir).ok_or_else(|| "扩展目录缺少 manifest.json".to_string())?;
        add_dir(&mut zw, &mf_dir, &mf_dir, opts)?;
        zw.finish().map_err(|e| e.to_string())?;
    }
    Ok(cur.into_inner())
}

pub(crate) fn find_manifest_dir(dir: &Path) -> Option<PathBuf> {
    if dir.join("manifest.json").is_file() {
        return Some(dir.to_path_buf());
    }
    let rd = std::fs::read_dir(dir).ok()?;
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() && p.join("manifest.json").is_file() {
            return Some(p);
        }
    }
    None
}

pub(crate) fn install_into_store(
    app: &SharedApp,
    store_id: &str,
    dir: &Path,
) -> Result<Extension, String> {
    let raw = zip_installed_dir(dir)?;
    let home = app.home().to_string_lossy().into_owned();
    let res = extmgr::unpack(
        &home,
        &raw,
        &extmgr::Options {
            source: ext_source::WEBSTORE.to_string(),
            source_url: extmgr::webstore_detail_url(store_id),
            id: store_id.to_ascii_lowercase(),
        },
    )
    .map_err(|e| e.to_string())?;
    let mut ext = res.extension;
    ext.crx_id = store_id.to_ascii_lowercase();
    if let Some(old) = app.store.get_extension(&ext.id) {
        ext.created_at = old.created_at;
    }
    app.store
        .put_extension(ext.clone())
        .map_err(|e| e.to_string())?;
    Ok(ext)
}

impl Drop for WebstoreBrowserSession {
    fn drop(&mut self) {
        if let Some(tx) = self.cancel_tx.get_mut().ok().and_then(|g| g.take()) {
            let _ = tx.send(());
        }
        if let Some(g) = self.child.get_mut().ok().and_then(|g| g.take())
            && let Ok(mut guard) = g.try_lock()
        {
            guard.kill();
        }
        if let Some(b) = self.proxy_bridge.get_mut().ok().and_then(|g| g.take()) {
            let _ = tokio::runtime::Handle::try_current()
                .map(|h| h.spawn(async move { b.close().await }));
        }
        let _ = std::fs::remove_dir_all(&self.profile_dir);
    }
}

fn set_state(session: &WebstoreBrowserSession, st: SessionState) {
    if let Ok(mut g) = session.state.lock() {
        *g = st;
    }
}

/// 解析要打开的商店起始页：默认 Chrome 网上应用店主页，传入合法商店 URL 或扩展 ID 则直达。
pub fn resolve_start_url(input: &str) -> String {
    let s = input.trim();
    if extmgr::valid_web_store_id(s) {
        return format!(
            "https://chromewebstore.google.com/detail/{}",
            s.to_ascii_lowercase()
        );
    }
    if s.starts_with("https://chromewebstore.google.com/")
        || s.starts_with("https://chrome.google.com/webstore")
    {
        return s.to_string();
    }
    "https://chromewebstore.google.com/".to_string()
}

fn resolve_browser_bin(app: &SharedApp) -> Option<String> {
    let root = whorl_kernel::kernel_root_dir(app.home());
    let managed = whorl_launcher::kernelpath::chrome_in(&root.to_string_lossy());
    if !managed.is_empty() && Path::new(&managed).is_file() {
        return Some(managed);
    }
    let kp = app.effective_kernel_path();
    if !kp.is_empty() && Path::new(&kp).is_file() {
        return Some(kp);
    }
    for env_key in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(env_key) {
            let p = PathBuf::from(base).join("Google/Chrome/Application/chrome.exe");
            if p.is_file() {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// 把桌面 UI 语言映射成 Chromium UI locale（中文 → zh-CN，英文 → en-US，其余保留或回退 zh-CN）。
pub(crate) fn browser_ui_locale(raw_lang: &str) -> String {
    let s = raw_lang.trim().replace('_', "-");
    if s.is_empty() {
        return "zh-CN".to_string();
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("zh") {
        return if lower.contains("tw") || lower.contains("hant") || lower.contains("hk") {
            "zh-TW".to_string()
        } else {
            "zh-CN".to_string()
        };
    }
    if lower.starts_with("en") {
        return "en-US".to_string();
    }
    s
}

fn accept_languages_for(locale: &str) -> String {
    let base = locale.split('-').next().unwrap_or(locale);
    if base.eq_ignore_ascii_case(locale) {
        locale.to_string()
    } else {
        format!("{locale},{base}")
    }
}

fn write_initial_prefs(profile_dir: &Path, locale: &str, rect: WindowRect) -> std::io::Result<()> {
    let default_dir = profile_dir.join("Default");
    std::fs::create_dir_all(&default_dir)?;
    let area = whorl_proc::window::cursor_monitor_work_area().unwrap_or(rect);
    let sw = (area.left + area.width).max(rect.left + rect.width);
    let sh = (area.top + area.height).max(rect.top + rect.height);
    let prefs = serde_json::json!({
        "intl": {
            "accept_languages": accept_languages_for(locale),
            "locale": { "requested": locale }
        },
        "browser": {
            "window_placement": {
                "left": rect.left,
                "top": rect.top,
                "right": rect.left + rect.width,
                "bottom": rect.top + rect.height,
                "maximized": false,
                "work_area_left": area.left,
                "work_area_top": area.top,
                "work_area_right": sw as i32,
                "work_area_bottom": sh as i32
            }
        }
    });
    let path = default_dir.join("Preferences");
    if path.exists() {
        return Ok(());
    }
    std::fs::write(path, serde_json::to_vec_pretty(&prefs).unwrap_or_default())
}

fn store_window_rect_for_area(area: WindowRect) -> WindowRect {
    if area.width <= 0 || area.height <= 0 {
        return WindowRect {
            left: 0,
            top: 0,
            width: STORE_WINDOW_W,
            height: STORE_WINDOW_H,
        };
    }
    // 按当前显示器工作区尺寸比例计算目标窗口（小屏自动缩小、大屏适度放大），并夹紧在屏幕内。
    let max_w = ((area.width as f32) * STORE_WINDOW_MAX_RATIO) as i32;
    let max_h = ((area.height as f32) * STORE_WINDOW_MAX_RATIO) as i32;
    let w = STORE_WINDOW_W.min(max_w).min(area.width - 24).max(360);
    let h = STORE_WINDOW_H.min(max_h).min(area.height - 24).max(360);
    WindowRect {
        left: area.left + ((area.width - w) / 2).max(0),
        top: area.top + ((area.height - h) / 2).max(0),
        width: w,
        height: h,
    }
}

fn centered_window_rect() -> WindowRect {
    let area = whorl_proc::window::cursor_monitor_work_area().unwrap_or_else(|| {
        let (sw, sh) = whorl_proc::primary_display_geometry().unwrap_or((1920, 1080));
        WindowRect {
            left: 0,
            top: 0,
            width: sw as i32,
            height: sh as i32,
        }
    });
    store_window_rect_for_area(area)
}

fn center_browser_windows(pid: u32, rect: WindowRect) -> bool {
    let mut matched_all = true;
    let mut any = false;
    if let Ok(wins) = whorl_proc::window::find_top_level_windows_for_pid(pid) {
        for w in wins {
            if w.rect.width < 400 || w.rect.height < 300 {
                continue;
            }
            any = true;
            let diff = (w.rect.left - rect.left).abs()
                + (w.rect.top - rect.top).abs()
                + (w.rect.width - rect.width).abs()
                + (w.rect.height - rect.height).abs();
            if diff > 4 {
                matched_all = false;
                let _ = whorl_proc::window::set_window_bounds(w.handle, rect);
            }
        }
    }
    any && matched_all
}

/// 清理 `<home>/webstore-browser/` 下上次异常退出遗留的临时 profile 目录。
fn clean_stale_sessions(home: &Path) {
    let root = home.join("webstore-browser");
    let active: std::collections::HashSet<PathBuf> = registry()
        .lock()
        .ok()
        .map(|m| m.values().map(|s| s.profile_dir.clone()).collect())
        .unwrap_or_default();
    if let Ok(rd) = std::fs::read_dir(&root) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() && !active.contains(&p) {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
    }
}

struct BrowserInstallListener {
    app: std::sync::Weak<crate::app::App>,
    target_window_id: String,
    session: std::sync::Weak<WebstoreBrowserSession>,
}

impl whorl_launcher::store_guard::StoreInstallListener for BrowserInstallListener {
    fn on_store_installed(&self, _window_id: &str, store_id: &str, ext: &Extension) {
        if !self.target_window_id.is_empty()
            && let Some(app_ref) = self.app.upgrade()
        {
            let wid = self.target_window_id.clone();
            let ext_clone = ext.clone();
            tokio::spawn(async move {
                bind_and_load_live(&app_ref, &wid, &ext_clone).await;
            });
        }
        if let Some(s) = self.session.upgrade() {
            set_state(&s, SessionState::Installed(Box::new(ext.clone())));
        }
        tracing::info!("[ext] 商店临时窗口复用扩展库 {store_id}（{}）", ext.name);
    }
}

/// 在已打开窗口里打开商店页并复用窗口已有的浏览器级管道 CDP 拦截。
/// 若窗口未运行或不是本进程以管道启动的实例则返回 false。
pub async fn open_store_in_running_window(app: &SharedApp, window_id: &str, url: &str) -> bool {
    let start_url = resolve_start_url(url);
    let Some(pc) = app.runtime().store_cdp(window_id) else {
        return false;
    };
    let target_ok = pc.create_target(&start_url).await.is_ok();
    if !target_ok {
        return false;
    }
    tracing::info!("[ext] 已在运行窗口 {window_id} 打开商店页并启用库内扩展去重拦截");
    true
}

/// 计算商店临时浏览器要传给 Chromium 的 `--proxy-server` 参数，并返回随会话保活的认证桥。
async fn resolve_store_proxy_arg(
    st: &whorl_model::Settings,
) -> Result<(Option<String>, Option<Arc<whorl_proxybridge::Bridge>>), AppError> {
    if !st.default_proxy_enabled {
        return Ok((None, None));
    }
    let proto = st.default_proxy_protocol.trim().to_ascii_lowercase();
    if proto == "system" {
        return Ok((None, None));
    }
    let mut p = whorl_model::Proxy {
        protocol: proto.clone(),
        host: st.default_proxy_host.trim().to_string(),
        port: st.default_proxy_port,
        username: st.default_proxy_username.clone(),
        password: st.default_proxy_password.clone(),
        ..Default::default()
    };
    crate::proxyvalidate::validate_proxy(&mut p)
        .map_err(|msg| AppError::bad_request(format!("默认代理配置无效: {msg}")))?;
    if p.has_auth() {
        let bridge = whorl_proxybridge::Bridge::start_with_scheme(
            &p.protocol,
            &p.host,
            u16::try_from(p.port).unwrap_or(0),
            &p.username,
            &p.password,
        )
        .await
        .map_err(|e| {
            AppError::new(
                axum::http::StatusCode::BAD_REQUEST,
                "proxy_bridge_failed",
                format!("默认代理认证桥启动失败: {e}"),
            )
        })?;
        let url = bridge.url();
        return Ok((
            Some(format!("--proxy-server={url}")),
            Some(Arc::new(bridge)),
        ));
    }
    Ok((Some(format!("--proxy-server={}", p.url())), None))
}

/// 打开真实商店浏览器并后台监听安装。返回会话 id。
pub async fn start_session(
    app: &SharedApp,
    url: &str,
    window_id: Option<&str>,
) -> Result<String, AppError> {
    let target_window_id = window_id.unwrap_or("").trim().to_string();
    if !target_window_id.is_empty() && app.store.get_window(&target_window_id).is_none() {
        return Err(AppError::not_found(format!(
            "环境不存在: {target_window_id}"
        )));
    }

    let bin = resolve_browser_bin(app).ok_or_else(|| {
        AppError::new(
            axum::http::StatusCode::BAD_REQUEST,
            "kernel_missing",
            "未找到可用的浏览器内核，请先在窗口页下载浏览器内核",
        )
    })?;

    let id = whorl_model::new_id("wsb").map_err(|e| {
        AppError::new(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
    })?;
    clean_stale_sessions(app.home());
    let profile_dir = session_profile_dir(app.home(), &id);
    std::fs::create_dir_all(&profile_dir).map_err(|e| {
        AppError::new(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            format!("创建商店临时目录失败: {e}"),
        )
    })?;
    let st = app.store.settings();
    let (proxy_arg, proxy_bridge) = resolve_store_proxy_arg(&st).await?;
    let locale = browser_ui_locale(&st.language);
    let rect = centered_window_rect();
    let _ = write_initial_prefs(&profile_dir, &locale, rect);
    let log_path = profile_dir.join("kernel.log");
    let mut args = vec![
        format!("--user-data-dir={}", profile_dir.to_string_lossy()),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-features=DisableLoadExtensionCommandLineSwitch".to_string(),
        format!("--lang={locale}"),
        format!("--window-size={},{}", rect.width, rect.height),
        format!("--window-position={},{}", rect.left, rect.top),
        "--new-window".to_string(),
    ];
    if let Some(arg) = proxy_arg {
        args.push(arg);
    }
    args.push(resolve_start_url(url));
    let spec = ChildSpec::new(&bin, args.clone())
        .stdout(&log_path)
        .stderr(&log_path);

    let spawned = whorl_proc::spawn_pipe_child(spec, args, Duration::from_secs(2)).await;
    let spawned = match spawned {
        Ok(s) => s,
        Err(e) => {
            if let Some(b) = proxy_bridge {
                b.close().await;
            }
            let _ = std::fs::remove_dir_all(&profile_dir);
            return Err(AppError::new(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "spawn_failed",
                format!("打开商店浏览器失败: {e}"),
            ));
        }
    };
    let whorl_proc::PipeSpawned {
        to_browser,
        from_browser,
        guard,
    } = spawned;
    let child_pid = guard.pid().unwrap_or(0);
    let pc = PipeCdp::new(from_browser, to_browser);
    let guard_arc = Arc::new(AsyncMutex::new(guard));

    let session = Arc::new(WebstoreBrowserSession {
        target_window_id: target_window_id.clone(),
        state: std::sync::Mutex::new(SessionState::Running),
        child: std::sync::Mutex::new(Some(guard_arc.clone())),
        profile_dir: profile_dir.clone(),
        cancel_tx: std::sync::Mutex::new(None),
        proxy_bridge: std::sync::Mutex::new(proxy_bridge),
    });
    if let Ok(mut map) = registry().lock() {
        map.insert(id.clone(), session.clone());
    }

    // 窗口出现后再校正一次位置与大小（Chromium 首启会忽略或覆盖部分窗口尺寸参数）。
    whorl_launcher::store_guard::spawn_crx_interceptor(
        pc.clone(),
        app.store.clone(),
        target_window_id.clone(),
        Arc::new(BrowserInstallListener {
            app: std::sync::Arc::downgrade(app),
            target_window_id: session.target_window_id.clone(),
            session: Arc::downgrade(&session),
        }),
    );

    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    if let Ok(mut g) = session.cancel_tx.lock() {
        *g = Some(cancel_tx);
    }

    let app_bg = app.clone();
    let session_bg = session.clone();
    let id_bg = id.clone();
    tokio::spawn(async move {
        let center_pid = child_pid;
        tokio::spawn(async move {
            // 只在启动初期（最多 8s）校正初始窗口位置，连续稳定后提前停止，避免抢用户拖动。
            let mut stable_hits = 0u8;
            for _ in 0..16 {
                if !whorl_proc::is_alive(center_pid) {
                    break;
                }
                if center_browser_windows(center_pid, rect) {
                    stable_hits += 1;
                    if stable_hits >= 4 {
                        break;
                    }
                } else {
                    stable_hits = 0;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });

        let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
        let ext_root = profile_dir.join("Default").join("Extensions");
        tokio::time::sleep(Duration::from_secs(4)).await;
        let baseline: std::collections::HashSet<String> =
            snapshot_dirs(&ext_root).into_keys().collect();
        loop {
            tokio::select! {
                _ = &mut cancel_rx => {
                    set_state(&session_bg, SessionState::Failed("商店窗口已取消".into()));
                    break;
                }
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
            let alive = whorl_proc::is_alive(child_pid);
            if !alive || tokio::time::Instant::now() >= deadline {
                set_state(
                    &session_bg,
                    SessionState::Failed("商店浏览器已关闭或超时未安装".into()),
                );
                break;
            }
            let now_dirs = snapshot_dirs(&ext_root);
            for (store_id, dir) in now_dirs {
                if baseline.contains(&store_id) || app_bg.store.get_extension(&store_id).is_some() {
                    continue;
                }
                if find_manifest_dir(&dir).is_none() {
                    continue;
                }
                tokio::time::sleep(Duration::from_millis(600)).await;
                match install_into_store(&app_bg, &store_id, &dir) {
                    Ok(ext) => {
                        tracing::info!(
                            "[ext] 商店浏览器捕获安装 {}（{} {}）",
                            store_id,
                            ext.name,
                            ext.version
                        );
                        whorl_launcher::store_guard::bind_extension_to_window(
                            &app_bg.store,
                            &session_bg.target_window_id,
                            &ext,
                        );
                        set_state(&session_bg, SessionState::Installed(Box::new(ext)));
                        break;
                    }
                    Err(e) => {
                        tracing::warn!("[ext] 捕获扩展 {store_id} 入库失败: {e}");
                    }
                }
            }
            if matches!(
                session_bg.state.lock().ok().map(|g| g.clone()),
                Some(SessionState::Installed(_))
            ) {
                break;
            }
        }

        pc.close();
        let bridge_to_close = session_bg
            .proxy_bridge
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some(b) = bridge_to_close {
            b.close().await;
        }
        let child_arc = session_bg.child.lock().ok().and_then(|mut g| g.take());
        let p = profile_dir.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(g) = child_arc {
                let _ = whorl_proc::window::post_close_windows_for_pid(child_pid);
                let mut guard = g.blocking_lock();
                let exited = tokio::runtime::Handle::current()
                    .block_on(guard.wait_timeout(Duration::from_secs(2)));
                if !exited {
                    guard.kill();
                    let _ = tokio::runtime::Handle::current()
                        .block_on(guard.wait_timeout(Duration::from_secs(2)));
                }
            }
            for _ in 0..8 {
                if std::fs::remove_dir_all(&p).is_ok() || !p.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            let root = p.parent().map(Path::to_path_buf);
            if let Some(r) = root {
                let empty = std::fs::read_dir(&r)
                    .map(|mut d| d.next().is_none())
                    .unwrap_or(false);
                if empty {
                    let _ = std::fs::remove_dir(&r);
                }
            }
        })
        .await;
        let id_keep = id_bg.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(120)).await;
            if let Ok(mut m) = registry().lock() {
                m.remove(&id_keep);
            }
        });
    });

    Ok(id)
}

/// 勾选到窗口（尊重 `pluginAll`）并尝试在运行中的窗口里立即热加载。
pub async fn bind_and_load_live(app: &SharedApp, window_id: &str, ext: &Extension) {
    if window_id.is_empty() {
        return;
    }
    whorl_launcher::store_guard::bind_extension_to_window(&app.store, window_id, ext);
    let plugin_all = app
        .store
        .get_window(window_id)
        .map(|w| w.plugin_all)
        .unwrap_or(false);
    live_load_if_running(app, window_id, ext, plugin_all).await;
}

/// 若窗口正在本进程内运行且有管道 CDP，则把扩展从库目录热加载进去（已在 profile 中安装的跳过）。
pub async fn live_load_if_running(
    app: &SharedApp,
    window_id: &str,
    ext: &Extension,
    _plugin_all: bool,
) {
    if ext.path.is_empty() {
        return;
    }
    if !ext.crx_id.is_empty() {
        let profile_ext = crate::runtime::profile_dir(app, window_id)
            .join("Default")
            .join("Extensions")
            .join(&ext.crx_id);
        if profile_ext.is_dir() {
            return;
        }
    }
    let Some(pc) = app.runtime().store_cdp(window_id) else {
        return;
    };
    if whorl_launcher::store_guard::live_load_from_library(&pc, &app.store, ext).await {
        tracing::info!("[ext] 运行窗口 {window_id} 已热加载库内扩展 {}", ext.id);
    }
}

pub async fn open_webstore_browser(
    State(app): State<SharedApp>,
    req: axum::extract::Request,
) -> Response {
    let body = crate::util::read_body(req).await.unwrap_or_default();
    let v: serde_json::Value = if body.is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_slice(&body).unwrap_or_else(|_| serde_json::json!({}))
    };
    let url = v
        .get("url")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let window_id = v
        .get("windowId")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if !window_id.is_empty() {
        if app.store.get_window(&window_id).is_none() {
            return AppError::not_found(format!("环境不存在: {window_id}")).into_response();
        }
        if open_store_in_running_window(&app, &window_id, &url).await {
            return ok(&serde_json::json!({
                "ok": true,
                "mode": "window",
                "windowId": window_id,
                "message": "已在窗口内打开商店"
            }));
        }
    }

    match start_session(&app, &url, Some(&window_id)).await {
        Ok(session_id) => ok(&serde_json::json!({
            "ok": true,
            "sessionId": session_id,
            "message": "商店浏览器已打开，请在窗口里安装扩展"
        })),
        Err(e) => e.into_response(),
    }
}

pub async fn poll_webstore_browser(
    State(_app): State<SharedApp>,
    req: axum::extract::Request,
) -> Response {
    let body = crate::util::read_body(req).await.unwrap_or_default();
    let sid = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("sessionId")
                .and_then(|x| x.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    let session = registry().lock().ok().and_then(|m| m.get(&sid).cloned());
    let Some(s) = session else {
        return AppError::not_found("商店安装会话不存在").into_response();
    };
    match s.state.lock().ok().map(|g| g.clone()) {
        Some(SessionState::Running) => ok(&serde_json::json!({"status": "running"})),
        Some(SessionState::Installed(ext)) => ok(&serde_json::json!({
            "status": "installed",
            "storeId": ext.crx_id,
            "extension": crate::routes_extensions::ext_view(&ext)
        })),
        Some(SessionState::Failed(msg)) => {
            ok(&serde_json::json!({"status": "closed", "error": msg}))
        }
        None => ok(&serde_json::json!({"status": "running"})),
    }
}

pub async fn cancel_webstore_browser(
    State(_app): State<SharedApp>,
    req: axum::extract::Request,
) -> Response {
    let body = crate::util::read_body(req).await.unwrap_or_default();
    let sid = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("sessionId")
                .and_then(|x| x.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    if let Ok(mut map) = registry().lock()
        && let Some(s) = map.remove(&sid)
    {
        drop(s);
    }
    ok(&serde_json::json!({"ok": true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_store_urls_and_ids() {
        assert_eq!(
            resolve_start_url("cjpalhdlnbpafiamejdnhcphjbkeiagm"),
            "https://chromewebstore.google.com/detail/cjpalhdlnbpafiamejdnhcphjbkeiagm"
        );
        assert_eq!(
            resolve_start_url("https://chromewebstore.google.com/search/ad"),
            "https://chromewebstore.google.com/search/ad"
        );
        assert_eq!(resolve_start_url(""), "https://chromewebstore.google.com/");
    }

    #[test]
    fn store_window_rect_adapts_to_any_monitor_size_and_position() {
        let r1 = store_window_rect_for_area(WindowRect {
            left: 0,
            top: 0,
            width: 2048,
            height: 1104,
        });
        assert_eq!(
            r1,
            WindowRect {
                left: 544,
                top: 202,
                width: 960,
                height: 700
            }
        );
        // Secondary monitor offset to the right and lower: center relative to that monitor
        let r2 = store_window_rect_for_area(WindowRect {
            left: 2048,
            top: 360,
            width: 1920,
            height: 1032,
        });
        assert_eq!(r2.left + r2.width / 2, 2048 + 960);
        assert_eq!(r2.top + r2.height / 2, 360 + 516);
        // Tiny laptop screen 1280x680 work area -> shrinks to fit inside
        let r3 = store_window_rect_for_area(WindowRect {
            left: 0,
            top: 0,
            width: 1280,
            height: 680,
        });
        assert!(r3.width <= (1280_f32 * STORE_WINDOW_MAX_RATIO) as i32);
        assert!(r3.height <= (680_f32 * STORE_WINDOW_MAX_RATIO) as i32);
        assert!(r3.left >= 0 && r3.top >= 0);
        assert!(r3.left + r3.width <= 1280);
        assert!(r3.top + r3.height <= 680);
    }

    #[test]
    fn default_proxy_arg_is_independent_and_optional() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut st = whorl_model::Settings::default();
        rt.block_on(async {
            let (arg, bridge) = resolve_store_proxy_arg(&st).await.unwrap();
            assert!(arg.is_none() && bridge.is_none());

            st.default_proxy_enabled = true;
            st.default_proxy_protocol = "socks5".into();
            st.default_proxy_host = "127.0.0.1".into();
            st.default_proxy_port = 1080;
            let (arg, bridge) = resolve_store_proxy_arg(&st).await.unwrap();
            assert_eq!(
                arg.as_deref(),
                Some("--proxy-server=socks5://127.0.0.1:1080")
            );
            assert!(bridge.is_none());

            st.default_proxy_protocol = "http".into();
            st.default_proxy_username = "u".into();
            st.default_proxy_password = "p".into();
            let (arg, bridge) = resolve_store_proxy_arg(&st).await.unwrap();
            let arg = arg.unwrap();
            assert!(arg.starts_with("--proxy-server=http://127.0.0.1:"));
            assert!(!arg.contains("127.0.0.1:7890"));
            bridge.unwrap().close().await;

            st.default_proxy_protocol = "system".into();
            let (arg, bridge) = resolve_store_proxy_arg(&st).await.unwrap();
            assert!(arg.is_none() && bridge.is_none());

            st.default_proxy_protocol = "http".into();
            st.default_proxy_host = String::new();
            assert!(resolve_store_proxy_arg(&st).await.is_err());
        });
    }

    #[test]
    fn maps_desktop_language_to_browser_ui_locale() {
        assert_eq!(browser_ui_locale(""), "zh-CN");
        assert_eq!(browser_ui_locale("zh-CN"), "zh-CN");
        assert_eq!(browser_ui_locale("zh_TW"), "zh-TW");
        assert_eq!(browser_ui_locale("en-US"), "en-US");
        assert_eq!(browser_ui_locale("en"), "en-US");
        assert_eq!(accept_languages_for("zh-CN"), "zh-CN,zh");
        assert_eq!(accept_languages_for("en-US"), "en-US,en");
    }

    #[test]
    fn packs_installed_chrome_extension_dir_into_valid_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp
            .path()
            .join("Default/Extensions/cjpalhdlnbpafiamejdnhcphjbkeiagm/1.0_0");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("manifest.json"),
            br#"{"manifest_version":3,"name":"uBlock Origin","version":"1.0"}"#,
        )
        .unwrap();
        std::fs::write(d.join("bg.js"), b"console.log(1);").unwrap();
        let zip_bytes = zip_installed_dir(&d).unwrap();
        let unpack_res = extmgr::unpack(
            tmp.path().to_str().unwrap(),
            &zip_bytes,
            &extmgr::Options {
                source: ext_source::WEBSTORE.to_string(),
                source_url: String::new(),
                id: "cjpalhdlnbpafiamejdnhcphjbkeiagm".to_string(),
            },
        )
        .unwrap();
        assert_eq!(unpack_res.extension.id, "cjpalhdlnbpafiamejdnhcphjbkeiagm");
        assert_eq!(unpack_res.extension.name, "uBlock Origin");
        assert_eq!(
            unpack_res
                .extension
                .path
                .replace('\\', "/")
                .rsplit('/')
                .next()
                .unwrap(),
            "cjpalhdlnbpafiamejdnhcphjbkeiagm"
        );
    }
}
