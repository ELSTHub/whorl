//! RPA 脚本执行器：逐步执行、日志回调、stop/continue 失败策略与 watch 取消。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::Instant;
use whorl_model::{LogEntry, Script, Step};

use crate::cdp::{Target, dial_window, go_duration};
use crate::fillform::{FILL_JS, js_str};
use crate::{
    ACTION_ASSERT, ACTION_CLICK, ACTION_EVAL, ACTION_NAVIGATE, ACTION_SCREENSHOT, ACTION_TYPE,
    ACTION_WAIT, ON_ERROR_CONTINUE, RUN_CANCELLED, RUN_FAILED, RUN_PARTIAL, RUN_SUCCESS,
};

/// 日志回调（由 server 负责落 store + SSE）。调用发生在 tokio worker 上，回调不应阻塞。
pub type LogCallback = Arc<dyn Fn(LogEntry) + Send + Sync>;

/// 执行一个脚本；`log` 的 seq 由引擎从 1 开始维护。
#[derive(Clone, Default)]
pub struct Runner {
    pub log: Option<LogCallback>,
    /// 截图落盘目录（空则不存）。
    pub screenshot_dir: String,
    /// 目标环境的 CDP 端口。
    pub port: i32,
}

#[derive(Debug, thiserror::Error)]
struct StepError {
    message: String,
    value: String,
}

impl StepError {
    fn msg(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            value: String::new(),
        }
    }

    fn valued(value: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            value: value.into(),
        }
    }
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Go `time.Since(start).Round(time.Millisecond).String()`。
fn elapsed_rounded(start: Instant) -> String {
    let nanos = start.elapsed().as_nanos();
    let millis = nanos.saturating_add(500_000) / 1_000_000;
    let ms = u64::try_from(millis).unwrap_or(u64::MAX);
    go_duration(Duration::from_millis(ms))
}

/// 等待取消信号为 true；发送端被丢弃且未取消时保持等待。
pub(crate) async fn wait_cancelled(cancel: &mut watch::Receiver<bool>) {
    loop {
        if *cancel.borrow_and_update() {
            return;
        }
        if cancel.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl Runner {
    pub fn new(port: i32) -> Self {
        Self {
            port,
            ..Self::default()
        }
    }

    fn emit(&self, logs: &mut Vec<LogEntry>, entry: LogEntry) {
        logs.push(entry.clone());
        if let Some(callback) = &self.log {
            callback(entry);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn log_line(
        &self,
        logs: &mut Vec<LogEntry>,
        seq: &mut i64,
        idx: i64,
        action: &str,
        ok: bool,
        message: String,
        value: String,
    ) {
        *seq += 1;
        let entry = LogEntry {
            seq: *seq,
            at: now_ms(),
            step_index: idx,
            action: action.to_string(),
            ok,
            message,
            value,
        };
        self.emit(logs, entry);
    }

    /// 执行脚本，返回 `(status, error_summary)`。
    ///
    /// `on_error=stop` 某步失败立即结束；`continue` 记日志继续，若有失败终态为 `partial`。
    /// `cancel` 置 true（或发送端被 drop 前置 true）→ `cancelled` / `"用户取消"`。
    pub async fn run(
        &self,
        mut cancel: watch::Receiver<bool>,
        script: &Script,
        window_id: &str,
    ) -> (String, String) {
        let start = Instant::now();
        let seq = &mut 0_i64;
        let logs = &mut Vec::new();
        let total = script.steps.len();

        self.log_line(
            logs,
            seq,
            -1,
            "run",
            true,
            format!(
                "开始执行「{}」于环境 {}（{} 步，失败策略 {}）",
                script.name, window_id, total, script.on_error
            ),
            String::new(),
        );

        if *cancel.borrow() {
            self.log_line(
                logs,
                seq,
                -1,
                "run",
                false,
                "已取消".to_string(),
                String::new(),
            );
            return (RUN_CANCELLED.to_string(), "用户取消".to_string());
        }

        let dialled = tokio::select! {
            biased;
            () = wait_cancelled(&mut cancel) => None,
            result = dial_window(self.port) => Some(result),
        };
        let (target, cleanup) = match dialled {
            None => {
                self.log_line(
                    logs,
                    seq,
                    -1,
                    "run",
                    false,
                    "已取消".to_string(),
                    String::new(),
                );
                return (RUN_CANCELLED.to_string(), "用户取消".to_string());
            }
            Some(Ok(pair)) => pair,
            Some(Err(err)) => {
                let message = err.to_string();
                self.log_line(
                    logs,
                    seq,
                    -1,
                    "run",
                    false,
                    "连接环境失败: ".to_string() + &message,
                    String::new(),
                );
                return (RUN_FAILED.to_string(), message);
            }
        };

        let mut failed_steps: Vec<i64> = Vec::new();
        let mut first_err = String::new();

        for (index, st) in script.steps.iter().enumerate() {
            let i = i64::try_from(index).unwrap_or(i64::MAX);
            if *cancel.borrow() {
                self.log_line(
                    logs,
                    seq,
                    i,
                    &st.action,
                    false,
                    "已取消".to_string(),
                    String::new(),
                );
                cleanup.close();
                return (RUN_CANCELLED.to_string(), "用户取消".to_string());
            }
            let timeout = if st.timeout > 0 {
                Duration::from_millis(u64::try_from(st.timeout).unwrap_or(u64::MAX))
            } else {
                Duration::from_secs(10)
            };
            let outcome = {
                let step_fut = self.step(&target, st, timeout);
                tokio::pin!(step_fut);
                tokio::select! {
                    biased;
                    () = wait_cancelled(&mut cancel) => None,
                    result = tokio::time::timeout(timeout, &mut step_fut) => Some(match result {
                        Ok(inner) => inner,
                        Err(_) => Err(StepError::msg(format!("步骤超时（{}）", go_duration(timeout)))),
                    }),
                }
            };
            let Some(outcome) = outcome else {
                self.log_line(
                    logs,
                    seq,
                    i,
                    &st.action,
                    false,
                    "已取消".to_string(),
                    String::new(),
                );
                cleanup.close();
                return (RUN_CANCELLED.to_string(), "用户取消".to_string());
            };
            match outcome {
                Ok(val) => {
                    self.log_line(logs, seq, i, &st.action, true, "ok".to_string(), val);
                }
                Err(err) => {
                    if *cancel.borrow() {
                        self.log_line(
                            logs,
                            seq,
                            i,
                            &st.action,
                            false,
                            "已取消".to_string(),
                            String::new(),
                        );
                        cleanup.close();
                        return (RUN_CANCELLED.to_string(), "用户取消".to_string());
                    }
                    let message = err.message;
                    let value = err.value;
                    self.log_line(logs, seq, i, &st.action, false, message.clone(), value);
                    if script.on_error != ON_ERROR_CONTINUE {
                        let elapsed = elapsed_rounded(start);
                        self.log_line(
                            logs,
                            seq,
                            -1,
                            "run",
                            false,
                            format!(
                                "第 {} 步失败，按 stop 策略中止（耗时 {}）",
                                index + 1,
                                elapsed
                            ),
                            String::new(),
                        );
                        cleanup.close();
                        return (RUN_FAILED.to_string(), message);
                    }
                    failed_steps.push(i + 1);
                    if first_err.is_empty() {
                        first_err = message;
                    }
                }
            }
        }

        cleanup.close();
        if !failed_steps.is_empty() {
            let joined = join_ints(&failed_steps);
            let summary = format!(
                "执行完成，共 {} 步，其中 {} 步失败（策略 continue）：第 {} 步",
                total,
                failed_steps.len(),
                joined
            );
            let elapsed = elapsed_rounded(start);
            self.log_line(
                logs,
                seq,
                -1,
                "run",
                false,
                format!("{summary}；耗时 {elapsed}"),
                String::new(),
            );
            return (
                RUN_PARTIAL.to_string(),
                format!(
                    "{}/{} 步失败（策略 continue）：第 {} 步：{}",
                    failed_steps.len(),
                    total,
                    joined,
                    first_err
                ),
            );
        }

        let elapsed = elapsed_rounded(start);
        self.log_line(
            logs,
            seq,
            -1,
            "run",
            true,
            format!("执行完成，共 {total} 步，耗时 {elapsed}"),
            String::new(),
        );
        (RUN_SUCCESS.to_string(), String::new())
    }

    /// 执行单步，返回要写进日志的 value 与错误。
    async fn step(
        &self,
        target: &Target,
        st: &Step,
        timeout: Duration,
    ) -> Result<String, StepError> {
        match st.action.as_str() {
            ACTION_NAVIGATE => {
                let url = if st.url.is_empty() {
                    st.value.as_str()
                } else {
                    st.url.as_str()
                };
                if url.is_empty() {
                    return Err(StepError::msg("navigate 缺 URL"));
                }
                if let Err(err) = target.navigate(url, timeout).await {
                    return Err(StepError::valued(url, err.to_string()));
                }
                let cur = target.eval_str("location.href").await.unwrap_or_default();
                Ok(cur)
            }
            ACTION_CLICK => {
                if st.selector.is_empty() {
                    return Err(StepError::msg("click 缺 selector"));
                }
                let expr = format!(
                    r#"(function(sel){{try{{
  var el=document.querySelector(sel);
  if(!el) return {{ok:false,err:'not found'}};
  el.scrollIntoView({{block:'center'}});
  el.focus();
  el.click();
  return {{ok:true}};
}}catch(e){{return {{ok:false,err:String(e&&e.message||e)}}}}}})({})"#,
                    js_str(&st.selector)
                );
                let raw = target
                    .eval(&expr)
                    .await
                    .map_err(|e| StepError::msg(e.to_string()))?;
                let ok = raw.get("ok").and_then(Value::as_bool).unwrap_or(false);
                let err = raw.get("err").and_then(Value::as_str).unwrap_or("");
                if !ok {
                    return Err(StepError::valued(
                        st.selector.clone(),
                        format!(
                            "点击失败: {}（selector={}）",
                            or_default(err, "未知原因"),
                            st.selector
                        ),
                    ));
                }
                Ok(st.selector.clone())
            }
            ACTION_TYPE => {
                if st.selector.is_empty() {
                    return Err(StepError::msg("type 缺 selector"));
                }
                let expr = format!(
                    "{}({}, {}, 'type')",
                    FILL_JS.as_str(),
                    js_str(&st.selector),
                    js_str(&st.value)
                );
                let raw = target
                    .eval(&expr)
                    .await
                    .map_err(|e| StepError::msg(e.to_string()))?;
                let ok = raw.get("ok").and_then(Value::as_bool).unwrap_or(false);
                let err = raw.get("err").and_then(Value::as_str).unwrap_or("");
                if !ok {
                    return Err(StepError::msg(format!(
                        "输入失败: {}（selector={}）",
                        or_default(err, "未知原因"),
                        st.selector
                    )));
                }
                // 日志里不回显键入的内容（可能是密码）；只记长度（Go len 为字节数）。
                Ok(format!("{} 字符", st.value.len()))
            }
            ACTION_WAIT => {
                if !st.selector.is_empty() {
                    let deadline = Instant::now() + timeout;
                    loop {
                        let expr = format!("!!document.querySelector({})", js_str(&st.selector));
                        if let Ok((true, _)) = target.eval_bool(&expr).await {
                            return Ok(st.selector.clone());
                        }
                        if Instant::now() > deadline {
                            return Err(StepError::valued(
                                st.selector.clone(),
                                format!(
                                    "等待元素超时（{}，selector={}）",
                                    go_duration(timeout),
                                    st.selector
                                ),
                            ));
                        }
                        tokio::time::sleep(Duration::from_millis(150)).await;
                    }
                }
                let mut wait = timeout;
                if !st.value.is_empty()
                    && let Some(n) = parse_leading_int(st.value.trim())
                    && n > 0
                {
                    wait = Duration::from_millis(u64::try_from(n).unwrap_or(u64::MAX));
                }
                if wait > Duration::from_secs(60) {
                    wait = Duration::from_secs(60);
                }
                tokio::time::sleep(wait).await;
                Ok(go_duration(wait))
            }
            ACTION_EVAL => {
                let expr = if st.value.is_empty() {
                    st.selector.as_str()
                } else {
                    st.value.as_str()
                };
                if expr.is_empty() {
                    return Err(StepError::msg("eval 缺表达式"));
                }
                let s = target
                    .eval_str(expr)
                    .await
                    .map_err(|e| StepError::msg(e.to_string()))?;
                Ok(truncate(&s, 500))
            }
            ACTION_SCREENSHOT => {
                let reply = target
                    .client
                    .call(
                        "Page.captureScreenshot",
                        Some(serde_json::json!({"format": "png", "captureBeyondViewport": false})),
                        &target.sid,
                    )
                    .await
                    .map_err(|e| StepError::msg(format!("截图失败: {e}")))?;
                let data = reply.get("data").and_then(Value::as_str).unwrap_or("");
                let bytes = STANDARD
                    .decode(data)
                    .map_err(|e| StepError::msg(format!("截图解码失败: {e}")))?;
                if self.screenshot_dir.is_empty() {
                    return Ok(format!("{} 字节（未落盘，未配置目录）", bytes.len()));
                }
                tokio::fs::create_dir_all(&self.screenshot_dir)
                    .await
                    .map_err(|e| StepError::msg(format!("建截图目录失败: {e}")))?;
                let name = format!("shot-{}.png", now_ms());
                let path: PathBuf = PathBuf::from(&self.screenshot_dir).join(name);
                tokio::fs::write(&path, &bytes)
                    .await
                    .map_err(|e| StepError::msg(format!("写截图失败: {e}")))?;
                Ok(path.to_string_lossy().into_owned())
            }
            ACTION_ASSERT => {
                let expr = if st.value.is_empty() {
                    st.selector.as_str()
                } else {
                    st.value.as_str()
                };
                if expr.is_empty() {
                    return Err(StepError::msg("assert 缺表达式"));
                }
                let (ok, got) = target
                    .eval_bool(expr)
                    .await
                    .map_err(|e| StepError::msg(format!("断言求值失败: {e}")))?;
                if !ok {
                    let value = truncate(&got, 200);
                    return Err(StepError::valued(
                        value,
                        format!(
                            "断言不成立（{} 求值得到 {}）",
                            truncate(expr, 120),
                            truncate(&got, 120)
                        ),
                    ));
                }
                Ok(truncate(&got, 200))
            }
            other => Err(StepError::msg(format!(
                "未知动作: {other:?}（支持 navigate/click/type/wait/eval/screenshot/assert）"
            ))),
        }
    }
}

/// fmt.Sscanf("%d") 的近似：跳过前导空白，接受可选正负号与前缀数字。
fn parse_leading_int(s: &str) -> Option<i64> {
    let s = s.trim_start();
    let mut chars = s.chars().peekable();
    let mut digits = String::new();
    if let Some(&c) = chars.peek()
        && (c == '+' || c == '-')
    {
        digits.push(c);
        chars.next();
    }
    let mut any = false;
    while let Some(&c) = chars.peek() {
        if !c.is_ascii_digit() {
            break;
        }
        digits.push(c);
        chars.next();
        any = true;
    }
    if !any {
        return None;
    }
    digits.parse::<i64>().ok()
}

/// 把 1-based 步号拼成 `"1,3,5"`。
pub fn join_ints(list: &[i64]) -> String {
    list.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

pub fn or_default<'a>(s: &'a str, d: &'a str) -> &'a str {
    if s.is_empty() { d } else { s }
}

/// Go 的 `len(s) <= n` 按字节截断；Rust 字符串在 UTF-8 字符边界回退，避免撕裂码点。
pub fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut end = n.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

pub fn valid_action(action: &str) -> bool {
    matches!(
        action,
        ACTION_NAVIGATE
            | ACTION_CLICK
            | ACTION_TYPE
            | ACTION_WAIT
            | ACTION_EVAL
            | ACTION_SCREENSHOT
            | ACTION_ASSERT
    )
}
