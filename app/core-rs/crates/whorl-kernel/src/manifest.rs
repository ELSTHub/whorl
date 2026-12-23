//! 平台标识、可执行名与可下载内核钉死清单（Go `manifest.go`；`download.go` 不在本轮范围）。

use serde::{Deserialize, Serialize};

/// 清单条目的平台标识：Linux。
pub const PLATFORM_LINUX: &str = "linux";
/// 清单条目的平台标识：Windows。
pub const PLATFORM_WINDOWS: &str = "windows";

const EXEC_NAME_LINUX: &str = "chrome";
const EXEC_NAME_WINDOWS: &str = "chrome.exe";

/// 把 GOOS 折成清单里的平台标识：只有 windows 走 windows，其余一律 linux。
#[must_use]
pub fn platform_for(goos: &str) -> &'static str {
    if goos == PLATFORM_WINDOWS {
        PLATFORM_WINDOWS
    } else {
        PLATFORM_LINUX
    }
}

/// 指定平台的主程序文件名。
#[must_use]
pub fn exec_name_for(platform: &str) -> &'static str {
    if platform == PLATFORM_WINDOWS {
        EXEC_NAME_WINDOWS
    } else {
        EXEC_NAME_LINUX
    }
}

/// 当前构建目标的平台标识（"linux" / "windows"）。
#[must_use]
pub fn platform() -> &'static str {
    platform_for(if cfg!(windows) { "windows" } else { "linux" })
}

/// 当前平台上内核主程序的文件名（linux "chrome" / windows "chrome.exe"）。
#[must_use]
pub fn exec_name() -> &'static str {
    exec_name_for(platform())
}

/// 另一个平台的主程序文件名。
#[must_use]
pub fn alt_exec_name() -> &'static str {
    if platform() == PLATFORM_WINDOWS {
        EXEC_NAME_LINUX
    } else {
        EXEC_NAME_WINDOWS
    }
}

/// 判定一个目录像不像装好的内核时依次尝试的主程序名：本平台在前，另一平台在后。
#[must_use]
pub fn exec_candidates() -> Vec<&'static str> {
    vec![exec_name(), alt_exec_name()]
}

/// 在 dir 下找主程序，找到返回绝对路径；找不到返回 None。
#[must_use]
pub fn find_installed_exec(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    for name in exec_candidates() {
        let p = dir.join(name);
        if let Ok(st) = std::fs::metadata(&p)
            && st.is_file()
            && st.len() > 0
        {
            return Some(absolutize(&p));
        }
    }
    None
}

fn absolutize(p: &std::path::Path) -> std::path::PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|c| c.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    }
}

/// 可下载内核版本的完整描述（Go `kernel.Entry`），json 名与 Go tag 一致。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default, rename = "url")]
    pub url: String,
    #[serde(default, rename = "sha256")]
    pub sha256: String,
    #[serde(default, rename = "sizeBytes")]
    pub size_bytes: i64,
    #[serde(default, rename = "dirName")]
    pub dir_name: String,
    #[serde(default, rename = "archiveName")]
    pub archive_name: String,
    #[serde(default, rename = "publishedAt")]
    pub published_at: String,
    #[serde(default, rename = "minMajor")]
    pub min_major: i64,
    #[serde(default, rename = "type")]
    pub kind_type: String,
}

fn entry_platform(e: &Entry) -> &str {
    if e.platform.is_empty() {
        PLATFORM_LINUX
    } else {
        e.platform.as_str()
    }
}

/// 内置清单（按版本从新到旧；同版本每平台一条）。
#[must_use]
pub fn manifest_entries() -> Vec<Entry> {
    vec![
        Entry {
            version: "150.0.7871.186".into(),
            platform: PLATFORM_LINUX.into(),
            url: "https://github.com/adryfish/fingerprint-chromium/releases/download/150.0.7871.186/ungoogled-chromium-150.0.7871.186-1-x86_64_linux.tar.xz".into(),
            sha256: "48eff860053efd9ad498d51370f0a1f59f983df39c02a72ad2a8682cdead4055".into(),
            size_bytes: 145806232,
            dir_name: "ungoogled-chromium-150.0.7871.186-1-x86_64_linux".into(),
            archive_name: "ungoogled-chromium_150.0.7871.186-1_x86_64_linux.tar.xz".into(),
            published_at: "2026-08-19".into(),
            min_major: 150,
            kind_type: "chrome".into(),
        },
        Entry {
            version: "150.0.7871.186".into(),
            platform: PLATFORM_WINDOWS.into(),
            url: "https://github.com/adryfish/fingerprint-chromium/releases/download/150.0.7871.186/ungoogled-chromium_150.0.7871.186-1.1_windows_x64.zip".into(),
            sha256: "4d549c326e51ebbabf562fd365eb5380d9d4a81200da2c60f075c688d9a77e03".into(),
            size_bytes: 193743241,
            dir_name: "ungoogled-chromium_150.0.7871.186-1.1_windows_x64".into(),
            archive_name: "ungoogled-chromium_150.0.7871.186-1.1_windows_x64.zip".into(),
            published_at: "2026-08-19".into(),
            min_major: 150,
            kind_type: "chrome".into(),
        },
    ]
}

/// 按版本号精确匹配清单条目，优先当前运行平台；找不到返回 None。
#[must_use]
pub fn lookup(version: &str) -> Option<Entry> {
    let v = version.trim();
    if v.is_empty() {
        return None;
    }
    let want = platform();
    let all = manifest_entries();
    if let Some(e) = all
        .iter()
        .find(|e| e.version == v && entry_platform(e) == want)
    {
        return Some(e.clone());
    }
    all.into_iter().find(|e| e.version == v)
}

/// 按平台 + 版本精确匹配（不依赖当前构建目标）。
#[must_use]
pub fn lookup_for(platform: &str, version: &str) -> Option<Entry> {
    let v = version.trim();
    if v.is_empty() {
        return None;
    }
    let p = platform_for(platform);
    manifest_entries()
        .into_iter()
        .find(|e| e.version == v && entry_platform(e) == p)
}

/// 按解压目录名反查（不按平台过滤）。
#[must_use]
pub fn lookup_dir(dir_name: &str) -> Option<Entry> {
    let d = dir_name.trim();
    if d.is_empty() {
        return None;
    }
    manifest_entries().into_iter().find(|e| e.dir_name == d)
}

/// 当前平台的清单条目（按声明顺序）。
#[must_use]
pub fn entries() -> Vec<Entry> {
    entries_for(platform())
}

/// 指定平台的全部清单条目。
#[must_use]
pub fn entries_for(platform: &str) -> Vec<Entry> {
    let p = platform_for(platform);
    manifest_entries()
        .into_iter()
        .filter(|e| entry_platform(e) == p)
        .collect()
}
