//! Go `path/filepath` 的 `Clean` / `Abs` / `Join` / `Rel` / `Base` / `Dir` 逐字移植。
//!
//! 为什么不用 `std::path::Path`：whorl 的路径判据（越界校验 `withinRoot`、内核目录的
//! `pickHighest`、`--user-data-dir` 归属比对）全按 Go 的字符串语义算，`Path::components`
//! 不解析 `..`、`Path::display` 不规范化分隔符，两边会在"看起来一样、比起来不等"上漂移。
//! 这里全部按 Go 的算法实现，输入输出都是 `String`，在公共 API 边界再转成 `PathBuf`。

use std::path::MAIN_SEPARATOR;

/// 当前平台的路径分隔符（Windows `\`，其余 `/`）。
pub const SEP: char = MAIN_SEPARATOR;

/// 与 Go `os.IsPathSeparator` 一致：Windows 上 `/` 与 `\` 都算；unix 只有 `/`。
fn is_sep(c: char) -> bool {
    c == SEP || (cfg!(windows) && c == '/')
}

/// Windows 卷名长度：`C:` 为 2，UNC `\\host\share` 到第二个 `\` 之后，其余 0。
///
/// 对应 Go `volumeNameLen`。只处理 whorl 会遇到的两种形态（盘符 / UNC）。
fn volume_name_len(path: &str) -> usize {
    if !cfg!(windows) {
        return 0;
    }
    let b = path.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return 2;
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        return match rest.find(is_sep) {
            Some(i) => 2 + i + 1,
            None => path.len(),
        };
    }
    0
}

/// 对应 Go `filepath.Clean`：去掉多余的分隔符与 `.`，解析 `..`，不碰符号链接。
#[must_use]
pub fn clean(path: &str) -> String {
    if path.is_empty() {
        return String::from(".");
    }
    let original = path;
    let vol_len = volume_name_len(path);
    let path = &path[vol_len..];
    if path.is_empty() {
        // 只有卷名（`C:`）：Go 走 FromSlash 原样返回（Windows 上把 `/` 换成 `\`）。
        if cfg!(windows) {
            return original.replace('/', "\\");
        }
        return original.to_string();
    }
    let chars: Vec<char> = path.chars().collect();
    let n = chars.len();
    let rooted = is_sep(chars[0]);
    let mut out: Vec<char> = original.chars().take(vol_len).collect();
    let vol = out.len();
    let mut r = 0usize;
    let mut dotdot = 0usize;
    if rooted {
        out.push(SEP);
        r = 1;
        dotdot = 1;
    }
    while r < n {
        if is_sep(chars[r]) || (chars[r] == '.' && (r + 1 == n || is_sep(chars[r + 1]))) {
            r += 1;
        } else if chars[r] == '.'
            && r + 1 < n
            && chars[r + 1] == '.'
            && (r + 2 == n || is_sep(chars[r + 2]))
        {
            r += 2;
            if out.len() > vol + dotdot {
                // Go：out.w--; for out.w > dotdot && !sep(out[out.w]) { out.w-- }
                // pop 出来的那个字符就是 Go 里 out[out.w]；不是分隔符就继续丢。
                let mut c = out.pop().unwrap_or_default();
                while out.len() > vol + dotdot && !is_sep(c) {
                    c = out.pop().unwrap_or_default();
                }
            } else if !rooted {
                if out.len() > vol {
                    out.push(SEP);
                }
                out.push('.');
                out.push('.');
                dotdot = out.len() - vol;
            }
        } else {
            if (rooted && out.len() - vol != 1) || (!rooted && out.len() != vol) {
                out.push(SEP);
            }
            while r < n && !is_sep(chars[r]) {
                out.push(chars[r]);
                r += 1;
            }
        }
    }
    if out.len() == vol {
        return String::from(".");
    }
    out.into_iter().collect()
}

/// 对应 Go `filepath.IsAbs`：Windows 要"盘符 + 分隔符"或 UNC；unix 以 `/` 开头。
#[must_use]
pub fn is_abs(path: &str) -> bool {
    if cfg!(windows) {
        let b = path.as_bytes();
        if b.len() < 2 || b[1] != b':' || !b[0].is_ascii_alphabetic() {
            return false;
        }
        return b.len() > 2 && is_sep(b[2] as char);
    }
    path.starts_with('/')
}

/// 判断一个路径是否是"某一个支持的平台上合法的绝对路径"（Go `kernel.isAbsPath`）。
///
/// 与 [`is_abs`] 的差别：这里**任一平台**的绝对形态都算 —— 交叉编译 / 测试里构造的
/// Linux 风格路径不能在 Windows 宿主上被当成相对路径丢掉。
#[allow(dead_code)] // 原 stub_kernel::is_abs_path 的落点；真实 whorl-kernel 已自带同名实现。
#[must_use]
pub fn is_abs_any_platform(d: &str) -> bool {
    if is_abs(d) {
        return true;
    }
    let b = d.as_bytes();
    if b.first() == Some(&b'/') {
        return true;
    }
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return true;
    }
    d.starts_with(r"\\") || d.starts_with("//")
}

/// 对应 Go `filepath.Abs`：绝对路径直接 `Clean`，相对路径拼上工作目录再 `Clean`。
pub fn abs(path: &str) -> std::io::Result<String> {
    if is_abs(path) {
        return Ok(clean(path));
    }
    let cwd = std::env::current_dir()?;
    let cwd = cwd.to_string_lossy().into_owned();
    Ok(join(&[&cwd, path]))
}

/// 对应 Go `filepath.Join`：用分隔符拼接后 `Clean`；空元素忽略。
#[must_use]
pub fn join(elems: &[&str]) -> String {
    let parts: Vec<&str> = elems.iter().copied().filter(|e| !e.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    clean(&parts.join(&SEP.to_string()))
}

/// 对应 Go `filepath.Base`：最后一个元素；空串返回 `.`，全是分隔符返回 `/`。
#[must_use]
pub fn base(path: &str) -> String {
    if path.is_empty() {
        return String::from(".");
    }
    let trimmed: String = path.trim_end_matches(is_sep).to_string();
    if trimmed.is_empty() {
        return SEP.to_string();
    }
    let vol_len = volume_name_len(&trimmed);
    let rest = &trimmed[vol_len..];
    match rest.rfind(is_sep) {
        Some(i) => rest[i + 1..].to_string(),
        None => trimmed[vol_len..].to_string(),
    }
}

/// 对应 Go `filepath.Dir`：最后一个分隔符之前的部分 `Clean`；没有分隔符返回 `.`。
#[must_use]
pub fn dir(path: &str) -> String {
    let vol_len = volume_name_len(path);
    // 逐字对应 Go filepath.Dir：
    //   i := len(path) - 1; for i >= len(vol) && !IsPathSeparator(path[i]) { i-- }
    //   dir := Clean(path[len(vol):i+1]); if dir == "." && len(vol) > 2 { return vol }
    //   return vol + dir
    let bytes = path.as_bytes();
    let mut i = bytes.len() as isize - 1;
    while i >= vol_len as isize && !is_sep(char::from(bytes[i as usize])) {
        i -= 1;
    }
    let start = vol_len;
    let end = (i + 1).max(0) as usize;
    let slice = if end >= start { &path[start..end] } else { "" };
    let d = clean(slice);
    if d == "." && vol_len > 2 {
        return path[..vol_len].to_string();
    }
    format!("{}{}", &path[..vol_len], d)
}

/// Windows 上键名比较不分大小写（Go `sameWord` 用 `strings.EqualFold`）。
fn same_word(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// 对应 Go `filepath.Rel`：`basepath` → `targpath` 的相对路径；跨卷或无法表达返回 `None`。
///
/// 两者都按 [`abs`] 绝对化（Go 对相对路径也是先拼工作目录）。
pub fn rel(basepath: &str, targpath: &str) -> Option<String> {
    let base_c = clean(basepath);
    let targ_c = clean(targpath);
    let base_abs = if is_abs(&base_c) {
        base_c
    } else {
        abs(&base_c).ok()?
    };
    let targ_abs = if is_abs(&targ_c) {
        targ_c
    } else {
        abs(&targ_c).ok()?
    };
    let bv = volume_name_len(&base_abs);
    let tv = volume_name_len(&targ_abs);
    if !same_word(&base_abs[..bv], &targ_abs[..tv]) {
        return None;
    }
    let bcomp: Vec<&str> = base_abs[bv..]
        .split(is_sep)
        .filter(|s| !s.is_empty())
        .collect();
    let tcomp: Vec<&str> = targ_abs[tv..]
        .split(is_sep)
        .filter(|s| !s.is_empty())
        .collect();
    if bcomp.iter().any(|s| same_word(s, "..")) || tcomp.iter().any(|s| same_word(s, "..")) {
        return None;
    }
    let mut i = 0usize;
    while i < bcomp.len() && i < tcomp.len() && same_word(bcomp[i], tcomp[i]) {
        i += 1;
    }
    let mut out: Vec<&str> = Vec::new();
    out.resize(bcomp.len().saturating_sub(i), "..");
    out.extend_from_slice(&tcomp[i..]);
    if out.is_empty() {
        return Some(String::from("."));
    }
    Some(out.join(&SEP.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_matches_go_semantics() {
        assert_eq!(clean(""), ".");
        let expected = if cfg!(windows) { r"a\c" } else { "a/c" };
        assert_eq!(clean("a/b/../c"), expected);
        let expected = if cfg!(windows) { r"..\..\x" } else { "../../x" };
        assert_eq!(clean("../../x"), expected);
        let expected = if cfg!(windows) { r"\a\b" } else { "/a/b" };
        assert_eq!(clean("/a//b/./"), expected);
        assert_eq!(clean("a/.."), ".");
    }

    #[test]
    fn base_and_dir() {
        assert_eq!(base("/x/y/chrome.exe"), "chrome.exe");
        assert_eq!(base(""), ".");
        let expected = if cfg!(windows) { r"\x\y" } else { "/x/y" };
        assert_eq!(dir("/x/y/chrome.exe"), expected);
        assert_eq!(dir("chrome.exe"), ".");
    }

    #[test]
    fn rel_within_and_escape() {
        let root = if cfg!(windows) { r"C:\p" } else { "/p" };
        let sep = SEP.to_string();
        let inside = format!("{root}{sep}Default{sep}Cache");
        let expected = if cfg!(windows) {
            r"Default\Cache"
        } else {
            "Default/Cache"
        };
        assert_eq!(rel(root, &inside).as_deref(), Some(expected));
        assert_eq!(rel(root, root).as_deref(), Some("."));
        let sibling = clean(&format!("{root}{sep}..{sep}sibling"));
        assert!(
            rel(root, &sibling)
                .as_deref()
                .is_some_and(|r| r.starts_with(".."))
        );
        if cfg!(windows) {
            assert_eq!(rel("C:\\a", "D:\\a"), None);
        }
    }

    #[test]
    fn is_abs_any_platform_accepts_both_forms() {
        assert!(is_abs_any_platform("/tmp/x"));
        assert!(is_abs_any_platform("C:\\x"));
        assert!(is_abs_any_platform(r"\\srv\share"));
        assert!(!is_abs_any_platform("plugins/demo"));
    }
}
