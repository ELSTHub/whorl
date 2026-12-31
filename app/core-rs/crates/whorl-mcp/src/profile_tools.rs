//! MCP 工具定义与执行逻辑 + stdio JSON-RPC 2.0 循环。
//!
//! 协议范围：MCP 2025-06-18（同时兼容客户端声明 2024-11-05 初始化），支持
//! `initialize` / `ping` / `tools/list` / `tools/call` / `resources/list` / `resources/read` /
//! `prompts/list` / `prompts/get`。stdio 传输严格遵守规范：stdout 只写一行一个 JSON-RPC 消息，
//! 所有诊断日志写 stderr，绝不污染 stdout。

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};
use whorl_launcher::launchargs::profile_dir;
use whorl_launcher::profile_archive::{
    prepare_profile_trash, profile_info, purge_window_artifacts, trash_archive_path,
};

use crate::profile::{
    FingerprintSpec, build_preview, compile_profile, finalize_window_with_proxy,
    finalize_with_proxy, prepare_inline_proxy, proxy_summary, resolve_window_ref, window_summary,
};
use crate::service::McpService;

/// 工具注解：`readOnlyHint` / `destructiveHint` / `idempotentHint` 帮助 AI 客户端决定是否二次确认。
fn tool(
    name: &str,
    description: &str,
    input_schema: Value,
    read_only: bool,
    destructive: bool,
    idempotent: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "title": name,
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "idempotentHint": idempotent,
            "openWorldHint": !read_only,
        }
    })
}

fn obj_schema(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

fn fingerprint_spec_schema() -> Value {
    json!({
        "name": { "type": "string", "description": "环境名称（新建可省略，默认 AI-Env-<seed>）" },
        "remark": { "type": "string", "description": "本机备注，不参与指纹" },
        "osType": { "type": "string", "enum": ["windows", "macos", "linux"], "description": "指纹 OS。注意 aliasmode-chromium 159 强制对齐宿主 OS（Windows 宿主传 macos 会自动改回 windows，避免 GPU error_code=63）。" },
        "coreType": { "type": "string", "enum": ["chrome", "miniblink"], "description": "内核：chrome=aliasmode-chromium 159（默认，原生 persona + verify）；miniblink=Windows 嵌入式 DLL（需 mb132_x64.dll，无 CDP）" },
        "seed": { "type": "integer", "minimum": 1, "maximum": 9000000000000i64, "description": "确定性指纹种子。真正改变 Chromium 下发指纹（UA、CPU、内存、GPU、屏幕派生）的主入口；不传则随机。" },
        "brand": { "type": "string", "enum": ["Chrome", "Edge", "Opera", "Vivaldi"], "description": "品牌后缀（影响品牌派生 UA 记录；当前参数层只按 seed/宿主 persona 下发指纹）" },
        "brandVersion": { "type": "string", "description": "品牌版本号，如 159.0.0.0" },
        "userAgent": { "type": "string", "description": "手动 UA（保存到记录；当前 aliasmode 参数层不输出 --user-agent，返回 notes 会明确提示）" },
        "cpuCores": { "type": "integer", "minimum": 1, "maximum": 128, "description": "逻辑核数覆盖（记录在 Window.deviceCpu；aliasmode 参数层优先取 Expected.cpu_cores）" },
        "deviceMemory": { "type": "integer", "enum": [1, 2, 4, 8], "description": "内存档位 GB（navigator.deviceMemory 规范上限 8）" },
        "screenPreset": { "type": "string", "enum": ["1920x1080", "2560x1440", "2048x1152", "3840x2160", "3840x2160@2"], "description": "屏幕分辨率预设：aliasmode 参数层唯一显式下发的屏幕档位（--fingerprint-screen-width/height；3840x2160 为 2560x1440@1.5，3840x2160@2 为 1920x1080@2.0）" },
        "windowWidth": { "type": "integer", "minimum": 320, "maximum": 10000, "description": "窗口外框宽（--window-size）" },
        "windowHeight": { "type": "integer", "minimum": 240, "maximum": 10000, "description": "窗口外框高" },
        "screenLocation": { "type": "string", "enum": ["CENTER", "TOP_LEFT", "TOP_RIGHT", "BOTTOM_LEFT", "BOTTOM_RIGHT", "LEFT", "RIGHT", "CUSTOM"], "description": "窗口起始锚点（配合 windowX/windowY）" },
        "windowX": { "type": "integer" },
        "windowY": { "type": "integer" },
        "language": { "type": "string", "description": "如 en-US / zh-CN / de-DE（--fingerprint-locale，提供即锁定 languageManual）" },
        "timezone": { "type": "string", "description": "IANA 时区如 America/New_York / Asia/Shanghai（--fingerprint-timezone；显式给时默认锁定 timezoneManual）" },
        "autoTimezoneFromProxy": { "type": "boolean", "description": "是否按代理出口自动对齐时区（默认 true）" },
        "webRtc": { "type": "string", "enum": ["proxy", "disabled", "real"], "description": "WebRTC：proxy=按代理能力（默认）、disabled=禁非代理 UDP、real=允许直连" },
        "fingerprintNoise": { "type": "boolean", "description": "aliasmode --fingerprint-noise 裸开关（默认 true）" },
        "maxTouchPoints": { "type": "integer", "minimum": 0, "maximum": 10, "description": "最大触点数（0..10）" },
        "touchDeviceType": { "type": "string", "enum": ["auto", "laptop", "tablet"] },
        "locationMode": { "type": "string", "enum": ["ask", "autoIp", "manual", "deny"], "description": "定位策略：ask=原生询问（默认）、autoIp=跟随代理、manual=固定经纬度、deny=拒绝" },
        "latitude": { "type": "number", "minimum": -90, "maximum": 90 },
        "longitude": { "type": "number", "minimum": -180, "maximum": 180 },
        "webGlEnabled": { "type": "boolean", "description": "false 时 --disable-webgl" },
        "webGlVendor": { "type": "string", "description": "WebGL vendor 记录字段（当前参数层不下发）" },
        "webGlRenderer": { "type": "string", "description": "WebGL renderer 记录字段（当前参数层不下发）" },
        "startupUrl": { "type": "string", "description": "启动页，https:// 或 about:blank" },
        "searchEngine": { "type": "string", "enum": ["google", "baidu", "bing", "yandex", "duck"] },
        "headless": { "type": ["boolean", "null"], "description": "true=无头 / false=有头 / null=跟随全局" },
        "audioEnabled": { "type": "boolean", "description": "false 时 --mute-audio" },
        "imagesEnabled": { "type": "boolean", "description": "false 时 --blink-settings=imagesEnabled=false" },
        "ignoreTlsErrors": { "type": "boolean", "description": "true 时 --ignore-certificate-errors" },
        "portableCookies": { "type": "boolean" },
        "group": { "type": "string", "description": "分组 id 或分组名（须已存在，可先用 create_group）" },
        "proxyId": { "type": "string", "description": "绑定已有代理 id；传空串解绑" },
        "proxy": {
            "type": ["object", "null"],
            "description": "内联代理配置：提供时自动创建/复用代理记录并绑定",
            "properties": {
                "name": { "type": "string" },
                "protocol": { "type": "string", "enum": ["http", "https", "socks5", "socks4"] },
                "host": { "type": "string" },
                "port": { "type": "integer", "minimum": 1, "maximum": 65535 },
                "username": { "type": "string" },
                "password": { "type": "string" }
            },
            "required": ["host", "port"],
            "additionalProperties": false
        },
        "extraFields": {
            "type": "object",
            "description": "高级覆盖：Window 原生 JSON 字段白名单（禁止 id/seq/status 等只读字段）。",
            "additionalProperties": true
        }
    })
}

fn ref_schema() -> Value {
    json!({ "type": "string", "description": "窗口 id、seq（数字字符串）、精确名称或唯一 id 前缀" })
}

/// 全部工具清单。
#[must_use]
pub(crate) fn tool_definitions() -> Vec<Value> {
    let fp_props = fingerprint_spec_schema();
    let mut create_props = fp_props.clone();
    if let Some(m) = create_props.as_object_mut() {
        m.insert("count".into(), json!({ "type": "integer", "minimum": 1, "maximum": 50, "description": "批量创建个数（默认 1；多个时种子按序号递增）" }));
        m.insert("dryRun".into(), json!({ "type": "boolean", "description": "true 时只编译、对齐与预览，不写库、不创建代理" }));
        m.insert("templateId".into(), json!({ "type": "string", "description": "可选：窗口模板 id（用 list_templates 查询）。套用模板中的环境参数并为每个新窗口生成独立随机 seed；不复制模板来源的代理或备注。" }));
    }

    let mut update_props = Map::new();
    update_props.insert("windowId".into(), ref_schema());
    update_props.insert("patch".into(), {
        let mut p = fp_props.clone();
        p["description"] = json!("要修改的指纹参数子集（只需给想改的字段）；未传字段保持原值。换指纹建议改 seed（可选 regenerateFromSeed=true 重新按种子派生全套设备字段）。");
        p["additionalProperties"] = json!(false);
        if let Some(obj) = p.as_object_mut() {
            obj.insert("regenerateFromSeed".into(), json!({ "type": "boolean", "description": "true 且指定 seed 时，按新 seed 重新生成整套指纹后再叠加本次其他覆盖项" }));
        }
        p
    });

    let filter_props = json!({
        "query": { "type": "string", "description": "按名称/id/备注子串过滤（可空）" },
        "group": { "type": "string", "description": "分组 id 或分组名过滤（可空）" },
        "limit": { "type": "integer", "minimum": 1, "maximum": 200, "description": "最多返回条数，默认 50" }
    });

    let mut defs = vec![
        tool(
            "get_capabilities",
            "查询当前 MCP 环境能力：数据目录、宿主 OS、已解析内核路径与 flavor、MiniBlink DLL 可用性、支持的枚举值（屏幕预设/品牌/WebRTC/内核类型等）。定义参数前先调用可避免给出内核不支持的配置。",
            obj_schema(json!({}), &[]),
            true,
            false,
            true,
        ),
        tool(
            "preview_fingerprint",
            "【只预览，不写库】按给定指纹参数派生并校验，返回：模型校验错误/提示、真实下发内核的 launchArgs（或 MiniBlink 宿主 argv）、Expected 指纹（UA/CPU/内存/屏幕/时区/语言/GPU 等）、自洽性报告与 notes。在 create_window / update_window 前先预览可避免写坏参数。",
            obj_schema(fp_props, &[]),
            true,
            false,
            true,
        ),
        tool(
            "create_window",
            "创建指纹浏览器环境并持久化到本地加密 store。支持语义化指纹参数（seed、OS、CPU、内存、屏幕预设、语言、时区、WebRTC、定位、品牌、代理内联或已有 proxyId 等）。默认 dryRun=false 直接落盘；失败时不留下半截窗口。返回创建后的环境、Expected 指纹、真实下发参数和生效提示。",
            obj_schema(create_props, &[]),
            false,
            false,
            false,
        ),
        tool(
            "update_window",
            "局部更新已有环境的指纹参数（patch 只写要改的字段）。若修改了影响启动的指纹参数且环境正在运行，会返回 needsRestart=true 提示先 close 再 open。",
            obj_schema(Value::Object(update_props), &["windowId", "patch"]),
            false,
            false,
            true,
        ),
        tool(
            "list_windows",
            "列出已保存的指纹浏览器环境摘要（含核心指纹参数与绑定的代理信息，不含代理密码）。",
            obj_schema(filter_props, &[]),
            true,
            false,
            true,
        ),
        tool(
            "get_window",
            "读取单个环境的完整配置、Expected 指纹、自洽摘要、真实下发参数与当前运行态。",
            obj_schema(json!({ "windowId": ref_schema() }), &["windowId"]),
            true,
            false,
            true,
        ),
        tool(
            "delete_window",
            "删除指定环境（先关闭正在运行的实例）。默认软删除：将 profile 压缩到 trash/<id>.tar.gz 并删除未压缩目录后移入回收站，可用 restore_windows 解压恢复；传 permanent=true 或 removeProfile=true 时彻底删除记录并清理 profile 目录与 trash/<id>.tar.gz（不生成 archives 归档）。",
            obj_schema(
                json!({
                    "windowId": ref_schema(),
                    "permanent": { "type": "boolean", "description": "是否跳过回收站立即彻底删除（默认 false 软删除压缩暂存 profile 到 trash/<id>.tar.gz）；传 true 或 removeProfile=true 时彻底删除" },
                    "removeProfile": { "type": "boolean", "description": "是否彻底删除记录并直接清理本地 profile 目录与 trash/<id>.tar.gz（默认 false 软删除压缩暂存；传 true 连同记录一并彻底删除，不生成 archives 归档）" },
                }),
                &["windowId"],
            ),
            false,
            true,
            false,
        ),
        tool(
            "list_proxies",
            "列出已保存的代理（只显示是否有凭据，不返回密码明文）。",
            obj_schema(json!({}), &[]),
            true,
            false,
            true,
        ),
        tool(
            "create_proxy",
            "创建代理记录（http / https / socks5 / socks4），落库前校验 host/port/protocol；可在 create_window/update_window 的 proxy 内联参数中一并创建并绑定。",
            obj_schema(
                json!({
                    "name": { "type": "string" },
                    "protocol": { "type": "string", "enum": ["http", "https", "socks5", "socks4"] },
                    "host": { "type": "string" },
                    "port": { "type": "integer", "minimum": 1, "maximum": 65535 },
                    "username": { "type": "string" },
                    "password": { "type": "string" },
                    "remark": { "type": "string" },
                }),
                &["host", "port"],
            ),
            false,
            false,
            false,
        ),
        tool(
            "list_groups",
            "列出环境分组。",
            obj_schema(json!({}), &[]),
            true,
            false,
            true,
        ),
        tool(
            "create_group",
            "创建环境分组（重名时返回已存在的分组，不重复建）。",
            obj_schema(
                json!({
                    "name": { "type": "string", "description": "分组名" },
                    "color": { "type": "string", "description": "可选颜色标记" },
                }),
                &["name"],
            ),
            false,
            false,
            true,
        ),
        tool(
            "open_window",
            "启动指纹环境（通过 Whorl 启动器真实拉起内核）。支持 headless 覆盖与 detach（后台独立存活，MCP 进程退出后窗口仍运行，用 close_window 关闭）。MiniBlink 内核不支持 verify。",
            obj_schema(
                json!({
                    "windowId": ref_schema(),
                    "headless": { "type": ["boolean", "null"], "description": "覆盖显示模式（不传则按窗口/全局设置）" },
                    "noActivate": { "type": "boolean", "description": "有头 Chrome 后台启动，尽量避免抢占前台焦点（默认 false）" },
                    "detach": { "type": "boolean", "default": true, "description": "默认 true：后台独立运行；false：随托管它的服务进程退出而关闭" },
                    "debugCdp": { "type": "boolean", "description": "仅显式排障时开启 CDP 端口（默认 false）" },
                }),
                &["windowId"],
            ),
            false,
            false,
            false,
        ),
        tool(
            "close_window",
            "关闭正在运行的指纹环境（终止内核或 MiniBlink 宿主进程并清理运行记录）。",
            obj_schema(json!({ "windowId": ref_schema() }), &["windowId"]),
            false,
            false,
            true,
        ),
        tool(
            "verify_window",
            "对 aliasmode-chromium 环境做「启动→真实读回指纹→与期望比对→关闭临时实例」的硬指标验收（仅 chrome 内核支持；MiniBlink 会明确报不支持）。",
            obj_schema(
                json!({
                    "windowId": ref_schema(),
                    "timeoutSeconds": { "type": "integer", "minimum": 10, "maximum": 180, "description": "超时秒数，默认 60" },
                    "keepRunning": { "type": "boolean", "description": "验收后保留实例运行（默认 false：只关自己新建的实例）" },
                }),
                &["windowId"],
            ),
            false,
            false,
            false,
        ),
    ];
    defs.extend(crate::trash_tools::trash_tool_defs());
    defs
}

/// 指纹参数定义工具集：借用远端 `McpService` 的 `store`/`manager`/`config` 工作。
pub(crate) struct ProfileCtx<'a> {
    service: &'a crate::service::McpService,
}

impl<'a> ProfileCtx<'a> {
    fn home(&self) -> &Path {
        &self.service.config.home
    }
    /// 首页资源 URI。
    pub const CAPABILITIES_URI: &'static str = "whorl://capabilities";
    /// 参数 schema 资源 URI。
    pub const SCHEMA_URI: &'static str = "whorl://fingerprint-schema";

    /// 执行一个工具（直接调用接口，供测试和 MCP 共用）。
    ///
    /// 返回值遵循 MCP 工具结果格式：`content` + `structuredContent` + `isError`。
    async fn call_tool(&self, name: &str, args: &Value, secrets: &[String]) -> Value {
        if !args.is_null() && !args.is_object() {
            return tool_err("arguments 必须是 JSON 对象");
        }
        let empty = Value::Object(Map::new());
        let a = if args.is_null() { &empty } else { args };
        match self.dispatch_tool(name, a).await {
            Ok(mut v) => {
                // 两种表示共用脱敏结果，避免 JSON 转义后的密码漏过明文匹配。
                crate::redact::redact_json_with_secrets(&mut v, secrets);
                tool_ok(v)
            }
            Err(msg) => tool_err(msg),
        }
    }

    async fn dispatch_tool(&self, name: &str, a: &Value) -> Result<Value, String> {
        match name {
            "get_capabilities" => Ok(self.capabilities()),
            "preview_fingerprint" => self.preview_fingerprint(a),
            "create_window" => self.create_window(a),
            "update_window" => self.update_window(a),
            "list_windows" => Ok(self.list_windows(a)),
            "get_window" => self.get_window(a),
            "delete_window" => self.delete_window(a).await,
            "list_proxies" => Ok(self.list_proxies()),
            "create_proxy" => self.create_proxy(a),
            "list_groups" => Ok(self.list_groups()),
            "create_group" => self.create_group(a),
            "open_window" => self.open_window(a).await,
            "close_window" => self.close_window(a).await,
            "verify_window" => self.verify_window(a).await,
            other => Err(format!("未知工具: {other}")),
        }
    }

    fn parse_spec(&self, v: &Value) -> Result<FingerprintSpec, String> {
        let mut obj = v
            .as_object()
            .cloned()
            .ok_or_else(|| "指纹参数必须是 JSON 对象".to_string())?;
        for k in ["count", "dryRun", "regenerateFromSeed", "templateId"] {
            obj.remove(k);
        }
        serde_json::from_value::<FingerprintSpec>(Value::Object(obj))
            .map_err(|e| format!("参数结构错误: {e}"))
    }

    fn group_lookup(&self) -> impl Fn(&str) -> Option<whorl_model::Group> + '_ {
        move |q| {
            self.service.store.get_group(q).or_else(|| {
                self.service
                    .store
                    .list_groups()
                    .into_iter()
                    .find(|g| g.name.eq_ignore_ascii_case(q))
            })
        }
    }

    fn capabilities(&self) -> Value {
        let kp = self.kernel_path_str();
        let flavor = if kp.is_empty() {
            "unknown".to_string()
        } else {
            whorl_kernel::detect_flavor_from_path(Path::new(&kp))
                .as_str()
                .to_string()
        };
        let mb_dll = whorl_miniblink_dll(self.home(), &kp);
        let presets: Vec<String> = whorl_fpgen::SCREEN_PRESETS
            .iter()
            .map(|s| s.key.to_string())
            .collect();
        json!({
            "server": "whorl-mcp",
            "version": env!("CARGO_PKG_VERSION"),
            "home": self.home().to_string_lossy(),
            "hostOs": std::env::consts::OS,
            "hostArch": std::env::consts::ARCH,
            "resolvedKernel": kp,
            "resolvedKernelFlavor": flavor,
            "miniblinkDllFound": mb_dll.as_ref().map(|p| p.to_string_lossy()),
            "supportedCoreTypes": ["chrome", "miniblink"],
            "kernelNotes": {
                "chrome": "aliasmode-chromium 159 原生 C++ persona，默认零 CDP（--load-extension 握手确认），支持 verify_window 真实读回比对。命令行只消费 seed/OS/语言/时区/CPU/内存/屏幕预设/噪声/WebRTC 等，userAgent/brand/WebGL 字符串等记录字段不直接变成命令行参数。",
                "miniblink": "MiniBlink 132 嵌入式 DLL（仅 Windows x64，需提供 mb132_x64.dll）。由 whorl 内置宿主加载，原生设置 UA，文档就绪后注入引导脚本并回读确认；无 CDP（不能 verify_window），不支持 Chrome 扩展。"
            },
            "options": {
                "osType": ["windows", "macos", "linux"],
                "screenPreset": presets,
                "brand": ["Chrome", "Edge", "Opera", "Vivaldi"],
                "webRtc": ["proxy", "disabled", "real"],
                "locationMode": ["ask", "autoIp", "manual", "deny"],
                "deviceMemory": [1, 2, 4, 8],
                "screenLocation": ["CENTER", "TOP_LEFT", "TOP_RIGHT", "BOTTOM_LEFT", "BOTTOM_RIGHT", "LEFT", "RIGHT", "CUSTOM"]
            },
            "runningSessions": self.current_running_ids(),
        })
    }

    fn kernel_path_str(&self) -> String {
        self.service
            .manager
            .kernel_path()
            .to_string_lossy()
            .into_owned()
    }
    fn current_running_ids(&self) -> Vec<String> {
        whorl_launcher::runtime::list_runtime(&self.home().to_string_lossy())
            .into_iter()
            .filter(|r| whorl_launcher::runtime::pid_alive(r.pid))
            .map(|r| r.window_id)
            .collect()
    }

    fn find_group(&self, q: &str) -> Option<whorl_model::Group> {
        let lookup = self.group_lookup();
        lookup(q)
    }

    fn preview_fingerprint(&self, a: &Value) -> Result<Value, String> {
        let spec = self.parse_spec(a)?;
        compile_and_preview_pure(&spec, None, &self.service.store, self.home())
    }

    fn create_window(&self, a: &Value) -> Result<Value, String> {
        let count = a.get("count").and_then(Value::as_i64).unwrap_or(1);
        if !(1..=50).contains(&count) {
            return Err(format!("count 必须在 1..50，收到 {count}"));
        }
        let dry_run = a.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
        let template = match a.get("templateId") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let tid = v
                    .as_str()
                    .ok_or_else(|| "templateId 必须是字符串".to_string())?;
                Some(crate::templates_tools::find_template_or_err(
                    &self.service.store,
                    tid,
                )?)
            }
        };
        if let Some(tpl) = &template {
            let spec = self.parse_spec(a)?;
            if dry_run {
                let (w, notes) =
                    crate::templates_tools::compile_with_template(self.service, &spec, tpl)?;
                return preview_template_window(
                    self.service,
                    w,
                    spec.proxy.clone(),
                    notes,
                    self.home(),
                );
            }
            return self.create_windows_from_template(&spec, count, tpl);
        }

        if dry_run {
            let spec = self.parse_spec(a)?;
            return compile_and_preview_pure(&spec, None, &self.service.store, self.home());
        }

        let spec = self.parse_spec(a)?;
        let cap = usize::try_from(count).unwrap_or(1);
        let explicit_dims = a.get("windowWidth").is_some()
            || a.get("windowHeight").is_some()
            || a.get("extraFields")
                .and_then(|e| e.get("windowWidth"))
                .is_some()
            || a.get("extraFields")
                .and_then(|e| e.get("windowHeight"))
                .is_some();

        // 先编译并校验全部候选窗口与内联代理，全部通过后再单次落盘。
        let mut compiled_list = Vec::with_capacity(cap);
        for idx in 0..count {
            let mut s = spec.clone();
            if let Some(base_seed) = spec.seed {
                s.seed = Some(base_seed + idx);
            }
            if count > 1
                && let Some(n) = &spec.name
            {
                s.name = Some(format!("{n} {}", idx + 1));
            }
            let compiled = compile_profile(
                None,
                &s,
                None,
                &|id| self.service.store.get_proxy(id),
                &|q| self.find_group(q),
            )
            .map_err(|e| format!("第 {} 个环境参数校验失败: {e}", idx + 1))?;
            compiled_list.push(compiled);
        }

        let (resolved_inline_proxy, pending_new_proxy) =
            match compiled_list.first().and_then(|c| c.inline_proxy.as_ref()) {
                Some(ps) => {
                    let (resolved, new_px) =
                        prepare_inline_proxy(ps, &self.service.store).map_err(|e| e.to_string())?;
                    (Some(resolved), new_px)
                }
                None => (None, None),
            };
        let created_proxy_id = pending_new_proxy.as_ref().map(|p| p.id.clone());

        let mut pending_windows = Vec::with_capacity(compiled_list.len());
        let mut meta = Vec::with_capacity(compiled_list.len());
        for compiled in compiled_list {
            let (mut w, proxy, align) = finalize_window_with_proxy(
                compiled.window,
                resolved_inline_proxy.as_ref(),
                &self.service.store,
            )
            .map_err(|e| e.to_string())?;
            if spec.seed.is_none() && !explicit_dims {
                let fp = whorl_fpgen::from_window(&w);
                let (nw, nh) = whorl_fpgen::natural_window_dims(
                    w.seed,
                    fp.screen_width,
                    fp.screen_height,
                    fp.avail_height,
                );
                w.window_width = nw;
                w.window_height = nh;
            }
            w.workspace_id = whorl_model::WORKSPACE_DEFAULT_ID.to_string();
            pending_windows.push(w);
            meta.push((proxy, align, compiled.notes));
        }

        let saved_windows = self
            .service
            .store
            .add_windows_with_proxy(pending_windows, pending_new_proxy)
            .map_err(|e| e.to_string())?;
        let persisted_new_proxy = created_proxy_id
            .as_deref()
            .and_then(|pid| self.service.store.get_proxy(pid));

        let mut created = Vec::with_capacity(saved_windows.len());
        for (idx, (saved, (proxy, align, notes))) in saved_windows.into_iter().zip(meta).enumerate()
        {
            let effective_proxy = if persisted_new_proxy.is_some() {
                persisted_new_proxy.as_ref()
            } else {
                proxy.as_ref()
            };
            let item_created_proxy_id = if idx == 0 {
                created_proxy_id.clone()
            } else {
                None
            };
            created.push(json!({
                "window": window_summary(&saved, effective_proxy),
                "preview": build_preview(&saved, effective_proxy, self.home()),
                "timezoneAlign": align,
                "createdProxyId": item_created_proxy_id,
                "notes": notes,
            }));
        }
        Ok(json!({ "created": created.len(), "items": created }))
    }

    /// `create_window(templateId=...)`：每个新窗口拥有独立 seed，不复制模板来源代理或备注。
    fn create_windows_from_template(
        &self,
        spec: &FingerprintSpec,
        count: i64,
        tpl: &whorl_model::WindowTemplate,
    ) -> Result<Value, String> {
        // 先编译并校验全部候选窗口与内联代理，确认无误后再单次落库，避免第 N 个失败留下半截窗口。
        let mut used_seeds = std::collections::HashSet::new();
        let template_dims = tpl.window_width > 0 || tpl.window_height > 0;
        let spec_dims = spec.window_width.is_some()
            || spec.window_height.is_some()
            || spec
                .extra_fields
                .as_ref()
                .is_some_and(|m| m.contains_key("windowWidth") || m.contains_key("windowHeight"));

        let mut candidates = Vec::with_capacity(usize::try_from(count).unwrap_or(1));
        for idx in 0..count {
            let mut s = spec.clone();
            if let Some(base_seed) = spec.seed {
                let mut next_seed = base_seed + idx;
                while !used_seeds.insert(next_seed) {
                    next_seed += 1;
                }
                s.seed = Some(next_seed);
            } else {
                let candidate = next_unique_random_seed(&used_seeds);
                used_seeds.insert(candidate);
                s.seed = Some(candidate);
            }
            if count > 1
                && let Some(n) = &spec.name
            {
                s.name = Some(format!("{n} {}", idx + 1));
            }
            let (mut w, notes) =
                crate::templates_tools::compile_with_template(self.service, &s, tpl)
                    .map_err(|e| format!("第 {} 个环境参数校验失败: {e}", idx + 1))?;
            if !spec_dims && !template_dims {
                let fp = whorl_fpgen::from_window(&w);
                let (nw, nh) = whorl_fpgen::natural_window_dims(
                    w.seed,
                    fp.screen_width,
                    fp.screen_height,
                    fp.avail_height,
                );
                w.window_width = nw;
                w.window_height = nh;
            }
            w.workspace_id = whorl_model::WORKSPACE_DEFAULT_ID.to_string();
            candidates.push((w, notes));
        }

        let (resolved_inline_proxy, pending_new_proxy) = match spec.proxy.as_ref() {
            Some(ps) => {
                let (resolved, new_px) =
                    prepare_inline_proxy(ps, &self.service.store).map_err(|e| e.to_string())?;
                (Some(resolved), new_px)
            }
            None => (None, None),
        };
        let created_proxy_id = pending_new_proxy.as_ref().map(|p| p.id.clone());

        let mut pending_windows = Vec::with_capacity(candidates.len());
        let mut meta = Vec::with_capacity(candidates.len());
        for (w, notes) in candidates {
            let (w, proxy, align) =
                finalize_window_with_proxy(w, resolved_inline_proxy.as_ref(), &self.service.store)
                    .map_err(|e| e.to_string())?;
            pending_windows.push(w);
            meta.push((proxy, align, notes));
        }

        let saved_windows = self
            .service
            .store
            .add_windows_with_proxy(pending_windows, pending_new_proxy)
            .map_err(|e| e.to_string())?;
        let persisted_new_proxy = created_proxy_id
            .as_deref()
            .and_then(|pid| self.service.store.get_proxy(pid));

        let mut created = Vec::with_capacity(saved_windows.len());
        for (idx, (saved, (proxy, align, notes))) in saved_windows.into_iter().zip(meta).enumerate()
        {
            let effective_proxy = if persisted_new_proxy.is_some() {
                persisted_new_proxy.as_ref()
            } else {
                proxy.as_ref()
            };
            let item_created_proxy_id = if idx == 0 {
                created_proxy_id.clone()
            } else {
                None
            };
            created.push(json!({
                "window": window_summary(&saved, effective_proxy),
                "preview": build_preview(&saved, effective_proxy, self.home()),
                "timezoneAlign": align,
                "createdProxyId": item_created_proxy_id,
                "notes": notes,
            }));
        }
        Ok(json!({ "created": created.len(), "items": created }))
    }

    fn update_window(&self, a: &Value) -> Result<Value, String> {
        let ref_str = a
            .get("windowId")
            .and_then(Value::as_str)
            .ok_or("缺少必填参数 windowId")?;
        let cur = resolve_window_ref(&self.service.store, ref_str)?;
        let patch_v = a.get("patch").cloned().unwrap_or_else(|| json!({}));
        if !patch_v.is_object() {
            return Err("patch 必须是 JSON 对象".to_string());
        }
        let regenerate = patch_v
            .get("regenerateFromSeed")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let spec = self
            .parse_spec(&patch_v)
            .map_err(|e| format!("patch 解析失败（未修改任何字段）: {e}"))?;

        // 若 regenerateFromSeed=true 且给了 seed，先按新 seed 重派生基础字段（非手动项），再编译 patch。
        let base_for_compile = if regenerate && spec.seed.is_some() {
            let mut b = cur.clone();
            let fp = whorl_fpgen::generate(&b.os_type, spec.seed.unwrap_or(b.seed));
            whorl_fpgen::apply(&mut b, &fp);
            // 新 seed 派生的时区/语言允许后续自动对齐或显式覆盖。
            b.timezone_manual = false;
            b.language_manual = false;
            b
        } else {
            cur.clone()
        };

        let compiled = compile_profile(
            Some(&base_for_compile),
            &spec,
            Some(&cur.id),
            &|id| self.service.store.get_proxy(id),
            &|q| self.find_group(q),
        )
        .map_err(|e| format!("{e}（未落盘）"))?;
        if self.service.store.settings().lock_proxy_fingerprint() {
            use whorl_model::lock as lock_guard;
            if compiled.inline_proxy.is_some() || compiled.window.proxy_id != cur.proxy_id {
                return Err(lock_guard::PROXY_LOCK_MESSAGE.to_string());
            }
            if lock_guard::fingerprint_changed(&cur, &compiled.window) {
                return Err(lock_guard::FINGERPRINT_LOCK_MESSAGE.to_string());
            }
        }
        let cur_id = cur.id.clone();
        let (w, proxy, created_proxy_id, align) = finalize_with_proxy(
            compiled.window,
            compiled.inline_proxy,
            &self.service.store,
            true,
        )
        .map_err(|e| format!("{e}（未落盘）"))?;
        let (patched, found) = self
            .service
            .store
            .patch_window(&cur_id, |dst| *dst = w.clone())
            .map_err(|e| e.to_string())?;
        let saved = patched.ok_or_else(|| {
            let _ = found;
            "窗口不存在（并发删除？）".to_string()
        })?;
        let changed = changed_launch_fields(&cur, &saved);
        let running = is_window_running(self.home(), &saved.id);
        let mut notes = compiled.notes;
        if !changed.is_empty() && running {
            notes.push(format!(
                "环境当前正在运行，以下指纹参数只在重新启动后生效: {}",
                changed.join(", ")
            ));
        }
        Ok(json!({
            "window": window_summary(&saved, proxy.as_ref()),
            "preview": build_preview(&saved, proxy.as_ref(), self.home()),
            "timezoneAlign": align,
            "createdProxyId": created_proxy_id,
            "needsRestart": !changed.is_empty() && running,
            "changedLaunchFields": changed,
            "notes": notes,
        }))
    }

    fn list_windows(&self, a: &Value) -> Value {
        let q = a
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let group_filter = a.get("group").and_then(Value::as_str).unwrap_or("");
        let group_id = self.find_group(group_filter).map(|g| g.id);
        let limit = a
            .get("limit")
            .and_then(Value::as_i64)
            .unwrap_or(50)
            .clamp(1, 200) as usize;
        let running = self.current_running_ids();
        let mut out = Vec::new();
        for w in self.service.store.list_windows() {
            if !q.is_empty()
                && !w.name.to_ascii_lowercase().contains(&q)
                && !w.id.to_ascii_lowercase().contains(&q)
                && !w.remark.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            if let Some(gid) = &group_id
                && &w.group_id != gid
            {
                continue;
            } else if !group_filter.is_empty() && group_id.is_none() {
                continue;
            }
            let proxy = self.service.store.get_proxy(&w.proxy_id);
            let mut s = window_summary(&w, proxy.as_ref());
            if let Some(obj) = s.as_object_mut() {
                obj.insert("isRunning".into(), json!(running.contains(&w.id)));
            }
            out.push(s);
            if out.len() >= limit {
                break;
            }
        }
        json!({ "count": out.len(), "items": out })
    }

    fn get_window(&self, a: &Value) -> Result<Value, String> {
        let ref_str = a
            .get("windowId")
            .and_then(Value::as_str)
            .ok_or("缺少必填参数 windowId")?;
        let w = resolve_window_ref(&self.service.store, ref_str)?;
        let proxy = self.service.store.get_proxy(&w.proxy_id);
        let mut summary = window_summary(&w, proxy.as_ref());
        let running = is_window_running(self.home(), &w.id);
        if let Some(obj) = summary.as_object_mut() {
            obj.insert("isRunning".into(), json!(running));
        }
        Ok(json!({
            "window": summary,
            "preview": build_preview(&w, proxy.as_ref(), self.home()),
            "notes": default_notes_for(&w),
        }))
    }

    async fn delete_window(&self, a: &Value) -> Result<Value, String> {
        let ref_str = a
            .get("windowId")
            .and_then(Value::as_str)
            .ok_or("缺少必填参数 windowId")?;
        let w = resolve_window_ref(&self.service.store, ref_str)?;
        let remove_profile = a
            .get("removeProfile")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let permanent =
            a.get("permanent").and_then(Value::as_bool).unwrap_or(false) || remove_profile;
        self.service
            .store
            .with_data(|data| whorl_launcher::check_profile(&data.windows, &w.id))?;
        self.close_if_running(&w.id).await?;
        if !permanent {
            let home = self.home().to_path_buf();
            let store = self.service.store.clone();
            let id = w.id.clone();
            let name = w.name.clone();
            return tokio::task::spawn_blocking(move || -> Result<Value, String> {
                let pending = prepare_profile_trash(&home, &id)?;
                let (Some(trashed), true) = store
                    .trash_window(&id, whorl_model::now_millis().max(1))
                    .map_err(|e| e.to_string())?
                else {
                    return Err(format!("窗口 {id} 不存在或已在回收站中"));
                };
                let deleted_at = trashed.deleted_at;
                let (compressed, profile_bytes) = pending.commit();
                Ok(json!({
                    "deleted": true,
                    "trashed": true,
                    "deletedAt": deleted_at,
                    "id": id,
                    "name": name,
                    "profileBytes": profile_bytes,
                    "profileRemoved": compressed,
                }))
            })
            .await
            .map_err(|e| format!("软删 profile 任务异常中止: {e}"))?;
        }
        let home = self.home().to_path_buf();
        let id = w.id.clone();
        let store = self.service.store.clone();
        let (profile_removed, freed_bytes, deleted) =
            tokio::task::spawn_blocking(move || -> Result<_, String> {
                let (dir_existed, _) = profile_info(&profile_dir(&home, &id));
                let archive_existed = trash_archive_path(&home, &id).is_file();
                let freed_bytes = purge_window_artifacts(&home, &id)?;
                let deleted = store.delete_window(&id).map_err(|e| e.to_string())?;
                Ok((dir_existed || archive_existed, freed_bytes, deleted))
            })
            .await
            .map_err(|e| format!("清理 profile 任务异常中止: {e}"))??;
        Ok(json!({
            "deleted": deleted,
            "trashed": false,
            "id": w.id,
            "name": w.name,
            "profileRemoved": profile_removed,
            "freedBytes": freed_bytes,
        }))
    }

    fn list_proxies(&self) -> Value {
        let items: Vec<Value> = self
            .service
            .store
            .list_proxies()
            .iter()
            .map(proxy_summary)
            .collect();
        json!({ "count": items.len(), "items": items })
    }

    fn create_proxy(&self, a: &Value) -> Result<Value, String> {
        let mut p = whorl_model::Proxy {
            name: a
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            protocol: a
                .get("protocol")
                .and_then(Value::as_str)
                .unwrap_or("http")
                .to_string(),
            host: a
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            port: a.get("port").and_then(Value::as_i64).unwrap_or(0),
            username: a
                .get("username")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            password: a
                .get("password")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            remark: a
                .get("remark")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            ..whorl_model::Proxy::default()
        };
        if p.name.trim().is_empty() {
            p.name = format!("Proxy-{}:{}", p.host.trim(), p.port);
        }
        whorl_model::proxyvalidate::validate_proxy(&mut p).map_err(|e| e.to_string())?;
        let saved = self.service.store.add_proxy(p).map_err(|e| e.to_string())?;
        Ok(json!({ "proxy": proxy_summary(&saved) }))
    }

    fn list_groups(&self) -> Value {
        let items: Vec<Value> = self
            .service
            .store
            .list_groups()
            .iter()
            .map(|g| {
                let cnt = self
                    .service
                    .store
                    .list_windows()
                    .iter()
                    .filter(|w| w.group_id == g.id)
                    .count();
                json!({ "id": g.id, "name": g.name, "color": g.color, "windowCount": cnt })
            })
            .collect();
        json!({ "count": items.len(), "items": items })
    }

    fn create_group(&self, a: &Value) -> Result<Value, String> {
        let name = a.get("name").and_then(Value::as_str).unwrap_or("").trim();
        if name.is_empty() {
            return Err("分组 name 不能为空".to_string());
        }
        if let Some(g) = self.find_group(name) {
            return Ok(
                json!({ "existed": true, "group": { "id": g.id, "name": g.name, "color": g.color } }),
            );
        }
        let color = a
            .get("color")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let g = self
            .service
            .store
            .add_group(whorl_model::Group {
                name: name.to_string(),
                color,
                ..whorl_model::Group::default()
            })
            .map_err(|e| e.to_string())?;
        Ok(json!({ "existed": false, "group": { "id": g.id, "name": g.name, "color": g.color } }))
    }

    async fn open_window(&self, a: &Value) -> Result<Value, String> {
        let ref_str = a
            .get("windowId")
            .and_then(Value::as_str)
            .ok_or("缺少必填参数 windowId")?;
        let mut w = resolve_window_ref(&self.service.store, ref_str)?;
        self.service
            .store
            .with_data(|data| whorl_launcher::check_profile(&data.windows, &w.id))?;
        if w.core_type != whorl_model::core_type::MINIBLINK {
            // Chrome：先确认内核存在，给出可执行的安装提示。
            let kp = self.kernel_path_str();
            let kpath = if kp.is_empty() {
                std::path::PathBuf::new()
            } else {
                PathBuf::from(&kp)
            };
            if !kpath.is_file() {
                return Err(format!(
                    "未找到 Chromium 内核可执行文件（当前解析为 {:?}）。请先用 `whorl kernel install 159.0.8154.34` 安装或设置 WHORL_KERNEL。",
                    kpath
                ));
            }
        }
        let headless_override = a.get("headless").and_then(Value::as_bool);
        if let Some(h) = headless_override {
            w.headless = Some(h);
        }
        let headless = w.headless.unwrap_or(self.service.store.settings().headless);
        let mut opts = open_window_options(a, headless)?;
        let px = if w.proxy_id.is_empty() {
            None
        } else {
            self.service.store.get_proxy(&w.proxy_id)
        };
        if !w.proxy_id.is_empty() && px.is_none() {
            return Err(format!(
                "绑定的代理 {} 不存在，拒绝无代理启动以防泄露真实 IP",
                w.proxy_id
            ));
        }

        // 网络链路：经 server 的网络线程执行 registry.ensure，真正启动本地 relay 转发器，
        // 避免 plan 产生 socks5://127.0.0.1:auto，同时保持 async future 为 Send。
        let st_net = self.service.store.network_state();
        let (res, net_err) = whorl_net::ensure_network(st_net.clone(), px.clone()).await;
        if net_err.is_some() && (st_net.mode == whorl_model::network::RELAY || px.is_some()) {
            return Err(format!(
                "网络链路未就绪，拒绝启动以防泄露真实 IP: {}",
                net_err.unwrap_or_default()
            ));
        }
        if let Ok(host) = std::env::var("WHORL_MINIBLINK_HOST")
            && !host.trim().is_empty()
        {
            opts.miniblink_host_bin = Some(PathBuf::from(host));
        }
        opts.route = Some(res.kernel_route());

        let geo_env = whorl_launcher::risk::RiskEnv {
            preopen_locale_align: true,
            ..whorl_launcher::risk::RiskEnv::new(self.service.store.clone())
        };
        w = whorl_launcher::risk::align_for_launch_checked(
            &geo_env,
            &w,
            px.as_ref(),
            Some(&res),
            None,
        )
        .await?;

        let sess = self
            .service
            .manager
            .open(&w, px.as_ref(), opts)
            .await
            .map_err(|e| e.to_string())?;
        let _ = self.service.store.patch_window(&w.id, |x| {
            x.status = whorl_model::status::RUNNING.to_string();
            x.last_open_at = whorl_model::now_millis();
        });
        let mut out = json!({
            "windowId": w.id,
            "pid": sess.pid,
            "port": sess.port,
            "version": sess.version,
            "headless": headless,
            "injectionMode": sess.injection_mode,
            "injectVia": sess.inject_via(),
            "warnings": sess.warnings,
            "networkWarnings": net_err.map(|e| e.to_string()),
        });
        if sess.port > 0 {
            out["cdpUrl"] = json!(format!("http://127.0.0.1:{}/json/version", sess.port));
        }
        Ok(out)
    }

    async fn close_if_running(&self, id: &str) -> Result<(), String> {
        match self.service.manager.close(id).await {
            Ok(()) | Err(whorl_launcher::LauncherError::WindowNotRunning(_)) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }

    async fn close_window(&self, a: &Value) -> Result<Value, String> {
        let ref_str = a
            .get("windowId")
            .and_then(Value::as_str)
            .ok_or("缺少必填参数 windowId")?;
        let w = resolve_window_ref(&self.service.store, ref_str)?;
        let existed = is_window_running(self.home(), &w.id);
        self.close_if_running(&w.id).await?;
        let _ = self.service.store.patch_window(&w.id, |x| {
            x.status = whorl_model::status::IDLE.to_string();
        });
        Ok(json!({ "closed": w.id, "status": "idle", "wasRunning": existed }))
    }

    async fn verify_window(&self, a: &Value) -> Result<Value, String> {
        let ref_str = a
            .get("windowId")
            .and_then(Value::as_str)
            .ok_or("缺少必填参数 windowId")?;
        let w = resolve_window_ref(&self.service.store, ref_str)?;
        self.service
            .store
            .with_data(|data| whorl_launcher::check_profile(&data.windows, &w.id))?;
        if w.core_type == whorl_model::core_type::MINIBLINK {
            return Err("MiniBlink 无 CDP 读回通道，不支持 verify_window；请用 open_window 启动后在页面内人工核对，或用 chrome 内核验收。".to_string());
        }
        let kp = self.kernel_path_str();
        if kp.is_empty() || !Path::new(&kp).is_file() {
            return Err("未找到 Chromium 内核可执行文件，无法执行 verify_window（请先 whorl kernel install）".to_string());
        }
        let timeout_sec = a
            .get("timeoutSeconds")
            .and_then(Value::as_i64)
            .unwrap_or(60)
            .clamp(10, 180);
        let timeout = Duration::from_secs(timeout_sec as u64);
        let keep = a
            .get("keepRunning")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let px = if w.proxy_id.is_empty() {
            None
        } else {
            self.service.store.get_proxy(&w.proxy_id)
        };
        let st_net = self.service.store.network_state();
        let res = whorl_net::plan(&st_net, px.as_ref(), None);
        let opts = whorl_launcher::OpenOptions::default()
            .with_headless(true)
            .with_debug_cdp(true)
            .with_ready_timeout(timeout);
        let mut opts = opts;
        opts.route = Some(res.kernel_route());

        let fut = self.service.manager.adopt_or_open(&w, px.as_ref(), opts);
        let (sess, own, warn) = tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| format!("启动超时（{timeout_sec}s）"))?
            .map_err(|e| e.to_string())?;

        let fp = whorl_fpgen::from_window(&w);
        let proxy_tz = px.as_ref().map(|p| p.timezone.clone()).unwrap_or_default();
        let read_res = tokio::time::timeout(timeout, whorl_launcher::verify_session(&sess)).await;

        let mut closed_own = false;
        if own.owned && (!keep) {
            self.service
                .manager
                .close_owned(&w.id, own)
                .await
                .map_err(|e| e.to_string())?;
            closed_own = true;
        }

        let actual = read_res
            .map_err(|_| format!("指纹读回超时（{timeout_sec}s）"))?
            .map_err(|e| e.to_string())?;
        let rows = whorl_launcher::compare_with_proxy(&w, &fp, &actual, &proxy_tz);
        let (pass, total) = whorl_launcher::count_hard(&rows);
        let summary = whorl_launcher::summarize(&rows);
        let failed_rows: Vec<Value> = rows
            .iter()
            .filter(|r| !r.pass)
            .map(|r| json!({
                "field": r.field, "expected": r.expected, "actual": r.actual, "hard": r.hard, "note": r.note
            }))
            .collect();
        Ok(json!({
            "pass": pass,
            "hardTotal": total,
            "hardPass": pass,
            "hardFail": total.saturating_sub(pass),
            "ok": total == pass,
            "summary": summary,
            "failedRows": failed_rows,
            "openWarning": warn,
            "closedTemporaryInstance": closed_own,
        }))
    }
}

fn open_window_options(a: &Value, headless: bool) -> Result<whorl_launcher::OpenOptions, String> {
    let detach = match a.get("detach") {
        None => true,
        Some(Value::Bool(v)) => *v,
        Some(_) => return Err("detach 必须是布尔值".into()),
    };
    Ok(whorl_launcher::OpenOptions::default()
        .with_headless(headless)
        .with_no_activate(
            a.get("noActivate")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        )
        .with_detach(detach)
        .with_ready_timeout(Duration::from_secs(45))
        .with_debug_cdp(a.get("debugCdp").and_then(Value::as_bool).unwrap_or(false)))
}

fn default_notes_for(w: &whorl_model::Window) -> Vec<String> {
    if w.core_type == whorl_model::core_type::MINIBLINK {
        vec!["MiniBlink 内核：无 CDP，verify_window 不支持；需放置 mb132_x64.dll。".to_string()]
    } else {
        vec![
            "aliasmode-chromium 只按 seed、宿主 OS、语言、时区、屏幕预设等原生参数下发指纹；记录的 userAgent/WebGL 字符串等不直接变成命令行参数。".to_string(),
        ]
    }
}

fn changed_launch_fields(old: &whorl_model::Window, new: &whorl_model::Window) -> Vec<String> {
    whorl_launcher::window_patch::LAUNCH_FIELD_NAMES
        .iter()
        .filter(|k| {
            let a = serde_json::to_value(old)
                .ok()
                .and_then(|v| v.get(**k).cloned());
            let b = serde_json::to_value(new)
                .ok()
                .and_then(|v| v.get(**k).cloned());
            a != b
        })
        .map(|k| (*k).to_string())
        .collect()
}

fn is_window_running(home: &Path, id: &str) -> bool {
    whorl_launcher::runtime::list_runtime(&home.to_string_lossy())
        .iter()
        .any(|r| r.window_id == id && whorl_launcher::runtime::pid_alive(r.pid))
}

fn whorl_miniblink_dll(home: &Path, resolved_kernel: &str) -> Option<PathBuf> {
    let explicit = std::env::var("WHORL_MINIBLINK_DLL").unwrap_or_default();
    let rk = if resolved_kernel.is_empty() {
        PathBuf::new()
    } else {
        PathBuf::from(resolved_kernel)
    };
    let candidates = [rk.clone(), whorl_kernel::kernel_root_dir(home)];
    for c in candidates {
        if c.as_os_str().is_empty() {
            continue;
        }
        // 直接复用 launcher 查找（这里写一层薄的本地递归查找避免 launcher 私有函数不可见）。
        if let Some(p) = find_mb_dll(&c) {
            return Some(p);
        }
    }
    if !explicit.is_empty() && Path::new(&explicit).is_file() {
        return Some(PathBuf::from(explicit));
    }
    None
}

fn find_mb_dll(dir: &Path) -> Option<PathBuf> {
    if dir.is_file() {
        let n = dir.file_name()?.to_string_lossy().to_ascii_lowercase();
        return (n == "mb132_x64.dll" || (n.ends_with(".dll") && n.contains("miniblink")))
            .then(|| dir.to_path_buf());
    }
    let rd = std::fs::read_dir(dir).ok()?;
    let mut subs = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() {
            let n = p.file_name()?.to_string_lossy().to_ascii_lowercase();
            if n == "mb132_x64.dll" {
                return Some(p);
            }
            if n.ends_with(".dll") && n.contains("miniblink") {
                subs.push(p);
            }
        } else if p.is_dir()
            && let Some(found) = find_mb_dll(&p)
        {
            return Some(found);
        }
    }
    subs.into_iter().next()
}

fn next_unique_random_seed(used: &std::collections::HashSet<i64>) -> i64 {
    loop {
        let candidate = crate::profile::random_seed();
        if !used.contains(&candidate) {
            return candidate;
        }
    }
}

fn preview_template_window(
    service: &McpService,
    w: whorl_model::Window,
    inline_proxy: Option<crate::profile::ProxySpec>,
    notes: Vec<String>,
    home: &Path,
) -> Result<Value, String> {
    let (w, proxy, _created_proxy_id, align) =
        finalize_with_proxy(w, inline_proxy, &service.store, false).map_err(|e| e.to_string())?;
    let mut preview = build_preview(&w, proxy.as_ref(), home);
    if let Some(obj) = preview.as_object_mut() {
        obj.insert("valid".into(), json!(true));
        obj.insert(
            "proxySummary".into(),
            proxy.as_ref().map(proxy_summary).unwrap_or(Value::Null),
        );
        obj.insert(
            "timezoneAlign".into(),
            serde_json::to_value(&align).unwrap_or(Value::Null),
        );
        obj.insert("notes".into(), json!(notes));
        obj.insert("window".into(), window_summary(&w, proxy.as_ref()));
    }
    Ok(preview)
}

fn compile_and_preview_pure(
    spec: &FingerprintSpec,
    base: Option<&whorl_model::Window>,
    store: &whorl_store::Store,
    home: &Path,
) -> Result<Value, String> {
    let compiled = compile_profile(
        base,
        spec,
        base.map(|b| b.id.as_str()),
        &|id| store.get_proxy(id),
        &|q| {
            store.get_group(q).or_else(|| {
                store
                    .list_groups()
                    .into_iter()
                    .find(|g| g.name.eq_ignore_ascii_case(q))
            })
        },
    )
    .map_err(|e| e.to_string())?;
    // 预览模式不真正写代理，但复用同一个代理校验与对齐逻辑（用一个不持久化的轻量方式）。
    // 注意：finalize_with_proxy 在 persist_proxy=false 时不写盘。
    let (w, proxy, _created_proxy_id, align) =
        finalize_with_proxy(compiled.window, compiled.inline_proxy.clone(), store, false)
            .map_err(|e| e.to_string())?;
    let mut preview = build_preview(&w, proxy.as_ref(), home);
    if let Some(obj) = preview.as_object_mut() {
        obj.insert("valid".into(), json!(true));
        obj.insert(
            "wouldCreateProxy".into(),
            json!(spec.proxy.is_some() && proxy.as_ref().is_some_and(|p| p.id.is_empty())),
        );
        obj.insert(
            "proxySummary".into(),
            proxy.as_ref().map(proxy_summary).unwrap_or(Value::Null),
        );
        obj.insert(
            "timezoneAlign".into(),
            serde_json::to_value(&align).unwrap_or(Value::Null),
        );
        obj.insert("notes".into(), json!(compiled.notes));
        obj.insert("window".into(), window_summary(&w, proxy.as_ref()));
    }
    Ok(preview)
}

const INSTRUCTIONS: &str = "\
Whorl 指纹浏览器环境 MCP。核心原则：
1. 先用 get_capabilities 查看宿主 OS、内核 flavor、屏幕预设与运行态；
2. 指纹参数通过 seed（种子派生）、screenPreset（分辨率档位）、language、timezone、webRtc、fingerprintNoise 等字段表达。aliasmode-chromium 只下发自己的原生参数，不要把仅记录用的 userAgent/WebGL 字符串当作一定能改变页面读回值的参数——preview_fingerprint 会返回真实 launchArgs 与 notes，请据此确认；
3. 写库前优先 preview_fingerprint（不写库、不创建代理）；确认后用 create_window / update_window；
4. 用 open_window 启动、close_window 关闭；chrome 内核可用 verify_window 做真实指纹读回验收，MiniBlink 内核无 CDP 不支持 verify_window。";

fn tool_ok(structured: Value) -> Value {
    let text = serde_json::to_string_pretty(&structured).unwrap_or_else(|_| "{}".to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "isError": false
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    let msg = message.into();
    json!({
        "content": [{ "type": "text", "text": msg }],
        "isError": true
    })
}

/// 是否为本模块提供的指纹参数工具名。
pub(crate) fn is_profile_tool(name: &str) -> bool {
    crate::trash_tools::is_trash_tool(name)
        || matches!(
            name,
            "get_capabilities"
                | "preview_fingerprint"
                | "create_window"
                | "update_window"
                | "list_windows"
                | "get_window"
                | "delete_window"
                | "list_proxies"
                | "create_proxy"
                | "list_groups"
                | "create_group"
                | "open_window"
                | "close_window"
                | "verify_window"
        )
}

/// 执行一个指纹参数或回收站工具（MCP 结果格式：content + structuredContent + isError）。
pub(crate) async fn execute(
    service: &McpService,
    name: &str,
    args: &Value,
    secrets: &[String],
) -> Value {
    if crate::trash_tools::is_trash_tool(name) {
        return crate::trash_tools::call_trash_tool(service, name, args, secrets).await;
    }
    let ctx = ProfileCtx { service };
    ctx.call_tool(name, args, secrets).await
}

/// 本模块提供的 MCP 资源（指南 / 能力 / 参数 Schema）。
pub(crate) fn resource_definitions() -> Vec<crate::protocol::ResourceDef> {
    vec![
        crate::protocol::ResourceDef {
            uri: "whorl://guide/profile".to_string(),
            name: "Whorl 指纹参数定义指南".to_string(),
            description: "AI 定义、预览与校验指纹环境参数的工作流与生效边界".to_string(),
            mime_type: "text/markdown".to_string(),
        },
        crate::protocol::ResourceDef {
            uri: ProfileCtx::CAPABILITIES_URI.to_string(),
            name: "Whorl MCP 能力与约束".to_string(),
            description: "内核、平台、枚举值与 aliasmode 参数层实际下发能力说明".to_string(),
            mime_type: "application/json".to_string(),
        },
        crate::protocol::ResourceDef {
            uri: ProfileCtx::SCHEMA_URI.to_string(),
            name: "指纹参数 JSON Schema".to_string(),
            description: "create_window / preview_fingerprint 的完整参数 Schema 与说明".to_string(),
            mime_type: "application/json".to_string(),
        },
    ]
}

/// 读取本模块资源（返回 (mimeType, text)；非本模块资源返回 None）。
pub(crate) fn read_resource(service: &McpService, uri: &str) -> Option<(String, String)> {
    let ctx = ProfileCtx { service };
    match uri {
        "whorl://guide/profile" => Some(("text/markdown".to_string(), INSTRUCTIONS.to_string())),
        ProfileCtx::CAPABILITIES_URI => Some((
            "application/json".to_string(),
            serde_json::to_string_pretty(&ctx.capabilities()).unwrap_or_default(),
        )),
        ProfileCtx::SCHEMA_URI => Some((
            "application/json".to_string(),
            serde_json::to_string_pretty(&fingerprint_spec_schema()).unwrap_or_default(),
        )),
        _ => None,
    }
}

#[test]
fn open_window_honors_detach_and_defaults_to_background() {
    let options = |args: Value| open_window_options(&args, true);
    assert!(options(json!({})).unwrap().detach);
    assert!(options(json!({"detach": true})).unwrap().detach);
    assert!(!options(json!({"detach": false})).unwrap().detach);
    assert!(options(json!({"detach": "false"})).is_err());
}
