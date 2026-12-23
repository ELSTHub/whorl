//! `/proc/<pid>/cmdline` 的**形态无关**解析（Go `cmdline.go`）。
//!
//! 两级解析：
//! 1. 按 NUL 切（正常路径）；
//! 2. 切完不足 2 段时退化为「NUL→空格 后按空白切」（su/PAM 会话把整条 argv 拼成单串）。
//!
//! 二级是兜底不是放宽：拿到 token 之后仍要真的读到端口号并与分配值比对。

use crate::LauncherError;
use crate::paths;

/// 端口归属校验要找的 flag 名（不带 `=`）。
pub const DEBUG_PORT_FLAG: &str = "--remote-debugging-port";

/// 把 `/proc/<pid>/cmdline` 的原始字节切成 argv（Go `kernelCmdlineArgs`）。
///
/// `collapsed == true` 表示这份 cmdline 不是 NUL 分隔形态，argv 是二级（按空白）切出的近似结果。
/// 它只用于错误文案与日志，不参与判据。
#[must_use]
pub fn kernel_cmdline_args(raw: &[u8]) -> (Vec<String>, bool) {
    if raw.is_empty() {
        return (Vec::new(), false);
    }
    let s = String::from_utf8_lossy(raw);
    let mut by_nul: Vec<String> = Vec::new();
    let mut had_nul = false;
    if s.contains('\0') {
        had_nul = true;
        by_nul = s.split('\0').map(str::to_string).collect();
        // 正常 cmdline 以 NUL 结尾，Split 会留空尾段（可能多个）
        while by_nul.last().is_some_and(|x| x.is_empty()) {
            by_nul.pop();
        }
        if by_nul.len() >= 2 {
            return (by_nul, false);
        }
    }
    // 没有 NUL，或 NUL 切完只剩 0/1 段 —— 二级解析。
    // NUL 先换成空格，否则尾部 NUL 会粘在最后一个 token 上。
    let replaced = s.replace('\0', " ");
    let fields: Vec<String> = replaced.split_whitespace().map(str::to_string).collect();
    if fields.is_empty() {
        return (Vec::new(), false);
    }
    // 单参数进程（`bash\0`）len(byNUL)==1 且 fields 只有一个，不算形态异常。
    let nul_len = if had_nul { by_nul.len() } else { 0 };
    let collapsed = nul_len <= 1 && fields.len() > 1;
    (fields, collapsed)
}

/// 给包外用同一套形态无关解析（Go `SplitProcCmdline`）。
#[must_use]
pub fn split_proc_cmdline(raw: &[u8]) -> Vec<String> {
    kernel_cmdline_args(raw).0
}

/// 取 `--name=value` 形式参数的 value。
#[must_use]
pub fn flag_value<'a>(arg: &'a str, name: &str) -> Option<&'a str> {
    arg.strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('='))
}

/// 在切好的 argv 里找 `--remote-debugging-port` 的端口号（Go `debugPortFromArgs`）。
///
/// 支持 `--remote-debugging-port=9433` 与 `--remote-debugging-port 9433` 两种写法。
/// 返回 `Ok(None)` = 这份 argv 里没有这个 flag；`Err(PortNotNumeric)` = 有 flag 但值不是数字。
pub fn debug_port_from_args(args: &[String]) -> Result<Option<i64>, LauncherError> {
    for (i, a) in args.iter().enumerate() {
        if let Some(v) = flag_value(a, DEBUG_PORT_FLAG) {
            return match v.parse::<i64>() {
                Ok(p) => Ok(Some(p)),
                Err(_) => Err(LauncherError::PortNotNumeric(a.clone())),
            };
        }
        if a == DEBUG_PORT_FLAG
            && i + 1 < args.len()
            && let Ok(p) = args[i + 1].parse::<i64>()
        {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

/// Go `parseDebugPort`：只吃 cmdline 原始字节，返回端口号或带诊断的错误。
pub fn parse_debug_port(pid: i64, raw: &[u8]) -> Result<i64, LauncherError> {
    let (args, collapsed) = kernel_cmdline_args(raw);
    match debug_port_from_args(&args) {
        Ok(Some(p)) => return Ok(p),
        Err(e) => return Err(e),
        Ok(None) => {}
    }
    if collapsed {
        return Err(LauncherError::CmdlineCollapsed {
            pid,
            len: raw.len(),
            flag: DEBUG_PORT_FLAG,
            cmdline: truncate_cmdline(&String::from_utf8_lossy(raw), 200),
        });
    }
    Err(LauncherError::CmdlineNoPort {
        pid,
        flag: DEBUG_PORT_FLAG,
    })
}

/// `PIDIsChromeFor` 的纯函数核（Go `chromeForFromCmdline`）。
///
/// 判据：argv[0] 的 basename 含 `chrom`，且有 `--user-data-dir=<want>`（Clean 后相等）。
#[must_use]
pub fn chrome_for_from_cmdline(raw: &[u8], want_profile: &str) -> bool {
    if raw.is_empty() {
        return false; // 僵尸 / 内核线程
    }
    let (args, _) = kernel_cmdline_args(raw);
    if args.is_empty() {
        return true; // 与旧语义一致：切不出结构就交给后面的 CDP 探活兜底
    }
    let exe = paths::base(&args[0]).to_lowercase();
    if !exe.contains("chrom") {
        return false;
    }
    if want_profile.is_empty() {
        return true;
    }
    let want = paths::clean(want_profile);
    args[1..]
        .iter()
        .any(|a| flag_value(a, "--user-data-dir").is_some_and(|v| paths::clean(v) == want))
}

/// 截断过长的 cmdline 用于报错（单串形态动辄几百字节）。
#[must_use]
pub fn truncate_cmdline(s: &str, n: usize) -> String {
    let s = s.replace('\0', " ");
    if s.len() <= n {
        return s;
    }
    let mut out = String::from_utf8_lossy(&s.as_bytes()[..n]).into_owned();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn su_collapsed_fixture() -> Vec<u8> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("testdata/launcher/cmdline_su_collapsed.bin");
        std::fs::read(&p).unwrap_or_else(|e| panic!("读 Go fixture {p:?} 失败: {e}"))
    }

    /// Go TestCmdlineCollapsedFixtureShape：443 字节 / 1 个 NUL / 单串形态。
    #[test]
    fn collapsed_fixture_shape() {
        let raw = su_collapsed_fixture();
        assert_eq!(raw.len(), 443);
        assert_eq!(raw.iter().filter(|b| **b == 0).count(), 1);
        let (args, collapsed) = kernel_cmdline_args(&raw);
        assert!(collapsed);
        assert!(args.len() >= 10, "args={}", args.len());
    }

    /// Go TestKernelDebugPortCollapsedCmdline：单串 cmdline 必须解析出端口。
    #[test]
    fn debug_port_from_collapsed_cmdline() {
        let raw = su_collapsed_fixture();
        assert_eq!(parse_debug_port(4242, &raw).unwrap(), 9433);
    }

    /// Go TestKernelDebugPortNormalNUL：正常 NUL 分隔 argv 行为不变。
    #[test]
    fn debug_port_from_normal_nul_argv() {
        let argv = [
            "/vendor/chrome",
            "--fingerprint=1796559101382",
            "--headless=new",
            "--user-data-dir=/data/dsh/work/whorlrun/dd-C",
            "--remote-debugging-port=9433",
            "--no-first-run",
            "about:blank",
        ];
        let raw = format!("{}\0", argv.join("\0")).into_bytes();
        let (args, collapsed) = kernel_cmdline_args(&raw);
        assert!(!collapsed, "正常 NUL 分隔不该被判成单串形态");
        assert_eq!(args, argv);
        assert_eq!(parse_debug_port(4242, &raw).unwrap(), 9433);
        // 空格分隔写法（只可能出现在二级解析结果里）
        let spaced = ["/vendor/chrome", "--remote-debugging-port", "9433"];
        assert_eq!(
            debug_port_from_args(&spaced.iter().map(|s| s.to_string()).collect::<Vec<_>>())
                .unwrap(),
            Some(9433)
        );
    }

    /// Go TestKernelDebugPortNoFlagStillFails：真的没有 flag 必须报错，且文案区分形态。
    #[test]
    fn missing_flag_still_fails() {
        let normal = b"/vendor/chrome\x00--headless=new\x00about:blank\x00";
        let err = parse_debug_port(4242, normal).unwrap_err().to_string();
        assert!(!err.contains("形态异常"), "正常形态不该说形态异常: {err}");
        assert!(
            err.contains("cmdline 里没有 --remote-debugging-port"),
            "{err}"
        );

        let collapsed = b"/vendor/chrome --headless=new --user-data-dir=/tmp/p about:blank\x00";
        let err = parse_debug_port(4242, collapsed).unwrap_err().to_string();
        assert!(
            err.contains("形态异常"),
            "单串形态错误文案应说明形态异常: {err}"
        );
        assert!(err.contains("441") || err.contains("字节"), "{err}");
        assert!(!err.contains("不是本环境的"), "{err}");

        assert!(parse_debug_port(4242, b"").is_err(), "空 cmdline 必须报错");
    }

    /// Go TestKernelDebugPortWrongPortStillMismatch：非数字端口必须报错。
    #[test]
    fn non_numeric_port_is_error() {
        let bad = b"/vendor/chrome --remote-debugging-port=abc\x00";
        let err = parse_debug_port(4242, bad).unwrap_err();
        assert!(matches!(err, LauncherError::PortNotNumeric(_)), "{err}");
        let ok = b"/vendor/chrome\x00--remote-debugging-port=9301\x00";
        assert_eq!(parse_debug_port(4242, ok).unwrap(), 9301);
    }

    /// Go TestCmdlineArgsCollapsedProfileMatch：单串形态下 chrome + profile 判据不失效。
    #[test]
    fn collapsed_cmdline_profile_match() {
        let raw = su_collapsed_fixture();
        let profile = "/data/dsh/work/whorlrun/dd-C";
        assert!(chrome_for_from_cmdline(&raw, profile));
        assert!(!chrome_for_from_cmdline(
            &raw,
            "/data/dsh/work/whorlrun/dd-OTHER"
        ));
        assert!(!chrome_for_from_cmdline(
            b"/usr/bin/python3 -c pass\x00",
            profile
        ));
        assert!(!chrome_for_from_cmdline(b"", profile));
    }

    /// Go TestKernelCmdlineArgsTrailingNULs：尾部多个 NUL / 只有 NUL 的边界。
    #[test]
    fn trailing_nuls_are_stripped() {
        let raw = b"/vendor/chrome\x00--a=1\x00\x00";
        let (args, collapsed) = kernel_cmdline_args(raw);
        assert!(!collapsed);
        assert_eq!(args, vec!["/vendor/chrome", "--a=1"]);
        let (args, _) = kernel_cmdline_args(b"\x00");
        assert!(args.is_empty());
    }

    /// Go TestSplitProcCmdlineExported：包外接口与内核切分逐项一致。
    #[test]
    fn split_proc_cmdline_exported() {
        let normal = b"/vendor/chrome\x00--remote-debugging-port=9433\x00about:blank\x00";
        let got = split_proc_cmdline(normal);
        assert_eq!(
            got,
            vec![
                "/vendor/chrome",
                "--remote-debugging-port=9433",
                "about:blank"
            ]
        );
        let collapsed = split_proc_cmdline(&su_collapsed_fixture());
        assert!(collapsed.len() >= 10);
        assert!(
            collapsed
                .iter()
                .any(|a| a.starts_with("--remote-debugging-port="))
        );
    }

    #[test]
    fn truncate_replaces_nul_and_ellipsis() {
        assert_eq!(truncate_cmdline("abc\0def", 200), "abc def");
        assert_eq!(truncate_cmdline("abcdef", 3), "abc…");
    }
}
