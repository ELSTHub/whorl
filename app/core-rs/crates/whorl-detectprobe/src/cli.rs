//! 命令行壳（Go `cmd/detectprobe/main.go` 的翻译）。
//!
//! 用法:
//! ```text
//! detectprobe --port <cdp端口>
//! detectprobe --home <数据目录> --window <窗口id>
//! ```
//! 退出码: 0 = 全绿（或 `--exit-zero`）；1 = 有红项或运行失败；2 = 用法错误。

use std::fmt::Write as _;
use std::io::Write;
use std::time::Duration;

use crate::report::Report;
use crate::run::{RunError, run_with_timeout};
use crate::runtime::resolve_port;

/// Go `const version = "0.1.0"`。
pub const VERSION: &str = "0.1.0";
/// `--timeout` 默认值（秒）。
pub const DEFAULT_TIMEOUT_SECS: i64 = 30;

/// 帮助文本（与 Go `fs.Usage` 逐字一致，写到 stderr）。
#[must_use]
pub fn usage_text() -> String {
    format!(
        r#"detectprobe {VERSION} —— 独立检测自评探针（不共享注入层代码）

用法:
  detectprobe --port <cdp端口>
  detectprobe --home <数据目录> --window <窗口id>
  detectprobe --home <数据目录>                （runtime.json 只有一个会话时自动取）

选项:
  --port int        运行中窗口的 CDP 端口
  --home string     whorl 数据目录（读 <home>/runtime.json）
  --window string   runtime.json 里的窗口 id（配合 --home）
  --json            输出纯 JSON 报告到 stdout
  --timeout int     整次检测超时秒数（默认 30）
  --exit-zero       有红项也返回 0
  --help            显示帮助

退出码:
  0  全绿（或 --exit-zero）
  1  有红项 / 运行失败
"#
    )
}

/// 解析后的选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub port: i32,
    pub home: String,
    pub window: String,
    pub json: bool,
    pub timeout: i64,
    pub exit_zero: bool,
}

/// 参数解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseOutcome {
    Parsed(Options),
    /// `-h` / `-help` / `--help`：打印用法，退出码 0。
    Help,
    /// 用法错误：先打印消息再打印用法，退出码 2。
    Error(String),
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw {
        "1" | "t" | "T" | "true" | "TRUE" | "True" => Some(true),
        "0" | "f" | "F" | "false" | "FALSE" | "False" => Some(false),
        _ => None,
    }
}

/// 近似 Go `flag.FlagSet`（ContinueOnError）的解析：`-flag` / `--flag`、`-flag=value`；
/// 非布尔开关也可以 `-flag value`。遇到首个非选项参数或 `--` 即停止。
pub fn parse_args(args: &[String]) -> ParseOutcome {
    let mut o = Options {
        port: 0,
        home: String::new(),
        window: String::new(),
        json: false,
        timeout: DEFAULT_TIMEOUT_SECS,
        exit_zero: false,
    };
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            break;
        }
        if a.len() < 2 || !a.starts_with('-') {
            break;
        }
        let body = a.trim_start_matches('-');
        // 去掉开头的所有 '-' 是 Go flag 的行为（`--port` 与 `-port` 等价）。
        if body.is_empty() || body.starts_with('-') || body.starts_with('=') {
            return ParseOutcome::Error(format!("bad flag syntax: {a}"));
        }
        let (name, inline) = match body.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (body, None),
        };
        let take_value = |i: &mut usize| -> Result<String, String> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("flag needs an argument: -{name}"))
        };
        match name {
            "help" | "h" => return ParseOutcome::Help,
            "json" | "exit-zero" => {
                let v = match inline.clone() {
                    Some(v) => match parse_bool(&v) {
                        Some(b) => b,
                        None => {
                            return ParseOutcome::Error(format!(
                                "invalid boolean value {v:?} for -{name}: parse error"
                            ));
                        }
                    },
                    None => true,
                };
                if name == "json" {
                    o.json = v;
                } else {
                    o.exit_zero = v;
                }
            }
            "port" | "timeout" => {
                let v = match take_value(&mut i) {
                    Ok(v) => v,
                    Err(e) => return ParseOutcome::Error(e),
                };
                let n: i64 = match v.parse::<i64>() {
                    Ok(n) => n,
                    Err(_) => {
                        return ParseOutcome::Error(format!(
                            "invalid value {v:?} for flag -{name}: parse error"
                        ));
                    }
                };
                if name == "port" {
                    if i64::from(i32::MIN) > n || n > i64::from(i32::MAX) {
                        return ParseOutcome::Error(format!(
                            "invalid value {v:?} for flag -{name}: value out of range"
                        ));
                    }
                    o.port = n as i32;
                } else {
                    o.timeout = n;
                }
            }
            "home" | "window" => {
                let v = match take_value(&mut i) {
                    Ok(v) => v,
                    Err(e) => return ParseOutcome::Error(e),
                };
                if name == "home" {
                    o.home = v;
                } else {
                    o.window = v;
                }
            }
            _ => return ParseOutcome::Error(format!("flag provided but not defined: -{name}")),
        }
        i += 1;
    }
    ParseOutcome::Parsed(o)
}

/// 真实执行器：在独立线程上新建 tokio 运行时跑一次 [`run_with_timeout`]，
/// 这样无论调用方是否已身处异步上下文都不会嵌套运行时 panic。
pub fn exec_real(port: i32, timeout: Duration) -> Result<Report, RunError> {
    let handle = std::thread::Builder::new()
        .name("detectprobe".to_string())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| RunError::Listen(std::io::Error::other(e.to_string())))?;
            rt.block_on(run_with_timeout(port, timeout))
        })
        .map_err(|e| RunError::Listen(std::io::Error::other(e.to_string())))?;
    match handle.join() {
        Ok(r) => r,
        Err(_) => Err(RunError::Listen(std::io::Error::other(
            "detectprobe: runner thread panicked",
        ))),
    }
}

/// Go 的 `json.Encoder`（SetIndent("", "  ")）默认转义 `<` `>` `&`，并在末尾加换行。
fn encode_report_json(rep: &Report) -> Result<String, String> {
    let pretty = serde_json::to_string_pretty(rep).map_err(|e| e.to_string())?;
    let escaped = pretty
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    Ok(escaped)
}

/// 纯文本报告的渲染（stdout 的人类可读形态）。
fn render_text(rep: &Report) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "detectprobe {VERSION}  port={} target={} url={}",
        rep.port, rep.target_id, rep.url
    );
    for it in &rep.items {
        let mark = if it.ok { "OK " } else { "RED" };
        let _ = writeln!(s, "  [{mark}] {:<26} {}", it.id, it.detail);
    }
    let _ = writeln!(
        s,
        "\nsummary: total={} green={} red={} ({}ms)",
        rep.summary.total, rep.summary.green, rep.summary.red, rep.duration_ms
    );
    if !rep.limits.is_empty() {
        let _ = writeln!(s, "\nlimits:");
        for l in &rep.limits {
            let _ = writeln!(s, "  - {l}");
        }
    }
    s
}

/// Go `run(args, stdout, stderr) int`：测试可注入假执行器。
pub fn run_with<F>(args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write, exec: F) -> i32
where
    F: FnOnce(i32, Duration) -> Result<Report, RunError>,
{
    let o = match parse_args(args) {
        ParseOutcome::Help => {
            let _ = stderr.write_all(usage_text().as_bytes());
            return 0;
        }
        ParseOutcome::Error(msg) => {
            let _ = writeln!(stderr, "{msg}");
            let _ = stderr.write_all(usage_text().as_bytes());
            return 2;
        }
        ParseOutcome::Parsed(o) => o,
    };

    let mut p = o.port;
    if p == 0 {
        if o.home.is_empty() {
            let _ = writeln!(stderr, "错误: 需要 --port 或 --home");
            let _ = stderr.write_all(usage_text().as_bytes());
            return 2;
        }
        match resolve_port(&o.home, &o.window) {
            Ok(resolved) => p = resolved,
            Err(e) => {
                let _ = writeln!(stderr, "错误: {e}");
                return 1;
            }
        }
    }

    let timeout = if o.timeout <= 0 {
        Duration::ZERO
    } else {
        Duration::from_secs(o.timeout.unsigned_abs())
    };
    let rep = match exec(p, timeout) {
        Ok(r) => r,
        Err(e) => {
            let _ = writeln!(stderr, "错误: {e}");
            return 1;
        }
    };

    if o.json {
        match encode_report_json(&rep) {
            Ok(js) => {
                let res = writeln!(stdout, "{js}").and_then(|()| stdout.flush());
                if let Err(e) = res {
                    let _ = writeln!(stderr, "错误: 输出 JSON 失败: {e}");
                    return 1;
                }
            }
            Err(e) => {
                let _ = writeln!(stderr, "错误: 输出 JSON 失败: {e}");
                return 1;
            }
        }
    } else {
        let _ = stdout.write_all(render_text(&rep).as_bytes());
        let _ = stdout.flush();
    }
    if rep.summary.red > 0 && !o.exit_zero {
        return 1;
    }
    0
}

/// 供 `whorl-cli` 调用：解析 `args`（不含 argv[0]），跑真实检测，返回进程退出码。
pub fn main_with_args(args: &[String]) -> i32 {
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let mut out = stdout.lock();
    let mut err = stderr.lock();
    run_with(args, &mut out, &mut err, exec_real)
}
