//! 命令行语法：顶层子命令、别名与 stdlib flag 兼容的预处理。

use std::str::FromStr;
use std::time::Duration;

use clap::builder::{ArgPredicate, BoolishValueParser};
use clap::{ArgAction, Args, Parser, Subcommand};

/// Go `cmd/whorl/main.go` 的 `const version`。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Go `usage()` 的原文。
pub fn usage() -> String {
    let version = VERSION;
    let sync_help = if cfg!(feature = "server-runtime") {
        "  sync                 同步 .whorl 加密归档（serve / push / list / pull）\n"
    } else {
        ""
    };
    format!(
        r#"whorl {version} —— 指纹浏览器环境管理器

用法: whorl <命令> [参数]
      统一可执行文件 Whorl 默认进入桌面模式；命令行模式: Whorl CLI <命令> [参数]

  serve                起本机 HTTP API（--port / --home / --ui / --allow-origin）
  apikey               打印当前 api-key（没有就生成）
  list                 列出所有环境
  create               创建环境（--name --os --count）
  open <id>            启动实例（前台阻塞，持有注入连接）
  open <id> --detach   后台运行（立即返回；注入由扩展维持，进程退出后仍有效）
                       flag 可写在 id 前或后：open --detach <id> 同样有效
  close <id>           关闭实例
  fingerprint <id>     打印指纹与启动参数
  persona capture      从本机 Chrome 导出 Persona 基线（--chrome / --output）
  check                自检（内核/目录/CDP/依赖）
  verify <id>          启动→读回→比对→关闭
                       [--json] 输出纯 JSON（stdout），进度/提示走 stderr
                       flag 可写在 id 前或后：verify --json <id> 同样有效
                       退出码只看**硬指标**：硬指标有红 → 1，全过 → 0
                       软判据（fonts.check / measureText 等宿主相关项）红了
                       不改退出码，只在 stderr 打一行提示
                       JSON 里两个 fail 同名字不同义：顶层 fail（别名 hardFail）
                       = 硬指标失败数（历史契约）；summary.fail = 含软项的失败数
  explain              打印全部 flag 的中文说明表
  kernel list|install  内核清单 / 下载安装（install 装到 <home>/kernel/<版本>/）
  fpcanvas -port       打印某个已运行环境页面的「文字 canvas」指纹哈希
  version              版本
  mcp                  启动原生 MCP Server（默认 stdio；--http <addr> 独立 HTTP）
{sync_help}
环境变量:
  WHORL_HOME      数据目录，默认 <项目根>/data（项目根 = 含 start.sh 与 app/core-rs/Cargo.toml 的目录）
  WHORL_KERNEL    内核可执行文件路径（文件），优先级最高
  WHORL_KERNEL_DIR 内核目录（含 chrome 或 <版本>/chrome），次高
                   都不设时依次找：<home>/kernel/*/chrome → vendor/*/chrome
                   （从二进制/工作目录向上查找，取最高版本）→ Playwright 兜底
  WHORL_ALLOW_ORIGINS  serve 的 CORS 精确 Origin 白名单（逗号分隔，默认空 = 同源）
                   Tauri 壳示例：tauri://localhost,http://tauri.localhost,https://tauri.localhost
"#
    )
}

/// Go `kernel.go` 的 `kernel help` 原文（stdout，退出 0）。
pub const KERNEL_HELP: &str = r#"whorl kernel —— 内核定位与安装

  kernel path                打印当前解析到的内核路径（找不到则 exit 1 并给出提示）
  kernel list                列出清单里可安装的版本
  kernel install [版本]      下载 + 校验 sha256 + 解压到 <home>/kernel/<DirName>
                             --root DIR  改安装根目录（默认 <home>/kernel）
                             --force     已存在则覆盖（正在用的内核别这么做）
  kernel brand-patch         修改内核 pak 里的品牌文案/图标（默认替换为 Whorl）
                             --dir DIR   指定内核目录（默认自动定位）
                             --name NAME 自定义品牌名
                             --from TEXT 原始产品名（默认 AliasMode Chromium）
                             --logo-24 FILE / --logo-64 FILE  替换设置页 PNG logo
                             --restore   从 .whorl-bak 备份还原官方原版 pak
"#;

const KNOWN_FLAGS: &[&str] = &[
    "addr",
    "port",
    "home",
    "ui",
    "print-key",
    "reset",
    "json",
    "name",
    "os",
    "count",
    "lang",
    "timezone",
    "seed",
    "proxy",
    "remark",
    "headful",
    "display",
    "timeout",
    "detach",
    "all",
    "keep",
    "live",
    "root",
    "force",
    "user",
    "pass",
    "allow-origin",
    "http",
    "max-concurrency",
    "warm-size",
    "token",
    "ip-pause",
    "screen-preset",
    "webrtc",
    "headless",
    "cpu",
    "memory",
    "noise",
];

/// Go `time.Duration` 的适配（有符号 i64 纳秒）；Go flag 接受负时长。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GoDuration(pub i64);

impl GoDuration {
    /// 转成 std Duration 供 tokio 等使用；负值时返回 None（Go context.WithTimeout 会立即到期）。
    #[must_use]
    pub fn as_std(self) -> Option<Duration> {
        u64::try_from(self.0).ok().map(Duration::from_nanos)
    }

    /// 转为纳秒值。
    #[must_use]
    pub fn nanos(self) -> i64 {
        self.0
    }
}

impl FromStr for GoDuration {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        parse_go_duration(raw).map(Self)
    }
}

/// 解析 Go `time.ParseDuration` 语法（ns/us/µs/μs/ms/s/m/h、小数、正负号），返回纳秒。
/// 与 Go 保持一致：溢出、空串、未知单位、中间段小数报错。
pub fn parse_go_duration(raw: &str) -> Result<i64, String> {
    let invalid = || format!("time: invalid duration {raw:?}");
    if raw.is_empty() {
        return Err(invalid());
    }
    let (negative, mut rest) = match raw.strip_prefix('-') {
        Some(tail) => (true, tail),
        None => (false, raw.strip_prefix('+').unwrap_or(raw)),
    };
    if rest.is_empty() {
        return Err(invalid());
    }
    if rest == "0" {
        return Ok(0);
    }
    let mut total: u128 = 0;
    let mut pieces = 0usize;
    while !rest.is_empty() {
        let bytes = rest.as_bytes();
        let mut idx = 0usize;
        let mut saw_digit = false;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
            saw_digit = true;
        }
        if idx < bytes.len() && bytes[idx] == b'.' {
            idx += 1;
            while idx < bytes.len() && bytes[idx].is_ascii_digit() {
                idx += 1;
                saw_digit = true;
            }
        }
        if !saw_digit {
            return Err(invalid());
        }
        let number = &rest[..idx];
        let (int_part, frac_part) = match number.find('.') {
            Some(dot) => (&number[..dot], Some(&number[dot + 1..])),
            None => (number, None),
        };
        let integer = if int_part.is_empty() {
            0u128
        } else {
            int_part.parse::<u128>().map_err(|_| invalid())?
        };
        let tail = &rest[idx..];
        let units: [(&str, u128); 8] = [
            ("ns", 1),
            ("us", 1_000),
            ("µs", 1_000),
            ("μs", 1_000),
            ("ms", 1_000_000),
            ("s", 1_000_000_000),
            ("m", 60_000_000_000),
            ("h", 3_600_000_000_000),
        ];
        let Some((unit, scale)) = units.iter().find(|(u, _)| tail.starts_with(u)) else {
            return Err(format!("time: unknown unit in duration {raw:?}"));
        };
        let rest_tail = &tail[unit.len()..];
        let whole = integer.checked_mul(*scale).ok_or_else(invalid)?;
        total = total.checked_add(whole).ok_or_else(invalid)?;
        if let Some(frac) = frac_part {
            if !rest_tail.is_empty() {
                return Err(invalid());
            }
            let mut frac_ns: u128 = 0;
            let mut place = *scale;
            for b in frac.bytes() {
                place /= 10;
                if place == 0 {
                    break;
                }
                frac_ns += u128::from(b - b'0') * place;
            }
            total = total.checked_add(frac_ns).ok_or_else(invalid)?;
        }
        rest = rest_tail;
        pieces += 1;
    }
    if pieces == 0 || total > i64::MAX as u128 {
        return Err(invalid());
    }
    let value = total as i64;
    Ok(if negative { -value } else { value })
}

#[derive(Debug, Parser)]
#[command(
    name = "whorl",
    version = VERSION,
    disable_version_flag = true,
    disable_help_subcommand = true,
    args_override_self = true,
    subcommand_required = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    #[cfg(feature = "server-runtime")]
    /// 手动同步 .whorl 加密归档。
    Sync {
        #[command(subcommand)]
        command: crate::sync::SyncCommand,
    },
    #[command(name = "serve")]
    Serve(ServeArgs),
    #[command(name = "apikey")]
    Apikey(ApikeyArgs),
    #[command(name = "list")]
    List(ListArgs),
    #[command(name = "create")]
    Create(CreateArgs),
    #[command(name = "open")]
    Open(OpenArgs),
    #[command(name = "close")]
    Close(CloseArgs),
    #[command(name = "verify")]
    Verify(VerifyArgs),
    #[command(name = "fingerprint")]
    Fingerprint(FingerprintArgs),
    #[command(name = "persona")]
    Persona {
        #[command(subcommand)]
        command: PersonaCommand,
    },
    #[command(name = "check")]
    Check(CheckArgs),
    #[command(name = "explain")]
    Explain(ExplainArgs),
    #[command(name = "kernel")]
    Kernel(KernelArgs),
    #[command(name = "version")]
    Version(VersionArgs),
    #[command(
        name = "detectprobe",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    Detectprobe(DetectprobeArgs),
    #[command(name = "fpcanvas")]
    Fpcanvas(FpcanvasArgs),
    #[command(name = "mcp")]
    Mcp(McpArgs),
    /// 内部隐藏子命令：MiniBlink 宿主进程入口（由 launcher 拉起，不面向用户）。
    #[command(
        name = "__miniblink-host",
        hide = true,
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    MiniblinkHost(DetectprobeArgs),
}

#[derive(Debug, Subcommand)]
pub enum PersonaCommand {
    /// 在独立临时配置下采集本机 Chrome，导出 JSON 基线。
    Capture {
        /// 本机 Chrome 可执行文件路径。
        #[arg(long)]
        chrome: std::path::PathBuf,
        /// 输出文件。省略时将 JSON 写到 stdout。
        #[arg(long)]
        output: Option<std::path::PathBuf>,
        /// 无头采集。屏幕、GPU 和音频结果可能不同于桌面会话。
        #[arg(long)]
        headless: bool,
    },
}

/// `mcp`：启动原生 MCP Server（stdio / Streamable HTTP）。
#[derive(Args, Debug)]
pub struct McpArgs {
    /// 开启独立 Streamable HTTP 监听地址（例如 127.0.0.1:52801）；省略时走 stdio 传输
    #[arg(long)]
    pub http: Option<String>,
    /// 覆盖 WHORL_HOME 数据目录
    #[arg(long)]
    pub home: Option<String>,
    /// 爬虫池最大并发会话数
    #[arg(long, default_value_t = 4)]
    pub max_concurrency: usize,
    /// 预热空闲会话目标数（默认 0 避免 MCP 启动即冷起核）
    #[arg(long, default_value_t = 0)]
    pub warm_size: usize,
    /// HTTP 模式自定义 Bearer 鉴权 token（未设置时默认使用当前存储 API Key）
    #[arg(long, env = "WHORL_MCP_TOKEN")]
    pub token: Option<String>,
    /// 启用运行期 ipLocationPauseSwitch 代理漂移自动暂停
    #[arg(long)]
    pub ip_pause: bool,
}

/// `fpcanvas`（Go `cmd/fpcanvas/main.go`）：文字 canvas 指纹哈希。
#[derive(Args, Debug)]
pub struct FpcanvasArgs {
    /// 环境 CDP 端口
    #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
    pub port: i64,
}

/// 转发给 `whorl_detectprobe::cli::main_with_args` 的透传参数。
#[derive(Args, Debug)]
pub struct DetectprobeArgs {
    #[arg(
        value_name = "ARGS",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub args: Vec<String>,
}

#[derive(Args, Debug)]
pub struct ServeArgs {
    /// Private desktop transport, mutually exclusive with the standalone HTTP listener.
    #[arg(long, hide = true, conflicts_with_all = ["addr", "port", "ui"])]
    pub ipc: Option<std::path::PathBuf>,
    /// Opt in to a loopback HTTP listener in the same desktop backend.
    #[arg(long, hide = true, requires = "ipc")]
    pub ipc_http_addr: Option<String>,
    /// 监听地址
    #[arg(long, default_value = "127.0.0.1:52800")]
    pub addr: String,
    /// 只给端口（等价 --addr 127.0.0.1:PORT，与 --addr 同时给时以 --addr 为准）
    #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
    pub port: i64,
    /// 数据目录（等价 WHORL_HOME；e2e 用独立目录避免污染 data/）
    #[arg(long, default_value = "")]
    pub home: String,
    /// 同时托管静态站点目录（如 ../ui/dist）
    #[arg(long, default_value = "")]
    pub ui: String,
    /// 把 api-key 打到 stdout
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub print_key: bool,
    /// 显式打开 CDP 调试端口（验收/排障/RPA）；生产默认零 CDP
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub debug_cdp: bool,
    /// CORS 精确 Origin 白名单（可重复或逗号分隔；拒绝 "*"）
    #[arg(
        long = "allow-origin",
        value_name = "ORIGIN",
        value_delimiter = ',',
        action = ArgAction::Append
    )]
    pub allow_origin: Vec<String>,
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

/// 合并 `serve --allow-origin` 与 `WHORL_ALLOW_ORIGINS` 得到 CORS 精确白名单。
///
/// 两端都按逗号拆分，去空白、去重并保持首次出现顺序；`"*"` 直接报错，
/// 因为 `whorl-server` 只回显白名单内的精确 Origin。
pub fn resolve_allowed_origins(
    cli_values: &[String],
    env_raw: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |raw: &str| -> Result<(), String> {
        let origin = raw.trim();
        if origin.is_empty() {
            return Ok(());
        }
        if origin == "*" {
            return Err(
                "CORS 白名单拒绝通配符 \"*\"：请逐个列出精确 Origin（含 scheme 与端口）"
                    .to_string(),
            );
        }
        if !out.iter().any(|x| x == origin) {
            out.push(origin.to_string());
        }
        Ok(())
    };
    for item in cli_values {
        for piece in item.split(',') {
            push(piece)?;
        }
    }
    if let Some(raw) = env_raw {
        for piece in raw.split(',') {
            push(piece)?;
        }
    }
    Ok(out)
}

#[derive(Args, Debug)]
pub struct ApikeyArgs {
    /// 数据目录（等价 WHORL_HOME）
    #[arg(long, default_value = "")]
    pub home: String,
    /// 重新生成（旧 key 立即失效）
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub reset: bool,
    /// 输出 JSON
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub json: bool,
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

#[derive(Args, Debug)]
pub struct ListArgs {
    /// 输出 JSON
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub json: bool,
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

#[derive(Args, Debug)]
pub struct CreateArgs {
    /// 环境名称前缀
    #[arg(long, default_value = "未命名")]
    pub name: String,
    /// 操作系统: windows|macos|linux。使用 --persona 时默认当前宿主系统。
    #[arg(
        long = "os",
        default_value = "windows",
        default_value_if("persona", ArgPredicate::IsPresent, std::env::consts::OS)
    )]
    pub os_type: String,
    /// 使用本机 Chrome Persona 基线限制新环境的 CPU 与内存。
    #[arg(long)]
    pub persona: Option<std::path::PathBuf>,
    /// 使用当前宿主的原生 GPU 能力。
    #[arg(long)]
    pub host_gpu: bool,
    /// 在站点取得权限后使用指定坐标，格式为纬度,经度。
    #[arg(long, allow_hyphen_values = true, value_parser = parse_geolocation)]
    pub geolocation: Option<[f64; 2]>,
    /// 使用宿主设备，仅允许指定的本地字体家族。可重复指定。
    #[arg(long = "allow-font", conflicts_with_all = ["persona", "seed", "screen_preset", "cpu", "memory", "noise"])]
    pub allowed_local_fonts: Vec<String>,
    /// 使用宿主设备配置，将网页常规媒体设备列表设为空。
    #[arg(long, conflicts_with_all = ["persona", "seed", "screen_preset", "cpu", "memory", "noise"])]
    pub hide_media_devices: bool,
    /// 创建个数
    #[arg(long, default_value_t = 1, allow_hyphen_values = true)]
    pub count: i64,
    /// 语言，如 zh-CN（留空按指纹自洽随机）
    #[arg(long = "lang", default_value = "")]
    pub locale: String,
    /// 时区，如 Asia/Shanghai（留空按指纹自洽随机）
    #[arg(long, default_value = "")]
    pub timezone: String,
    /// 指定种子（留空自动）
    #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
    pub seed: i64,
    /// 绑定代理 id
    #[arg(long, default_value = "")]
    pub proxy: String,
    /// 备注
    #[arg(long, default_value = "")]
    pub remark: String,
    /// 屏幕预设（1920x1080|2560x1440|2048x1152|3840x2160|3840x2160@2）
    #[arg(long, default_value = "")]
    pub screen_preset: String,
    /// WebRTC 策略（webRtcProxy|webRtcDisabled|webRtcReal）
    #[arg(long = "webrtc", default_value = "")]
    pub web_rtc: String,
    /// 逐窗口覆盖无头模式（true|false，省略跟随全局）
    #[arg(long, value_parser = BoolishValueParser::new())]
    pub headless: Option<bool>,
    /// CPU 核数覆盖（0=由种子派生）
    #[arg(long, default_value_t = 0)]
    pub cpu: i64,
    /// 内存档位覆盖（1|2|4|8，0=由种子派生）
    #[arg(long, default_value_t = 0)]
    pub memory: i64,
    /// 图形/音频确定性噪声开关（true|false，省略保持默认）
    #[arg(long, value_parser = BoolishValueParser::new())]
    pub noise: Option<bool>,
    /// 高风控预设（high-risk-windows：面向 Google/Outlook 的零篡改模式，开启 hostGpu、关闭 fingerprintNoise 通过 measureText 线性检测、自动代理时区/定位与 WebRTC 防泄漏；适合高价值单号，同机多开请用默认种子噪声模式）
    #[arg(long, default_value = "")]
    pub preset: String,
    /// 内核类型: chrome（默认 aliasmode-chromium）| miniblink（Windows 嵌入式 DLL，需 mb132_x64.dll）
    #[arg(long = "core-type", default_value = "chrome")]
    pub core_type: String,
    /// 输出 JSON
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub json: bool,
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

fn parse_geolocation(input: &str) -> Result<[f64; 2], String> {
    let error = || "定位参数要求有效经纬度，格式为 纬度,经度".to_string();
    let (latitude, longitude) = input.split_once(',').ok_or_else(error)?;
    let point = [
        latitude.trim().parse().map_err(|_| error())?,
        longitude.trim().parse().map_err(|_| error())?,
    ];
    whorl_model::location::valid_coordinates(point)
        .then_some(point)
        .ok_or_else(error)
}

#[derive(Args, Debug)]
pub struct OpenArgs {
    /// 有头运行（Windows 直接开窗；Linux 需要 DISPLAY，可用 xvfb-run）
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub headful: bool,
    /// X11 的 DISPLAY，如 :99（仅 Linux 有效；Windows 忽略）
    #[arg(long, default_value = "")]
    pub display: String,
    /// 等待 CDP 就绪的超时
    #[arg(long, default_value = "60s", allow_hyphen_values = true)]
    pub timeout: GoDuration,
    /// 后台运行：起进程后立即返回（扩展注入仍然有效）
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub detach: bool,
    /// 显式打开 CDP 调试端口（验收/排障/RPA）；生产默认零 CDP
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub debug_cdp: bool,
    /// 启用 SwiftShader 软渲染（--enable-unsafe-swiftshader；省略时读 WHORL_SWIFTSHADER，默认关）
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub swiftshader: Option<bool>,
    /// 开启 fail-closed 启动前一致性门禁：存在 Error 级自洽问题（时区/语言/坐标矛盾等）时拒绝启动
    #[arg(
        long = "strict-consistency-gate",
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub strict_consistency_gate: bool,
    #[arg(value_name = "ID")]
    pub query: Vec<String>,
}

#[derive(Args, Debug)]
pub struct CloseArgs {
    /// 关闭所有运行中的实例
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub all: bool,
    #[arg(value_name = "ID")]
    pub query: Vec<String>,
}

#[derive(Args, Debug)]
pub struct VerifyArgs {
    /// 额外启动未配置的本机 Chrome，要求其 CPU 读数被当前窗口的硬指标拒绝
    #[arg(long, value_name = "EXE")]
    pub control_chrome: Option<std::path::PathBuf>,
    /// 输出 JSON
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub json: bool,
    /// 验证完不关闭实例（便于手工连 CDP 排查）
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub keep: bool,
    /// 整体超时
    #[arg(long, default_value = "90s", allow_hyphen_values = true)]
    pub timeout: GoDuration,
    #[arg(value_name = "ID")]
    pub query: Vec<String>,
}

#[derive(Args, Debug)]
pub struct FingerprintArgs {
    /// 只输出 JSON
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub json: bool,
    /// 启用 SwiftShader 软渲染（--enable-unsafe-swiftshader；省略时读 WHORL_SWIFTSHADER，默认关）
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub swiftshader: Option<bool>,
    #[arg(value_name = "ID")]
    pub query: Vec<String>,
}

#[derive(Args, Debug)]
pub struct CheckArgs {
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

#[derive(Args, Debug)]
pub struct ExplainArgs {
    /// 只看实测生效的
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub live: bool,
    /// 内核 flavor（aliasmode-chromium）或内核二进制路径
    #[arg(long, default_value = "")]
    pub flavor: String,
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

#[derive(Args, Debug)]
pub struct KernelArgs {
    #[command(subcommand)]
    pub command: Option<KernelCommand>,
}

#[derive(Debug, Subcommand)]
pub enum KernelCommand {
    #[command(name = "path")]
    Path(KernelPathArgs),
    #[command(name = "list")]
    List(KernelListArgs),
    #[command(name = "install")]
    Install(KernelInstallArgs),
    #[command(name = "brand-patch")]
    BrandPatch(KernelBrandPatchArgs),
}

#[derive(Args, Debug)]
pub struct KernelBrandPatchArgs {
    /// 内核安装目录（含 locales/ 的目录）；留空自动定位当前内核目录
    #[arg(long, default_value = "")]
    pub dir: String,
    /// 目标品牌名（默认 Whorl）
    #[arg(long, default_value = "")]
    pub name: String,
    /// 原始完整产品名（默认 AliasMode Chromium）
    #[arg(long = "from", default_value = "")]
    pub from_name: String,
    /// 替换 resources.pak 内 24x24 logo 的 PNG 路径
    #[arg(long, default_value = "")]
    pub logo_24: String,
    /// 替换 resources.pak 内 64x64 logo 的 PNG 路径
    #[arg(long, default_value = "")]
    pub logo_64: String,
    /// 从备份还原官方原始 pak
    #[arg(long, action = ArgAction::SetTrue)]
    pub restore: bool,
}

#[derive(Args, Debug)]
pub struct KernelPathArgs {
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

#[derive(Args, Debug)]
pub struct KernelListArgs {
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

#[derive(Args, Debug)]
pub struct KernelInstallArgs {
    /// 安装根目录，默认 <home>/kernel
    #[arg(long, default_value = "")]
    pub root: String,
    /// 已存在则覆盖
    #[arg(
        long,
        action = ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true",
        default_value = "false",
        require_equals = true,
        value_parser = BoolishValueParser::new()
    )]
    pub force: bool,
    #[arg(value_name = "VERSION")]
    pub version: Vec<String>,
}

#[derive(Args, Debug)]
pub struct VersionArgs {
    #[arg(value_name = "ARGS")]
    pub rest: Vec<String>,
}

/// `parse_cli` 的结果。`Exit` 表示 Go main / stdlib flag 在任何业务逻辑前直接终止。
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Parsed {
    Command(Cli),
    Exit {
        code: i32,
        stdout: Option<String>,
        stderr: Option<String>,
    },
}

fn exit_stdout(text: String) -> Parsed {
    Parsed::Exit {
        code: 0,
        stdout: Some(text),
        stderr: None,
    }
}

fn exit_stderr(code: i32, text: String) -> Parsed {
    Parsed::Exit {
        code,
        stdout: None,
        stderr: Some(text),
    }
}

/// 等价 Go `reorderFlags` 之后能交给 clap 的形态：把单横线长 flag 规整成 `--name`。
/// 对 `--` 之后的内容不触碰；未知单横线 token 原样保留，交给 clap 报错。
pub fn normalize_flag_tokens(args: &mut [String]) {
    let mut literal = false;
    for token in args.iter_mut().skip(2) {
        if literal {
            continue;
        }
        if token == "--" {
            literal = true;
            continue;
        }
        if !token.starts_with("--") && token.starts_with('-') && token.len() > 1 {
            let body = &token[1..];
            let name = body.split('=').next().unwrap_or(body);
            if KNOWN_FLAGS.contains(&name) {
                *token = format!("--{body}");
            }
        }
    }
}

/// 解析 argv（含 argv[0]）。所有单测走这里，业务单测之外无需真起内核。
pub fn parse_cli(args: &[String]) -> Parsed {
    let Some(first) = args.get(1).map(String::as_str) else {
        return exit_stderr(2, usage());
    };
    match first {
        "version" | "-v" | "--version" => {
            return exit_stdout(format!("whorl {VERSION}\n"));
        }
        "help" | "-h" | "--help" => {
            return exit_stderr(0, usage());
        }
        _ => {}
    }
    if first == "detectprobe" {
        return Parsed::Command(Cli {
            command: Command::Detectprobe(DetectprobeArgs {
                args: args.iter().skip(2).cloned().collect(),
            }),
        });
    }
    if first == "__miniblink-host" {
        return Parsed::Command(Cli {
            command: Command::MiniblinkHost(DetectprobeArgs {
                args: args.iter().skip(2).cloned().collect(),
            }),
        });
    }
    let mut normalized = args.to_vec();
    let top = normalized.get(1).map(String::as_str).unwrap_or_default();
    let known_top = [
        #[cfg(feature = "server-runtime")]
        "sync",
        "serve",
        "apikey",
        "list",
        "create",
        "open",
        "close",
        "verify",
        "fingerprint",
        "persona",
        "check",
        "explain",
        "kernel",
        "version",
        "detectprobe",
        "fpcanvas",
        "mcp",
    ];
    if !known_top.contains(&top) {
        return exit_stderr(2, format!("未知子命令: {top}\n\n{}", usage()));
    }
    if top == "kernel" {
        match normalized.get(2).map(String::as_str) {
            Some("help" | "-h" | "--help") => return exit_stdout(KERNEL_HELP.to_string()),
            Some("path" | "list" | "install" | "brand-patch") => {}
            Some(other) => {
                return exit_stderr(
                    1,
                    format!(
                        "错误: 未知的 kernel 子命令: {other}（可用 path/list/install/brand-patch）\n"
                    ),
                );
            }
            None => {
                return exit_stderr(
                    1,
                    "错误: 用法: whorl kernel <path|list|install|brand-patch> [...]\n".to_string(),
                );
            }
        }
    }
    normalize_flag_tokens(&mut normalized);
    match Cli::try_parse_from(&normalized) {
        Ok(cli) => Parsed::Command(cli),
        Err(err) => {
            let code = err.exit_code();
            let text = err.to_string();
            if err.use_stderr() {
                exit_stderr(code, text)
            } else {
                exit_stdout(text)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sv(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn allowed_origins_parse_dedupe_and_trim() {
        let got = resolve_allowed_origins(
            &sv(&[
                "tauri://localhost",
                " http://tauri.localhost , https://tauri.localhost ",
                "tauri://localhost",
            ]),
            Some("http://tauri.localhost,  , http://127.0.0.1:5173"),
        )
        .expect("origins");
        assert_eq!(
            got,
            vec![
                "tauri://localhost",
                "http://tauri.localhost",
                "https://tauri.localhost",
                "http://127.0.0.1:5173"
            ]
        );
        assert!(
            resolve_allowed_origins(&[], None)
                .expect("empty")
                .is_empty()
        );
        assert!(
            resolve_allowed_origins(&sv(&[""]), Some("  "))
                .expect("blank")
                .is_empty()
        );
    }

    #[test]
    fn allowed_origins_reject_wildcard() {
        for cli in [sv(&["*"]), sv(&["http://127.0.0.1:5173", "*"])] {
            let err = resolve_allowed_origins(&cli, None).expect_err("wildcard must fail");
            assert!(err.contains('*'), "err={err}");
        }
        let err = resolve_allowed_origins(&[], Some("tauri://localhost,*"))
            .expect_err("wildcard in env must fail");
        assert!(err.contains('*'), "err={err}");
    }
}
