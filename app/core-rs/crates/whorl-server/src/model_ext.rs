//! 切换点：server 依赖的 model / store / fpgen / consistency / kernel 能力集中在这里。
//!
//! 各 crate 已由同事交付，这里只做转发（不再有本地桩）。保持单点是为了第二轮换实现时
//! 只改这个文件。

pub use whorl_consistency::{
    AlignResult, AuditContext, AuditFinding, AuditSeverity, ConsistencyAuditReport, HighRiskPreset,
    Summary, align, apply_high_risk_windows_preset, audit_window, summarize,
};
pub use whorl_kernel::{expected_physical, expected_physical_from_expected, window_size};
