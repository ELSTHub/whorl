//! Windows `VS_VERSION_INFO`（`RT_VERSION`）资源字节级解析与文本替换。
//!
//! 结构定义：`wLength(u16) | wValueLength(u16) | wType(u16) | szKey(UTF-16LE NUL) | pad4 | value | pad4 | children`。
//! String 节点（`wType == 1`）的 `wValueLength` 单位是 UTF-16 字符数（含终止 NUL），
//! 其余节点的 `wValueLength` 单位是字节数（例如 `VS_FIXEDFILEINFO` 为 52）。

/// 根据 PE 品牌策略改写 `VS_VERSION_INFO` 中的字符串键值；返回 `(新字节, 替换处数)`。
///
/// 键值映射规则：
/// - `CompanyName`、`LegalTrademarks`、`LegalCopyright`：`AliasMode` → `brand_name`（保留其余版权文字）
/// - `ProductName`、`FileDescription`、`ProductVersion`：保留版本号，将 `AliasMode Chromium` / `Chromium` → `brand_name`；
///   `FileDescription` 为空或等于 `Chromium` 时直接设为 `brand_name`（Windows 防火墙弹窗标题读此字段）。
pub fn rewrite_version_strings(raw: &[u8], brand_name: &str, from_full: &str) -> (Vec<u8>, usize) {
    if brand_name.trim().is_empty() || raw.len() < 6 {
        return (raw.to_vec(), 0);
    }
    let mut count = 0usize;
    let Some(out) = rewrite_node(raw, brand_name, from_full, 0, &mut count) else {
        return (raw.to_vec(), 0);
    };
    if out.len() > u16::MAX as usize {
        return (raw.to_vec(), 0);
    }
    (out, count)
}

fn pad4(len: usize) -> usize {
    (4 - (len % 4)) % 4
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn read_key(data: &[u8], start: usize, limit: usize) -> Option<(String, usize)> {
    let mut pos = start;
    let mut u16s = Vec::new();
    while pos + 2 <= limit {
        let u = read_u16(data, pos)?;
        pos += 2;
        if u == 0 {
            return Some((String::from_utf16(&u16s).ok()?, pos));
        }
        u16s.push(u);
    }
    None
}

fn map_value(key: &str, value: &str, brand: &str, from_full: &str) -> String {
    match key {
        "CompanyName" => value.replace("AliasMode", brand).replace("Chromium", brand),
        "LegalCopyright" | "LegalTrademarks" => value.replace("AliasMode", brand),
        "ProductName" | "FileDescription" => {
            let replaced = value
                .replace(from_full, brand)
                .replace("AliasMode", brand)
                .replace("Chromium", brand);
            let collapsed = replaced.trim();
            if collapsed.is_empty() || collapsed == format!("{brand} {brand}") {
                return brand.to_string();
            }
            // Avoid "Whorl Whorl" duplicates from "AliasMode Chromium" partial overlaps.
            collapsed.replace(&format!("{brand} {brand}"), brand)
        }
        _ => value.to_string(),
    }
}

fn rewrite_node(
    data: &[u8],
    brand: &str,
    from_full: &str,
    depth: usize,
    count: &mut usize,
) -> Option<Vec<u8>> {
    if depth > 8 || data.len() < 6 {
        return None;
    }
    let w_length = usize::from(read_u16(data, 0)?);
    let w_value_len = usize::from(read_u16(data, 2)?);
    let w_type = read_u16(data, 4)?;
    if w_length < 6 || w_length > data.len() {
        return None;
    }
    let node = &data[..w_length];
    let (key, after_key) = read_key(node, 6, w_length)?;
    let value_offset = after_key + pad4(after_key);
    let value_bytes_len = if w_type == 1 {
        w_value_len * 2
    } else {
        w_value_len
    };
    if value_offset > w_length || value_offset + value_bytes_len > w_length {
        return None;
    }

    let mut out = Vec::with_capacity(w_length);
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&read_u16(node, 2)?.to_le_bytes());
    out.extend_from_slice(&w_type.to_le_bytes());
    for u in key.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&[0, 0]);
    while out.len() % 4 != 0 {
        out.push(0);
    }

    let value_bytes = &node[value_offset..value_offset + value_bytes_len];
    let mut new_value_bytes = value_bytes.to_vec();
    let mut new_value_len_field = w_value_len as u16;

    if w_type == 1 && value_bytes_len >= 2 {
        let units: Vec<u16> = value_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        if let Ok(text) = String::from_utf16(trim_nul(&units)) {
            let new_text = map_value(&key, &text, brand, from_full);
            if new_text != text {
                *count += 1;
                let mut encoded: Vec<u16> = new_text.encode_utf16().collect();
                encoded.push(0);
                new_value_len_field = u16::try_from(encoded.len()).unwrap_or(w_value_len as u16);
                new_value_bytes.clear();
                for u in encoded {
                    new_value_bytes.extend_from_slice(&u.to_le_bytes());
                }
            }
        }
    }
    out[2..4].copy_from_slice(&new_value_len_field.to_le_bytes());
    out.extend_from_slice(&new_value_bytes);
    while out.len() % 4 != 0 {
        out.push(0);
    }

    // Children begin at offset relative to node start aligned to 4
    let mut child_off = value_offset + value_bytes_len;
    child_off += pad4(child_off);
    while child_off + 6 <= w_length {
        let child_len = usize::from(read_u16(node, child_off)?);
        if child_len == 0 {
            break;
        }
        if child_off + child_len > w_length {
            return None;
        }
        let child = rewrite_node(
            &node[child_off..child_off + child_len],
            brand,
            from_full,
            depth + 1,
            count,
        )?;
        out.extend_from_slice(&child);
        let next_off = child_off + child_len + pad4(child_off + child_len);
        child_off = next_off;
    }

    let total = u16::try_from(out.len()).ok()?;
    out[0..2].copy_from_slice(&total.to_le_bytes());
    Some(out)
}

fn trim_nul(units: &[u16]) -> &[u16] {
    let mut end = units.len();
    while end > 0 && units[end - 1] == 0 {
        end -= 1;
    }
    &units[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_node(
        key: &str,
        value: &[u8],
        w_type: u16,
        value_units: u16,
        children: Vec<Vec<u8>>,
    ) -> Vec<u8> {
        let mut out = vec![0, 0];
        out.extend_from_slice(&value_units.to_le_bytes());
        out.extend_from_slice(&w_type.to_le_bytes());
        for u in key.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(value);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        for c in children {
            out.extend_from_slice(&c);
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
        let total = out.len() as u16;
        out[0..2].copy_from_slice(&total.to_le_bytes());
        out
    }

    fn str_node(key: &str, val: &str) -> Vec<u8> {
        let mut b: Vec<u8> = val.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        b.extend_from_slice(&[0, 0]);
        build_node(key, &b, 1, (val.encode_utf16().count() + 1) as u16, vec![])
    }

    fn get_key_bytes(node: &[u8], target: &str) -> Option<String> {
        let (_, after_key) = read_key(node, 6, node.len())?;
        let mut voff = after_key + pad4(after_key);
        let w_len = usize::from(read_u16(node, 0)?);
        let w_vlen = usize::from(read_u16(node, 2)?);
        let w_type = read_u16(node, 4)?;
        let vbytes = if w_type == 1 { w_vlen * 2 } else { w_vlen };
        if voff + vbytes > w_len {
            return None;
        }
        if node[6..after_key - 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect::<Vec<u16>>()
            .eq(&target.encode_utf16().collect::<Vec<u16>>())
            && target != "VS_VERSION_INFO"
        {
            let units: Vec<u16> = node[voff..voff + vbytes]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            return String::from_utf16(trim_nul(&units)).ok();
        }
        voff += vbytes;
        voff += pad4(voff);
        while voff + 6 <= w_len {
            let clen = usize::from(read_u16(node, voff)?);
            if clen < 6 || voff + clen > w_len {
                break;
            }
            if let Some(found) = get_key_bytes(&node[voff..voff + clen], target) {
                return Some(found);
            }
            voff += clen + pad4(clen);
        }
        None
    }

    #[test]
    fn rewrites_company_product_and_description() {
        let strings = vec![
            str_node("CompanyName", "AliasMode"),
            str_node("FileDescription", "Chromium"),
            str_node("ProductName", "AliasMode Chromium"),
            str_node("LegalCopyright", "Copyright (C) 2026 AliasMode"),
            str_node("OriginalFilename", "chrome.exe"),
        ];
        let st = build_node("040904b0", &[], 1, 0, strings);
        let root = build_node("VS_VERSION_INFO", &[0; 52], 0, 52, vec![st]);
        let (out, n) = rewrite_version_strings(&root, "Whorl", "AliasMode Chromium");
        assert!(n >= 3, "expected replacements, got {n}");
        assert_eq!(out.len(), usize::from(u16::from_le_bytes([out[0], out[1]])));
        assert_eq!(get_key_bytes(&out, "CompanyName").as_deref(), Some("Whorl"));
        assert_eq!(
            get_key_bytes(&out, "FileDescription").as_deref(),
            Some("Whorl")
        );
        assert_eq!(get_key_bytes(&out, "ProductName").as_deref(), Some("Whorl"));
        assert_eq!(
            get_key_bytes(&out, "LegalCopyright").as_deref(),
            Some("Copyright (C) 2026 Whorl")
        );
        assert_eq!(
            get_key_bytes(&out, "OriginalFilename").as_deref(),
            Some("chrome.exe")
        );
    }

    #[test]
    fn preserves_version_numbers() {
        let node = str_node("FileVersion", "159.0.8154.34");
        let (out, n) = rewrite_version_strings(&node, "Whorl", "AliasMode Chromium");
        assert_eq!(n, 0);
        assert_eq!(out, node);
    }
}
