//! 指纹辅助 crate：主线 native 零 CDP 握手扩展、Linux fontconfig 字体屏蔽（fcshield）、字体只读探针与时区工具。
//!
//! 所有指纹维度由内核 C++ 原生 persona（aliasmode-chromium）提供；
//! 本 crate 不再生成任何 JS monkey-patch 脚本。大段只读探针 JS 原样存放在 `templates/`。

pub mod error;
pub mod extinject;
pub mod fcglyph;
pub mod fchost;
pub mod fcprobe;
pub mod fcshield;
pub mod fcwrite;
pub mod gofmt;
pub mod hash;
pub mod render;
pub mod timezone;
pub mod xmlcheck;

mod control_ext;

pub use control_ext::write_native_control_extension;
pub use error::{InjectError, XmlError};
pub use extinject::{
    DIR_INJECT_EXT, INJECT_BRIDGE_NATIVE_TEMPLATE, INJECT_EXT_CONTROL_MANIFEST,
    INJECT_EXT_MANIFEST, INJECT_SW_NATIVE_JS, NATIVE_INJECT_JS, NATIVE_READY_PROBE_JS,
    inject_ext_ready, remove_inject_extension, write_native_extension,
    write_native_handshake_extension,
};
pub use fcglyph::{latin_coverage, latin_coverage_bytes};
pub use fchost::{
    collect_font_files_in, decode_utf16_be, decode_utf32_be, default_fc_scan_dirs,
    families_in_collection, families_in_file, families_in_sfnt, fc_host_files,
    host_font_fingerprint, host_font_fingerprint_in, host_font_fingerprint_of, is_regular_weight,
    prefer_file, valid_family_name,
};
pub use fcprobe::{
    FcRawProbe, classify_probe, env_measure_from_dom, fc_env_probe_page, fc_env_with,
    fc_host_faces, fc_measure_env, fc_probe_page, parse_probe_dom, probe_faces_from_dom,
    probe_via_browser, read_host_faces_cache, scrubbed_probe_env, write_host_faces_cache,
};
pub use fcshield::{
    FC_ABSENT_PROBE_NAME, FC_CACHE_DIR_NAME, FC_CLASS_CACHE_FILE_NAME, FC_CLASS_CACHE_VERSION,
    FC_FALLBACK_PROBE_NAME, FC_PROBE_STRINGS, FC_PRUNE_LOW_CLAIM_FLOOR, FC_SHIELD_FILE_NAME,
    FcAssign, FcClassResult, FcEnvMeasure, FcEnvPruneOption, FcEnvSig, FcMatchFn, FcProbeFace,
    FcPruneResult, FcResolveFace, FcShield, FcSig, HOST_FACES_CACHE_FILE, HOST_FACES_VERSION,
    fc_allocate, fc_claim_env_names, fc_claim_families, fc_claim_is_mono, fc_class_key,
    fc_converge_by_class, fc_default_font_claims, fc_drop_fallback_sig, fc_fallback_anchor_path,
    fc_foreign_path, fc_landing_by_scan_order, fc_match_resolve, fc_metric_clusters,
    fc_pick_landing_face, fc_prune_by_env_absent, fc_reject_paths, fc_rejects_with_landing,
    fc_render_xml, fc_shield_xml, fc_shuffle, is_symbol_claim, mark_kept, mark_reserved,
    mark_reserved_class, reorder_by_claims, xml_escape,
};
pub use fcwrite::{
    FcEnvContext, read_fc_class_cache, write_fc_class_cache, write_fc_shield,
    write_fc_shield_with_env,
};
pub use hash::{hash3, mix32, rand_hex6};
pub use render::{
    CANONICAL_ORDER, FONT_PROBE_TEMPLATE, MONOSPACE_FAMILIES, PROPORTIONAL_FAMILIES,
    SYMBOL_ONLY_FAMILIES, canonical_table_js, font_probe_js, font_table_js, lower_ascii,
    monospace_table_js, proportional_table_js, symbol_only_table_js,
};
pub use timezone::{
    js_get_timezone_offset, must_offset_for_timezone, offset_for_timezone, offset_for_timezone_at,
    timezone_expectation, timezone_expectation_at, validate_timezone, zone_offset_seconds,
};
pub use xmlcheck::validate_fontconfig_xml;
