//! MCP 模板与相似度工具：`check_similarity` / `list_templates` / `create_template` 及模板查找辅助。

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use whorl_consistency::{DEFAULT_SIMILARITY_THRESHOLD, check_window_similarity};
use whorl_model::{Window, WindowTemplate, canonicalize_keys};

use crate::profile::{
    FingerprintSpec, ProxySpec, compile_profile, finalize_with_proxy, random_seed,
    resolve_window_ref,
};
use crate::service::McpService;

/// `WindowTemplate` 原生字段（不含 id / 时间戳）。
const NATIVE_TEMPLATE_INPUT_KEYS: &[&str] = &[
    "name",
    "description",
    "osType",
    "coreType",
    "brand",
    "screenPreset",
    "windowWidth",
    "windowHeight",
    "deviceCpu",
    "deviceMemory",
    "languageView",
    "timezone",
    "autoTimezoneFromProxy",
    "webRtc",
    "fingerprintNoise",
    "location",
    "linkEngine",
    "startupUrl",
    "groupId",
    "headless",
    "hostGpu",
    "hideMediaDevices",
    "allowedLocalFonts",
];

fn tool(
    name: &str,
    description: &str,
    input_schema: Value,
    read_only: bool,
    idempotent: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "title": name,
            "readOnlyHint": read_only,
            "destructiveHint": false,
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

fn create_template_schema() -> Value {
    let mut props = json!({
        "osType": { "type": "string", "enum": ["windows", "macos", "linux"] },
        "coreType": { "type": "string", "enum": ["chrome", "miniblink"] },
        "brand": { "type": "string", "enum": ["Chrome", "Edge", "Opera", "Vivaldi"] },
        "cpuCores": { "type": "integer", "minimum": 1, "maximum": 128 },
        "deviceMemory": { "type": "integer", "enum": [1, 2, 4, 8] },
        "screenPreset": { "type": "string", "enum": ["1920x1080", "2560x1440", "2048x1152", "3840x2160", "3840x2160@2"] },
        "windowWidth": { "type": "integer", "minimum": 320, "maximum": 10000 },
        "windowHeight": { "type": "integer", "minimum": 240, "maximum": 10000 },
        "language": { "type": "string", "description": "语言（如 ja-JP），等价于 languageView" },
        "timezone": { "type": "string" },
        "autoTimezoneFromProxy": { "type": "boolean" },
        "webRtc": { "type": "string", "enum": ["proxy", "disabled", "real", "webRtcProxy", "webRtcDisabled", "webRtcReal"] },
        "fingerprintNoise": { "type": "boolean" },
        "startupUrl": { "type": "string" },
        "searchEngine": { "type": "string", "enum": ["google", "baidu", "bing", "yandex", "duck"] },
        "headless": { "type": ["boolean", "null"] },
        "group": { "type": "string", "description": "分组 id 或名称" },
        "languageView": { "type": "string" },
        "linkEngine": { "type": "string", "enum": ["linkEngineGoogle", "linkEngineBaidu", "linkEngineBing", "linkEngineYandex", "linkEngineDuck"] },
        "location": { "type": "string", "enum": ["autoIpMatch", "manualLocation"] },
        "groupId": { "type": "string" },
        "deviceCpu": { "type": "integer", "minimum": 1, "maximum": 128 },
        "hostGpu": { "type": "boolean" },
        "hideMediaDevices": { "type": "boolean" },
        "allowedLocalFonts": { "type": "array", "items": { "type": "string" } },
        "name": { "type": "string", "description": "模板名称（必填，1..80 字）" },
        "description": { "type": "string", "description": "模板说明" },
        "fromWindowId": { "type": "string", "description": "可选：从已有窗口提取可复用配置作为模板基础（不复制 seed/代理/备注）" }
    });
    if let Some(obj) = props.as_object_mut() {
        obj.remove("proxy");
        obj.remove("proxyId");
        obj.remove("seed");
    }
    props
}

/// 本模块提供的 3 个工具定义。
#[must_use]
pub(crate) fn tool_definitions() -> Vec<Value> {
    vec![
        tool(
            "check_similarity",
            "跨窗口指纹相似度检查（只读）：识别同 seed 或共享维度（GPU/屏幕/CPU内存/时区语言/窗口尺寸/WebRTC）过多的窗口对，防止账号关联。",
            obj_schema(
                json!({
                    "threshold": { "type": "number", "exclusiveMinimum": 0, "maximum": 1, "description": "相似度告警阈值，默认 0.85，须满足 0 < threshold <= 1" },
                    "group": { "type": "string", "description": "可选分组 id 或分组名，只检查该分组内窗口" },
                    "windowIds": { "type": "array", "items": { "type": "string" }, "description": "可选窗口 id 列表，只检查指定窗口" }
                }),
                &[],
            ),
            true,
            true,
        ),
        tool(
            "list_templates",
            "列出已保存的窗口环境模板（只含非敏感环境参数，不含 seed 或代理）。",
            obj_schema(json!({}), &[]),
            true,
            true,
        ),
        tool(
            "create_template",
            "保存窗口环境模板：传 name（必填）+ description，可用 fromWindowId 从已有窗口提取配置，或直接给指纹参数。模板不保存 seed、代理与凭据。",
            obj_schema(create_template_schema(), &["name"]),
            false,
            false,
        ),
    ]
}

pub(crate) fn is_template_tool(name: &str) -> bool {
    matches!(
        name,
        "check_similarity" | "list_templates" | "create_template"
    )
}

fn tool_ok(structured: Value) -> Value {
    let text = serde_json::to_string_pretty(&structured).unwrap_or_else(|_| "{}".to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "isError": false
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true
    })
}

pub(crate) async fn execute(
    service: &McpService,
    name: &str,
    args: &Value,
    secrets: &[String],
) -> Value {
    if !args.is_null() && !args.is_object() {
        return tool_err("arguments 必须是 JSON 对象");
    }
    let empty = Value::Object(Map::new());
    let a = if args.is_null() { &empty } else { args };
    let res = match name {
        "check_similarity" => check_similarity(service, a),
        "list_templates" => Ok(list_templates(service)),
        "create_template" => create_template(service, a),
        other => Err(format!("未知模板工具: {other}")),
    };
    match res {
        Ok(mut v) => {
            crate::redact::redact_json_with_secrets(&mut v, secrets);
            tool_ok(v)
        }
        Err(msg) => tool_err(msg),
    }
}

/// 给相似度报告中的每个 `highRiskPairs` 项补充 `windowAName` / `windowBName`。
pub(crate) fn enrich_report_names(report_val: &mut Value, windows: &[Window]) {
    if let Some(pairs) = report_val
        .get_mut("highRiskPairs")
        .and_then(Value::as_array_mut)
        && !pairs.is_empty()
    {
        let mut name_by_id: HashMap<&str, String> = HashMap::with_capacity(windows.len());
        for w in windows {
            name_by_id.entry(w.id.as_str()).or_insert_with(|| {
                if w.name.trim().is_empty() {
                    w.id.clone()
                } else {
                    w.name.clone()
                }
            });
        }
        let name_of = |id: &str| -> String {
            name_by_id
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.to_string())
        };
        for pair in pairs.iter_mut() {
            if let Some(obj) = pair.as_object_mut() {
                let a = obj
                    .get("windowA")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let b = obj
                    .get("windowB")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                obj.insert("windowAName".into(), json!(name_of(&a)));
                obj.insert("windowBName".into(), json!(name_of(&b)));
            }
        }
    }
}

fn check_similarity(service: &McpService, a: &Value) -> Result<Value, String> {
    let threshold = match a.get("threshold") {
        None | Some(Value::Null) => DEFAULT_SIMILARITY_THRESHOLD,
        Some(v) => {
            let t = v
                .as_f64()
                .ok_or_else(|| "threshold 必须是数值".to_string())?;
            if !t.is_finite() || t <= 0.0 || t > 1.0 {
                return Err(format!("threshold 必须满足 0 < threshold <= 1，收到 {t}"));
            }
            t
        }
    };

    let group_id = match a.get("group").and_then(Value::as_str).map(str::trim) {
        Some(q) if !q.is_empty() => {
            let g = service
                .store
                .get_group(q)
                .or_else(|| {
                    service
                        .store
                        .list_groups()
                        .into_iter()
                        .find(|g| g.name.eq_ignore_ascii_case(q))
                })
                .ok_or_else(|| format!("分组 {q:?} 不存在"))?;
            Some(g.id)
        }
        _ => None,
    };

    let window_ids: Option<Vec<String>> = match a.get("windowIds") {
        None | Some(Value::Null) => None,
        Some(Value::Array(arr)) => {
            let mut ids = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "windowIds 元素必须是非空字符串".to_string())?;
                ids.push(s.to_string());
            }
            Some(ids)
        }
        Some(_) => return Err("windowIds 必须是字符串数组".to_string()),
    };

    let mut windows: Vec<Window> = service
        .store
        .list_windows()
        .into_iter()
        .filter(|w| group_id.as_ref().is_none_or(|gid| &w.group_id == gid))
        .filter(|w| window_ids.as_ref().is_none_or(|ids| ids.contains(&w.id)))
        .collect();
    whorl_model::sort_windows(&mut windows);

    let report = check_window_similarity(&windows, threshold);
    let mut v = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    enrich_report_names(&mut v, &windows);
    if let Some(obj) = v.as_object_mut() {
        let n = obj
            .get("highRiskPairs")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        obj.insert("riskCount".into(), json!(n));
    }
    Ok(v)
}

fn list_templates(service: &McpService) -> Value {
    let items: Vec<Value> = service
        .store
        .list_templates()
        .iter()
        .map(|t| serde_json::to_value(t).unwrap_or(Value::Null))
        .collect();
    json!({ "count": items.len(), "items": items })
}

fn find_group_lookup(store: &whorl_store::Store, q: &str) -> Option<whorl_model::Group> {
    store.get_group(q).or_else(|| {
        store
            .list_groups()
            .into_iter()
            .find(|g| g.name.eq_ignore_ascii_case(q))
    })
}

fn normalize_native_web_rtc(v: &str) -> &str {
    match v.trim() {
        "proxy" | "webRtcProxy" => "webRtcProxy",
        "disabled" | "disable" => "webRtcDisabled",
        "real" | "direct" => "webRtcReal",
        other => other,
    }
}

fn create_template(service: &McpService, a: &Value) -> Result<Value, String> {
    let name = a
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少必填参数 name（模板名称）".to_string())?
        .to_string();
    let description = a
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let from_window_id = a
        .get("fromWindowId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let from_window = match &from_window_id {
        Some(id) => Some(resolve_window_ref(&service.store, id)?),
        None => None,
    };

    // 分离高层 FingerprintSpec 参数与原生模板字段。
    let mut fp_obj = Map::new();
    for (k, v) in a.as_object().into_iter().flatten() {
        if matches!(
            k.as_str(),
            "name"
                | "description"
                | "fromWindowId"
                | "languageView"
                | "linkEngine"
                | "location"
                | "groupId"
                | "deviceCpu"
                | "hostGpu"
                | "hideMediaDevices"
                | "allowedLocalFonts"
        ) {
            continue;
        }
        fp_obj.insert(k.clone(), v.clone());
    }
    // `webRtc` 若是 Window 原生枚举（webRtcProxy 等）交给原生覆盖处理，不塞给 FingerprintSpec。
    if let Some(wr) = fp_obj.get("webRtc").and_then(Value::as_str)
        && wr.starts_with("webRtc")
    {
        fp_obj.remove("webRtc");
    }

    let mut base_w = match &from_window {
        Some(w) => w.clone(),
        None => {
            let os = fp_obj
                .get("osType")
                .and_then(Value::as_str)
                .unwrap_or("windows");
            whorl_model::defaults::default_window_fingerprint(os)
        }
    };
    base_w.name = name.clone();
    base_w.proxy_id.clear();

    let mut window_for_extract = if fp_obj.is_empty() {
        base_w.clone()
    } else {
        let spec: FingerprintSpec = serde_json::from_value(Value::Object(fp_obj))
            .map_err(|e| format!("指纹参数解析失败: {e}"))?;
        let compiled = compile_profile(
            Some(&base_w),
            &spec,
            None,
            &|id| service.store.get_proxy(id),
            &|q| find_group_lookup(&service.store, q),
        )
        .map_err(|e| e.to_string())?;
        let mut w = compiled.window;
        // 模板编译绝不创建代理，也不保留源窗口代理绑定。
        w.proxy_id.clear();
        w
    };
    window_for_extract.proxy_id.clear();

    let mut native_map = Value::Object(Map::new());
    if let Value::Object(obj) = &mut native_map {
        for k in NATIVE_TEMPLATE_INPUT_KEYS {
            if let Some(v) = a.get(*k) {
                obj.insert((*k).to_string(), v.clone());
            }
        }
    }
    canonicalize_keys(&mut native_map, WindowTemplate::JSON_KEYS);
    let native_map = native_map.as_object().cloned().unwrap_or_default();

    if let Some(loc) = native_map.get("location").and_then(Value::as_str) {
        window_for_extract.location = loc.to_string();
    }
    if let Some(le) = native_map.get("linkEngine").and_then(Value::as_str) {
        window_for_extract.link_engine = le.to_string();
    }

    let mut tpl = WindowTemplate::from_window(&name, &description, &window_for_extract);
    if let Some(lv) = native_map.get("languageView").and_then(Value::as_str) {
        tpl.language_view = lv.to_string();
    }
    if let Some(gid) = native_map.get("groupId").and_then(Value::as_str) {
        tpl.group_id = gid.trim().to_string();
    }
    if let Some(wr) = native_map.get("webRtc").and_then(Value::as_str) {
        tpl.web_rtc = normalize_native_web_rtc(wr).to_string();
    }
    if let Some(cpu) = native_map.get("deviceCpu").and_then(Value::as_i64) {
        tpl.device_cpu = cpu;
    }
    if let Some(on) = native_map.get("hostGpu").and_then(Value::as_bool) {
        tpl.host_gpu = on;
    }
    if let Some(hide) = native_map.get("hideMediaDevices").and_then(Value::as_bool) {
        tpl.hide_media_devices = hide;
        if hide {
            tpl.fingerprint_noise = Some(false);
            tpl.screen_preset = None;
        }
    }
    if let Some(fonts) = native_map.get("allowedLocalFonts")
        && let Ok(list) = serde_json::from_value::<Vec<String>>(fonts.clone())
    {
        tpl.allowed_local_fonts = list;
        if !tpl.allowed_local_fonts.is_empty() {
            tpl.fingerprint_noise = Some(false);
        }
    }
    tpl.name = name;
    tpl.description = description;
    tpl.id.clear();
    tpl.created_at = 0;
    tpl.updated_at = 0;
    tpl.validate().map_err(|e| e.to_string())?;

    let saved = service
        .store
        .add_template(tpl)
        .map_err(|e| format!("保存模板失败: {e}"))?;
    let mut out = serde_json::to_value(&saved).map_err(|e| e.to_string())?;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("summary".into(), json!(template_summary_line(&saved)));
    }
    Ok(out)
}

/// 模板的一行摘要（OS / 屏幕 / CPU·内存 / WebRTC / 噪声）。
#[must_use]
pub(crate) fn template_summary_line(t: &WindowTemplate) -> String {
    let screen = t
        .screen_preset
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "屏幕随机".to_string());
    let webrtc = match t.web_rtc.as_str() {
        "webRtcProxy" => "WebRTC代理",
        "webRtcDisabled" => "WebRTC禁用",
        "webRtcReal" => "WebRTC真实",
        _ => "WebRTC默认",
    };
    let noise = if t.fingerprint_noise == Some(false) || t.hide_media_devices {
        "噪声关"
    } else {
        "噪声开"
    };
    format!(
        "{} · {} · CPU {} / {}GB · {} · {}",
        t.os_type, screen, t.device_cpu, t.device_memory, webrtc, noise
    )
}

/// 从 store 查找模板；不存在时给出明确错误。
pub(crate) fn find_template_or_err(
    store: &whorl_store::Store,
    template_id: &str,
) -> Result<WindowTemplate, String> {
    let tid = template_id.trim();
    if tid.is_empty() {
        return Err("templateId 不能为空字符串".to_string());
    }
    store
        .get_template(tid)
        .ok_or_else(|| format!("模板不存在: {tid}"))
}

/// 按模板编译单个新窗口：先用独立 seed 派生该 OS 基础指纹，再套模板，最后由显式 `spec` 覆盖。
/// 返回值第二个元素记录编译提示；代理仅使用调用方显式传入的 `proxyId` / `proxy`。
pub(crate) fn compile_with_template(
    service: &McpService,
    spec: &FingerprintSpec,
    tpl: &WindowTemplate,
) -> Result<(Window, Vec<String>), String> {
    let mut effective_spec = spec.clone();
    if effective_spec.os_type.is_none() && !tpl.os_type.trim().is_empty() {
        effective_spec.os_type = Some(tpl.os_type.trim().to_string());
    }
    // 模板自带的 groupId 在调用方未指定 group 时生效。
    if effective_spec.group.is_none() && !tpl.group_id.trim().is_empty() {
        effective_spec.group = Some(tpl.group_id.trim().to_string());
    }

    let os = effective_spec
        .os_type
        .clone()
        .unwrap_or_else(|| "windows".to_string());
    let seed = match effective_spec.seed {
        Some(s) if s != 0 => s,
        _ => random_seed(),
    };
    let fp = whorl_fpgen::generate(&os, seed);
    let mut base_window = whorl_model::defaults::default_window_fingerprint(&os);
    whorl_fpgen::apply(&mut base_window, &fp);
    tpl.apply_to(&mut base_window);
    // 时区与语言按模板显式声明或 seed 派生值保留为手动值，避免代理自动对齐覆盖模板；
    // 若模板显式设置 autoTimezoneFromProxy=true 则尊重该开关。
    if tpl.timezone.trim().is_empty() {
        base_window.timezone_manual = effective_spec.timezone.is_some();
    }
    if tpl.language_view.trim().is_empty() {
        base_window.language_manual = effective_spec.language.is_some();
    }

    let mut compiled = compile_profile(
        Some(&base_window),
        &effective_spec,
        None,
        &|id| service.store.get_proxy(id),
        &|q| find_group_lookup(&service.store, q),
    )
    .map_err(|e| e.to_string())?;
    compiled.window.seed = seed;
    let mut w = compiled.window;
    w.normalize_defaults();
    w.validate().map_err(|e| e.to_string())?;
    compiled.window = w.clone();
    Ok((w, compiled.notes))
}

/// 完成模板窗口的代理对齐与落库（代理只来自调用方显式 `proxy` 参数，模板本身不含代理）。
pub(crate) fn finalize_template_window(
    service: &McpService,
    w: Window,
    inline_proxy: Option<ProxySpec>,
) -> Result<
    (
        Window,
        Option<whorl_model::Proxy>,
        Option<String>,
        whorl_consistency::AlignResult,
    ),
    String,
> {
    finalize_with_proxy(w, inline_proxy, &service.store, true).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use whorl_model::defaults::default_window_fingerprint;

    fn named_window(id: &str, name: &str) -> Window {
        let mut w = default_window_fingerprint("windows");
        w.id = id.to_string();
        w.name = name.to_string();
        w
    }

    #[test]
    fn enrich_report_names_uses_first_match_and_preserves_fallbacks() {
        let windows = vec![
            named_window("w1", "主窗口"),
            named_window("w1", "重复ID后出现"),
            named_window("w2", "   "),
        ];
        let mut report = json!({
            "highRiskPairs": [
                { "windowA": "w1", "windowB": "w2" },
                { "windowA": "w2", "windowB": "w_missing" }
            ]
        });

        enrich_report_names(&mut report, &windows);

        let pairs = report["highRiskPairs"].as_array().unwrap();
        assert_eq!(pairs[0]["windowAName"], "主窗口");
        assert_eq!(pairs[0]["windowBName"], "w2");
        assert_eq!(pairs[1]["windowAName"], "w2");
        assert_eq!(pairs[1]["windowBName"], "w_missing");
    }
}
