//! 页面补丁标记的探测表达式（Go `markerprobe.go`）。
//! 标记名随会话随机；按形状发现是兜底，hint 来自脚本文本。

pub use whorl_cdp::{MARKER_DISCOVERY_JS, applied_probe_js, js_string, marker_hint_of};

/// 读取标记对象上的字段（找不到返回 null）。
#[must_use]
pub fn marker_field_js(hint: &str, field: &str) -> String {
    let head = if hint.is_empty() {
        format!("(function(){{var n={MARKER_DISCOVERY_JS};var v=n?window[n]:null;")
    } else {
        format!("(function(){{var v=window[{}];", js_string(hint))
    };
    format!(
        "{head}if(!v)return null;try{{return v[{}]}}catch(e){{return null}}}})()",
        js_string(field)
    )
}

/// `window[<标记>]` 的 JS 表达式；空 hint 按形状发现。
#[must_use]
pub fn marker_access_expr(hint: &str) -> String {
    if !hint.is_empty() {
        return format!("window[{}]", js_string(hint));
    }
    format!("(function(){{var n={MARKER_DISCOVERY_JS};return n?window[n]:undefined}})()")
}

/// 启动参数里是否带了注入扩展目录（Go `extDirInArgs`）。
#[must_use]
pub fn ext_dir_in_args(args: &[String]) -> bool {
    args.iter().any(|a| {
        a.strip_prefix("--load-extension=")
            .is_some_and(|v| v.contains(crate::DIR_INJECT_EXT))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_probe_shapes() {
        assert_eq!(
            marker_access_expr("_nx0123456789ab"),
            "window['_nx0123456789ab']"
        );
        assert!(marker_access_expr("").contains(MARKER_DISCOVERY_JS));
        assert!(marker_field_js("h", "applied").contains("'applied'"));
        assert_eq!(marker_hint_of(""), "");
        assert_eq!(
            marker_hint_of("\"markerKey\":\"_nx0123456789ab\""),
            "_nx0123456789ab"
        );
        assert!(ext_dir_in_args(&[
            "--load-extension=/p/whorl-inject-ext".into()
        ]));
        assert!(!ext_dir_in_args(&["--load-extension=/p/other".into()]));
    }
}
