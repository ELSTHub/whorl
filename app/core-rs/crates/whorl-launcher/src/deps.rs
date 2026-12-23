//! 并行 crate 的接入点：所有对 `whorl-kernel` / `whorl-fpgen` / `whorl-proc` 的引用都从这里走。
//!
//! - `whorl-fpgen` / `whorl-kernel` 已交付：直接接真实 crate。
//! - `whorl-proc` 已交付：直接接真实 crate（`ChildGuard` / `is_alive` / `cmdline` /
//!   `alloc_port` / `FileLock` 等，第二轮 Open 主流程用）。

pub(crate) use whorl_fpgen as fpgen;
pub(crate) use whorl_kernel as kernel;
pub(crate) use whorl_proc as proc_;
