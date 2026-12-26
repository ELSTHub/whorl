//! 跨平台数据目录解析、便携模式探测。
//!
//! 纯同步模块，不依赖异步运行时。解析逻辑拆成可注入的 [`ResolveInput`]，
//! 便于在任意宿主 OS 上单测三端标准目录与便携模式。

use std::fs;
use std::path::{Path, PathBuf};

/// 便携模式标记文件名：与可执行文件同级存在时启用 `<exe_dir>/data`。
pub const PORTABLE_MARKER: &str = "whorl.portable";
/// 目标平台，用于纯函数里的标准目录分支测试。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    Windows,
    Macos,
    Linux,
}

impl TargetOs {
    /// 当前宿主平台。
    #[must_use]
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else {
            Self::Linux
        }
    }
}

/// [`resolve_data_dir`] 的全部输入。`None` 或空路径都视为未提供。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveInput {
    pub override_dir: Option<PathBuf>,
    pub env_whorl_home: Option<PathBuf>,
    pub exe_dir: Option<PathBuf>,
    pub repo_root: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
    pub app_data: Option<PathBuf>,
    pub xdg_data_home: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub target_os: TargetOs,
}

impl Default for ResolveInput {
    fn default() -> Self {
        Self {
            override_dir: None,
            env_whorl_home: None,
            exe_dir: None,
            repo_root: None,
            local_app_data: None,
            app_data: None,
            xdg_data_home: None,
            home: None,
            target_os: TargetOs::current(),
        }
    }
}

/// 数据目录的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataDirSource {
    /// 显式 `--home`。
    Override,
    /// `WHORL_HOME`。
    EnvHome,
    /// 可执行文件同级存在 `whorl.portable`。
    Portable,
    /// 开发仓库态（同时存在 `start.sh` 与 `app/core-rs/Cargo.toml`）。
    DevRepo,
    /// 三端标准用户数据目录。
    Standard,
}

/// [`resolve_data_dir`] 的返回值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedDataDir {
    pub path: PathBuf,
    pub source: DataDirSource,
}

fn nonempty(path: &Option<PathBuf>) -> Option<&Path> {
    path.as_deref().filter(|p| !p.as_os_str().is_empty())
}

fn is_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|st| st.is_file())
}

fn is_repo_root(root: &Path) -> bool {
    is_file(&root.join("start.sh")) && is_file(&root.join("app").join("core-rs").join("Cargo.toml"))
}

/// 纯函数：按优先级解析数据目录。
///
/// 1. `override_dir`
/// 2. `env_whorl_home`
/// 3. `exe_dir/whorl.portable` 存在 → `exe_dir/data`
/// 4. `repo_root` 含仓库标记 → `repo_root/data`
/// 5. 三端标准目录（Windows 为 `%LOCALAPPDATA%\Whorl`，避免卸载连带删除用户数据）
#[must_use]
pub fn resolve_data_dir(input: &ResolveInput) -> ResolvedDataDir {
    if let Some(dir) = nonempty(&input.override_dir) {
        return ResolvedDataDir {
            path: dir.to_path_buf(),
            source: DataDirSource::Override,
        };
    }
    if let Some(dir) = nonempty(&input.env_whorl_home) {
        return ResolvedDataDir {
            path: dir.to_path_buf(),
            source: DataDirSource::EnvHome,
        };
    }
    if let Some(exe_dir) = nonempty(&input.exe_dir)
        && is_file(&exe_dir.join(PORTABLE_MARKER))
    {
        return ResolvedDataDir {
            path: exe_dir.join("data"),
            source: DataDirSource::Portable,
        };
    }
    if let Some(root) = nonempty(&input.repo_root)
        && is_repo_root(root)
    {
        return ResolvedDataDir {
            path: root.join("data"),
            source: DataDirSource::DevRepo,
        };
    }
    ResolvedDataDir {
        path: standard_data_dir(input),
        source: DataDirSource::Standard,
    }
}

fn standard_data_dir(input: &ResolveInput) -> PathBuf {
    let home = nonempty(&input.home);
    match input.target_os {
        TargetOs::Windows => {
            if let Some(local) = nonempty(&input.local_app_data) {
                return local.join("Whorl");
            }
            if let Some(roaming) = nonempty(&input.app_data) {
                return roaming.join("Whorl");
            }
            if let Some(h) = home {
                return h.join(".whorl");
            }
            PathBuf::from(".whorl")
        }
        TargetOs::Macos => home.map_or_else(
            || PathBuf::from(".whorl"),
            |h| h.join("Library").join("Application Support").join("Whorl"),
        ),
        TargetOs::Linux => {
            if let Some(xdg) = nonempty(&input.xdg_data_home) {
                return xdg.join("whorl");
            }
            home.map_or_else(
                || PathBuf::from(".whorl"),
                |h| h.join(".local").join("share").join("whorl"),
            )
        }
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    let raw = std::env::var_os(name)?;
    let s = raw.to_string_lossy();
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn find_repo_root(starts: &[PathBuf]) -> Option<PathBuf> {
    for start in starts {
        for dir in start.ancestors() {
            if is_repo_root(dir) {
                return Some(dir.to_path_buf());
            }
        }
    }
    None
}

fn current_exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}

/// 从当前进程环境构造 [`ResolveInput`]。
#[must_use]
pub fn current_resolve_input(override_dir: Option<&Path>) -> ResolveInput {
    let target_os = TargetOs::current();
    let exe_dir = current_exe_dir();
    let cwd = std::env::current_dir().ok();
    let mut starts = Vec::new();
    if let Some(d) = &exe_dir {
        starts.push(d.clone());
    }
    if let Some(d) = cwd {
        starts.push(d);
    }
    let repo_root = find_repo_root(&starts);

    let home = match target_os {
        TargetOs::Windows => env_path("USERPROFILE").or_else(|| env_path("HOME")),
        _ => env_path("HOME"),
    };
    let app_data = env_path("APPDATA").or_else(|| match target_os {
        TargetOs::Windows => None,
        TargetOs::Macos => home
            .as_ref()
            .map(|h| h.join("Library").join("Application Support")),
        TargetOs::Linux => {
            env_path("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|h| h.join(".config")))
        }
    });

    ResolveInput {
        override_dir: override_dir
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf),
        env_whorl_home: env_path("WHORL_HOME"),
        exe_dir,
        repo_root,
        local_app_data: env_path("LOCALAPPDATA"),
        app_data,
        xdg_data_home: env_path("XDG_DATA_HOME"),
        home,
        target_os,
    }
}
