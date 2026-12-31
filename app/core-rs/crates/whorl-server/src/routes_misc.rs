//! 其余杂项路由：network/apiKey、整体导入导出、更新检查、内核版本、
//! 代理批量导入/检测、窗口排列、出口风险、指纹重生成。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use whorl_model::{NetworkState, Proxy, Window};
use whorl_net::proxy::{CheckResult, apply_result, check, parse_batch};

use crate::app::{App, SharedApp};
use crate::error::{AppError, codes};
use crate::util::{
    decode_struct, json_response, ok, path_segment, query_get, rfc3339_from_millis, val,
};
use crate::wire::{go_number, go_numbers, new_proxy_view, new_proxy_views, with_runtime};

fn now_ms() -> i64 {
    whorl_model::now_millis()
}

fn store_err(e: impl std::fmt::Display) -> AppError {
    AppError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        codes::STORE_ERROR,
        e.to_string(),
    )
}

fn parse_err(e: impl std::fmt::Display) -> AppError {
    AppError::bad_request(format!("JSON 解析失败: {e}"))
}

async fn read_bytes(req: Request, limit: usize) -> Result<Vec<u8>, String> {
    axum::body::to_bytes(req.into_body(), limit)
        .await
        .map(|b| b.to_vec())
        .map_err(|e| e.to_string())
}

async fn read_struct<T: Default + serde::de::DeserializeOwned>(
    req: Request,
    keys: &'static [&'static str],
) -> Result<T, AppError> {
    let body = read_bytes(req, crate::util::BODY_LIMIT)
        .await
        .map_err(parse_err)?;
    decode_struct(&body, keys).map_err(parse_err)
}

// ---- network / apiKey ----

fn proxy_of_window(app: &App, w: &Window) -> Option<Proxy> {
    if w.proxy_id.is_empty() {
        return None;
    }
    app.store.get_proxy(&w.proxy_id)
}

/// 网络生效视图：走 [`crate::runtime::ensure_network`] 的常驻单例 worker。
///
/// 以前这里每次调用起一条 OS 线程 + 一个全新的 current-thread runtime：W 个窗口就是
/// W+1 条线程 / W+1 个 runtime，并发几次直接线程爆炸；而且 relay 模式起的本地 listener
/// 挂在那次调用私有的 runtime 上，函数返回即随 runtime 一起销毁（与"常驻 runtime 才能
/// 保住 listener"的设计意图相反）。`ensure_network` 内部是无界 channel 投递，handler
/// 天然不阻塞。
async fn effective_of(st: NetworkState, target: Option<Proxy>) -> Map<String, Value> {
    let (res, net_err) = crate::runtime::ensure_network_for(st, target).await;
    let mut m = res.effective();
    if let Some(e) = net_err {
        m.insert("error".into(), json!(e));
    }
    m
}

async fn network_view(app: &App, st: NetworkState, target: Option<&Proxy>) -> Map<String, Value> {
    let eff = effective_of(st.clone(), target.cloned()).await;
    let mut view = Map::new();
    view.insert("mode".into(), json!(st.mode));
    view.insert("relay".into(), val(&st.relay));
    view.insert("updatedAt".into(), json!(st.updated_at));
    view.insert("effective".into(), Value::Object(eff));
    view.insert(
        "windows".into(),
        Value::Array(network_window_states(app, st).await),
    );
    view
}

async fn network_window_states(app: &App, st: NetworkState) -> Vec<Value> {
    let mut out = Vec::new();
    for w in app.store.list_windows() {
        let px = proxy_of_window(app, &w);
        if px.is_none() && st.mode == whorl_model::network::DIRECT {
            continue;
        }
        let eff = effective_of(st.clone(), px.clone()).await;
        let mut item = Map::new();
        item.insert("windowId".into(), json!(w.id));
        item.insert("name".into(), json!(w.name));
        item.insert("proxyId".into(), json!(w.proxy_id));
        item.insert("effective".into(), Value::Object(eff));
        if let Some(p) = px {
            item.insert(
                "proxy".into(),
                json!({"id": p.id, "host": p.host, "port": p.port, "protocol": p.protocol}),
            );
        }
        out.push(Value::Object(item));
    }
    out
}

/// `GET /network` 与 `PUT /network` 共用的生效视图。
async fn network_response(app: &App, st: NetworkState, want_id: Option<&str>) -> Response {
    let target = want_id
        .and_then(|id| app.store.get_window(id))
        .as_ref()
        .and_then(|w| proxy_of_window(app, w));
    let mut view = network_view(app, st, target.as_ref()).await;
    if let Some(id) = want_id {
        view.insert("windowId".into(), json!(id));
    }
    ok(&Value::Object(view))
}

/// `GET /network`：store 原始值 + netroute 的 effective + 每个窗口生效状态。
pub async fn get_network(State(app): State<SharedApp>, req: Request) -> Response {
    let st = app.store.network_state();
    let want = query_get(req.uri().query().unwrap_or(""), "windowId")
        .trim()
        .to_string();
    if !want.is_empty() && app.store.get_window(&want).is_none() {
        return AppError::not_found(format!("窗口不存在: {want}")).into_response();
    }
    network_response(&app, st, (!want.is_empty()).then_some(want.as_str())).await
}

/// `PUT /network`：校验 mode，保留调用方填写的 relay 字段并落盘。
/// Rust 独立分发版没有内置节点目录；不能仅给一个预设 ID 就由服务端补出地址。
pub async fn put_network(State(app): State<SharedApp>, req: Request) -> Response {
    let mut input: NetworkState = match read_struct(req, NetworkState::JSON_KEYS).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    match input.mode.as_str() {
        "direct" | "system" | "relay" => {}
        "" => input.mode = app.store.network_state().mode,
        _ => return AppError::invalid("mode 必须是 direct|system|relay").into_response(),
    }
    let cur = app.store.network_state();
    if input.relay.id.is_empty() {
        input.relay = cur.relay.clone();
    } else {
        if input.relay.host.is_empty() && input.relay.id == cur.relay.id {
            input.relay.host = cur.relay.host.clone();
        }
        if input.relay.port == 0 {
            input.relay.port = cur.relay.port;
        }
        if input.relay.protocol.is_empty() {
            input.relay.protocol = cur.relay.protocol.clone();
        }
        if input.relay.protocol.is_empty() {
            input.relay.protocol = "socks5".into();
        }
    }
    if crate::lock_guard::is_locked(&app)
        && crate::lock_guard::network_connection_changed(&cur, &input)
    {
        return crate::lock_guard::locked_response(crate::lock_guard::PROXY_LOCK_MESSAGE);
    }
    input.updated_at = rfc3339_from_millis(now_ms());
    if let Err(e) = app.store.put_network(input) {
        return store_err(e).into_response();
    }
    let st = app.store.network_state();
    network_response(&app, st, None).await
}

fn api_key_payload(key: &str, created: i64, used: i64) -> Value {
    json!({
        "value": key,
        "createdAt": if created > 0 { Value::String(rfc3339_from_millis(created)) } else { Value::String(String::new()) },
        "lastUsedAt": if used > 0 { Value::String(rfc3339_from_millis(used)) } else { Value::Null },
    })
}

/// `GET /apiKey`：按 Go `apiKeyView` 返回当前生效 key 与时间戳。
pub async fn get_api_key(State(app): State<SharedApp>, _req: Request) -> Response {
    let st = app.store.settings();
    let mut key = app.current_key();
    if key.is_empty() {
        key = st.api_key;
    }
    ok(&api_key_payload(
        &key,
        st.api_key_created_at,
        st.api_key_last_used_at,
    ))
}

/// `POST /apiKey/reset`：生成新 key、立即替换运行期 key 并返回 Go 形状。
pub async fn reset_api_key(State(app): State<SharedApp>, _req: Request) -> Response {
    let key = match app.store.reset_api_key() {
        Ok(k) => k,
        Err(e) => return store_err(e).into_response(),
    };
    app.set_key(&key);
    let st = app.store.settings();
    ok(&api_key_payload(&key, st.api_key_created_at, 0))
}

// ---- 整体导出 / 导入 ----

/// `GET /export`：整库 JSON，清空 apiKey，附平铺计数。
pub async fn export_all(State(app): State<SharedApp>, _req: Request) -> Response {
    let mut d = app.store.data();
    d.settings.api_key.clear();
    d.windows.retain(|w| w.deleted_at == 0);
    let mut response = ok(&json!({
        "exportedAt": now_ms(), "version": 1,
        "windows": d.windows.len(), "proxies": d.proxies.len(), "groups": d.groups.len(),
        "data": d,
    }));
    // 原始备份仍含代理等凭据，不允许 HTTP 缓存保存。
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    response
}

/// 导入窗口 `pluginId` 路径安全校验：拒绝 UNC（`\\`/`//`）、`..` 段与外部盘符绝对路径。
///
/// 相对路径（含 `/`）会与 `e.path` / `id` 匹配本地已入库扩展目录；
/// 绝对路径仅限本数据目录内的路径，或本地已登记扩展的 `e.path`。
pub(crate) fn valid_import_plugin_id(
    home: &Path,
    plugin_ids: &[String],
    store: &whorl_store::Store,
) -> bool {
    let exts = store.list_extensions();
    let home_canon = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    plugin_ids.iter().all(|raw| {
        let s = raw.trim();
        if s.is_empty() || s.starts_with("\\\\") || s.starts_with("//") || s.contains("..") {
            return false;
        }
        let b = s.as_bytes();
        let drive_abs = b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/');
        let drive_rel = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
        if drive_rel && !drive_abs {
            return false;
        }
        if !drive_abs && !s.starts_with('/') && !s.starts_with('\\') {
            return true;
        }
        let p = Path::new(s);
        let canon = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        canon.starts_with(&home_canon)
            || exts
                .iter()
                .any(|e| !e.path.is_empty() && Path::new(&e.path) == p)
    })
}

/// `POST /import`：Replace 语义（仅覆盖提供的 windows/proxies/groups 集合，不覆盖 settings/apiKey）。
pub async fn import_all(State(app): State<SharedApp>, req: Request) -> Response {
    let body = match read_bytes(req, crate::util::BODY_LIMIT).await {
        Ok(b) => b,
        Err(e) => return parse_err(e).into_response(),
    };
    let mut v: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return parse_err(e).into_response(),
    };
    const IMPORT_KEYS: &[&str] = &[
        "version",
        "data",
        "exportedAt",
        "windows",
        "proxies",
        "groups",
    ];
    whorl_model::canonicalize_keys(&mut v, IMPORT_KEYS);
    let Some(obj) = v.as_object_mut() else {
        return parse_err("invalid JSON payload").into_response();
    };
    if let Some(bad) = obj.keys().find(|k| !IMPORT_KEYS.contains(&k.as_str())) {
        return parse_err(format!("json: unknown field {bad:?}")).into_response();
    }
    if obj.get("version").is_some_and(|v| v.as_u64() != Some(1)) {
        return AppError::invalid("不支持的导入版本").into_response();
    }
    if obj.get("exportedAt").is_some_and(|v| v.as_u64().is_none()) {
        return AppError::invalid("exportedAt 必须是非负整数").into_response();
    }
    let mut data_value = obj.remove("data").unwrap_or(Value::Null);
    // Go 的 encoding/json 每一层都做"精确匹配优先、其次大小写不敏感"；serde 完全区分大小写，
    // 且 Data 的每个字段都带 `#[serde(default)]` —— `Windows` / `Name` / `OsType` 这类键会被
    // 当未知键静默丢掉，得到一份全零 Data 并直接落盘（静默写入空名窗口）。导入前逐层归一。
    canonicalize_data(&mut data_value);
    // 顶层计数只用于校验，实际替换内容始终来自 data 内的数组。
    for name in ["windows", "proxies", "groups"] {
        if let Some(count) = obj.get(name)
            && data_value
                .get(name)
                .and_then(Value::as_array)
                .is_none_or(|items| count.as_u64() != Some(items.len() as u64))
        {
            return AppError::invalid(format!("{name} 计数与 data.{name} 不符")).into_response();
        }
    }
    let has = |name: &str| data_value.get(name).is_some_and(|x| !x.is_null());
    if !has("windows") && !has("proxies") && !has("groups") {
        return AppError::invalid("data 里没有 windows/proxies/groups").into_response();
    }
    let replace_windows = has("windows");
    let replace_proxies = has("proxies");
    let replace_groups = has("groups");
    let mut d: whorl_store::Data = match serde_json::from_value(data_value) {
        Ok(d) => d,
        Err(e) => return parse_err(e).into_response(),
    };
    let mut seen_profiles = HashSet::new();
    if replace_windows {
        let mut seen_ids = HashSet::new();
        for w in &mut d.windows {
            if w.deleted_at != 0 {
                return AppError::invalid("仅支持导入正常窗口，不能导入回收站记录").into_response();
            }
            if w.id.is_empty()
                || w.id.len() > 64
                || !w
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return AppError::invalid(format!(
                    "导入窗口 id 非法（须非空、≤64 字节且仅含字母数字 _ -）: {:?}",
                    w.id
                ))
                .into_response();
            }
            if !seen_ids.insert(w.id.clone()) {
                return AppError::invalid(format!("导入窗口 id 重复: {}", w.id)).into_response();
            }
            if !seen_profiles.insert(crate::runtime::profile_key(&w.id)) {
                return AppError::invalid(format!("导入窗口 profile 目录名冲突: {}", w.id))
                    .into_response();
            }
            if !valid_import_plugin_id(app.home(), &w.plugin_id, &app.store) {
                return AppError::invalid(format!(
                    "导入窗口 {} 的 pluginId 含非法路径（禁止 UNC / .. / 外部绝对路径）",
                    w.id
                ))
                .into_response();
            }
            w.device_tls_error_ignore_switch = false;
            if let Err(e) = w.validate_in_place() {
                return AppError::invalid(e.to_string()).into_response();
            }
        }
    }
    if replace_proxies {
        for p in &mut d.proxies {
            if let Err(msg) = crate::proxyvalidate::validate_proxy(p) {
                return AppError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_input",
                    format!("导入代理非法: {msg}"),
                )
                .into_response();
            }
        }
    }
    if let Err(e) = app.store.try_update(|cur| {
        if replace_windows {
            // 导出不含回收站，替换时在同一写锁内保留本机记录及其归档归属。
            for w in cur.windows.iter().filter(|w| w.deleted_at > 0) {
                if seen_profiles.contains(&crate::runtime::profile_key(&w.id)) {
                    return Err(whorl_store::StoreError::Other(format!(
                        "导入窗口与回收站窗口 {} 冲突，请先恢复或清理该窗口",
                        w.id
                    )));
                }
                d.windows.push(w.clone());
            }
            cur.windows = d.windows;
        }
        if replace_proxies {
            cur.proxies = d.proxies.clone();
        }
        if replace_groups {
            cur.groups = d.groups.clone();
        }
        if d.seq > cur.seq {
            cur.seq = d.seq;
        }
        Ok(())
    }) {
        if let whorl_store::StoreError::Other(msg) = e {
            return AppError::new(StatusCode::CONFLICT, "conflict", msg).into_response();
        }
        return store_err(e).into_response();
    }
    let after = app.store.data();
    let nw = after.windows.iter().filter(|w| w.deleted_at == 0).count();
    let (np, ng) = (after.proxies.len(), after.groups.len());
    ok(&json!({
        "ok": true, "imported": {"windows": nw, "proxies": np, "groups": ng},
        "windows": nw, "proxies": np, "groups": ng, "conflicts": 0, "skipped": 0,
    }))
}

/// [`whorl_store::Data`] 的全部 json 键（与 `whorl-store` 内部 `DATA_KEYS` 逐字一致）。
const DATA_KEYS: &[&str] = &[
    "windows",
    "proxies",
    "groups",
    "accounts",
    "extensions",
    "scripts",
    "runs",
    "workspaces",
    "members",
    "quotas",
    "mail",
    "settings",
    "sync",
    "network",
    "seq",
    "updatedAt",
];

/// 模拟 Go `encoding/json` 的"键名不区分大小写"，对整棵 `Data` 树逐层归一。
///
/// `whorl-store` 里有同口径的私有 `canonicalize_data`（只在读盘路径用）；`POST /import`
/// 走的是 `serde_json::from_value`，不吃那一套，只能在这里按同样的键表再归一一次。
fn canonicalize_data(v: &mut Value) {
    whorl_model::canonicalize_keys(v, DATA_KEYS);
    let Some(map) = v.as_object_mut() else {
        return;
    };

    // 顶层集合：逐元素按各自类型的键表归一。
    for (field, keys) in [
        ("windows", whorl_model::Window::JSON_KEYS),
        ("proxies", whorl_model::Proxy::JSON_KEYS),
        ("groups", whorl_model::Group::JSON_KEYS),
        ("accounts", whorl_model::Account::JSON_KEYS),
        ("extensions", whorl_model::Extension::JSON_KEYS),
        ("scripts", whorl_model::Script::JSON_KEYS),
        ("runs", whorl_model::Run::JSON_KEYS),
        ("workspaces", whorl_model::Workspace::JSON_KEYS),
        ("members", whorl_model::Member::JSON_KEYS),
        ("quotas", whorl_model::Quota::JSON_KEYS),
    ] {
        if let Some(Value::Array(items)) = map.get_mut(field) {
            for item in items.iter_mut() {
                whorl_model::canonicalize_keys(item, keys);
            }
        }
    }

    // 第二层：Script.steps / Run.logs。
    if let Some(Value::Array(scripts)) = map.get_mut("scripts") {
        for s in scripts.iter_mut() {
            if let Some(Value::Array(steps)) = s.as_object_mut().and_then(|m| m.get_mut("steps")) {
                for st in steps.iter_mut() {
                    whorl_model::canonicalize_keys(st, whorl_model::Step::JSON_KEYS);
                }
            }
        }
    }
    if let Some(Value::Array(runs)) = map.get_mut("runs") {
        for r in runs.iter_mut() {
            if let Some(Value::Array(logs)) = r.as_object_mut().and_then(|m| m.get_mut("logs")) {
                for lg in logs.iter_mut() {
                    whorl_model::canonicalize_keys(lg, whorl_model::LogEntry::JSON_KEYS);
                }
            }
        }
    }

    // 顶层单例对象。
    if let Some(settings) = map.get_mut("settings") {
        whorl_model::canonicalize_keys(settings, whorl_model::Settings::JSON_KEYS);
    }
    if let Some(sync) = map.get_mut("sync") {
        whorl_model::canonicalize_keys(sync, whorl_model::SyncState::JSON_KEYS);
    }
    if let Some(mail) = map.get_mut("mail") {
        whorl_model::canonicalize_keys(mail, whorl_store::MailConfig::JSON_KEYS);
    }
    if let Some(net) = map.get_mut("network") {
        whorl_model::canonicalize_keys(net, whorl_model::NetworkState::JSON_KEYS);
        if let Some(relay) = net.as_object_mut().and_then(|m| m.get_mut("relay")) {
            whorl_model::canonicalize_keys(relay, whorl_model::Relay::JSON_KEYS);
        }
    }
}

// ---- updates ----

const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

fn leading_int(s: &str) -> i64 {
    let end = s.bytes().take_while(u8::is_ascii_digit).count();
    s[..end].parse::<i64>().unwrap_or(0)
}

pub(crate) fn compare_version(a: &str, b: &str) -> i32 {
    let pa: Vec<&str> = a.trim().split('.').collect();
    let pb: Vec<&str> = b.trim().split('.').collect();
    let n = pa.len().max(pb.len());
    for i in 0..n {
        let x = pa.get(i).map_or(0, |s| leading_int(s));
        let y = pb.get(i).map_or(0, |s| leading_int(s));
        if x != y {
            return if x < y { -1 } else { 1 };
        }
    }
    0
}

fn update_item(
    component: &str,
    current: &str,
    channel: &str,
    source: &str,
    notes: &str,
) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("component".into(), json!(component));
    m.insert("current".into(), json!(current));
    m.insert("available".into(), json!(""));
    m.insert("channel".into(), json!(channel));
    m.insert("notes".into(), json!(notes));
    m.insert("downloaded".into(), json!(false));
    m.insert("checkedAt".into(), json!(now_ms()));
    m.insert("source".into(), json!(source));
    m.insert("updateReady".into(), json!(false));
    m
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VersionManifest {
    versions: Vec<VersionEntry>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VersionEntry {
    version: String,
    #[allow(dead_code)]
    channel: String,
    notes: String,
    downloaded: bool,
}

fn read_version_file(path: &Path, current: &str) -> Result<Option<VersionEntry>, String> {
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    let f: VersionManifest = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let mut best: Option<VersionEntry> = None;
    for v in f.versions {
        if v.version.is_empty() || compare_version(&v.version, current) <= 0 {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|b| compare_version(&v.version, &b.version) > 0)
        {
            best = Some(v);
        }
    }
    Ok(best)
}

fn installed_dirs(app: &App) -> HashSet<String> {
    let mut out = HashSet::new();
    let root = whorl_kernel::kernel_root_dir(app.home());
    let Ok(rd) = fs::read_dir(root) else {
        return out;
    };
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !ent.path().is_dir() {
            continue;
        }
        if whorl_kernel::find_installed_exec(&ent.path()).is_some() {
            out.insert(name);
        }
    }
    out
}

/// `whorl_kernel::query_version` 是 `Command::spawn` + `try_wait` 轮询 + `thread::sleep`，
/// 最长把调用线程堵 20 秒；放进 `spawn_blocking`，绝不占 tokio worker。
async fn query_kernel_version(kernel_path: String) -> Option<String> {
    if kernel_path.is_empty() {
        return None;
    }
    match tokio::task::spawn_blocking(move || whorl_kernel::query_version(&kernel_path)).await {
        Ok(Ok(raw)) => Some(whorl_kernel::parse_version(&raw)),
        Ok(Err(_)) | Err(_) => None,
    }
}

async fn current_kernel_version(app: &App) -> String {
    let mut v = String::new();
    let kp = app.effective_kernel_path();
    if !kp.is_empty()
        && whorl_kernel::detect_flavor_from_path(Path::new(&kp))
            == whorl_kernel::KernelFlavor::MiniBlink
    {
        // MiniBlink 是 DLL，没有 `--version`；版本以 SDK 文件版本常量标识。
        v = whorl_miniblink::MINIBLINK_VERSION.to_string();
    } else if !kp.is_empty()
        && let Some(parsed) = query_kernel_version(kp).await
    {
        v = parsed;
    }
    if v.is_empty() {
        for w in app.store.list_windows() {
            if !w.core_version.is_empty() {
                v = w.core_version;
                break;
            }
        }
    }
    if v.is_empty() {
        v = format!("{}.0.0.0", whorl_kernel::KERNEL_MAJOR_CURRENT);
    }
    v
}

fn client_update(app: &App) -> Value {
    let cur = CLIENT_VERSION;
    let path = app.home().join("client-versions.json");
    let mut info = update_item(
        "client",
        cur,
        "local",
        "binary",
        "当前运行中的 whorl 二进制版本（编译期常量）",
    );
    let path_s = path.to_string_lossy();
    let notes = match read_version_file(&path, cur) {
        Err(_) => {
            if path.exists() {
                format!("当前运行中的 whorl 二进制版本（编译期常量）；{path_s} 解析失败")
            } else {
                format!(
                    "当前运行中的 whorl 二进制版本（编译期常量）；{path_s} 不存在，没有可比对的本地清单"
                )
            }
        }
        Ok(None) => {
            info["source"] = json!("local-manifest");
            format!("本地清单 {path_s} 里没有比 {cur} 更高的版本")
        }
        Ok(Some(best)) => {
            info["available"] = json!(best.version);
            info["downloaded"] = json!(best.downloaded);
            info["updateReady"] = json!(true);
            info["source"] = json!("local-manifest");
            let mut n = format!("来自 {path_s}");
            if !best.notes.is_empty() {
                n.push('：');
                n.push_str(&best.notes);
            }
            n
        }
    };
    info["notes"] = json!(notes);
    Value::Object(info)
}

fn extension_update(app: &App) -> Value {
    let cur = whorl_launcher::extinject::inject_extension_version();
    let path = app.home().join("extension-versions.json");
    let path_s = path.to_string_lossy();
    let base = "注入扩展（MV3 content script）的清单版本，随二进制内置";
    let mut info = update_item("extension", &cur, "local", "binary", base);
    let notes = match read_version_file(&path, &cur) {
        Err(_) => {
            if path.exists() {
                format!("{base}；{path_s} 解析失败")
            } else {
                format!("{base}；{path_s} 不存在，没有可比对的本地清单")
            }
        }
        Ok(None) => {
            info["source"] = json!("local-manifest");
            format!("{base}；本地清单里没有更高的版本")
        }
        Ok(Some(best)) => {
            info["available"] = json!(best.version);
            info["downloaded"] = json!(best.downloaded);
            info["updateReady"] = json!(true);
            info["source"] = json!("local-manifest");
            let mut n = format!("来自 {path_s}");
            if !best.notes.is_empty() {
                n.push('：');
                n.push_str(&best.notes);
            }
            n
        }
    };
    info["notes"] = json!(notes);
    Value::Object(info)
}

async fn kernel_update(app: &App) -> Value {
    let cur = current_kernel_version(app).await;
    let mut info = update_item("kernel", &cur, "local", "kernel-dir", "");
    if cur.is_empty() {
        info["notes"] = json!("读不到正在使用的内核版本");
        return Value::Object(info);
    }
    let root = whorl_kernel::kernel_root_dir(app.home());
    let mut installed: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(&root) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !ent.path().is_dir() {
                continue;
            }
            if whorl_kernel::find_installed_exec(&ent.path()).is_none() {
                continue;
            }
            let v = whorl_kernel::parse_version(&name);
            if !v.is_empty() {
                installed.push(v);
            }
        }
    }
    installed.sort_by(|a, b| compare_version(b, a).cmp(&0));
    let best = installed
        .iter()
        .find(|v| compare_version(v, &cur) > 0)
        .cloned()
        .unwrap_or_default();
    let mut note = format!("扫描 {}：", root.to_string_lossy());
    if installed.is_empty() {
        note.push_str("没有额外已装的内核目录（当前内核是 vendor 下直接用的那份）");
    } else {
        note.push_str(&format!("已装 {}", installed.join(", ")));
    }
    if !best.is_empty() {
        info["available"] = json!(best);
        info["downloaded"] = json!(true);
        info["updateReady"] = json!(true);
        note.push_str(&format!("；可切换到更高版本 {best}"));
    } else {
        note.push_str("；没有比当前更高的已装版本");
    }
    for e in whorl_kernel::entries() {
        if compare_version(&e.version, &cur) > 0 && !e.url.is_empty() {
            note.push_str(&format!(
                "；内置清单里 {} 可下载（POST /kernel/download 走真下载链路）",
                e.version
            ));
            break;
        }
    }
    info["notes"] = json!(note);
    Value::Object(info)
}

/// `GET /updates` 与 `POST /updates/check`：三项本地更新信息。
pub async fn updates(State(app): State<SharedApp>, _req: Request) -> Response {
    let items = vec![
        client_update(&app),
        kernel_update(&app).await,
        extension_update(&app),
    ];
    let count = items
        .iter()
        .filter(|v| v["updateReady"].as_bool() == Some(true))
        .count();
    let total = items.len();
    ok(&json!({
        "items": items, "total": total, "updatable": count, "channel": "local",
        "checkedAt": now_ms(), "source": "local",
        "note": "本机版不连云端更新服务：结论来自 <home>/kernel/ 实装版本、编译期版本常量与本地清单文件",
    }))
}

// ---- kernel versions ----

fn core_type_of(t: &str) -> &'static str {
    if t == whorl_model::core_type::FORWARD {
        whorl_model::core_type::FORWARD
    } else {
        whorl_model::core_type::CHROME
    }
}

fn entry_for_kernel_path(kernel_path: &str, current_version: &str) -> whorl_kernel::Entry {
    if !kernel_path.is_empty() {
        let root_dir = whorl_kernel::kernel_root_dir_from_exec(Path::new(kernel_path));
        if let Some(name) = root_dir.file_name()
            && let Some(e) = whorl_kernel::lookup_dir(&name.to_string_lossy())
        {
            return e;
        }
    }
    whorl_kernel::lookup_for(whorl_kernel::platform(), current_version)
        .or_else(|| whorl_kernel::lookup(current_version))
        .unwrap_or_else(|| whorl_kernel::Entry {
            version: String::new(),
            platform: String::new(),
            url: String::new(),
            sha256: String::new(),
            size_bytes: 0,
            dir_name: String::new(),
            archive_name: String::new(),
            published_at: String::new(),
            min_major: 0,
            kind_type: String::new(),
            ..whorl_kernel::Entry::default()
        })
}

fn entry_downloadable(e: &whorl_kernel::Entry) -> bool {
    !e.version.is_empty()
        && !e.url.is_empty()
        && e.sha256.len() == 64
        && e.size_bytes > 0
        && !e.dir_name.is_empty()
}

/// `GET /kernel/versions`：当前内核一行 + 内置清单逐项状态。
pub async fn kernel_versions(State(app): State<SharedApp>, _req: Request) -> Response {
    let path = app.effective_kernel_path();
    let current = current_kernel_version(&app).await;
    let size_bytes = if path.is_empty() {
        0
    } else {
        fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(0)
    };
    let has_current = !path.is_empty() && size_bytes > 0;
    let entry = entry_for_kernel_path(&path, &current);
    let mut installed_at = if path.is_empty() {
        String::new()
    } else {
        fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok())
            .map(|t| {
                chrono::DateTime::<Local>::from(t)
                    .format("%Y-%m-%d")
                    .to_string()
            })
            .unwrap_or_default()
    };
    if !entry.published_at.is_empty() {
        installed_at = entry.published_at.clone();
    }
    let mut rows = Vec::new();
    let flavor = if path.is_empty() {
        whorl_kernel::KernelFlavor::default()
    } else {
        whorl_kernel::detect_flavor_from_path(Path::new(&path))
    };
    let is_mb = flavor == whorl_kernel::KernelFlavor::MiniBlink;
    let current_type = if is_mb { "miniblink" } else { "chrome" };
    rows.push(json!({
        "id": "k1", "version": current, "type": current_type, "coreType": current_type,
        "size": go_number(size_bytes as f64 / (1024.0 * 1024.0)), "sizeBytes": size_bytes,
        "installed": has_current, "available": false,
        "status": if has_current { "installed" } else { "missing" },
        "publishedAt": installed_at,
        "minMajor": if is_mb { 0 } else { whorl_kernel::KERNEL_MAJOR_CURRENT },
        "minKernelMajor": if is_mb { 0 } else { whorl_kernel::KERNEL_MAJOR_CURRENT },
        "path": path, "downloadUrl": "", "sha256": entry.sha256,
        "downloadReady": entry_downloadable(&entry),
    }));
    let dirs = installed_dirs(&app);
    let root = whorl_kernel::kernel_root_dir(app.home());
    for (idx, e) in whorl_kernel::entries().into_iter().enumerate() {
        let ready = entry_downloadable(&e);
        let installed = dirs.contains(&e.dir_name) || (has_current && e.version == current);
        let mut row = json!({
            "id": format!("k{}", idx + 2), "version": e.version,
            "type": core_type_of(&e.kind_type), "coreType": core_type_of(&e.kind_type),
            "size": go_number(e.size_bytes as f64 / (1024.0 * 1024.0)), "sizeBytes": e.size_bytes,
            "installed": installed, "available": ready,
            "status": if installed { "installed" } else { "available" },
            "publishedAt": e.published_at, "minMajor": e.min_major, "minKernelMajor": e.min_major,
            "path": "", "downloadUrl": e.url, "sha256": e.sha256, "downloadReady": ready,
        });
        if installed {
            if dirs.contains(&e.dir_name) {
                let d = root.join(&e.dir_name);
                let exec = whorl_kernel::find_installed_exec(&d)
                    .unwrap_or_else(|| d.join(whorl_kernel::exec_name()));
                row["path"] = json!(exec.to_string_lossy());
            } else if e.version == current {
                row["path"] = json!(path);
            }
        }
        rows.push(row);
    }
    ok(&json!({
        "current": {"path": path, "version": current, "major": if is_mb { 0 } else { whorl_kernel::KERNEL_MAJOR_CURRENT }, "type": current_type, "flavor": flavor.as_str()},
        "items": rows, "versions": rows,
        "features": {
            "searchEngineMinMajor": whorl_kernel::MIN_MAJOR_SEARCH_ENGINE,
            "maxTouchPointsMinMajor": whorl_kernel::MIN_MAJOR_MAX_TOUCH_POINTS,
            "portableCookiesMinMajor": whorl_kernel::MIN_MAJOR_PORTABLE_COOKIES,
        }
    }))
}

/// `GET /kernel/integrity`（60 秒缓存）与 `POST /kernel/integrity`（强制重算）。
/// 目录不可读不算 500：结果里 `ok:false` + `error`。
pub async fn kernel_integrity(State(app): State<SharedApp>, req: Request) -> Response {
    let force = req.method() == axum::http::Method::POST;
    // `kernel_jobs::kernel_integrity` 是同步函数：遍历 + sha256 整个内核目录（数百 MB ~ 数 GB，
    // 内部 4 个 worker 并行哈希），直接在 handler 里调会独占一个 tokio worker 数十秒；几个并发
    // force 请求就能把所有 worker 占满、整个 API 停止响应。搬进 spawn_blocking。
    let path = app.effective_kernel_path();
    let computed =
        tokio::task::spawn_blocking(move || crate::kernel_jobs::kernel_integrity(&path, force))
            .await;
    match computed {
        // `elapsed` 是 f64（秒）：按 Go 口径归一后再发（整值不带 `.0`）。
        Ok(Ok(mut v)) => {
            go_numbers(&mut v);
            ok(&v)
        }
        Ok(Err(msg)) => AppError::invalid(msg).into_response(),
        Err(e) => AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::JOB_ERROR,
            format!("完整性计算任务失败: {e}"),
        )
        .into_response(),
    }
}

// ---- kernel remove ----

fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(md) = fs::symlink_metadata(path) else {
        return 0;
    };
    if md.is_file() {
        return md.len();
    }
    if !md.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    if let Ok(rd) = fs::read_dir(path) {
        for ent in rd.flatten() {
            total = total.saturating_add(dir_size_bytes(&ent.path()));
        }
    }
    total
}

fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    PathBuf::from(stripped)
}

fn path_for_compare(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut cur = abs.as_path();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
    }
    let mut base = fs::canonicalize(cur)
        .map(|c| strip_verbatim(&c))
        .unwrap_or_else(|_| strip_verbatim(cur));
    for seg in tail.iter().rev() {
        base.push(seg);
    }
    base
}

/// 路径 `p` 是否位于根目录 `root` 内（规范化后比较）。
fn path_within(root: &Path, p: &str) -> bool {
    if p.trim().is_empty() {
        return false;
    }
    let canon_root = path_for_compare(root);
    let canon_p = path_for_compare(Path::new(p));
    whorl_kernel::download::within_dir(&canon_root, &canon_p) && canon_p != canon_root
}

/// `DELETE /kernel`：移除 `<home>/kernel` 下的托管内核与下载缓存（绝不动外部 `WHORL_KERNEL` / `vendor/`）。
pub async fn kernel_remove(State(app): State<SharedApp>, _req: Request) -> Response {
    if !app.runtime().list().is_empty()
        || whorl_launcher::runtime::list_runtime(&app.home().to_string_lossy())
            .iter()
            .any(|r| whorl_launcher::runtime::pid_alive(r.pid))
    {
        return AppError::new(
            StatusCode::CONFLICT,
            codes::ALREADY_RUNNING,
            "有运行中的浏览器窗口，请先关闭所有窗口后再移除内核",
        )
        .into_response();
    }
    if crate::kernel_jobs::has_running_jobs() {
        return AppError::new(
            StatusCode::CONFLICT,
            codes::ALREADY_RUNNING,
            "内核正在下载中，请等待完成后再移除",
        )
        .into_response();
    }

    let kernel_root = whorl_kernel::kernel_root_dir(app.home());
    let remove_root = kernel_root.clone();
    let (removed, freed_bytes) = match tokio::task::spawn_blocking(move || {
        let mut removed: Vec<String> = Vec::new();
        let mut freed_bytes: u64 = 0;
        if let Ok(rd) = fs::read_dir(&remove_root) {
            for ent in rd.flatten() {
                let p = ent.path();
                let Ok(ft) = ent.file_type() else {
                    continue;
                };
                if !(ft.is_dir() || ft.is_file() || ft.is_symlink()) {
                    continue;
                }
                let name = ent.file_name().to_string_lossy().into_owned();
                let sz = dir_size_bytes(&p);
                let ok = if ft.is_dir() {
                    fs::remove_dir_all(&p).is_ok()
                } else {
                    fs::remove_file(&p).is_ok()
                };
                if ok {
                    removed.push(name);
                    freed_bytes = freed_bytes.saturating_add(sz);
                }
            }
        }
        removed.sort();
        (removed, freed_bytes)
    })
    .await
    {
        Ok(res) => res,
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::FS_ERROR,
                format!("移除内核任务异常中止: {e}"),
            )
            .into_response();
        }
    };

    let mut st = app.store.settings();
    let mut settings_changed = false;
    if path_within(&kernel_root, &st.kernel_path) {
        st.kernel_path.clear();
        settings_changed = true;
    }
    if settings_changed {
        let _ = app.store.put_settings(st);
    }
    app.set_kernel_path("");
    crate::kernel_jobs::invalidate_integrity();

    let mut resp = json!({
        "ok": true,
        "removed": removed,
        "freedBytes": freed_bytes,
    });
    if removed.is_empty() {
        let mut notes = vec!["<home>/kernel 下没有可移除的托管内核".to_string()];
        let st_kp = app.store.settings().kernel_path;
        if !st_kp.is_empty() && !path_within(&kernel_root, &st_kp) {
            notes.push(format!("外部配置的内核路径未删除（请手工清理）: {st_kp}"));
        }
        let ext_env = std::env::var("WHORL_KERNEL").unwrap_or_default();
        if !ext_env.trim().is_empty() {
            notes.push(format!(
                "环境变量 WHORL_KERNEL 指向的外部内核未删除: {}",
                ext_env.trim()
            ));
        }
        resp["note"] = json!(notes.join("；"));
    }
    ok(&resp)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct KernelDownloadInput {
    version: String,
    force: bool,
    /// 默认 true 保持旧行为；升级传 false 只落位目录、不改当前 kernelPath。
    #[serde(default = "default_activate")]
    activate: bool,
}

fn default_activate() -> bool {
    true
}

const KERNEL_DOWNLOAD_KEYS: &[&str] = &["version", "force", "activate"];

/// `POST /kernel/download`：校验清单版本 → 建 job（同版本运行中去重）→ 202 返回 job 摘要。
pub async fn kernel_download(State(app): State<SharedApp>, req: Request) -> Response {
    let input: KernelDownloadInput = match read_struct(req, KERNEL_DOWNLOAD_KEYS).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let version = input.version.trim().to_string();
    if version.is_empty() {
        return AppError::invalid("缺 version").into_response();
    }
    let Some(entry) = whorl_kernel::lookup_for(whorl_kernel::platform(), &version) else {
        return AppError::not_found(format!(
            "版本 {version} 不在内置清单里（可下载版本见 GET /kernel/versions 的 available:true 行）"
        ))
        .into_response();
    };
    let Some((job, created)) =
        crate::kernel_jobs::start_download(&app, &version, input.force, input.activate)
    else {
        return AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            codes::JOB_ERROR,
            "创建下载任务失败",
        )
        .into_response();
    };
    let _ = entry;
    json_response(
        StatusCode::ACCEPTED,
        &json!({
            "jobId": job.id, "version": job.version, "url": job.url,
            "sha256": job.sha256, "sizeBytes": job.size, "state": job.state,
            "force": job.force, "dedup": !created,
        }),
    )
}

/// `GET /kernel/download/{jobId}`：job 全量视图（含阶段条与实时字节进度）。
pub async fn kernel_download_status(State(_app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 2);
    if id.is_empty() {
        return AppError::invalid("缺 jobId").into_response();
    }
    let Some(job) = crate::kernel_jobs::get_job(&id) else {
        return AppError::not_found(format!("没有这个下载任务: {id}（只保留最近 8 个）"))
            .into_response();
    };
    // `percent` 是 f64（round1）：按 Go 口径归一后再发（100 而不是 100.0）。
    let mut view = job.view();
    go_numbers(&mut view);
    ok(&view)
}

/// `POST /kernel/download/{jobId}/cancel`：取消下载；已进入最终落位则回 409。
pub async fn kernel_download_cancel(State(_app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 2);
    if id.is_empty() {
        return AppError::invalid("缺 jobId").into_response();
    }
    match crate::kernel_jobs::request_cancel(&id) {
        Some(crate::kernel_jobs::CancelOutcome::Cancelled) => {
            let mut view = crate::kernel_jobs::get_job(&id)
                .map(|j| j.view())
                .unwrap_or_else(|| json!({ "jobId": id }));
            go_numbers(&mut view);
            ok(&view)
        }
        Some(crate::kernel_jobs::CancelOutcome::Committing) => AppError::new(
            StatusCode::CONFLICT,
            codes::INVALID,
            "内核已下载完成，正在替换与切换，无法取消",
        )
        .with("state", json!("installing"))
        .into_response(),
        Some(crate::kernel_jobs::CancelOutcome::AlreadyFinished) => {
            let mut view = crate::kernel_jobs::get_job(&id)
                .map(|j| j.view())
                .unwrap_or_else(|| json!({ "jobId": id }));
            go_numbers(&mut view);
            ok(&view)
        }
        None => AppError::not_found(format!("没有这个下载任务: {id}（只保留最近 8 个）"))
            .into_response(),
    }
}

/// `POST /system/open-data-dir`：在本机文件管理器中打开数据目录（浏览器模式下的兜底路径）。
pub async fn open_data_dir_in_system(State(app): State<SharedApp>, _req: Request) -> Response {
    let home = app.home();
    if std::env::var_os("WHORL_TEST_NO_SYSTEM_OPEN").is_some() {
        return ok(&json!({ "ok": true, "path": home.to_string_lossy() }));
    }
    if let Err(e) = std::fs::create_dir_all(home) {
        return AppError::store(format!("创建数据目录失败: {e}")).into_response();
    }
    let mut cmd = system_open_command(home);
    match cmd.spawn() {
        Ok(_) => ok(&json!({ "ok": true, "path": home.to_string_lossy() })),
        Err(e) => AppError::store(format!("打开系统目录失败: {e}")).into_response(),
    }
}

fn system_open_command(path: &std::path::Path) -> std::process::Command {
    let mut cmd = std::process::Command::new(if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    });
    cmd.arg(path);
    cmd
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ProxyImportInput {
    text: String,
    #[serde(rename = "defaultScheme")]
    default_scheme: String,
}

const PROXY_IMPORT_KEYS: &[&str] = &["text", "defaultScheme"];

/// `POST /proxies/import`：按行解析粘贴文本，成功项落库，失败项原样回报。
pub async fn import_proxies(State(app): State<SharedApp>, req: Request) -> Response {
    let input: ProxyImportInput = match read_struct(req, PROXY_IMPORT_KEYS).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (parsed, failed) = parse_batch(&input.text, &input.default_scheme);
    let added = match app.store.add_proxies(parsed) {
        Ok(saved) => saved,
        Err(e) => return store_err(e).into_response(),
    };
    let views = new_proxy_views(&added);
    ok(&json!({
        "imported": views, "count": added.len(), "failed": failed, "failedN": failed.len(),
    }))
}

// 探测期间可能有其他客户端修改或删除节点。只在写锁内更新同一个节点的检测字段。
fn save_probe(
    app: &App,
    snapshot: &Proxy,
    update: impl FnOnce(&mut Proxy),
    align: bool,
) -> Result<(Proxy, Vec<Value>), AppError> {
    app.store
        .update(|data| {
            let p = data.proxies.iter_mut().find(|p| p.id == snapshot.id)?;
            if p.created_at != snapshot.created_at
                || crate::lock_guard::proxy_endpoint_changed(p, snapshot)
            {
                return None;
            }
            update(p);
            p.updated_at = now_ms();
            let windows = if align {
                realign_windows_of_proxy(&mut data.windows, p)
            } else {
                Vec::new()
            };
            Some((p.clone(), windows))
        })
        .map_err(store_err)?
        .ok_or_else(|| {
            AppError::new(
                StatusCode::CONFLICT,
                "proxy_changed",
                "检测期间代理已变更或删除，请刷新后重试",
            )
        })
}

/// `POST /proxies/{id}/check`：连通性/出口检测 → 写回代理 → 按出口时区对齐绑定窗口。
pub async fn check_proxy(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(p) = app.store.get_proxy(&id) else {
        return AppError::not_found(format!("代理不存在: {id}")).into_response();
    };
    let res: CheckResult = match tokio::time::timeout(Duration::from_secs(40), check(&p)).await {
        Ok(r) => r,
        Err(_) => CheckResult {
            error: "操作超时".to_string(),
            ..CheckResult::default()
        },
    };
    let (p, realigned) = match save_probe(&app, &p, |current| apply_result(current, &res), res.ok) {
        Ok(saved) => saved,
        Err(e) => return e.into_response(),
    };
    if !res.ok {
        return ok(&json!({
            "ok": false, "error": res.error, "latencyMs": res.latency_ms,
            "proxy": new_proxy_view(&p),
        }));
    }
    ok(&json!({
        "ok": true, "result": res, "proxy": new_proxy_view(&p), "realigned": realigned,
    }))
}

fn realign_windows_of_proxy(windows: &mut [Window], p: &Proxy) -> Vec<Value> {
    let mut out = Vec::new();
    for after in windows {
        if after.proxy_id != p.id {
            continue;
        }
        let align = crate::model_ext::align(after, Some(p));
        after.updated_at = now_ms();
        if !align.applied && !align.locale_repaired {
            if align.timezone_mismatch {
                out.push(json!({
                    "windowId": after.id, "timezone": after.timezone,
                    "timezoneMismatch": true, "note": align.note,
                }));
            }
            continue;
        }
        out.push(json!({
            "windowId": after.id, "timezone": after.timezone,
            "languageView": after.language_view,
            "timezoneMismatch": align.timezone_mismatch, "align": align,
        }));
    }
    out
}

// ---- arrange ----

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ArrangeDisplay {
    width: i64,
    height: i64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ArrangeRequest {
    columns: Option<i64>,
    gap: Option<i64>,
    display: Option<ArrangeDisplay>,
    #[serde(rename = "windowIds")]
    window_ids: Vec<String>,
}

const ARRANGE_KEYS: &[&str] = &["columns", "gap", "display", "windowIds"];

#[derive(Debug, Clone, Default, Serialize)]
struct ArrangeCell {
    column: i64,
    row: i64,
    left: i64,
    top: i64,
    width: i64,
    height: i64,
}

fn arrange_display_of(req: &ArrangeRequest) -> ArrangeDisplay {
    match &req.display {
        Some(d) => ArrangeDisplay {
            width: d.width,
            height: d.height,
        },
        None => ArrangeDisplay {
            width: 1920,
            height: 1080,
        },
    }
}

fn arrange_grid(
    n: i64,
    columns: i64,
    gap: i64,
    screen_w: i64,
    screen_h: i64,
) -> (Vec<ArrangeCell>, i64, i64) {
    let mut cells = Vec::new();
    if n <= 0 {
        return (cells, 0, 0);
    }
    let cols = columns.max(1).min(n);
    let rows = (n + cols - 1) / cols;
    let cell_w = ((screen_w - gap * (cols + 1)) / cols).max(64);
    let cell_h = ((screen_h - gap * (rows + 1)) / rows).max(64);
    for i in 0..n {
        let r = i / cols;
        let c = i % cols;
        cells.push(ArrangeCell {
            column: c,
            row: r,
            left: gap + c * (cell_w + gap),
            top: gap + r * (cell_h + gap),
            width: cell_w,
            height: cell_h,
        });
    }
    (cells, cols, rows)
}

fn arrange_skip(id: &str, name: &str, reason: &str) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(id));
    if !name.is_empty() {
        m.insert("name".into(), json!(name));
    }
    m.insert("reason".into(), json!(reason));
    Value::Object(m)
}

fn browser_api_missing(e: &whorl_cdp::CdpError) -> bool {
    let s = e.to_string().to_ascii_lowercase();
    ["-32601", "wasn't found", "not implemented"]
        .iter()
        .any(|k| s.contains(k))
}

struct ReadyWindow {
    win: Window,
    client: whorl_cdp::Client,
    target_id: String,
    cdp_window_id: i64,
    state: String,
}

struct ReadyOsWindow {
    win: Window,
    info: whorl_proc::window::OsWindowInfo,
}

fn cdp_window_info(v: &Value) -> (i64, i64, i64, i64, i64, String) {
    let wid = v.get("windowId").and_then(Value::as_i64).unwrap_or(0);
    let b = v.get("bounds").cloned().unwrap_or(Value::Null);
    let g = |k: &str| b.get(k).and_then(Value::as_i64).unwrap_or(0);
    let state = b
        .get("windowState")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    (wid, g("left"), g("top"), g("width"), g("height"), state)
}

async fn arrange_connect(
    app: &App,
    id: &str,
    live_port: Option<u16>,
) -> Result<whorl_cdp::Client, String> {
    let port = match live_port {
        Some(0) => return Err(crate::runtime::cdp_unavailable_message("窗口排列")),
        Some(p) => p,
        None => {
            let rec = crate::runtime::record_of(app, id);
            match rec {
                Some(r) if r.port > 0 => u16::try_from(r.port)
                    .map_err(|_| "没有运行态记录（runtime.json）或端口为空".to_string())?,
                Some(r) if r.port <= 0 => {
                    return Err(crate::runtime::cdp_unavailable_message("窗口排列"));
                }
                _ => return Err("没有运行态记录（runtime.json）或端口为空".to_string()),
            }
        }
    };
    let vi = whorl_cdp::http_json_version(port)
        .await
        .map_err(|e| format!("读 :{port} 的 /json/version 失败: {e}"))?;
    if vi.web_socket_debugger_url.is_empty() {
        return Err(format!(
            ":{port} 的 /json/version 没给 webSocketDebuggerUrl"
        ));
    }
    whorl_cdp::Client::connect(&vi.web_socket_debugger_url)
        .await
        .map_err(|e| e.to_string())
}

const ARRANGE_CONCURRENCY: usize = 8;
const ARRANGE_TOTAL_TIMEOUT: Duration = Duration::from_secs(20);

enum ProbeOutcome {
    OsEnumerated {
        win: Window,
        windows: Vec<whorl_proc::window::OsWindowInfo>,
    },
    CdpReady(ReadyWindow),
    Skipped(Value),
}

async fn probe_arrange_candidate(
    app: &App,
    w: Window,
    sess: crate::runtime::SessionView,
) -> ProbeOutcome {
    if sess.port == 0 {
        // 零 CDP 回退：按内核 pid 查找真实可见 OS 顶层窗口；找到则纳入统一网格，
        // 找不到（fake pid / 无头 / 无 DISPLAY）仍按原逻辑计入 zero_cdp_windows。
        let mut windows = Vec::new();
        if sess.pid > 0 {
            let pid = sess.pid;
            let listed = tokio::task::spawn_blocking(move || {
                whorl_proc::window::find_top_level_windows_for_pid(pid)
            })
            .await;
            match listed {
                Ok(Ok(list)) => windows = list,
                Ok(Err(e)) => {
                    tracing::warn!(
                        "[whorl] arrange: enumerate os windows for pid {pid} failed: {e}"
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        "[whorl] arrange: enumerate os windows task for pid {pid} failed: {e}"
                    );
                }
            }
        }
        return ProbeOutcome::OsEnumerated { win: w, windows };
    }
    let client = match arrange_connect(app, &w.id, Some(sess.port)).await {
        Ok(c) => c,
        Err(e) => {
            return ProbeOutcome::Skipped(arrange_skip(&w.id, &w.name, &format!("no_cdp: {e}")));
        }
    };
    let _guard = whorl_launcher::targetlock::target_lock(&w.id).await;
    let target = match tokio::time::timeout(Duration::from_secs(8), client.first_page()).await {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => {
            client.close();
            return ProbeOutcome::Skipped(arrange_skip(
                &w.id,
                &w.name,
                &format!("no_cdp: 没有 page target: {e}"),
            ));
        }
        Err(_) => {
            client.close();
            return ProbeOutcome::Skipped(arrange_skip(
                &w.id,
                &w.name,
                "no_cdp: 没有 page target: 操作超时",
            ));
        }
    };
    let info = tokio::time::timeout(
        Duration::from_secs(8),
        client.send_with_timeout(
            None,
            "Browser.getWindowForTarget",
            json!({"targetId": target.target_id}),
            Duration::from_secs(8),
        ),
    )
    .await;
    let info = match info {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            client.close();
            let reason = if browser_api_missing(&e) {
                format!("browser_window_api_missing: {e}")
            } else {
                format!("get_window_failed: {e}")
            };
            return ProbeOutcome::Skipped(arrange_skip(&w.id, &w.name, &reason));
        }
        Err(_) => {
            client.close();
            return ProbeOutcome::Skipped(arrange_skip(
                &w.id,
                &w.name,
                "get_window_failed: 操作超时",
            ));
        }
    };
    drop(_guard);
    let (cdp_window_id, _, _, _, _, state) = cdp_window_info(&info);
    ProbeOutcome::CdpReady(ReadyWindow {
        win: w,
        client,
        target_id: target.target_id,
        cdp_window_id,
        state,
    })
}

async fn apply_cdp_window(rw: &ReadyWindow, cell: &ArrangeCell) -> Value {
    let mut item = Map::new();
    item.insert("windowId".into(), json!(rw.win.id));
    if !rw.win.name.is_empty() {
        item.insert("name".into(), json!(rw.win.name));
    }
    item.insert("cdpWindowId".into(), json!(rw.cdp_window_id));
    item.insert("column".into(), json!(cell.column));
    item.insert("row".into(), json!(cell.row));
    item.insert("left".into(), json!(cell.left));
    item.insert("top".into(), json!(cell.top));
    item.insert("width".into(), json!(cell.width));
    item.insert("height".into(), json!(cell.height));
    if rw.state == "minimized" || rw.state == "maximized" {
        let _ = rw
            .client
            .send_with_timeout(
                None,
                "Browser.setWindowBounds",
                json!({"windowId": rw.cdp_window_id, "bounds": {"windowState": "normal"}}),
                Duration::from_secs(8),
            )
            .await;
    }
    let set_res = rw
        .client
        .send_with_timeout(
            None,
            "Browser.setWindowBounds",
            json!({
                "windowId": rw.cdp_window_id,
                "bounds": {
                    "left": cell.left, "top": cell.top,
                    "width": cell.width, "height": cell.height,
                    "windowState": "normal",
                }
            }),
            Duration::from_secs(8),
        )
        .await;
    match set_res {
        Err(e) => {
            item.insert("error".into(), json!(format!("set_window_failed: {e}")));
        }
        Ok(_) => {
            let rb = rw
                .client
                .send_with_timeout(
                    None,
                    "Browser.getWindowForTarget",
                    json!({"targetId": rw.target_id}),
                    Duration::from_secs(8),
                )
                .await;
            match rb {
                Ok(v) => {
                    let (_, left, top, width, height, state) = cdp_window_info(&v);
                    item.insert(
                        "readBack".into(),
                        json!({"left": left, "top": top, "width": width,
                           "height": height, "windowState": state}),
                    );
                }
                Err(e) => {
                    item.insert(
                        "readBack".into(),
                        json!({"error": format!("readback_failed: {e}")}),
                    );
                }
            }
        }
    }
    Value::Object(item)
}

async fn apply_os_window(rw: &ReadyOsWindow, cell: &ArrangeCell) -> Value {
    let mut item = Map::new();
    item.insert("windowId".into(), json!(rw.win.id));
    if !rw.win.name.is_empty() {
        item.insert("name".into(), json!(rw.win.name));
    }
    item.insert("engine".into(), json!("os"));
    item.insert("osWindowHandle".into(), json!(rw.info.handle));
    item.insert("column".into(), json!(cell.column));
    item.insert("row".into(), json!(cell.row));
    item.insert("left".into(), json!(cell.left));
    item.insert("top".into(), json!(cell.top));
    item.insert("width".into(), json!(cell.width));
    item.insert("height".into(), json!(cell.height));
    let target = whorl_proc::window::WindowRect {
        left: i32::try_from(cell.left).unwrap_or(i32::MAX),
        top: i32::try_from(cell.top).unwrap_or(i32::MAX),
        width: i32::try_from(cell.width).unwrap_or(i32::MAX),
        height: i32::try_from(cell.height).unwrap_or(i32::MAX),
    };
    let handle = rw.info.handle;
    let set_res =
        tokio::task::spawn_blocking(move || whorl_proc::window::set_window_bounds(handle, target))
            .await;
    match set_res {
        Ok(Ok(rb)) => {
            item.insert(
                "readBack".into(),
                json!({
                    "left": rb.left, "top": rb.top,
                    "width": rb.width, "height": rb.height,
                    "windowState": "normal",
                }),
            );
        }
        Ok(Err(e)) => {
            item.insert("error".into(), json!(format!("set_window_failed: {e}")));
        }
        Err(e) => {
            item.insert("error".into(), json!(format!("set_window_failed: {e}")));
        }
    }
    Value::Object(item)
}

/// `POST /windows/arrange`：探测每个存活环境的 Browser window bounds，统一算网格，
/// 并发 `setWindowBounds` 并读回。参数错误 400 `invalid`；没有可排窗口 200 `ok:false`。
pub async fn arrange_windows(State(app): State<SharedApp>, req: Request) -> Response {
    let input: ArrangeRequest = match read_struct(req, ARRANGE_KEYS).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    arrange_windows_with_timeout(app, input, ARRANGE_TOTAL_TIMEOUT).await
}

async fn arrange_windows_with_timeout(
    app: SharedApp,
    input: ArrangeRequest,
    total_timeout: Duration,
) -> Response {
    let defaults = whorl_model::defaults::default_sync_state();
    let mut columns = defaults.columns;
    let mut gap = defaults.gap;
    if let Some(c) = input.columns {
        columns = c;
    }
    if let Some(g) = input.gap {
        gap = g;
    }
    let display = arrange_display_of(&input);
    if !(1..=8).contains(&columns) {
        return AppError::invalid(format!("columns 必须在 1..8，实际 {columns}")).into_response();
    }
    if !(0..=64).contains(&gap) {
        return AppError::invalid(format!("gap 必须在 0..64，实际 {gap}")).into_response();
    }
    if display.width <= 0 || display.height <= 0 {
        return AppError::invalid(format!(
            "display 宽高必须 > 0，实际 {}×{}",
            display.width, display.height
        ))
        .into_response();
    }
    let applied_slots: std::sync::Arc<std::sync::Mutex<Vec<Option<Value>>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut skipped: Vec<Value> = Vec::new();
    let mut live_windows = 0usize;
    let mut zero_cdp_windows = 0usize;
    let mut zero_cdp_ids: Vec<String> = Vec::new();
    let mut cols = 0i64;
    let mut rows = 0i64;
    // 整体 20s（Go `arrangeTotalTimeout` + `context.WithTimeout(r.Context(), 20s)`）：
    // 探测与设置两阶段各按 ARRANGE_CONCURRENCY 有界并发执行；超时按 Go 语义返回已收集的
    // 部分结果（仍 200）；被取消的 JoinSet 任务里挂着的 CDP 连接由 `Client` 的 Drop 关闭。
    let timed_out = tokio::time::timeout(total_timeout, async {
        let mut cands: Vec<(Window, crate::runtime::SessionView)> = Vec::new();
        if input.window_ids.is_empty() {
            for w in app.store.list_windows() {
                if let Some(sess) = crate::runtime::live_session(&app, &w.id).await {
                    cands.push((w, sess));
                }
            }
        } else {
            for id in &input.window_ids {
                let Some(w) = app.store.get_window(id) else {
                    skipped.push(arrange_skip(id, "", "not_found"));
                    continue;
                };
                let Some(sess) = crate::runtime::live_session(&app, id).await else {
                    skipped.push(arrange_skip(id, &w.name, "not_running"));
                    continue;
                };
                cands.push((w, sess));
            }
        }
        let cand_count = cands.len();
        let mut probe_results: Vec<Option<ProbeOutcome>> = (0..cand_count).map(|_| None).collect();
        if cand_count > 0 {
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(ARRANGE_CONCURRENCY));
            let mut probe_set = tokio::task::JoinSet::new();
            for (idx, (w, sess)) in cands.into_iter().enumerate() {
                let Ok(permit) = std::sync::Arc::clone(&sem).acquire_owned().await else {
                    break;
                };
                let app = std::sync::Arc::clone(&app);
                probe_set.spawn(async move {
                    let _permit = permit;
                    let outcome = probe_arrange_candidate(&app, w, sess).await;
                    (idx, outcome)
                });
            }
            while let Some(joined) = probe_set.join_next().await {
                match joined {
                    Ok((idx, outcome)) => probe_results[idx] = Some(outcome),
                    Err(e) => {
                        tracing::warn!("[whorl] arrange: probe task join failed: {e}");
                    }
                }
            }
        }
        let mut ready: Vec<ReadyWindow> = Vec::new();
        let mut os_ready: Vec<ReadyOsWindow> = Vec::new();
        let mut seen: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
        let mut seen_os: HashSet<u64> = HashSet::new();
        for outcome in probe_results.into_iter().flatten() {
            live_windows += 1;
            match outcome {
                ProbeOutcome::OsEnumerated { win, windows } => {
                    let mut found = Vec::new();
                    for info in windows {
                        if seen_os.insert(info.handle) {
                            found.push(info);
                        }
                    }
                    if !found.is_empty() {
                        for info in found {
                            os_ready.push(ReadyOsWindow {
                                win: win.clone(),
                                info,
                            });
                        }
                    } else {
                        zero_cdp_windows += 1;
                        zero_cdp_ids.push(win.id.clone());
                        skipped.push(arrange_skip(
                            &win.id,
                            &win.name,
                            &crate::runtime::cdp_unavailable_message("窗口排列"),
                        ));
                    }
                }
                ProbeOutcome::CdpReady(rw) => {
                    if let Some(prev) = seen.get(&rw.cdp_window_id) {
                        rw.client.close();
                        skipped.push(arrange_skip(
                            &rw.win.id,
                            &rw.win.name,
                            &format!(
                                "duplicate_window: 与 {prev} 共用 CDP windowId {}",
                                rw.cdp_window_id
                            ),
                        ));
                        continue;
                    }
                    seen.insert(rw.cdp_window_id, rw.win.id.clone());
                    ready.push(rw);
                }
                ProbeOutcome::Skipped(sk) => {
                    skipped.push(sk);
                }
            }
        }
        let total_ready = ready.len() + os_ready.len();
        if total_ready > 0 {
            let (cells, c, r) = arrange_grid(
                total_ready as i64,
                columns,
                gap,
                display.width,
                display.height,
            );
            cols = c;
            rows = r;
            *applied_slots.lock().unwrap_or_else(|e| e.into_inner()) = vec![None; total_ready];
            let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(ARRANGE_CONCURRENCY));
            let mut apply_set = tokio::task::JoinSet::new();
            let ready_len = ready.len();
            for (idx, (rw, cell)) in ready.into_iter().zip(cells.iter().cloned()).enumerate() {
                let Ok(permit) = std::sync::Arc::clone(&sem).acquire_owned().await else {
                    break;
                };
                let slots = std::sync::Arc::clone(&applied_slots);
                apply_set.spawn(async move {
                    let _permit = permit;
                    let item = apply_cdp_window(&rw, &cell).await;
                    rw.client.close();
                    slots.lock().unwrap_or_else(|e| e.into_inner())[idx] = Some(item);
                });
            }
            for (offset, (rw, cell)) in os_ready
                .into_iter()
                .zip(cells.into_iter().skip(ready_len))
                .enumerate()
            {
                let Ok(permit) = std::sync::Arc::clone(&sem).acquire_owned().await else {
                    break;
                };
                let slots = std::sync::Arc::clone(&applied_slots);
                let idx = ready_len + offset;
                apply_set.spawn(async move {
                    let _permit = permit;
                    let item = apply_os_window(&rw, &cell).await;
                    slots.lock().unwrap_or_else(|e| e.into_inner())[idx] = Some(item);
                });
            }
            while let Some(joined) = apply_set.join_next().await {
                if let Err(e) = joined {
                    tracing::warn!("[whorl] arrange: apply task join failed: {e}");
                }
            }
        }
    })
    .await
    .is_err();
    let applied: Vec<Value> = applied_slots
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter_mut()
        .filter_map(Option::take)
        .collect();
    if timed_out {
        tracing::warn!(
            "[whorl] arrange: 20s 总超时，按 Go 语义返回已收集的部分结果（applied={}）",
            applied.len()
        );
    }
    // 本次请求涉及的可解析（存活）窗口全部为零 CDP：返回统一的 409，
    // 不再向端口 0 发 CDP 请求；混合窗口仍排列非零 CDP 窗口、零 CDP 进 skipped。
    if live_windows > 0 && zero_cdp_windows == live_windows {
        let message = format!(
            "{}（窗口 {}）",
            crate::runtime::cdp_unavailable_message("窗口排列"),
            zero_cdp_ids.join("、")
        );
        return AppError::new(StatusCode::CONFLICT, codes::CDP_UNAVAILABLE, message)
            .into_response();
    }
    let mut ok_any = false;
    let mut success = 0i64;
    let mut failed = 0i64;
    let mut first_err = String::new();
    for a in &applied {
        let err = a.get("error").and_then(Value::as_str).unwrap_or("");
        if err.is_empty() {
            ok_any = true;
            success += 1;
        } else {
            failed += 1;
            if first_err.is_empty() {
                first_err = err.to_string();
            }
        }
    }
    let reason = if ok_any {
        format!("已排列 {success} 个窗口")
    } else if failed > 0 {
        format!("全部 {failed} 个窗口设置失败: {first_err}")
    } else if !skipped.is_empty() {
        let parts: Vec<String> = skipped
            .iter()
            .map(|s| {
                format!(
                    "{}: {}",
                    s["id"].as_str().unwrap_or(""),
                    s["reason"].as_str().unwrap_or("")
                )
            })
            .collect();
        format!("没有窗口可排列: {}", parts.join("; "))
    } else {
        "没有可排列的运行中窗口".to_string()
    };
    let grid: Vec<ArrangeCell> = arrange_grid(
        applied.len() as i64,
        columns,
        gap,
        display.width,
        display.height,
    )
    .0;
    let mut resp = Map::new();
    resp.insert("ok".into(), json!(ok_any));
    if !reason.is_empty() {
        resp.insert("reason".into(), json!(reason));
    }
    resp.insert("columns".into(), json!(cols));
    resp.insert("rows".into(), json!(rows));
    resp.insert("gap".into(), json!(gap));
    resp.insert(
        "display".into(),
        json!({"width": display.width, "height": display.height}),
    );
    resp.insert("count".into(), json!(applied.len()));
    resp.insert("applied".into(), Value::Array(applied));
    resp.insert("skipped".into(), Value::Array(skipped));
    resp.insert("errors".into(), json!(failed));
    resp.insert("grid".into(), val(&grid));
    ok(&Value::Object(resp))
}

// ---- risk-events / risk-check ----

/// `GET /windows/{id}/risk-events`：窗口必须存在；返回落盘的 last 状态与事件副本。
pub async fn window_risk_events(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    if app.store.get_window(&id).is_none() {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    }
    // 走内存 RiskStore（Go `handleRiskEvents` 用 `s.riskStore()`）：`save()` 是写临时文件
    // 再 rename，磁盘满 / 杀软占用时 rename 会失败 —— 内存态已更新而磁盘是旧的，读盘会让
    // 这里回旧数据，与随后 POST /risk-check 的结果不一致。
    let (last_country, last_exit_ip, evs) = crate::risk::risk_store(&app).snapshot(&id);
    let count = evs.len();
    let events = serde_json::to_value(&evs).unwrap_or_else(|_| Value::Array(Vec::new()));
    ok(&json!({
        "windowId": id, "count": count, "events": events,
        "lastCountry": last_country, "lastExitIp": last_exit_ip,
    }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RiskCheckInput {
    #[serde(default)]
    force: bool,
    #[serde(default)]
    align: bool,
    #[serde(default)]
    override_manual: bool,
}

const RISK_CHECK_KEYS: &[&str] = &["force", "align", "overrideManual"];

fn non_empty_into(dst: &mut String, src: &str) {
    if !src.is_empty() {
        *dst = src.to_owned();
    }
}

/// `POST /windows/{id}/risk-check`：手动触发一次出口国家检测并落事件；
/// 可选 `force` / `align` / `overrideManual` 做强制探测与一键时区/语言对齐。
pub async fn risk_check(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(win) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    let body = match read_bytes(req, crate::util::BODY_LIMIT).await {
        Ok(b) => b,
        Err(e) => return parse_err(e).into_response(),
    };
    let input: RiskCheckInput = if body.iter().all(u8::is_ascii_whitespace) {
        RiskCheckInput::default()
    } else {
        match decode_struct(&body, RISK_CHECK_KEYS) {
            Ok(v) => v,
            Err(e) => return parse_err(e).into_response(),
        }
    };
    let px = if win.proxy_id.is_empty() {
        None
    } else {
        app.store.get_proxy(&win.proxy_id)
    };
    let ignore_switch = input.force || input.align;
    let res =
        crate::risk::risk_detect_with_options_timeout(&app, &win, px.as_ref(), ignore_switch).await;
    let probed_via_proxy = px.as_ref().is_some_and(|p| !p.host.is_empty());
    let probed_ok = res.checked && res.error.is_empty();
    if probed_ok
        && probed_via_proxy
        && let Some(snapshot) = px.as_ref()
        && let Err(e) = save_probe(
            &app,
            snapshot,
            |p| {
                if res.exit_ip.parse::<std::net::IpAddr>().is_ok() {
                    non_empty_into(&mut p.exit_ip, &res.exit_ip);
                }
                non_empty_into(&mut p.country, &res.country);
                non_empty_into(&mut p.city, &res.city);
                if whorl_model::valid_iana_timezone(res.exit_timezone.trim()) {
                    non_empty_into(&mut p.timezone, res.exit_timezone.trim());
                }
                non_empty_into(&mut p.isp, &res.isp);
                p.last_check_ok = true;
                p.last_check_at = now_ms();
                p.last_error.clear();
            },
            false,
        )
    {
        return e.into_response();
    }
    let is_running = crate::runtime::live_session(&app, &id).await.is_some();
    let mut current_win = win;
    let mut aligned = false;
    let mut locale_repaired = false;
    let mut align_note = String::new();
    if input.align && probed_ok {
        let mut fresh_px = px.clone().unwrap_or_else(|| Proxy {
            id: current_win.proxy_id.clone(),
            ..Proxy::default()
        });
        if res.exit_ip.parse::<std::net::IpAddr>().is_ok() {
            non_empty_into(&mut fresh_px.exit_ip, &res.exit_ip);
        }
        non_empty_into(&mut fresh_px.country, &res.country);
        non_empty_into(&mut fresh_px.city, &res.city);
        if whorl_model::valid_iana_timezone(res.exit_timezone.trim()) {
            non_empty_into(&mut fresh_px.timezone, res.exit_timezone.trim());
        }
        non_empty_into(&mut fresh_px.isp, &res.isp);
        let override_manual = input.override_manual;
        let exit_tz = res.exit_timezone.trim().to_string();
        match app.store.patch_window(&id, |w| {
            if w.proxy_id != current_win.proxy_id {
                return;
            }
            if override_manual
                && !exit_tz.is_empty()
                && whorl_consistency::is_valid_timezone(&exit_tz)
            {
                w.timezone_manual = false;
                w.language_manual = false;
                w.set_auto_timezone(true);
            }
            let ar = whorl_consistency::align(w, Some(&fresh_px));
            aligned = ar.applied;
            locale_repaired = ar.locale_repaired;
            align_note = if !probed_via_proxy && ar.note == "窗口时区已按代理出口自动对齐"
            {
                "窗口时区已按当前出口自动对齐".to_string()
            } else {
                ar.note
            };
        }) {
            Ok((Some(updated), true)) => current_win = updated,
            Ok(_) => return AppError::not_found(format!("窗口不存在: {id}")).into_response(),
            Err(e) => return store_err(e).into_response(),
        }
    }
    let exit_tz_owned = whorl_fpgen::canonical_timezone_name(&res.exit_timezone);
    let exit_tz = exit_tz_owned.as_str();
    let target_tz = if !exit_tz.is_empty() {
        exit_tz
    } else {
        current_win.timezone.as_str()
    };
    let timezone_match = !exit_tz.is_empty() && current_win.timezone == exit_tz;
    let locale_match = !current_win.language_view.is_empty()
        && whorl_fpgen::locale_allowed_for_timezone(&current_win.language_view, target_tz);
    let restart_required = (aligned || locale_repaired) && is_running;
    ok(&json!({
        "checked": res.checked, "warning": res.warning, "baseline": res.baseline,
        "error": res.error, "from": res.from, "to": res.to, "exitIp": res.exit_ip,
        "country": res.country, "city": res.city, "isp": res.isp, "exitTimezone": res.exit_timezone,
        "declaredTimezone": current_win.timezone, "timezoneMatch": timezone_match,
        "declaredLocale": current_win.language_view, "localeMatch": locale_match,
        "timezoneManual": current_win.timezone_manual,
        "languageManual": current_win.language_manual,
        "autoTimezoneFromProxy": current_win.auto_timezone_on(),
        "aligned": aligned, "localeRepaired": locale_repaired,
        "restartRequired": restart_required, "alignNote": align_note,
    }))
}

// ---- regenerate ----

/// `POST /windows/{id}/regenerate`：运行中拒绝；否则换 seed，派生出整套新指纹并覆盖。
pub async fn regenerate_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(win) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    if crate::lock_guard::is_locked(&app) {
        return crate::lock_guard::locked_response(crate::lock_guard::FINGERPRINT_LOCK_MESSAGE);
    }
    if crate::runtime::live_session(&app, &id).await.is_some() {
        return AppError::new(
            StatusCode::CONFLICT,
            codes::ALREADY_RUNNING,
            "运行中不能重新生成，先 close",
        )
        .into_response();
    }
    let fp = whorl_fpgen::from_window(&win);
    let next = whorl_fpgen::regenerate(&fp);
    let updated = match app
        .store
        .patch_window(&id, |w| whorl_fpgen::apply(w, &next))
    {
        Ok((Some(u), true)) => u,
        Ok(_) => return AppError::not_found(format!("窗口不存在: {id}")).into_response(),
        Err(e) => return store_err(e).into_response(),
    };
    let decorated = crate::wire::decorate_one(&app.store, &updated);
    let with_rt = with_runtime(&app, decorated, &updated);
    ok(&Value::Object(with_rt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_probe_preserves_renames_and_rejects_changed_or_deleted_proxies() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(crate::Config::new(
            whorl_store::Store::open(dir.path()).unwrap(),
            "k",
        ));
        let snapshot = app
            .store
            .add_proxy(Proxy {
                host: "localhost".into(),
                port: 8080,
                password: "old".into(),
                ..Proxy::default()
            })
            .unwrap();
        let mut edited = snapshot.clone();
        edited.name = "renamed".into();
        app.store.put_proxy(edited).unwrap();
        let (mut saved, _) = save_probe(&app, &snapshot, |p| p.latency_ms = 12, true).unwrap();
        assert_eq!(saved.name, "renamed");
        assert_eq!(saved.latency_ms, 12);
        saved.password = "new".into();
        app.store.put_proxy(saved).unwrap();
        let stale = save_probe(&app, &snapshot, |_| panic!("stale credentials"), true).unwrap_err();
        assert_eq!(stale.status, StatusCode::CONFLICT);
        assert_eq!(app.store.get_proxy(&snapshot.id).unwrap().password, "new");
        assert!(app.store.delete_proxy(&snapshot.id).unwrap());
        assert!(save_probe(&app, &snapshot, |_| panic!("deleted"), false).is_err());
        assert!(app.store.get_proxy(&snapshot.id).is_none());
    }

    /// `POST /import` 的 Go 口径：每一层键名都不区分大小写。
    /// 修之前：`Windows` 被 serde 当未知键丢掉（`has("windows")` 精确匹配失败 → 400），
    /// 元素里的 `Name` / `OsType` 被丢掉 → 静默落盘一条空名窗口。
    #[test]
    fn canonicalize_data_makes_import_case_insensitive_like_go() {
        let mut v = json!({
            "Windows": [{"Name": "x", "OsType": "windows", "Seed": 7}],
            "Proxies": [{"Host": "1.2.3.4", "Port": 8080}],
            "Groups": []
        });
        canonicalize_data(&mut v);
        assert!(v.get("windows").is_some(), "顶层集合键归一");
        assert!(v.get("proxies").is_some(), "顶层集合键归一");
        let d: whorl_store::Data = serde_json::from_value(v).expect("Data 反序列化");
        assert_eq!(d.windows.len(), 1);
        assert_eq!(d.windows[0].name, "x", "元素键归一后不再被当未知键丢弃");
        assert_eq!(d.windows[0].os_type, "windows");
        assert_eq!(d.windows[0].seed, 7);
        assert_eq!(d.proxies[0].host, "1.2.3.4");
        assert_eq!(d.proxies[0].port, 8080);
    }

    /// 已是规范拼写时不动（快速路径），且不误伤未知键。
    #[test]
    fn canonicalize_data_keeps_canonical_and_unknown_keys() {
        let mut v = json!({"windows": [{"name": "y", "zzz": 1}], "seq": 3});
        let before = v.clone();
        canonicalize_data(&mut v);
        assert_eq!(v, before);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn arrange_returns_partial_applied_results_on_timeout() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        use tokio::sync::mpsc;

        use crate::runtime::{
            AdoptOk, BoxFuture, OpenRequest, PlanRequest, PlanView, RuntimeError, RuntimeOwnership,
            SessionView, WindowRuntime,
        };

        struct StubRuntime(Mutex<Vec<SessionView>>);
        impl WindowRuntime for StubRuntime {
            fn name(&self) -> &'static str {
                "arrange-timeout-stub"
            }
            fn session(&self, id: &str) -> Option<SessionView> {
                self.0
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|s| s.window_id == id)
                    .cloned()
            }
            fn list(&self) -> Vec<SessionView> {
                self.0.lock().unwrap().clone()
            }
            fn open<'a>(
                &'a self,
                _req: OpenRequest,
            ) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
                Box::pin(async { Err(RuntimeError::Failed("stub".into())) })
            }
            fn adopt_or_open<'a>(
                &'a self,
                _req: crate::runtime::AdoptRequest,
            ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
                Box::pin(async { Err(RuntimeError::Failed("stub".into())) })
            }
            fn close<'a>(&'a self, _id: &'a str) -> BoxFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Ok(()) })
            }
            fn close_owned<'a>(
                &'a self,
                _id: &'a str,
                _own: RuntimeOwnership,
            ) -> BoxFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Ok(()) })
            }
            fn verify_session<'a>(
                &'a self,
                _id: &'a str,
            ) -> BoxFuture<'a, Result<whorl_launcher::Actual, RuntimeError>> {
                Box::pin(async { Err(RuntimeError::Failed("stub".into())) })
            }
            fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
                Err(RuntimeError::Failed("stub".into()))
            }
        }

        async fn start_mock_cdp(window_id: i64, set_bounds_delay: Duration) -> u16 {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        break;
                    };
                    tokio::spawn(async move {
                        let mut head = Vec::new();
                        let mut buf = [0u8; 2048];
                        loop {
                            let Ok(n) = stream.read(&mut buf).await else {
                                return;
                            };
                            if n == 0 {
                                return;
                            }
                            head.extend_from_slice(&buf[..n]);
                            if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() > 16384 {
                                break;
                            }
                        }
                        let text_head = String::from_utf8_lossy(&head).to_string();
                        if !text_head
                            .to_ascii_lowercase()
                            .contains("upgrade: websocket")
                        {
                            let body = format!(
                                r#"{{"Browser":"Chrome/150","Protocol-Version":"1.3","User-Agent":"ua","webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/browser/fake"}}"#
                            );
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                            return;
                        }
                        let key = text_head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.trim()
                                    .eq_ignore_ascii_case("sec-websocket-key")
                                    .then(|| v.trim().to_string())
                            })
                            .unwrap_or_default();
                        let accept = {
                            // RFC 6455 Sec-WebSocket-Accept (SHA-1 + base64)
                            let input = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
                            let mut h: [u32; 5] =
                                [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
                            let mut msg = input.into_bytes();
                            let bit_len = (msg.len() as u64) * 8;
                            msg.push(0x80);
                            while (msg.len() % 64) != 56 {
                                msg.push(0);
                            }
                            msg.extend_from_slice(&bit_len.to_be_bytes());
                            for chunk in msg.as_chunks::<64>().0 {
                                let mut w = [0u32; 80];
                                for i in 0..16 {
                                    w[i] = u32::from_be_bytes([
                                        chunk[i * 4],
                                        chunk[i * 4 + 1],
                                        chunk[i * 4 + 2],
                                        chunk[i * 4 + 3],
                                    ]);
                                }
                                for i in 16..80 {
                                    w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16])
                                        .rotate_left(1);
                                }
                                let (mut a, mut b, mut c, mut d, mut e) =
                                    (h[0], h[1], h[2], h[3], h[4]);
                                for (i, &wi) in w.iter().enumerate() {
                                    let (f, k) = match i {
                                        0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                                        20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                                        40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                                        _ => (b ^ c ^ d, 0xCA62C1D6),
                                    };
                                    let t = a
                                        .rotate_left(5)
                                        .wrapping_add(f)
                                        .wrapping_add(e)
                                        .wrapping_add(k)
                                        .wrapping_add(wi);
                                    e = d;
                                    d = c;
                                    c = b.rotate_left(30);
                                    b = a;
                                    a = t;
                                }
                                h[0] = h[0].wrapping_add(a);
                                h[1] = h[1].wrapping_add(b);
                                h[2] = h[2].wrapping_add(c);
                                h[3] = h[3].wrapping_add(d);
                                h[4] = h[4].wrapping_add(e);
                            }
                            let mut digest = [0u8; 20];
                            for (i, x) in h.iter().enumerate() {
                                digest[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
                            }
                            use base64::Engine as _;
                            base64::engine::general_purpose::STANDARD.encode(digest)
                        };
                        let handshake = format!(
                            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                        );
                        if stream.write_all(handshake.as_bytes()).await.is_err() {
                            return;
                        }
                        let mut pending = match head.windows(4).position(|w| w == b"\r\n\r\n") {
                            Some(i) => head[i + 4..].to_vec(),
                            None => Vec::new(),
                        };
                        let (mut rd, mut wr) = stream.into_split();
                        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
                        let send_task = tokio::spawn(async move {
                            while let Some(text) = rx.recv().await {
                                let data = text.as_bytes();
                                let mut frame = Vec::with_capacity(data.len() + 10);
                                frame.push(0x81);
                                if data.len() < 126 {
                                    frame.push(data.len() as u8);
                                } else {
                                    frame.push(126);
                                    frame.extend_from_slice(&(data.len() as u16).to_be_bytes());
                                }
                                frame.extend_from_slice(data);
                                if wr.write_all(&frame).await.is_err() {
                                    break;
                                }
                            }
                        });
                        loop {
                            while pending.len() < 2 {
                                let mut b = [0u8; 1024];
                                let Ok(n) = rd.read(&mut b).await else {
                                    send_task.abort();
                                    return;
                                };
                                if n == 0 {
                                    send_task.abort();
                                    return;
                                }
                                pending.extend_from_slice(&b[..n]);
                            }
                            let b0 = pending[0];
                            let b1 = pending[1];
                            let opcode = b0 & 0x0f;
                            let masked = (b1 & 0x80) != 0;
                            let mut hdr = 2usize;
                            let mut len = usize::from(b1 & 0x7f);
                            if len == 126 {
                                while pending.len() < 4 {
                                    let mut b = [0u8; 1024];
                                    let Ok(n) = rd.read(&mut b).await else {
                                        send_task.abort();
                                        return;
                                    };
                                    if n == 0 {
                                        send_task.abort();
                                        return;
                                    }
                                    pending.extend_from_slice(&b[..n]);
                                }
                                len = usize::from(u16::from_be_bytes([pending[2], pending[3]]));
                                hdr = 4;
                            }
                            let need = hdr + if masked { 4 } else { 0 } + len;
                            while pending.len() < need {
                                let mut b = [0u8; 1024];
                                let Ok(n) = rd.read(&mut b).await else {
                                    send_task.abort();
                                    return;
                                };
                                if n == 0 {
                                    send_task.abort();
                                    return;
                                }
                                pending.extend_from_slice(&b[..n]);
                            }
                            let frame: Vec<u8> = pending.drain(..need).collect();
                            if opcode == 0x8 {
                                break;
                            }
                            if opcode != 0x1 {
                                continue;
                            }
                            let payload: Vec<u8> = if masked {
                                let mask = &frame[hdr..hdr + 4];
                                frame[hdr + 4..]
                                    .iter()
                                    .enumerate()
                                    .map(|(i, v)| v ^ mask[i % 4])
                                    .collect()
                            } else {
                                frame[hdr..].to_vec()
                            };
                            let Ok(v) = serde_json::from_slice::<Value>(&payload) else {
                                continue;
                            };
                            let Some(id) = v.get("id").cloned() else {
                                continue;
                            };
                            let method = v.get("method").and_then(Value::as_str).unwrap_or("");
                            let result = match method {
                                "Target.getTargets" => json!({
                                    "targetInfos": [{"targetId": "T1", "type": "page", "title": "p", "url": "https://example.com"}]
                                }),
                                "Browser.getWindowForTarget" => json!({
                                    "windowId": window_id,
                                    "bounds": {"left": 0, "top": 0, "width": 800, "height": 600, "windowState": "normal"},
                                }),
                                "Browser.setWindowBounds" => {
                                    if !set_bounds_delay.is_zero() {
                                        tokio::time::sleep(set_bounds_delay).await;
                                    }
                                    json!({})
                                }
                                _ => json!({}),
                            };
                            let _ = tx.send(json!({"id": id, "result": result}).to_string());
                        }
                        send_task.abort();
                    });
                }
            });
            port
        }

        let dir = tempfile::tempdir().unwrap();
        let store = whorl_store::Store::open(dir.path()).unwrap();
        let key = store.ensure_api_key().unwrap();
        let fast1 = store.create_default_window("windows", "fast-1").unwrap();
        let slow = store.create_default_window("windows", "slow-1").unwrap();
        let fast2 = store.create_default_window("windows", "fast-2").unwrap();

        let p1 = start_mock_cdp(101, Duration::ZERO).await;
        let p_slow = start_mock_cdp(102, Duration::from_secs(3)).await;
        let p2 = start_mock_cdp(103, Duration::ZERO).await;
        let pid = std::process::id();
        let mk_view = |id: &str, port: u16| SessionView {
            window_id: id.to_string(),
            pid,
            port,
            version: "150".into(),
            browser: "Chrome/150".into(),
            user_data_dir: format!("/tmp/{id}"),
            log_path: format!("/tmp/{id}.log"),
            args: vec![],
            started_at: now_ms(),
            headless: true,
            injection_mode: "extension".into(),
        };
        let rt = Arc::new(StubRuntime(Mutex::new(vec![
            mk_view(&fast1.id, p1),
            mk_view(&slow.id, p_slow),
            mk_view(&fast2.id, p2),
        ])));
        let mut cfg = crate::Config::new(store, key);
        cfg.runtime = Some(rt);
        let app = Arc::new(App::new(cfg));

        let started = std::time::Instant::now();
        let resp = arrange_windows_with_timeout(
            app,
            ArrangeRequest {
                window_ids: vec![fast1.id.clone(), slow.id.clone(), fast2.id.clone()],
                ..ArrangeRequest::default()
            },
            Duration::from_millis(500),
        )
        .await;
        let elapsed = started.elapsed();

        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["ok"], true, "超时应返回已完成的部分结果: {body}");
        let applied = body["applied"].as_array().unwrap();
        let ids: Vec<&str> = applied
            .iter()
            .filter_map(|v| v["windowId"].as_str())
            .collect();
        assert_eq!(ids, vec![fast1.id.as_str(), fast2.id.as_str()]);
        assert!(
            elapsed < Duration::from_secs(2),
            "超时取消后应立刻返回部分结果，实际 {elapsed:?}"
        );
    }
}
