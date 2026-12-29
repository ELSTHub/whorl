//! 数据模型：Window / Proxy / Group / Account / Extension / Script / Run / Workspace / Member / Quota / Relay。
//!
//! 结构体本体在 [`generated`]（由 `tools/gen-model.mjs` 从 Go 的 `internal/model/*.go` 生成，
//! json 名与 Go tag 逐字一致 —— 这是 store 兼容的根）。本文件只放手写的部分：
//! serde 的 `skip_serializing_if` 辅助函数、枚举常量、`search_engine_of`、`Window::effective_workspace`；
//! 其余按 Go 文件拆模块：[`validate`]（Validate）、[`defaults`]（Normalize* / Default*）、
//! [`workspace`]（角色矩阵）、[`relay`]（无预置节点的目录接口）、[`ids`]（id 生成）、[`keys`]（键名归一）、
//! [`error`]（ModelError）。
//!
//! 与 Go 的两处已知语义差异（调用方要知道）：
//! 1. Go `encoding/json` 反序列化时键名**不区分大小写**，serde 区分 —— 服务端若需要
//!    兼容大小写不一的客户端，在入参层做一次键名归一（[`canonicalize_keys`]），不要改这里。
//! 2. Go `json.Marshal` 默认把 `<` `>` `&` 转义成 `\u003c` 等，serde_json 不转义 ——
//!    两者解析后等价；golden 比对一律按解析后的 JSON 值比，不比字节。

pub mod generated;

pub use generated::*;

pub mod country;
pub mod defaults;
pub mod error;
pub mod ids;
pub mod keys;
pub mod lock;
pub mod proxyvalidate;
pub mod relay;
pub mod template;
pub mod validate;
pub mod workspace;

pub use error::ModelError;
pub use ids::{new_id, new_window_id, short_rand};
pub use keys::canonicalize_keys;
pub use relay::{lookup_relay, relay_catalog, relay_ids};
pub use template::WindowTemplate;
pub use validate::sort_windows;
pub use workspace::{
    Permission, ROLES, Role, has_permission, in_workspace, permissions_for, role_can, role_rank,
    valid_role, workspace_of,
};

use std::str::FromStr;

use chrono_tz::Tz;
use serde::Deserialize;
use serde::de::Deserializer;

/// `omitempty` 用的零值判定：bool。
#[must_use]
pub const fn is_false(v: &bool) -> bool {
    !*v
}

/// `omitempty` 用的零值判定：整数。
#[must_use]
pub const fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

/// `omitempty` 用的零值判定：浮点（Go 对 0.0 省略；NaN 不省略）。
#[must_use]
pub fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

/// Go 的 `json.Unmarshal` 对 slice 字段接受 `null`（保持 nil）；serde 对 `Vec<T>` 遇到 null 会报错。
/// 生成器给所有 `Vec<..>` 字段挂这个反序列化器：
/// - 字段整体是 `null` → 空 Vec；
/// - 数组里的 `null` 元素 → `T::default()`（Go 对 slice 元素同样按零值放行，不会整份报错）。
pub fn null_to_empty<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    let items = Option::<Vec<Option<T>>>::deserialize(d)?.unwrap_or_default();
    Ok(items.into_iter().map(Option::unwrap_or_default).collect())
}

/// Go 的 `json.Unmarshal` 对**任何**字段收到 `null` 都当零值放行；serde 只对 `Option<T>` 放行。
/// 生成器给所有非 `Option` 字段（string / 整数 / 布尔 / 浮点 / map / 结构体）挂这个反序列化器：
/// `null` → `T::default()`，其余形态透传（类型不符仍然报错，与 Go 一致）。
pub fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// 当前 unix 毫秒（Go `time.Now().UnixMilli()`）。时钟早于 1970 时按 0 处理，不 panic。
#[must_use]
pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

// ---- 枚举常量（与 Go model.go 的 const 块逐字一致） ----

/// 屏幕起始位置。
pub mod screen_location {
    /// 居中。
    pub const CENTER: &str = "CENTER";
    /// 左上。
    pub const TOP_LEFT: &str = "TOP_LEFT";
    /// 右上。
    pub const TOP_RIGHT: &str = "TOP_RIGHT";
    /// 左下。
    pub const BOTTOM_LEFT: &str = "BOTTOM_LEFT";
    /// 右下。
    pub const BOTTOM_RIGHT: &str = "BOTTOM_RIGHT";
    /// 靠左。
    pub const LEFT: &str = "LEFT";
    /// 靠右。
    pub const RIGHT: &str = "RIGHT";
    /// 自定义坐标。
    pub const CUSTOM: &str = "CUSTOM";
}

/// 定位权限。
pub mod location {
    /// 禁止。
    pub const DENY: &str = "deny";
    /// 询问。
    pub const ASK: &str = "ask";
    /// 允许。
    pub const ALLOW: &str = "allow";
    /// 按 IP 匹配。
    pub const AUTO_IP: &str = "autoIpMatch";
    /// 手动经纬度。
    pub const MANUAL: &str = "manualLocation";

    #[must_use]
    pub fn valid_coordinates([latitude, longitude]: [f64; 2]) -> bool {
        (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)
    }

    /// 计算当次启动生效的定位覆盖：显式 `geolocationOverride` > 手工 `location` > 代理出口自动坐标。
    ///
    /// 直连、无代理或探测失败时不给自动坐标，避免把本机真实位置暴露给网站或与出口 IP 冲突。
    /// 自动结果只返回给调用方用于当次启动参数，不写回存储。
    #[must_use]
    pub fn launch_geolocation(
        w: &crate::Window,
        has_proxy: bool,
        exit_probe: Option<(f64, f64)>,
    ) -> Option<[f64; 2]> {
        if let Some(point) = w.geolocation_override.filter(|p| valid_coordinates(*p)) {
            return Some(point);
        }
        if w.location == MANUAL {
            let point = [w.latitude, w.longitude];
            return (w.latitude != 0.0 || w.longitude != 0.0)
                .then_some(point)
                .filter(|p| valid_coordinates(*p));
        }
        if w.location == AUTO_IP && has_proxy {
            return exit_probe
                .filter(|(lat, lon)| lat.is_finite() && lon.is_finite())
                .map(|(lat, lon)| [lat, lon])
                .filter(|p| valid_coordinates(*p) && *p != [0.0, 0.0]);
        }
        None
    }
}

/// WebRTC 模式。
pub mod webrtc {
    /// 走代理。
    pub const PROXY: &str = "webRtcProxy";
    /// 禁用。
    pub const DISABLED: &str = "webRtcDisabled";
    /// 真实。
    pub const REAL: &str = "webRtcReal";
}

/// 操作系统类型。
pub mod os_type {
    /// Windows。
    pub const WINDOWS: &str = "windows";
    /// macOS。
    pub const MACOS: &str = "macos";
    /// Linux。
    pub const LINUX: &str = "linux";
}

/// 内核类型。
pub mod core_type {
    /// 标准 Chromium 内核。
    pub const CHROME: &str = "chrome";
    /// 转发到已有实例。
    pub const FORWARD: &str = "forward";
    /// MiniBlink 嵌入式内核（Windows DLL，由宿主进程加载）。
    pub const MINIBLINK: &str = "miniblink";
}

/// 环境状态。
pub mod status {
    /// 空闲。
    pub const IDLE: &str = "idle";
    /// 运行中。
    pub const RUNNING: &str = "running";
    /// 启动中。
    pub const STARTING: &str = "starting";
    /// 出错。
    pub const ERROR: &str = "error";
}

/// 触控设备形态。
pub mod touch_device {
    /// 自动判定。
    pub const AUTO: &str = "auto";
    /// 触屏笔记本。
    pub const LAPTOP: &str = "laptop";
    /// 纯触屏平板。
    pub const TABLET: &str = "tablet";
}

/// 搜索引擎枚举（UI 的 `linkEngine`）。
pub mod link_engine {
    /// Google。
    pub const GOOGLE: &str = "linkEngineGoogle";
    /// 百度。
    pub const BAIDU: &str = "linkEngineBaidu";
    /// Bing。
    pub const BING: &str = "linkEngineBing";
    /// Yandex。
    pub const YANDEX: &str = "linkEngineYandex";
    /// DuckDuckGo。
    pub const DUCK: &str = "linkEngineDuck";
}

/// 网络接入模式（Go `model.go:452–454`）。
pub mod network {
    /// 直连。
    pub const DIRECT: &str = "direct";
    /// 跟随系统代理。
    pub const SYSTEM: &str = "system";
    /// 经中转节点。
    pub const RELAY: &str = "relay";
}

/// 账号平台枚举（Go `account.go:26–31`）。
pub mod platform {
    /// Facebook。
    pub const FACEBOOK: &str = "facebook";
    /// Twitter。
    pub const TWITTER: &str = "twitter";
    /// TikTok。
    pub const TIKTOK: &str = "tiktok";
    /// 自定义。
    pub const CUSTOM: &str = "custom";
}

/// 账号状态（Go `account.go:34–38`）。
pub mod account_status {
    /// 正常。
    pub const ACTIVE: &str = "active";
    /// 已封禁。
    pub const BANNED: &str = "banned";
    /// 未验证。
    pub const UNVERIFIED: &str = "unverified";
}

/// 扩展来源（Go `ext.go:28–32`）。
pub mod ext_source {
    /// 用户上传。
    pub const UPLOAD: &str = "upload";
    /// crx 包。
    pub const CRX: &str = "crx";
    /// 商店安装。
    pub const WEBSTORE: &str = "webstore";
    /// 内置。
    pub const BUILTIN: &str = "builtin";
    /// 开发者本地目录导入。
    pub const LOCAL: &str = "local";
}

/// 运行状态（Go `rpa.go:58–71`）。
pub mod run_status {
    /// 排队中。
    pub const PENDING: &str = "pending";
    /// 运行中。
    pub const RUNNING: &str = "running";
    /// 成功。
    pub const SUCCESS: &str = "success";
    /// 失败。
    pub const FAILED: &str = "failed";
    /// 已取消。
    pub const CANCELLED: &str = "cancelled";
    /// 部分成功（onError=continue 下有步骤失败）。
    pub const PARTIAL: &str = "partial";
}

/// 脚本失败策略（Go `rpa.go:74–77`）。
pub mod on_error {
    /// 遇错即停（默认）。
    pub const STOP: &str = "stop";
    /// 遇错继续。
    pub const CONTINUE: &str = "continue";
}

/// RPA 动作枚举（Go `rpa.go:80–88`）。
pub mod action {
    /// 打开 URL。
    pub const NAVIGATE: &str = "navigate";
    /// 点击元素。
    pub const CLICK: &str = "click";
    /// 输入文本。
    pub const TYPE: &str = "type";
    /// 等待。
    pub const WAIT: &str = "wait";
    /// 执行脚本。
    pub const EVAL: &str = "eval";
    /// 截图。
    pub const SCREENSHOT: &str = "screenshot";
    /// 断言。
    pub const ASSERT: &str = "assert";
}

/// 默认工作空间 id（空串一律按它处理）。
pub const WORKSPACE_DEFAULT_ID: &str = "default";

/// 默认工作空间名（Go `workspace.go:24`）。
pub const WORKSPACE_DEFAULT_NAME: &str = "本机工作空间";

/// 单机用户标识（Go `workspace.go:27`）。
pub const LOCAL_OWNER: &str = "local";

/// 额度用尽的提示文案（Go `workspace.go:46`，照抄原版）。
pub const QUOTA_EXCEEDED_MESSAGE: &str = "该团队窗口额度已满，请切换团队或变更套餐";

/// 账号平台的全集（顺序即 UI 展示顺序，Go `account.go:41`）。
pub const PLATFORMS: [&str; 4] = [
    platform::FACEBOOK,
    platform::TWITTER,
    platform::TIKTOK,
    platform::CUSTOM,
];

/// 判断平台名是否在全集里（Go `ValidPlatform`：拒绝错值，不是容错兜底）。
#[must_use]
pub fn valid_platform(p: &str) -> bool {
    PLATFORMS.contains(&p)
}

/// 判定动作名是否受支持（Go `ValidAction`）。
#[must_use]
pub fn valid_action(a: &str) -> bool {
    matches!(
        a,
        action::NAVIGATE
            | action::CLICK
            | action::TYPE
            | action::WAIT
            | action::EVAL
            | action::SCREENSHOT
            | action::ASSERT
    )
}

/// `linkEngine` → `(搜索引擎短名, 首页 URL)` 的唯一映射表（Go `model.searchEngines`）。
#[must_use]
pub fn search_engine_of(link_engine: &str) -> Option<(&'static str, &'static str)> {
    Some(match link_engine {
        "linkEngineGoogle" => ("google", "https://www.google.com"),
        "linkEngineBaidu" => ("baidu", "https://www.baidu.com"),
        "linkEngineBing" => ("bing", "https://www.bing.com"),
        "linkEngineYandex" => ("yandex", "https://yandex.com"),
        "linkEngineDuck" => ("duckduckgo", "https://duckduckgo.com"),
        _ => return None,
    })
}

/// 判断一个值是否为本产品认识的搜索引擎枚举。
#[must_use]
pub fn link_engine_valid(v: &str) -> bool {
    search_engine_of(v).is_some()
}

/// Go `time.LoadLocation` 接受、chrono-tz 里没有的特殊名：go1.24 内嵌 `time/tzdata` 的
/// zoneinfo.zip 里有 `Factory`；`Local` 由 Go 在查库前直接放行（`UTC` chrono-tz 也有）。
const GO_ONLY_TIMEZONES: &[&str] = &["Factory", "Local"];

/// chrono-tz 有、Go（go1.24.13 内嵌 tzdata）拒绝的名：`America/Coyhaique` 是 tzdata 2025b
/// 才加的，go1.24 的 zoneinfo.zip 里还没有。留着它会让 Rust 放行 Go 会 400 的值。
const RUST_ONLY_TIMEZONES: &[&str] = &["America/Coyhaique"];

/// Go `time.LoadLocation` 的合法性口径：IANA 名，外加它放行的特殊名。
/// 空串由调用方跳过（Go 的 Validate 只在非空时校验）。
///
/// 两侧接受集合做过全集比对（chrono-tz 0.10.4 的 597 个名字 ∪ go1.24.13
/// `$GOROOT/lib/time/zoneinfo.zip` 的 597 个条目 ∪ 特殊名，共 600 个候选）：
/// 差集恰好是 `Factory`（Go 收 / chrono-tz 不收）与 `America/Coyhaique`
/// （chrono-tz 收 / Go 不收），由上面两张表钉死；chrono-tz 升级 tzdata 后需要重新比对。
#[must_use]
pub fn valid_iana_timezone(tz: &str) -> bool {
    if GO_ONLY_TIMEZONES.contains(&tz) {
        return true;
    }
    if RUST_ONLY_TIMEZONES.contains(&tz) {
        return false;
    }
    Tz::from_str(tz).is_ok()
}

impl Window {
    /// 生效的工作空间 id：空串按 [`WORKSPACE_DEFAULT_ID`]。
    #[must_use]
    pub fn effective_workspace(&self) -> &str {
        if self.workspace_id.is_empty() {
            WORKSPACE_DEFAULT_ID
        } else {
            &self.workspace_id
        }
    }

    /// `AutoTimezoneFromProxy` 的读取口径：`None` = 默认开（Go `AutoTimezoneOn`）。
    #[must_use]
    pub fn auto_timezone_on(&self) -> bool {
        self.auto_timezone_from_proxy.unwrap_or(true)
    }

    /// 写开关（Go `SetAutoTimezone`）。
    pub fn set_auto_timezone(&mut self, on: bool) {
        self.auto_timezone_from_proxy = Some(on);
    }
}

impl Proxy {
    /// 可直接塞给 `--proxy-server` 的地址：`scheme://host:port`（Chromium 的 `--proxy-server`
    /// 不支持 in-URL 认证，用户名密码走 CDP 407 拦截，这里只拼 scheme://host:port）。
    #[must_use]
    pub fn url(&self) -> String {
        let scheme = if self.protocol.is_empty() {
            "http"
        } else {
            &self.protocol
        };
        format!("{scheme}://{}:{}", self.host, self.port)
    }

    /// 该代理需要认证。
    #[must_use]
    pub fn has_auth(&self) -> bool {
        !self.username.is_empty()
    }
}

impl Account {
    /// 账号是否绑定了某环境（Go `BoundTo`）。
    #[must_use]
    pub fn bound_to(&self, window_id: &str) -> bool {
        self.window_ids.iter().any(|id| id == window_id)
    }
}

impl Run {
    /// 运行已经结束（终态：success / failed / cancelled / partial）。
    #[must_use]
    pub fn finished(&self) -> bool {
        matches!(
            self.status.as_str(),
            run_status::SUCCESS | run_status::FAILED | run_status::CANCELLED | run_status::PARTIAL
        )
    }
}

/// 对应 Go `Relay.UnmarshalJSON`：`null` → 零值；裸字符串 → 只填 id；对象 → 完整字段；
/// 其它形态报错（Go：`json: cannot unmarshal <kind> into Go value of type model.Relay`）。
pub fn relay_from_value(v: &serde_json::Value) -> Result<Relay, ModelError> {
    match v {
        serde_json::Value::Null => Ok(Relay::default()),
        serde_json::Value::String(s) => Ok(Relay {
            id: s.clone(),
            ..Relay::default()
        }),
        serde_json::Value::Object(_) => relay::relay_object_from_value(v).map_err(ModelError::Json),
        other => Err(ModelError::InvalidRelay(format!(
            "json: cannot unmarshal {} into Go value of type model.Relay",
            json_kind(other)
        ))),
    }
}

fn json_kind(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}
