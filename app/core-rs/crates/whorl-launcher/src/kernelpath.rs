//! 内核与数据目录的路径解析（Go `kernelpath.go`，**全部相对化**）。
//!
//! 契约顺序（改之前先想清楚谁会受影响）：
//!  1. `WHORL_KERNEL`        显式可执行文件路径（文件）
//!  2. `WHORL_KERNEL_DIR`    显式内核目录（目录下直接有 chrome，或 `<dir>/*/chrome`）
//!  3. `<home>/kernel/*/chrome` 运行时安装目录（`whorl kernel install` 落点）
//!  4. `vendor/*/chrome`        随仓库自带：从**二进制所在目录**与**工作目录**向上查找
//!  5. Playwright 自带的 chrome（兜底，无指纹 patch）
//!  6. 都没有 → 返回空路径（**不再伪造路径**），由调用方打印 [`kernel_search_help`]
//!
//! 环境变量通过 `getenv` 闭包读取（公共函数读进程环境；测试注入闭包，不动进程环境）。

use std::path::PathBuf;

use crate::deps::kernel;
use crate::paths;

/// 读环境变量的方式：返回去首尾空白前的原值（空串 = 未设置）。
pub type GetEnv<'a> = &'a dyn Fn(&str) -> String;

fn env_get() -> impl Fn(&str) -> String {
    |k: &str| {
        std::env::var_os(k)
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// 当前平台内核主程序名（Go `launcher.KernelExecName = kernel.ExecName()`）。
#[must_use]
pub fn kernel_exec_name() -> &'static str {
    kernel::exec_name()
}

/// 读 `WHORL_<suffix>`。
fn env_var(getenv: GetEnv<'_>, suffix: &str) -> String {
    getenv(&format!("WHORL_{suffix}")).trim().to_string()
}

/// 返回项目根目录（best effort，绝不返回空串）：同时存在 `start.sh` 与 `app/core-rs/Cargo.toml` 的目录。
#[must_use]
pub fn repo_root() -> String {
    repo_root_from(&search_starts())
}

/// [`repo_root`] 的可注入版本：起点由调用方给（都是绝对路径更好，内部会再绝对化）。
#[must_use]
pub fn repo_root_from(starts: &[String]) -> String {
    for start in starts {
        for dir in ancestors(start) {
            if is_repo_root(&dir) {
                return dir;
            }
        }
    }
    match std::env::current_dir() {
        Ok(wd) => wd.to_string_lossy().into_owned(),
        Err(_) => match std::env::current_exe() {
            Ok(exe) => paths::dir(&exe.to_string_lossy()),
            Err(_) => String::from("."),
        },
    }
}

fn is_repo_root(dir: &str) -> bool {
    is_file(&paths::join(&[dir, "start.sh"]))
        && is_file(&paths::join(&[dir, "app", "core-rs", "Cargo.toml"]))
}

/// 存在且不是目录。
fn is_file(p: &str) -> bool {
    std::fs::metadata(p).is_ok_and(|st| !st.is_dir())
}

/// "向上找"的两个起点：二进制目录、工作目录。都绝对化；取不到就跳过。
#[must_use]
pub fn search_starts() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let d = paths::dir(&exe.to_string_lossy());
        if !d.is_empty() && d != "." {
            out.push(d);
        }
    }
    if let Ok(wd) = std::env::current_dir() {
        out.push(wd.to_string_lossy().into_owned());
    }
    out
}

/// 返回 start 及其所有上级目录（含根），绝对化 + 去重。
#[must_use]
pub fn ancestors(start: &str) -> Vec<String> {
    let abs = paths::abs(start).unwrap_or_else(|_| start.to_string());
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut cur = abs;
    loop {
        if !seen.contains(&cur) {
            seen.push(cur.clone());
            out.push(cur.clone());
        }
        let parent = paths::dir(&cur);
        if parent == cur {
            break;
        }
        cur = parent;
    }
    out
}

/// 数据目录：`WHORL_HOME` > `<项目根>/data`。
#[must_use]
pub fn default_home() -> String {
    default_home_with(&env_get(), &search_starts())
}

/// [`default_home`] 的可注入版本。
#[must_use]
pub fn default_home_with(getenv: GetEnv<'_>, starts: &[String]) -> String {
    let v = env_var(getenv, "HOME");
    if !v.is_empty() {
        return v;
    }
    paths::join(&[&repo_root_from(starts), "data"])
}

/// 所有"可能是本项目 vendor/"的候选目录，按搜索优先级排列（从二进制目录与工作目录分别向上找，命中即收集）。
#[must_use]
pub fn vendor_dirs() -> Vec<String> {
    vendor_dirs_from(&search_starts())
}

/// [`vendor_dirs`] 的可注入版本。
#[must_use]
pub fn vendor_dirs_from(starts: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for start in starts {
        for dir in ancestors(start) {
            let v = paths::join(&[&dir, "vendor"]);
            if seen.contains(&v) {
                continue;
            }
            if std::fs::metadata(&v).is_ok_and(|st| st.is_dir()) {
                seen.push(v.clone());
                out.push(v);
            }
        }
    }
    out
}

/// 环境变量：显式指定 Daily 档要用的系统 Chrome / Edge。
pub const ENV_STOCK_BROWSER: &str = "WHORL_STOCK_BROWSER";

/// 找系统 Chrome / Edge（Daily 档）：`WHORL_STOCK_BROWSER` 优先，其次各平台标准安装路径。
///
/// 找不到返回空路径。
#[must_use]
pub fn find_stock_browser() -> PathBuf {
    find_stock_browser_with(&env_get())
}

/// [`find_stock_browser`] 的可注入版本（按编译平台选候选表，env 全部经 `getenv` 读取）。
#[must_use]
pub fn find_stock_browser_with(getenv: GetEnv<'_>) -> PathBuf {
    let explicit = getenv(ENV_STOCK_BROWSER).trim().to_string();
    if !explicit.is_empty() && is_file(&explicit) {
        return PathBuf::from(abs_path(&explicit));
    }
    for cand in stock_browser_candidates(getenv, kernel::platform()) {
        if is_file(&cand) {
            return PathBuf::from(abs_path(&cand));
        }
    }
    PathBuf::new()
}

/// 指定平台上的标准 Chrome / Edge 安装路径（Windows 用环境变量拼目录，Linux 走 `PATH`）。
#[must_use]
pub fn stock_browser_candidates(getenv: GetEnv<'_>, platform: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if platform == kernel::PLATFORM_WINDOWS {
        let rels = [
            r"Google\Chrome\Application\chrome.exe",
            r"Microsoft\Edge\Application\msedge.exe",
        ];
        for key in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
            let base = getenv(key).trim().to_string();
            if base.is_empty() {
                continue;
            }
            for rel in rels {
                out.push(paths::join(&[&base, rel]));
            }
        }
        return out;
    }
    if platform == kernel::PLATFORM_MACOS {
        return vec![
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".to_string(),
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge".to_string(),
        ];
    }
    let path_var = getenv("PATH");
    for name in [
        "google-chrome",
        "google-chrome-stable",
        "microsoft-edge",
        "chromium",
        "chromium-browser",
    ] {
        if let Some(p) = find_in_path(&path_var, name) {
            out.push(p);
        }
    }
    out
}

/// 在 `PATH`（`;` 或 `:` 分隔）里找可执行文件；返回第一个命中的绝对路径。
fn find_in_path(path_var: &str, name: &str) -> Option<String> {
    for dir in path_var.split([';', ':']) {
        let dir = dir.trim();
        if dir.is_empty() {
            continue;
        }
        let cand = paths::join(&[dir, name]);
        if is_file(&cand) {
            return Some(cand);
        }
    }
    None
}

/// 找不到系统浏览器时的可操作错误文案。
#[must_use]
pub fn stock_browser_missing_help() -> String {
    format!(
        "Daily 档需要本机已安装官方 Chrome 或 Edge，或设置 {ENV_STOCK_BROWSER}=/绝对路径/chrome。\n\
         已搜索：\n  - Windows: %PROGRAMFILES% / %PROGRAMFILES(X86)% / %LOCALAPPDATA% 下的 Chrome、Edge\n  - macOS: /Applications/Google Chrome.app、/Applications/Microsoft Edge.app\n  - Linux: PATH 里的 google-chrome / google-chrome-stable / microsoft-edge / chromium / chromium-browser"
    )
}

/// 找内核可执行文件；找不到返回空路径（见文件头）。
#[must_use]
pub fn resolve_kernel() -> PathBuf {
    resolve_kernel_with(&env_get(), &search_starts())
}

/// [`resolve_kernel`] 的可注入版本。
#[must_use]
pub fn resolve_kernel_with(getenv: GetEnv<'_>, starts: &[String]) -> PathBuf {
    // 顺序即优先级（见文件头 1–5）：显式文件/目录 → <home>/kernel → vendor → Playwright。
    let candidates: [fn(GetEnv<'_>, &[String]) -> String; 4] = [
        kernel_from_explicit_env,
        kernel_from_home,
        kernel_from_vendor_ignoring_env,
        kernel_from_playwright,
    ];
    for f in candidates {
        let p = f(getenv, starts);
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    PathBuf::new()
}

/// vendor 候选只看目录树，不读环境变量（签名与其它候选一致便于排进同一张表）。
fn kernel_from_vendor_ignoring_env(_getenv: GetEnv<'_>, starts: &[String]) -> String {
    kernel_from_vendor(starts)
}

/// `WHORL_KERNEL` / `WHORL_KERNEL_DIR`。`WHORL_KERNEL` 指目录时**静默跳过**。
fn kernel_from_explicit_env(getenv: GetEnv<'_>, _starts: &[String]) -> String {
    let v = env_var(getenv, "KERNEL");
    if !v.is_empty() && is_file(&v) {
        return abs_path(&v);
    }
    let d = env_var(getenv, "KERNEL_DIR");
    if !d.is_empty() {
        let p = chrome_in(&d);
        if !p.is_empty() {
            return p;
        }
    }
    String::new()
}

/// 在目录里找 chrome：先看目录本身（含 macOS `.app` bundle 候选），再看一层子目录（取最高版本）。
#[must_use]
pub fn chrome_in(dir: &str) -> String {
    let direct = candidate_exec_in(dir, kernel_exec_name());
    if !direct.is_empty() {
        return direct;
    }
    let mut m: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let sub = e.path().to_string_lossy().into_owned();
            if !e.path().is_dir() {
                continue;
            }
            let cand = candidate_exec_in(&sub, kernel_exec_name());
            if !cand.is_empty() {
                m.push(cand);
            }
        }
    }
    m.sort();
    if m.is_empty() {
        return String::new();
    }
    pick_highest(&m)
}

/// 在一个目录里按「主程序名 + macOS `.app` 候选」找可执行文件，返回绝对路径或空串。
fn candidate_exec_in(dir: &str, exe: &str) -> String {
    let direct = paths::join(&[dir, exe]);
    if is_file(&direct) {
        return abs_path(&direct);
    }
    for rel in kernel::MACOS_EXEC_CANDIDATES {
        let cand = paths::join(&[dir, rel]);
        if is_file(&cand) {
            return abs_path(&cand);
        }
    }
    String::new()
}

/// `<home>/kernel/*/chrome`：运行时安装目录。
fn kernel_from_home(getenv: GetEnv<'_>, starts: &[String]) -> String {
    let home = default_home_with(getenv, starts);
    chrome_in(&paths::join(&[&home, "kernel"]))
}

/// 从 vendor 候选目录里取最高版本；兜底 `<仓库根>/../vendor`（旧布局）。
fn kernel_from_vendor(starts: &[String]) -> String {
    for v in vendor_dirs_from(starts) {
        let p = chrome_in(&v);
        if !p.is_empty() {
            return p;
        }
    }
    let root = repo_root_from(starts);
    chrome_in(&paths::join(&[&paths::dir(&root), "vendor"]))
}

/// 兜底 Playwright 自带的 chromium。
fn kernel_from_playwright(getenv: GetEnv<'_>, _starts: &[String]) -> String {
    let mut roots: Vec<String> = Vec::new();
    let v = getenv("PLAYWRIGHT_BROWSERS_PATH").trim().to_string();
    if !v.is_empty() {
        roots.push(v);
    }
    let h = user_home_dir(getenv);
    if !h.is_empty() {
        roots.push(paths::join(&[&h, ".cache", "ms-playwright"]));
        // Windows 上 Playwright 默认落在 %USERPROFILE%\AppData\Local\ms-playwright。
        let local = getenv("LOCALAPPDATA");
        if !local.is_empty() {
            roots.push(paths::join(&[&local, "ms-playwright"]));
        }
    }
    let exe = kernel_exec_name();
    for root in &roots {
        let mut all: Vec<String> = Vec::new();
        for pat in playwright_layouts_for(kernel::platform(), exe) {
            all.extend(glob_layout(root, &pat));
        }
        if !all.is_empty() {
            return pick_highest(&all);
        }
    }
    String::new()
}

/// Go `os.UserHomeDir`：`$HOME`，Windows 上是 `%USERPROFILE%`。
fn user_home_dir(getenv: GetEnv<'_>) -> String {
    if cfg!(windows) {
        getenv("USERPROFILE").trim().to_string()
    } else {
        getenv("HOME").trim().to_string()
    }
}

/// 匹配 `<root>/<dir>/<rest>` 形态的两级 glob（`chromium-*/chrome-win/chrome.exe`），结果按路径排序。
///
/// 模式串里用的是 `/`（Go 的 `filepath.Glob` 在 Windows 上两种分隔符都认），
/// 所以这里按 `/` 拆，而不是按当前平台的 `SEP`。
fn glob_layout(root: &str, pat: &str) -> Vec<String> {
    let mut parts = pat.split('/');
    let (Some(star), Some(first)) = (parts.next(), parts.next()) else {
        return Vec::new();
    };
    if star != "chromium-*" {
        return Vec::new();
    }
    // 剩下的组件（`chrome-win` / `chrome.exe`，Linux 上是 `chrome-linux` / `chrome`）
    // 用当前平台分隔符重新拼；`join` 会按 Go 语义 Clean。
    let mut rest_parts: Vec<String> = vec![first.to_string()];
    rest_parts.extend(parts.map(str::to_string));
    let rest = rest_parts.join(&paths::SEP.to_string());
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !e.path().is_dir() || !name.starts_with("chromium-") {
            continue;
        }
        let cand = paths::join(&[&e.path().to_string_lossy(), &rest]);
        if is_file(&cand) {
            out.push(cand);
        }
    }
    out.sort();
    out
}

/// 当前平台上 Playwright chromium 的主程序候选 glob（相对 root）。
#[must_use]
pub fn playwright_layouts(exe: &str) -> Vec<String> {
    playwright_layouts_for(kernel::platform(), exe)
}

/// [`playwright_layouts`] 的显式平台版本（Windows 上无法执行交叉编译出的 Linux 二进制，只能这样测两个平台）。
#[must_use]
pub fn playwright_layouts_for(platform: &str, exe: &str) -> Vec<String> {
    if platform == kernel::PLATFORM_WINDOWS {
        return vec![format!("chromium-*/chrome-win/{exe}")];
    }
    if platform == kernel::PLATFORM_MACOS {
        return vec!["chromium-*/chrome-mac/Chromium.app/Contents/MacOS/Chromium".to_string()];
    }
    vec![
        format!("chromium-*/chrome-linux/{exe}"),
        format!("chromium-*/chrome-linux64/{exe}"),
    ]
}

/// 把路径绝对化（失败就原样返回）。
#[must_use]
pub fn abs_path(p: &str) -> String {
    paths::abs(p).unwrap_or_else(|_| p.to_string())
}

/// 按目录名里的版本号数字段比较，取最高（字典序会把 `99` 排在 `150` 之后，取到的是旧内核）。
#[must_use]
pub fn pick_highest(paths_in: &[String]) -> String {
    if paths_in.is_empty() {
        return String::new();
    }
    let mut cp: Vec<&String> = paths_in.iter().collect();
    cp.sort_by(|a, b| {
        let da = version_key(&paths::base(&paths::dir(a)));
        let dj = version_key(&paths::base(&paths::dir(b)));
        for k in 0..da.len().min(dj.len()) {
            if da[k] != dj[k] {
                return da[k].cmp(&dj[k]);
            }
        }
        if da.len() != dj.len() {
            return da.len().cmp(&dj.len());
        }
        a.cmp(b)
    });
    cp.last().map(|s| (*s).clone()).unwrap_or_default()
}

/// 从名字里抽出数字段（`ungoogled-chromium-150.0.7871.186-1_x86_64_linux` → `[150 0 7871 186 1 86 64]`）。
/// 没有数字段的名字返回空（排在最前）。溢出按 Go 的 `int` 回绕语义处理。
#[must_use]
pub fn version_key(name: &str) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    let mut cur: Option<usize> = None;
    for r in name.chars() {
        if let Some(d) = r.to_digit(10) {
            match cur {
                None => {
                    out.push(i64::from(d));
                    cur = Some(out.len() - 1);
                }
                Some(i) => out[i] = out[i].wrapping_mul(10).wrapping_add(i64::from(d)),
            }
            continue;
        }
        cur = None;
    }
    out
}

/// "找不到内核"时给人看的那段话（每一步都能直接照做）。
#[must_use]
pub fn kernel_search_help() -> String {
    kernel_search_help_for(kernel::platform(), &repo_root(), &default_home())
}

/// 同 [`kernel_search_help`]，但 home 由调用方给。
///
/// `serve --home <dir>` / `apikey --home <dir>` 之后必须用这个：默认的
/// [`kernel_search_help`] 走 `default_home()`（`WHORL_HOME` 或 `<项目根>/data`），
/// 与实际数据目录无关，会把「已搜索的位置」印成一个用户根本没在用的目录。
#[must_use]
pub fn kernel_search_help_with_home(home: &str) -> String {
    kernel_search_help_for(kernel::platform(), &repo_root(), home)
}

/// [`kernel_search_help`] 的显式平台版本（root / home 一并注入，测试要能固定）。
#[must_use]
pub fn kernel_search_help_for(platform: &str, root: &str, home: &str) -> String {
    let exe = exec_name_for_platform(platform);

    // 版本与目录名都从清单里**同一平台**的条目取，不写死。
    let mut dir_name = String::from("<版本目录>");
    let mut ver = String::new();
    let entries = kernel::entries_for(platform);
    if let Some(first) = entries.first() {
        ver = first.version.clone();
        dir_name = first.dir_name.clone();
    }
    let mut install_hint = format!(
        "  1) 下载内核并按 SETUP.md 放到 {}/\n",
        paths::join(&[root, "vendor", &dir_name])
    );
    if let Some(e) = kernel::lookup_for(platform, &ver)
        && !e.url.is_empty()
    {
        install_hint = format!(
            "  1) 下载 {}\n     解压后按 SETUP.md 把顶层目录 {} 放到 {}/\n",
            e.url,
            dir_name,
            paths::join(&[root, "vendor"])
        );
    }

    format!(
        "未找到指纹内核（{exe}）。请按以下任一方式提供：\n{install_hint}  2) 设置环境变量 {}=/绝对路径/{exe}（或 {}=/绝对路径/内核目录）\n  3) 运行 whorl kernel install（或 cargo run --manifest-path app/core-rs/Cargo.toml -- kernel install）\n\n已搜索的位置：\n  - {} / {}\n  - {}\n  - {}（从二进制/工作目录向上查找）\n  - {}\n",
        crate::ENV_KERNEL,
        crate::ENV_KERNEL_DIR,
        crate::ENV_KERNEL,
        crate::ENV_KERNEL_DIR,
        paths::join(&[home, "kernel", "*", exe]),
        paths::join(&[root, "vendor", "*", exe]),
        playwright_fallback_help(platform, exe)
    )
}

/// 说明指定平台上 macOS `.app` bundle 的候选入口（供帮助文案）。
#[must_use]
pub fn macos_bundle_help() -> String {
    kernel::MACOS_EXEC_CANDIDATES.join(" / ")
}

/// 按平台给主程序名，与 `kernel.ExecName` 同一套事实。
#[must_use]
pub fn exec_name_for_platform(platform: &str) -> &'static str {
    kernel::exec_name_for(platform)
}

/// 描述指定平台上 Playwright 兜底的布局。
#[must_use]
pub fn playwright_fallback_help(platform: &str, exe: &str) -> String {
    let layouts = playwright_layouts_for(platform, exe);
    if layouts.is_empty() {
        return String::from("Playwright 自带的 chromium（本平台无此兜底）");
    }
    if platform == kernel::PLATFORM_WINDOWS {
        return format!(
            "Playwright 自带的 chromium：{}（无指纹 patch，仅能跑通流程）",
            layouts[0]
        );
    }
    format!(
        "Playwright 自带的 chromium：{}（无指纹 patch，仅能跑通流程）",
        layouts.join(" / ")
    )
}

/// 横幅里的一行摘要。
#[must_use]
pub fn kernel_hint_line() -> &'static str {
    "（未找到，见下方提示）"
}

/// 仅用于单测的稳定输出（版本号字符串）。
#[must_use]
pub fn describe_version(path: &str) -> String {
    version_key(&paths::base(&paths::dir(path)))
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn getenv_none(_: &str) -> String {
        String::new()
    }

    /// 对应 Go clearKernelEnv + makeRepo：t.TempDir 造一个"像仓库"的目录树。
    fn make_repo(versions: &[&str]) -> (String, Vec<String>) {
        // 必须 keep()：TempDir 在函数结束时析构会把整个夹具树删掉。
        let root = tempfile::tempdir().unwrap().keep();
        let root = root.to_string_lossy().into_owned();
        std::fs::write(paths::join(&[&root, "start.sh"]), "#!/usr/bin/env bash\n").unwrap();
        let core = paths::join(&[&root, "app", "core-rs"]);
        std::fs::create_dir_all(&core).unwrap();
        std::fs::write(paths::join(&[&core, "Cargo.toml"]), "[workspace]\n").unwrap();
        let mut kernels = Vec::new();
        for v in versions {
            kernels.push(fake_kernel(&paths::join(&[
                &root,
                "vendor",
                &format!("ungoogled-chromium-{v}-1_x86_64_linux"),
            ])));
        }
        (root, kernels)
    }

    fn fake_kernel(dir: &str) -> String {
        let bin = paths::join(&[dir, kernel_exec_name()]);
        std::fs::create_dir_all(paths::dir(&bin)).unwrap();
        std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
        bin
    }

    fn getenv_of(pairs: &[(&str, String)]) -> impl Fn(&str) -> String + 'static {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect();
        move |k: &str| {
            pairs
                .iter()
                .find(|(kk, _)| kk == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        }
    }

    /// Go TestResolveKernelExplicitEnvWins：WHORL_KERNEL 是文件时永远优先。
    #[test]
    fn explicit_env_wins() {
        let tmp = tempfile::tempdir().unwrap();
        let (_root, kernels) = make_repo(&["150.0.7871.186"]);
        let explicit = fake_kernel(&tmp.path().join("explicit").to_string_lossy());
        let getenv = getenv_of(&[(crate::ENV_KERNEL, explicit.clone())]);
        let starts = vec![tmp.path().to_string_lossy().into_owned()];
        assert_eq!(
            resolve_kernel_with(&getenv, &starts),
            PathBuf::from(&explicit),
            "vendor 里那份是 {}",
            kernels[0]
        );
    }

    /// `WHORL_KERNEL`、`WHORL_KERNEL_DIR`、`WHORL_HOME` 各自生效。
    #[test]
    fn explicit_home_and_named_envs_work() {
        let tmp = tempfile::tempdir().unwrap();
        let starts = vec![tmp.path().to_string_lossy().into_owned()];
        let explicit = fake_kernel(&tmp.path().join("explicit-kernel").to_string_lossy());
        let getenv = getenv_of(&[(crate::ENV_KERNEL, explicit.clone())]);
        assert_eq!(
            resolve_kernel_with(&getenv, &starts),
            PathBuf::from(&explicit)
        );

        let dir = tmp.path().join("k");
        let want = fake_kernel(&dir.join("k-150.0.7871.186").to_string_lossy());
        let getenv = getenv_of(&[(crate::ENV_KERNEL_DIR, dir.to_string_lossy().into_owned())]);
        assert_eq!(resolve_kernel_with(&getenv, &starts), PathBuf::from(&want));

        let home = tmp.path().join("home");
        let getenv = getenv_of(&[(crate::ENV_HOME, home.to_string_lossy().into_owned())]);
        assert_eq!(default_home_with(&getenv, &starts), home.to_string_lossy());

        let getenv = getenv_of(&[
            (crate::ENV_KERNEL, explicit.clone()),
            (crate::ENV_HOME, "/h/new".to_string()),
        ]);
        assert_eq!(
            resolve_kernel_with(&getenv, &starts),
            PathBuf::from(&explicit)
        );
        assert_eq!(default_home_with(&getenv, &starts), "/h/new");
    }

    /// Go TestResolveKernelEnvPointsToDirIsIgnored：环境变量指到目录时跳过，不报错。
    #[test]
    fn env_pointing_to_dir_is_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let starts = vec![tmp.path().to_string_lossy().into_owned()];
        let getenv = getenv_of(&[(crate::ENV_KERNEL, tmp.path().to_string_lossy().into_owned())]);
        let got = resolve_kernel_with(&getenv, &starts);
        assert!(
            got.as_os_str().is_empty() || paths::base(&got.to_string_lossy()) == kernel_exec_name()
        );
    }

    /// Go TestResolveKernelDirEnv：WHORL_KERNEL_DIR 两种布局都认。
    #[test]
    fn kernel_dir_env_two_layouts() {
        let tmp = tempfile::tempdir().unwrap();
        let starts = vec![tmp.path().to_string_lossy().into_owned()];
        let direct = fake_kernel(&tmp.path().join("flat").to_string_lossy());
        let getenv = getenv_of(&[(
            crate::ENV_KERNEL_DIR,
            tmp.path().join("flat").to_string_lossy().into_owned(),
        )]);
        assert_eq!(
            resolve_kernel_with(&getenv, &starts),
            PathBuf::from(&direct)
        );

        let dir = tmp.path().join("nested");
        let want = fake_kernel(&dir.join("kernel-151.0.1").to_string_lossy());
        let getenv = getenv_of(&[(crate::ENV_KERNEL_DIR, dir.to_string_lossy().into_owned())]);
        assert_eq!(resolve_kernel_with(&getenv, &starts), PathBuf::from(&want));
    }

    /// Go TestResolveKernelHomeKernel：<home>/kernel/*/chrome 优先于 vendor。
    #[test]
    fn home_kernel_wins_over_vendor() {
        let (root, _kernels) = make_repo(&["150.0.7871.186"]);
        let home = tempfile::tempdir().unwrap();
        let want = fake_kernel(
            &home
                .path()
                .join("kernel")
                .join("ungoogled-chromium-151.0.1-1_x86_64_linux")
                .to_string_lossy(),
        );
        let getenv = getenv_of(&[(crate::ENV_HOME, home.path().to_string_lossy().into_owned())]);
        let starts = vec![paths::join(&[&root, "app", "core-rs"])];
        assert_eq!(resolve_kernel_with(&getenv, &starts), PathBuf::from(&want));
    }

    /// 工作目录在 <root>/app/core-rs 时向上走到仓库根再进 vendor/。
    #[test]
    fn vendor_walk_up_from_app_core() {
        let (root, kernels) = make_repo(&["150.0.7871.186"]);
        let starts = vec![paths::join(&[&root, "app", "core-rs"])];
        assert_eq!(
            resolve_kernel_with(&getenv_none, &starts),
            PathBuf::from(&kernels[0])
        );
        // RepoRoot 必须停在仓库根，而不是 app/core-rs。
        assert_eq!(repo_root_from(&starts), root);
        assert_eq!(
            vendor_dirs_from(&starts),
            vec![paths::join(&[&root, "vendor"])]
        );
    }

    /// Go TestResolveKernelHighestVersionWins：99.0 与 150.0 并存时取 150。
    #[test]
    fn highest_version_wins() {
        let (root, kernels) = make_repo(&["99.0.1", "150.0.7871.186"]);
        let starts = vec![root];
        assert_eq!(
            resolve_kernel_with(&getenv_none, &starts),
            PathBuf::from(&kernels[1]),
            "99 那份是 {}",
            kernels[0]
        );
    }

    /// Go TestResolveKernelNothingReturnsEmpty：什么都没有时返回空，不返回幽灵路径；提示里三条出路都在。
    #[test]
    fn nothing_returns_empty_and_help_is_actionable() {
        let tmp = tempfile::tempdir().unwrap();
        let starts = vec![tmp.path().to_string_lossy().into_owned()];
        let home = tempfile::tempdir().unwrap();
        let getenv = getenv_of(&[(crate::ENV_HOME, home.path().to_string_lossy().into_owned())]);
        assert!(
            resolve_kernel_with(&getenv, &starts).as_os_str().is_empty(),
            "找不到内核时应当返回空"
        );
        let help = kernel_search_help_for(
            kernel::platform(),
            tmp.path().to_string_lossy().as_ref(),
            home.path().to_string_lossy().as_ref(),
        );
        for want in [
            crate::ENV_KERNEL,
            crate::ENV_KERNEL_DIR,
            "kernel install",
            "SETUP.md",
            &paths::join(&[tmp.path().to_string_lossy().as_ref(), "vendor"]),
        ] {
            assert!(help.contains(want), "提示里缺 {want}：\n{help}");
        }
        assert!(help.starts_with(&format!(
            "未找到指纹内核（{}）。请按以下任一方式提供：\n",
            kernel_exec_name()
        )));
        assert_eq!(kernel_hint_line(), "（未找到，见下方提示）");
    }

    /// Go TestVersionKey：数字段抽取。
    #[test]
    fn version_key_cases() {
        let cases = [
            (
                "ungoogled-chromium-150.0.7871.186-1_x86_64_linux",
                "150.0.7871.186.1.86.64",
            ),
            ("kernel-151.0.1", "151.0.1"),
            ("no-digits", ""),
        ];
        for (i, want) in cases {
            assert_eq!(
                describe_version(&paths::join(&["/x", i, "chrome"])),
                want,
                "versionKey({i:?})"
            );
        }
        assert_eq!(version_key("chromium-120.0.6"), vec![120, 0, 6]);
    }

    /// Go searchhelp_platform_test：两个平台的 Playwright 布局与主程序名都要能断言。
    #[test]
    fn playwright_layouts_per_platform() {
        assert_eq!(
            playwright_layouts_for("windows", "chrome.exe"),
            vec!["chromium-*/chrome-win/chrome.exe"]
        );
        assert_eq!(
            playwright_layouts_for("linux", "chrome"),
            vec![
                "chromium-*/chrome-linux/chrome",
                "chromium-*/chrome-linux64/chrome"
            ]
        );
        assert!(
            playwright_fallback_help("windows", "chrome.exe")
                .starts_with("Playwright 自带的 chromium：chromium-*/chrome-win/chrome.exe")
        );
        assert!(
            playwright_fallback_help("linux", "chrome")
                .contains("chrome-linux/chrome / chromium-*/chrome-linux64/chrome")
        );
        assert_eq!(exec_name_for_platform("windows"), "chrome.exe");
        assert_eq!(exec_name_for_platform("linux"), "chrome");
        // 两个平台的 help 都必须能生成且主程序名正确
        let win = kernel_search_help_for("windows", "C:\\r", "C:\\h");
        assert!(win.contains("未找到指纹内核（chrome.exe）"));
        assert!(win.contains(r"WHORL_KERNEL=/绝对路径/chrome.exe"));
        let linux = kernel_search_help_for("linux", "/r", "/h");
        assert!(linux.contains("未找到指纹内核（chrome）"));
    }

    /// Playwright 兜底：PLAYWRIGHT_BROWSERS_PATH 下按布局找得到，且取最高版本。
    #[test]
    fn playwright_fallback_layout() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = kernel_exec_name();
        let rel = if cfg!(windows) {
            format!("chrome-win/{exe}")
        } else if cfg!(target_os = "macos") {
            "chrome-mac/Chromium.app/Contents/MacOS/Chromium".to_string()
        } else {
            format!("chrome-linux64/{exe}")
        };
        let old = tmp.path().join("chromium-1000").join(&rel);
        let new = tmp.path().join("chromium-1200").join(&rel);
        for p in [&old, &new] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let getenv = getenv_of(&[(
            "PLAYWRIGHT_BROWSERS_PATH",
            tmp.path().to_string_lossy().into_owned(),
        )]);
        assert_eq!(resolve_kernel_with(&getenv, &[]), new);
    }

    #[test]
    fn ancestors_and_repo_root_fallback() {
        let a = ancestors("a/../b");
        assert!(a[0].ends_with(if cfg!(windows) { r"\b" } else { "/b" }));
        // 最后一个元素是本卷的根（盘符随 cwd 变化，不能写死 C:）。
        let last = a.last().map(String::as_str).unwrap_or_default();
        let is_vol_root = last.len() == 3 && last.ends_with(":\\") && last.as_bytes()[1] == b':';
        assert!(
            if cfg!(windows) {
                is_vol_root
            } else {
                last == "/"
            },
            "last={last:?}"
        );
        assert!(a.len() >= 2);
        // 没有任何仓库标记：退回工作目录（测试进程的 cwd），绝不会是空串
        let r = repo_root_from(&[]);
        assert!(!r.is_empty());
    }

    #[test]
    fn chrome_in_finds_macos_app_in_direct_and_one_level_subdirs() {
        let tmp = tempfile::tempdir().unwrap();
        let direct = tmp
            .path()
            .join("aliasmode-chromium-159.0.8154.34-macos-arm64");
        let app_exec = direct
            .join("Chromium.app")
            .join("Contents")
            .join("MacOS")
            .join("Chromium");
        std::fs::create_dir_all(app_exec.parent().unwrap()).unwrap();
        std::fs::write(&app_exec, b"macho").unwrap();
        let got = chrome_in(direct.to_str().unwrap());
        assert!(
            got.replace('\\', "/")
                .ends_with("Chromium.app/Contents/MacOS/Chromium"),
            "direct .app: {got:?}"
        );

        // 一层子目录里的 .app 也要找到。
        let root = tmp.path().join("vendor");
        let nested = root.join("aliasmode-chromium-159.0.8154.34-macos-x64");
        let nested_exec = nested
            .join("Chromium.app")
            .join("Contents")
            .join("MacOS")
            .join("Chromium");
        std::fs::create_dir_all(nested_exec.parent().unwrap()).unwrap();
        std::fs::write(&nested_exec, b"macho-x64").unwrap();
        let got2 = chrome_in(root.to_str().unwrap());
        assert!(
            got2.replace('\\', "/")
                .ends_with("Chromium.app/Contents/MacOS/Chromium"),
            "nested .app: {got2:?}"
        );
        // Google Chrome for Testing 也在候选里。
        let other = tmp.path().join("ct");
        let gct = other
            .join("Google Chrome for Testing.app")
            .join("Contents")
            .join("MacOS")
            .join("Google Chrome for Testing");
        std::fs::create_dir_all(gct.parent().unwrap()).unwrap();
        std::fs::write(&gct, b"gct").unwrap();
        assert!(
            chrome_in(other.to_str().unwrap())
                .replace('\\', "/")
                .ends_with(
                    "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"
                )
        );
    }

    #[test]
    fn stock_browser_env_and_platform_candidates() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("my-chrome");
        std::fs::write(&bin, b"x").unwrap();
        let b = bin.to_string_lossy().into_owned();
        let env = getenv_of(&[(ENV_STOCK_BROWSER, b.clone())]);
        let got = find_stock_browser_with(&env);
        assert!(
            got.is_file(),
            "显式 WHORL_STOCK_BROWSER 文件应命中: {got:?}"
        );
        assert_eq!(
            std::fs::canonicalize(&got).unwrap(),
            std::fs::canonicalize(&b).unwrap()
        );

        // Windows 候选：按 PROGRAMFILES / PROGRAMFILES(X86) / LOCALAPPDATA 拼路径。
        let root = tmp.path().join("pf");
        let chrome = root
            .join("Google")
            .join("Chrome")
            .join("Application")
            .join("chrome.exe");
        std::fs::create_dir_all(chrome.parent().unwrap()).unwrap();
        std::fs::write(&chrome, b"x").unwrap();
        let env = getenv_of(&[("PROGRAMFILES", root.to_string_lossy().into_owned())]);
        let cands = stock_browser_candidates(&env, kernel::PLATFORM_WINDOWS);
        assert!(
            cands.iter().any(|c| c
                .replace('\\', "/")
                .ends_with("Google/Chrome/Application/chrome.exe")),
            "{cands:?}"
        );
        // 模拟 Windows 目录布局：find_stock_browser_with 返回第一个命中的文件（仅在本机 Windows 验证 is_file 分支）。
        #[cfg(windows)]
        {
            let pf = tmp.path().join("pf");
            let cand = pf
                .join("Microsoft")
                .join("Edge")
                .join("Application")
                .join("msedge.exe");
            std::fs::create_dir_all(cand.parent().unwrap()).unwrap();
            std::fs::write(&cand, b"x").unwrap();
            let env = getenv_of(&[
                ("PROGRAMFILES", pf.to_string_lossy().into_owned()),
                ("PROGRAMFILES(X86)", "".to_string()),
                ("LOCALAPPDATA", "".to_string()),
            ]);
            // Chrome 排在 Edge 之前：先命中 Chrome，删掉 Chrome 后回落到 Edge。
            let found = find_stock_browser_with(&env);
            assert_eq!(
                std::fs::canonicalize(&found).unwrap(),
                std::fs::canonicalize(&chrome).unwrap()
            );
            std::fs::remove_file(&chrome).unwrap();
            let found_edge = find_stock_browser_with(&env);
            assert_eq!(
                std::fs::canonicalize(&found_edge).unwrap(),
                std::fs::canonicalize(&cand).unwrap()
            );
        }
        let mac = stock_browser_candidates(&getenv_none, kernel::PLATFORM_MACOS);
        assert!(
            mac.iter()
                .any(|c| c.ends_with("Google Chrome.app/Contents/MacOS/Google Chrome"))
        );
        assert!(
            mac.iter()
                .any(|c| c.ends_with("Microsoft Edge.app/Contents/MacOS/Microsoft Edge"))
        );
        let linux = stock_browser_candidates(&getenv_none, kernel::PLATFORM_LINUX);
        assert!(linux.is_empty() || linux.len() <= 5);
    }

    #[test]
    fn kernel_search_help_handles_macos_platform() {
        let help = kernel_search_help_for("macos", "/r", "/h");
        assert!(help.contains("未找到指纹内核（Chromium）"), "{help}");
        assert!(
            help.contains("Chromium.app/Contents/MacOS/Chromium"),
            "{help}"
        );
        assert!(help.contains("aliasmode-chromium-159.0.8154.34"), "{help}");
    }
}
