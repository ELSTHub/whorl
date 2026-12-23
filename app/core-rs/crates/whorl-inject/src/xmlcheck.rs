//! 最小 XML 良构性检查（Go `validateFontconfigXML`）：确认整份文档可被解析。
//!
//! fontconfig 的失败是全有全无的：缺一个闭合标签就退回宿主默认配置。所以落盘前真解析：
//! 声明 / DOCTYPE / 注释 / 元素 / 属性 / 文本与实体、NUL 字节、单根、标签配对。

use crate::error::XmlError;

fn err(msg: impl Into<String>) -> XmlError {
    XmlError(msg.into())
}

/// `validateFontconfigXML(doc)`。
///
/// # Errors
/// 文档不合法时返回描述文本。
pub fn validate_fontconfig_xml(doc: &str) -> Result<(), XmlError> {
    let b = doc.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<String> = Vec::new();
    let mut root_seen = false;
    while i < b.len() {
        if b[i] == 0 {
            return Err(err("XML syntax error: illegal character code NUL"));
        }
        if b[i] != b'<' {
            if b[i] == b'&' {
                let semi = doc[i..]
                    .find(';')
                    .ok_or_else(|| err("XML syntax error: invalid entity"))?;
                if semi == 0 || semi > 12 {
                    return Err(err("XML syntax error: invalid entity"));
                }
                i += semi + 1;
                continue;
            }
            if stack.is_empty() && !b[i].is_ascii_whitespace() {
                return Err(err("XML syntax error: text outside root element"));
            }
            i += 1;
            continue;
        }
        if doc[i..].starts_with("<!--") {
            let end = doc[i + 4..]
                .find("-->")
                .ok_or_else(|| err("XML syntax error: unclosed comment"))?;
            i += 4 + end + 3;
            continue;
        }
        if doc[i..].starts_with("<?") {
            let end = doc[i + 2..]
                .find("?>")
                .ok_or_else(|| err("XML syntax error: unclosed processing instruction"))?;
            i += 2 + end + 2;
            continue;
        }
        if doc[i..].starts_with("<!DOCTYPE") {
            let end = doc[i..]
                .find('>')
                .ok_or_else(|| err("XML syntax error: unclosed DOCTYPE"))?;
            i += end + 1;
            continue;
        }
        if doc[i..].starts_with("</") {
            let end = doc[i + 2..]
                .find('>')
                .ok_or_else(|| err("XML syntax error: unclosed end tag"))?;
            let name = doc[i + 2..i + 2 + end].trim().to_string();
            match stack.pop() {
                Some(open) if open == name => {}
                _ => {
                    return Err(err(format!(
                        "XML syntax error: unexpected end element </{name}>"
                    )));
                }
            }
            i += 2 + end + 1;
            continue;
        }
        if stack.is_empty() {
            if root_seen {
                return Err(err("XML syntax error: multiple root elements"));
            }
            root_seen = true;
        }
        let end = find_tag_end(doc, i + 1)?;
        let inner = &doc[i + 1..end];
        let self_close = inner.ends_with('/');
        let body = inner.trim_end_matches('/');
        let name_end = body.find(char::is_whitespace).unwrap_or(body.len());
        let name = &body[..name_end];
        if name.is_empty()
            || !name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        {
            return Err(err("XML syntax error: invalid element name"));
        }
        check_attrs(&body[name_end..])?;
        if !self_close {
            stack.push(name.to_string());
        }
        i = end + 1;
    }
    if let Some(open) = stack.last() {
        return Err(err(format!(
            "XML syntax error: unexpected EOF, missing </{open}>"
        )));
    }
    Ok(())
}

fn find_tag_end(doc: &str, from: usize) -> Result<usize, XmlError> {
    let b = doc.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = from;
    while i < b.len() {
        let c = b[i];
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => {
                if c == b'"' || c == b'\'' {
                    quote = Some(c);
                } else if c == b'>' {
                    return Ok(i);
                } else if c == b'<' {
                    return Err(err("XML syntax error: unexpected < in tag"));
                }
            }
        }
        i += 1;
    }
    Err(err("XML syntax error: unclosed start tag"))
}

fn check_attrs(s: &str) -> Result<(), XmlError> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' {
            i += 1;
        }
        if i == start {
            return Err(err("XML syntax error: invalid attribute"));
        }
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            return Err(err("XML syntax error: attribute missing value"));
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || (b[i] != b'"' && b[i] != b'\'') {
            return Err(err("XML syntax error: attribute value must be quoted"));
        }
        let q = b[i];
        i += 1;
        while i < b.len() && b[i] != q {
            if b[i] == b'<' {
                return Err(err("XML syntax error: < in attribute value"));
            }
            i += 1;
        }
        if i >= b.len() {
            return Err(err("XML syntax error: unterminated attribute value"));
        }
        i += 1;
    }
    Ok(())
}
