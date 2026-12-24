//! golden 逐字节比对：字体探针、四张字体表与时区偏移夹具（`testdata/inject/`）。

use std::path::PathBuf;

use whorl_inject::{
    canonical_table_js, font_probe_js, js_get_timezone_offset, monospace_table_js,
    offset_for_timezone_at, proportional_table_js, symbol_only_table_js, timezone_expectation_at,
    zone_offset_seconds,
};

fn dir() -> PathBuf {
    whorl_golden::testdata_dir(env!("CARGO_MANIFEST_DIR")).join("inject")
}

#[test]
fn font_probe_js_matches_go() {
    whorl_golden::assert_text(&dir(), "font-probe.js", &font_probe_js());
}

#[test]
fn font_tables_match_go() {
    whorl_golden::assert_text(&dir(), "table-monospace.js", &monospace_table_js());
    whorl_golden::assert_text(&dir(), "table-proportional.js", &proportional_table_js());
    whorl_golden::assert_text(&dir(), "table-symbol.js", &symbol_only_table_js());
    whorl_golden::assert_text(&dir(), "table-canonical.js", &canonical_table_js());
}

const WINTER: i64 = 1_796_385_600; // 2026-12-04T12:00:00Z
const SUMMER: i64 = 1_783_166_400; // 2026-07-04T12:00:00Z

#[test]
fn timezone_table_matches_go() {
    let rows = whorl_golden::load_json(&dir(), "tz-table.json");
    for row in rows.as_array().expect("tz-table array") {
        let zone = row["zone"].as_str().unwrap_or_default();
        let winter =
            js_get_timezone_offset(zone, WINTER).unwrap_or_else(|e| panic!("{zone} winter: {e}"));
        let summer =
            js_get_timezone_offset(zone, SUMMER).unwrap_or_else(|e| panic!("{zone} summer: {e}"));
        assert_eq!(
            row["winter"].as_i64().unwrap_or(i64::MIN),
            winter,
            "{zone} winter"
        );
        assert_eq!(
            row["summer"].as_i64().unwrap_or(i64::MIN),
            summer,
            "{zone} summer"
        );
        let (_, wn) = timezone_expectation_at(zone, WINTER).expect("winter name");
        let (_, sn) = timezone_expectation_at(zone, SUMMER).expect("summer name");
        let _ = zone_offset_seconds(zone, WINTER).expect("seconds");
        let _ = offset_for_timezone_at(zone, WINTER).expect("minutes");
        assert_eq!(
            wn,
            row["winterName"].as_str().unwrap_or_default(),
            "{zone} winterName"
        );
        assert_eq!(
            sn,
            row["summerName"].as_str().unwrap_or_default(),
            "{zone} summerName"
        );
    }
}

#[test]
fn timezone_errors_match_go() {
    let rows = whorl_golden::load_json(&dir(), "tz-errors.json");
    for row in rows.as_array().expect("tz-errors array") {
        let zone = row["zone"].as_str().unwrap_or_default();
        let want = row["error"].as_str().unwrap_or_default();
        let got = offset_for_timezone_at(zone, WINTER)
            .map(|_| String::new())
            .unwrap_or_else(|e| e.to_string());
        assert_eq!(got, want, "zone {zone:?}");
    }
}
