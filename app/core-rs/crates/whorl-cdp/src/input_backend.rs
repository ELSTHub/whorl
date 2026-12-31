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
                    InputBackendError::OsUnavailable(_) | InputBackendError::UnsupportedPlatform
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
                    InputBackendError::OsUnavailable(_) | InputBackendError::UnsupportedPlatform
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

    async fn move_css(&self, target_css: Point) -> InputResult<Point> {
        let origin = self.origin().await?;
        let target_screen = origin.to_screen(target_css);
        let from_screen = {
            let mut cur = self.lock_cursor();
            if !cur.x.is_finite() || (cur.x - target_screen.x).abs() > 4000.0 {
                let cur_now = win32::cursor_pos().unwrap_or(target_screen);
                *cur = cur_now;
            }
            *cur
        };
        let traj = {
            let mut rng = self.next_plan();
            plan_mouse_trajectory(from_screen, target_screen, &self.config, &mut rng)
        };
        for (p, delay_ms) in traj {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            win32::move_abs(p.x.round() as i32, p.y.round() as i32)
                .map_err(InputBackendError::OsUnavailable)?;
            self.lock_cursor().x = p.x;
            self.lock_cursor().y = p.y;
        }
        Ok(target_css)
    }

    async fn ensure_foreground(&self, point_screen: Point) -> InputResult<()> {
        tokio::task::spawn_blocking({
            let pid = self.pid;
            move || {
                win32::focus_window_if_belongs_to_pid(
                    pid,
                    point_screen.x.round() as i32,
                    point_screen.y.round() as i32,
                )
            }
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
        self.move_css(target_css).await?;
        let origin = self.origin().await?;
        let sp = origin.to_screen(target_css);
        self.ensure_foreground(sp).await?;
        tokio::task::spawn_blocking(|| {
            win32::mouse_down_left().map_err(InputBackendError::OsUnavailable)?;
            std::thread::sleep(std::time::Duration::from_millis(45));
            win32::mouse_up_left().map_err(InputBackendError::OsUnavailable)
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
        let origin = self.origin().await?;
        let sp = origin.to_screen(Point { x: 400.0, y: 300.0 });
        let pid = self.pid;
        let _ = tokio::task::spawn_blocking(move || {
            win32::focus_window_if_belongs_to_pid(pid, sp.x.round() as i32, sp.y.round() as i32)
        })
        .await;
        let plan = {
            let mut rng = self.next_plan();
            plan_typing_plan(text, &self.config, &mut rng)
        };
        tokio::task::spawn_blocking({
            let text = text.to_string();
            move || {
                for (ch, (pre, dwell)) in text.chars().zip(plan) {
                    if pre > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(pre));
                    }
                    win32::type_char(ch).map_err(InputBackendError::OsUnavailable)?;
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
            tokio::task::spawn_blocking({
                let k = key.to_string();
                move || win32::press_named_key(&k).map_err(InputBackendError::OsUnavailable)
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
            tokio::task::spawn_blocking(move || {
                win32::mouse_wheel(clicks, h_clicks).map_err(InputBackendError::OsUnavailable)
            })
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

    pub fn cursor_pos() -> Option<super::Point> {
        let mut pt = POINT::default();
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

    fn send(inputs: &[INPUT]) -> Result<(), String> {
        if inputs.is_empty() {
            return Ok(());
        }
        let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            return Err(format!(
                "SendInput inserted {sent}/{} events (Session 0 or UAC desktop blocked?)",
                inputs.len()
            ));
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

    pub fn move_abs(x: i32, y: i32) -> Result<(), String> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_VIRTUALDESK,
        };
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
        send(&[INPUT {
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
        }])
    }

    pub fn mouse_down_left() -> Result<(), String> {
        send(&[mouse_event(MOUSEEVENTF_LEFTDOWN, 0)])
    }

    pub fn mouse_up_left() -> Result<(), String> {
        send(&[mouse_event(MOUSEEVENTF_LEFTUP, 0)])
    }

    pub fn mouse_wheel(v: i32, h: i32) -> Result<(), String> {
        let mut list = Vec::new();
        if v != 0 {
            list.push(mouse_event(MOUSEEVENTF_WHEEL, (v * 120) as u32));
        }
        if h != 0 {
            list.push(mouse_event(MOUSEEVENTF_HWHEEL, (h * 120) as u32));
        }
        send(&list)
    }

    pub fn type_char(ch: char) -> Result<(), String> {
        // Map every printable ASCII char to real US-layout VK (+ Shift) so `keyCode`/`code` match hardware.
        if let Some((vk, need_shift)) = us_ascii_vk(ch) {
            let mut seq = Vec::new();
            if need_shift {
                seq.push(key_event(VK_SHIFT.0, 0, 0));
            }
            seq.push(key_event(vk, 0, 0));
            seq.push(key_event(vk, 0, KEYEVENTF_KEYUP.0));
            if need_shift {
                seq.push(key_event(VK_SHIFT.0, 0, KEYEVENTF_KEYUP.0));
            }
            return send(&seq);
        }
        let code = ch as u32 as u16;
        send(&[
            key_event(0, code, KEYEVENTF_UNICODE.0),
            key_event(0, code, KEYEVENTF_UNICODE.0 | KEYEVENTF_KEYUP.0),
        ])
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

    pub fn press_named_key(key: &str) -> Result<(), String> {
        if let Some(rest) = key
            .strip_prefix("Control+")
            .or_else(|| key.strip_prefix("Ctrl+"))
        {
            const VK_CONTROL: u16 = 0x11;
            send(&[key_event(VK_CONTROL, 0, 0)])?;
            let r = type_char(rest.chars().next().unwrap_or('a').to_ascii_lowercase());
            let _ = send(&[key_event(VK_CONTROL, 0, KEYEVENTF_KEYUP.0)]);
            return r;
        }
        if key.chars().count() == 1 && key != "Enter" {
            return type_char(key.chars().next().unwrap_or(' '));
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
            _ => return Err(format!("unsupported named key: {key}")),
        };
        let mut flags = if ext { KEYEVENTF_EXTENDEDKEY.0 } else { 0 };
        send(&[key_event(vk, 0, flags)])?;
        flags |= KEYEVENTF_KEYUP.0;
        send(&[key_event(vk, 0, flags)])
    }

    /// 校验屏幕落点属于目标浏览器 PID；若最小化则恢复并置前台。绝不激活非本进程的窗口。
    pub fn focus_window_if_belongs_to_pid(pid: u32, sx: i32, sy: i32) -> Result<(), String> {
        unsafe {
            let hwnd_pt = WindowFromPoint(POINT { x: sx, y: sy });
            if hwnd_pt.0.is_null() {
                return Err("WindowFromPoint returned null (point off-screen?)".into());
            }
            let mut owner_pid = 0u32;
            GetWindowThreadProcessId(hwnd_pt, Some(&mut owner_pid));
            if owner_pid != pid {
                return Err(format!(
                    "screen point ({sx},{sy}) is covered by pid {owner_pid}, expected browser pid {pid}"
                ));
            }
            // Bring owning top-level browser window to front so keystrokes reach it.
            let root = windows::Win32::UI::WindowsAndMessaging::GetAncestor(
                hwnd_pt,
                windows::Win32::UI::WindowsAndMessaging::GA_ROOT,
            );
            if IsIconic(root).as_bool() {
                let _ = ShowWindow(root, SW_RESTORE);
            }
            if GetForegroundWindow() != root {
                let _ = SetForegroundWindow(root);
                let _ = BringWindowToTop(root);
            }
            // Force US English keyboard layout on this window so Chinese IME (Sogou etc.) cannot swallow keys.
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                ACTIVATE_KEYBOARD_LAYOUT_FLAGS, LoadKeyboardLayoutW,
            };
            use windows::core::w;
            if let Ok(hkl) =
                LoadKeyboardLayoutW(w!("00000409"), ACTIVATE_KEYBOARD_LAYOUT_FLAGS(1 | 0x100))
            {
                let thread_id = GetWindowThreadProcessId(root, None);
                let cur = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout(thread_id);
                if cur != hkl {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(root),
                        windows::Win32::UI::WindowsAndMessaging::WM_INPUTLANGCHANGEREQUEST,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(hkl.0 as isize),
                    );
                }
            }
            Ok(())
        }
    }

    /// 精确读取指定 PID 可见渲染窗口的视口屏幕原点与 CSS→物理缩放（DPI 感知）。
    pub fn render_viewport_origin(pid: u32, inner_width_css: f64) -> Option<super::ViewportOrigin> {
        unsafe {
            let prev_dpi: DPI_AWARENESS_CONTEXT =
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            struct Guard(DPI_AWARENESS_CONTEXT);
            impl Drop for Guard {
                fn drop(&mut self) {
                    unsafe {
                        SetThreadDpiAwarenessContext(self.0);
                    }
                }
            }
            let _guard = Guard(prev_dpi);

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
                    let len =
                        windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut cls);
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
            let hwnd = best?;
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
