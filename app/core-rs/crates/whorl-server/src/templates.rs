//! 窗口模板 CRUD 与跨窗口指纹相似度检查 HTTP 处理器。

use std::collections::HashMap;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use whorl_consistency::{DEFAULT_SIMILARITY_THRESHOLD, check_window_similarity};
use whorl_model::{WindowTemplate, canonicalize_keys};

use crate::app::SharedApp;
use crate::error::AppError;
use crate::util::{
    json_kind, json_response, ok, parse_first_value, path_segment, query_get, query_pairs,
    read_body, val,
};

const TEMPLATE_INPUT_KEYS: &[&str] = &[
    "id",
    "name",
    "description",
    "createdAt",
    "updatedAt",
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
    "fromWindowId",
];

fn default_template_name(base: &str) -> String {
    let suffix = " 模板";
    let base = base.trim();
    if base.is_empty() {
        return "窗口模板".to_string();
    }
    let max_base =
        whorl_model::template::TEMPLATE_NAME_MAX_CHARS.saturating_sub(suffix.chars().count());
    let truncated: String = base.chars().take(max_base).collect();
    format!("{truncated}{suffix}")
}

/// 把请求体解析成 JSON 对象（空 body 视为 `{}`），键名按 `keys` 做大小写归一并拒绝未知键。
fn parse_object_bytes(
    body: &[u8],
    keys: &'static [&'static str],
    extra_allowed: &[&str],
) -> Result<Map<String, Value>, AppError> {
    let mut v = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        parse_first_value(body).map_err(|e| AppError::bad_request(format!("JSON 解析失败: {e}")))?
    };
    if v.is_null() {
        v = json!({});
    }
    canonicalize_keys(&mut v, keys);
    match v {
        Value::Object(map) => {
            if let Some(bad) = map
                .keys()
                .find(|k| !keys.contains(&k.as_str()) && !extra_allowed.contains(&k.as_str()))
            {
                return Err(AppError::bad_request(format!(
                    "JSON 解析失败: json: unknown field {bad:?}"
                )));
            }
            Ok(map)
        }
        other => Err(AppError::bad_request(format!(
            "请求体必须是 JSON 对象，收到 {}",
            json_kind(&other)
        ))),
    }
}

fn store_error(e: whorl_store::StoreError) -> Response {
    AppError::store(e.to_string()).into_response()
}

fn window_display_name(w: &whorl_model::Window) -> String {
    if w.name.trim().is_empty() {
        w.id.clone()
    } else {
        w.name.clone()
    }
}

/// `GET /windows/similarity?threshold=0.85&groupId=...&ids=w1,w2`。
pub async fn window_similarity(State(app): State<SharedApp>, req: Request) -> Response {
    let query = req.uri().query().unwrap_or("").to_string();

    let mut threshold = DEFAULT_SIMILARITY_THRESHOLD;
    if query_pairs(&query).iter().any(|(k, _)| k == "threshold") {
        let raw = query_get(&query, "threshold");
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            match trimmed.parse::<f64>() {
                Ok(t) if t.is_finite() && t > 0.0 && t <= 1.0 => threshold = t,
                _ => {
                    return AppError::bad_request("threshold 必须是 (0, 1] 区间内的有限数值")
                        .into_response();
                }
            }
        }
    }

    let group_id = query_get(&query, "groupId").trim().to_string();
    let ids_raw = query_get(&query, "ids");
    let id_filter: Option<Vec<String>> = if ids_raw.trim().is_empty() {
        None
    } else {
        Some(
            ids_raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
        )
    };

    let mut windows: Vec<whorl_model::Window> = app
        .store
        .list_windows()
        .into_iter()
        .filter(|w| group_id.is_empty() || w.group_id == group_id)
        .filter(|w| {
            id_filter
                .as_ref()
                .is_none_or(|ids| ids.iter().any(|id| id == &w.id))
        })
        .collect();
    whorl_model::sort_windows(&mut windows);

    let report = check_window_similarity(&windows, threshold);
    let mut body = val(&report);
    if let Some(pairs) = body.get_mut("highRiskPairs").and_then(Value::as_array_mut)
        && !pairs.is_empty()
    {
        let mut name_by_id: HashMap<&str, String> = HashMap::with_capacity(windows.len());
        for w in &windows {
            name_by_id
                .entry(w.id.as_str())
                .or_insert_with(|| window_display_name(w));
        }
        let name_of = |id: &str| -> String {
            name_by_id
                .get(id)
                .cloned()
                .or_else(|| app.store.get_window(id).map(|w| window_display_name(&w)))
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
                let name_a = name_of(&a);
                let name_b = name_of(&b);
                obj.insert("windowAName".into(), json!(name_a));
                obj.insert("windowBName".into(), json!(name_b));
            }
        }
    }
    ok(&body)
}

/// `GET /templates`。
pub async fn list_templates(State(app): State<SharedApp>, _req: Request) -> Response {
    let items: Vec<Value> = app.store.list_templates().iter().map(val).collect();
    let total = items.len();
    ok(&json!({"items": items, "total": total}))
}

/// `POST /templates`：直接传模板字段，或传 `fromWindowId` 从已有窗口提取。
pub async fn create_template(State(app): State<SharedApp>, req: Request) -> Response {
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let map = match parse_object_bytes(&body, TEMPLATE_INPUT_KEYS, &[]) {
        Ok(m) => m,
        Err(e) => return e.into_response(),
    };

    let from_window_id = map
        .get("fromWindowId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    let mut tpl = if !from_window_id.is_empty() {
        let Some(w) = app.store.get_window(&from_window_id) else {
            return AppError::not_found(format!("窗口不存在: {from_window_id}")).into_response();
        };
        let name = map
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| default_template_name(&w.name));
        let description = map
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        WindowTemplate::from_window(&name, &description, &w)
    } else {
        let mut pure = map.clone();
        pure.remove("fromWindowId");
        match serde_json::from_value::<WindowTemplate>(Value::Object(pure)) {
            Ok(t) => t,
            Err(e) => {
                return AppError::bad_request(format!("模板字段解析失败: {e}")).into_response();
            }
        }
    };

    tpl.name = tpl.name.trim().to_string();
    tpl.id.clear();
    tpl.created_at = 0;
    tpl.updated_at = 0;

    if let Err(e) = tpl.validate() {
        return AppError::invalid(e.to_string()).into_response();
    }
    match app.store.add_template(tpl) {
        Ok(saved) => json_response(StatusCode::CREATED, &val(&saved)),
        Err(e) => store_error(e),
    }
}

/// `PUT /templates/{id}`：局部或整对象合并更新并校验。
pub async fn update_template(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(cur) = app.store.get_template(&id) else {
        return AppError::not_found(format!("模板不存在: {id}")).into_response();
    };
    let body = match read_body(req).await {
        Ok(b) => b,
        Err(e) => return AppError::bad_request(format!("JSON 解析失败: {e}")).into_response(),
    };
    let map = match parse_object_bytes(&body, TEMPLATE_INPUT_KEYS, &[]) {
        Ok(m) => m,
        Err(e) => return e.into_response(),
    };
    if map.contains_key("fromWindowId") {
        return AppError::invalid("更新模板不支持 fromWindowId，请重新创建模板").into_response();
    }

    let mut merged = match serde_json::to_value(&cur) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    for (k, v) in map {
        merged.insert(k, v);
    }
    merged.insert("id".into(), json!(cur.id));
    merged.insert("createdAt".into(), json!(cur.created_at));

    let mut next: WindowTemplate = match serde_json::from_value(Value::Object(merged)) {
        Ok(t) => t,
        Err(e) => return AppError::bad_request(format!("模板字段解析失败: {e}")).into_response(),
    };
    next.name = next.name.trim().to_string();
    if let Err(e) = next.validate() {
        return AppError::invalid(e.to_string()).into_response();
    }
    match app.store.put_template(next) {
        Ok(()) => match app.store.get_template(&id) {
            Some(saved) => ok(&val(&saved)),
            None => AppError::not_found(format!("模板不存在: {id}")).into_response(),
        },
        Err(e) => store_error(e),
    }
}

/// `DELETE /templates/{id}`。
pub async fn delete_template(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    match app.store.delete_template(&id) {
        Ok(true) => ok(&json!({"deleted": id})),
        Ok(false) => AppError::not_found(format!("模板不存在: {id}")).into_response(),
        Err(e) => store_error(e),
    }
}
