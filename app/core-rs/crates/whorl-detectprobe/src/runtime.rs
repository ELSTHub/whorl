//! 从 `<home>/runtime.json` 解析窗口的 CDP 端口。

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde::Deserialize;

/// `runtimeFile` 只取 runtime.json 里需要的字段：`sessions[windowId].port`。
/// 结构与 launcher 的 runtime.json 对齐，但本 crate 不复用其类型。
#[derive(Debug, Default, Deserialize)]
struct RuntimeFile {
    #[serde(default)]
    sessions: BTreeMap<String, RuntimeSession>,
}

#[derive(Debug, Default, Deserialize)]
struct RuntimeSession {
    #[serde(default)]
    port: i32,
}

/// ResolvePort 的错误；`Display` 即 Go 侧 `err.Error()` 的文案。
#[derive(Debug)]
pub enum ResolvePortError {
    NeedHome,
    Read { source: std::io::Error },
    Parse { source: serde_json::Error },
    NoPortSingle { id: String },
    NoRunningWindow { path: String },
    NeedWindow { ids: Vec<String> },
    WindowNotFound { window_id: String },
    NoPort { window_id: String },
}

impl fmt::Display for ResolvePortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeedHome => f.write_str("需要 --home"),
            Self::Read { source } => write!(f, "读取 runtime.json 失败: {source}"),
            Self::Parse { source } => write!(f, "解析 runtime.json 失败: {source}"),
            Self::NoPortSingle { id } => write!(f, "窗口 {id} 没有 CDP 端口"),
            Self::NoRunningWindow { path } => write!(f, "{path} 中没有运行中的窗口"),
            Self::NeedWindow { ids } => write!(f, "需要 --window（当前会话: {}）", ids.join(", ")),
            Self::WindowNotFound { window_id } => {
                write!(f, "runtime.json 中找不到窗口 {window_id:?}")
            }
            Self::NoPort { window_id } => write!(f, "窗口 {window_id:?} 没有 CDP 端口"),
        }
    }
}

impl std::error::Error for ResolvePortError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source } => Some(source),
            Self::Parse { source } => Some(source),
            _ => None,
        }
    }
}

/// 从 `<home>/runtime.json` 解析窗口的 CDP 端口。
/// `window_id` 为空且只有一个会话时自动取该会话。
pub fn resolve_port(home: &str, window_id: &str) -> Result<i32, ResolvePortError> {
    if home.trim().is_empty() {
        return Err(ResolvePortError::NeedHome);
    }
    let path = Path::new(home).join("runtime.json");
    let display = path.display().to_string();
    let b = std::fs::read(&path).map_err(|source| ResolvePortError::Read { source })?;
    let rf: RuntimeFile =
        serde_json::from_slice(&b).map_err(|source| ResolvePortError::Parse { source })?;
    if window_id.is_empty() {
        if rf.sessions.len() == 1 {
            let (id, s) = rf
                .sessions
                .iter()
                .next()
                .map(|(k, v)| (k.clone(), v))
                .ok_or(ResolvePortError::NoRunningWindow {
                    path: display.clone(),
                })?;
            if s.port <= 0 {
                return Err(ResolvePortError::NoPortSingle { id });
            }
            return Ok(s.port);
        }
        let ids: Vec<String> = rf.sessions.keys().cloned().collect();
        if ids.is_empty() {
            return Err(ResolvePortError::NoRunningWindow { path: display });
        }
        return Err(ResolvePortError::NeedWindow { ids });
    }
    let s = rf
        .sessions
        .get(window_id)
        .ok_or_else(|| ResolvePortError::WindowNotFound {
            window_id: window_id.to_string(),
        })?;
    if s.port <= 0 {
        return Err(ResolvePortError::NoPort {
            window_id: window_id.to_string(),
        });
    }
    Ok(s.port)
}
