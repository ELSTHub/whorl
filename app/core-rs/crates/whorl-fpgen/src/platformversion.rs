//! 「系统版本」下拉 → UA-CH `platformVersion` 的唯一映射表（Go `platformversion.go`）。

use whorl_model::Window;

/// Win11 各功能更新 → platformVersion（key 小写去空白的 `hh h2` 形式）。
const WINDOWS_PLATFORM_BY_RELEASE: [(&str, &str); 5] = [
    ("21h2", "13.0.0"),
    ("22h2", "14.0.0"),
    ("23h2", "15.0.0"),
    ("24h2", "19.0.0"),
    ("25h2", "19.0.0"),
];

/// Win10 全系统一报 10.0.0。
pub const WINDOWS10_PLATFORM_VERSION: &str = "10.0.0";
/// 只写 "Windows 11"、没给功能更新时的兜底（23H2）。
pub const WINDOWS11_DEFAULT_PLATFORM_VERSION: &str = "15.0.0";

const MACOS_CODENAME_PLATFORM: [(&str, &str); 5] = [
    ("monterey", "12.6.0"),
    ("ventura", "13.6.0"),
    ("sonoma", "14.5.0"),
    ("sequoia", "15.1.0"),
    ("tahoe", "16.0.0"),
];

const LINUX_PLATFORM_BY_DISTRO: [(&str, &str); 10] = [
    ("ubuntu 24.04", "6.8.0"),
    ("ubuntu 22.04", "5.15.0"),
    ("ubuntu 20.04", "5.4.0"),
    ("debian 12", "6.1.0"),
    ("debian 11", "5.10.0"),
    ("fedora 41", "6.11.0"),
    ("fedora 40", "6.8.0"),
    ("centos 9", "5.14.0"),
    ("rocky 9", "5.14.0"),
    ("alma 9", "5.14.0"),
];

/// 把下拉值压成可比对的小写串：去首尾空白、小写、压缩连续空白。
fn normalize_os_version(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `(osType, osVersion)` → UA-CH platformVersion；`None` = 这个 osVersion 不认识。
#[must_use]
pub fn platform_version_for(os_type: &str, os_version: &str) -> Option<String> {
    let s = normalize_os_version(os_version);
    if s.is_empty() {
        return None;
    }
    match os_type {
        "windows" => windows_platform_version(&s),
        "macos" => macos_platform_version(&s),
        "linux" => linux_platform_version(&s),
        _ => None,
    }
}

fn windows_platform_version(s: &str) -> Option<String> {
    let mut is_win11 = s.contains("windows 11") || s.contains("win11") || s.contains("windows11");
    let is_win10 = s.contains("windows 10") || s.contains("win10") || s.contains("windows10");
    // 只写功能更新（"22H2"）也当成 Win11 —— UI 下拉的 win11 选项就长这样。
    if !is_win10 && !is_win11 && !win11_release_of(s).is_empty() {
        is_win11 = true;
    }
    if is_win10 {
        // Win10 的 21H2/22H2 与 Win11 同名，必须先判 10 再判功能更新。
        return Some(WINDOWS10_PLATFORM_VERSION.to_string());
    }
    if is_win11 {
        if let Some((_, v)) = WINDOWS_PLATFORM_BY_RELEASE
            .iter()
            .find(|(k, _)| *k == win11_release_of(s))
        {
            return Some((*v).to_string());
        }
        return Some(WINDOWS11_DEFAULT_PLATFORM_VERSION.to_string());
    }
    None
}

/// 从串里揪出 `21h2` / `22H2` / `24h2` 这类功能更新标记。
fn win11_release_of(s: &str) -> &str {
    for rel in ["21h2", "22h2", "23h2", "24h2", "25h2"] {
        if s.contains(rel) {
            return rel;
        }
    }
    ""
}

fn macos_platform_version(s: &str) -> Option<String> {
    // 先按代号兜底（代号本身就确定了主版本）。
    let codename = MACOS_CODENAME_PLATFORM
        .iter()
        .find(|(name, _)| s.contains(name));
    if let Some((_, ver)) = codename {
        // 代号确定主版本；串里有数字时优先用数字（"macOS 14.5 Sonoma" → 14.5.0）。
        if let Some(v) = macos_numeric_version(s) {
            // 数字主版本必须与代号一致，否则以代号为准（防"Sonoma 13.6"这种错配）。
            let want = ver.split('.').next().unwrap_or("");
            let got = v.split('.').next().unwrap_or("");
            if want == got {
                return Some(v);
            }
        }
        return Some((*ver).to_string());
    }
    macos_numeric_version(s)
}

/// Go `macosVersionRe = (\d{1,2})(?:\.(\d{1,2}))?(?:\.(\d{1,2}))?` 的最左匹配：
/// 从第一个数字起贪心取 1–2 位，再依次可选匹配 `.1–2 位数字` 两次。
fn macos_numeric_version(s: &str) -> Option<String> {
    let i0 = s.find("macos").or_else(|| s.find("os x"))?;
    // Go: rest := s[i+len("macos"):] —— 两处偏移都固定为 5（len("macos")）。
    let rest = s[i0 + "macos".len()..].replace('_', ".");
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let take = |i: &mut usize| -> String {
        let b = *i;
        let mut n = 0;
        while *i < bytes.len() && n < 2 && bytes[*i].is_ascii_digit() {
            *i += 1;
            n += 1;
        }
        rest[b..*i].to_string()
    };
    let major_s = take(&mut i);
    let mut minor_s = String::new();
    let mut patch_s = String::new();
    for slot in [&mut minor_s, &mut patch_s] {
        if i < bytes.len()
            && bytes[i] == b'.'
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
        {
            i += 1;
            *slot = take(&mut i);
        }
    }
    let major: i64 = major_s.parse().ok()?;
    let minor: i64 = if minor_s.is_empty() {
        0
    } else {
        minor_s.parse().ok()?
    };
    let patch: i64 = if patch_s.is_empty() {
        0
    } else {
        patch_s.parse().ok()?
    };
    // 只在 10..99 的范围内认（10.x 是旧版 OS X 的写法，保留 patch）。
    if !(10..=99).contains(&major) {
        return None;
    }
    Some(format!("{major}.{minor}.{patch}"))
}

fn linux_platform_version(s: &str) -> Option<String> {
    LINUX_PLATFORM_BY_DISTRO
        .iter()
        .find(|(distro, _)| s.contains(distro))
        .map(|(_, k)| (*k).to_string())
}

/// 把窗口的 `platformVersion` 按 `osVersion` 对齐（唯一写入口）。
///
/// - osVersion 认得 → 直接取映射值，覆盖任何旧值；
/// - osVersion 认不得（空串 / 自定义名）→ 一个字节都不动；
/// - 认不得但**非空** → 打日志警告。
///
/// 返回是否真的写了值。
pub fn pin_platform_version(w: &mut Window) -> bool {
    let Some(v) = platform_version_for(&w.os_type, &w.os_version) else {
        if !w.os_version.trim().is_empty() {
            tracing::warn!(
                os_version = %w.os_version,
                os_type = %w.os_type,
                platform_version = %w.platform_version,
                "[fpgen] 未识别的系统版本 {:?}（osType={}）：platformVersion 保持 {:?}，UA-CH 可能与「系统版本」下拉不一致",
                w.os_version, w.os_type, w.platform_version
            );
        }
        return false;
    };
    w.platform_version = v;
    true
}

/// 「这个窗口最终会报给站点的 platformVersion」的唯一出口：
/// osVersion 能映射 → 映射值；否则窗口字段（去首尾空白）；再否则空串。
#[must_use]
pub fn platform_version_of(w: &Window) -> String {
    if let Some(v) = platform_version_for(&w.os_type, &w.os_version) {
        return v;
    }
    w.platform_version.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table() {
        let cases = [
            ("windows", "Windows 10 22H2", "10.0.0"),
            ("windows", "Windows 11 21H2", "13.0.0"),
            ("windows", "Windows 11 22H2", "14.0.0"),
            ("windows", "Windows 11 23H2", "15.0.0"),
            ("windows", "Windows 11 24H2", "19.0.0"),
            ("windows", "23H2", "15.0.0"),
            ("windows", "Windows 11", "15.0.0"),
            ("windows", "  windows   10   22h2 ", "10.0.0"),
            ("macos", "macOS 12.6 Monterey", "12.6.0"),
            ("macos", "macOS 15.1 Sequoia", "15.1.0"),
            ("macos", "macOS Sonoma", "14.5.0"),
            ("macos", "os x 10_15_7", "10.15.7"),
            ("linux", "Ubuntu 24.04", "6.8.0"),
            ("linux", "Debian 12", "6.1.0"),
        ];
        for (os, v, want) in cases {
            assert_eq!(
                platform_version_for(os, v).as_deref(),
                Some(want),
                "{os}/{v}"
            );
        }
        for (os, v) in [
            ("windows", ""),
            ("windows", "Windows 7 SP1"),
            ("macos", "Haiku R1"),
            ("linux", "Slackware 15"),
        ] {
            assert!(platform_version_for(os, v).is_none(), "{os}/{v}");
        }
    }
}
