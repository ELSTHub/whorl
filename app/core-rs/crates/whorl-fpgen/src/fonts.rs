//! 字体列表抽样与族名去重（Go `fonts.go`）。

use crate::rng::Rng;
use crate::tables::{FONTS_LINUX, FONTS_MAC, FONTS_WIN};

fn fonts_for_os(os_type: &str) -> &'static [&'static str] {
    match os_type {
        "macos" => FONTS_MAC,
        "linux" => FONTS_LINUX,
        _ => FONTS_WIN,
    }
}

fn core_fonts_for_os(os_type: &str) -> &'static [&'static str] {
    match os_type {
        "macos" => &[
            "Arial",
            "Helvetica",
            "Helvetica Neue",
            "Menlo",
            "Monaco",
            "Times New Roman",
            "Courier New",
            "Georgia",
            "Verdana",
            "PingFang SC",
        ],
        "linux" => &[
            "DejaVu Sans",
            "DejaVu Serif",
            "DejaVu Sans Mono",
            "Liberation Sans",
            "Liberation Serif",
            "Liberation Mono",
            "Noto Sans",
            "Noto Color Emoji",
            "Ubuntu",
        ],
        _ => &[
            "Arial",
            "Arial Black",
            "Calibri",
            "Cambria",
            "Consolas",
            "Courier New",
            "Georgia",
            "Impact",
            "Segoe UI",
            "Tahoma",
            "Times New Roman",
            "Trebuchet MS",
            "Verdana",
            "Microsoft YaHei",
            "宋体",
        ],
    }
}

fn contains_str(ss: &[&str], s: &str) -> bool {
    ss.contains(&s)
}

/// 给出一份环境的字体列表：核心集必留 + 从长尾里抽 75%，排序后返回。
/// `random=false` 返回完整表。
#[must_use]
pub fn fonts_for(os_type: &str, seed: i64, random: bool) -> Vec<String> {
    let all = fonts_for_os(os_type);
    if !random {
        return all.iter().map(|s| (*s).to_string()).collect();
    }
    let core = core_fonts_for_os(os_type);
    let tail: Vec<&str> = all
        .iter()
        .copied()
        .filter(|f| !contains_str(core, f))
        .collect();
    let mut rg = Rng::new(seed, 0xF0A7);
    let mut keep = tail.len() * 3 / 4;
    if keep < 1 && !tail.is_empty() {
        keep = 1;
    }
    let mut picked: Vec<&str> = tail.clone();
    let mut i = 0;
    while i < keep && i < picked.len() {
        let j = i + rg.intn(picked.len() - i);
        picked.swap(i, j);
        i += 1;
    }
    let mut out: Vec<String> = core.iter().map(|s| (*s).to_string()).collect();
    out.extend(picked[..keep].iter().map(|s| (*s).to_string()));
    // Go sort.Strings：按 UTF-8 字节序，Rust 的 String Ord 一致。
    out.sort();
    out
}

/// 从字体名列表里抽出可用于 CSS font-family 的族名（去重、保序）。
#[must_use]
pub fn font_families_for(fonts: &[String]) -> Vec<String> {
    let mut seen: Vec<&str> = Vec::with_capacity(fonts.len());
    let mut out: Vec<String> = Vec::with_capacity(fonts.len());
    for f in fonts {
        if f.is_empty() || seen.contains(&f.as_str()) {
            continue;
        }
        seen.push(f.as_str());
        out.push(f.clone());
    }
    out
}
