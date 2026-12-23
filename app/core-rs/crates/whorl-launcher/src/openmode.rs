//! `resolveOpenMode`（Go `internal/server/openmode.go`）：本次 open 的 headless / display 档位。
//!
//! 优先级（高 → 低）：
//! 1. 请求体 display（per-window）；
//! 2. 环境变量 `WHORL_DISPLAY` + `WHORL_WINDOWS_HEADFUL=1`（会话级）；
//! 3. store 里的 `settings.headless` / `settings.display`（持久配置，可能过期）。
//!
//! X11 宿主上 display 为空或不可达时自动回落 headless 并给出机器可读原因码；
//! Windows 宿主用原生窗口，不读 DISPLAY，跳过这两步。

use whorl_model::Settings;

/// 配置/请求要 headful，但那个 display 连不上。
pub const FALLBACK_DISPLAY_UNAVAILABLE: &str = "display_unavailable";
/// 配置要 headful，但根本没给 display。
pub const FALLBACK_DISPLAY_EMPTY: &str = "display_empty";

/// 一次 open 的档位结论（Go `openMode`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenMode {
    /// 最终是否无头。
    pub headless: bool,
    /// 最终使用的 display。
    pub display: String,
    /// 按配置本来该怎么起（用于对比是否发生了回落）。
    pub requested_headless: bool,
    /// 配置里那个 display（可能是死的）。
    pub requested_display: String,
    /// 非空表示发生了回落，值是机器可读的短码。
    pub fallback_reason: String,
}

/// 当前构建宿主是否需要 X11 DISPLAY 才开有头窗口（Go `hostNeedsDisplay`）。
///
/// 只有 Linux 需要；Windows 与 macOS 走原生窗口（macOS 依赖 WindowServer，不需要 X11）。
#[must_use]
pub fn host_needs_display() -> bool {
    cfg!(target_os = "linux")
}

/// [`resolve_open_mode`] 的可注入宿主版本（测试用；也便于上层显式传宿主语义）。
pub fn resolve_open_mode_for(
    host_needs_display: bool,
    st: &Settings,
    req_display: &str,
    getenv: &dyn Fn(&str) -> String,
    probe: Option<&dyn Fn(&str) -> bool>,
) -> OpenMode {
    let mut m = OpenMode {
        headless: true,
        ..OpenMode::default()
    };

    // 1) 请求体优先。
    if !req_display.is_empty() {
        m.headless = false;
        m.display = req_display.to_string();
    } else {
        // 2) 会话级环境变量。
        match getenv("WHORL_WINDOWS_HEADFUL").as_str() {
            "1" => {
                m.headless = false;
                m.display = getenv("WHORL_DISPLAY");
                if m.display.is_empty() {
                    m.display = getenv("DISPLAY");
                }
            }
            "0" => {
                // 会话明确要求无头：忽略 store 里的残留有头设置。
                m.headless = true;
            }
            _ => {
                // 3) 持久配置。
                if !st.headless {
                    m.headless = false;
                    m.display = st.display.clone();
                }
            }
        }
    }

    m.requested_headless = m.headless;
    m.requested_display = m.display.clone();

    if m.headless {
        return m;
    }

    // Windows 宿主不需要 X display：原生窗口直接开，跳过下面两步 X11 判定。
    if !host_needs_display {
        return m;
    }

    // 有头但没 display：旧壳只切 headless 不切 display 的写法。
    if m.display.is_empty() {
        m.headless = true;
        m.fallback_reason = FALLBACK_DISPLAY_EMPTY.to_string();
        tracing::info!(target: "launcher", "[whorl] display 为空，回落到 headless（原设置 headless=false）");
        return m;
    }

    // 有头且给了 display，但要确认它真的连得上。
    if let Some(probe) = probe
        && !probe(&m.display)
    {
        m.headless = true;
        m.fallback_reason = FALLBACK_DISPLAY_UNAVAILABLE.to_string();
        tracing::info!(
            target: "launcher",
            display = %m.display,
            "[whorl] display {} 不可用，回落到 headless（原设置 headless=false）",
            m.display
        );
        return m;
    }
    m
}

/// 计算本次 open 的档位（Go `resolveOpenMode`，宿主按编译目标）。
pub fn resolve_open_mode(
    st: &Settings,
    req_display: &str,
    getenv: &dyn Fn(&str) -> String,
    probe: Option<&dyn Fn(&str) -> bool>,
) -> OpenMode {
    resolve_open_mode_for(host_needs_display(), st, req_display, getenv, probe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn no_env(_: &str) -> String {
        String::new()
    }
    fn env_of(kv: &[(&str, &str)]) -> impl Fn(&str) -> String {
        let m: HashMap<String, String> = kv
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |k: &str| m.get(k).cloned().unwrap_or_default()
    }
    fn always_up(_: &str) -> bool {
        true
    }
    fn always_down(_: &str) -> bool {
        false
    }
    fn headful_st() -> Settings {
        Settings {
            headless: false,
            display: ":101".to_string(),
            ..Settings::default()
        }
    }
    fn headless_st() -> Settings {
        Settings {
            headless: true,
            ..Settings::default()
        }
    }

    /// Go TestResolveOpenMode：X11 宿主的优先级与回落。
    #[test]
    fn x11_priority_and_fallback() {
        // 默认无头
        let m = resolve_open_mode_for(true, &headless_st(), "", &no_env, Some(&always_down));
        assert!(m.headless && m.fallback_reason.is_empty());

        // 残留设置有头但 display 已死 → 回落，回显原请求
        let m = resolve_open_mode_for(true, &headful_st(), "", &no_env, Some(&always_down));
        assert!(m.headless);
        assert_eq!(m.fallback_reason, FALLBACK_DISPLAY_UNAVAILABLE);
        assert!(!m.requested_headless);
        assert_eq!(m.requested_display, ":101");
        assert_eq!(m.display, ":101");

        // 残留设置有头且 display 活着 → 保持有头
        let m = resolve_open_mode_for(true, &headful_st(), "", &no_env, Some(&always_up));
        assert!(!m.headless && m.fallback_reason.is_empty());
        assert_eq!(m.display, ":101");

        // 设有头但 display 为空 → 回落 display_empty
        let st = Settings {
            headless: false,
            ..Settings::default()
        };
        let m = resolve_open_mode_for(true, &st, "", &no_env, Some(&always_up));
        assert!(m.headless);
        assert_eq!(m.fallback_reason, FALLBACK_DISPLAY_EMPTY);

        // 会话级 WHORL_WINDOWS_HEADFUL=0 压过残留设置，且不算回落
        let m = resolve_open_mode_for(
            true,
            &headful_st(),
            "",
            &env_of(&[("WHORL_WINDOWS_HEADFUL", "0")]),
            Some(&always_up),
        );
        assert!(m.headless && m.fallback_reason.is_empty());
        // Go：RequestedHeadless 在套用环境变量之后记录，所以这里是 true。
        assert!(m.requested_headless);
        assert_eq!(m.requested_display, "");

        // 会话级 =1 用 WHORL_DISPLAY，优先于 DISPLAY
        let env = env_of(&[
            ("WHORL_WINDOWS_HEADFUL", "1"),
            ("WHORL_DISPLAY", ":77"),
            ("DISPLAY", ":88"),
        ]);
        let m = resolve_open_mode_for(true, &headless_st(), "", &env, Some(&always_up));
        assert!(!m.headless);
        assert_eq!(m.display, ":77");
        // 没有 WHORL_DISPLAY 时用 DISPLAY
        let env = env_of(&[("WHORL_WINDOWS_HEADFUL", "1"), ("DISPLAY", ":88")]);
        let m = resolve_open_mode_for(true, &headless_st(), "", &env, Some(&always_up));
        assert!(!m.headless);
        assert_eq!(m.display, ":88");

        // 请求体 display 最高优先级
        let m = resolve_open_mode_for(
            true,
            &headless_st(),
            ":55",
            &env_of(&[("WHORL_WINDOWS_HEADFUL", "0")]),
            Some(&always_up),
        );
        assert!(!m.headless);
        assert_eq!(m.display, ":55");

        // 请求体 display 死了也回落
        let m = resolve_open_mode_for(true, &headless_st(), ":55", &no_env, Some(&always_down));
        assert!(m.headless);
        assert_eq!(m.fallback_reason, FALLBACK_DISPLAY_UNAVAILABLE);
        assert_eq!(m.requested_display, ":55");

        // nil 探针不改判（无 X 工具链的机器）
        let m = resolve_open_mode_for(true, &headful_st(), "", &no_env, None);
        assert!(!m.headless);
        assert!(m.fallback_reason.is_empty());
    }

    /// Go TestResolveOpenModeWindows：原生窗口不需要 display，不回落。
    #[test]
    fn windows_host_never_falls_back() {
        let st = Settings {
            headless: false,
            ..Settings::default()
        };
        let m = resolve_open_mode_for(false, &st, "", &no_env, Some(&always_down));
        assert!(!m.headless);
        assert!(m.fallback_reason.is_empty());

        let m = resolve_open_mode_for(false, &headful_st(), "", &no_env, Some(&always_down));
        assert!(!m.headless);
        assert!(m.fallback_reason.is_empty());

        let m = resolve_open_mode_for(false, &headless_st(), "", &no_env, Some(&always_down));
        assert!(m.headless);
    }

    #[test]
    fn host_needs_display_matches_target() {
        assert_eq!(host_needs_display(), cfg!(target_os = "linux"));
        // 默认入口与注入宿主版本一致
        let a = resolve_open_mode(&headful_st(), "", &no_env, Some(&always_down));
        let b = resolve_open_mode_for(
            host_needs_display(),
            &headful_st(),
            "",
            &no_env,
            Some(&always_down),
        );
        assert_eq!(a, b);
    }
}
