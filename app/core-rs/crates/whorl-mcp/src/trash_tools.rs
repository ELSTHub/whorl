//! MCP 窗口回收站工具：`list_trash` / `restore_windows` / `purge_trash`。
//!
//! profile 压缩暂存、解压还原与彻底清理统一复用 `whorl_launcher::profile_archive`。

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};
use whorl_launcher::launchargs::profile_dir;
use whorl_launcher::profile_archive::{
    purge_window_artifacts, remove_profile_dir, remove_trash_archive, restore_profile_from_trash,
    trash_stored_bytes,
};

use crate::service::McpService;

fn tool(
    name: &str,
    description: &str,
    input_schema: Value,
    read_only: bool,
    destructive: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "title": name,
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "idempotentHint": false,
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

/// 本模块提供的 3 个回收站工具定义。
#[must_use]
pub(crate) fn trash_tool_defs() -> Vec<Value> {
    vec![
        tool(
            "list_trash",
            "列出回收站中的窗口（软删除项），含删除时间、备注、原代理 id 与压缩暂存体积（profileBytes）；可用 q 按名称或备注过滤。",
            obj_schema(
                json!({
                    "q": { "type": "string", "description": "可选搜索词，按窗口名称或备注过滤（不区分大小写）" }
                }),
                &[],
            ),
            true,
            false,
        ),
        tool(
            "restore_windows",
            "批量恢复回收站中的窗口到正常列表（保留原 id、配置、备注，并从 trash/<id>.tar.gz 解压还原 profile 目录）。",
            obj_schema(
                json!({
                    "windowIds": { "type": "array", "items": { "type": "string" }, "description": "要恢复的回收站窗口 id 列表（必填，非空）" }
                }),
                &["windowIds"],
            ),
            false,
            false,
        ),
        tool(
            "purge_trash",
            "彻底删除回收站中的指定窗口（windowIds）或清空整个回收站（emptyAll=true），同时删除 trash/<id>.tar.gz 与 profile 目录并返回释放字节数（不生成 archives 归档）；绝不会删除正常窗口。",
            obj_schema(
                json!({
                    "windowIds": { "type": "array", "items": { "type": "string" }, "description": "要彻底删除的回收站窗口 id 列表；仅清理回收站项，正常窗口 id 会被忽略" },
                    "emptyAll": { "type": "boolean", "description": "true 时清空整个回收站" }
                }),
                &[],
            ),
            false,
            true,
        ),
    ]
}

pub(crate) fn is_trash_tool(name: &str) -> bool {
    matches!(name, "list_trash" | "restore_windows" | "purge_trash")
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

/// 分发回收站工具调用（返回 MCP `content` + `structuredContent` + `isError` 结果）。
pub(crate) async fn call_trash_tool(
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
        "list_trash" => list_trash(service, a),
        "restore_windows" => restore_windows(service, a).await,
        "purge_trash" => purge_trash(service, a).await,
        other => Err(format!("未知回收站工具: {other}")),
    };
    match res {
        Ok(mut v) => {
            crate::redact::redact_json_with_secrets(&mut v, secrets);
            tool_ok(v)
        }
        Err(msg) => tool_err(msg),
    }
}

fn parse_ids(a: &Value, key: &str, required_non_empty: bool) -> Result<Vec<String>, String> {
    let Some(raw) = a.get(key).filter(|v| !v.is_null()) else {
        if required_non_empty {
            return Err(format!("缺少必填参数 {key}（非空字符串数组）"));
        }
        return Ok(Vec::new());
    };
    let arr = raw
        .as_array()
        .ok_or_else(|| format!("{key} 必须是字符串数组"))?;
    let mut ids: Vec<String> = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{key} 元素必须是非空字符串"))?;
        if !ids.iter().any(|existing| existing == s) {
            ids.push(s.to_string());
        }
    }
    if required_non_empty && ids.is_empty() {
        return Err(format!("{key} 不能为空数组"));
    }
    Ok(ids)
}

fn list_trash(service: &McpService, a: &Value) -> Result<Value, String> {
    let q = a
        .get("q")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let home = &service.config.home;
    let mut items = Vec::new();
    let mut total_bytes = 0i64;
    for w in service.store.list_trashed_windows() {
        if !q.is_empty()
            && !w.name.to_lowercase().contains(&q)
            && !w.remark.to_lowercase().contains(&q)
        {
            continue;
        }
        let profile_bytes = trash_stored_bytes(home, &w.id);
        total_bytes = total_bytes.saturating_add(profile_bytes);
        items.push(json!({
            "id": w.id,
            "name": w.name,
            "remark": w.remark,
            "proxyId": w.proxy_id,
            "groupId": w.group_id,
            "deletedAt": w.deleted_at,
            "profileBytes": profile_bytes,
        }));
    }
    Ok(json!({ "count": items.len(), "totalBytes": total_bytes, "items": items }))
}

fn rollback_extracted_profile(home: &std::path::Path, id: &str) {
    if let Err(e) = remove_profile_dir(&profile_dir(home, id)) {
        tracing::warn!("[whorl-mcp] 回滚还原目录失败 {id}: {e}");
    }
}

async fn restore_windows(service: &McpService, a: &Value) -> Result<Value, String> {
    let ids = parse_ids(a, "windowIds", true)?;
    let home = service.config.home.clone();
    let store = service.store.clone();
    tokio::task::spawn_blocking(move || {
        let home = home.as_path();
        let mut ready: Vec<(String, bool)> = Vec::new();
        let mut failed = Vec::new();
        for id in &ids {
            let Some(cur) = store.get_window_any(id) else {
                failed.push(json!({ "id": id, "error": "窗口不存在或不在回收站" }));
                continue;
            };
            if cur.deleted_at <= 0 {
                failed.push(json!({ "id": id, "error": "窗口不在回收站" }));
                continue;
            }
            match restore_profile_from_trash(home, id) {
                Ok(extracted) => ready.push((id.clone(), extracted)),
                Err(e) => {
                    failed.push(json!({ "id": id, "error": e }));
                }
            }
        }

        let mut restored_ids = Vec::new();
        let mut items = Vec::new();
        if !ready.is_empty() {
            let ready_ids: Vec<String> = ready.iter().map(|(id, _)| id.clone()).collect();
            match store.restore_windows(&ready_ids) {
                Ok(restored) => {
                    let mut restored_map: HashMap<String, whorl_model::Window> =
                        restored.into_iter().map(|w| (w.id.clone(), w)).collect();
                    for (id, extracted) in ready {
                        if let Some(w) = restored_map.remove(&id) {
                            if extracted && let Err(e) = remove_trash_archive(home, &id) {
                                tracing::warn!(
                                    "[whorl-mcp] 清理已恢复的回收站压缩包失败 {id}: {e}"
                                );
                            }
                            restored_ids.push(w.id.clone());
                            items.push(serde_json::to_value(w).unwrap_or(Value::Null));
                        } else {
                            if extracted {
                                rollback_extracted_profile(home, &id);
                            }
                            failed.push(json!({ "id": id, "error": "窗口不在回收站或已被恢复" }));
                        }
                    }
                }
                Err(e) => {
                    let msg = format!("恢复窗口记录失败: {e}");
                    for (id, extracted) in ready {
                        if extracted {
                            rollback_extracted_profile(home, &id);
                        }
                        failed.push(json!({ "id": id, "error": msg }));
                    }
                }
            }
        }
        Ok(json!({
            "count": items.len(),
            "restoredIds": restored_ids,
            "items": items,
            "failed": failed,
        }))
    })
    .await
    .map_err(|e| format!("批量恢复任务异常中止: {e}"))?
}

async fn purge_trash(service: &McpService, a: &Value) -> Result<Value, String> {
    let empty_all = a.get("emptyAll").and_then(Value::as_bool).unwrap_or(false);
    let ids = parse_ids(a, "windowIds", false)?;
    if !empty_all && ids.is_empty() {
        return Err("请提供非空 windowIds 或设置 emptyAll: true（拒绝无条件清空）".to_string());
    }
    let target_ids: Vec<String> = if empty_all {
        service
            .store
            .list_trashed_windows()
            .into_iter()
            .map(|w| w.id)
            .collect()
    } else {
        ids
    };
    let mut candidates = Vec::new();
    let mut failed = Vec::new();
    for id in &target_ids {
        let Some(cur) = service.store.get_window_any(id) else {
            failed.push(json!({ "id": id, "error": "窗口不存在或不在回收站" }));
            continue;
        };
        if cur.deleted_at <= 0 {
            failed.push(json!({ "id": id, "error": "窗口不在回收站，拒绝彻底删除" }));
            continue;
        }
        if let Err(e) = service.manager.close(id).await
            && !matches!(e, whorl_launcher::LauncherError::WindowNotRunning(_))
        {
            failed.push(json!({ "id": id, "error": format!("关闭运行中窗口失败: {e}") }));
            continue;
        }
        candidates.push(id.clone());
    }
    let home = service.config.home.clone();
    let store = service.store.clone();
    tokio::task::spawn_blocking(move || {
        let mut ready: Vec<(String, i64)> = Vec::new();
        for id in &candidates {
            if store.get_window_any(id).is_none_or(|w| w.deleted_at <= 0) {
                failed.push(json!({ "id": id, "error": "窗口不存在或不在回收站" }));
                continue;
            }
            if let Err(msg) = store.with_data(|d| whorl_launcher::check_profile(&d.windows, id)) {
                failed.push(json!({ "id": id, "error": msg }));
                continue;
            }
            match purge_window_artifacts(&home, id) {
                Ok(bytes) => ready.push((id.clone(), bytes)),
                Err(err) => {
                    failed.push(json!({
                        "id": id,
                        "error": format!("{err}（已保留回收站记录，可重试）"),
                    }));
                }
            }
        }

        let mut purged_ids = Vec::new();
        let mut freed_bytes = 0i64;
        if !ready.is_empty() {
            let ready_ids: Vec<String> = ready.iter().map(|(id, _)| id.clone()).collect();
            match store.purge_trashed_windows(&ready_ids) {
                Ok(removed) => {
                    let removed_ids: HashSet<String> = removed.into_iter().map(|w| w.id).collect();
                    for (id, bytes) in ready {
                        if removed_ids.contains(&id) {
                            freed_bytes = freed_bytes.saturating_add(bytes);
                            purged_ids.push(id);
                        } else {
                            failed.push(json!({ "id": id, "error": "窗口不在回收站或已被清理" }));
                        }
                    }
                }
                Err(e) => {
                    let msg = format!("profile 目录与压缩包已删除，但清理回收站记录失败: {e}");
                    for (id, _) in ready {
                        failed.push(json!({ "id": id, "error": msg }));
                    }
                }
            }
        }
        Ok(json!({
            "count": purged_ids.len(),
            "purgedIds": purged_ids,
            "freedBytes": freed_bytes,
            "failed": failed,
        }))
    })
    .await
    .map_err(|e| format!("批量清理任务异常中止: {e}"))?
}
