//! `server.go` 的 handler：/health、/windows CRUD（含 applyPatch）、/settings。

use std::collections::BTreeSet;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use whorl_model::{Proxy, Window, os_type};

use crate::app::SharedApp;
use crate::archive::sanitize_profile_name;
use crate::error::{AppError, codes};
use crate::model_ext::{align, summarize};
use crate::util::{
    decode_struct, json_response, ok, parse_raw_map, path_segment, query_get, raw_bool, raw_i64,
    raw_int, raw_str, raw_strings, read_body, rfc3339_from_millis, val,
};
use crate::wire::proxy_of_window;
use crate::wire::{decorate_one, new_decorator, with_runtime};

pub const DEFAULT_START_PORT: i64 = 9300;
pub const PORT_SPAN: i64 = 100;

// ---- /health ----

/// 未鉴权 `GET /health`：仅返回 `{"ok": true}`，不泄露内核路径、计数或实例数。
pub async fn health(State(_app): State<SharedApp>) -> Response {
    ok(&json!({"ok": true}))
}

// ---- /windows ----

/// Go `normalizeStatusFilter`：只接受 running / idle / error。
pub fn normalize_status_filter(v: &str) -> Option<&'static str> {
    match v.trim().to_ascii_lowercase().as_str() {
        "running" => Some(whorl_model::status::RUNNING),
        "idle" => Some(whorl_model::status::IDLE),
        "error" => Some(whorl_model::status::ERROR),
        _ => None,
    }
}

/// Go `windowMatchesQuery`：name / remark 子串模糊匹配（needle 已小写）。
pub fn window_matches_query(w: &Window, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    w.name.to_lowercase().contains(needle) || w.remark.to_lowercase().contains(needle)
}

/// Go `handleListWindows`。
pub async fn list_windows(State(app): State<SharedApp>, req: Request) -> Response {
    let query = req.uri().query().unwrap_or("");
    let status_v = query_get(query, "status").trim().to_string();
    let want_status = if status_v.is_empty() {
        None
    } else {
        let Some(want) = normalize_status_filter(&status_v) else {
            return AppError::new(
                StatusCode::BAD_REQUEST,
                codes::INVALID_STATUS,
                format!("status 只支持 running / idle / error（收到 {status_v}）"),
            )
            .into_response();
        };
        Some(want)
    };
    let q = query_get(query, "q").trim().to_string();
    let needle = q.to_lowercase();

    // 单次只读快照（缓存命中时仅一次 metadata 校验 + Arc clone）+ 单次运行态索引，
    // 先按 `q` 与运行态有效 `status` 过滤，再只对命中窗口执行排序与装饰。
    let snap = app.store.read_snapshot();
    let mut list = snap.windows.clone();
    list.retain(|w| w.deleted_at == 0);
    let all = list.len();
    if !needle.is_empty() {
        list.retain(|w| window_matches_query(w, &needle));
    }

    let out: Vec<Value> = if list.is_empty() {
        Vec::new()
    } else {
        let rt = crate::runtime::ListRuntimeIndex::new(&app);
        if let Some(want) = want_status {
            list.retain(|w| rt.effective_status(w) == want);
        }
        if list.is_empty() {
            Vec::new()
        } else {
            whorl_model::sort_windows(&mut list);
            let d = crate::wire::new_decorator_from(&snap);
            list.iter()
                .map(|win| Value::Object(rt.apply(d.decorate(win), win)))
                .collect()
        }
    };

    let total = out.len();
    let mut body = String::with_capacity(1024 + total * 1800);
    body.push_str("{\"items\":");
    serialize_array_into(&mut body, &out);
    body.push_str(&format!(
        ",\"total\":{total},\"totalAll\":{all},\"workspace\":\"{}\"}}\n",
        whorl_model::WORKSPACE_DEFAULT_ID
    ));
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        body,
    )
        .into_response()
}

/// 直接把对象切片写成紧凑 JSON 数组到预分配缓冲区，避免 `json!` 宏再深拷贝整棵 `Value` 树。
fn serialize_array_into(buf: &mut String, items: &[Value]) {
    use std::fmt::Write as _;
    buf.push('[');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            buf.push(',');
        }
        let _ = write!(buf, "{item}");
    }
    buf.push(']');
}

// `apply_patch` 与 `LAUNCH_FIELD_NAMES` 已下沉到 whorl_model::patch，由 HTTP API 与 MCP 共用。
pub use whorl_launcher::window_patch::{LAUNCH_FIELD_NAMES, apply_patch};

/// Go `launchAffectingFields`：按"字段是否出现在补丁里"判定，排序后返回。
pub fn launch_affecting_fields(in_map: &Map<String, Value>) -> Vec<String> {
    let hits: BTreeSet<String> = LAUNCH_FIELD_NAMES
        .iter()
        .filter(|k| in_map.contains_key(**k))
        .map(|k| (*k).to_string())
        .collect();
    hits.into_iter().collect()
}

/// Go `writeWindowCreated`：POST /windows 的 201 响应（?shape=both|single|items）。
pub fn write_window_created(query: &str, views: Vec<Value>) -> Response {
    let shape = query_get(query, "shape").trim().to_ascii_lowercase();
    let total = views.len();
    match shape.as_str() {
        "items" => json_response(
            StatusCode::CREATED,
            &json!({"items": views, "total": total}),
        ),
        "single" => match views.into_iter().next() {
            Some(first) => json_response(StatusCode::CREATED, &first),
            None => json_response(StatusCode::CREATED, &json!({})),
        },
        _ => {
            if let Some(first) = views.first()
                && let Value::Object(mut flat) = first.clone()
            {
                flat.insert("items".into(), Value::Array(views.clone()));
                flat.insert("total".into(), json!(total));
                return json_response(StatusCode::CREATED, &Value::Object(flat));
            }
            json_response(
                StatusCode::CREATED,
                &json!({"items": views, "total": total}),
            )
        }
    }
}

// 使用独立路由，旧服务会拒绝请求，避免忽略 newProxy 后创建直连窗口。
fn window_input(
    body: &[u8],
    with_proxy: bool,
) -> Result<(Map<String, Value>, Option<Proxy>), AppError> {
    let mut fields =
        parse_raw_map(body).map_err(|e| AppError::bad_request(format!("JSON 解析失败: {e}")))?;
    let input = fields.remove("newProxy");
    if !with_proxy {
        if input.is_some() {
            return Err(AppError::invalid("新代理必须通过 with-proxy 接口保存"));
        }
        return Ok((fields, None));
    }
    if fields.contains_key("proxyId")
        || fields.contains_key("orderedIds")
        || fields.contains_key("names")
        || fields.get("count").is_some_and(|n| n.as_i64() != Some(1))
    {
        return Err(AppError::invalid(
            "新代理只能绑定单个窗口，不能同时指定 proxyId",
        ));
    }
    let Some(Value::Object(input)) = input else {
        return Err(AppError::invalid("newProxy 必须是对象"));
    };
    if input.keys().any(|k| {
        !matches!(
            k.as_str(),
            "name" | "protocol" | "host" | "port" | "username" | "password"
        )
    }) {
        return Err(AppError::invalid("newProxy 包含不支持的字段"));
    }
    let mut proxy: Proxy = serde_json::from_value(Value::Object(input))
        .map_err(|_| AppError::invalid("newProxy 字段或类型错误"))?;
    crate::proxyvalidate::validate_proxy(&mut proxy)
        .map_err(|msg| AppError::new(StatusCode::BAD_REQUEST, codes::INVALID_PROXY, msg))?;
    if proxy.name.is_empty() {
        proxy.name = format!("{}:{}", proxy.host, proxy.port);
    }
    proxy.workspace_id = whorl_model::WORKSPACE_DEFAULT_ID.to_string();
    proxy.id = whorl_model::new_id("px").map_err(|e| AppError::store(e.to_string()))?;
    // 先写入候选字段，使配置锁和重启判定与绑定已有代理共用同一路径。
    fields.insert("proxyId".into(), json!(proxy.id));
    Ok((fields, Some(proxy)))
}

/// Go `handleCreateWindow`（`POST /windows` 与 `POST /windows/batch-create` 共用）。
pub async fn create_window(State(app): State<SharedApp>, req: Request) -> Response {
    let with_proxy = path_segment(req.uri().path(), 1) == "with-proxy";
    let query = req.uri().query().unwrap_or("").to_string();
    let ws = whorl_model::WORKSPACE_DEFAULT_ID.to_string();
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let (in_map, new_proxy) = match window_input(&body, with_proxy) {
        Ok(input) => input,
        Err(e) => return e.into_response(),
    };
    // 模板继承：仅套用可复用环境配置；每个窗口独立生成 seed，不复制模板来源代理或实例身份。
    let mut template = None;
    if let Some(raw_tpl) = in_map.get("templateId") {
        let tpl_id = raw_tpl.as_str().unwrap_or("").trim().to_string();
        if raw_tpl.is_string() && !tpl_id.is_empty() {
            let Some(tpl) = app.store.get_template(&tpl_id) else {
                return AppError::not_found(format!("模板不存在: {tpl_id}")).into_response();
            };
            if let Err(e) = tpl.validate() {
                return AppError::invalid(e.to_string()).into_response();
            }
            template = Some(tpl);
        } else if !raw_tpl.is_null() && (!raw_tpl.is_string() || !tpl_id.is_empty()) {
            return AppError::invalid("templateId 必须是非空字符串").into_response();
        }
    }
    let mut count = raw_int(&in_map, "count", 1);
    if count < 1 {
        count = 1;
    }
    if count > 200 {
        return AppError::bad_request("单次最多创建 200 个").into_response();
    }
    let mut preset = None;
    if let Some(raw_preset) = in_map.get("preset") {
        if let Some(s) = raw_preset.as_str() {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                let Some(parsed) = whorl_consistency::HighRiskPreset::parse(trimmed) else {
                    return AppError::invalid(format!(
                        "未知 preset: {trimmed}（当前支持: {}）",
                        whorl_consistency::HIGH_RISK_WINDOWS_PRESET
                    ))
                    .into_response();
                };
                preset = Some(parsed);
            }
        } else if !raw_preset.is_null() {
            return AppError::invalid("preset 必须是字符串").into_response();
        }
    }
    let mut os_val = raw_str(&in_map, "osType");
    if os_val.is_empty() {
        os_val = raw_str(&in_map, "os");
    }
    if os_val.is_empty() && preset == Some(whorl_consistency::HighRiskPreset::WindowsAntiTamper) {
        os_val = os_type::WINDOWS.to_string();
    }
    if os_val.is_empty() {
        os_val = app.store.settings().default_os_type;
    }
    if os_val.is_empty() {
        os_val = os_type::WINDOWS.to_string();
    }
    if !matches!(
        os_val.as_str(),
        os_type::WINDOWS | os_type::MACOS | os_type::LINUX
    ) {
        return AppError::invalid("os/osType 必须是 windows|macos|linux").into_response();
    }
    // 模板带有合法 OS 且调用方未显式指定 os/osType 时，以模板 OS 为派生基准，保证 UA 与平台一致。
    if !in_map.contains_key("osType")
        && !in_map.contains_key("os")
        && let Some(tpl) = &template
        && matches!(
            tpl.os_type.as_str(),
            os_type::WINDOWS | os_type::MACOS | os_type::LINUX
        )
    {
        os_val = tpl.os_type.clone();
    }

    let names = raw_strings(&in_map, "names");
    let mut prefix = raw_str(&in_map, "name");
    let name_prefix = raw_str(&in_map, "namePrefix");
    // Go：`if namePrefix != "" { prefix = namePrefix } else if prefix == "" { prefix = namePrefix }`
    // —— 后一分支把空串赋成空串是 no-op，等价于只保留前者。
    if !name_prefix.is_empty() {
        prefix = name_prefix.clone();
    }
    let explicit_seed = raw_i64(&in_map, "seed");

    let mut pending: Vec<Window> = Vec::with_capacity(usize::try_from(count).unwrap_or(1));
    let mut aligns: Vec<crate::model_ext::AlignResult> = Vec::with_capacity(pending.capacity());
    for i in 0..count {
        let mut name = prefix.clone();
        if let Some(ref ns) = names {
            if !ns.is_empty() {
                name = if (i as usize) < ns.len() {
                    ns[i as usize].clone()
                } else {
                    ns[ns.len() - 1].clone()
                };
            }
        } else if count > 1 && !prefix.is_empty() {
            name = if !name_prefix.is_empty() {
                format!("{prefix}-{:02}", i + 1)
            } else {
                format!("{prefix} {}", i + 1)
            };
        }
        let mut win = whorl_model::defaults::default_window_fingerprint(&os_val);
        win.name = name.clone();
        win.plugin_id = Vec::new();
        let mut seed = explicit_seed;
        if seed == 0 {
            seed = whorl_model::now_millis() + i * 7919;
            if seed == 0 {
                seed = 10000;
            }
        }
        let fp = whorl_fpgen::generate(&os_val, seed);
        whorl_fpgen::apply(&mut win, &fp);
        if let Some(tpl) = &template {
            tpl.apply_to(&mut win);
        }
        if let Some(p) = preset {
            p.apply(&mut win);
        }
        apply_patch(&mut win, &in_map);
        win.seed = seed;
        let template_dims = template
            .as_ref()
            .is_some_and(|t| t.window_width > 0 || t.window_height > 0);
        if explicit_seed == 0
            && !template_dims
            && !in_map.contains_key("windowWidth")
            && !in_map.contains_key("windowHeight")
        {
            let (nw, nh) = whorl_fpgen::natural_window_dims(
                seed,
                fp.screen_width,
                fp.screen_height,
                fp.avail_height,
            );
            win.window_width = nw;
            win.window_height = nh;
        }
        if count > 1 && names.is_none() {
            win.name = name;
        }
        let px = new_proxy
            .clone()
            .or_else(|| proxy_of_window(&app.store, &win));
        let al = align(&mut win, px.as_ref());
        win.normalize_defaults();
        if let Err(e) = win.validate_in_place() {
            return AppError::invalid(e.to_string()).into_response();
        }
        win.workspace_id = ws.clone();
        pending.push(win);
        aligns.push(al);
    }

    let created = match app.store.add_windows_with_proxy(pending, new_proxy) {
        Ok(saved) => saved,
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::STORE_ERROR,
                e.to_string(),
            )
            .into_response();
        }
    };

    let d = new_decorator(&app.store);
    let mut views: Vec<Value> = Vec::with_capacity(created.len());
    for (i, win) in created.iter().enumerate() {
        let dir = app
            .home()
            .join("profiles")
            .join(sanitize_profile_name(&win.id));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!(
                "[whorl] 创建 {}：建 profile 目录失败（导出会退化成空包）: {e}",
                win.id
            );
        }
        let mut v = with_runtime(&app, d.decorate(win), win);
        if let Some(a) = aligns.get(i) {
            v.insert("timezoneAlign".into(), val(a));
            if a.timezone_mismatch {
                v.insert("timezoneMismatch".into(), json!(true));
                v.insert(
                    "timezoneMismatchHint".into(),
                    json!(format!(
                        "窗口时区 {} 与代理出口时区 {} 不一致，且按用户意愿未做覆盖。站点会把它判为 Timezone spoofed；要自动对齐请提交 {{\"timezone\":\"\"}} 让时区交回自动派生。",
                        win.timezone, a.proxy_timezone
                    )),
                );
            }
        }
        if win.core_type != whorl_model::core_type::MINIBLINK {
            let drift_warnings = whorl_kernel::kernel_drift_warnings(win, None);
            if !drift_warnings.is_empty() {
                v.insert("kernelDriftWarnings".into(), json!(drift_warnings));
            }
        }
        views.push(Value::Object(v));
    }
    // autoOpen：每个新建窗口起一个后台任务走同一条 Open 链路（Go `go s.openAsync(v.ID)`）。
    if raw_bool(&in_map, "autoOpen") {
        for v in &views {
            if let Some(id) = v.get("id").and_then(Value::as_str) {
                crate::runtime::spawn_auto_open(&app, id.to_string());
            }
        }
    }
    write_window_created(&query, views)
}

/// Go `handleGetWindow`。
pub async fn get_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(win) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    let mut v = with_runtime(&app, decorate_one(&app.store, &win), &win);
    let px = proxy_of_window(&app.store, &win);
    let sum = summarize(&win, px.as_ref());
    let mismatch = !sum.timezone_aligned;
    // Go `wire.go` 的 `json:"timezoneMismatch,omitempty"`：只在不自洽时出现。
    // 恒发会让按「字段存在性」判定的调用方（`"timezoneMismatch" in w`）误判。
    if mismatch {
        v.insert("timezoneMismatch".into(), json!(true));
        v.insert(
            "timezoneMismatchHint".into(),
            json!(format!(
                "窗口时区 {} 与代理出口时区 {} 不一致（四线不自洽，站点会判 Timezone spoofed）",
                sum.window_timezone, sum.proxy_timezone
            )),
        );
    }
    if win.core_type != whorl_model::core_type::MINIBLINK {
        let drift_warnings = whorl_kernel::kernel_drift_warnings(&win, None);
        if !drift_warnings.is_empty() {
            v.insert("kernelDriftWarnings".into(), json!(drift_warnings));
        }
    }
    ok(&Value::Object(v))
}

/// Go `handleUpdateWindow`：白名单局部更新；校验在改动前的副本上做，通过才落盘。
pub async fn update_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let with_proxy = path_segment(req.uri().path(), 2) == "with-proxy";
    let query = req.uri().query().unwrap_or("").to_string();
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let (in_map, new_proxy) = match window_input(&body, with_proxy) {
        Ok(input) => input,
        Err(e) => return e.into_response(),
    };
    if let Some(Value::Array(arr)) = in_map.get("orderedIds") {
        let mut ordered_ids = Vec::with_capacity(arr.len());
        for v in arr {
            let Some(s) = v.as_str() else {
                return AppError::bad_request("orderedIds 元素必须是窗口 id 字符串")
                    .into_response();
            };
            if !ordered_ids.iter().any(|x: &String| x == s) {
                ordered_ids.push(s.to_string());
            }
        }
        let res = app.store.update(|d| {
            let now = whorl_model::now_millis();
            let mut next = 0i64;
            for oid in &ordered_ids {
                if let Some(w) = d
                    .windows
                    .iter_mut()
                    .find(|w| &w.id == oid && w.deleted_at == 0)
                {
                    next += 1;
                    w.seq = next;
                    if w.id == id
                        && let Some(pinned) = in_map.get("pinned").and_then(Value::as_bool)
                    {
                        w.pinned = pinned;
                    }
                    w.updated_at = now;
                }
            }
            let mut rest: Vec<usize> = d
                .windows
                .iter()
                .enumerate()
                .filter(|(_, w)| w.deleted_at == 0 && !ordered_ids.contains(&w.id))
                .map(|(i, _)| i)
                .collect();
            rest.sort_by_key(|&i| d.windows[i].seq);
            for i in rest {
                next += 1;
                d.windows[i].seq = next;
            }
            d.seq = d.seq.max(next);
        });
        if let Err(e) = res {
            return AppError::new(StatusCode::BAD_REQUEST, codes::PATCH_FAILED, e.to_string())
                .into_response();
        }
        let uri = if query.is_empty() {
            "/windows".to_string()
        } else {
            format!("/windows?{query}")
        };
        let req = axum::http::Request::builder()
            .method("GET")
            .uri(uri)
            .body(axum::body::Body::empty())
            .unwrap();
        return list_windows(State(app), req).await;
    }
    if app.store.get_window(&id).is_none() {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    }
    let _profile_guard = crate::bundle_routes::window_lock(app.home(), &id)
        .lock_owned()
        .await;
    let Some(cur) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    let mut candidate = cur.clone();
    apply_patch(&mut candidate, &in_map);
    candidate.id = cur.id.clone();
    if let Err(e) = candidate.validate() {
        return AppError::invalid(e.to_string()).into_response();
    }
    if let Err(resp) = crate::lock_guard::check_window_patch(&app, &cur, &candidate, &in_map) {
        return resp;
    }
    let px = new_proxy
        .clone()
        .or_else(|| proxy_of_window(&app.store, &candidate));
    let mut align_holder = crate::model_ext::AlignResult::default();
    let patched = app.store.patch_window_with_proxy(&id, new_proxy, |w| {
        apply_patch(w, &in_map);
        align_holder = align(w, px.as_ref());
        w.normalize_defaults();
    });
    let updated = match patched {
        Ok((Some(updated), _)) => updated,
        Ok((None, _)) => return AppError::not_found(format!("窗口不存在: {id}")).into_response(),
        Err(e) => {
            return AppError::new(StatusCode::BAD_REQUEST, codes::PATCH_FAILED, e.to_string())
                .into_response();
        }
    };
    let mut resp = with_runtime(&app, decorate_one(&app.store, &updated), &updated);
    resp.insert("timezoneAlign".into(), val(&align_holder));
    if align_holder.timezone_mismatch {
        resp.insert("timezoneMismatch".into(), json!(true));
        resp.insert(
            "timezoneMismatchHint".into(),
            json!(format!(
                "窗口时区 {} 与代理出口时区 {} 不一致，且按用户意愿未做覆盖。站点会把它判为 Timezone spoofed；要自动对齐请提交 {{\"timezone\":\"\"}} 让时区交回自动派生。",
                updated.timezone, align_holder.proxy_timezone
            )),
        );
    }
    // 运行中改"会影响启动参数"的字段 → needsRestart（P3）：判据是本进程内存里确有存活实例
    // （Go `s.liveSession(id)` 的 running 分支；这里不触发死会话回收的写盘副作用）。
    let changed = launch_affecting_fields(&in_map);
    if !changed.is_empty() && live_session_running(&app, &id) {
        resp.insert("needsRestart".into(), json!(true));
        resp.insert("changedFields".into(), json!(changed));
        resp.insert(
            "restartHint".into(),
            json!("这些字段只在启动时下发给内核。当前环境正在运行，新值尚未生效；关闭后重新打开（POST /windows/{id}/close → /open）即可应用。"),
        );
    }
    if updated.core_type != whorl_model::core_type::MINIBLINK {
        let drift_warnings = whorl_kernel::kernel_drift_warnings(&updated, None);
        if !drift_warnings.is_empty() {
            resp.insert("kernelDriftWarnings".into(), json!(drift_warnings));
        }
    }
    ok(&Value::Object(resp))
}

/// Go `liveSession(id)` 的布尔投影：内存 Session 存在且 pid 存活。
fn live_session_running(app: &SharedApp, id: &str) -> bool {
    app.runtime()
        .session(id)
        .is_some_and(|s| crate::runtime::pid_alive(s.pid))
}

/// `DELETE /windows/{id}`：默认压缩 profile 进回收站（`trash/<id>.tar.gz`）；`?permanent=true|1` 彻底删除。
pub async fn delete_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let permanent = matches!(
        query_get(req.uri().query().unwrap_or(""), "permanent")
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "true" | "1"
    );
    let profile_guard = crate::bundle_routes::window_lock(app.home(), &id)
        .lock_owned()
        .await;
    match crate::runtime::profile_window(&app, &id) {
        Ok(w) if !permanent && w.deleted_at > 0 => {
            return AppError::not_found(format!("窗口不存在: {id}")).into_response();
        }
        Err(e) => return e.into_response(),
        Ok(_) => {}
    }
    // CLI 启动的窗口可能只有磁盘记录。无法确认关闭时不得压缩或删除。
    if let Err(e) = app.runtime().close(&id).await
        && !matches!(e, crate::runtime::RuntimeError::WindowNotRunning(_))
    {
        return AppError::new(StatusCode::CONFLICT, "close_failed", e.message()).into_response();
    }
    // 清理启动后即使客户端断开，也要持锁完成文件和窗口记录更新。
    let res = tokio::spawn(async move {
        let _guard = profile_guard;
        if permanent {
            crate::trash::permanent_delete_response(&app, &id).await
        } else {
            crate::trash::soft_delete_response(&app, &id).await
        }
    })
    .await
    .unwrap_or_else(|e| Err(AppError::store(e.to_string())));
    match res {
        Ok(v) => ok(&v),
        Err(e) => e.into_response(),
    }
}

// ---- /settings ----

/// Go `settingsView`：core 字段（只读）+ UI 偏好（可写）。
pub fn settings_view(app: &SharedApp) -> Value {
    let st = app.store.settings();
    let key = app.current_key();
    let created = st.api_key_created_at;
    let created_json = if created > 0 {
        json!(rfc3339_from_millis(created))
    } else {
        Value::Null
    };
    let api_addr = st.api_addr.clone();
    let kernel_path = app.effective_kernel_path();
    let default_os = if st.default_os_type.is_empty() {
        os_type::WINDOWS.to_string()
    } else {
        st.default_os_type.clone()
    };
    let default_core = if st.default_core.is_empty() {
        whorl_model::core_type::CHROME.to_string()
    } else {
        st.default_core.clone()
    };
    let start_port = if st.start_port == 0 {
        DEFAULT_START_PORT
    } else {
        st.start_port
    };
    json!({
        "lockProxyFingerprint": st.lock_proxy_fingerprint(),
        "developerMode": st.developer_mode,
        "apiAddr": api_addr,
        "kernelPath": kernel_path,
        "kernelUpdate": app.kernel_update_info(),
        "defaultOsType": default_os,
        "defaultCore": default_core,
        "headless": st.headless,
        "display": st.display,
        "startPort": start_port,
        "portSpan": PORT_SPAN,
        "verifyOnOpen": st.verify_on_open,
        "home": app.home().to_string_lossy(),
        "hasApiKey": !key.is_empty(),
        "apiKeyCreatedAt": created_json,
        "theme": st.theme,
        "ipCheckService": st.ip_check_service,
        "cacheDir": st.cache_dir,
        "cleanCycle": st.clean_cycle,
        "diskLimit": st.disk_limit,
        "memoryLimit": st.memory_limit,
        "autoStart": st.auto_start,
        "language": st.language,
        "shortcut": st.shortcut,
        "defaultProxyEnabled": st.default_proxy_enabled,
        "defaultProxyProtocol": if st.default_proxy_protocol.is_empty() { "http" } else { st.default_proxy_protocol.as_str() },
        "defaultProxyHost": st.default_proxy_host,
        "defaultProxyPort": st.default_proxy_port,
        "defaultProxyUsername": st.default_proxy_username,
        "defaultProxyHasPassword": !st.default_proxy_password.is_empty(),
    })
}

/// Go `handleGetSettings`。
pub async fn get_settings(State(app): State<SharedApp>) -> Response {
    ok(&settings_view(&app))
}

/// Go `settingsPatch`：全部用 Option —— 只改传了的字段。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SettingsPatch {
    #[serde(rename = "lockProxyFingerprint")]
    pub lock_proxy_fingerprint: Option<bool>,
    #[serde(rename = "developerMode")]
    pub developer_mode: Option<bool>,
    #[serde(rename = "apiAddr")]
    pub api_addr: Option<String>,
    #[serde(rename = "kernelPath")]
    pub kernel_path: Option<String>,
    #[serde(rename = "defaultOsType")]
    pub default_os_type: Option<String>,
    #[serde(rename = "defaultCore")]
    pub default_core: Option<String>,
    pub headless: Option<bool>,
    pub display: Option<String>,
    #[serde(rename = "startPort")]
    pub start_port: Option<i64>,
    #[serde(rename = "verifyOnOpen")]
    pub verify_on_open: Option<bool>,
    pub theme: Option<String>,
    #[serde(rename = "ipCheckService")]
    pub ip_check_service: Option<String>,
    #[serde(rename = "cacheDir")]
    pub cache_dir: Option<String>,
    #[serde(rename = "cleanCycle")]
    pub clean_cycle: Option<i64>,
    #[serde(rename = "diskLimit")]
    pub disk_limit: Option<i64>,
    #[serde(rename = "memoryLimit")]
    pub memory_limit: Option<i64>,
    #[serde(rename = "autoStart")]
    pub auto_start: Option<bool>,
    pub language: Option<String>,
    pub shortcut: Option<String>,
    #[serde(rename = "defaultProxyEnabled")]
    pub default_proxy_enabled: Option<bool>,
    #[serde(rename = "defaultProxyProtocol")]
    pub default_proxy_protocol: Option<String>,
    #[serde(rename = "defaultProxyHost")]
    pub default_proxy_host: Option<String>,
    #[serde(rename = "defaultProxyPort")]
    pub default_proxy_port: Option<i64>,
    #[serde(rename = "defaultProxyUsername")]
    pub default_proxy_username: Option<String>,
    #[serde(rename = "defaultProxyPassword")]
    pub default_proxy_password: Option<String>,
}

impl SettingsPatch {
    /// 全部 json 键（供大小写不敏感归一 / 未知字段拒绝）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "lockProxyFingerprint",
        "developerMode",
        "apiAddr",
        "kernelPath",
        "defaultOsType",
        "defaultCore",
        "headless",
        "display",
        "startPort",
        "verifyOnOpen",
        "theme",
        "ipCheckService",
        "cacheDir",
        "cleanCycle",
        "diskLimit",
        "memoryLimit",
        "autoStart",
        "language",
        "shortcut",
        "defaultProxyEnabled",
        "defaultProxyProtocol",
        "defaultProxyHost",
        "defaultProxyPort",
        "defaultProxyUsername",
        "defaultProxyPassword",
    ];
}

/// Go `handlePutSettings`：patch 语义；apiKey 不在这里改。
pub async fn put_settings(State(app): State<SharedApp>, req: Request) -> Response {
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let input: SettingsPatch = match decode_struct(&body, SettingsPatch::JSON_KEYS) {
        Ok(v) => v,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    if let Some(ref os_v) = input.default_os_type
        && !matches!(
            os_v.as_str(),
            os_type::WINDOWS | os_type::MACOS | os_type::LINUX
        )
    {
        return AppError::invalid("defaultOsType 必须是 windows|macos|linux").into_response();
    }
    if let Some(ref core_v) = input.default_core
        && !matches!(
            core_v.as_str(),
            whorl_model::core_type::CHROME | whorl_model::core_type::FORWARD
        )
    {
        return AppError::invalid("defaultCore 必须是 chrome|forward").into_response();
    }
    if let Some(sp) = input.start_port
        && !(1..=65535).contains(&sp)
    {
        return AppError::invalid("startPort 必须在 1..65535").into_response();
    }
    let touches_default_proxy = input.default_proxy_protocol.is_some()
        || input.default_proxy_host.is_some()
        || input.default_proxy_port.is_some()
        || input.default_proxy_username.is_some()
        || input.default_proxy_password.is_some();
    if input.default_proxy_enabled == Some(true) || touches_default_proxy {
        let cur = app.store.settings();
        let enabled = input
            .default_proxy_enabled
            .unwrap_or(cur.default_proxy_enabled);
        let proto_raw = input
            .default_proxy_protocol
            .as_deref()
            .unwrap_or(&cur.default_proxy_protocol)
            .trim()
            .to_ascii_lowercase();
        if matches!(proto_raw.as_str(), "socks4" | "socks4a") {
            return AppError::invalid("默认代理协议仅支持 http / https / socks5 / system")
                .into_response();
        }
        if enabled && proto_raw != "system" {
            let mut p = whorl_model::Proxy {
                protocol: input
                    .default_proxy_protocol
                    .clone()
                    .unwrap_or_else(|| cur.default_proxy_protocol.clone()),
                host: input
                    .default_proxy_host
                    .clone()
                    .unwrap_or_else(|| cur.default_proxy_host.clone()),
                port: input.default_proxy_port.unwrap_or(cur.default_proxy_port),
                username: input
                    .default_proxy_username
                    .clone()
                    .unwrap_or_else(|| cur.default_proxy_username.clone()),
                ..Default::default()
            };
            if let Err(msg) = crate::proxyvalidate::validate_proxy(&mut p) {
                return AppError::invalid(msg).into_response();
            }
            if !p.username.is_empty() && p.protocol == "socks4" {
                return AppError::invalid(
                    "SOCKS4 代理不支持账号密码认证，请改用 SOCKS5 / HTTP / HTTPS",
                )
                .into_response();
            }
        }
    }
    let result = app.store.patch_settings(|st| {
        if let Some(v) = input.lock_proxy_fingerprint {
            st.lock_proxy_fingerprint = Some(v);
        }
        if let Some(v) = input.developer_mode {
            st.developer_mode = v;
        }
        if let Some(v) = &input.api_addr {
            st.api_addr = v.clone();
        }
        if let Some(v) = &input.kernel_path {
            st.kernel_path = v.clone();
        }
        if let Some(v) = &input.default_os_type {
            st.default_os_type = v.clone();
        }
        if let Some(v) = &input.default_core {
            st.default_core = v.clone();
        }
        if let Some(v) = input.headless {
            st.headless = v;
        }
        if let Some(v) = &input.display {
            st.display = v.clone();
        }
        if let Some(v) = input.start_port {
            st.start_port = v;
        }
        if let Some(v) = input.verify_on_open {
            st.verify_on_open = v;
        }
        if let Some(v) = &input.theme {
            st.theme = v.clone();
        }
        if let Some(v) = &input.ip_check_service {
            st.ip_check_service = v.clone();
        }
        if let Some(v) = &input.cache_dir {
            st.cache_dir = v.clone();
        }
        if let Some(v) = input.clean_cycle {
            st.clean_cycle = v;
        }
        if let Some(v) = input.disk_limit {
            st.disk_limit = v;
        }
        if let Some(v) = input.memory_limit {
            st.memory_limit = v;
        }
        if let Some(v) = input.auto_start {
            st.auto_start = v;
        }
        if let Some(v) = &input.language {
            st.language = v.clone();
        }
        if let Some(v) = &input.shortcut {
            st.shortcut = v.clone();
        }
        if let Some(v) = input.default_proxy_enabled {
            st.default_proxy_enabled = v;
        }
        // 在写锁内比较当前连接，避免并发保存时沿用其他端点的密码。
        let mut changed = false;
        if let Some(v) = &input.default_proxy_protocol {
            let p = v.trim().to_ascii_lowercase();
            let protocol = if p.is_empty() {
                "http".to_string()
            } else if p == "socks5h" {
                "socks5".to_string()
            } else {
                p
            };
            let old = st.default_proxy_protocol.as_str();
            changed |= protocol != if old.is_empty() { "http" } else { old };
            st.default_proxy_protocol = protocol;
        }
        if let Some(v) = &input.default_proxy_host {
            changed |= st.default_proxy_host != v.trim();
            st.default_proxy_host = v.trim().to_string();
        }
        if let Some(v) = input.default_proxy_port {
            changed |= st.default_proxy_port != v;
            st.default_proxy_port = v;
        }
        if let Some(v) = &input.default_proxy_username {
            changed |= st.default_proxy_username != *v;
            st.default_proxy_username = v.clone();
        }
        if let Some(v) = &input.default_proxy_password {
            st.default_proxy_password = v.clone();
        } else if changed {
            st.default_proxy_password.clear();
        }
        if st.default_proxy_username.is_empty() {
            st.default_proxy_password.clear();
        }
    });
    if let Err(e) = result {
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::STORE_ERROR,
            e.to_string(),
        )
        .into_response();
    }
    if let Some(v) = &input.kernel_path {
        app.set_kernel_path(v.clone());
        crate::kernel_jobs::invalidate_integrity();
    }
    ok(&json!({"ok": true, "settings": settings_view(&app)}))
}
