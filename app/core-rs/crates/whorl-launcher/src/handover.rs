//! 人机协同接管（HITL）：同 Profile 无损切换 `headless ↔ headful`。
//!
//! 无损流程：采集标签页与激活索引 → 优雅关闭当前进程（落盘并保留待移交临时 profile）
//! → 同 profile 按目标模式重新拉起并恢复标签页（切有头时默认置前）。

use std::time::Duration;

use serde::Serialize;
use whorl_extctl::TabInfo;
use whorl_model::{Proxy, Window};

use crate::{LauncherError, Manager, OpenOptions, Session};

const HANDOVER_OP_TIMEOUT: Duration = Duration::from_secs(5);

/// 一次人机接管的状态摘要（标签页列表、激活索引与切换后的会话句柄）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoverState {
    /// 窗口 id。
    pub window_id: String,
    /// 复用的 profile 目录。
    pub user_data_dir: String,
    /// 当前模式是否无头。
    pub headless: bool,
    /// 接管时保存的全部标签页 URL（顺序与标签顺序一致）。
    pub tabs: Vec<String>,
    /// 接管时激活的标签索引（0-based）。
    pub active_index: usize,
    /// 关联代理 id（空串 = 直连）。
    pub proxy_id: String,
    /// 本次采集/切换时间（unix 毫秒）。
    pub at: i64,
    /// 切换后的新会话句柄。
    #[serde(skip)]
    pub session: Session,
}

fn is_internal_probe_url(url: &str) -> bool {
    let trimmed = url.trim();
    let base = trimmed
        .split(['?', '#'])
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if base == "/probe" {
        return true;
    }
    let lower = base.to_ascii_lowercase();
    (lower.starts_with("http://127.0.0.1:")
        || lower.starts_with("http://localhost:")
        || lower.starts_with("http://[::1]:"))
        && lower.ends_with("/probe")
}

fn is_blank_or_empty(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower == "about:blank"
        || lower.starts_with("about:blank#")
        || lower.starts_with("about:blank?")
}

fn is_http_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// 过滤待移交的标签页列表，按 `TabInfo.index` 保留顺序并修正 `active_index`。
///
/// 丢弃空串、本机 `/probe` 探针页与 `about:blank`；全空时回退到合法 `fallback_url` 或 `"about:blank"`。
#[must_use]
pub fn filter_handover_tabs(tabs: &[TabInfo], fallback_url: &str) -> (Vec<String>, usize) {
    let mut ordered: Vec<&TabInfo> = tabs.iter().collect();
    ordered.sort_by_key(|t| t.index);

    let mut urls = Vec::with_capacity(ordered.len());
    let mut active_index: Option<usize> = None;
    for tab in ordered {
        let u = tab.url.trim();
        if is_blank_or_empty(u) || is_internal_probe_url(u) {
            continue;
        }
        if tab.active && active_index.is_none() {
            active_index = Some(urls.len());
        }
        urls.push(u.to_string());
    }

    if urls.is_empty() {
        let fb = fallback_url.trim();
        if !is_blank_or_empty(fb) && !is_internal_probe_url(fb) {
            return (vec![fb.to_string()], 0);
        }
        return (vec!["about:blank".to_string()], 0);
    }
    (urls, active_index.unwrap_or(0))
}

async fn collect_tabs(session: &Session, fallback_url: &str) -> (Vec<String>, usize) {
    if let Some(ctl) = session.ext_ctl()
        && ctl.is_control_connected()
    {
        match tokio::time::timeout(HANDOVER_OP_TIMEOUT, ctl.tabs_list()).await {
            Ok(Ok(tabs)) => return filter_handover_tabs(&tabs, fallback_url),
            Ok(Err(e)) => {
                tracing::debug!(target: "handover", id = %session.window_id, "tabs_list 失败: {e}");
            }
            Err(_) => {
                tracing::debug!(target: "handover", id = %session.window_id, "tabs_list 超时");
            }
        }
    }

    if let Some(cdp) = session.cdp()
        && let Ok(Ok(targets)) = tokio::time::timeout(HANDOVER_OP_TIMEOUT, cdp.get_targets()).await
    {
        let tabs: Vec<TabInfo> = targets
            .into_iter()
            .filter(|t| t.target_type == "page" && t.title != whorl_cdp::PROBE_TARGET_TITLE)
            .enumerate()
            .map(|(idx, t)| TabInfo {
                id: i64::try_from(idx).unwrap_or(0),
                window_id: 0,
                index: i64::try_from(idx).unwrap_or(0),
                url: t.url,
                title: t.title,
                active: idx == 0,
            })
            .collect();
        return filter_handover_tabs(&tabs, fallback_url);
    }

    filter_handover_tabs(&[], fallback_url)
}

async fn restore_tabs(window_id: &str, session: &Session, tabs: &[String], active_index: usize) {
    let Some(first) = tabs.first() else {
        return;
    };
    let need_extra = tabs.len() > 1;
    let need_first_nav = !is_http_url(first) && !is_blank_or_empty(first);
    if !need_extra && !need_first_nav {
        return;
    }

    let Some(ctl) = session.ext_ctl() else {
        return;
    };
    if let Err(e) = ctl.wait_control_ready(HANDOVER_OP_TIMEOUT).await {
        tracing::warn!(target: "handover", id = %window_id, "控制面就绪失败，跳过多标签恢复: {e}");
        return;
    }

    if need_first_nav {
        let _ = tokio::time::timeout(HANDOVER_OP_TIMEOUT, ctl.navigate(first)).await;
    }
    if !need_extra {
        return;
    }

    let first_id = tokio::time::timeout(HANDOVER_OP_TIMEOUT, ctl.tabs_list())
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|mut list| {
            list.sort_by_key(|t| t.index);
            list.iter()
                .find(|t| !is_internal_probe_url(&t.url))
                .or_else(|| list.first())
                .map(|t| t.id)
        });
    let mut tab_ids = Vec::with_capacity(tabs.len());
    tab_ids.push(first_id);

    for url in &tabs[1..] {
        match tokio::time::timeout(HANDOVER_OP_TIMEOUT, ctl.tab_new(url)).await {
            Ok(Ok(info)) => tab_ids.push(Some(info.id)),
            Ok(Err(e)) => {
                tracing::warn!(target: "handover", id = %window_id, url = %url, "恢复标签失败: {e}");
                tab_ids.push(None);
            }
            Err(_) => {
                tracing::warn!(target: "handover", id = %window_id, url = %url, "恢复标签超时");
                tab_ids.push(None);
            }
        }
    }
    if let Some(Some(target_id)) = tab_ids.get(active_index) {
        let _ = tokio::time::timeout(HANDOVER_OP_TIMEOUT, ctl.tab_activate(*target_id)).await;
    }
}

async fn handover_mode(
    mgr: &Manager,
    w: &Window,
    p: Option<&Proxy>,
    session: &Session,
    target_headless: bool,
    no_activate: bool,
) -> Result<HandoverState, LauncherError> {
    let (tabs, active_index) = collect_tabs(session, &w.startup_url).await;

    // 先摘出临时 profile 登记（避免 close 删掉待移交目录），再优雅关闭原会话落盘。
    let preserved_ephemeral = mgr.take_ephemeral_profile(&w.id);
    let prev_dir = if !session.user_data_dir.is_empty() {
        session.user_data_dir.clone()
    } else if let Some(ref dir) = preserved_ephemeral {
        dir.to_string_lossy().into_owned()
    } else {
        mgr.profile_dir(&w.id)
    };

    match mgr.close(&w.id).await {
        Ok(()) | Err(LauncherError::WindowNotRunning(_)) => {}
        Err(e) => {
            if let Some(dir) = preserved_ephemeral {
                mgr.register_ephemeral_profile(&w.id, dir);
            }
            return Err(e);
        }
    }

    let mut launch_w = w.clone();
    if let Some(first) = tabs.first()
        && is_http_url(first)
    {
        launch_w.startup_url = first.clone();
    }
    let mut opts = OpenOptions::default()
        .with_headless(target_headless)
        .with_no_activate(no_activate)
        .with_control(true);
    if let Some(dir) = preserved_ephemeral {
        opts = opts.with_ephemeral_profile_dir(dir);
    }
    let new_session = mgr.open(&launch_w, p, opts).await?;

    restore_tabs(&w.id, &new_session, &tabs, active_index).await;
    if !target_headless && !no_activate {
        let pid = new_session.pid;
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(wins) = crate::deps::proc_::window::find_top_level_windows_for_pid(pid)
                && let Some(main_win) = wins.first()
            {
                let _ = crate::deps::proc_::window::bring_window_to_front(main_win.handle);
            }
        })
        .await;
    }

    let user_data_dir = if !new_session.user_data_dir.is_empty() {
        new_session.user_data_dir.clone()
    } else {
        prev_dir
    };
    let proxy_id = p
        .map(|px| px.id.clone())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| w.proxy_id.clone());

    Ok(HandoverState {
        window_id: w.id.clone(),
        user_data_dir,
        headless: target_headless,
        tabs,
        active_index,
        proxy_id,
        at: whorl_model::now_millis(),
        session: new_session,
    })
}

/// 启动成功后 best-effort 将 `pid` 关联的顶层窗口置到后台且不抢焦点（`no_activate`）。
pub(crate) async fn background_windows_for_pid(pid: u32) {
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(wins) = crate::deps::proc_::window::find_top_level_windows_for_pid(pid) {
            for win in wins {
                let _ = crate::deps::proc_::window::send_window_to_background(win.handle);
            }
        }
    })
    .await;
}

/// `open` 有头前台模式启动或复用实例后，把浏览器主窗口切到前台并脱离管理 UI 遮挡。
pub(crate) async fn bring_windows_to_front(pid: u32) {
    let _ = tokio::task::spawn_blocking(move || {
        for _ in 0..25 {
            if let Ok(wins) = crate::deps::proc_::window::find_top_level_windows_for_pid(pid)
                && let Some(main_win) = wins.first()
            {
                let _ = crate::deps::proc_::window::bring_window_to_front(main_win.handle);
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    })
    .await;
}

/// 进程退出且无其它存活运行态占用时递归清理一次性临时 profile 目录。
pub(crate) fn remove_ephemeral_dir_if_unused(home: &str, dir: &std::path::Path, exited_pid: i64) {
    if dir.as_os_str().is_empty() {
        return;
    }
    if exited_pid > 0 && !crate::graceful::wait_gone(exited_pid, Duration::from_millis(800)) {
        return;
    }
    let dir_s = dir.to_string_lossy();
    let in_use = crate::runtime::list_runtime(home).into_iter().any(|r| {
        r.pid != exited_pid && r.user_data_dir == dir_s && crate::runtime::pid_alive(r.pid)
    });
    if !in_use {
        for attempt in 0..12 {
            match std::fs::remove_dir_all(dir) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(_) if attempt < 11 => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => {
                    tracing::warn!(
                        target: "handover",
                        dir = %dir.display(),
                        error = %e,
                        "清理临时 profile 目录失败"
                    );
                }
            }
        }
    }
}

/// 将正在运行的无头会话切换到同 Profile 的有头窗口，恢复标签页并置前供人工处理。
///
/// # Errors
/// 标签页采集失败、优雅关闭失败或同 Profile 重启失败时返回 [`LauncherError`]。
pub async fn handover_to_headful(
    mgr: &Manager,
    w: &Window,
    p: Option<&Proxy>,
    session: &Session,
) -> Result<HandoverState, LauncherError> {
    handover_mode(mgr, w, p, session, false, false).await
}

/// 切换到同 Profile 的有头窗口，最小化启动并恢复标签页。
///
/// # Errors
/// 标签页采集失败、优雅关闭失败或同 Profile 重启失败时返回 [`LauncherError`]。
pub async fn handover_to_headful_in_background(
    mgr: &Manager,
    w: &Window,
    p: Option<&Proxy>,
    session: &Session,
) -> Result<HandoverState, LauncherError> {
    handover_mode(mgr, w, p, session, false, true).await
}

/// 人工处理完成后，将当前有头会话切回同 Profile 的无头模式并恢复标签页交回自动化。
///
/// # Errors
/// 标签页采集失败、优雅关闭失败或同 Profile 无头重启失败时返回 [`LauncherError`]。
pub async fn handover_to_headless(
    mgr: &Manager,
    w: &Window,
    p: Option<&Proxy>,
    session: &Session,
) -> Result<HandoverState, LauncherError> {
    handover_mode(mgr, w, p, session, true, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_ephemeral_profile_preserves_dir_during_close_until_re_registered() {
        let home = tempfile::tempdir().expect("home");
        let eph_root = tempfile::tempdir().expect("eph");
        let eph_dir = eph_root.path().join("eph_handover");
        std::fs::create_dir_all(&eph_dir).expect("mkdir");
        std::fs::write(eph_dir.join("Cookies"), b"cookie-data").expect("write");

        let mgr = Manager::new(home.path(), "no-such-kernel");
        mgr.register_ephemeral_profile("w_ho", eph_dir.clone());

        let taken = mgr.take_ephemeral_profile("w_ho").expect("taken");
        assert_eq!(taken, eph_dir);
        mgr.cleanup_ephemeral_after_exit("w_ho", &eph_dir.to_string_lossy(), 0);
        assert!(eph_dir.join("Cookies").exists(), "移交期间不得删除临时目录");

        mgr.register_ephemeral_profile("w_ho", taken);
        mgr.cleanup_ephemeral_after_exit("w_ho", &eph_dir.to_string_lossy(), 0);
        assert!(!eph_dir.exists(), "新会话关闭后应彻底删除临时目录");
    }
}
