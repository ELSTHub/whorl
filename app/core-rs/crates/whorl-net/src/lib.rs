//! 网络三模式：direct / system / relay；本地 SOCKS5 两跳转发器；代理解析与连通性检测。
//!
//! 对应 Go 的 `internal/relay` + `internal/netroute` + `internal/proxy` 三个包。

pub mod exit_probe;
pub mod netroute;
pub mod proxy;
pub mod relay;
pub mod worker;

pub use netroute::{
    GetEnv, NetrouteError, Registry, Resolution, Route, default_registry, new_registry, plan,
};
pub use proxy::{CheckResult, ImportLine, apply_result, check, parse_batch, parse_line};
pub use relay::{
    DIAL_TIMEOUT, Options as RelayOptions, RelayError, Server as RelayServer, Upstream,
};
pub use worker::{ensure_network, ensure_network_for};
