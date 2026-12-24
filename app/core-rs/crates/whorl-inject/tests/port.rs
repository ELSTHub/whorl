//! 保留模块的移植单测：时区、Latin 字形覆盖、宿主字体枚举、fontconfig XML 校验、
//! fcshield 分配/剪枝/收敛、字体表/只读探针与 native 扩展就绪检查。

use std::collections::BTreeMap;

use whorl_inject::*;

const NOW: i64 = 1_796_385_600; // 2026-12-04T12:00:00Z

fn tempdir(tag: &str) -> String {
    let d = std::env::temp_dir().join(format!(
        "whorl-inject-{tag}-{}-{}",
        std::process::id(),
        rand_hex6()
    ));
    std::fs::create_dir_all(&d).expect("tempdir");
    d.to_string_lossy().into_owned()
}

#[test]
fn hash3_and_mix32_are_deterministic_and_separated() {
    assert_eq!(mix32(0), 0);
    assert_eq!(hash3(7, 1, 2, 3), hash3(7, 1, 2, 3));
    assert_ne!(hash3(7, 1, 2, 3), hash3(8, 1, 2, 3));
    assert_ne!(hash3(7, 1, 2, 3), hash3(7, 1, 2, 4));
    let a = rand_hex6();
    assert_eq!(a.len(), 12);
    assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
}

#[test]
fn font_tables_and_probe_js_are_well_formed() {
    let mono = monospace_table_js();
    let prop = proportional_table_js();
    let sym = symbol_only_table_js();
    let canon = canonical_table_js();
    assert!(mono.contains("'courier new':1"));
    assert!(prop.contains("'arial':1"));
    assert!(sym.contains("'marlett':1"));
    assert!(canon.contains("'arial':0"));
    let probe = font_probe_js();
    assert!(!probe.contains("@@NXTABLE_"));
    assert_eq!(lower_ascii("AbC中"), "abc中");
    assert!(validate_fontconfig_xml(&fc_render_xml("/tmp/cache", &[], &[])).is_ok());
}

#[test]
fn timezone_offset_table() {
    // 固定到冬季：北半球标准时；南半球/热带时区不受影响。
    let at = NOW;
    for (tz, want) in [
        ("Asia/Shanghai", -480),
        ("Asia/Tokyo", -540),
        ("America/New_York", 300),
        ("America/Los_Angeles", 480),
        ("Europe/Berlin", -60),
        ("UTC", 0),
        ("Asia/Bangkok", -420),
        ("Asia/Jakarta", -420),
        ("Asia/Ho_Chi_Minh", -420),
        ("Asia/Riyadh", -180),
        ("Africa/Cairo", -120),
        ("Asia/Kathmandu", -345),
        ("Asia/Kolkata", -330),
        ("America/St_Johns", 210),
        ("Pacific/Kiritimati", -840),
    ] {
        let got = offset_for_timezone_at(tz, at).unwrap_or_else(|e| panic!("{tz} 应能解析: {e}"));
        assert_eq!(got, want, "{tz}");
    }
}

#[test]
fn timezone_invalid_errors() {
    for tz in ["Mars/Olympus", "", "Not/AZone", "GMT+99"] {
        assert!(offset_for_timezone_at(tz, NOW).is_err(), "{tz:?} 应报错");
    }
    assert!(validate_timezone("Mars/Olympus").is_err());
    assert!(validate_timezone("Asia/Bangkok").is_ok());
}

#[test]
fn timezone_sign_convention() {
    let sec = zone_offset_seconds("Asia/Shanghai", NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sec, 28800);
    let min = js_get_timezone_offset("Asia/Shanghai", NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(min, -480);
    assert_eq!(min, -(sec / 60));
}

#[test]
fn timezone_bounds_exact() {
    let at = NOW;
    for (tz, want) in [
        ("Asia/Bangkok", -420),
        ("Pacific/Kiritimati", -840),
        ("America/St_Johns", 210),
        ("Asia/Kathmandu", -345),
    ] {
        assert_eq!(
            js_get_timezone_offset(tz, at).unwrap_or_else(|e| panic!("{tz}: {e}")),
            want
        );
    }
    assert_eq!(
        js_get_timezone_offset("Australia/Sydney", at).unwrap_or(0),
        -660
    );
    assert_eq!(
        js_get_timezone_offset("America/New_York", at).unwrap_or(0),
        300
    );
    let jul = 1_783_166_400; // 2026-07-04T12:00:00Z
    assert_eq!(
        js_get_timezone_offset("America/New_York", jul).unwrap_or(0),
        240
    );
}

#[test]
fn timezone_expectation_independent() {
    let (min, _name) =
        timezone_expectation_at("Asia/Bangkok", NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(min, -420);
    assert!(timezone_expectation_at("Mars/Olympus", NOW).is_err());
}

struct FontFixture {
    kind: &'static str,
    candidates: &'static [&'static str],
    want_latin: bool,
    want_mono: bool,
}

fn font_fixtures() -> Vec<FontFixture> {
    if cfg!(windows) {
        vec![
            FontFixture {
                kind: "比例拉丁无衬线",
                candidates: &[
                    r"C:\Windows\Fonts\arial.ttf",
                    r"C:\Windows\Fonts\tahoma.ttf",
                    r"C:\Windows\Fonts\calibri.ttf",
                ],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "比例拉丁衬线",
                candidates: &[r"C:\Windows\Fonts\times.ttf"],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "纯符号字体",
                candidates: &[
                    r"C:\Windows\Fonts\marlett.ttf",
                    r"C:\Windows\Fonts\webdings.ttf",
                    r"C:\Windows\Fonts\wingding.ttf",
                    r"C:\Windows\Fonts\symbol.ttf",
                ],
                want_latin: false,
                want_mono: false,
            },
            FontFixture {
                kind: "等宽拉丁",
                candidates: &[
                    r"C:\Windows\Fonts\consola.ttf",
                    r"C:\Windows\Fonts\cour.ttf",
                    r"C:\Windows\Fonts\lucon.ttf",
                ],
                want_latin: true,
                want_mono: true,
            },
        ]
    } else {
        vec![
            FontFixture {
                kind: "DejaVu Sans",
                candidates: &["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "Cantarell",
                candidates: &["/usr/share/fonts/opentype/cantarell/Cantarell-Regular.otf"],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "Open Sans",
                candidates: &["/usr/share/fonts/truetype/open-sans/OpenSans-Regular.ttf"],
                want_latin: true,
                want_mono: false,
            },
            FontFixture {
                kind: "Noto Music",
                candidates: &["/usr/share/fonts/truetype/noto/NotoMusic-Regular.ttf"],
                want_latin: false,
                want_mono: false,
            },
            FontFixture {
                kind: "DejaVu Sans Mono",
                candidates: &["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"],
                want_latin: true,
                want_mono: true,
            },
            FontFixture {
                kind: "Liberation Mono",
                candidates: &["/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf"],
                want_latin: true,
                want_mono: true,
            },
        ]
    }
}

#[test]
fn latin_coverage_real_fonts() {
    let mut verified = 0;
    for fx in font_fixtures() {
        let path = fx
            .candidates
            .iter()
            .find(|p| std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false));
        let Some(path) = path else {
            continue;
        };
        verified += 1;
        let (has_latin, is_mono) = latin_coverage(std::path::Path::new(path));
        assert_eq!(has_latin, fx.want_latin, "{path} latin [{}]", fx.kind);
        assert_eq!(is_mono, fx.want_mono, "{path} mono [{}]", fx.kind);
    }
    if verified == 0 {
        eprintln!("skip: 本机没有任何可用于验证的字体文件（四类全缺）");
    }
}

// ---------------------------------------------------------------------------
// fht_test.go
// ---------------------------------------------------------------------------

#[test]
fn host_font_fingerprint_smoke() {
    let (fp, fam) = host_font_fingerprint();
    let min_families = if cfg!(windows) { 10 } else { 5 };
    assert!(fam.len() >= min_families, "只解析出 {} 个族名", fam.len());
    assert!(!fp.is_empty() || fam.is_empty());
}

#[test]
fn valid_family_name_rejects_garbage() {
    for s in [
        "DejaVu Sans",
        "Noto Sans CJK SC",
        "Cantarell",
        "思源黑体",
        "Source Han Mono",
        "P052",
        "GB_SS_GB18030",
    ] {
        assert!(valid_family_name(s), "合法族名被拒: {s:?}");
    }
    for s in [
        "*Tఄ~ఄ*T© 2014",
        "",
        "2014",
        "(c) 2014 X Corp",
        "Arial,Helvetica",
        "Foo & Bar",
        "Foo<Bar",
        "Bad\0Name",
        "Bad\u{FFFD}Name",
    ] {
        assert!(!valid_family_name(s), "非法族名被放行: {s:?}");
    }
}

#[test]
fn validate_fontconfig_xml_rejects_bad_doc() {
    assert!(
        validate_fontconfig_xml("<?xml version=\"1.0\"?><fontconfig><dir>/x</dir></fontconfig>")
            .is_ok()
    );
    for bad in [
        "<fontconfig><dir>/x</dir>",
        "<fontconfig><test>a<b></test></fontconfig>",
        "<fontconfig>\0</fontconfig>",
    ] {
        assert!(
            validate_fontconfig_xml(bad).is_err(),
            "坏文档被放行: {bad:?}"
        );
    }
}

#[test]
fn prefer_regular_weight() {
    const BOLD: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf";
    const REG: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";
    const LIGHT: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Light.ttf";
    assert!(prefer_file(REG, BOLD));
    assert!(!prefer_file(BOLD, REG));
    assert!(prefer_file(BOLD, LIGHT));
}

fn sig_fixture(im: f64, w: f64, tqbf: f64, punc: f64) -> FcSig {
    FcSig { im, w, tqbf, punc }
}

fn env_sig(im: f64, w: f64, tqbf: f64, punc: f64) -> FcEnvSig {
    FcEnvSig { im, w, tqbf, punc }
}

fn probe_fixture() -> Vec<FcProbeFace> {
    let sig = sig_fixture;
    let mut faces = vec![
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/usr/share/fonts/opentype/cantarell/Cantarell-Regular.otf".into(),
            sig: sig(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Open Sans".into(),
            file: "/usr/share/fonts/truetype/open-sans/OpenSans-Regular.ttf".into(),
            sig: sig(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Source Han Mono SC".into(),
            file: "/usr/share/fonts/opentype/source-han-cjk/SourceHanMono.ttc".into(),
            sig: sig(88.045, 80.041, 240.122, 56.028),
            latin: true,
            mono: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Symbola".into(),
            file: "/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf".into(),
            sig: sig(78.867, 122.285, 173.438, 24.287),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Lohit Devanagari".into(),
            file: "/usr/share/fonts/truetype/lohit-devanagari/Lohit-Devanagari.ttf".into(),
            sig: sig(71.789, 94.805, 170.684, 27.387),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Z003".into(),
            file: "/usr/share/fonts/opentype/urw-base35/Z003-MediumItalic.otf".into(),
            sig: sig(59.040, 108.193, 141.541, 25.440),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell Bold".into(),
            file: "/usr/share/fonts/opentype/cantarell/Cantarell-Bold.otf".into(),
            sig: sig(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
    ];
    faces.shrink_to_fit();
    faces
}

fn claim_fixture() -> Vec<String> {
    [
        "Segoe UI",
        "Arial",
        "Times New Roman",
        "Courier New",
        "Calibri",
        "Cambria Math",
        "Lucida Console",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[test]
fn fc_allocate_is_injective() {
    let claims = claim_fixture();
    let (assigned, dropped) = fc_allocate(&probe_fixture(), &claims);
    assert_eq!(assigned.len() + dropped.len(), claims.len());
    let mut seen = BTreeMap::new();
    for a in &assigned {
        let k = a.sig.key();
        assert!(
            !seen.contains_key(&k),
            "签名撞车：{} 与 {} 同签名 {k}",
            seen.get(&k).unwrap_or(&a.claim),
            a.claim
        );
        seen.insert(k, a.claim.clone());
    }
    assert_eq!(assigned.len(), 6);
    assert_eq!(dropped, vec!["Lucida Console".to_string()]);
}

#[test]
fn fc_allocate_skips_zero_sig() {
    let mut probe = probe_fixture();
    probe.push(FcProbeFace {
        family: "Zero".into(),
        file: "/z.ttf".into(),
        sig: FcSig::default(),
        latin: true,
        ..Default::default()
    });
    let (assigned, _) = fc_allocate(&probe, &["Segoe UI".into(), "Arial".into()]);
    assert!(assigned.iter().all(|a| a.face != "Zero"));
}

#[test]
fn fc_render_renames_all_three_names() {
    let claims = claim_fixture();
    let (assigned, _) = fc_allocate(&probe_fixture(), &claims);
    let doc = fc_render_xml("/cache", &assigned, &[]);
    assert!(doc.contains("<edit name=\"family\" mode=\"assign\" binding=\"same\">"));
    assert!(doc.contains("<edit name=\"fullname\" mode=\"assign\" binding=\"same\">"));
    assert!(doc.contains("<edit name=\"postscriptname\" mode=\"assign\" binding=\"same\">"));
    for a in &assigned {
        assert!(doc.contains(&format!(
            "<test name=\"family\"><string>{}</string></test>",
            a.face
        )));
        assert_eq!(
            doc.matches(&format!("<string>{}</string></edit>", a.claim))
                .count(),
            3
        );
    }
}

#[test]
fn fc_render_never_includes_system_fonts_conf() {
    let doc = fc_render_xml("/cache", &[], &[]);
    assert!(!doc.contains("/etc/fonts/fonts.conf"));
    assert!(doc.contains("<include ignore_missing=\"yes\">/etc/fonts/conf.d</include>"));
    assert!(doc.contains("<dir>/usr/share/fonts</dir>"));
}

#[test]
fn fc_reject_never_eats_kept_face() {
    let claims = claim_fixture();
    let (assigned, _) = fc_allocate(&probe_fixture(), &claims);
    let probe = mark_kept(&probe_fixture(), &assigned);
    let all_files: Vec<String> = probe.iter().map(|f| f.file.clone()).collect();
    let rejects = fc_reject_paths(&probe, &all_files);
    for a in &assigned {
        assert!(
            !rejects.contains(&a.file),
            "被分配的文件进了 reject: {}",
            a.file
        );
    }
    assert!(
        rejects.contains(&"/usr/share/fonts/opentype/cantarell/Cantarell-Bold.otf".to_string())
    );
}

#[test]
fn fc_shuffle_varies_by_seed() {
    let a = fc_shuffle(&probe_fixture(), 1);
    let b = fc_shuffle(&probe_fixture(), 19);
    let fa: Vec<&str> = a.iter().map(|f| f.family.as_str()).collect();
    let fb: Vec<&str> = b.iter().map(|f| f.family.as_str()).collect();
    assert_ne!(fa, fb);
    assert_eq!(
        fc_shuffle(&probe_fixture(), 1)
            .iter()
            .map(|f| f.family.clone())
            .collect::<Vec<_>>(),
        a.iter().map(|f| f.family.clone()).collect::<Vec<_>>()
    );
}

#[test]
fn fc_shuffle_is_deterministic() {
    let probe = probe_fixture();
    let a = fc_shuffle(&probe, 7);
    let b = fc_shuffle(&probe, 7);
    assert_eq!(a.len(), b.len(), "同 seed 两次打乱的元素个数不同");
    for i in 0..a.len() {
        assert_eq!(
            a[i].family, b[i].family,
            "同 seed 两次打乱不同：{} vs {}",
            a[i].family, b[i].family
        );
    }
}

/// reject 与分配同源：一个 .ttc 里只要有一个字面被领走，整份文件都不能进 rejectfont
/// （reject 按**文件**生效，会把领走的那个一起杀掉）。
#[test]
fn fc_reject_is_file_level() {
    let ttc = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc";
    let probe = vec![
        FcProbeFace {
            family: "Noto Sans CJK SC".into(),
            file: ttc.into(),
            sig: sig_fixture(83.173, 105.361, 182.137, 26.616),
            latin: true,
            kept: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Noto Sans CJK JP".into(),
            file: ttc.into(),
            sig: sig_fixture(83.174, 105.362, 182.138, 26.617),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Noto Sans CJK KR".into(),
            file: ttc.into(),
            sig: sig_fixture(83.175, 105.363, 182.139, 26.618),
            latin: true,
            ..Default::default()
        },
    ];
    let rejects = fc_reject_paths(&probe, &[ttc.to_string()]);
    for r in &rejects {
        assert_ne!(
            r, ttc,
            "reject 了包含已领走字面的文件：reject 按文件生效，会把领走的那个一起杀掉"
        );
    }
}

/// reject 必须遍历**全部**文件：同族多字重住在不同文件里，只探到 Regular 时，
/// 其余兄弟文件也必须进 reject（否则 creepjs 依旧读得到 `DejaVu Sans`）。
#[test]
fn fc_reject_covers_unprobed_siblings() {
    let mut probe = vec![FcProbeFace {
        family: "DejaVu Sans".into(),
        file: "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
        sig: sig_fixture(86.8, 118.6, 200.0, 30.0),
        latin: true,
        ..Default::default()
    }];
    let all = vec![
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".to_string(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".to_string(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf".to_string(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".to_string(),
    ];
    let rejects = fc_reject_paths(&probe, &all);
    assert_eq!(
        rejects.len(),
        4,
        "应 reject 全部 4 个 dejavu 文件（未领走），实际 {}: {rejects:?}",
        rejects.len()
    );
    // 领走一个之后，那个文件必须留下。
    probe[0].kept = true;
    let rejects = fc_reject_paths(&probe, &all);
    assert_eq!(
        rejects.len(),
        3,
        "领走 1 个后应剩 3 个 reject，实际 {}: {rejects:?}",
        rejects.len()
    );
    for r in &rejects {
        assert_ne!(
            r, "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "领走的文件被 reject 了"
        );
    }
}

#[test]
fn fc_claim_families_per_os() {
    assert_eq!(fc_claim_families("windows").len(), 36);
    assert_eq!(fc_claim_families("macos").len(), 25);
    assert!(fc_claim_families("linux").is_empty());
    assert_eq!(fc_claim_families("windows")[0], "Segoe UI");
}

#[test]
fn fc_allocate_depends_on_seed() {
    let claims = claim_fixture();
    let a1 = fc_allocate(&fc_shuffle(&probe_fixture(), 1), &claims).0;
    let a19 = fc_allocate(&fc_shuffle(&probe_fixture(), 19), &claims).0;
    assert_ne!(a1, a19, "不同 seed 应给出不同映射");
}

#[test]
fn write_fc_shield_no_probe() {
    let dir = tempdir("wx-noprobe");
    let r = write_fc_shield(&dir, "windows", 1, &[], &[]).expect("ok");
    assert!(r.is_none());
    assert!(
        write_fc_shield(&dir, "linux", 1, &probe_fixture(), &[])
            .expect("ok")
            .is_none()
    );
}

#[test]
fn write_fc_shield_end_to_end() {
    let dir = tempdir("e2e");
    let probe = probe_fixture();
    let all_files: Vec<String> = probe.iter().map(|f| f.file.clone()).collect();
    let sh = write_fc_shield(&dir, "windows", 7, &probe, &all_files)
        .expect("ok")
        .expect("some");
    assert!(std::path::Path::new(&sh.conf_path).is_file());
    assert!(sh.conf_path.ends_with(FC_SHIELD_FILE_NAME));
    assert!(sh.cache_dir.ends_with(FC_CACHE_DIR_NAME));
    assert!(std::path::Path::new(&sh.cache_dir).is_dir());
    assert_eq!(sh.pool, 7);
    assert!(!sh.assigned.is_empty());
    // 互异签名（端到端也守住这条）。
    let mut seen_sig = std::collections::BTreeSet::new();
    for a in &sh.assigned {
        assert!(
            seen_sig.insert(a.sig.key()),
            "端到端出现撞车：{}",
            a.sig.key()
        );
    }
    // 等宽声称族（Courier New / Lucida Console）只能拿等宽字面；只有一个等宽面 → 其余进 dropped。
    assert!(sh.dropped.contains(&"Lucida Console".to_string()));
    assert_eq!(sh.assigned.len() + sh.dropped.len(), 36);
    // Source Han Mono 的文件命中回退锚点（sourcehanmono）→ 被钉成 Reserved、不可分配；
    // 唯一的等宽面因此不可用，等宽声称族（Courier New / Lucida Console）全部进 dropped。
    assert!(sh.dropped.contains(&"Courier New".to_string()));
    assert!(sh.assigned.iter().any(|a| a.claim == "Segoe UI"));
    let _ = &sh;
    assert!(sh.assigned.iter().any(|a| a.claim == "Segoe UI"));
    let doc = std::fs::read_to_string(&sh.conf_path).expect("read");
    assert!(validate_fontconfig_xml(&doc).is_ok());
    assert!(doc.contains("Cantarell"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fc_drop_fallback_sig_removes_matching() {
    let probe = probe_fixture();
    let fb = sig_fixture(59.040, 108.193, 141.541, 25.440); // Z003 的签名
    let (kept, dropped) = fc_drop_fallback_sig(&probe, fb);
    assert_eq!(dropped, 1);
    assert!(kept.iter().all(|f| f.family != "Z003"));
    let (same, n) = fc_drop_fallback_sig(&probe, FcSig::default());
    assert_eq!(n, 0);
    assert_eq!(same.len(), probe.len());
}

fn env_by(rows: &[(&str, FcEnvSig)]) -> BTreeMap<String, FcEnvSig> {
    rows.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

#[test]
fn fc_prune_reassigns_first() {
    let bad = sig_fixture(59.040, 108.193, 141.541, 25.440);
    let probe = vec![
        FcProbeFace {
            family: "GB_ST_SUPER".into(),
            file: "/usr/share/fonts/truetype/fonts-gb/a.ttf".into(),
            sig: bad,
            latin: true,
            kept: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/usr/share/fonts/opentype/cantarell/Cantarell-Regular.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Open Sans".into(),
            file: "/usr/share/fonts/truetype/open-sans/OpenSans-Regular.ttf".into(),
            sig: sig_fixture(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_ST_SUPER".into(),
        file: probe[0].file.clone(),
        sig: bad,
    }];
    let absent = env_sig(392.766, 629.297, 971.508, 118.969);
    let env = FcEnvMeasure {
        present: true,
        absent,
        by_name: env_by(&[
            ("Times New Roman", absent),
            ("Cantarell", env_sig(412.111, 640.0, 988.5, 121.4)),
            ("Open Sans", env_sig(418.9, 651.2, 1002.4, 123.1)),
        ]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: 1 });
    assert!(
        res.pruned.is_empty(),
        "有可用替身时不该移除声称族：{:?}",
        res.pruned
    );
    assert_eq!(res.reassigned, vec!["Times New Roman".to_string()]);
    assert_eq!(res.assigned.len(), 1);
    assert_ne!(res.assigned[0].face, "GB_ST_SUPER");
    // 候选池里第一个可用的是 Cantarell（同签名的 Cantarell Bold 不在本 probe 里）。
    assert_eq!(res.assigned[0].face, "Cantarell");
    assert_eq!(res.assigned[0].file, probe[1].file);
}

#[test]
fn fc_prune_drops_when_no_spare() {
    let bad = sig_fixture(59.040, 108.193, 141.541, 25.440);
    let probe = vec![FcProbeFace {
        family: "GB_ST_SUPER".into(),
        file: "/a.ttf".into(),
        sig: bad,
        latin: true,
        kept: true,
        ..Default::default()
    }];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_ST_SUPER".into(),
        file: "/a.ttf".into(),
        sig: bad,
    }];
    let absent = env_sig(392.766, 629.297, 971.508, 118.969);
    let env = FcEnvMeasure {
        present: true,
        absent,
        by_name: env_by(&[("Times New Roman", absent), ("GB_ST_SUPER", absent)]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: -1 });
    assert_eq!(res.pruned, vec!["Times New Roman".to_string()]);
    assert!(res.assigned.is_empty());
}

#[test]
fn fc_prune_keeps_floor_instead_of_shrinking_forever() {
    let bad = sig_fixture(59.040, 108.193, 141.541, 25.440);
    let probe = vec![FcProbeFace {
        family: "GB_ST_SUPER".into(),
        file: "/a.ttf".into(),
        sig: bad,
        latin: true,
        kept: true,
        ..Default::default()
    }];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_ST_SUPER".into(),
        file: "/a.ttf".into(),
        sig: bad,
    }];
    let absent = env_sig(392.766, 629.297, 971.508, 118.969);
    let env = FcEnvMeasure {
        present: true,
        absent,
        by_name: env_by(&[("Times New Roman", absent), ("GB_ST_SUPER", absent)]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: 20 });
    assert_eq!(res.assigned.len(), 1, "低于下限时应保留原样");
    assert!(res.pruned.is_empty(), "保留下限时不该报告已剔除");
    assert!(res.floor_backoff);
    assert_eq!(res.kept, 1);
}

#[test]
fn fc_prune_exempts_symbol_claims() {
    let bad = sig_fixture(59.040, 108.193, 141.541, 25.440);
    let probe = vec![FcProbeFace {
        family: "Noto Sans Lydian".into(),
        file: "/b.ttf".into(),
        sig: bad,
        latin: false,
        kept: true,
        ..Default::default()
    }];
    let assigned = vec![FcAssign {
        claim: "Segoe UI Emoji".into(),
        face: "Noto Sans Lydian".into(),
        file: "/b.ttf".into(),
        sig: bad,
    }];
    let absent = env_sig(396.0, 360.0, 1080.0, 252.0);
    let env = FcEnvMeasure {
        present: true,
        absent,
        by_name: env_by(&[("Segoe UI Emoji", absent), ("Noto Sans Lydian", absent)]),
    };
    let res = fc_prune_by_env_absent(&assigned, &probe, &env, FcEnvPruneOption { floor: 1 });
    assert_eq!(res.assigned.len(), 1);
    assert!(res.pruned.is_empty());
}

#[test]
fn fc_prune_no_baseline_is_noop() {
    let assigned = vec![FcAssign {
        claim: "Arial".into(),
        face: "C059".into(),
        file: "/c.otf".into(),
        sig: sig_fixture(1.0, 2.0, 3.0, 4.0),
    }];
    let res = fc_prune_by_env_absent(
        &assigned,
        &[],
        &FcEnvMeasure::default(),
        FcEnvPruneOption::default(),
    );
    assert_eq!(res.assigned.len(), 1);
    assert!(res.pruned.is_empty());
    assert_eq!(res.kept, 1);
}

#[test]
fn fc_env_probe_page_uses_72px_no_suffix() {
    let page = fc_env_probe_page(&["Times New Roman".to_string()]);
    for want in ["'72px \"'+f+'\"'", FC_ABSENT_PROBE_NAME, "iiiiimmmmmm"] {
        assert!(page.contains(want), "环境内测量页缺少 {want:?}");
    }
    assert!(
        !page.contains("\", monospace") && !page.contains("\", sans-serif"),
        "测量页带了后备后缀"
    );
    assert_eq!(FC_ABSENT_PROBE_NAME, "__nx_absent_font__");
}

#[test]
fn fc_env_with_single_key() {
    let base: Vec<String> = ["LANG=zh_CN", "PATH=/usr/bin", "FONTCONFIG_FILE=/host.conf"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let got = fc_env_with(
        &base,
        &[
            "LANG=ja-JP".to_string(),
            "FONTCONFIG_FILE=/env.conf".to_string(),
        ],
    );
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    for e in &got {
        *n.entry(e.split('=').next().unwrap_or("").to_string())
            .or_default() += 1;
    }
    for (k, c) in &n {
        assert_eq!(*c, 1, "{k} 出现 {c} 次: {got:?}");
    }
    for want in ["LANG=ja-JP", "FONTCONFIG_FILE=/env.conf", "PATH=/usr/bin"] {
        assert!(got.iter().any(|e| e == want), "缺少 {want:?}: {got:?}");
    }
    // 上一轮的扩展用例：overrides 自身同名只留最后一条。
    let got2 = fc_env_with(
        &base,
        &[
            "FOO=1".to_string(),
            "FOO=2".to_string(),
            "BAR=3".to_string(),
        ],
    );
    assert_eq!(got2.iter().filter(|e| e.starts_with("FOO=")).count(), 1);
    assert!(got2.contains(&"FOO=2".to_string()));
}

#[test]
fn fc_metric_clusters_groups_same_width_cluster_sizes() {
    let gb = sig_fixture(65.461, 104.883, 161.918, 19.828);
    let probe = vec![
        FcProbeFace {
            family: "GB_SS_GB18030".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "GB_SS_GB18030_Extended".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "国标宋体".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
    ];
    let cl = fc_metric_clusters(&probe);
    assert_eq!(
        cl.get(&gb.key()).map(Vec::len),
        Some(3),
        "同度量的三个字面必须在同一簇"
    );
    assert_eq!(cl.len(), 2);
}

fn table_matcher(conf: &str, name: &str) -> Option<FcResolveFace> {
    let _ = conf;
    let gb = |fam: &str, file: &str| {
        Some(FcResolveFace {
            family: fam.into(),
            file: file.into(),
        })
    };
    match name {
        FC_ABSENT_PROBE_NAME | "sans-serif" | "serif" | "monospace" => gb(
            "GB_SS_GB18030",
            "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf",
        ),
        "Times New Roman" => gb(
            "Times New Roman",
            "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf",
        ),
        _ => None,
    }
}

#[test]
fn fc_converge_reserves_whole_cluster() {
    let gb = sig_fixture(65.461, 104.883, 161.918, 19.828);
    let probe = vec![
        FcProbeFace {
            family: "GB_SS_GB18030".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "GB_SS_GB18030_Extended".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "国标宋体".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Wordmark".into(),
            file: "/w.ttf".into(),
            sig: sig_fixture(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_SS_GB18030_Extended".into(),
        file: probe[1].file.clone(),
        sig: gb,
    }];
    let dir = tempdir("whole");
    let res = fc_converge_by_class(
        &dir,
        &dir,
        &["Times New Roman".to_string()],
        &probe,
        &assigned,
        &[],
        3,
        table_matcher,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        res.landing, "Cantarell",
        "落点应是扫描顺序第一（/c.otf → Cantarell）"
    );
    for want in ["GB_SS_GB18030", "GB_SS_GB18030_Extended", "国标宋体"] {
        assert!(
            res.reserved.iter().any(|r| r == want),
            "同度量的 {want} 必须被排除，实际 {:?}",
            res.reserved
        );
    }
    assert_eq!(res.assigned.len(), 1, "应换到替身并保住声称面");
    assert_ne!(
        res.assigned[0].sig.key(),
        gb.key(),
        "换到的字面仍在同度量簇里"
    );
    assert_eq!(res.reassigned, vec!["Times New Roman".to_string()]);
    assert!(res.pruned.is_empty());
}

#[test]
fn fc_converge_drops_when_no_spare_left() {
    let gb = sig_fixture(65.461, 104.883, 161.918, 19.828);
    let probe = vec![
        FcProbeFace {
            family: "GB_SS_GB18030".into(),
            file: "/g.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "GB_SS_GB18030_Extended".into(),
            file: "/g2.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_SS_GB18030_Extended".into(),
        file: "/g2.ttf".into(),
        sig: gb,
    }];
    fn no_spare_matcher(_conf: &str, name: &str) -> Option<FcResolveFace> {
        match name {
            FC_ABSENT_PROBE_NAME | "sans-serif" | "serif" | "monospace" => Some(FcResolveFace {
                family: "GB_SS_GB18030".into(),
                file: "/g.ttf".into(),
            }),
            "Times New Roman" => Some(FcResolveFace {
                family: "Times New Roman".into(),
                file: "/g2.ttf".into(),
            }),
            _ => None,
        }
    }
    let dir = tempdir("nospare");
    let res = fc_converge_by_class(
        &dir,
        &dir,
        &["Times New Roman".to_string()],
        &probe,
        &assigned,
        &[],
        3,
        no_spare_matcher,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        res.pruned,
        vec!["Times New Roman".to_string()],
        "没有替身时应移除而不是放回同宽族"
    );
    assert!(
        res.assigned.iter().all(|a| a.sig.key() != gb.key()),
        "被排除簇里的字面不许再被分配"
    );
}

fn clean_matcher(_conf: &str, name: &str) -> Option<FcResolveFace> {
    let c = || {
        Some(FcResolveFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
        })
    };
    match name {
        FC_ABSENT_PROBE_NAME | "sans-serif" | "serif" | "monospace" => c(),
        "Arial" => Some(FcResolveFace {
            family: "Arial".into(),
            file: "/w.ttf".into(),
        }),
        _ => None,
    }
}

#[test]
fn fc_converge_stops_when_clean() {
    let probe = vec![
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Wordmark".into(),
            file: "/w.ttf".into(),
            sig: sig_fixture(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Arial".into(),
        face: "Wordmark".into(),
        file: "/w.ttf".into(),
        sig: probe[1].sig,
    }];
    let dir = tempdir("clean2");
    let res = fc_converge_by_class(
        &dir,
        &dir,
        &["Arial".to_string()],
        &probe,
        &assigned,
        &[],
        3,
        clean_matcher,
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(res.ok, "干净配置应当收敛");
    assert!(res.converged);
    assert!(res.reassigned.is_empty() && res.pruned.is_empty());
    assert_eq!(res.reserved, vec!["Cantarell".to_string()]);
    assert_eq!(res.assigned, assigned);
}

#[test]
fn fc_class_key_varies_with_inputs() {
    let probe = probe_fixture();
    let claims = claim_fixture();
    let k1 = fc_class_key("windows", &claims, &probe);
    assert_eq!(k1, fc_class_key("windows", &claims, &probe));
    assert_ne!(k1, fc_class_key("macos", &claims, &probe));
    assert_eq!(k1.len(), 64);
    let mut p2 = probe.clone();
    p2[0].sig.im += 0.01;
    assert_ne!(k1, fc_class_key("windows", &claims, &p2));
    let mut p3 = probe.clone();
    p3[0].latin = false;
    assert_ne!(k1, fc_class_key("windows", &claims, &p3));
}

#[test]
fn fc_class_cache_round_trip() {
    let dir = tempdir("cache");
    let (probe, assigned) = converge_probe_and_assign();
    let claims = vec!["Times New Roman".to_string()];
    let conv = fc_converge_by_class(
        &dir,
        &dir,
        &claims,
        &probe,
        &assigned,
        &[],
        3,
        table_matcher,
    );
    let key = fc_class_key("windows", &claims, &probe);
    write_fc_class_cache(&dir, &key, &conv);
    let got = read_fc_class_cache(&dir, &key).expect("hit");
    assert_eq!(got, conv);
    assert!(read_fc_class_cache(&dir, "other-key").is_none());
    assert!(read_fc_class_cache("", &key).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn inject_ext_ready_rejects_broken() {
    assert!(!inject_ext_ready(""));
    let dir = tempdir("broken");
    assert!(!inject_ext_ready(&dir));
    std::fs::write(std::path::Path::new(&dir).join("manifest.json"), "not json").expect("w");
    assert!(!inject_ext_ready(&dir));
    std::fs::write(
        std::path::Path::new(&dir).join("manifest.json"),
        "{\"manifest_version\":2,\"content_scripts\":[{}]}",
    )
    .expect("w");
    assert!(!inject_ext_ready(&dir));
    std::fs::write(
        std::path::Path::new(&dir).join("manifest.json"),
        INJECT_EXT_MANIFEST,
    )
    .expect("w");
    assert!(!inject_ext_ready(&dir), "缺 inject.js 不算就绪");
    std::fs::write(std::path::Path::new(&dir).join("inject.js"), "").expect("w");
    assert!(!inject_ext_ready(&dir), "空 inject.js 不算就绪");
    std::fs::write(std::path::Path::new(&dir).join("inject.js"), "x").expect("w");
    assert!(inject_ext_ready(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

fn converge_probe_and_assign() -> (Vec<FcProbeFace>, Vec<FcAssign>) {
    let gb = sig_fixture(65.461, 104.883, 161.918, 19.828);
    let probe = vec![
        FcProbeFace {
            family: "GB_SS_GB18030".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "GB_SS_GB18030_Extended".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_SUPER_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "国标宋体".into(),
            file: "/usr/share/fonts/fonts-gb/GB_ST_GB18030.ttf".into(),
            sig: gb,
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Cantarell".into(),
            file: "/c.otf".into(),
            sig: sig_fixture(79.033, 121.921, 178.297, 25.428),
            latin: true,
            ..Default::default()
        },
        FcProbeFace {
            family: "Wordmark".into(),
            file: "/w.ttf".into(),
            sig: sig_fixture(81.803, 110.801, 185.232, 28.922),
            latin: true,
            ..Default::default()
        },
    ];
    let assigned = vec![FcAssign {
        claim: "Times New Roman".into(),
        face: "GB_SS_GB18030_Extended".into(),
        file: probe[1].file.clone(),
        sig: gb,
    }];
    (probe, assigned)
}
