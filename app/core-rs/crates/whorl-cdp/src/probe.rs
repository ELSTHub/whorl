//! "这一页到底有没有我们的补丁"的判定表达式。Go 侧是 markerprobe.go。
//!
//! 标记名每次构建随机（`_nx<12 hex>`，见 whorl-inject），所以探测只能按形状发现；
//! 带_hint_ 时直接读属性，读不到再按形状发现一次。生成的 JS 字符串与 Go 逐字节一致。

/// Go：`markerDiscoveryJS`
pub const MARKER_DISCOVERY_JS: &str = "(function(){try{var ks=Object.getOwnPropertyNames(window);for(var i=0;i<ks.length;i++){var n=ks[i];if(!/^_nx[0-9a-f]{12}$/.test(n))continue;var v=window[n];if(v&&typeof v==='object')return n;}}catch(e){}return ''})()";

/// Go：`appliedProbeJS(hint)` — 返回"本页是否已打补丁"的布尔表达式。
///
/// hint 为空时纯按形状找；非空时直接读 hint，读不到再按形状发现一次。
#[must_use]
pub fn applied_probe_js(hint: &str) -> String {
    if hint.is_empty() {
        return format!(
            "(function(){{try{{var n={MARKER_DISCOVERY_JS};return !!(n&&window[n]&&window[n].applied===true);}}catch(e){{return false}}}})()"
        );
    }
    format!(
        "(function(){{try{{var v=window[{}];if(v&&v.applied===true)return true;var n={MARKER_DISCOVERY_JS};if(n){{var w=window[n];return !!(w&&w.applied===true);}}}}catch(e){{}}return false}})()",
        js_string(hint)
    )
}

/// Go：`jsString` — 把字符串变成安全的 JS 单引号字面量。
#[must_use]
pub fn js_string(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len() + 2);
    out.push(b'\'');
    for c in s.bytes() {
        match c {
            b'\'' | b'\\' => {
                out.push(b'\\');
                out.push(c);
            }
            b'\n' => {
                out.push(b'\\');
                out.push(b'n');
            }
            b'\r' => {
                out.push(b'\\');
                out.push(b'r');
            }
            0..=0x1f => {}
            _ => out.push(c),
        }
    }
    out.push(b'\'');
    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_string_escapes_like_go() {
        assert_eq!(js_string("a'b"), r"'a\'b'");
        assert_eq!(js_string("a\\b"), r"'a\\b'");
        assert_eq!(js_string("a\nb\rc\u{1}d"), r"'a\nb\rcd'");
        assert_eq!(js_string("a中文b"), "'a中文b'");
    }

    #[test]
    fn probe_with_hint_mentions_hint() {
        let js = applied_probe_js("_nx0123456789ab");
        assert!(js.starts_with("(function(){try{var v=window['_nx0123456789ab'];"));
        assert!(js.contains(MARKER_DISCOVERY_JS));
    }
}
