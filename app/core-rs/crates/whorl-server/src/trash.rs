//! 窗口回收站：软删除压缩暂存、列表（`?q=` 过滤）、批量恢复、指定彻底删除与清空。
//!
//! 数据层只操作 `deleted_at` 标记（见 `whorl-store` 的回收站方法）；HTTP 层负责停机、
//! `window_lock` 串行化与 `profiles/<sanitized>` / `trash/<sanitized>.tar.gz` 的压缩与清理。
//! 回收站压缩与还原实现位于 `whorl_launcher::profile_archive`，绝不在 `archives/` 生成文件。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use whorl_launcher::profile_archive::{
    prepare_profile_trash, profile_info, purge_window_artifacts, remove_trash_archive,
    restore_profile_from_trash, trash_archive_bytes, trash_stored_bytes,
};
use whorl_model::{Window, now_millis};

use crate::app::{App, SharedApp};
use crate::archive::{remove_profile_dir, sanitize_profile_name};
use crate::bundle_routes::window_lock;
use crate::error::{AppError, codes};
use crate::util::{ok, parse_first_value, query_get, read_body};
use crate::wire::new_decorator_from;

fn profile_path(app: &App, id: &str) -> PathBuf {
    app.home().join("profiles").join(sanitize_profile_name(id))
}

fn store_err(e: impl std::fmt::Display) -> AppError {
    AppError::store(e.to_string())
}

fn fs_conflict_err(prefix: &str, e: impl std::fmt::Display) -> AppError {
    AppError::new(
        StatusCode::CONFLICT,
        codes::FS_ERROR,
        format!("{prefix}: {e}"),
    )
}

/// 解析 `{ "ids": [...] }`：空请求体、非法 JSON、缺 `ids` 或非字符串元素一律 400。
/// 重复 id 按首次出现去重；`ids: []` 视为合法空批次（幂等返回空结果）。
fn parse_ids(body: &[u8]) -> Result<Vec<String>, AppError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Err(AppError::bad_request(
            "请求体不能为空，需包含 ids 字符串数组",
        ));
    }
    let v = parse_first_value(body)
        .map_err(|e| AppError::bad_request(format!("JSON 解析失败: {e}")))?;
    let Some(arr) = v.get("ids").and_then(Value::as_array) else {
        return Err(AppError::bad_request("ids 必须是字符串数组"));
    };
    let mut ids = Vec::with_capacity(arr.len());
    let mut seen = HashSet::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str() else {
            return Err(AppError::bad_request("ids 元素必须是字符串"));
        };
        if seen.insert(s.to_string()) {
            ids.push(s.to_string());
        }
    }
    Ok(ids)
}

async fn body_ids(req: Request) -> Result<Vec<String>, Response> {
    let body = read_body(req)
        .await
        .map_err(|e| AppError::bad_request(format!("读取请求体失败: {e}")).into_response())?;
    parse_ids(&body).map_err(IntoResponse::into_response)
}

fn decorate_trash_item(app: &App, d: &crate::wire::Decorator, w: &Window) -> (Value, i64) {
    let bytes = trash_stored_bytes(app.home(), &w.id);
    let mut v = d.decorate(w);
    v.insert("deletedAt".into(), json!(w.deleted_at));
    v.insert("profileBytes".into(), json!(bytes));
    (Value::Object(v), bytes)
}

fn trash_item_matches(v: &Value, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let field = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase()
    };
    let host = v
        .get("proxy")
        .and_then(|p| p.get("host"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    field("name").contains(needle) || field("remark").contains(needle) || host.contains(needle)
}

/// `GET /windows/trash`（可选 `?q=` 匹配 `name` / `remark` / 代理 host）。
pub async fn list_trash(State(app): State<SharedApp>, req: Request) -> Response {
    let needle = query_get(req.uri().query().unwrap_or(""), "q")
        .trim()
        .to_lowercase();
    let trashed = app.store.list_trashed_windows();
    let snap = app.store.read_snapshot();
    let d = new_decorator_from(&snap);
    let mut items = Vec::with_capacity(trashed.len());
    let mut total_bytes = 0i64;
    for w in &trashed {
        let (v, bytes) = decorate_trash_item(&app, &d, w);
        if trash_item_matches(&v, &needle) {
            total_bytes += bytes;
            items.push(v);
        }
    }
    let total = items.len();
    ok(&json!({ "items": items, "total": total, "totalBytes": total_bytes }))
}

/// 调用方已持有 window_lock 并停机。隔离、写库和提交在同一个阻塞任务内完成。
pub async fn soft_delete_response(app: &App, id: &str) -> Result<Value, AppError> {
    let home = app.home().to_path_buf();
    let store = app.store.clone();
    let id = id.to_string();
    tokio::task::spawn_blocking(move || {
        let pending = prepare_profile_trash(&home, &id)
            .map_err(|e| fs_conflict_err("压缩 profile 到回收站失败", e))?;
        let (Some(w), true) = store
            .trash_window(&id, now_millis().max(1))
            .map_err(store_err)?
        else {
            return Err(AppError::not_found(format!("窗口不存在: {id}")));
        };
        let (removed_uncompressed, archive_bytes) = pending.commit();
        Ok(json!({
            "deleted": id,
            "trashed": true,
            "deletedAt": w.deleted_at,
            "profileBytes": archive_bytes,
            "profileRemoved": removed_uncompressed,
            "archived": "",
        }))
    })
    .await
    .map_err(|e| fs_conflict_err("软删 profile 任务异常中止", e))?
}

/// 供 `server::delete_window` `?permanent=true` 分支调用：调用方须已持有 `window_lock`、
/// 停机并通过 `check_profile`。直接清理 `profiles/<id>` 与 `trash/<id>.tar.gz` 后删记录，
/// 绝不往 `archives/` 写归档。
pub async fn permanent_delete_response(app: &App, id: &str) -> Result<Value, AppError> {
    let home = app.home().to_path_buf();
    let id_owned = id.to_string();
    let profile_dir = profile_path(app, id);
    let task = tokio::task::spawn_blocking(move || -> Result<(bool, i64), String> {
        let (dir_existed, _) = profile_info(&profile_dir);
        let existed = dir_existed || trash_archive_bytes(&home, &id_owned) > 0;
        let freed = purge_window_artifacts(&home, &id_owned)?;
        Ok((existed, freed))
    })
    .await
    .map_err(|e| fs_conflict_err("清理 profile 任务异常中止", e))?;
    let (existed, freed) = task.map_err(|e| fs_conflict_err("清理 profile 文件失败", e))?;
    match app.store.delete_window(id) {
        Ok(true) => Ok(json!({
            "deleted": id,
            "trashed": false,
            "archived": "",
            "profileRemoved": existed,
            "profileBytes": freed,
        })),
        Ok(false) => Err(AppError::not_found(format!("窗口不存在: {id}"))),
        Err(e) => Err(store_err(e)),
    }
}

/// store 恢复失败时回滚刚解压的 `profiles/<id>`，保留 `trash/<id>.tar.gz`。
async fn rollback_extracted_profile(app: &App, id: &str, extracted: bool) {
    if !extracted {
        return;
    }
    let dir = profile_path(app, id);
    let task_id = id.to_string();
    let log_dir = dir.clone();
    match tokio::task::spawn_blocking(move || remove_profile_dir(&dir)).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => {
            tracing::error!(
                "[whorl] 恢复回滚 {task_id}：清理刚解压目录 {} 失败（保留压缩包）: {e}",
                log_dir.display()
            );
        }
        Err(e) => {
            tracing::error!(
                "[whorl] 恢复回滚 {task_id}：清理目录任务异常中止（目录 {}）: {e}",
                log_dir.display()
            );
        }
    }
}

/// 按与 window_lock 一致的 profile 键排序去重后依次获取批量操作涉及的 `window_lock`，避免并发交错与交叉死锁。
async fn acquire_window_locks(
    home: &Path,
    ids: &[String],
) -> Vec<tokio::sync::OwnedMutexGuard<()>> {
    let mut lock_ids: Vec<_> = ids
        .iter()
        .map(|id| crate::runtime::profile_key(id))
        .collect();
    lock_ids.sort();
    lock_ids.dedup();
    let mut guards = Vec::with_capacity(lock_ids.len());
    for id in &lock_ids {
        guards.push(window_lock(home, id).lock_owned().await);
    }
    guards
}

/// `POST /windows/trash/restore`：两阶段批量恢复回收站窗口：
/// 1. 在确定顺序的 `window_lock` 下逐项校验并解压压缩包，收集 `ready` 与 `failed`；
/// 2. 对全部 `ready` 项单次调用 `Store::restore_windows` 落盘；
/// 3. 已提交项清理回收站压缩包，未提交或落盘失败项回滚刚解压的 profile 目录。
pub async fn restore_trash(State(app): State<SharedApp>, req: Request) -> Response {
    let ids = match body_ids(req).await {
        Ok(ids) => ids,
        Err(resp) => return resp,
    };
    let guards = acquire_window_locks(app.home(), &ids).await;
    // 请求断开后继续持锁，直到恢复提交或回滚完毕。
    tokio::spawn(async move {
        let _guards = guards;
        restore_items(app, ids).await
    })
    .await
    .unwrap_or_else(|e| store_err(e).into_response())
}

async fn restore_items(app: SharedApp, ids: Vec<String>) -> Response {
    let mut ready: Vec<(String, bool)> = Vec::new();
    let mut failed: Vec<Value> = Vec::new();
    for id in &ids {
        let Some(cur) = app.store.get_window_any(id) else {
            continue;
        };
        if cur.deleted_at <= 0 {
            continue;
        }
        let restore_home = app.home().to_path_buf();
        let restore_id = id.clone();
        match tokio::task::spawn_blocking(move || {
            restore_profile_from_trash(&restore_home, &restore_id)
        })
        .await
        {
            Ok(Ok(extracted)) => ready.push((id.clone(), extracted)),
            Ok(Err(e)) => {
                failed.push(json!({ "id": id, "error": e }));
            }
            Err(e) => {
                failed.push(json!({ "id": id, "error": format!("解压任务异常中止: {e}") }));
            }
        }
    }

    let mut restored_items: Vec<Window> = Vec::new();
    if !ready.is_empty() {
        let ready_ids: Vec<String> = ready.iter().map(|(id, _)| id.clone()).collect();
        match app.store.restore_windows(&ready_ids) {
            Ok(list) => {
                let mut restored_map: HashMap<String, Window> =
                    list.into_iter().map(|w| (w.id.clone(), w)).collect();
                for (id, extracted) in ready {
                    if let Some(w) = restored_map.remove(&id) {
                        if extracted {
                            let remove_home = app.home().to_path_buf();
                            let remove_id = id.clone();
                            let log_id = id.clone();
                            match tokio::task::spawn_blocking(move || {
                                remove_trash_archive(&remove_home, &remove_id)
                            })
                            .await
                            {
                                Ok(Ok(_)) => {}
                                Ok(Err(e)) => {
                                    tracing::warn!(
                                        "[whorl] 恢复 {log_id}：目录已还原，但删除回收站压缩包失败: {e}"
                                    );
                                }
                                Err(e) => {
                                    tracing::warn!(
                                        "[whorl] 恢复 {log_id}：目录已还原，但删除回收站压缩包任务异常中止: {e}"
                                    );
                                }
                            }
                        }
                        restored_items.push(w);
                    } else {
                        rollback_extracted_profile(&app, &id, extracted).await;
                        failed.push(json!({ "id": id, "error": "窗口不在回收站或已被恢复" }));
                    }
                }
            }
            Err(e) => {
                let msg = format!("恢复窗口记录失败: {e}");
                for (id, extracted) in ready {
                    rollback_extracted_profile(&app, &id, extracted).await;
                    failed.push(json!({ "id": id, "error": msg }));
                }
            }
        }
    }
    let snap = app.store.read_snapshot();
    let d = new_decorator_from(&snap);
    let restored_ids: Vec<String> = restored_items.iter().map(|w| w.id.clone()).collect();
    let views: Vec<Value> = restored_items
        .iter()
        .map(|w| Value::Object(d.decorate(w)))
        .collect();
    let count = views.len();
    ok(&json!({
        "restored": views,
        "restoredIds": restored_ids,
        "count": count,
        "failed": failed,
    }))
}

/// 两阶段安全批量彻底删除回收站窗口（内部按确定顺序获取 `window_lock`）：
///
/// - 阶段 1：逐项确认 `deleted_at > 0`、停机、`check_profile` 校验并 `purge_window_artifacts`
///   清理 `profiles/<id>` 与 `trash/<id>.tar.gz`，收集 `ready` 与 `failed`；
/// - 阶段 2：对全部 `ready` 项单次调用 `purge_trashed_windows` 移除记录，仅成功移除的项
///   进入 `purgedIds` 并累加 `freedBytes`。
async fn purge_items(app: SharedApp, ids: Vec<String>) -> Response {
    let guards = acquire_window_locks(app.home(), &ids).await;
    tokio::spawn(async move {
        let _guards = guards;
        ok(&purge_locked(&app, &ids).await)
    })
    .await
    .unwrap_or_else(|e| store_err(e).into_response())
}

async fn purge_locked(app: &SharedApp, ids: &[String]) -> Value {
    let mut ready: Vec<(String, i64)> = Vec::new();
    let mut failed: Vec<Value> = Vec::new();
    for id in ids {
        let Some(cur) = app.store.get_window_any(id) else {
            failed.push(json!({ "id": id, "error": "窗口不存在或不在回收站" }));
            continue;
        };
        if cur.deleted_at <= 0 {
            failed.push(json!({ "id": id, "error": "窗口不在回收站，拒绝彻底删除" }));
            continue;
        }
        if let Err(e) = app.runtime().close(id).await
            && !matches!(e, crate::runtime::RuntimeError::WindowNotRunning(_))
        {
            failed.push(json!({ "id": id, "error": format!("关闭运行中窗口失败: {e}") }));
            continue;
        }
        if let Err(msg) = app
            .store
            .with_data(|d| whorl_launcher::check_profile(&d.windows, id))
        {
            failed.push(json!({ "id": id, "error": msg }));
            continue;
        }
        let purge_home = app.home().to_path_buf();
        let purge_id = id.clone();
        match tokio::task::spawn_blocking(move || purge_window_artifacts(&purge_home, &purge_id))
            .await
        {
            Ok(Ok(bytes)) => ready.push((id.clone(), bytes)),
            Ok(Err(e)) => {
                failed.push(json!({
                    "id": id,
                    "error": format!("删除 profile 文件失败（已保留回收站记录，可重试）: {e}"),
                }));
            }
            Err(e) => {
                failed.push(json!({
                    "id": id,
                    "error": format!("删除 profile 任务异常中止（已保留回收站记录，可重试）: {e}"),
                }));
            }
        }
    }

    let mut purged_ids: Vec<String> = Vec::new();
    let mut freed_bytes = 0i64;
    if !ready.is_empty() {
        let ready_ids: Vec<String> = ready.iter().map(|(id, _)| id.clone()).collect();
        match app.store.purge_trashed_windows(&ready_ids) {
            Err(e) => {
                let msg = format!("profile 文件已删除，但删除回收站记录失败: {e}");
                for (id, _) in ready {
                    tracing::warn!("[whorl] 回收站清理 {id}：文件已删，但删记录失败: {e}");
                    failed.push(json!({ "id": id, "error": msg }));
                }
            }
            Ok(removed) => {
                let removed_ids: HashSet<String> = removed.into_iter().map(|w| w.id).collect();
                for (id, freed) in ready {
                    if removed_ids.contains(&id) {
                        freed_bytes += freed;
                        purged_ids.push(id);
                    } else {
                        failed.push(json!({ "id": id, "error": "窗口不在回收站或已被清理" }));
                    }
                }
            }
        }
    }
    let count = purged_ids.len();
    json!({
        "purgedIds": purged_ids,
        "freedBytes": freed_bytes,
        "failed": failed,
        "count": count,
    })
}

/// `POST /windows/trash/purge`：彻底删除指定回收站窗口并释放其压缩包与 profile 目录。
pub async fn purge_trash(State(app): State<SharedApp>, req: Request) -> Response {
    let ids = match body_ids(req).await {
        Ok(ids) => ids,
        Err(resp) => return resp,
    };
    purge_items(app, ids).await
}

/// `POST /windows/trash/empty`：清空整个回收站（复用逐项安全彻底删除逻辑）。
pub async fn empty_trash(State(app): State<SharedApp>, _req: Request) -> Response {
    let ids: Vec<String> = app
        .store
        .list_trashed_windows()
        .into_iter()
        .map(|w| w.id)
        .collect();
    purge_items(app, ids).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn batch_locks_deduplicate_profile_aliases() {
        let ids = ["a/b", "a_b", "A_B", "other"].map(String::from);
        let guards = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            acquire_window_locks(Path::new("batch-lock-test"), &ids),
        )
        .await
        .expect("同一 profile 键不得重复加锁");
        assert_eq!(guards.len(), if cfg!(windows) { 2 } else { 3 });
    }
}
