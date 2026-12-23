//! Go `fmt` 动词的最小复刻（Validate 的错误文案必须与 Go 逐字一致）。

/// Go `%q`（`strconv.Quote`）：双引号、转义引号/反斜杠/控制字符，可打印的非 ASCII 原样保留。
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            // 本表里的字符串（locale / 字体名 / 时区）全是可打印字符，原样保留。
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Go `%v` 作用于 `[]string`：`[a b c]`；空/nil 为 `[]`。
pub(crate) fn v_strs(ss: &[String]) -> String {
    format!("[{}]", ss.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_matches_go() {
        assert_eq!(quote("en-US"), "\"en-US\"");
        assert_eq!(quote("宋体"), "\"宋体\"");
        assert_eq!(quote("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }

    #[test]
    fn v_strs_matches_go() {
        assert_eq!(v_strs(&[]), "[]");
        assert_eq!(v_strs(&["en-US".into(), "es-US".into()]), "[en-US es-US]");
    }
}
