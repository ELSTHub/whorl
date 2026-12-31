//! 统一拟人输入后端抽象：`CdpInputBackend`（跨平台 CDP `Input.*`）与系统原生输入后端
//! （Windows `SendInput`，后续可扩展 macOS `CGEvent` / Linux `libei`/`uinput`）。
//!
//! 坐标约定：所有输入后端接收的都是**视口 CSS 像素坐标**；`OsInputBackend` 通过注入的
//! `ViewportOriginProvider` 把 CSS 坐标换算成屏幕物理像素后调用系统输入 API。
//! `OsInputBackend` 在投递鼠标点击前校验屏幕落点所属窗口 PID 与目标浏览器 PID 一致，
//! 防止窗口被遮挡或最小化时误点/误输入到无关窗口。

#![allow(unsafe_code)]

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::error::CdpError;
use crate::human_input::{HumanInput, Point, Rect};
#[cfg(windows)]
use crate::human_input::{
    HumanInputConfig, SplitMix64, plan_mouse_trajectory, plan_typing_plan, sample_point_in_rect,
    scaled_ms,
};

/// 视口 CSS `(0, 0)` 对应的屏幕物理像素坐标 `(x, y)` 与 CSS→物理缩放系数 `scale`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportOrigin {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

impl ViewportOrigin {
    pub fn to_screen(&self, css: Point) -> Point {
        Point {
            x: self.x + css.x * self.scale,
            y: self.y + css.y * self.scale,
        }
    }
}

/// 异步解析当前页面视口的屏幕物理原点（一般由调用方通过扩展/窗口 API 获取）。
pub type ViewportOriginProvider = Arc<
    dyn Fn() -> Pin<Box<dyn Future<Output = Result<ViewportOrigin, String>> + Send>> + Send + Sync,
>;

#[derive(Debug, thiserror::Error)]
pub enum InputBackendError {
    #[error("CDP input failed: {0}")]
    Cdp(#[from] CdpError),
    #[error("OS input unavailable: {0}")]
    OsUnavailable(String),
    #[error("OS input target mismatch: {0}")]
    TargetMismatch(String),
    #[error("OS input backend is not supported on this platform")]
    UnsupportedPlatform,
}

pub type InputResult<T> = Result<T, InputBackendError>;
type BoxInputFuture<'a, T> = Pin<Box<dyn Future<Output = InputResult<T>> + Send + 'a>>;

/// 输入后端名称（用于日志与返回体标记）。
pub trait InputBackend: Send + Sync {
    fn backend_name(&self) -> &'static str;

    fn move_to<'a>(&'a self, target: Point) -> BoxInputFuture<'a, Point>;
    fn hover_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point>;
    fn click_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point>;
    fn type_text<'a>(&'a self, text: &'a str) -> BoxInputFuture<'a, ()>;
    fn press_key<'a>(&'a self, key: &'a str) -> BoxInputFuture<'a, ()>;
    fn scroll<'a>(
        &'a self,
        delta_x: f64,
        delta_y: f64,
        at: Option<Point>,
    ) -> BoxInputFuture<'a, ()>;
}

/// 跨平台默认实现：基于零域启用 `HumanInput` 的 CDP 输入。
pub struct CdpInputBackend {
    pub human_input: Arc<HumanInput>,
}

impl CdpInputBackend {
    pub fn new(human_input: Arc<HumanInput>) -> Self {
        Self { human_input }
    }
}

impl InputBackend for CdpInputBackend {
    fn backend_name(&self) -> &'static str {
        "cdp"
    }

    fn move_to<'a>(&'a self, target: Point) -> BoxInputFuture<'a, Point> {
        Box::pin(async move { self.human_input.move_to(target).await.map_err(Into::into) })
    }

    fn hover_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point> {
        Box::pin(async move { self.human_input.hover_rect(rect).await.map_err(Into::into) })
    }

    fn click_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point> {
        Box::pin(async move { self.human_input.click_rect(rect).await.map_err(Into::into) })
    }

    fn type_text<'a>(&'a self, text: &'a str) -> BoxInputFuture<'a, ()> {
        Box::pin(async move { self.human_input.type_text(text).await.map_err(Into::into) })
    }

    fn press_key<'a>(&'a self, key: &'a str) -> BoxInputFuture<'a, ()> {
        Box::pin(async move { self.human_input.press_key(key).await.map_err(Into::into) })
    }

    fn scroll<'a>(
        &'a self,
        delta_x: f64,
        delta_y: f64,
        at: Option<Point>,
    ) -> BoxInputFuture<'a, ()> {
        Box::pin(async move {
            self.human_input
                .scroll(delta_x, delta_y, at)
                .await
                .map_err(Into::into)
        })
    }
}

/// 组合后端：优先走系统输入，在 `OsUnavailable` / `UnsupportedPlatform` 或窗口被遮挡等场景回退到 CDP。
pub struct FallbackInputBackend {
    pub primary: Arc<dyn InputBackend>,
    pub fallback: Arc<dyn InputBackend>,
}

impl InputBackend for FallbackInputBackend {
    fn backend_name(&self) -> &'static str {
        "auto"
    }

    fn move_to<'a>(&'a self, target: Point) -> BoxInputFuture<'a, Point> {
        Box::pin(async move {
            match self.primary.move_to(target).await {
                Ok(p) => Ok(p),
                Err(_) => self.fallback.move_to(target).await,
            }
        })
    }

    fn hover_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point> {
        Box::pin(async move {
            match self.primary.hover_rect(rect).await {
                Ok(p) => Ok(p),
                Err(_) => self.fallback.hover_rect(rect).await,
            }
        })
    }

    fn click_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point> {
        Box::pin(async move {
            match self.primary.click_rect(rect).await {
                Ok(p) => Ok(p),
                Err(_) => self.fallback.click_rect(rect).await,
            }
        })
    }

    fn type_text<'a>(&'a self, text: &'a str) -> BoxInputFuture<'a, ()> {
        Box::pin(async move {
            if let Err(e) = self.primary.type_text(text).await {
                if matches!(
                    e,
                    InputBackendError::OsUnavailable(_)
                        | InputBackendError::TargetMismatch(_)
                        | InputBackendError::UnsupportedPlatform
                ) {
                    return self.fallback.type_text(text).await;
                }
                return Err(e);
            }
            Ok(())
        })
    }

    fn press_key<'a>(&'a self, key: &'a str) -> BoxInputFuture<'a, ()> {
        Box::pin(async move {
            if let Err(e) = self.primary.press_key(key).await {
                if matches!(
                    e,
                    InputBackendError::OsUnavailable(_)
                        | InputBackendError::TargetMismatch(_)
                        | InputBackendError::UnsupportedPlatform
                ) {
                    return self.fallback.press_key(key).await;
                }
                return Err(e);
            }
            Ok(())
        })
    }

    fn scroll<'a>(
        &'a self,
        delta_x: f64,
        delta_y: f64,
        at: Option<Point>,
    ) -> BoxInputFuture<'a, ()> {
        Box::pin(async move {
            match self.primary.scroll(delta_x, delta_y, at).await {
                Ok(()) => Ok(()),
                Err(_) => self.fallback.scroll(delta_x, delta_y, at).await,
            }
        })
    }
}

/// 浏览器渲染视口在屏幕物理像素坐标系下的有效客户区矩形 `[left, right) x [top, bottom)`。
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScreenRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[cfg(any(windows, test))]
impl ScreenRect {
    fn is_valid(self) -> bool {
        self.right > self.left && self.bottom > self.top
    }

    fn contains_point(self, p: Point) -> bool {
        if !self.is_valid() || !p.x.is_finite() || !p.y.is_finite() {
            return false;
        }
        p.x >= f64::from(self.left)
            && p.x < f64::from(self.right)
            && p.y >= f64::from(self.top)
            && p.y < f64::from(self.bottom)
    }

    fn clamp_point(self, p: Point) -> Point {
        if !self.is_valid() {
            return p;
        }
        let min_x = f64::from(self.left);
        let min_y = f64::from(self.top);
        let max_x = f64::from(self.right - 1);
        let max_y = f64::from(self.bottom - 1);
        Point {
            x: if p.x.is_finite() {
                p.x.clamp(min_x, max_x)
            } else {
                min_x
            },
            y: if p.y.is_finite() {
                p.y.clamp(min_y, max_y)
            } else {
                min_y
            },
        }
    }
}

#[cfg(any(windows, test))]
fn validate_css_target_in_rect(
    target_css: Point,
    origin: ViewportOrigin,
    viewport: ScreenRect,
) -> Result<(Point, i32, i32), String> {
    if !target_css.x.is_finite() || !target_css.y.is_finite() {
        return Err(format!(
            "CSS target ({}, {}) is not finite",
            target_css.x, target_css.y
        ));
    }
    if target_css.x < 0.0 || target_css.y < 0.0 {
        return Err(format!(
            "CSS target ({:.1}, {:.1}) is negative (outside viewport)",
            target_css.x, target_css.y
        ));
    }
    if !origin.x.is_finite()
        || !origin.y.is_finite()
        || !origin.scale.is_finite()
        || origin.scale <= 0.0
    {
        return Err(format!(
            "invalid viewport origin ({}, {}, scale={})",
            origin.x, origin.y, origin.scale
        ));
    }
    if !viewport.is_valid() {
        return Err(format!(
            "browser viewport client rect is empty: ({}, {})..({}, {})",
            viewport.left, viewport.top, viewport.right, viewport.bottom
        ));
    }
    let screen = origin.to_screen(target_css);
    if !viewport.contains_point(screen) {
        return Err(format!(
            "screen target ({:.1}, {:.1}) from CSS ({:.1}, {:.1}) is outside browser viewport rect ({}, {})..({}, {})",
            screen.x,
            screen.y,
            target_css.x,
            target_css.y,
            viewport.left,
            viewport.top,
            viewport.right,
            viewport.bottom
        ));
    }
    Ok((screen, screen.x.floor() as i32, screen.y.floor() as i32))
}

#[cfg(any(windows, test))]
fn verify_pid_match(expected_pid: u32, actual_pid: u32, context: &str) -> Result<(), String> {
    if expected_pid == 0 || actual_pid != expected_pid {
        return Err(format!(
            "{context} belongs to pid {actual_pid}, expected browser pid {expected_pid}"
        ));
    }
    Ok(())
}

// Only a successful press owns a release. Focus may change during the hold.
#[cfg(any(windows, test))]
fn paired_click(
    press: impl FnOnce() -> InputResult<()>,
    hold: impl FnOnce(),
    release: impl FnOnce() -> InputResult<()>,
) -> InputResult<()> {
    press()?;
    hold();
    release()
}

/// Windows 系统原生输入后端（`SendInput`）：事件从系统输入流进入，与物理键盘鼠标同源。
#[cfg(windows)]
pub struct OsInputBackend {
    pub pid: u32,
    pub origin_provider: ViewportOriginProvider,
    cursor: std::sync::Mutex<Point>,
    rng: std::sync::Mutex<SplitMix64>,
    config: HumanInputConfig,
}

#[cfg(windows)]
impl OsInputBackend {
    pub fn new(pid: u32, origin_provider: ViewportOriginProvider) -> Self {
        Self {
            pid,
            origin_provider,
            cursor: std::sync::Mutex::new(Point { x: 640.0, y: 360.0 }),
            rng: std::sync::Mutex::new(SplitMix64::from_entropy()),
            config: HumanInputConfig::default(),
        }
    }

    fn lock_cursor(&self) -> std::sync::MutexGuard<'_, Point> {
        self.cursor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn next_plan(&self) -> SplitMix64 {
        let mut rng = self
            .rng
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        SplitMix64::new(rng.next_u64())
    }

    async fn origin(&self) -> InputResult<ViewportOrigin> {
        (self.origin_provider)()
            .await
            .map_err(InputBackendError::OsUnavailable)
    }

    async fn resolve_validated_screen_target(
        &self,
        target_css: Point,
    ) -> InputResult<(ScreenRect, Point, i32, i32)> {
        let origin = self.origin().await?;
        let pid = self.pid;
        let viewport = tokio::task::spawn_blocking(move || win32::render_viewport_screen_rect(pid))
            .await
            .map_err(|e| InputBackendError::OsUnavailable(e.to_string()))?
            .map_err(InputBackendError::TargetMismatch)?;
        let (target_screen, sx, sy) = validate_css_target_in_rect(target_css, origin, viewport)
            .map_err(InputBackendError::TargetMismatch)?;
        Ok((viewport, target_screen, sx, sy))
    }

    async fn move_css(&self, target_css: Point) -> InputResult<Point> {
        let (viewport, target_screen, sx, sy) =
            self.resolve_validated_screen_target(target_css).await?;
        let pid = self.pid;
        tokio::task::spawn_blocking(move || {
            win32::verify_foreground_pid(pid)?;
            win32::verify_point_belongs_to_pid(pid, sx, sy)?;
            Ok::<(), String>(())
        })
        .await
        .map_err(|e| InputBackendError::OsUnavailable(e.to_string()))?
        .map_err(InputBackendError::TargetMismatch)?;

        let from_screen = {
            let mut cur = self.lock_cursor();
            if !cur.x.is_finite() || (cur.x - target_screen.x).abs() > 4000.0 {
                let cur_now = win32::cursor_pos().unwrap_or(target_screen);
                *cur = cur_now;
            }
            viewport.clamp_point(*cur)
        };
        let traj = {
            let mut rng = self.next_plan();
            plan_mouse_trajectory(from_screen, target_screen, &self.config, &mut rng)
        };
        for (p, delay_ms) in traj {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            let clamped = viewport.clamp_point(p);
            let step_x = clamped.x.round() as i32;
            let step_y = clamped.y.round() as i32;
            win32::move_abs(self.pid, step_x, step_y)?;
            let mut cur = self.lock_cursor();
            cur.x = clamped.x;
            cur.y = clamped.y;
        }
        Ok(target_css)
    }

    async fn ensure_foreground(&self, sx: i32, sy: i32) -> InputResult<()> {
        tokio::task::spawn_blocking({
            let pid = self.pid;
            move || win32::focus_window_if_belongs_to_pid(pid, sx, sy)
        })
        .await
        .map_err(|e| InputBackendError::OsUnavailable(e.to_string()))?
        .map_err(InputBackendError::TargetMismatch)
    }

    async fn click_css(&self, rect: Rect) -> InputResult<Point> {
        let target_css = {
            let mut rng = self.next_plan();
            sample_point_in_rect(rect, &mut rng)
        };
        let (_, _, sx, sy) = self.resolve_validated_screen_target(target_css).await?;
        self.ensure_foreground(sx, sy).await?;
        self.move_css(target_css).await?;
        let pid = self.pid;
        tokio::task::spawn_blocking(move || {
            paired_click(
                || win32::mouse_down_left(pid, sx, sy),
                || std::thread::sleep(std::time::Duration::from_millis(45)),
                win32::release_left,
            )
        })
        .await
        .map_err(|e| InputBackendError::OsUnavailable(e.to_string()))??;
        let hold_extra = scaled_ms(60, self.config.time_scale);
        if hold_extra > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(hold_extra)).await;
        }
        Ok(target_css)
    }

    async fn key_text(&self, text: &str) -> InputResult<()> {
        let pid = self.pid;
        let plan = {
            let mut rng = self.next_plan();
            plan_typing_plan(text, &self.config, &mut rng)
        };
        tokio::task::spawn_blocking({
            let text = text.to_string();
            move || {
                let fg =
                    win32::verify_foreground_pid(pid).map_err(InputBackendError::TargetMismatch)?;
                win32::ensure_us_keyboard_layout(fg);
                for (ch, (pre, dwell)) in text.chars().zip(plan) {
                    if pre > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(pre));
                    }
                    win32::type_char(pid, ch)?;
                    if dwell > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(dwell.min(80)));
                    }
                }
                Ok(())
            }
        })
        .await
        .map_err(|e| InputBackendError::OsUnavailable(e.to_string()))?
    }
}

#[cfg(windows)]
impl InputBackend for OsInputBackend {
    fn backend_name(&self) -> &'static str {
        "os"
    }

    fn move_to<'a>(&'a self, target: Point) -> BoxInputFuture<'a, Point> {
        Box::pin(async move { self.move_css(target).await })
    }

    fn hover_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point> {
        Box::pin(async move {
            let target = {
                let mut rng = self.next_plan();
                sample_point_in_rect(rect, &mut rng)
            };
            self.move_css(target).await
        })
    }

    fn click_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point> {
        Box::pin(async move { self.click_css(rect).await })
    }

    fn type_text<'a>(&'a self, text: &'a str) -> BoxInputFuture<'a, ()> {
        Box::pin(async move {
            if text.is_empty() {
                return Ok(());
            }
            self.key_text(text).await
        })
    }

    fn press_key<'a>(&'a self, key: &'a str) -> BoxInputFuture<'a, ()> {
        Box::pin(async move {
            let pid = self.pid;
            tokio::task::spawn_blocking({
                let k = key.to_string();
                move || win32::press_named_key(pid, &k)
            })
            .await
            .map_err(|e| InputBackendError::OsUnavailable(e.to_string()))?
        })
    }

    fn scroll<'a>(
        &'a self,
        delta_x: f64,
        delta_y: f64,
        at: Option<Point>,
    ) -> BoxInputFuture<'a, ()> {
        Box::pin(async move {
            if let Some(p) = at {
                self.move_css(p).await?;
            }
            let clicks = (-delta_y / 120.0).round() as i32;
            let h_clicks = (delta_x / 120.0).round() as i32;
            if clicks == 0 && h_clicks == 0 {
                return Ok(());
            }
            let pid = self.pid;
            tokio::task::spawn_blocking(move || win32::mouse_wheel(pid, clicks, h_clicks))
                .await
                .map_err(|e| InputBackendError::OsUnavailable(e.to_string()))?
        })
    }
}

#[cfg(windows)]
pub fn windows_render_viewport_origin(pid: u32, inner_width_css: f64) -> Option<ViewportOrigin> {
    win32::render_viewport_origin(pid, inner_width_css)
}

#[cfg(windows)]
mod win32 {
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        SetThreadDpiAwarenessContext,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
        VIRTUAL_KEY, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F2, VK_F3, VK_F4,
        VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_F10, VK_F11, VK_F12, VK_HOME, VK_LEFT, VK_NEXT,
        VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, MOUSE_EVENT_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetClientRect, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        SW_RESTORE, SetForegroundWindow, ShowWindow, WindowFromPoint,
    };

    struct PerMonitorDpiGuard(DPI_AWARENESS_CONTEXT);

    impl PerMonitorDpiGuard {
        fn enter() -> Self {
            // SAFETY: Win32 thread DPI awareness context toggle; restored in Drop.
            let prev =
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            Self(prev)
        }
    }

    impl Drop for PerMonitorDpiGuard {
        fn drop(&mut self) {
            // SAFETY: Restores the previous DPI awareness context returned by Win32.
            unsafe {
                SetThreadDpiAwarenessContext(self.0);
            }
        }
    }

    pub fn cursor_pos() -> Option<super::Point> {
        let mut pt = POINT::default();
        // SAFETY: `pt` is a valid mutable stack POINT.
        unsafe {
            if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt).is_ok() {
                Some(super::Point {
                    x: pt.x as f64,
                    y: pt.y as f64,
                })
            } else {
                None
            }
        }
    }

    /// 校验当前前台窗口属于目标浏览器 PID，返回前台窗口句柄。
    pub fn verify_foreground_pid(pid: u32) -> Result<HWND, String> {
        // SAFETY: Read-only Win32 foreground window & PID queries.
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return Err(format!(
                    "no foreground window active, expected browser pid {pid}"
                ));
            }
            let mut fg_pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            super::verify_pid_match(pid, fg_pid, "foreground window")?;
            Ok(fg)
        }
    }

    /// 校验屏幕物理像素点 `(sx, sy)` 处的顶层可见窗口属于目标浏览器 PID。
    pub fn verify_point_belongs_to_pid(pid: u32, sx: i32, sy: i32) -> Result<HWND, String> {
        // SAFETY: Read-only Win32 window hit-test & PID queries.
        unsafe {
            let hwnd_pt = WindowFromPoint(POINT { x: sx, y: sy });
            if hwnd_pt.0.is_null() {
                return Err(format!(
                    "WindowFromPoint({sx}, {sy}) returned null (point off-screen?)"
                ));
            }
            let mut owner_pid = 0u32;
            GetWindowThreadProcessId(hwnd_pt, Some(&mut owner_pid));
            super::verify_pid_match(pid, owner_pid, &format!("screen point ({sx}, {sy})"))?;
            Ok(hwnd_pt)
        }
    }

    /// 新输入紧邻投递前必须校验前台 PID。配对的左键释放仅清理已按下的状态。
    fn send_for_pid(pid: u32, inputs: &[INPUT]) -> super::InputResult<()> {
        if inputs.is_empty() {
            return Ok(());
        }
        verify_foreground_pid(pid).map_err(super::InputBackendError::TargetMismatch)?;
        send_inputs(inputs)
    }

    fn send_inputs(inputs: &[INPUT]) -> super::InputResult<()> {
        // SAFETY: `inputs` is a valid slice of `INPUT` structs with matching stride.
        let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            return Err(super::InputBackendError::OsUnavailable(format!(
                "SendInput inserted {sent}/{} events (Session 0 or UAC desktop blocked?)",
                inputs.len()
            )));
        }
        Ok(())
    }

    fn key_event(vk: u16, scan_or_char: u16, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: scan_or_char,
                    dwFlags: KEYBD_EVENT_FLAGS(flags),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn mouse_event(flags: MOUSE_EVENT_FLAGS, data: u32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn move_abs(pid: u32, x: i32, y: i32) -> super::InputResult<()> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_VIRTUALDESK,
        };
        verify_point_belongs_to_pid(pid, x, y).map_err(super::InputBackendError::TargetMismatch)?;
        // SAFETY: Read-only virtual screen metrics queries.
        let vx = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_XVIRTUALSCREEN,
            )
        };
        let vy = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_YVIRTUALSCREEN,
            )
        };
        let vw = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN,
            )
        }
        .max(1) as f64;
        let vh = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN,
            )
        }
        .max(1) as f64;
        let nx = (((x - vx) as f64 + 0.5) * 65535.0 / vw).round() as i32;
        let ny = (((y - vy) as f64 + 0.5) * 65535.0 / vh).round() as i32;
        send_for_pid(
            pid,
            &[INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: nx,
                        dy: ny,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }],
        )
    }

    pub fn mouse_down_left(pid: u32, sx: i32, sy: i32) -> super::InputResult<()> {
        verify_point_belongs_to_pid(pid, sx, sy)
            .map_err(super::InputBackendError::TargetMismatch)?;
        send_for_pid(pid, &[mouse_event(MOUSEEVENTF_LEFTDOWN, 0)])
    }

    pub(super) fn release_left() -> super::InputResult<()> {
        send_inputs(&[mouse_event(MOUSEEVENTF_LEFTUP, 0)])
    }

    pub fn mouse_wheel(pid: u32, v: i32, h: i32) -> super::InputResult<()> {
        let mut list = Vec::new();
        if v != 0 {
            list.push(mouse_event(MOUSEEVENTF_WHEEL, (v * 120) as u32));
        }
        if h != 0 {
            list.push(mouse_event(MOUSEEVENTF_HWHEEL, (h * 120) as u32));
        }
        if list.is_empty() {
            return Ok(());
        }
        let viewport =
            render_viewport_screen_rect(pid).map_err(super::InputBackendError::TargetMismatch)?;
        let cur = cursor_pos().ok_or_else(|| {
            super::InputBackendError::TargetMismatch("cannot read cursor position".into())
        })?;
        if !viewport.contains_point(cur) {
            return Err(super::InputBackendError::TargetMismatch(format!(
                "cursor ({:.1}, {:.1}) is outside browser viewport rect ({}, {})..({}, {})",
                cur.x, cur.y, viewport.left, viewport.top, viewport.right, viewport.bottom
            )));
        }
        verify_point_belongs_to_pid(pid, cur.x.floor() as i32, cur.y.floor() as i32)
            .map_err(super::InputBackendError::TargetMismatch)?;
        send_for_pid(pid, &list)
    }

    fn char_key_events(ch: char) -> Vec<INPUT> {
        // Map every printable ASCII char to real US-layout VK (+ Shift) so `keyCode`/`code` match hardware.
        if let Some((vk, need_shift)) = us_ascii_vk(ch) {
            let mut seq = Vec::with_capacity(4);
            if need_shift {
                seq.push(key_event(VK_SHIFT.0, 0, 0));
            }
            seq.push(key_event(vk, 0, 0));
            seq.push(key_event(vk, 0, KEYEVENTF_KEYUP.0));
            if need_shift {
                seq.push(key_event(VK_SHIFT.0, 0, KEYEVENTF_KEYUP.0));
            }
            return seq;
        }
        let code = ch as u32 as u16;
        vec![
            key_event(0, code, KEYEVENTF_UNICODE.0),
            key_event(0, code, KEYEVENTF_UNICODE.0 | KEYEVENTF_KEYUP.0),
        ]
    }

    pub fn type_char(pid: u32, ch: char) -> super::InputResult<()> {
        let seq = char_key_events(ch);
        send_for_pid(pid, &seq)
    }

    fn us_ascii_vk(ch: char) -> Option<(u16, bool)> {
        if ch.is_ascii_alphabetic() {
            return Some((ch.to_ascii_uppercase() as u16, ch.is_uppercase()));
        }
        if ch.is_ascii_digit() {
            return Some((ch as u16, false));
        }
        Some(match ch {
            ' ' => (VK_SPACE.0, false),
            '!' => (0x31, true),
            '@' => (0x32, true),
            '#' => (0x33, true),
            '$' => (0x34, true),
            '%' => (0x35, true),
            '^' => (0x36, true),
            '&' => (0x37, true),
            '*' => (0x38, true),
            '(' => (0x39, true),
            ')' => (0x30, true),
            '_' => (0xBD, true),
            '-' => (0xBD, false),
            '+' => (0xBB, true),
            '=' => (0xBB, false),
            '{' => (0xDB, true),
            '[' => (0xDB, false),
            '}' => (0xDD, true),
            ']' => (0xDD, false),
            '|' => (0xDC, true),
            '\\' => (0xDC, false),
            ':' => (0xBA, true),
            ';' => (0xBA, false),
            '"' => (0xDE, true),
            '\'' => (0xDE, false),
            '<' => (0xBC, true),
            ',' => (0xBC, false),
            '>' => (0xBE, true),
            '.' => (0xBE, false),
            '?' => (0xBF, true),
            '/' => (0xBF, false),
            '~' => (0xC0, true),
            '`' => (0xC0, false),
            _ => return None,
        })
    }

    pub fn press_named_key(pid: u32, key: &str) -> super::InputResult<()> {
        verify_foreground_pid(pid).map_err(super::InputBackendError::TargetMismatch)?;
        if let Some(rest) = key
            .strip_prefix("Control+")
            .or_else(|| key.strip_prefix("Ctrl+"))
        {
            const VK_CONTROL: u16 = 0x11;
            let mut seq = Vec::with_capacity(6);
            seq.push(key_event(VK_CONTROL, 0, 0));
            seq.extend(char_key_events(
                rest.chars().next().unwrap_or('a').to_ascii_lowercase(),
            ));
            seq.push(key_event(VK_CONTROL, 0, KEYEVENTF_KEYUP.0));
            return send_for_pid(pid, &seq);
        }
        if key.chars().count() == 1 && key != "Enter" {
            return type_char(pid, key.chars().next().unwrap_or(' '));
        }
        let (vk, ext): (u16, bool) = match key {
            "Enter" | "\n" | "\r" => (VK_RETURN.0, false),
            "Tab" => (VK_TAB.0, false),
            "Backspace" => (VK_BACK.0, false),
            "Escape" => (VK_ESCAPE.0, false),
            "Space" => (VK_SPACE.0, false),
            "Delete" => (VK_DELETE.0, true),
            "ArrowUp" => (VK_UP.0, true),
            "ArrowDown" => (VK_DOWN.0, true),
            "ArrowLeft" => (VK_LEFT.0, true),
            "ArrowRight" => (VK_RIGHT.0, true),
            "Home" => (VK_HOME.0, true),
            "End" => (VK_END.0, true),
            "PageUp" => (VK_PRIOR.0, true),
            "PageDown" => (VK_NEXT.0, true),
            "F1" => (VK_F1.0, false),
            "F2" => (VK_F2.0, false),
            "F3" => (VK_F3.0, false),
            "F4" => (VK_F4.0, false),
            "F5" => (VK_F5.0, false),
            "F6" => (VK_F6.0, false),
            "F7" => (VK_F7.0, false),
            "F8" => (VK_F8.0, false),
            "F9" => (VK_F9.0, false),
            "F10" => (VK_F10.0, false),
            "F11" => (VK_F11.0, false),
            "F12" => (VK_F12.0, false),
            _ => {
                return Err(super::InputBackendError::OsUnavailable(format!(
                    "unsupported named key: {key}"
                )));
            }
        };
        let flags = if ext { KEYEVENTF_EXTENDEDKEY.0 } else { 0 };
        send_for_pid(
            pid,
            &[
                key_event(vk, 0, flags),
                key_event(vk, 0, flags | KEYEVENTF_KEYUP.0),
            ],
        )
    }

    pub fn ensure_us_keyboard_layout(hwnd: HWND) {
        // Force US English keyboard layout on this verified browser window so Chinese IME cannot swallow keys.
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            ACTIVATE_KEYBOARD_LAYOUT_FLAGS, LoadKeyboardLayoutW,
        };
        use windows::core::w;
        // SAFETY: `hwnd` was verified to belong to the target browser PID.
        unsafe {
            let root = windows::Win32::UI::WindowsAndMessaging::GetAncestor(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GA_ROOT,
            );
            let target = if root.0.is_null() { hwnd } else { root };
            if let Ok(hkl) =
                LoadKeyboardLayoutW(w!("00000409"), ACTIVATE_KEYBOARD_LAYOUT_FLAGS(1 | 0x100))
            {
                let thread_id = GetWindowThreadProcessId(target, None);
                let cur = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout(thread_id);
                if cur != hkl {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(target),
                        windows::Win32::UI::WindowsAndMessaging::WM_INPUTLANGCHANGEREQUEST,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(hkl.0 as isize),
                    );
                }
            }
        }
    }

    /// 校验屏幕落点属于目标浏览器 PID；若最小化则恢复并置前台，并强制复核前台窗口 PID。绝不激活非本进程的窗口。
    pub fn focus_window_if_belongs_to_pid(pid: u32, sx: i32, sy: i32) -> Result<(), String> {
        let hwnd_pt = verify_point_belongs_to_pid(pid, sx, sy)?;
        // SAFETY: `hwnd_pt` was verified non-null and owned by `pid`.
        unsafe {
            let root = windows::Win32::UI::WindowsAndMessaging::GetAncestor(
                hwnd_pt,
                windows::Win32::UI::WindowsAndMessaging::GA_ROOT,
            );
            if root.0.is_null() {
                return Err(format!(
                    "GetAncestor(GA_ROOT) returned null for browser pid {pid}"
                ));
            }
            let mut root_pid = 0u32;
            GetWindowThreadProcessId(root, Some(&mut root_pid));
            super::verify_pid_match(pid, root_pid, "root browser window")?;

            if IsIconic(root).as_bool() {
                let _ = ShowWindow(root, SW_RESTORE);
            }
            if GetForegroundWindow() != root {
                if !SetForegroundWindow(root).as_bool() {
                    return Err(format!("SetForegroundWindow failed for browser pid {pid}"));
                }
                let _ = BringWindowToTop(root);
            }
            // Re-verify that the active foreground window genuinely belongs to `pid`.
            verify_foreground_pid(pid)?;
            ensure_us_keyboard_layout(root);
            Ok(())
        }
    }

    unsafe fn find_render_viewport_hwnd(pid: u32) -> Option<HWND> {
        struct EnumCtx {
            pid: u32,
            best: Option<HWND>,
        }
        unsafe extern "system" fn enum_proc(
            hwnd: HWND,
            lparam: windows::Win32::Foundation::LPARAM,
        ) -> windows::core::BOOL {
            unsafe {
                let ctx = &mut *(lparam.0 as *mut EnumCtx);
                let mut cls = [0u16; 64];
                let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut cls);
                let name = String::from_utf16_lossy(&cls[..len as usize]);
                if name == "Chrome_RenderWidgetHostHWND" {
                    let mut wpid = 0u32;
                    GetWindowThreadProcessId(hwnd, Some(&mut wpid));
                    if wpid == ctx.pid {
                        ctx.best = Some(hwnd);
                    }
                }
                windows::core::BOOL(1)
            }
        }

        struct TopCtx {
            pid: u32,
            tops: Vec<HWND>,
        }
        unsafe extern "system" fn top_proc(
            hwnd: HWND,
            lparam: windows::Win32::Foundation::LPARAM,
        ) -> windows::core::BOOL {
            unsafe {
                let ctx = &mut *(lparam.0 as *mut TopCtx);
                let mut wpid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut wpid));
                if wpid == ctx.pid
                    && windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
                {
                    ctx.tops.push(hwnd);
                }
                windows::core::BOOL(1)
            }
        }

        unsafe {
            let mut tc = TopCtx {
                pid,
                tops: Vec::new(),
            };
            let _ = windows::Win32::UI::WindowsAndMessaging::EnumWindows(
                Some(top_proc),
                windows::Win32::Foundation::LPARAM(&mut tc as *mut TopCtx as isize),
            );
            let mut area_best = 0i64;
            let mut best: Option<HWND> = None;
            for t in &tc.tops {
                let mut ctx = EnumCtx { pid, best: None };
                let _ = windows::Win32::UI::WindowsAndMessaging::EnumChildWindows(
                    Some(*t),
                    Some(enum_proc),
                    windows::Win32::Foundation::LPARAM(&mut ctx as *mut EnumCtx as isize),
                );
                if let Some(h) = ctx.best {
                    let mut rc = RECT::default();
                    let _ = GetClientRect(h, &mut rc);
                    let area =
                        (rc.right - rc.left).max(0) as i64 * (rc.bottom - rc.top).max(0) as i64;
                    if area > area_best {
                        area_best = area;
                        best = Some(h);
                    }
                }
            }
            best
        }
    }

    /// 精确读取指定 PID 可见渲染窗口在屏幕物理像素坐标系下的客户区矩形（DPI 感知）。
    pub fn render_viewport_screen_rect(pid: u32) -> Result<super::ScreenRect, String> {
        let _guard = PerMonitorDpiGuard::enter();
        // SAFETY: Enumerates windows and reads client rect / screen origin for `pid`.
        unsafe {
            let hwnd = find_render_viewport_hwnd(pid).ok_or_else(|| {
                format!("cannot find visible render viewport window for browser pid {pid}")
            })?;
            let mut origin = POINT { x: 0, y: 0 };
            if !ClientToScreen(hwnd, &mut origin).as_bool() {
                return Err(format!("ClientToScreen failed for browser pid {pid}"));
            }
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc)
                .map_err(|e| format!("GetClientRect failed for browser pid {pid}: {e}"))?;
            let rect = super::ScreenRect {
                left: origin.x,
                top: origin.y,
                right: origin.x.saturating_add(rc.right - rc.left),
                bottom: origin.y.saturating_add(rc.bottom - rc.top),
            };
            if !rect.is_valid() {
                return Err(format!(
                    "browser viewport client rect is empty for pid {pid}"
                ));
            }
            Ok(rect)
        }
    }

    /// 精确读取指定 PID 可见渲染窗口的视口屏幕原点与 CSS→物理缩放（DPI 感知）。
    pub fn render_viewport_origin(pid: u32, inner_width_css: f64) -> Option<super::ViewportOrigin> {
        let _guard = PerMonitorDpiGuard::enter();
        // SAFETY: Enumerates windows and reads client rect / screen origin / DPI for `pid`.
        unsafe {
            let hwnd = find_render_viewport_hwnd(pid)?;
            let mut origin = POINT { x: 0, y: 0 };
            if !ClientToScreen(hwnd, &mut origin).as_bool() {
                return None;
            }
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc).ok()?;
            let client_w = (rc.right - rc.left).max(1) as f64;
            let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
            let scale = if dpi > 0 {
                f64::from(dpi) / 96.0
            } else if inner_width_css > 1.0 {
                client_w / inner_width_css
            } else {
                1.0
            };
            Some(super::ViewportOrigin {
                x: origin.x as f64,
                y: origin.y as f64,
                scale,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn click_releases_after_focus_change_but_not_after_rejected_press() {
        let foreground = std::cell::Cell::new(42);
        let releases = std::cell::Cell::new(0);
        let click = || {
            paired_click(
                || {
                    verify_pid_match(42, foreground.get(), "foreground")
                        .map_err(InputBackendError::TargetMismatch)
                },
                || foreground.set(99),
                || {
                    assert_eq!(foreground.get(), 99);
                    releases.set(releases.get() + 1);
                    Ok(())
                },
            )
        };
        click().unwrap();
        assert_eq!(releases.get(), 1);
        assert!(matches!(click(), Err(InputBackendError::TargetMismatch(_))));
        assert_eq!(releases.get(), 1);
    }

    struct StubBackend {
        name: &'static str,
        error_kind: Option<StubError>,
        calls: Arc<AtomicUsize>,
    }

    #[derive(Clone, Copy)]
    enum StubError {
        TargetMismatch,
        OsUnavailable,
        CdpClosed,
    }

    impl StubBackend {
        fn ok(name: &'static str, calls: Arc<AtomicUsize>) -> Self {
            Self {
                name,
                error_kind: None,
                calls,
            }
        }

        fn err(name: &'static str, error_kind: StubError, calls: Arc<AtomicUsize>) -> Self {
            Self {
                name,
                error_kind: Some(error_kind),
                calls,
            }
        }

        fn make_err(&self) -> InputBackendError {
            match self.error_kind.unwrap() {
                StubError::TargetMismatch => {
                    InputBackendError::TargetMismatch("foreground pid mismatch".into())
                }
                StubError::OsUnavailable => InputBackendError::OsUnavailable("unavailable".into()),
                StubError::CdpClosed => InputBackendError::Cdp(CdpError::Closed),
            }
        }
    }

    impl InputBackend for StubBackend {
        fn backend_name(&self) -> &'static str {
            self.name
        }

        fn move_to<'a>(&'a self, target: Point) -> BoxInputFuture<'a, Point> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if self.error_kind.is_some() {
                    Err(self.make_err())
                } else {
                    Ok(target)
                }
            })
        }

        fn hover_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if self.error_kind.is_some() {
                    Err(self.make_err())
                } else {
                    Ok(Point {
                        x: rect.left,
                        y: rect.top,
                    })
                }
            })
        }

        fn click_rect<'a>(&'a self, rect: Rect) -> BoxInputFuture<'a, Point> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if self.error_kind.is_some() {
                    Err(self.make_err())
                } else {
                    Ok(Point {
                        x: rect.left,
                        y: rect.top,
                    })
                }
            })
        }

        fn type_text<'a>(&'a self, _text: &'a str) -> BoxInputFuture<'a, ()> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if self.error_kind.is_some() {
                    Err(self.make_err())
                } else {
                    Ok(())
                }
            })
        }

        fn press_key<'a>(&'a self, _key: &'a str) -> BoxInputFuture<'a, ()> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if self.error_kind.is_some() {
                    Err(self.make_err())
                } else {
                    Ok(())
                }
            })
        }

        fn scroll<'a>(
            &'a self,
            _delta_x: f64,
            _delta_y: f64,
            _at: Option<Point>,
        ) -> BoxInputFuture<'a, ()> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if self.error_kind.is_some() {
                    Err(self.make_err())
                } else {
                    Ok(())
                }
            })
        }
    }

    #[test]
    fn screen_rect_validates_and_clamps_points() {
        let rect = ScreenRect {
            left: 100,
            top: 200,
            right: 1380,
            bottom: 920,
        };
        assert!(rect.is_valid());
        assert!(rect.contains_point(Point { x: 100.0, y: 200.0 }));
        assert!(rect.contains_point(Point {
            x: 1379.9,
            y: 919.9
        }));
        assert!(!rect.contains_point(Point { x: 99.9, y: 200.0 }));
        assert!(!rect.contains_point(Point {
            x: 1380.0,
            y: 200.0
        }));
        assert!(!rect.contains_point(Point { x: 100.0, y: 920.0 }));
        assert!(!rect.contains_point(Point {
            x: f64::NAN,
            y: 300.0
        }));

        assert_eq!(
            rect.clamp_point(Point {
                x: -50.0,
                y: 9999.0
            }),
            Point { x: 100.0, y: 919.0 }
        );
        assert_eq!(
            rect.clamp_point(Point { x: 5000.0, y: 50.0 }),
            Point {
                x: 1379.0,
                y: 200.0
            }
        );
        assert_eq!(
            rect.clamp_point(Point {
                x: f64::NAN,
                y: f64::INFINITY
            }),
            Point { x: 100.0, y: 200.0 }
        );
    }

    #[test]
    fn validate_css_target_rejects_out_of_bounds_and_accepts_in_bounds() {
        let origin = ViewportOrigin {
            x: 100.0,
            y: 200.0,
            scale: 1.5,
        };
        let viewport = ScreenRect {
            left: 100,
            top: 200,
            right: 100 + 1920,
            bottom: 200 + 1080,
        };

        // Interior point at 1.5x DPI
        let (sp, sx, sy) =
            validate_css_target_in_rect(Point { x: 100.0, y: 200.0 }, origin, viewport).unwrap();
        assert_eq!(sp, Point { x: 250.0, y: 500.0 });
        assert_eq!((sx, sy), (250, 500));

        // Top-left corner
        let (_, sx0, sy0) =
            validate_css_target_in_rect(Point { x: 0.0, y: 0.0 }, origin, viewport).unwrap();
        assert_eq!((sx0, sy0), (100, 200));

        // Right/bottom edge inside [0, 1280) x [0, 720)
        assert!(
            validate_css_target_in_rect(
                Point {
                    x: 1279.0,
                    y: 719.0
                },
                origin,
                viewport
            )
            .is_ok()
        );

        // Out of bounds: negative, >= viewport width/height, NaN, Inf
        assert!(validate_css_target_in_rect(Point { x: -1.0, y: 10.0 }, origin, viewport).is_err());
        assert!(validate_css_target_in_rect(Point { x: 10.0, y: -0.1 }, origin, viewport).is_err());
        assert!(
            validate_css_target_in_rect(
                Point {
                    x: 1280.0,
                    y: 100.0
                },
                origin,
                viewport
            )
            .is_err()
        );
        assert!(
            validate_css_target_in_rect(Point { x: 100.0, y: 720.0 }, origin, viewport).is_err()
        );
        assert!(
            validate_css_target_in_rect(
                Point {
                    x: f64::NAN,
                    y: 10.0
                },
                origin,
                viewport
            )
            .is_err()
        );
        assert!(
            validate_css_target_in_rect(
                Point {
                    x: 10.0,
                    y: f64::INFINITY
                },
                origin,
                viewport
            )
            .is_err()
        );

        // Empty viewport rect rejected
        let empty = ScreenRect {
            left: 100,
            top: 200,
            right: 100,
            bottom: 200,
        };
        assert!(validate_css_target_in_rect(Point { x: 0.0, y: 0.0 }, origin, empty).is_err());

        // Invalid scale rejected
        let bad_origin = ViewportOrigin {
            x: 100.0,
            y: 200.0,
            scale: 0.0,
        };
        assert!(
            validate_css_target_in_rect(Point { x: 10.0, y: 10.0 }, bad_origin, viewport).is_err()
        );
    }

    #[test]
    fn verify_pid_match_rejects_mismatch_and_zero() {
        assert!(verify_pid_match(1234, 1234, "foreground window").is_ok());
        assert!(verify_pid_match(1234, 5678, "foreground window").is_err());
        assert!(verify_pid_match(0, 0, "foreground window").is_err());
    }

    #[tokio::test]
    async fn fallback_backend_falls_back_on_target_mismatch_for_all_six_methods() {
        let primary_calls = Arc::new(AtomicUsize::new(0));
        let fallback_calls = Arc::new(AtomicUsize::new(0));
        let backend = FallbackInputBackend {
            primary: Arc::new(StubBackend::err(
                "os",
                StubError::TargetMismatch,
                Arc::clone(&primary_calls),
            )),
            fallback: Arc::new(StubBackend::ok("cdp", Arc::clone(&fallback_calls))),
        };
        let rect = Rect {
            left: 10.0,
            top: 20.0,
            width: 30.0,
            height: 40.0,
        };
        let pt = Point { x: 10.0, y: 20.0 };

        assert_eq!(backend.move_to(pt).await.unwrap(), pt);
        assert_eq!(backend.hover_rect(rect).await.unwrap(), pt);
        assert_eq!(backend.click_rect(rect).await.unwrap(), pt);
        backend.type_text("hello").await.unwrap();
        backend.press_key("Enter").await.unwrap();
        backend.scroll(0.0, 120.0, Some(pt)).await.unwrap();

        assert_eq!(primary_calls.load(Ordering::SeqCst), 6);
        assert_eq!(fallback_calls.load(Ordering::SeqCst), 6);
    }

    #[tokio::test]
    async fn fallback_backend_propagates_non_fallback_cdp_errors_for_keyboard() {
        let primary_calls = Arc::new(AtomicUsize::new(0));
        let fallback_calls = Arc::new(AtomicUsize::new(0));
        let backend = FallbackInputBackend {
            primary: Arc::new(StubBackend::err(
                "os",
                StubError::CdpClosed,
                Arc::clone(&primary_calls),
            )),
            fallback: Arc::new(StubBackend::ok("cdp", Arc::clone(&fallback_calls))),
        };

        assert!(matches!(
            backend.type_text("hello").await,
            Err(InputBackendError::Cdp(CdpError::Closed))
        ));
        assert!(matches!(
            backend.press_key("Enter").await,
            Err(InputBackendError::Cdp(CdpError::Closed))
        ));
        assert_eq!(primary_calls.load(Ordering::SeqCst), 2);
        assert_eq!(fallback_calls.load(Ordering::SeqCst), 0);

        // OsUnavailable still falls back
        let unavail_fallback = Arc::new(AtomicUsize::new(0));
        let backend_unavail = FallbackInputBackend {
            primary: Arc::new(StubBackend::err(
                "os",
                StubError::OsUnavailable,
                Arc::new(AtomicUsize::new(0)),
            )),
            fallback: Arc::new(StubBackend::ok("cdp", Arc::clone(&unavail_fallback))),
        };
        backend_unavail.type_text("a").await.unwrap();
        backend_unavail.press_key("Tab").await.unwrap();
        assert_eq!(unavail_fallback.load(Ordering::SeqCst), 2);
    }

    #[cfg(windows)]
    #[test]
    fn win32_rejects_non_matching_foreground_and_focus_pid() {
        let bogus_pid = u32::MAX;
        assert!(win32::verify_foreground_pid(bogus_pid).is_err());
        assert!(win32::focus_window_if_belongs_to_pid(bogus_pid, 10, 10).is_err());
    }
}
