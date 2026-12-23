//! CLI 公共上下文：boot / 窗口解析 / 文本格式化与 Go 兼容辅助。

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, anyhow};
use whorl_model::{Proxy, Window};
use whorl_store::Store;

/// Go `appCtx` 中 CLI 已可用的部分。Manager 待 launcher 主流程交付后补入。
pub struct AppCtx {
    pub home: String,
    pub kernel: String,
    pub st: Store,
}

/// Go `boot()`。`home_override` 对应 `apikey --home` / `serve --home` 对 WHORL_HOME 的等价覆盖，
/// 不改宿主进程环境变量（Rust 2024 的 set_var 是 unsafe）；内核定位按覆盖后的 home 重新计算。
pub fn boot_with_home(home_override: Option<&str>) -> Result<AppCtx> {
    let explicit = home_override.filter(|h| !h.is_empty());
    let input = whorl_store::paths::current_resolve_input(explicit.map(std::path::Path::new));
    let resolved = whorl_store::paths::resolve_data_dir(&input);
    let home = resolved.path.to_string_lossy().into_owned();
    if explicit.is_none() && resolved.source == whorl_store::paths::DataDirSource::Standard {
        let outcome = whorl_store::paths::migrate_legacy_for_data_dir(
            &resolved.path,
            input.app_data.as_deref(),
        );
        if outcome.migrated {
            eprintln!(
                "数据目录迁移: {} -> {}",
                outcome
                    .from
                    .as_deref()
                    .map_or_else(String::new, |p| p.to_string_lossy().into_owned()),
                outcome.to.to_string_lossy()
            );
        } else if let Some(err) = outcome.error {
            eprintln!("数据目录迁移失败（继续用新目录启动）: {err}");
        }
    }
    let env_home = home.clone();
    let getenv = |k: &str| -> String {
        if k == whorl_launcher::ENV_HOME || k == whorl_launcher::LEGACY_ENV_HOME {
            env_home.clone()
        } else {
            std::env::var_os(k)
                .map(|v| v.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    };
    let kernel = whorl_launcher::kernelpath::resolve_kernel_with(
        &getenv,
        &whorl_launcher::kernelpath::search_starts(),
    )
    .to_string_lossy()
    .into_owned();
    let st = Store::open(Path::new(&home))?;
    st.ensure_api_key()?;
    Ok(AppCtx { home, kernel, st })
}

/// 测试/复用：在自定义数据目录打开存储（不修改环境变量）；`store` 子命令的 `--home` 通过它做作用域隔离。
pub fn ctx_with_home(home: &str) -> Result<AppCtx> {
    boot_with_home(Some(home))
}

/// 当前数据目录对应的 Manager（真实 launcher-r3 接口）。
#[must_use]
pub fn manager(a: &AppCtx) -> whorl_launcher::Manager {
    whorl_launcher::Manager::new(&a.home, &a.kernel)
}

/// 默认数据目录的 `boot()`。
pub fn boot() -> Result<AppCtx> {
    boot_with_home(None)
}

/// Go `strconv.Quote` 的常用形态：可打印 Unicode 原样保留，控制字符转义。
#[must_use]
pub fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            c if c.is_control() => {
                let n = c as u32;
                if n <= 0xff {
                    let _ = write!(out, "\\x{n:02x}");
                } else if n <= 0xffff {
                    let _ = write!(out, "\\u{n:04x}");
                } else {
                    let _ = write!(out, "\\U{n:08x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Go `fmt.Sprintf("%g", x)` 对 DPR / 小数的常用形态。
#[must_use]
pub fn go_float_g(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x.is_infinite() {
        return if x.is_sign_negative() {
            "-Inf".to_string()
        } else {
            "+Inf".to_string()
        };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    if x.fract() == 0.0 && x.abs() < 1.0e21 {
        return format!("{x:.0}");
    }
    format!("{x}")
}

/// Go `[]string` 的 `%v` 形态：`[a b c]`；空切片也是 `[]`。
#[must_use]
pub fn go_string_slice(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(item);
    }
    out.push(']');
    out
}

/// Go `truncDisplay(s, n)`：按 rune 截断，超长时留 n-1 个再补省略号。
#[must_use]
pub fn trunc_display(s: &str, n: usize) -> String {
    if n == 0 {
        return String::new();
    }
    let runes: Vec<char> = s.chars().collect();
    if runes.len() <= n {
        return s.to_string();
    }
    let mut out: String = runes.into_iter().take(n - 1).collect();
    out.push('…');
    out
}

/// Go `firstN(ss, n)`：超长时取前 n 个再追加一个 `…`。
#[must_use]
pub fn first_n(items: &[String], n: usize) -> Vec<String> {
    if items.len() <= n {
        return items.to_vec();
    }
    let mut out: Vec<String> = items.iter().take(n).cloned().collect();
    out.push("…".to_string());
    out
}

/// Go `exec.LookPath(name)` 的最小复刻：按 PATH 找可执行文件；Windows 上按 PATHEXT 枚举
/// （.COM/.EXE/.BAT/.CMD 等）并优先当前目录之后的第一处命中。
#[must_use]
pub fn look_path(name: &str) -> Option<std::path::PathBuf> {
    let candidate = std::path::Path::new(name);
    let direct_ok = |p: &std::path::Path| -> bool { p.is_file() };
    if name.contains('/') || name.contains('\\') {
        if direct_ok(candidate) {
            return Some(candidate.to_path_buf());
        }
        #[cfg(windows)]
        {
            for ext in path_exts() {
                let mut with = candidate.as_os_str().to_os_string();
                with.push(&ext);
                let p = std::path::PathBuf::from(with);
                if direct_ok(&p) {
                    return Some(p);
                }
            }
        }
        return None;
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let p = dir.join(name);
        if direct_ok(&p) {
            return Some(p);
        }
        #[cfg(windows)]
        {
            for ext in path_exts() {
                let mut with = p.as_os_str().to_os_string();
                with.push(&ext);
                let q = std::path::PathBuf::from(with);
                if direct_ok(&q) {
                    return Some(q);
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn path_exts() -> Vec<std::ffi::OsString> {
    let raw = std::env::var_os("PATHEXT")
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
    let exts: Vec<std::ffi::OsString> = raw
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(std::ffi::OsString::from)
        .collect();
    if exts.is_empty() {
        vec![".COM".into(), ".EXE".into(), ".BAT".into(), ".CMD".into()]
    } else {
        exts
    }
}

/// Go `time.Duration.Round(time.Millisecond).String()` 的常用形态（用于耗时输出）。
#[must_use]
pub fn go_duration_ms(d: Duration) -> String {
    // Round 到毫秒（Go 的 Round 对半远离零取整；这里按纳秒四舍五入）。
    let total_ms = d.as_nanos().saturating_add(500_000) / 1_000_000;
    let total_ms = u64::try_from(total_ms).unwrap_or(u64::MAX);
    if total_ms == 0 {
        return "0s".to_string();
    }
    let millis = total_ms % 1000;
    let total_secs = total_ms / 1000;
    if total_ms < 1000 {
        // Go: (5*time.Millisecond).Round(time.Millisecond).String() == "5ms"
        //     (500*time.Microsecond).Round(time.Millisecond).String() == "1ms"
        return format!("{total_ms}ms");
    }
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    let mut out = String::new();
    if hours > 0 {
        let _ = write!(out, "{hours}h");
    }
    if hours > 0 || mins > 0 {
        let _ = write!(out, "{mins}m");
    }
    if millis == 0 {
        let _ = write!(out, "{secs}s");
    } else if secs > 0 || mins > 0 || hours > 0 {
        let frac = format!("{millis:03}");
        let _ = write!(out, "{secs}.{}s", frac.trim_end_matches('0'));
    } else {
        let frac = format!("{millis:03}");
        let _ = write!(out, "{}.{}s", secs, frac.trim_end_matches('0'));
    }
    out
}

/// Go `orDot`：空串显示 `.`。
#[must_use]
pub fn or_dot(s: &str) -> &str {
    if s.is_empty() { "." } else { s }
}

/// Go `shortSHA`：>16 字节时取前 12 字节加 `…`。
#[must_use]
pub fn short_sha(s: &str) -> String {
    if s.len() <= 16 {
        return s.to_string();
    }
    format!("{}…", &s[..12])
}

/// Go `launcher.PortRangeFor`：起点非法回落 9300，终点不超过 65535。
#[must_use]
pub fn port_range_for(start: i64) -> (i64, i64) {
    const DEFAULT_START_PORT: i64 = 9300;
    const DEFAULT_PORT_SPAN: i64 = 100;
    const MAX_PORT: i64 = 65535;
    let start = if !(1..=MAX_PORT).contains(&start) {
        DEFAULT_START_PORT
    } else {
        start
    };
    (start, (start + DEFAULT_PORT_SPAN - 1).min(MAX_PORT))
}

/// Go `resolveWindow`：精确 id → seq → id 前缀/名字唯一匹配；保留原始错误文案。
pub fn resolve_window(st: &Store, query: &str) -> Result<Window> {
    let list = st.list_windows();
    if query.is_empty() {
        return Err(anyhow!("请给出窗口 id（用 whorl list 查看）"));
    }
    if let Some(w) = list.iter().find(|w| w.id == query) {
        return Ok(w.clone());
    }
    if let Some(w) = list.iter().find(|w| w.seq.to_string() == query) {
        return Ok(w.clone());
    }
    let matches: Vec<&Window> = list
        .iter()
        .filter(|w| w.id.starts_with(query) || w.name == query)
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0].clone());
    }
    if matches.len() > 1 {
        let joined = matches
            .iter()
            .map(|w| w.id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(anyhow!("id 前缀 {} 匹配到多个: {joined}", go_quote(query)));
    }
    Err(anyhow!("找不到窗口 {}", go_quote(query)))
}

/// Go `appCtx.proxyOf`：窗口绑定且代理仍在库里才返回。
#[must_use]
pub fn proxy_of(st: &Store, w: &Window) -> Option<Proxy> {
    if w.proxy_id.is_empty() {
        return None;
    }
    st.get_proxy(&w.proxy_id)
}

/// Go `screenOf`：create 输出用，走 ExpectedFor。
#[must_use]
pub fn screen_of(w: &Window) -> String {
    let exp = whorl_fpgen::expected_for(w);
    format!(
        "{}x{}@{}",
        exp.screen_width,
        exp.screen_height,
        go_float_g(exp.device_pixel_ratio)
    )
}

/// 注入脚本生成（与 Go `buildScriptForWindow` 同源）。
#[must_use]
pub fn build_script_for_window(w: &Window, p: Option<&Proxy>) -> String {
    let exit_ip = p.map_or("", |p| p.exit_ip.as_str());
    whorl_inject::script_for_for(w, &whorl_fpgen::from_window(w), exit_ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_duration_ms_shapes() {
        assert_eq!(go_duration_ms(Duration::ZERO), "0s");
        assert_eq!(go_duration_ms(Duration::from_millis(5)), "5ms");
        assert_eq!(go_duration_ms(Duration::from_micros(500)), "1ms");
        assert_eq!(go_duration_ms(Duration::from_micros(499)), "0s");
        assert_eq!(go_duration_ms(Duration::from_millis(1000)), "1s");
        assert_eq!(go_duration_ms(Duration::from_millis(1250)), "1.25s");
        assert_eq!(go_duration_ms(Duration::from_millis(60_000)), "1m0s");
        assert_eq!(go_duration_ms(Duration::from_millis(3_661_500)), "1h1m1.5s");
    }

    #[test]
    fn display_helpers_match_go() {
        assert_eq!(trunc_display("abcdef", 4), "abc…");
        assert_eq!(trunc_display("中文测试名", 4), "中文测…");
        assert_eq!(trunc_display("abc", 4), "abc");
        assert_eq!(
            first_n(&["a".into(), "b".into(), "c".into()], 2),
            ["a", "b", "…"]
        );
        assert_eq!(first_n(&["a".into(), "b".into()], 2), ["a", "b"]);
        assert_eq!(
            go_string_slice(&["nl-NL".into(), "nl".into()]),
            "[nl-NL nl]"
        );
        assert_eq!(go_string_slice(&[]), "[]");
        assert_eq!(short_sha("0123456789abcdef"), "0123456789abcdef");
        assert_eq!(short_sha("0123456789abcdefXYZ"), "0123456789ab…");
        assert_eq!(or_dot(""), ".");
        assert_eq!(or_dot("profiles"), "profiles");
        assert_eq!(go_quote("win_"), "\"win_\"");
        assert_eq!(go_quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(go_float_g(1.0), "1");
        assert_eq!(go_float_g(1.25), "1.25");
        assert_eq!(port_range_for(9300), (9300, 9399));
        assert_eq!(port_range_for(0), (9300, 9399));
        assert_eq!(port_range_for(65500), (65500, 65535));
    }
}
