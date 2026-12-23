//! `/proc/<pid>/cmdline` 的形态无关解析（Go cmdline.go 的移植）。
//!
//! 两级解析：一级按 NUL 切（正常路径）；切完不足 2 段时退化为「NUL→空格后按空白切」。

use crate::proc_platform::cmdline_raw;

/// 对应 Go `kernelCmdlineArgs` 的 argv 部分：正常 NUL 分隔 → NUL 切并剥尾部空段；
/// 否则 NUL 换空格按空白切。返回切出的 argv（不含 collapsed 标志）。
#[must_use]
pub fn parse_cmdline(raw: &[u8]) -> Vec<String> {
    if raw.is_empty() {
        return Vec::new();
    }
    let s = String::from_utf8_lossy(raw);
    if s.contains('\0') {
        let mut by_nul: Vec<&str> = s.split('\0').collect();
        while by_nul.last().is_some_and(|x| x.is_empty()) {
            by_nul.pop();
        }
        if by_nul.len() >= 2 {
            return by_nul.into_iter().map(str::to_string).collect();
        }
    }
    let replaced = s.replace('\0', " ");
    replaced.split_whitespace().map(str::to_string).collect()
}

/// 对应 Go `cmdlineRaw` + `kernelCmdlineArgs`：读 pid 原始 cmdline 并切成 argv。
pub fn cmdline_raw_vec(pid: u32) -> Option<Vec<u8>> {
    cmdline_raw(pid)
}

/// 读某进程的命令行并切成 argv。读不到返回 None。
#[must_use]
pub fn cmdline(pid: u32) -> Option<Vec<String>> {
    #[cfg(windows)]
    {
        let (line, ok) = crate::proc_windows::process_command_line(pid);
        if !ok {
            return None;
        }
        Some(crate::proc_windows::split_windows_command_line(&line))
    }
    #[cfg(not(windows))]
    {
        cmdline_raw(pid).map(|raw| parse_cmdline(&raw))
    }
}
