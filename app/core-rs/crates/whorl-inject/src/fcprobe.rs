//! 探测宿主真实字面的宽度签名与缓存（Go `fcprobe.go` 的可脱离浏览器的部分）。
//!
//! 浏览器实测（`probeViaBrowser` / `FcMeasureEnv` 的起进程部分）需要内核可执行文件与
//! 45 s 超时控制；本 crate 不引异步运行时，起进程部分只做「无超时直跑」的最小实现，
//! 失败一律返回空（与 Go 的取舍一致：探测失败只让上层退回宿主默认字体栈）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::fcglyph::latin_coverage;
use crate::fcshield::fc_drop_fallback_sig;
use crate::fcshield::{
    FC_ABSENT_PROBE_NAME, FC_FALLBACK_PROBE_NAME, FC_PROBE_STRINGS, FcEnvMeasure, FcEnvSig,
    FcProbeFace, FcSig, HOST_FACES_VERSION,
};
use crate::gofmt;

/// 探测页返回的单条原始读数。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FcRawProbe {
    /// `im`。
    #[serde(default)]
    pub im: f64,
    /// `w`。
    #[serde(default)]
    pub w: f64,
    /// `tqbf`。
    #[serde(default)]
    pub tqbf: f64,
    /// `punc`。
    #[serde(default)]
    pub punc: f64,
    /// `i`。
    #[serde(default)]
    pub i: f64,
    /// `m`。
    #[serde(default)]
    pub m: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CacheDoc {
    #[serde(default)]
    version: i64,
    #[serde(default)]
    fingerprint: String,
    #[serde(default)]
    faces: Vec<FcProbeFace>,
}

/// `fcProbePage(fams)`：宿主探测页（12px、带 fallback 基准名）。
#[must_use]
pub fn fc_probe_page(fams: &[String]) -> String {
    let mut with_base: Vec<String> = fams.to_vec();
    with_base.push(FC_FALLBACK_PROBE_NAME.to_string());
    let mut b = String::new();
    b.push('[');
    for (i, f) in with_base.iter().enumerate() {
        if i > 0 {
            b.push(',');
        }
        gofmt::write_string(&mut b, f);
    }
    b.push(']');
    format!(
        "<!doctype html><html><body><pre id=\"o\">p</pre><script>\nvar F={b};\nvar c=document.createElement(\"canvas\").getContext(\"2d\");var o={{}};\nF.forEach(function(f){{c.font=\"12px '\"+f+\"'\";\n o[f]={{im:+c.measureText(\"{}\").width.toFixed(3),\n       w:+c.measureText(\"{}\").width.toFixed(3),\n       tqbf:+c.measureText(\"{}\").width.toFixed(3),\n       punc:+c.measureText(\"{}\").width.toFixed(3),\n       i:+c.measureText(\"i\").width.toFixed(3),\n       m:+c.measureText(\"m\").width.toFixed(3)}};}});\ndocument.getElementById(\"o\").textContent=JSON.stringify(o);\n</script></body></html>",
        FC_PROBE_STRINGS[0], FC_PROBE_STRINGS[1], FC_PROBE_STRINGS[2], FC_PROBE_STRINGS[3]
    )
}

/// `fcEnvProbePage(names)`：环境内测量页（72px、无后备后缀、含不存在族名）。
#[must_use]
pub fn fc_env_probe_page(names: &[String]) -> String {
    let mut list: Vec<String> = names.to_vec();
    list.push(FC_ABSENT_PROBE_NAME.to_string());
    let mut seen: Vec<&str> = Vec::new();
    let mut uniq: Vec<&str> = Vec::new();
    for n in &list {
        if n.is_empty() || seen.contains(&n.as_str()) {
            continue;
        }
        seen.push(n.as_str());
        uniq.push(n.as_str());
    }
    let mut b = String::new();
    b.push('[');
    for (i, s) in uniq.iter().enumerate() {
        if i > 0 {
            b.push(',');
        }
        gofmt::write_string(&mut b, s);
    }
    b.push(']');
    format!(
        "<!doctype html><html><body><pre id=\"o\">p</pre><script>\nvar F={b};\nvar c=document.createElement(\"canvas\").getContext(\"2d\");var o={{}};\nF.forEach(function(f){{\n c.font='72px \"'+f+'\"';\n o[f]={{im:+c.measureText(\"{}\").width,\n       w:+c.measureText(\"{}\").width,\n       tqbf:+c.measureText(\"{}\").width,\n       punc:+c.measureText(\"{}\").width}};\n}});\ndocument.getElementById(\"o\").textContent=JSON.stringify(o);\n</script></body></html>",
        FC_PROBE_STRINGS[0], FC_PROBE_STRINGS[1], FC_PROBE_STRINGS[2], FC_PROBE_STRINGS[3]
    )
}

/// `parseProbeDOM(dom)`：从 `<pre id="o">…</pre>` 读回原始读数；失败返回空表。
#[must_use]
pub fn parse_probe_dom(dom: &str) -> BTreeMap<String, FcRawProbe> {
    const MARKER: &str = "<pre id=\"o\">";
    let Some(i) = dom.find(MARKER) else {
        return BTreeMap::new();
    };
    let rest = &dom[i + MARKER.len()..];
    let Some(j) = rest.find("</pre>") else {
        return BTreeMap::new();
    };
    serde_json::from_str::<BTreeMap<String, FcRawProbe>>(&rest[..j]).unwrap_or_default()
}

/// `classifyProbe(raw, famFiles)`：原始读数 → 带结构标签的字面清单（族名升序）。
#[must_use]
pub fn classify_probe(
    raw: &BTreeMap<String, FcRawProbe>,
    fam_files: &BTreeMap<String, String>,
) -> Vec<FcProbeFace> {
    let mut faces = Vec::with_capacity(raw.len());
    for (fam, p) in raw {
        if fam == FC_FALLBACK_PROBE_NAME {
            continue;
        }
        let Some(file) = fam_files.get(fam) else {
            continue;
        };
        let sig = FcSig {
            im: p.im,
            w: p.w,
            tqbf: p.tqbf,
            punc: p.punc,
        };
        if sig.is_zero() {
            continue;
        }
        let (has_latin, is_mono) = latin_coverage(std::path::Path::new(file));
        faces.push(FcProbeFace {
            family: fam.clone(),
            file: file.clone(),
            sig,
            latin: has_latin,
            mono: is_mono,
            kept: false,
            reserved: false,
        });
    }
    faces.sort_by(|a, b| a.family.cmp(&b.family));
    faces
}

/// `readHostFacesCache(path, fingerprint)`：版本 / 指纹不符或空表一律 miss。
#[must_use]
pub fn read_host_faces_cache(path: &str, fingerprint: &str) -> Option<Vec<FcProbeFace>> {
    let b = std::fs::read(path).ok()?;
    let doc: CacheDoc = serde_json::from_slice(&b).ok()?;
    if doc.version != HOST_FACES_VERSION || doc.fingerprint != fingerprint || doc.faces.is_empty() {
        return None;
    }
    Some(doc.faces)
}

/// `writeHostFacesCache(path, fingerprint, faces)`：先写 `.tmp` 再 rename（失败静默）。
pub fn write_host_faces_cache(path: &str, fingerprint: &str, faces: &[FcProbeFace]) {
    let doc = CacheDoc {
        version: HOST_FACES_VERSION,
        fingerprint: fingerprint.to_string(),
        faces: faces.to_vec(),
    };
    let Ok(mut b) = serde_json::to_vec(&doc) else {
        return;
    };
    // 与 Go 的键序不同（serde 按字段声明序：version/fingerprint/faces，与 struct 一致）。
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, &b).is_err() {
        return;
    }
    let _ = std::fs::rename(&tmp, path);
    b.clear();
}

/// `fcEnvWith(base, overrides)`：同名键以 overrides 为准且只留一行（overrides 自身也先去重）。
#[must_use]
pub fn fc_env_with(base: &[String], overrides: &[String]) -> Vec<String> {
    let mut overrides: Vec<String> = overrides.to_vec();
    let mut dropped: Vec<String> = Vec::new();
    let mut i = overrides.len();
    while i > 0 {
        i -= 1;
        let e = &overrides[i];
        let Some(j) = e.find('=') else {
            continue;
        };
        if j == 0 {
            continue;
        }
        let key = &e[..j];
        if dropped.iter().any(|k| k == key) {
            overrides.remove(i);
            continue;
        }
        dropped.push(key.to_string());
    }
    let drop_keys: Vec<&str> = overrides
        .iter()
        .filter_map(|e| e.find('=').filter(|j| *j > 0).map(|j| &e[..j]))
        .collect();
    let mut out: Vec<String> = Vec::new();
    for e in base {
        let k = match e.find('=') {
            Some(j) => &e[..j],
            None => e.as_str(),
        };
        if drop_keys.contains(&k) {
            continue;
        }
        out.push(e.clone());
    }
    out.extend(overrides);
    out
}

/// `scrubbedProbeEnv` 的过滤部分：去掉 `FONTCONFIG_FILE` / `FONTCONFIG_PATH` / `XDG_CACHE_HOME`。
#[must_use]
pub fn scrubbed_probe_env(env: impl IntoIterator<Item = String>) -> Vec<String> {
    const DROP: [&str; 3] = ["FONTCONFIG_FILE", "FONTCONFIG_PATH", "XDG_CACHE_HOME"];
    env.into_iter()
        .filter(|e| {
            let k = match e.find('=') {
                Some(j) => &e[..j],
                None => e.as_str(),
            };
            !DROP.contains(&k)
        })
        .collect()
}

/// `FcMeasureEnv` 的结果组装（纯函数部分）：从探测 DOM 得到 `FcEnvMeasure`。
#[must_use]
pub fn env_measure_from_dom(dom: &str) -> FcEnvMeasure {
    let raw = parse_probe_dom(dom);
    if raw.is_empty() {
        return FcEnvMeasure::default();
    }
    let Some(base) = raw.get(FC_ABSENT_PROBE_NAME) else {
        return FcEnvMeasure::default();
    };
    let mut m = FcEnvMeasure {
        present: true,
        absent: FcEnvSig {
            im: base.im,
            w: base.w,
            tqbf: base.tqbf,
            punc: base.punc,
        },
        by_name: BTreeMap::new(),
    };
    for (fam, p) in &raw {
        if fam == FC_ABSENT_PROBE_NAME {
            continue;
        }
        m.by_name.insert(
            fam.clone(),
            FcEnvSig {
                im: p.im,
                w: p.w,
                tqbf: p.tqbf,
                punc: p.punc,
            },
        );
    }
    m
}

/// `probeViaBrowser` 的后处理（纯函数部分）：原始 DOM → 字面清单（丢 fallback 签名）。
#[must_use]
pub fn probe_faces_from_dom(dom: &str, fam_files: &BTreeMap<String, String>) -> Vec<FcProbeFace> {
    let got = parse_probe_dom(dom);
    if got.is_empty() {
        return Vec::new();
    }
    let faces = classify_probe(&got, fam_files);
    if faces.is_empty() {
        return Vec::new();
    }
    if let Some(base) = got.get(FC_FALLBACK_PROBE_NAME) {
        let fb_sig = FcSig {
            im: base.im,
            w: base.w,
            tqbf: base.tqbf,
            punc: base.punc,
        };
        let (kept, _) = fc_drop_fallback_sig(&faces, fb_sig);
        return kept;
    }
    faces
}

/// 运行内核 headless 拿 `--dump-dom` 输出（无超时；失败返回 `None`）。
fn run_dump_dom(kernel_path: &str, args: &[String], env: &[String]) -> Option<String> {
    let out = std::process::Command::new(kernel_path)
        .args(args)
        .env_clear()
        .envs(env.iter().map(|e| {
            let (k, v) = e.split_once('=').unwrap_or((e.as_str(), ""));
            (k, v)
        }))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `FcHostFaces(kernelPath, stateDir)`：带磁盘缓存的宿主字面探测。
///
/// `kernel_path` / `state_dir` 为空或宿主没有字体时返回空。
#[must_use]
pub fn fc_host_faces(kernel_path: &str, state_dir: &str) -> Vec<FcProbeFace> {
    if kernel_path.is_empty() || state_dir.is_empty() {
        return Vec::new();
    }
    let (fingerprint, fam_files) = crate::fchost::host_font_fingerprint();
    if fam_files.is_empty() {
        return Vec::new();
    }
    let cache_path = std::path::Path::new(state_dir).join(crate::fcshield::HOST_FACES_CACHE_FILE);
    let cache_path_s = cache_path.to_string_lossy().into_owned();
    if let Some(faces) = read_host_faces_cache(&cache_path_s, &fingerprint) {
        return faces;
    }
    let faces = probe_via_browser(kernel_path, &fam_files);
    if faces.is_empty() {
        return Vec::new();
    }
    write_host_faces_cache(&cache_path_s, &fingerprint, &faces);
    faces
}

/// `probeViaBrowser`：起 headless 内核跑宿主探测页（无超时；失败返回空）。
#[must_use]
pub fn probe_via_browser(
    kernel_path: &str,
    fam_files: &BTreeMap<String, String>,
) -> Vec<FcProbeFace> {
    let _guard = probe_lock();
    let fams: Vec<String> = fam_files.keys().cloned().collect();
    let page = fc_probe_page(&fams);
    let tmp = std::env::temp_dir().join(format!(
        "whorlfc-{}-{}",
        std::process::id(),
        crate::hash::rand_hex6()
    ));
    if std::fs::create_dir_all(&tmp).is_err() {
        return Vec::new();
    }
    let html = tmp.join("p.html");
    let result = if std::fs::write(&html, page.as_bytes()).is_ok() {
        let args = vec![
            "--headless=new".to_string(),
            "--no-sandbox".to_string(),
            "--disable-gpu".to_string(),
            format!("--user-data-dir={}", tmp.join("ud").display()),
            "--virtual-time-budget=8000".to_string(),
            "--dump-dom".to_string(),
            format!("file://{}", html.display()),
        ];
        let env = scrubbed_probe_env(std::env::vars().map(|(k, v)| format!("{k}={v}")));
        run_dump_dom(kernel_path, &args, &env)
            .map(|dom| probe_faces_from_dom(&dom, fam_files))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// `FcMeasureEnv(kernelPath, confPath, env, extraArgs, names)`：在同源环境里量基线。
#[must_use]
pub fn fc_measure_env(
    kernel_path: &str,
    conf_path: &str,
    env: &[String],
    extra_args: &[String],
    names: &[String],
) -> FcEnvMeasure {
    let _guard = probe_lock();
    if kernel_path.is_empty() || conf_path.is_empty() || names.is_empty() {
        return FcEnvMeasure::default();
    }
    let tmp = std::env::temp_dir().join(format!(
        "whorlfcenv-{}-{}",
        std::process::id(),
        crate::hash::rand_hex6()
    ));
    if std::fs::create_dir_all(&tmp).is_err() {
        return FcEnvMeasure::default();
    }
    let html = tmp.join("e.html");
    let result = if std::fs::write(&html, fc_env_probe_page(names).as_bytes()).is_ok() {
        let mut args = vec![
            "--headless=new".to_string(),
            "--no-sandbox".to_string(),
            "--disable-gpu".to_string(),
            format!("--user-data-dir={}", tmp.join("ud").display()),
            "--virtual-time-budget=8000".to_string(),
        ];
        args.extend(extra_args.iter().cloned());
        args.push("--dump-dom".to_string());
        args.push(format!("file://{}", html.display()));
        let base = scrubbed_probe_env(std::env::vars().map(|(k, v)| format!("{k}={v}")));
        let mut overrides: Vec<String> = env.to_vec();
        overrides.push(format!("FONTCONFIG_FILE={conf_path}"));
        overrides.push("FONTCONFIG_PATH=/etc/fonts".to_string());
        let merged = fc_env_with(&base, &overrides);
        run_dump_dom(kernel_path, &args, &merged)
            .map(|dom| env_measure_from_dom(&dom))
            .unwrap_or_default()
    } else {
        FcEnvMeasure::default()
    };
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// `probeMu` 的对应物：宿主探测与环境测量串行化（Go 用 `sync.Mutex`）。
static PROBE_MU: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn probe_lock() -> std::sync::MutexGuard<'static, ()> {
    PROBE_MU.lock().unwrap_or_else(|e| e.into_inner())
}
