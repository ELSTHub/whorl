//! `detectprobe sites` 命令行壳：参数解析、执行器注入、文本/JSON 输出与退出码。
//!
//! 用法:
//! ```text
//! detectprobe sites [--port N | --home DIR [--window ID]] [--sites a,b] [--timeout SEC] [--json] [--exit-zero]
//! ```
//! 退出码: 0 = 全绿（或 `--exit-zero`）；1 = 有红项 / 站点失败 / 运行失败；2 = 用法错误。

use std::fmt::Write as _;
use std::io::Write;
use std::time::Duration;

use crate::runtime::resolve_port;
use crate::sites::SitesReport;

/// 默认超时秒数。
pub const DEFAULT_TIMEOUT_SECS: i64 = 120;

/// 帮助文本（写到 stderr）。
#[must_use]
pub fn usage_text() -> String {
    let mut list = String::new();
    for d in crate::sites::all_site_defs() {
        let tag = if crate::sites::site_ids().contains(&d.id) {
            ""
        } else {
            "（可选扩展站，需显式 --sites 指定）"
        };
        let _ = writeln!(list, "  {:<22} {}{}", d.id, d.url, tag);
    }
    format!(
        r#"detectprobe sites —— 第三方检测站实跑套件（对运行中的 whorl 窗口）

用法:
  detectprobe sites --port <cdp端口> [选项]
  detectprobe sites --home <数据目录> [--window <窗口id>] [选项]

站点（可用 --sites id,id 或默认站下标 1..{} 选择；省略=默认 {} 站）:
{list}选项:
  --port int        运行中窗口的 CDP 端口
  --home string     whorl 数据目录（读 <home>/runtime.json）
  --window string   runtime.json 里的窗口 id（配合 --home）
  --sites string    逗号分隔的站点 id 或下标，如 creepjs,pixelscan 或 1,2
  --timeout int     单站总秒数，含一次超时重试和关页（默认 {DEFAULT_TIMEOUT_SECS}）
  --json            输出纯 JSON 报告到 stdout
  --exit-zero       有红项也返回 0
  --help            显示帮助

退出码:
  0  全绿（或 --exit-zero）
  1  有红项 / 站点读取失败 / 运行失败
  2  用法错误
"#,
        crate::sites::DEFAULT_SITES.len(),
        crate::sites::DEFAULT_SITES.len()
    )
}

/// 解析后的选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub port: i32,
    pub home: String,
    pub window: String,
    pub sites: Vec<String>,
    pub timeout: i64,
    pub json: bool,
    pub exit_zero: bool,
}

/// 参数解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseOutcome {
    Parsed(Options),
    Help,
    Error(String),
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw {
        "1" | "t" | "T" | "true" | "TRUE" | "True" => Some(true),
        "0" | "f" | "F" | "false" | "FALSE" | "False" => Some(false),
        _ => None,
    }
}

/// 解析 `sites` 子命令参数（不含 `sites` 本身）。`-flag` / `--flag` / `--flag=value` 均可。
pub fn parse_args(args: &[String]) -> ParseOutcome {
    let mut o = Options {
        port: 0,
        home: String::new(),
        window: String::new(),
        sites: Vec::new(),
        timeout: DEFAULT_TIMEOUT_SECS,
        json: false,
        exit_zero: false,
    };
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            break;
        }
        if a.len() < 2 || !a.starts_with('-') {
            return ParseOutcome::Error(format!("unexpected argument: {a}"));
        }
        let body = a.trim_start_matches('-');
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
            "home" | "window" | "sites" => {
                let v = match take_value(&mut i) {
                    Ok(v) => v,
                    Err(e) => return ParseOutcome::Error(e),
                };
                match name {
                    "home" => o.home = v,
                    "window" => o.window = v,
                    _ => o.sites.extend(
                        v.split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty()),
                    ),
                }
            }
            _ => return ParseOutcome::Error(format!("flag provided but not defined: -{name}")),
        }
        i += 1;
    }
    ParseOutcome::Parsed(o)
}

/// 在独立线程上起 tokio 运行时跑真实检测（调用方可能已身处异步上下文）。
pub fn exec_real(port: i32, sites: &[String], timeout: Duration) -> Result<SitesReport, String> {
    let sites: Vec<String> = sites.to_vec();
    let handle = std::thread::Builder::new()
        .name("detectprobe-sites".to_string())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            rt.block_on(crate::sites::run_sites(port, &sites, timeout))
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())?;
    match handle.join() {
        Ok(r) => r,
        Err(_) => Err("detectprobe sites: runner thread panicked".to_string()),
    }
}

/// `sites` 的退出裁决：有红项或站点级 errors 时返回 1，全绿返回 0；
/// `exit_zero` 为真时一律返回 0。只读报告，不做任何网络/IO。
#[must_use]
pub fn exit_code_for(report: &SitesReport, exit_zero: bool) -> i32 {
    if (report.summary.red > 0 || !report.errors.is_empty()) && !exit_zero {
        1
    } else {
        0
    }
}

fn encode_json(rep: &SitesReport) -> Result<String, String> {
    let pretty = serde_json::to_string_pretty(rep).map_err(|e| e.to_string())?;
    Ok(pretty
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e"))
}

/// 纯文本报告渲染。
fn render_text(rep: &SitesReport) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "detectprobe sites  port={} duration={}ms",
        rep.port, rep.duration_ms
    );
    for site in &rep.sites {
        let _ = writeln!(
            s,
            "\n[{}] {}  ({}/{} green, {}ms)",
            site.site, site.url, site.summary.green, site.summary.total, site.duration_ms
        );
        for it in &site.items {
            let mark = if it.ok { "OK " } else { "RED" };
            let _ = writeln!(s, "  [{mark}] {:<32} {}", it.id, it.detail);
        }
    }
    if !rep.errors.is_empty() {
        let _ = writeln!(s, "\nerrors:");
        for e in &rep.errors {
            let _ = writeln!(s, "  - {e}");
        }
    }
    let _ = writeln!(
        s,
        "\nsummary: total={} green={} red={} sites={} errors={}",
        rep.summary.total,
        rep.summary.green,
        rep.summary.red,
        rep.sites.len(),
        rep.errors.len()
    );
    s
}

/// `run(args, stdout, stderr, exec) -> exit code`；exec 可注入假实现。
pub fn run_with<F>(args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write, exec: F) -> i32
where
    F: FnOnce(i32, &[String], Duration) -> Result<SitesReport, String>,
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
    let rep = match exec(p, &o.sites, timeout) {
        Ok(r) => r,
        Err(e) => {
            let _ = writeln!(stderr, "错误: {e}");
            return 1;
        }
    };
    if o.json {
        match encode_json(&rep) {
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
    exit_code_for(&rep, o.exit_zero)
}

/// 供 `whorl-cli` 调用：`args` 为 `sites` 之后的参数。
pub fn main_with_args(args: &[String]) -> i32 {
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let mut out = stdout.lock();
    let mut err = stderr.lock();
    run_with(args, &mut out, &mut err, |port, sites, timeout| {
        exec_real(port, sites, timeout)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Item, Summary};
    use crate::sites::SiteResult;

    fn report(ok: bool, errors: Vec<String>) -> SitesReport {
        let items = vec![Item {
            id: "creepjs.lies".into(),
            ok,
            detail: "totalLies=0".into(),
        }];
        let summary = crate::report::summarize(&items);
        SitesReport {
            tool: "detectprobe-sites".into(),
            port: 9300,
            started_at: "2026-01-01T00:00:00Z".into(),
            duration_ms: 1,
            errors,
            sites: vec![SiteResult {
                site: "creepjs".into(),
                url: "https://abrahamjuliot.github.io/creepjs/".into(),
                duration_ms: 1,
                limits: Vec::new(),
                items,
                summary,
            }],
            summary,
        }
    }

    #[test]
    fn exit_code_green_is_zero() {
        assert_eq!(exit_code_for(&report(true, vec![]), false), 0);
    }

    #[test]
    fn exit_code_red_or_site_error_is_one() {
        assert_eq!(exit_code_for(&report(false, vec![]), false), 1);
        let mut green_with_error = report(true, vec!["pixelscan: 超时".into()]);
        green_with_error.summary = Summary {
            total: 1,
            green: 1,
            red: 0,
        };
        assert_eq!(exit_code_for(&green_with_error, false), 1);
    }

    #[test]
    fn exit_zero_overrides_red_and_errors() {
        assert_eq!(exit_code_for(&report(false, vec!["x: y".into()]), true), 0);
    }
}
