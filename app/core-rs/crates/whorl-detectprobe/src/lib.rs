//! 检测探针：对运行中的环境做指纹读回与一致性探测。
//!
//! 与注入层完全独立：探针 JS（`probe.js`）、最小 CDP 客户端、runtime.json 读取
//! 都在本 crate 内自写，不依赖注入 / 指纹生成 / 启动器，避免用被检对象自己的
//! 实现给它打分。Go 参照：`app/core/internal/detectprobe` 与 `app/core/cmd/detectprobe`。

#![forbid(unsafe_code)]

pub mod cdp;
pub mod cli;
pub mod consistency;
pub mod probe;
pub mod report;
pub mod run;
pub mod runtime;
pub mod sites;
pub mod sites_cli;
pub mod tls_probe;

pub use cdp::{CdpError, Client, ClientError};
pub use consistency::{
    BrandVersion, CrossOriginSnapshot, HttpClientHints, JsUserAgentData, LocaleTimezoneInput,
    VoiceSample, WebGlSummary, WebGpuSummary, classify_gpu_vendor, evaluate_client_hints_parity,
    evaluate_cross_origin_iframe_consistency, evaluate_locale_timezone_consistency,
    evaluate_webgl_webgpu_consistency, parse_sec_ch_ua_brands, unquote_sf_string,
};
pub use probe::{Evaluator, ProbeError, probe, probe_script};
pub use report::{Item, Report, Summary, summarize};
pub use run::{DEFAULT_TIMEOUT, ProbePage, RunError, run, run_with_timeout};
pub use runtime::{ResolvePortError, resolve_port};
pub use sites::{
    DEFAULT_SITES, EXTRA_SITES, SITES, SiteDef, SiteResult, SitesError, SitesReport, all_site_defs,
    run_sites, select_sites, site_defs, site_ids,
};
pub use tls_probe::{
    ClientHelloInfo, TlsCaptureServer, evaluate_chrome_tls_consistency, parse_client_hello,
};
