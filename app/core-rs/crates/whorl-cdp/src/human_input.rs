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

pub(crate) fn scaled_ms(raw_ms: u64, time_scale: f64) -> u64 {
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
    shift: bool,
    unmodified_text: char,
    location: i64,
}

const MODIFIER_SHIFT: u8 = 8;

fn key_spec(code: &'static str, vk: i64, shift: bool, unmodified_text: char) -> KeySpec {
    KeySpec {
        code,
        vk,
        shift,
        unmodified_text,
        location: 0,
    }
}

fn modifier_key_spec(code: &'static str, vk: i64, location: i64) -> KeySpec {
    KeySpec {
        code,
        vk,
        shift: false,
        unmodified_text: '\0',
        location,
    }
}

fn ascii_key_spec(ch: char) -> KeySpec {
    if ch.is_ascii_alphabetic() {
        let lower = ch.to_ascii_lowercase();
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
        return key_spec(
            code,
            i64::from(lower.to_ascii_uppercase() as u8),
            ch.is_uppercase(),
            lower,
        );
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
        return key_spec(code, vk, false, ch);
    }
    match ch {
        ' ' => key_spec("Space", 32, false, ' '),
        '!' => key_spec("Digit1", 49, true, '1'),
        '@' => key_spec("Digit2", 50, true, '2'),
        '#' => key_spec("Digit3", 51, true, '3'),
        '$' => key_spec("Digit4", 52, true, '4'),
        '%' => key_spec("Digit5", 53, true, '5'),
        '^' => key_spec("Digit6", 54, true, '6'),
        '&' => key_spec("Digit7", 55, true, '7'),
        '*' => key_spec("Digit8", 56, true, '8'),
        '(' => key_spec("Digit9", 57, true, '9'),
        ')' => key_spec("Digit0", 48, true, '0'),
        '_' => key_spec("Minus", 189, true, '-'),
        '-' => key_spec("Minus", 189, false, '-'),
        '+' => key_spec("Equal", 187, true, '='),
        '=' => key_spec("Equal", 187, false, '='),
        '{' => key_spec("BracketLeft", 219, true, '['),
        '[' => key_spec("BracketLeft", 219, false, '['),
        '}' => key_spec("BracketRight", 221, true, ']'),
        ']' => key_spec("BracketRight", 221, false, ']'),
        '|' => key_spec("Backslash", 220, true, '\\'),
        '\\' => key_spec("Backslash", 220, false, '\\'),
        ':' => key_spec("Semicolon", 186, true, ';'),
        ';' => key_spec("Semicolon", 186, false, ';'),
        '"' => key_spec("Quote", 222, true, '\''),
        '\'' => key_spec("Quote", 222, false, '\''),
        '<' => key_spec("Comma", 188, true, ','),
        ',' => key_spec("Comma", 188, false, ','),
        '>' => key_spec("Period", 190, true, '.'),
        '.' => key_spec("Period", 190, false, '.'),
        '?' => key_spec("Slash", 191, true, '/'),
        '/' => key_spec("Slash", 191, false, '/'),
        '~' => key_spec("Backquote", 192, true, '`'),
        '`' => key_spec("Backquote", 192, false, '`'),
        _ => key_spec("", 0, false, ch),
    }
}

fn named_key_spec(key: &str) -> Option<KeySpec> {
    Some(match key {
        "Enter" => key_spec("Enter", 13, false, '\r'),
        "Tab" => key_spec("Tab", 9, false, '\0'),
        "Escape" => key_spec("Escape", 27, false, '\0'),
        "Backspace" => key_spec("Backspace", 8, false, '\0'),
        "Delete" => key_spec("Delete", 46, false, '\0'),
        "ArrowUp" => key_spec("ArrowUp", 38, false, '\0'),
        "ArrowDown" => key_spec("ArrowDown", 40, false, '\0'),
        "ArrowLeft" => key_spec("ArrowLeft", 37, false, '\0'),
        "ArrowRight" => key_spec("ArrowRight", 39, false, '\0'),
        "Space" | " " => key_spec("Space", 32, false, ' '),
        "Home" => key_spec("Home", 36, false, '\0'),
        "End" => key_spec("End", 35, false, '\0'),
        "PageUp" => key_spec("PageUp", 33, false, '\0'),
        "PageDown" => key_spec("PageDown", 34, false, '\0'),
        "Shift" | "ShiftLeft" => modifier_key_spec("ShiftLeft", 16, 1),
        "ShiftRight" => modifier_key_spec("ShiftRight", 16, 2),
        "Control" | "ControlLeft" => modifier_key_spec("ControlLeft", 17, 1),
        "ControlRight" => modifier_key_spec("ControlRight", 17, 2),
        "Alt" | "AltLeft" => modifier_key_spec("AltLeft", 18, 1),
        "AltRight" => modifier_key_spec("AltRight", 18, 2),
        _ => return None,
    })
}

fn now_unix_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// 基于 `PipeCdp` 的拟人输入客户端（内部维护会话缓存与鼠标光标位置）。
pub struct HumanInput {
    pipe: PipeCdp,
    config: HumanInputConfig,
    rng: StdMutex<SplitMix64>,
    cursor: StdMutex<Point>,
    session_id: AsyncMutex<Option<String>>,
    last_event_ts: StdMutex<f64>,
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
            last_event_ts: StdMutex::new(0.0),
        }
    }

    /// 同步外部光标位置（例如从窗口坐标换算得到的当前鼠标位置），避免跨窗口/重启后轨迹跳变。
    pub fn sync_cursor(&self, point: Point) {
        self.set_cursor_pos(point);
    }

    /// 生成严格单调递增的 Unix 秒时间戳（对齐输入计划时刻，避免同一毫秒内多事件时间戳相同）。
    fn next_timestamp(&self, planned_delay_ms: u64) -> f64 {
        let candidate = now_unix_seconds() - (planned_delay_ms as f64 / 1000.0);
        let mut guard = self
            .last_event_ts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let now = now_unix_seconds();
        let ts = if candidate > *guard && candidate <= now + 0.5 {
            candidate
        } else {
            let base = (*guard).max(now - 0.05);
            base + 0.002 + self.rng_guard().range_f64(0.0, 0.008)
        };
        *guard = ts;
        ts
    }

    fn rng_guard(&self) -> MutexGuard<'_, SplitMix64> {
        self.rng.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 显式绑定到指定的页面会话 `sessionId`（多标签页场景确保鼠标/键盘发往目标标签）。
    pub async fn bind_session(&self, session_id: &str) {
        *self.session_id.lock().await = Some(session_id.to_string());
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

    async fn send_shift(&self, down: bool) -> Result<(), CdpError> {
        let ty = if down { "rawKeyDown" } else { "keyUp" };
        let mods: u8 = if down { MODIFIER_SHIFT } else { 0 };
        self.dispatch_key(json!({
            "type": ty,
            "key": "Shift",
            "code": "ShiftLeft",
            "windowsVirtualKeyCode": 16,
            "nativeVirtualKeyCode": 16,
            "modifiers": mods,
            "location": 1,
            "isKeypad": false,
            "isAutoRepeat": false,
            "timestamp": self.next_timestamp(0),
        }))
        .await
    }

    async fn press_enter_with_dwell(&self, dwell_ms: u64) -> Result<(), CdpError> {
        self.dispatch_key(json!({
            "type": "rawKeyDown",
            "key": "Enter",
            "code": "Enter",
            "windowsVirtualKeyCode": 13,
            "nativeVirtualKeyCode": 13,
            "modifiers": 0,
            "location": 0,
            "isKeypad": false,
            "isAutoRepeat": false,
            "timestamp": self.next_timestamp(0),
        }))
        .await?;
        Self::sleep_ms(self.rand_scaled_ms(8, 24)).await;
        self.dispatch_key(json!({
            "type": "char",
            "key": "Enter",
            "code": "Enter",
            "windowsVirtualKeyCode": 13,
            "nativeVirtualKeyCode": 13,
            "modifiers": 0,
            "location": 0,
            "isKeypad": false,
            "isAutoRepeat": false,
            "text": "\r",
            "unmodifiedText": "\r",
            "timestamp": self.next_timestamp(0),
        }))
        .await?;
        Self::sleep_ms(dwell_ms.saturating_sub(16)).await;
        self.dispatch_key(json!({
            "type": "keyUp",
            "key": "Enter",
            "code": "Enter",
            "windowsVirtualKeyCode": 13,
            "nativeVirtualKeyCode": 13,
            "modifiers": 0,
            "location": 0,
            "isKeypad": false,
            "isAutoRepeat": false,
            "timestamp": self.next_timestamp(0),
        }))
        .await
    }

    async fn send_mouse_move_raw(&self, p: Point) -> Result<(), CdpError> {
        self.dispatch_mouse(json!({
            "type": "mouseMoved",
            "x": p.x,
            "y": p.y,
            "button": "none",
            "buttons": 0,
            "pointerType": "mouse",
            "timestamp": self.next_timestamp(0),
        }))
        .await?;
        self.set_cursor_pos(p);
        Ok(())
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
            self.send_mouse_move_raw(p).await?;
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
            "pointerType": "mouse",
            "timestamp": self.next_timestamp(hover_ms),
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
            "pointerType": "mouse",
            "timestamp": self.next_timestamp(hold_ms),
        }))
        .await?;
        Ok(p)
    }

    /// 拟人逐字符输入：ASCII 可打印字符走 Shift + `rawKeyDown` → `char` → `keyUp`（对齐 Windows `WM_KEYDOWN`/`WM_CHAR`/`WM_KEYUP`），`\n` 发 Enter，非 ASCII 走 `Input.insertText`。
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
                let mods: u8 = if spec.shift { MODIFIER_SHIFT } else { 0 };
                if spec.shift {
                    self.send_shift(true).await?;
                    Self::sleep_ms(self.rand_scaled_ms(15, 40)).await;
                }
                self.dispatch_key(json!({
                    "type": "rawKeyDown",
                    "key": ch_s,
                    "code": spec.code,
                    "windowsVirtualKeyCode": spec.vk,
                    "nativeVirtualKeyCode": spec.vk,
                    "modifiers": mods,
                    "location": 0,
                    "isKeypad": false,
                    "isAutoRepeat": false,
                    "timestamp": self.next_timestamp(0),
                }))
                .await?;
                Self::sleep_ms(self.rand_scaled_ms(8, 26)).await;
                self.dispatch_key(json!({
                    "type": "char",
                    "key": ch_s,
                    "code": spec.code,
                    "windowsVirtualKeyCode": spec.vk,
                    "nativeVirtualKeyCode": spec.vk,
                    "modifiers": mods,
                    "location": 0,
                    "isKeypad": false,
                    "isAutoRepeat": false,
                    "text": ch_s,
                    "unmodifiedText": spec.unmodified_text.to_string(),
                    "timestamp": self.next_timestamp(0),
                }))
                .await?;
                Self::sleep_ms(dwell_ms.saturating_sub(18)).await;
                self.dispatch_key(json!({
                    "type": "keyUp",
                    "key": ch_s,
                    "code": spec.code,
                    "windowsVirtualKeyCode": spec.vk,
                    "nativeVirtualKeyCode": spec.vk,
                    "modifiers": mods,
                    "location": 0,
                    "isKeypad": false,
                    "isAutoRepeat": false,
                    "timestamp": self.next_timestamp(0),
                }))
                .await?;
                if spec.shift {
                    Self::sleep_ms(self.rand_scaled_ms(10, 25)).await;
                    self.send_shift(false).await?;
                }
            } else {
                let ch_s = ch.to_string();
                self.send_page("Input.insertText", json!({ "text": ch_s }))
                    .await?;
                Self::sleep_ms(dwell_ms).await;
            }
        }
        Ok(())
    }

    /// 模拟功能键或单字符按键：可打印字符发 `rawKeyDown` → `char` → `keyUp`，功能键发 `rawKeyDown` → `keyUp`。
    pub async fn press_key(&self, key: &str) -> Result<(), CdpError> {
        if matches!(key, "Shift" | "ShiftLeft" | "ShiftRight") {
            self.send_shift(true).await?;
            Self::sleep_ms(self.rand_scaled_ms(30, 75)).await;
            return self.send_shift(false).await;
        }
        let spec = named_key_spec(key).or_else(|| {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c != '\n' && c != '\r' => Some(ascii_key_spec(c)),
                _ => None,
            }
        });
        let dwell_ms = self.rand_scaled_ms(30, 75);
        if let Some(spec) = spec {
            let char_key = key.chars().count() == 1;
            let mods: u8 = if spec.shift { MODIFIER_SHIFT } else { 0 };
            if spec.shift {
                self.send_shift(true).await?;
            }
            let key_name = if char_key {
                key.chars()
                    .next()
                    .map(|c| c.to_string())
                    .unwrap_or_default()
            } else {
                key.to_string()
            };
            self.dispatch_key(json!({
                "type": "rawKeyDown",
                "key": key_name,
                "code": spec.code,
                "windowsVirtualKeyCode": spec.vk,
                "nativeVirtualKeyCode": spec.vk,
                "modifiers": mods,
                "location": spec.location,
                "isKeypad": false,
                "isAutoRepeat": false,
                "timestamp": self.next_timestamp(0),
            }))
            .await?;

            let ascii_char_text = key
                .chars()
                .next()
                .filter(|ch| char_key && ch.is_ascii() && (*ch == ' ' || ch.is_ascii_graphic()))
                .map(|ch| ch.to_string());
            let char_pair = if let Some(t) = &ascii_char_text {
                Some((t.as_str(), spec.unmodified_text))
            } else if key == "Enter" || key == "\n" || key == "\r" {
                Some(("\r", '\r'))
            } else if key == "Space" || spec.vk == 32 {
                Some((" ", ' '))
            } else {
                None
            };

            if let Some((text_val, unmod)) = char_pair {
                Self::sleep_ms(self.rand_scaled_ms(8, 22)).await;
                self.dispatch_key(json!({
                    "type": "char",
                    "key": key_name,
                    "code": spec.code,
                    "windowsVirtualKeyCode": spec.vk,
                    "nativeVirtualKeyCode": spec.vk,
                    "modifiers": mods,
                    "location": spec.location,
                    "isKeypad": false,
                    "isAutoRepeat": false,
                    "text": text_val,
                    "unmodifiedText": unmod.to_string(),
                    "timestamp": self.next_timestamp(0),
                }))
                .await?;
                Self::sleep_ms(dwell_ms.saturating_sub(18)).await;
            } else {
                Self::sleep_ms(dwell_ms).await;
            }

            self.dispatch_key(json!({
                "type": "keyUp",
                "key": key_name,
                "code": spec.code,
                "windowsVirtualKeyCode": spec.vk,
                "nativeVirtualKeyCode": spec.vk,
                "modifiers": mods,
                "location": spec.location,
                "isKeypad": false,
                "isAutoRepeat": false,
                "timestamp": self.next_timestamp(0),
            }))
            .await?;
            if spec.shift {
                self.send_shift(false).await?;
            }
            Ok(())
        } else {
            self.dispatch_key(json!({
                "type": "rawKeyDown",
                "key": key,
                "isAutoRepeat": false,
                "timestamp": self.next_timestamp(0),
            }))
            .await?;
            Self::sleep_ms(dwell_ms).await;
            self.dispatch_key(json!({
                "type": "keyUp",
                "key": key,
                "timestamp": self.next_timestamp(0),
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
                "pointerType": "mouse",
                "timestamp": self.next_timestamp(delay_ms),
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

    #[tokio::test]
    async fn human_input_emits_hardware_like_raw_char_keyup_sequence() {
        let (pipe, mut mock) = spawn_mock_human_input(false).await;
        let hi = HumanInput::new(
            pipe.clone(),
            HumanInputConfig::instant_for_test().with_seed(99),
        );
        hi.type_text("@a").await.unwrap();
        hi.press_key("Enter").await.unwrap();
        hi.press_key("Tab").await.unwrap();
        pipe.close();
        mock.stop().await;

        let frames = mock.snapshot();
        let keys: Vec<&Value> = frames
            .iter()
            .filter(|f| f["method"] == "Input.dispatchKeyEvent")
            .map(|f| &f["params"])
            .collect();
        for k in &keys {
            assert_ne!(
                k["type"], "keyDown",
                "所有非 char 键盘事件应走 rawKeyDown，禁止带 text 的 keyDown"
            );
            assert!(k.get("timestamp").and_then(Value::as_f64).is_some());
        }
        let types: Vec<&str> = keys.iter().filter_map(|k| k["type"].as_str()).collect();
        assert_eq!(
            &types[0..3],
            &["rawKeyDown", "rawKeyDown", "char"],
            "Shift(@) 应先 rawKeyDown Shift 再 rawKeyDown key + char"
        );
        assert_eq!(
            &types[3..6],
            &["keyUp", "keyUp", "rawKeyDown"],
            "shift keyUp 后跟普通字符序列"
        );

        let timestamps: Vec<f64> = keys
            .iter()
            .filter_map(|k| k["timestamp"].as_f64())
            .collect();
        for pair in timestamps.windows(2) {
            assert!(pair[1] > pair[0], "时间戳必须严格递增: {pair:?}");
        }
    }

    #[test]
    fn ascii_key_spec_covers_all_printable_ascii_with_shift() {
        for ch in ' '..='~' {
            let spec = ascii_key_spec(ch);
            assert!(!spec.code.is_empty(), "ch {ch} missing code");
            assert!(spec.vk > 0, "ch {ch} missing vk");
            if ch.is_uppercase() || ch == '@' || ch == '#' || ch == '!' {
                assert!(spec.shift, "ch {ch} should require shift");
            }
            if ch.is_lowercase() || ch.is_ascii_digit() {
                assert!(!spec.shift, "ch {ch} should not require shift");
            }
        }
        let at = ascii_key_spec('@');
        assert_eq!((at.code, at.vk, at.shift), ("Digit2", 50, true));
        assert_eq!(at.unmodified_text, '2');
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
    async fn bind_session_routes_input_to_explicit_tab_session() {
        let (pipe, mut mock) = spawn_mock_human_input(false).await;
        let hi = HumanInput::new(
            pipe.clone(),
            HumanInputConfig::instant_for_test().with_seed(7),
        );
        hi.bind_session("S-EXPLICIT").await;
        hi.press_key("Enter").await.unwrap();
        pipe.close();
        mock.stop().await;

        let frames = mock.snapshot();
        assert!(
            frames.iter().all(|f| {
                if f["method"] == "Input.dispatchKeyEvent" {
                    f.get("sessionId").and_then(Value::as_str) == Some("S-EXPLICIT")
                } else {
                    true
                }
            }),
            "bind_session 后按键必须发往绑定的 sessionId"
        );
        assert!(
            !frames
                .iter()
                .any(|f| f["method"] == "Target.attachToTarget"),
            "已显式绑定 session 时无需再自动选第一个标签 attach"
        );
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
