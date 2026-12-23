//! 从字体文件读「有没有拉丁字形」与「是不是等宽」（Go `fcglyph.go`）。
//!
//! 判据：`Latin = 'i'(0x69) 与 'm'(0x6D) 都有字形`；`Mono = advance('i') == advance('m')`。
//! 解析失败一律 `(false, false)`：宁可当这个面不可用，也不拿不确定的面冒充拉丁族名。

fn u16be(data: &[u8], off: usize) -> u16 {
    match slice_at(data, off, 2) {
        Some(s) => u16::from_be_bytes([s[0], s[1]]),
        None => 0,
    }
}

fn u32be(data: &[u8], off: usize) -> u32 {
    match slice_at(data, off, 4) {
        Some(s) => u32::from_be_bytes([s[0], s[1], s[2], s[3]]),
        None => 0,
    }
}

fn slice_at(data: &[u8], off: usize, n: usize) -> Option<&[u8]> {
    data.get(off..off.checked_add(n)?)
}

/// `sfntTables`：表名 → 表内偏移（已从整文件换算）。
fn sfnt_tables(data: &[u8]) -> Vec<([u8; 4], usize)> {
    let num_tables = usize::from(u16be(data, 4));
    if num_tables == 0 || num_tables > 512 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        let Some(tag) = slice_at(data, rec, 4) else {
            break;
        };
        let off = u32be(data, rec + 8) as usize;
        let length = u32be(data, rec + 12) as usize;
        if off >= data.len() {
            continue;
        }
        let Some(end) = off.checked_add(length) else {
            continue;
        };
        if end > data.len() {
            continue;
        }
        out.push(([tag[0], tag[1], tag[2], tag[3]], off));
    }
    out
}

fn table(tables: &[([u8; 4], usize)], name: &[u8; 4]) -> Option<usize> {
    tables.iter().find(|(t, _)| t == name).map(|(_, o)| *o)
}

/// `latinCoverage`：返回 `(has_latin, is_mono)`。
#[must_use]
pub fn latin_coverage(path: &std::path::Path) -> (bool, bool) {
    let Ok(data) = std::fs::read(path) else {
        return (false, false);
    };
    latin_coverage_bytes(&data)
}

/// 字节版：供测试与已读入内存的字体数据使用。
#[must_use]
pub fn latin_coverage_bytes(data: &[u8]) -> (bool, bool) {
    if data.len() < 12 {
        return (false, false);
    }
    let mut data = data;
    if data.starts_with(b"ttcf") {
        // ttc：只看第一个 face。
        if data.len() < 16 {
            return (false, false);
        }
        let off = u32be(data, 12) as usize;
        if off == 0 || off >= data.len() {
            return (false, false);
        }
        data = &data[off..];
    }
    if data.len() < 12 {
        return (false, false);
    }
    let tables = sfnt_tables(data);
    let (Some(head), Some(hhea), Some(hmtx), Some(cmap_off), Some(maxp)) = (
        table(&tables, b"head"),
        table(&tables, b"hhea"),
        table(&tables, b"hmtx"),
        table(&tables, b"cmap"),
        table(&tables, b"maxp"),
    ) else {
        return (false, false);
    };
    let _ = head;
    let num_glyphs = usize::from(u16be(data, maxp + 4));
    let num_hmetrics = usize::from(u16be(data, hhea + 34));
    if num_glyphs == 0 || num_hmetrics == 0 {
        return (false, false);
    }
    let (Some(gi), Some(gm)) = (
        cmap_lookup(data, cmap_off, 0x69),
        cmap_lookup(data, cmap_off, 0x6D),
    ) else {
        return (false, false);
    };
    if gi == 0 || gm == 0 {
        return (false, false);
    }
    match (
        advance_of(data, hmtx, num_hmetrics, num_glyphs, usize::from(gi)),
        advance_of(data, hmtx, num_hmetrics, num_glyphs, usize::from(gm)),
    ) {
        (Some(ai), Some(am)) => (true, ai == am),
        _ => (true, false),
    }
}

fn cmap_lookup(data: &[u8], cmap_off: usize, code: u32) -> Option<u16> {
    if cmap_off + 4 > data.len() {
        return None;
    }
    let num_tables = usize::from(u16be(data, cmap_off + 2));
    if num_tables == 0 || num_tables > 64 {
        return None;
    }
    let mut best: Option<(usize, u16, i32)> = None;
    for i in 0..num_tables {
        let rec = cmap_off + 4 + i * 8;
        if rec + 8 > data.len() {
            break;
        }
        let platform = u16be(data, rec);
        let encoding = u16be(data, rec + 2);
        let off = cmap_off + u32be(data, rec + 4) as usize;
        if off + 2 > data.len() {
            continue;
        }
        let format = u16be(data, off);
        let pref = match (platform, encoding, format) {
            (3, 10, 12) => 4,
            (0, _, 12) => 3,
            (0, _, 4) => 2,
            (3, 1, 4) => 1,
            _ => 0,
        };
        if pref > 0 && best.is_none_or(|(_, _, bp)| pref > bp) {
            best = Some((off, format, pref));
        }
    }
    let (off, format, _) = best?;
    match format {
        4 => cmap_format4(data, off, code),
        12 => cmap_format12(data, off, code),
        _ => None,
    }
}

fn cmap_format4(data: &[u8], off: usize, code: u32) -> Option<u16> {
    if code > 0xFFFF || off + 14 > data.len() {
        return None;
    }
    let seg_count_x2 = usize::from(u16be(data, off + 6));
    if seg_count_x2 == 0 || seg_count_x2 % 2 != 0 {
        return None;
    }
    let seg_count = seg_count_x2 / 2;
    let end_base = off + 14;
    let start_base = end_base + seg_count_x2 + 2;
    let delta_base = start_base + seg_count_x2;
    let range_base = delta_base + seg_count_x2;
    if range_base + seg_count_x2 > data.len() {
        return None;
    }
    let c = u16::try_from(code).unwrap_or(0);
    for i in 0..seg_count {
        let end = u16be(data, end_base + i * 2);
        if c > end {
            continue;
        }
        let start = u16be(data, start_base + i * 2);
        if c < start {
            return None;
        }
        let delta = u16be(data, delta_base + i * 2) as i16;
        let ro = usize::from(u16be(data, range_base + i * 2));
        if ro == 0 {
            return Some(c.wrapping_add(delta as u16));
        }
        let gio = range_base + i * 2 + ro + usize::from(c - start) * 2;
        let g = u16be(data, gio);
        if gio + 2 > data.len() || g == 0 {
            return None;
        }
        return Some(g.wrapping_add(delta as u16));
    }
    None
}

fn cmap_format12(data: &[u8], off: usize, code: u32) -> Option<u16> {
    if off + 16 > data.len() {
        return None;
    }
    let n_groups = u32be(data, off + 12) as usize;
    if n_groups == 0 || n_groups > (1 << 20) {
        return None;
    }
    let base = off + 16;
    for i in 0..n_groups {
        let g = base + i * 12;
        if g + 12 > data.len() {
            return None;
        }
        let start = u32be(data, g);
        let end = u32be(data, g + 4);
        let start_glyph = u32be(data, g + 8);
        if code < start || code > end {
            continue;
        }
        let gid = start_glyph.wrapping_add(code - start);
        if gid == 0 || gid > 0xFFFF {
            return None;
        }
        return u16::try_from(gid).ok();
    }
    None
}

fn advance_of(
    data: &[u8],
    hmtx_off: usize,
    num_hmetrics: usize,
    num_glyphs: usize,
    gid: usize,
) -> Option<u16> {
    if gid >= num_glyphs {
        return None;
    }
    let idx = if gid >= num_hmetrics {
        num_hmetrics - 1
    } else {
        gid
    };
    let p = hmtx_off + idx * 4;
    if p + 2 > data.len() {
        return None;
    }
    Some(u16be(data, p))
}
