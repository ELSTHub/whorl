//! 基于 [`PipeCdp`] 的零域启用拟人输入引擎。
//!
//! 硬红线：绝不发送 Runtime / Debugger / Page 域的 enable 命令，只通过
//! `Target.getTargets` + `Target.attachToTarget`（flatten）获取页面会话，再用
//! `Input.dispatchMouseEvent` / `Input.dispatchKeyEvent` / `Input.insertText` 触发
//! 浏览器原生输入管线，使页面侧收到 `Event.isTrusted === true` 的事件。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use crate::error::CdpError;
use crate::pipe::PipeCdp;

/// 视口内的屏幕坐标点（CSS 像素）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// 视口矩形（CSS 像素）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// 自包含 SplitMix64 伪随机数发生器（确定性种子可复现）。
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// 用系统时间、进程 ID 与原子计数器混合生成默认随机种子。
    #[must_use]
    pub fn from_entropy() -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let seq = SEQ.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
        let pid = u64::from(std::process::id()).rotate_left(23);
        Self::new(now ^ seq.rotate_left(17) ^ pid)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// `[0.0, 1.0)` 均匀浮点（53 位尾数）。
    pub fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) / 9_007_199_254_740_992.0
    }

    /// `[min, max)` 均匀浮点（`max <= min` 时返回 `min`）。
    pub fn range_f64(&mut self, min: f64, max: f64) -> f64 {
        if max <= min {
            return min;
        }
        min + (max - min) * self.next_f64()
    }

    /// `[min, max]` 闭区间整数。
    pub fn range_u64(&mut self, min: u64, max: u64) -> u64 {
        if max <= min {
            return min;
        }
        let span = max.wrapping_sub(min).wrapping_add(1);
        if span == 0 {
            self.next_u64()
        } else {
            min + self.next_u64() % span
        }
    }

    pub fn chance(&mut self, p: f64) -> bool {
        p > 0.0 && self.next_f64() < p
    }
}

/// 拟人输入节奏与轨迹参数。
#[derive(Debug, Clone, PartialEq)]
pub struct HumanInputConfig {
    /// 所有延迟的时间缩放系数（默认 `1.0`，`0.0` 表示零等待）。
    pub time_scale: f64,
    pub min_steps: usize,
    pub max_steps: usize,
    pub overshoot_probability: f64,
    pub seed: Option<u64>,
}

impl Default for HumanInputConfig {
    fn default() -> Self {
        Self {
            time_scale: 1.0,
            min_steps: 12,
            max_steps: 42,
            overshoot_probability: 0.18,
            seed: None,
        }
    }
}

impl HumanInputConfig {
    /// 测试用零等待配置（`time_scale = 0.0`）。
    pub fn instant_for_test() -> Self {
        Self {
            time_scale: 0.0,
            ..Self::default()
        }
    }

    /// 指定确定性随机种子。
    #[must_use]
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }
}

fn scaled_ms(raw_ms: u64, time_scale: f64) -> u64 {
    let scale = if time_scale.is_finite() && time_scale > 0.0 {
        time_scale
    } else {
        0.0
    };
    (raw_ms as f64 * scale).round() as u64
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

/// 在矩形中心 60% 内盒按双均匀平均（三角/近高斯）分布采样落点。
///
/// 非极小元素（宽/高 > 2px）严格落在 `[left+1, left+width-1]` × `[top+1, top+height-1]` 内，
/// 极小维度退回中心。
pub fn sample_point_in_rect(rect: Rect, rng: &mut SplitMix64) -> Point {
    let cx = rect.left + rect.width * 0.5;
    let cy = rect.top + rect.height * 0.5;
    let x = if rect.width > 2.0 {
        let tri = (rng.next_f64() + rng.next_f64()) * 0.5;
        let raw = cx + (tri - 0.5) * (rect.width * 0.6);
        clamp(raw, rect.left + 1.0, rect.left + rect.width - 1.0)
    } else {
        cx
    };
    let y = if rect.height > 2.0 {
        let tri = (rng.next_f64() + rng.next_f64()) * 0.5;
        let raw = cy + (tri - 0.5) * (rect.height * 0.6);
        clamp(raw, rect.top + 1.0, rect.top + rect.height - 1.0)
    } else {
        cy
    };
    Point { x, y }
}

fn cubic_bezier(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let mt = 1.0 - t;
    let a = mt * mt * mt;
    let b = 3.0 * mt * mt * t;
    let c = 3.0 * mt * t * t;
    let d = t * t * t;
    Point {
        x: a * p0.x + b * p1.x + c * p2.x + d * p3.x,
        y: a * p0.y + b * p1.y + c * p2.y + d * p3.y,
    }
}

/// minimum-jerk 速度曲线（起止慢、中段快）。
fn minimum_jerk(t: f64) -> f64 {
    let t2 = t * t;
    t2 * t * (10.0 - 15.0 * t + 6.0 * t2)
}

/// Fitts 定律估算移动步数（按距离对数增长，落在 `min_steps..=max_steps`）。
fn fitts_steps(distance: f64, cfg: &HumanInputConfig, rng: &mut SplitMix64) -> usize {
    let min_s = cfg.min_steps.max(1);
    let max_s = cfg.max_steps.max(min_s);
    if max_s == min_s {
        return min_s;
    }
    let d = distance.max(0.0);
    let fitts_norm = ((d / 35.0 + 1.0).log2() / 5.6 + rng.range_f64(-0.06, 0.06)).clamp(0.0, 1.0);
    let raw = min_s as f64 + (max_s - min_s) as f64 * fitts_norm;
    (raw.round() as usize).clamp(min_s, max_s)
}

/// 规划从 `from` 到 `to` 的拟人鼠标轨迹，返回 `(point, delay_ms)` 序列。
///
/// 首项精确为 `from`、末项精确收敛到 `to`，常规点数落在 `min_steps..=max_steps`（过冲额外 0~2 点）；
/// 三阶贝塞尔 + Fitts 步数 + minimum-jerk 速度曲线 + 亚像素微抖动；
/// 距离 > 120px 时按 `overshoot_probability` 产生 2~6px 过冲再回拉。
pub fn plan_mouse_trajectory(
    from: Point,
    to: Point,
    cfg: &HumanInputConfig,
    rng: &mut SplitMix64,
) -> Vec<(Point, u64)> {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let dist = (dx * dx + dy * dy).sqrt();
    let min_s = cfg.min_steps.max(1);
    let max_s = cfg.max_steps.max(min_s);
    if dist < 1e-6 {
        let n = rng.range_u64(min_s.max(2) as u64, max_s.max(2) as u64) as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let p = if i == 0 || i + 1 == n {
                from
            } else {
                Point {
                    x: from.x + rng.range_f64(-0.6, 0.6),
                    y: from.y + rng.range_f64(-0.6, 0.6),
                }
            };
            out.push((p, scaled_ms(rng.range_u64(6, 18), cfg.time_scale)));
        }
        return out;
    }

    let steps = fitts_steps(dist, cfg, rng).max(2);
    let ux = dx / dist;
    let uy = dy / dist;
    let nx = -uy;
    let ny = ux;
    let bend_limit = dist * 0.35 + 16.0;
    let bend1 = (rng.range_f64(-0.16, 0.16) * dist + rng.range_f64(-10.0, 10.0))
        .clamp(-bend_limit, bend_limit);
    let bend2 = (bend1 * 0.6 * if rng.chance(0.7) { 1.0 } else { -1.0 })
        + rng.range_f64(-0.06, 0.06) * dist;
    let p1 = Point {
        x: from.x + dx / 3.0 + nx * bend1,
        y: from.y + dy / 3.0 + ny * bend1,
    };
    let p2 = Point {
        x: from.x + 2.0 * dx / 3.0 + nx * bend2,
        y: from.y + 2.0 * dy / 3.0 + ny * bend2,
    };

    let mut out = Vec::with_capacity(steps + 2);
    for i in 0..steps {
        let t = i as f64 / (steps - 1) as f64;
        let s = minimum_jerk(t);
        let mut p = cubic_bezier(from, p1, p2, to, s);
        if i == 0 {
            p = from;
        } else if i == steps - 1 {
            p = to;
        } else {
            p.x += rng.range_f64(-0.7, 0.7);
            p.y += rng.range_f64(-0.7, 0.7);
        }
        out.push((p, scaled_ms(rng.range_u64(6, 18), cfg.time_scale)));
    }

    if dist > 120.0 && rng.chance(cfg.overshoot_probability) {
        let over = rng.range_f64(2.0, 6.0);
        let dir_bias = rng.range_f64(-0.25, 0.25);
        let ox = ux * over + nx * over * dir_bias;
        let oy = uy * over + ny * over * dir_bias;
        out.insert(
            out.len() - 1,
            (
                Point {
                    x: to.x + ox * 0.55,
                    y: to.y + oy * 0.55,
                },
                scaled_ms(rng.range_u64(6, 18), cfg.time_scale),
            ),
        );
        out.insert(
            out.len() - 1,
            (
                Point {
                    x: to.x + ox,
                    y: to.y + oy,
                },
                scaled_ms(rng.range_u64(6, 18), cfg.time_scale),
            ),
        );
    }
    out
}

/// 为 `text` 的每个字符规划 `(pre_delay_ms, dwell_ms)`。
///
/// 基础击键间隔 50–140ms，空格与标点略微拉长，按键停留 35–95ms。
pub fn plan_typing_plan(
    text: &str,
    cfg: &HumanInputConfig,
    rng: &mut SplitMix64,
) -> Vec<(u64, u64)> {
    text.chars()
        .map(|ch| {
            let base = rng.range_u64(50, 140);
            let pre = if ch == ' ' || ch == '\u{3000}' {
                base + rng.range_u64(20, 45)
            } else if ch.is_ascii_punctuation()
                || matches!(
                    ch,
                    '，' | '。' | '！' | '？' | '、' | '；' | '：' | '（' | '）'
                )
            {
                base + rng.range_u64(15, 40)
            } else {
                base
            };
            let dwell = rng.range_u64(35, 95);
            (
                scaled_ms(pre, cfg.time_scale),
                scaled_ms(dwell, cfg.time_scale),
            )
        })
        .collect()
}

/// 把滚动增量拆成 4–12 步带先加速后减速包络的 `(dx, dy, delay_ms)`，分片之和精确等于增量。
pub fn plan_scroll_steps(
    delta_x: f64,
    delta_y: f64,
    cfg: &HumanInputConfig,
    rng: &mut SplitMix64,
) -> Vec<(f64, f64, u64)> {
    let n = rng.range_u64(4, 12) as usize;
    let mut weights = Vec::with_capacity(n);
    for i in 0..n {
        let phase = ((i as f64) + 0.5) / (n as f64);
        let bell = (std::f64::consts::PI * phase).sin();
        weights.push(bell * rng.range_f64(0.9, 1.1));
    }
    let w_sum: f64 = weights.iter().sum();
    let denom = if w_sum > 1e-9 { w_sum } else { n as f64 };
    let mut out = Vec::with_capacity(n);
    let mut acc_x = 0.0;
    let mut acc_y = 0.0;
    for (i, w) in weights.iter().enumerate() {
        let (dx, dy) = if i + 1 == n {
            (delta_x - acc_x, delta_y - acc_y)
        } else {
            let dx = delta_x * (*w / denom);
            let dy = delta_y * (*w / denom);
            acc_x += dx;
            acc_y += dy;
            (dx, dy)
        };
        out.push((dx, dy, scaled_ms(rng.range_u64(12, 28), cfg.time_scale)));
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct KeySpec {
    code: &'static str,
    vk: i64,
}

fn ascii_key_spec(ch: char) -> KeySpec {
    let lower = ch.to_ascii_lowercase();
    if lower.is_ascii_lowercase() {
        let code = match lower {
            'a' => "KeyA",
            'b' => "KeyB",
            'c' => "KeyC",
            'd' => "KeyD",
            'e' => "KeyE",
            'f' => "KeyF",
            'g' => "KeyG",
            'h' => "KeyH",
            'i' => "KeyI",
            'j' => "KeyJ",
            'k' => "KeyK",
            'l' => "KeyL",
            'm' => "KeyM",
            'n' => "KeyN",
            'o' => "KeyO",
            'p' => "KeyP",
            'q' => "KeyQ",
            'r' => "KeyR",
            's' => "KeyS",
            't' => "KeyT",
            'u' => "KeyU",
            'v' => "KeyV",
            'w' => "KeyW",
            'x' => "KeyX",
            'y' => "KeyY",
            _ => "KeyZ",
        };
        return KeySpec {
            code,
            vk: i64::from(lower.to_ascii_uppercase() as u8),
        };
    }
    if ch.is_ascii_digit() {
        let vk = i64::from(ch as u8);
        let code = match ch {
            '0' => "Digit0",
            '1' => "Digit1",
            '2' => "Digit2",
            '3' => "Digit3",
            '4' => "Digit4",
            '5' => "Digit5",
            '6' => "Digit6",
            '7' => "Digit7",
            '8' => "Digit8",
            _ => "Digit9",
        };
        return KeySpec { code, vk };
    }
    if ch == ' ' {
        return KeySpec {
            code: "Space",
            vk: 32,
        };
    }
    match ch {
        '-' => KeySpec {
            code: "Minus",
            vk: 189,
        },
        '=' => KeySpec {
            code: "Equal",
            vk: 187,
        },
        '[' => KeySpec {
            code: "BracketLeft",
            vk: 219,
        },
        ']' => KeySpec {
            code: "BracketRight",
            vk: 221,
        },
        '\\' => KeySpec {
            code: "Backslash",
            vk: 220,
        },
        ';' => KeySpec {
            code: "Semicolon",
            vk: 186,
        },
        '\'' => KeySpec {
            code: "Quote",
            vk: 222,
        },
        ',' => KeySpec {
            code: "Comma",
            vk: 188,
        },
        '.' => KeySpec {
            code: "Period",
            vk: 190,
        },
        '/' => KeySpec {
            code: "Slash",
            vk: 191,
        },
        '`' => KeySpec {
            code: "Backquote",
            vk: 192,
        },
        _ => KeySpec { code: "", vk: 0 },
    }
}

fn named_key_spec(key: &str) -> Option<KeySpec> {
    Some(match key {
        "Enter" => KeySpec {
            code: "Enter",
            vk: 13,
        },
        "Tab" => KeySpec { code: "Tab", vk: 9 },
        "Escape" => KeySpec {
            code: "Escape",
            vk: 27,
        },
        "Backspace" => KeySpec {
            code: "Backspace",
            vk: 8,
        },
        "Delete" => KeySpec {
            code: "Delete",
            vk: 46,
        },
        "ArrowUp" => KeySpec {
            code: "ArrowUp",
            vk: 38,
        },
        "ArrowDown" => KeySpec {
            code: "ArrowDown",
            vk: 40,
        },
        "ArrowLeft" => KeySpec {
            code: "ArrowLeft",
            vk: 37,
        },
        "ArrowRight" => KeySpec {
            code: "ArrowRight",
            vk: 39,
        },
        "Space" | " " => KeySpec {
            code: "Space",
            vk: 32,
        },
        "Home" => KeySpec {
            code: "Home",
            vk: 36,
        },
        "End" => KeySpec {
            code: "End",
            vk: 35,
        },
        "PageUp" => KeySpec {
            code: "PageUp",
            vk: 33,
        },
        "PageDown" => KeySpec {
            code: "PageDown",
            vk: 34,
        },
        "Shift" | "ShiftLeft" => KeySpec {
            code: "ShiftLeft",
            vk: 16,
        },
        "Control" | "ControlLeft" => KeySpec {
            code: "ControlLeft",
            vk: 17,
        },
        "Alt" | "AltLeft" => KeySpec {
            code: "AltLeft",
            vk: 18,
        },
        _ => return None,
    })
}

/// 基于 `PipeCdp` 的拟人输入客户端（内部维护会话缓存与鼠标光标位置）。
pub struct HumanInput {
    pipe: PipeCdp,
    config: HumanInputConfig,
    rng: StdMutex<SplitMix64>,
    cursor: StdMutex<Point>,
    session_id: AsyncMutex<Option<String>>,
}

impl HumanInput {
    pub fn new(pipe: PipeCdp, config: HumanInputConfig) -> Self {
        let mut rng = match config.seed {
            Some(seed) => SplitMix64::new(seed),
            None => SplitMix64::from_entropy(),
        };
        let start = Point {
            x: 120.0 + rng.range_f64(0.0, 24.0),
            y: 120.0 + rng.range_f64(0.0, 24.0),
        };
        Self {
            pipe,
            config,
            rng: StdMutex::new(rng),
            cursor: StdMutex::new(start),
            session_id: AsyncMutex::new(None),
        }
    }

    fn rng_guard(&self) -> MutexGuard<'_, SplitMix64> {
        self.rng.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cursor_pos(&self) -> Point {
        *self.cursor.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_cursor_pos(&self, p: Point) {
        *self.cursor.lock().unwrap_or_else(PoisonError::into_inner) = p;
    }

    fn rand_scaled_ms(&self, min: u64, max: u64) -> u64 {
        let raw = self.rng_guard().range_u64(min, max);
        scaled_ms(raw, self.config.time_scale)
    }

    async fn sleep_ms(ms: u64) {
        if ms > 0 {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
    }

    async fn fetch_session_id(&self) -> Result<String, CdpError> {
        let targets = self.pipe.send("Target.getTargets", json!({}), None).await?;
        let empty = Vec::new();
        let list = targets
            .get("targetInfos")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        let mut target_id: Option<String> = None;
        for t in list {
            if t.get("type").and_then(Value::as_str) != Some("page") {
                continue;
            }
            let url = t.get("url").and_then(Value::as_str).unwrap_or("");
            if url.starts_with("devtools://") || url.starts_with("chrome-extension://") {
                continue;
            }
            if let Some(id) = t
                .get("targetId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                target_id = Some(id.to_string());
                break;
            }
        }
        let tid = target_id.ok_or(CdpError::NoPage)?;
        let attached = self
            .pipe
            .send(
                "Target.attachToTarget",
                json!({ "targetId": tid, "flatten": true }),
                None,
            )
            .await?;
        let sid = attached
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CdpError::Protocol {
                code: -32000,
                message: "Target.attachToTarget missing sessionId".to_string(),
            })?
            .to_string();
        *self.session_id.lock().await = Some(sid.clone());
        Ok(sid)
    }

    async fn session_id(&self) -> Result<String, CdpError> {
        if let Some(sid) = self.session_id.lock().await.clone() {
            return Ok(sid);
        }
        self.fetch_session_id().await
    }

    async fn invalidate_session(&self, expected: &str) {
        let mut guard = self.session_id.lock().await;
        if guard.as_deref() == Some(expected) {
            *guard = None;
        }
    }

    async fn send_page(&self, method: &str, params: Value) -> Result<Value, CdpError> {
        let sid = self.session_id().await?;
        match self.pipe.send(method, params.clone(), Some(&sid)).await {
            Ok(v) => Ok(v),
            Err(_) => {
                self.invalidate_session(&sid).await;
                let sid2 = self.fetch_session_id().await?;
                self.pipe.send(method, params, Some(&sid2)).await
            }
        }
    }

    async fn dispatch_mouse(&self, params: Value) -> Result<(), CdpError> {
        self.send_page("Input.dispatchMouseEvent", params)
            .await
            .map(|_| ())
    }

    async fn dispatch_key(&self, params: Value) -> Result<(), CdpError> {
        self.send_page("Input.dispatchKeyEvent", params)
            .await
            .map(|_| ())
    }

    async fn press_enter_with_dwell(&self, dwell_ms: u64) -> Result<(), CdpError> {
        self.dispatch_key(json!({
            "type": "keyDown",
            "key": "Enter",
            "code": "Enter",
            "windowsVirtualKeyCode": 13,
            "nativeVirtualKeyCode": 13,
            "text": "\r",
            "unmodifiedText": "\r",
        }))
        .await?;
        Self::sleep_ms(dwell_ms).await;
        self.dispatch_key(json!({
            "type": "keyUp",
            "key": "Enter",
            "code": "Enter",
            "windowsVirtualKeyCode": 13,
            "nativeVirtualKeyCode": 13,
        }))
        .await
    }

    /// 沿拟人轨迹平滑移动鼠标到 `target`，返回最终落点。
    pub async fn move_to(&self, target: Point) -> Result<Point, CdpError> {
        let from = self.cursor_pos();
        let trajectory = {
            let mut rng = self.rng_guard();
            plan_mouse_trajectory(from, target, &self.config, &mut rng)
        };
        for (p, delay_ms) in trajectory {
            Self::sleep_ms(delay_ms).await;
            self.dispatch_mouse(json!({
                "type": "mouseMoved",
                "x": p.x,
                "y": p.y,
                "button": "none",
                "buttons": 0,
            }))
            .await?;
            self.set_cursor_pos(p);
        }
        self.set_cursor_pos(target);
        Ok(target)
    }

    /// 在矩形内采样拟人落点并移动鼠标悬停，返回落点。
    pub async fn hover_rect(&self, rect: Rect) -> Result<Point, CdpError> {
        let target = {
            let mut rng = self.rng_guard();
            sample_point_in_rect(rect, &mut rng)
        };
        self.move_to(target).await?;
        let pause = self.rand_scaled_ms(25, 90);
        Self::sleep_ms(pause).await;
        Ok(target)
    }

    /// 拟人移动到矩形内落点 → 悬停 → 左键按下 → 停留 → 释放，返回落点。
    pub async fn click_rect(&self, rect: Rect) -> Result<Point, CdpError> {
        let p = self.hover_rect(rect).await?;
        let hover_ms = self.rand_scaled_ms(40, 130);
        Self::sleep_ms(hover_ms).await;
        self.dispatch_mouse(json!({
            "type": "mousePressed",
            "x": p.x,
            "y": p.y,
            "button": "left",
            "buttons": 1,
            "clickCount": 1,
        }))
        .await?;
        let hold_ms = self.rand_scaled_ms(35, 110);
        Self::sleep_ms(hold_ms).await;
        self.dispatch_mouse(json!({
            "type": "mouseReleased",
            "x": p.x,
            "y": p.y,
            "button": "left",
            "buttons": 0,
            "clickCount": 1,
        }))
        .await?;
        Ok(p)
    }

    /// 拟人逐字符输入：ASCII 可打印字符走 `keyDown`/`keyUp`，`\n` 发 Enter，非 ASCII 走 `Input.insertText`。
    pub async fn type_text(&self, text: &str) -> Result<(), CdpError> {
        let plan = {
            let mut rng = self.rng_guard();
            plan_typing_plan(text, &self.config, &mut rng)
        };
        for (ch, (pre_delay_ms, dwell_ms)) in text.chars().zip(plan) {
            Self::sleep_ms(pre_delay_ms).await;
            if ch == '\n' || ch == '\r' {
                self.press_enter_with_dwell(dwell_ms).await?;
                continue;
            }
            if ch.is_ascii() && (ch == ' ' || ch.is_ascii_graphic()) {
                let spec = ascii_key_spec(ch);
                let ch_s = ch.to_string();
                self.dispatch_key(json!({
                    "type": "keyDown",
                    "key": ch_s,
                    "code": spec.code,
                    "windowsVirtualKeyCode": spec.vk,
                    "nativeVirtualKeyCode": spec.vk,
                    "text": ch_s,
                    "unmodifiedText": ch_s,
                }))
                .await?;
                Self::sleep_ms(dwell_ms).await;
                self.dispatch_key(json!({
                    "type": "keyUp",
                    "key": ch_s,
                    "code": spec.code,
                    "windowsVirtualKeyCode": spec.vk,
                    "nativeVirtualKeyCode": spec.vk,
                }))
                .await?;
            } else {
                let ch_s = ch.to_string();
                self.send_page("Input.insertText", json!({ "text": ch_s }))
                    .await?;
                Self::sleep_ms(dwell_ms).await;
            }
        }
        Ok(())
    }

    /// 模拟功能键或单字符按键：`keyDown` → 停留 30–75ms → `keyUp`。
    pub async fn press_key(&self, key: &str) -> Result<(), CdpError> {
        let spec = named_key_spec(key).or_else(|| {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c != '\n' && c != '\r' => Some(ascii_key_spec(c)),
                _ => None,
            }
        });
        let dwell_ms = self.rand_scaled_ms(30, 75);
        if let Some(spec) = spec {
            let mut down = json!({
                "type": "keyDown",
                "key": key,
                "code": spec.code,
                "windowsVirtualKeyCode": spec.vk,
                "nativeVirtualKeyCode": spec.vk,
            });
            if key == "Enter" {
                down["text"] = json!("\r");
                down["unmodifiedText"] = json!("\r");
            } else if spec.vk == 32 {
                down["text"] = json!(" ");
                down["unmodifiedText"] = json!(" ");
            } else if key.chars().count() == 1 && key != "Space" {
                down["text"] = json!(key);
                down["unmodifiedText"] = json!(key);
            }
            self.dispatch_key(down).await?;
            Self::sleep_ms(dwell_ms).await;
            self.dispatch_key(json!({
                "type": "keyUp",
                "key": key,
                "code": spec.code,
                "windowsVirtualKeyCode": spec.vk,
                "nativeVirtualKeyCode": spec.vk,
            }))
            .await
        } else {
            self.dispatch_key(json!({
                "type": "keyDown",
                "key": key,
            }))
            .await?;
            Self::sleep_ms(dwell_ms).await;
            self.dispatch_key(json!({
                "type": "keyUp",
                "key": key,
            }))
            .await
        }
    }

    /// 拟人滚轮滚动：若给定 `at` 先移动到该点，再按分片发送 `mouseWheel`。
    pub async fn scroll(
        &self,
        delta_x: f64,
        delta_y: f64,
        at: Option<Point>,
    ) -> Result<(), CdpError> {
        if let Some(p) = at {
            self.move_to(p).await?;
        }
        let origin = self.cursor_pos();
        let steps = {
            let mut rng = self.rng_guard();
            plan_scroll_steps(delta_x, delta_y, &self.config, &mut rng)
        };
        for (dx, dy, delay_ms) in steps {
            self.dispatch_mouse(json!({
                "type": "mouseWheel",
                "x": origin.x,
                "y": origin.y,
                "deltaX": dx,
                "deltaY": dy,
            }))
            .await?;
            Self::sleep_ms(delay_ms).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn approx(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn splitmix64_is_deterministic_and_spreads_values() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        let mut seen = HashSet::new();
        for _ in 0..1000 {
            let x = a.next_u64();
            assert_eq!(x, b.next_u64());
            seen.insert(x);
        }
        assert_eq!(seen.len(), 1000);
        for _ in 0..100 {
            let f = a.next_f64();
            assert!((0.0..1.0).contains(&f));
            let r = a.range_u64(6, 18);
            assert!((6..=18).contains(&r));
        }
    }

    #[test]
    fn sample_point_stays_inside_inner_bounds_and_varies() {
        let mut rng = SplitMix64::new(7);
        let rect = Rect {
            left: 100.0,
            top: 200.0,
            width: 120.0,
            height: 40.0,
        };
        let mut xs = HashSet::new();
        let mut exact_center_count = 0;
        for _ in 0..2000 {
            let p = sample_point_in_rect(rect, &mut rng);
            assert!(p.x >= rect.left + 1.0 && p.x <= rect.left + rect.width - 1.0);
            assert!(p.y >= rect.top + 1.0 && p.y <= rect.top + rect.height - 1.0);
            assert!(p.x >= rect.left + rect.width * 0.2 && p.x <= rect.left + rect.width * 0.8);
            assert!(p.y >= rect.top + rect.height * 0.2 && p.y <= rect.top + rect.height * 0.8);
            let key = (p.x.to_bits(), p.y.to_bits());
            xs.insert(key);
            if approx(p.x, rect.left + rect.width / 2.0, 1e-12)
                && approx(p.y, rect.top + rect.height / 2.0, 1e-12)
            {
                exact_center_count += 1;
            }
        }
        assert!(xs.len() > 1900, "落点应高度分散，实际去重数 {}", xs.len());
        assert!(exact_center_count < 20, "不应集中在精确中心");

        // 极小元素退回中心且不越界 panic。
        let tiny = Rect {
            left: 5.0,
            top: 5.0,
            width: 1.5,
            height: 1.0,
        };
        let tp = sample_point_in_rect(tiny, &mut rng);
        assert!(approx(tp.x, 5.75, 1e-9) && approx(tp.y, 5.5, 1e-9));
    }

    #[test]
    fn trajectory_converges_is_continuous_and_respects_steps_and_delays() {
        let cfg = HumanInputConfig::default().with_seed(123);
        let mut rng = SplitMix64::new(123);
        for &(from, to) in &[
            (Point { x: 10.0, y: 20.0 }, Point { x: 10.0, y: 20.0 }),
            (Point { x: 0.0, y: 0.0 }, Point { x: 80.0, y: 30.0 }),
            (Point { x: 50.0, y: 400.0 }, Point { x: 920.0, y: 120.0 }),
            (
                Point {
                    x: 1200.0,
                    y: 100.0,
                },
                Point { x: 20.0, y: 780.0 },
            ),
        ] {
            for _ in 0..50 {
                let traj = plan_mouse_trajectory(from, to, &cfg, &mut rng);
                assert!(!traj.is_empty());
                assert_eq!(traj.first().map(|s| s.0), Some(from));
                assert_eq!(traj.last().map(|s| s.0), Some(to));
                for w in traj.windows(2) {
                    let dx = w[1].0.x - w[0].0.x;
                    let dy = w[1].0.y - w[0].0.y;
                    let jump = (dx * dx + dy * dy).sqrt();
                    assert!(jump < 400.0, "相邻轨迹点跳变过大: {jump}");
                }
                for (_, d) in &traj {
                    assert!((6..=18).contains(d), "步延迟应在 6..=18ms: {d}");
                }
                let normal_steps = traj.len();
                assert!(normal_steps >= cfg.min_steps);
                assert!(normal_steps <= cfg.max_steps + 2);
            }
        }
    }

    #[test]
    fn trajectory_overshoot_stays_small_and_recovers() {
        let cfg = HumanInputConfig {
            overshoot_probability: 1.0,
            ..HumanInputConfig::default()
        };
        let mut rng = SplitMix64::new(999);
        let from = Point { x: 0.0, y: 0.0 };
        let to = Point { x: 300.0, y: 0.0 };
        let mut saw_overshoot = false;
        for _ in 0..50 {
            let traj = plan_mouse_trajectory(from, to, &cfg, &mut rng);
            let max_x = traj.iter().map(|s| s.0.x).fold(f64::MIN, f64::max);
            if max_x > to.x + 1.5 {
                saw_overshoot = true;
                assert!(max_x <= to.x + 8.0, "过冲幅度应控制在 2~6px 量级: {max_x}");
            }
            assert_eq!(traj.last().map(|s| s.0), Some(to));
        }
        assert!(saw_overshoot);

        // overshoot_probability = 0 时不产生过冲。
        let cfg0 = HumanInputConfig {
            overshoot_probability: 0.0,
            ..HumanInputConfig::default()
        };
        for _ in 0..30 {
            let traj = plan_mouse_trajectory(from, to, &cfg0, &mut rng);
            assert!(traj.iter().all(|s| s.0.x <= to.x + 1.0));
        }
    }

    #[test]
    fn typing_plan_ranges_are_human_like() {
        let cfg = HumanInputConfig::default();
        let mut rng = SplitMix64::new(55);
        let text = "Hello, world! 123";
        let plan = plan_typing_plan(text, &cfg, &mut rng);
        assert_eq!(plan.len(), text.chars().count());
        let mut sum_alpha = 0u64;
        let mut alpha_cnt = 0u64;
        for (ch, (pre, dwell)) in text.chars().zip(plan.iter()) {
            assert!((35..=95).contains(dwell), "dwell 超出 35..=95: {dwell}");
            if ch.is_ascii_alphanumeric() {
                assert!((50..=140).contains(pre), "字母 pre_delay 超出范围: {pre}");
                sum_alpha += *pre;
                alpha_cnt += 1;
            } else if ch == ' ' || ch == ',' {
                assert!(*pre >= 65, "空格/标点间隔应拉长: {pre}");
            }
        }
        assert!(alpha_cnt > 0);
        assert!(sum_alpha / alpha_cnt >= 50);
    }

    #[test]
    fn scroll_steps_sum_exactly_and_have_envelope() {
        let cfg = HumanInputConfig::default();
        let mut rng = SplitMix64::new(77);
        for &(dx, dy) in &[(0.0, 600.0), (120.5, -333.3), (0.0, 0.0), (-15.0, 2400.0)] {
            for _ in 0..50 {
                let steps = plan_scroll_steps(dx, dy, &cfg, &mut rng);
                assert!((4..=12).contains(&steps.len()));
                let sx: f64 = steps.iter().map(|s| s.0).sum();
                let sy: f64 = steps.iter().map(|s| s.1).sum();
                assert!((sx - dx).abs() < 1e-9, "dx 不守恒: {sx} vs {dx}");
                assert!((sy - dy).abs() < 1e-9, "dy 不守恒: {sy} vs {dy}");
                for (_, _, delay) in &steps {
                    assert!(*delay >= 12 && *delay <= 28);
                }
            }
        }
        // 典型大步滚动的中间段单步位移应大于首尾段（先加速后减速）。
        let steps = plan_scroll_steps(0.0, 1000.0, &cfg, &mut rng);
        let n = steps.len();
        let first = steps[0].1.abs();
        let mid = steps[n / 2].1.abs();
        let last = steps[n - 1].1.abs();
        assert!(mid > first && mid > last);
    }

    fn pipe_file<R>(pipe_end: R) -> std::fs::File
    where
        std::fs::File: FromPipeEnd<R>,
    {
        <std::fs::File as FromPipeEnd<R>>::from_pipe_end(pipe_end)
    }

    trait FromPipeEnd<R> {
        fn from_pipe_end(end: R) -> std::fs::File;
    }

    #[cfg(windows)]
    impl<R: Into<std::os::windows::io::OwnedHandle>> FromPipeEnd<R> for std::fs::File {
        fn from_pipe_end(end: R) -> std::fs::File {
            std::fs::File::from(end.into())
        }
    }

    #[cfg(unix)]
    impl<R: Into<std::os::fd::OwnedFd>> FromPipeEnd<R> for std::fs::File {
        fn from_pipe_end(end: R) -> std::fs::File {
            std::fs::File::from(end.into())
        }
    }

    struct MockBrowser {
        frames: std::sync::Arc<StdMutex<Vec<Value>>>,
        handle: tokio::task::JoinHandle<()>,
    }

    impl MockBrowser {
        fn methods(&self) -> Vec<String> {
            self.frames
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .filter_map(|v| v.get("method").and_then(Value::as_str).map(str::to_string))
                .collect()
        }

        fn snapshot(&self) -> Vec<Value> {
            self.frames
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        async fn stop(&mut self) {
            self.handle.abort();
            let _ = (&mut self.handle).await;
        }
    }

    /// 启动一对匿名管道，返回 `(PipeCdp, MockBrowser)`。
    async fn spawn_mock_human_input(fail_first_session: bool) -> (PipeCdp, MockBrowser) {
        let (c2b_r, c2b_w) = std::io::pipe().unwrap();
        let (b2c_r, b2c_w) = std::io::pipe().unwrap();
        let pipe = PipeCdp::new(
            tokio::fs::File::from_std(pipe_file(b2c_r)),
            tokio::fs::File::from_std(pipe_file(c2b_w)),
        );
        let mut in_r = tokio::fs::File::from_std(pipe_file(c2b_r));
        let mut out_w = tokio::fs::File::from_std(pipe_file(b2c_w));
        let frames = std::sync::Arc::new(StdMutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&frames);

        let handle = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            let mut attach_count = 0usize;
            let mut rejected_once = false;
            loop {
                let n = match in_r.read(&mut chunk).await {
                    Ok(n) if n > 0 => n,
                    _ => break,
                };
                buf.extend_from_slice(&chunk[..n]);
                while let Some(pos) = buf.iter().position(|b| *b == 0) {
                    let frame: Vec<u8> = buf.drain(..=pos).collect();
                    let Ok(msg) = serde_json::from_slice::<Value>(&frame[..frame.len() - 1]) else {
                        continue;
                    };
                    let method = msg
                        .get("method")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let sid = msg
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    sink.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(msg.clone());
                    let id = msg.get("id").cloned().unwrap_or(Value::Null);

                    if fail_first_session
                        && !rejected_once
                        && method == "Input.dispatchMouseEvent"
                        && let Some(s) = &sid
                        && s == "S-1"
                    {
                        rejected_once = true;
                        let resp = json!({
                            "id": id,
                            "error": { "code": -32601, "message": "Session closed" }
                        });
                        let mut bytes = resp.to_string().into_bytes();
                        bytes.push(0);
                        let _ = out_w.write_all(&bytes).await;
                        continue;
                    }

                    let result = match method.as_str() {
                        "Target.getTargets" => json!({
                            "targetInfos": [
                                { "targetId": "devtools-1", "type": "page", "url": "devtools://devtools/bundled/inspector.html" },
                                { "targetId": "ext-1", "type": "page", "url": "chrome-extension://abcdef/page.html" },
                                { "targetId": "sw-1", "type": "service_worker", "url": "chrome-extension://abcdef/sw.js" },
                                { "targetId": "T-page", "type": "page", "url": "https://example.com/" }
                            ]
                        }),
                        "Target.attachToTarget" => {
                            attach_count += 1;
                            json!({ "sessionId": format!("S-{attach_count}") })
                        }
                        _ => json!({}),
                    };
                    let resp = json!({ "id": id, "result": result });
                    let mut bytes = resp.to_string().into_bytes();
                    bytes.push(0);
                    if out_w.write_all(&bytes).await.is_err() {
                        break;
                    }
                    let _ = out_w.flush().await;
                }
            }
        });

        (pipe, MockBrowser { frames, handle })
    }

    #[tokio::test]
    async fn human_input_end_to_end_sends_trusted_input_methods_without_domain_enables() {
        let (pipe, mut mock) = spawn_mock_human_input(false).await;
        let hi = HumanInput::new(
            pipe.clone(),
            HumanInputConfig::instant_for_test().with_seed(2026),
        );

        let rect = Rect {
            left: 100.0,
            top: 150.0,
            width: 200.0,
            height: 50.0,
        };
        let p = hi.click_rect(rect).await.unwrap();
        assert!(p.x >= 101.0 && p.x <= 299.0 && p.y >= 151.0 && p.y <= 199.0);
        let p2 = hi
            .hover_rect(Rect {
                left: 50.0,
                top: 60.0,
                width: 80.0,
                height: 30.0,
            })
            .await
            .unwrap();
        assert!(p2.x >= 51.0 && p2.y >= 61.0);

        hi.type_text("Hi, 世界!\n").await.unwrap();
        hi.press_key("Tab").await.unwrap();
        hi.press_key("Backspace").await.unwrap();
        hi.press_key("ArrowLeft").await.unwrap();
        hi.press_key("a").await.unwrap();
        hi.press_key("Space").await.unwrap();
        hi.scroll(0.0, 480.0, Some(Point { x: 300.0, y: 300.0 }))
            .await
            .unwrap();

        pipe.close();
        mock.stop().await;

        let methods = mock.methods();
        for required in [
            "Target.getTargets",
            "Target.attachToTarget",
            "Input.dispatchMouseEvent",
            "Input.dispatchKeyEvent",
        ] {
            assert!(
                methods.iter().any(|m| m == required),
                "缺少 {required}: {methods:?}"
            );
        }
        assert!(
            methods.iter().any(|m| m == "Input.insertText"),
            "非 ASCII 应走 Input.insertText"
        );
        let allowed_methods = [
            "Target.getTargets",
            "Target.attachToTarget",
            "Input.dispatchMouseEvent",
            "Input.dispatchKeyEvent",
            "Input.insertText",
        ];
        for m in &methods {
            assert!(
                allowed_methods.contains(&m.as_str()),
                "仅允许 Target.getTargets / Target.attachToTarget / Input.*，发现额外方法 {m}"
            );
        }
        let frames = mock.snapshot();
        let attach_req = frames
            .iter()
            .find(|f| f["method"] == "Target.attachToTarget")
            .unwrap();
        assert_eq!(attach_req["params"]["targetId"], "T-page");
        assert_eq!(attach_req["params"]["flatten"], true);

        // 确认输入会话带上了 attach 得到的 sessionId，且 mousePressed/Released 参数符合规范。
        let pressed: Vec<_> = frames
            .iter()
            .filter(|f| {
                f["method"] == "Input.dispatchMouseEvent" && f["params"]["type"] == "mousePressed"
            })
            .collect();
        assert!(!pressed.is_empty());
        for pr in &pressed {
            assert_eq!(pr["sessionId"], "S-1");
            assert_eq!(pr["params"]["button"], "left");
            assert_eq!(pr["params"]["clickCount"], 1);
        }
        let wheels: Vec<_> = frames
            .iter()
            .filter(|f| {
                f["method"] == "Input.dispatchMouseEvent" && f["params"]["type"] == "mouseWheel"
            })
            .collect();
        assert!(!wheels.is_empty());
        let total_dy: f64 = wheels
            .iter()
            .map(|w| w["params"]["deltaY"].as_f64().unwrap_or(0.0))
            .sum();
        assert!((total_dy - 480.0).abs() < 1e-6);
    }

    #[tokio::test]
    async fn human_input_retries_once_on_stale_session() {
        let (pipe, mut mock) = spawn_mock_human_input(true).await;
        let hi = HumanInput::new(
            pipe.clone(),
            HumanInputConfig::instant_for_test().with_seed(99),
        );
        let rect = Rect {
            left: 10.0,
            top: 10.0,
            width: 60.0,
            height: 30.0,
        };
        hi.click_rect(rect).await.unwrap();
        pipe.close();
        mock.stop().await;

        let frames = mock.snapshot();
        let attach_calls = frames
            .iter()
            .filter(|f| f["method"] == "Target.attachToTarget")
            .count();
        assert_eq!(attach_calls, 2, "session 失效后应清空缓存重新 attach 一次");
        assert!(
            frames
                .iter()
                .any(|f| f.get("sessionId").and_then(Value::as_str) == Some("S-2"))
        );
    }
}
