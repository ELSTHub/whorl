//! 其余杂项路由：network/apiKey、整体与 profile 导入导出、更新检查、内核版本、
//! 代理批量导入/检测、窗口排列、出口风险、指纹重生成。

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Local;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tar::{Builder, EntryType, Header};
use tokio::io::AsyncWriteExt;
use whorl_model::{NetworkState, Proxy, Window};
use whorl_net::proxy::{CheckResult, apply_result, check, parse_batch};

use crate::app::{App, SharedApp};
use crate::error::{AppError, codes};
use crate::util::{
    decode_struct, json_response, ok, parse_first_value, path_segment, query_get,
    rfc3339_from_millis, val,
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

fn fs_err(msg: impl Into<String>) -> AppError {
    AppError::new(StatusCode::INTERNAL_SERVER_ERROR, codes::FS_ERROR, msg)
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
    let (res, net_err) = crate::runtime::ensure_network(st, target).await;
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
    ok(&json!({
        "exportedAt": now_ms(), "version": 1,
        "windows": d.windows.len(), "proxies": d.proxies.len(), "groups": d.groups.len(),
        "data": d,
    }))
}

/// 导入窗口 `pluginId` 路径安全校验：拒绝 UNC（`\\`/`//`）、`..` 段与外部盘符绝对路径。
///
/// 相对路径（含 `/`）会与 `e.path` / `id` 匹配本地已入库扩展目录；
/// 绝对路径仅限本数据目录内的路径，或本地已登记扩展的 `e.path`。
fn valid_import_plugin_id(home: &Path, plugin_ids: &[String], store: &whorl_store::Store) -> bool {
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
    let mut v = match parse_first_value(&body) {
        Ok(v) => v,
        Err(e) => return parse_err(e).into_response(),
    };
    whorl_model::canonicalize_keys(&mut v, &["version", "data"]);
    let Some(obj) = v.as_object() else {
        return parse_err("invalid JSON payload").into_response();
    };
    if let Some(bad) = obj
        .keys()
        .find(|k| !matches!(k.as_str(), "version" | "data"))
    {
        return parse_err(format!("json: unknown field {bad:?}")).into_response();
    }
    let mut data_value = obj.get("data").cloned().unwrap_or(Value::Null);
    // Go 的 encoding/json 每一层都做"精确匹配优先、其次大小写不敏感"；serde 完全区分大小写，
    // 且 Data 的每个字段都带 `#[serde(default)]` —— `Windows` / `Name` / `OsType` 这类键会被
    // 当未知键静默丢掉，得到一份全零 Data 并直接落盘（静默写入空名窗口）。导入前逐层归一。
    canonicalize_data(&mut data_value);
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
    if replace_windows {
        let mut seen_ids = HashSet::new();
        let mut seen_profiles = HashSet::new();
        for w in &mut d.windows {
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
            if !seen_profiles.insert(crate::archive::sanitize_profile_name(&w.id)) {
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
    if let Err(e) = app.store.update(|cur| {
        if replace_windows {
            cur.windows = d.windows.clone();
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
    }) {
        return store_err(e).into_response();
    }
    let after = app.store.data();
    let (nw, np, ng) = (after.windows.len(), after.proxies.len(), after.groups.len());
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn path_allowed_for_type_checks_whitelist_subtrees_and_ancestors() {
        let cookies = transfer_type("cookies").unwrap();
        assert!(path_allowed_for_type(
            cookies,
            "Default/Network/Cookies",
            false
        ));
        assert!(path_allowed_for_type(
            cookies,
            "Default/Network/Cookies-wal",
            false
        ));
        assert!(path_allowed_for_type(cookies, "Default/Network", true));
        assert!(path_allowed_for_type(cookies, "Default", true));
        assert!(!path_allowed_for_type(cookies, "Default/Network", false));
        assert!(!path_allowed_for_type(
            cookies,
            "Default/Network/CookiesExtra",
            false
        ));
        assert!(!path_allowed_for_type(
            cookies,
            "Default/Preferences",
            false
        ));
        assert!(!path_allowed_for_type(cookies, "Local State", false));

        let storage = transfer_type("storage").unwrap();
        assert!(path_allowed_for_type(
            storage,
            "Default/Local Storage/leveldb/000001.log",
            false
        ));
        assert!(!path_allowed_for_type(
            storage,
            "Default/Session Storage/x",
            false
        ));

        let session = transfer_type("session").unwrap();
        assert!(path_allowed_for_type(
            session,
            "Default/WebStorage/1/IndexedDB",
            false
        ));
        assert!(path_allowed_for_type(
            session,
            "Default/Session Storage/a/b",
            false
        ));
    }

    #[test]
    fn extract_package_blocks_entries_outside_type_whitelist() {
        let dir = tempfile::tempdir().expect("tempdir");
        let win = Window {
            cookie_sync_switch: true,
            ..Window::default()
        };
        let payload = gzip_tar_entries(&[
            ("cookies", true, b""),
            ("cookies/Default", true, b""),
            ("cookies/Default/Network/Cookies", false, b"COOKIE-DB"),
            ("cookies/Default/Preferences", false, b"PREF"),
            ("cookies/Local State", false, b"STATE"),
            ("cookies/Default/Extensions/evil/bg.js", false, b"EVIL"),
            ("cookies/Default/Network/CookiesExtra", false, b"EXTRA"),
        ]);
        let out = extract_package(Box::new(std::io::Cursor::new(payload)), dir.path(), &win)
            .expect("import ok");
        assert_eq!(out["files"], json!(1));
        assert_eq!(out["types"], json!({"cookies": 1}));
        assert_eq!(out["traversalBlocked"], json!(4));
        assert_eq!(
            fs::read(dir.path().join("Default/Network/Cookies")).unwrap(),
            b"COOKIE-DB"
        );
        assert!(!dir.path().join("Default/Preferences").exists());
        assert!(!dir.path().join("Local State").exists());
        assert!(!dir.path().join("Default/Extensions/evil/bg.js").exists());
        assert!(!dir.path().join("Default/Network/CookiesExtra").exists());
    }

    #[test]
    fn extract_package_aborts_gzip_bomb_with_too_large() {
        let dir = tempfile::tempdir().expect("tempdir");
        let win = Window {
            cookie_sync_switch: true,
            ..Window::default()
        };
        let big = vec![0u8; 4 * 1024 * 1024];
        // 未知类型 `junk`：条目被跳过，tar 迭代器跳读数据块时触发解压总量上限。
        let junk_payload = gzip_tar_entries(&[("junk/bomb", false, big.as_slice())]);
        assert!(junk_payload.len() < 64 * 1024, "{}", junk_payload.len());
        let started = std::time::Instant::now();
        let err = extract_package_with_limit(
            Box::new(std::io::Cursor::new(junk_payload)),
            dir.path(),
            &win,
            256 * 1024,
        )
        .expect_err("bomb must be rejected");
        assert_eq!(err.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(err.code, codes::TOO_LARGE);
        assert!(!dir.path().join("junk").exists());
        assert!(started.elapsed() < Duration::from_secs(10));

        // 白名单内的超大文件：`std::io::copy` 读取途中触发上限，同样报 413。
        let cookie_dir = dir.path().join("case2");
        let cookie_payload =
            gzip_tar_entries(&[("cookies/Default/Network/Cookies", false, big.as_slice())]);
        let err = extract_package_with_limit(
            Box::new(std::io::Cursor::new(cookie_payload)),
            &cookie_dir,
            &win,
            256 * 1024,
        )
        .expect_err("bomb inside whitelist path must be rejected");
        assert_eq!(err.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(err.code, codes::TOO_LARGE);
        let partial = fs::metadata(cookie_dir.join("Default/Network/Cookies"))
            .map(|m| m.len())
            .unwrap_or(0);
        assert!(partial < big.len() as u64, "partial={partial}");
    }

    fn gzip_tar_entries(entries: &[(&str, bool, &[u8])]) -> Vec<u8> {
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut tw = Builder::new(&mut gz);
            for (name, is_dir, data) in entries {
                let mut h = Header::new_gnu();
                if *is_dir {
                    h.set_entry_type(EntryType::Directory);
                    h.set_size(0);
                    h.set_mode(0o700);
                    h.set_path(*name).unwrap();
                    h.set_cksum();
                    tw.append(&h, std::io::empty()).unwrap();
                } else {
                    h.set_entry_type(EntryType::Regular);
                    h.set_size(data.len() as u64);
                    h.set_mode(0o600);
                    h.set_path(*name).unwrap();
                    h.set_cksum();
                    tw.append(&h, *data).unwrap();
                }
            }
            tw.finish().unwrap();
        }
        gz.finish().unwrap()
    }
}

// ---- profile 级 tar.gz 导出 / 导入（transfer.go）----

const MAX_IMPORT_BYTES: usize = 512 << 20;
const MAX_SINGLE_FILE: u64 = 128 << 20;
const MAX_ENTRIES: usize = 20_000;
const MAX_TOTAL_EXTRACT: u64 = 1 << 30;
/// gunzip 后整个 tar 流的总字节上限：比落盘上限多 64 MiB 给 tar header 与 512 对齐开销。
const MAX_DECOMPRESSED_BYTES: u64 = MAX_TOTAL_EXTRACT + (64 << 20);
/// 导出 duplex 缓冲区（打包线程 → 响应流）。
const EXPORT_DUPLEX_BYTES: usize = 256 * 1024;
/// 导出响应体的分块大小（`ReaderStream` 的读缓冲）。
const EXPORT_CHUNK_BYTES: usize = 64 * 1024;
/// 导入 duplex 缓冲区（body 泵 → 解包线程）。
const IMPORT_DUPLEX_BYTES: usize = 256 * 1024;

struct TransferType {
    name: &'static str,
    paths: &'static [&'static str],
    enabled: fn(&Window) -> bool,
}

const TRANSFER_TYPES: &[TransferType] = &[
    TransferType {
        name: "bookmarks",
        paths: &["Default/Bookmarks", "Default/Bookmarks.bak"],
        enabled: |w| w.book_sync_switch,
    },
    TransferType {
        name: "history",
        paths: &[
            "Default/History",
            "Default/History-journal",
            "Default/History-wal",
            "Default/History-shm",
            "Default/Visited Links",
        ],
        enabled: |w| w.history_sync_switch,
    },
    TransferType {
        name: "tabs",
        paths: &[
            "Default/Current Session",
            "Default/Current Tabs",
            "Default/Last Session",
            "Default/Last Tabs",
        ],
        enabled: |w| w.label_sync_switch,
    },
    TransferType {
        name: "cookies",
        paths: &[
            "Default/Network/Cookies",
            "Default/Network/Cookies-journal",
            "Default/Network/Cookies-wal",
            "Default/Network/Cookies-shm",
            "Default/Cookies",
            "Default/Cookies-journal",
            "Default/Cookies-wal",
            "Default/Cookies-shm",
        ],
        enabled: |w| w.cookie_sync_switch,
    },
    TransferType {
        name: "passwords",
        paths: &[
            "Default/Login Data",
            "Default/Login Data-journal",
            "Default/Login Data For Account",
        ],
        enabled: |w| w.password_sync_switch,
    },
    TransferType {
        name: "indexeddb",
        paths: &["Default/IndexedDB"],
        enabled: |w| w.db_sync_switch,
    },
    TransferType {
        name: "storage",
        paths: &["Default/Local Storage"],
        enabled: |w| w.storage_sync_switch,
    },
    TransferType {
        name: "session",
        paths: &["Default/Session Storage", "Default/WebStorage"],
        enabled: |w| w.session_sync_switch,
    },
];

fn transfer_type(name: &str) -> Option<&'static TransferType> {
    TRANSFER_TYPES.iter().find(|t| t.name == name)
}

fn type_name_list() -> String {
    TRANSFER_TYPES
        .iter()
        .map(|t| t.name)
        .collect::<Vec<_>>()
        .join(",")
}

fn select_types(win: &Window, raw: &str) -> (Vec<&'static TransferType>, Vec<String>, Vec<String>) {
    let raw = raw.trim();
    let mut included = Vec::new();
    let mut skipped = Vec::new();
    if raw.is_empty() {
        for t in TRANSFER_TYPES {
            if (t.enabled)(win) {
                included.push(t);
            } else {
                skipped.push(t.name.to_string());
            }
        }
        return (included, skipped, Vec::new());
    }
    if raw.eq_ignore_ascii_case("all") {
        return (TRANSFER_TYPES.iter().collect(), skipped, Vec::new());
    }
    let mut want: HashSet<String> = HashSet::new();
    for part in raw.split([',', ' ', ';']) {
        let name = part.trim().to_ascii_lowercase();
        if !name.is_empty() {
            want.insert(name);
        }
    }
    let mut seen = HashSet::new();
    for t in TRANSFER_TYPES {
        if !want.contains(t.name) {
            continue;
        }
        seen.insert(t.name.to_string());
        if (t.enabled)(win) {
            included.push(t);
        } else {
            skipped.push(t.name.to_string());
        }
    }
    let mut unknown: Vec<String> = want.into_iter().filter(|n| !seen.contains(n)).collect();
    unknown.sort();
    (included, skipped, unknown)
}

struct TransferEntry {
    type_name: &'static str,
    rel: String,
    abs: PathBuf,
    size: u64,
    is_dir: bool,
    is_file: bool,
}

fn collect_path(
    base: &Path,
    abs: &Path,
    rel: &str,
    type_name: &'static str,
    seen: &mut HashSet<PathBuf>,
    entries: &mut Vec<TransferEntry>,
    link_skipped: &mut usize,
) {
    let Ok(md) = fs::symlink_metadata(abs) else {
        return;
    };
    let ft = md.file_type();
    if ft.is_symlink() {
        *link_skipped += 1;
        return;
    }
    if !abs.starts_with(base) {
        return;
    }
    if seen.insert(abs.to_path_buf()) {
        entries.push(TransferEntry {
            type_name,
            rel: rel.replace('\\', "/"),
            abs: abs.to_path_buf(),
            size: md.len(),
            is_dir: ft.is_dir(),
            is_file: ft.is_file(),
        });
    }
    if ft.is_dir() {
        let mut children: Vec<(String, PathBuf)> = Vec::new();
        if let Ok(rd) = fs::read_dir(abs) {
            for ent in rd.flatten() {
                children.push((ent.file_name().to_string_lossy().into_owned(), ent.path()));
            }
        }
        children.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, child) in children {
            let child_rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            collect_path(
                base,
                &child,
                &child_rel,
                type_name,
                seen,
                entries,
                link_skipped,
            );
        }
    }
}

fn collect_entries(
    profile_dir: &Path,
    types: &[&'static TransferType],
) -> (Vec<TransferEntry>, usize, usize) {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    let mut links = 0usize;
    let mut unsafe_count = 0usize;
    let base = profile_dir;
    for t in types {
        for rel_root in t.paths {
            let rel = rel_root.replace('\\', "/");
            let abs = base.join(Path::new(rel_root));
            if !abs.starts_with(base) {
                unsafe_count += 1;
                continue;
            }
            let before = entries.len();
            collect_path(
                base,
                &abs,
                &rel,
                t.name,
                &mut seen,
                &mut entries,
                &mut links,
            );
            let _ = before;
        }
    }
    (entries, links, unsafe_count)
}

fn profile_dir_of(app: &App, id: &str) -> PathBuf {
    app.home()
        .join("profiles")
        .join(crate::archive::sanitize_profile_name(id))
}

fn runtime_is_alive(app: &App, id: &str) -> bool {
    let home = app.home().to_string_lossy();
    whorl_launcher::runtime::get_runtime(home.as_ref(), id)
        .is_some_and(|r| r.pid > 2 && u32::try_from(r.pid).is_ok_and(whorl_proc::is_alive))
}

fn header_insert(headers: &mut HeaderMap, name: &'static str, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        headers.insert(name, v);
    }
}

/// `GET /windows/{id}/export?types=...`：按 8 类同步开关打 tar.gz，首条为 `manifest.json`。
pub async fn export_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(win) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    let profile_dir = profile_dir_of(&app, &win.id);
    let profile_exists = fs::metadata(&profile_dir).is_ok_and(|m| m.is_dir());
    let (included, skipped, unknown) =
        select_types(&win, &query_get(req.uri().query().unwrap_or(""), "types"));
    if !unknown.is_empty() {
        return AppError::invalid(format!(
            "未知类型: {}（可选: {},all）",
            unknown.join(","),
            type_name_list()
        ))
        .into_response();
    }
    let (mut entries, link_skipped, unsafe_count) = collect_entries(&profile_dir, &included);
    let files = entries.iter().filter(|e| e.is_file).count();
    let dirs = entries.iter().filter(|e| e.is_dir).count();
    let total_bytes: u64 = entries.iter().filter(|e| e.is_file).map(|e| e.size).sum();
    let has_data = files > 0;
    if entries.is_empty() {
        for t in &included {
            entries.push(TransferEntry {
                type_name: t.name,
                rel: String::new(),
                abs: PathBuf::new(),
                size: 0,
                is_dir: true,
                is_file: false,
            });
        }
    }
    let running = runtime_is_alive(&app, &id);
    let type_names: Vec<&str> = included.iter().map(|t| t.name).collect();
    let types_joined = type_names.join(",");
    let skipped_joined = skipped.join(",");
    let profile_data = if has_data { "present" } else { "empty" };
    let note = if !profile_exists && !has_data {
        "profile dir missing; exported config-only empty package"
    } else if !has_data {
        "no browser data yet; exported config-only empty package"
    } else if running {
        "running; snapshot of on-disk data"
    } else {
        "idle; current on-disk data"
    };

    let manifest_note = if has_data {
        "包里包含磁盘上的浏览器数据（cookies/storage/…）"
    } else {
        "该环境还没有浏览器数据（未启动过，或 profile 目录为空）；本次导出只包含环境配置，hasBrowserData=false"
    };
    let manifest = json!({
        "version": 1, "windowId": win.id, "name": win.name, "osType": win.os_type,
        "osVersion": win.os_version, "platformVersion": win.platform_version,
        "userAgent": win.user_agent, "timezone": win.timezone, "languageView": win.language_view,
        "seed": win.seed, "brand": win.brand, "brandVersion": win.brand_version,
        "types": type_names, "skipped": skipped, "profileData": profile_data,
        "hasBrowserData": has_data, "profileDir": profile_dir.to_string_lossy(),
        "running": running, "generatedAt": crate::util::now_rfc3339(), "note": manifest_note,
        "window": win,
    });
    let manifest_bytes = match serde_json::to_vec_pretty(&manifest) {
        Ok(mut b) => {
            b.push(b'\n');
            b
        }
        Err(e) => {
            return AppError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::FS_ERROR,
                e.to_string(),
            )
            .into_response();
        }
    };
    let mtime = u64::try_from(now_ms() / 1000).unwrap_or(0);
    // 真流式：gzip/tar 整段在 spawn_blocking 里跑（不占 tokio worker），写 duplex 的写端；
    // 读端经 `tokio_util::io::ReaderStream` 变成 Stream 交给 `Body::from_stream`。
    // 响应头先发（与 Go transfer.go:387-448「先 WriteHeader(200) 再流」一致）：
    // 打包中途失败 = 200 + 半截流，不再是 500。
    let (rd, wr) = tokio::io::duplex(EXPORT_DUPLEX_BYTES);
    tokio::task::spawn_blocking(move || {
        if let Err(e) = write_package(SyncDuplexWriter(wr), &manifest_bytes, &entries, mtime) {
            tracing::warn!("[whorl] export: 打包中断（响应已是 200 + 半截流）: {e}");
        }
        // wr 在这里 drop → 读端 EOF。
    });
    let mut headers = HeaderMap::new();
    header_insert(&mut headers, "content-type", "application/gzip");
    let filename = format!(
        "attachment; filename=\"{}-{}.tar.gz\"",
        crate::archive::sanitize_profile_name(&win.id),
        Local::now().format("%Y%m%d-%H%M%S")
    );
    header_insert(&mut headers, "content-disposition", &filename);
    header_insert(&mut headers, "x-whorl-types", &types_joined);
    header_insert(&mut headers, "x-whorl-skipped", &skipped_joined);
    header_insert(&mut headers, "x-whorl-files", &files.to_string());
    header_insert(&mut headers, "x-whorl-dirs", &dirs.to_string());
    header_insert(&mut headers, "x-whorl-bytes", &total_bytes.to_string());
    header_insert(
        &mut headers,
        "x-whorl-symlinks-skipped",
        &link_skipped.to_string(),
    );
    header_insert(&mut headers, "x-whorl-profile-data", profile_data);
    header_insert(
        &mut headers,
        "x-whorl-has-browser-data",
        if has_data { "true" } else { "false" },
    );
    header_insert(&mut headers, "x-whorl-note", note);
    let _ = unsafe_count;
    (
        StatusCode::OK,
        headers,
        Body::from_stream(tokio_util::io::ReaderStream::with_capacity(
            rd,
            EXPORT_CHUNK_BYTES,
        )),
    )
        .into_response()
}

/// 导出包的实际打包：manifest.json 打头，随后按 `entries` 顺序写目录头与文件体（逐字沿用
/// 旧实现的头部字段与顺序），gzip 收尾。写 `sink` —— 现在是 duplex 的写端，不再是 `Vec<u8>`。
fn write_package<W: Write>(
    sink: W,
    manifest_bytes: &[u8],
    entries: &[TransferEntry],
    mtime: u64,
) -> std::io::Result<()> {
    let mut gz = GzEncoder::new(sink, Compression::default());
    {
        let mut tw = Builder::new(&mut gz);
        let mut h = Header::new_gnu();
        h.set_entry_type(EntryType::Regular);
        h.set_size(manifest_bytes.len() as u64);
        h.set_mode(0o600);
        h.set_mtime(mtime);
        h.set_path("manifest.json")?;
        h.set_cksum();
        tw.append(&h, manifest_bytes)?;
        for e in entries {
            if e.is_dir {
                let mut name = if e.rel.is_empty() {
                    e.type_name.to_string()
                } else {
                    format!("{}/{}", e.type_name, e.rel)
                };
                if !name.ends_with('/') {
                    name.push('/');
                }
                let mut h = Header::new_gnu();
                h.set_entry_type(EntryType::Directory);
                h.set_size(0);
                h.set_mode(0o700);
                h.set_mtime(mtime);
                h.set_path(&name)?;
                h.set_cksum();
                tw.append(&h, std::io::empty())?;
                continue;
            }
            if !e.is_file {
                continue;
            }
            let Ok(file) = File::open(&e.abs) else {
                continue;
            };
            let mut h = Header::new_gnu();
            h.set_entry_type(EntryType::Regular);
            h.set_size(e.size);
            h.set_mode(0o600);
            h.set_mtime(mtime);
            h.set_path(format!("{}/{}", e.type_name, e.rel))?;
            h.set_cksum();
            tw.append(&h, std::io::Read::take(file, e.size))?;
        }
        tw.finish()?;
    }
    gz.finish()?;
    Ok(())
}

/// duplex 写端的同步 `std::io::Write` 桥：只在 `spawn_blocking` 里用。
///
/// `tokio_util::io::SyncIoBridge` 要 `io-util` feature（会额外拉 `tokio/rt`），这里用
/// `Handle::block_on` 等价自实现；duplex 是纯内存通道，不碰 reactor，在 current-thread
/// runtime 的测试里也不会死锁。
struct SyncDuplexWriter(tokio::io::DuplexStream);

impl Write for SyncDuplexWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        tokio::runtime::Handle::current()
            .block_on(tokio::io::AsyncWriteExt::write(&mut self.0, buf))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        tokio::runtime::Handle::current().block_on(tokio::io::AsyncWriteExt::flush(&mut self.0))
    }
}

/// duplex 读端的同步 `std::io::Read` 桥：只在 `spawn_blocking` 里用（解包线程）。
struct SyncDuplexReader(tokio::io::DuplexStream);

impl Read for SyncDuplexReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        tokio::runtime::Handle::current().block_on(tokio::io::AsyncReadExt::read(&mut self.0, buf))
    }
}

/// Go `path.Clean` 的 tar 条目名归一：去重复斜杠、`.`、可消的 `..`。
fn clean_tar_name(raw: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => match parts.last() {
                Some(last) if *last != ".." => {
                    parts.pop();
                }
                _ => parts.push(".."),
            },
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn safe_profile_rel(rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') {
        return None;
    }
    let mut out = PathBuf::new();
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        if seg.contains(':') || seg.contains('\0') {
            return None;
        }
        out.push(seg);
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 条目相对路径必须落在该 `TransferType.paths` 白名单内（文件精确匹配或位于白名单子树内，
/// 目录额外允许作为白名单祖先目录出现）。
fn path_allowed_for_type(tt: &TransferType, rel: &str, is_dir: bool) -> bool {
    tt.paths.iter().any(|p| {
        rel == *p
            || rel.starts_with(&format!("{p}/"))
            || (is_dir && p.starts_with(&format!("{rel}/")))
    })
}

/// 限制累计读取字节数的 `Read` 包装器；超限置 `exceeded` 并立即报错，防 gzip 解压炸弹。
struct LimitedRead<R> {
    inner: R,
    max: u64,
    read: u64,
    exceeded: Arc<AtomicBool>,
}

impl<R: Read> Read for LimitedRead<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        let next = self.read.saturating_add(n as u64);
        if next > self.max {
            self.exceeded.store(true, Ordering::Relaxed);
            return Err(io::Error::other("decompressed stream limit exceeded"));
        }
        self.read = next;
        Ok(n)
    }
}

fn decompressed_limit_err(max_decompressed: u64) -> AppError {
    AppError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        codes::TOO_LARGE,
        format!("解压总字节超过 {max_decompressed} 字节"),
    )
}

fn too_many() -> AppError {
    AppError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        codes::TOO_MANY_ENTRIES,
        format!("tar 条目超过 {MAX_ENTRIES} 条"),
    )
}

/// `POST /windows/{id}/import`：接收 raw application/gzip 或 `{"path":"..."}`；按开关过滤并安全解包。
pub async fn import_window(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(win) = app.store.get_window(&id) else {
        return AppError::not_found(format!("窗口不存在: {id}")).into_response();
    };
    if runtime_is_alive(&app, &id) {
        return AppError::new(
            StatusCode::CONFLICT,
            codes::ALREADY_RUNNING,
            "运行中不能导入数据，请先关闭环境再导入",
        )
        .into_response();
    }
    let profile_dir = profile_dir_of(&app, &win.id);
    if let Err(e) = fs::create_dir_all(&profile_dir) {
        return fs_err(format!("建 profile 目录失败: {e}")).into_response();
    }
    // 真流式：body 逐帧消费（不再整块进内存）。`http_body_util::Limited` 与
    // `axum::body::to_bytes` 用的是同一个限长器 —— 512 MiB 上限与超限文案
    // （"length limit exceeded"）一字不差。
    let mut limited = http_body_util::Limited::new(req.into_body(), MAX_IMPORT_BYTES);
    let mut head: Vec<u8> = Vec::new();
    let mut body_err: Option<String> = None;
    // 阶段 1：凑够 2 字节判 gzip 魔数（或 body 结束）。
    while head.len() < 2 {
        match limited.frame().await {
            None => break,
            Some(Ok(frame)) => {
                if let Ok(bytes) = frame.into_data() {
                    head.extend_from_slice(&bytes);
                }
            }
            Some(Err(e)) => {
                body_err = Some(e.to_string());
                break;
            }
        }
    }
    if let Some(e) = body_err {
        return AppError::bad_request(format!("读 body 失败: {e}")).into_response();
    }
    let is_gzip = head.len() >= 2 && head[0] == 0x1f && head[1] == 0x8b;
    let win_for_extract = win.clone();
    let pdir = profile_dir.clone();
    let extracted = if is_gzip {
        // 阶段 2a：gzip 流 → duplex → 解包线程（`extract_package` 的签名与内部逻辑不动）。
        let (rd, wr) = tokio::io::duplex(IMPORT_DUPLEX_BYTES);
        let slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let pump_slot = Arc::clone(&slot);
        let pump = tokio::spawn(async move {
            let mut sink = Some(wr);
            if let Some(w) = sink.as_mut()
                && w.write_all(&head).await.is_err()
            {
                sink = None;
            }
            while let Some(frame) = limited.frame().await {
                match frame {
                    Ok(f) => {
                        let Ok(bytes) = f.into_data() else { continue };
                        if let Some(w) = sink.as_mut()
                            && w.write_all(&bytes).await.is_err()
                        {
                            // 解包侧已收尾（读端被 drop）：继续把 body 读完，
                            // 保住 512 MiB 上限仍报 400 的语义。
                            sink = None;
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = pump_slot.lock() {
                            *g = Some(e.to_string());
                        }
                        break;
                    }
                }
            }
            // sink 在这里 drop → 解包侧 EOF。
        });
        let joined = tokio::task::spawn_blocking(move || {
            extract_package(Box::new(SyncDuplexReader(rd)), &pdir, &win_for_extract)
        })
        .await;
        let _ = pump.await;
        if let Some(e) = slot.lock().ok().and_then(|mut g| g.take()) {
            return AppError::bad_request(format!("读 body 失败: {e}")).into_response();
        }
        joined
    } else {
        // 阶段 2b：非 gzip → 最多攒 1 MiB 解析 {"path":"..."}；剩余字节照样读完，
        // 保证超限仍报 400（与旧的整块读口径一致）。
        let mut buf = head;
        loop {
            match limited.frame().await {
                None => break,
                Some(Ok(frame)) => {
                    if let Ok(bytes) = frame.into_data()
                        && buf.len() < (1 << 20)
                    {
                        let take = (1 << 20) - buf.len();
                        buf.extend_from_slice(&bytes[..bytes.len().min(take)]);
                    }
                }
                Some(Err(e)) => {
                    body_err = Some(e.to_string());
                    break;
                }
            }
        }
        if let Some(e) = body_err {
            return AppError::bad_request(format!("读 body 失败: {e}")).into_response();
        }
        let mut v = match parse_first_value(&buf) {
            Ok(v) => v,
            Err(_) => {
                return AppError::bad_request(
                    "需要 application/gzip 原始 body 或 JSON {\"path\":\"<tar.gz 绝对路径>\"}",
                )
                .into_response();
            }
        };
        whorl_model::canonicalize_keys(&mut v, &["path"]);
        let path = v
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if path.is_empty() {
            return AppError::bad_request(
                "需要 application/gzip 原始 body 或 JSON {\"path\":\"<tar.gz 绝对路径>\"}",
            )
            .into_response();
        }
        let source: Box<dyn Read + Send> = match File::open(&path) {
            Ok(f) => Box::new(f),
            Err(e) => {
                return AppError::bad_request(format!("打开导入包失败: {e}")).into_response();
            }
        };
        tokio::task::spawn_blocking(move || extract_package(source, &pdir, &win_for_extract)).await
    };
    match extracted {
        Ok(Ok(out)) => ok(&Value::Object(out)),
        Ok(Err(e)) => e.into_response(),
        Err(e) => fs_err(format!("解包任务失败: {e}")).into_response(),
    }
}

/// 同步解包：gunzip → tar 逐条目按窗口开关过滤、路径逃逸与白名单拦截、限额后写到 `profile_dir` 下。
fn extract_package(
    source: Box<dyn Read + Send>,
    profile_dir: &Path,
    win: &Window,
) -> Result<Map<String, Value>, AppError> {
    extract_package_with_limit(source, profile_dir, win, MAX_DECOMPRESSED_BYTES)
}

fn extract_package_with_limit(
    source: Box<dyn Read + Send>,
    profile_dir: &Path,
    win: &Window,
    max_decompressed: u64,
) -> Result<Map<String, Value>, AppError> {
    let exceeded = Arc::new(AtomicBool::new(false));
    let gz = GzDecoder::new(source);
    let limited = LimitedRead {
        inner: gz,
        max: max_decompressed,
        read: 0,
        exceeded: Arc::clone(&exceeded),
    };
    let mut ar = tar::Archive::new(limited);
    let mut files = 0i64;
    let mut skipped = 0i64;
    let mut traversal = 0i64;
    let mut bytes_total = 0u64;
    let mut types: BTreeMap<String, i64> = BTreeMap::new();
    let mut skipped_types: Vec<String> = Vec::new();
    let mut skipped_set: HashSet<String> = HashSet::new();
    let mut entries_count = 0usize;
    let mut normalized_seen = false;
    let mut iter = match ar.entries() {
        Ok(it) => it,
        Err(e) => {
            if exceeded.load(Ordering::Relaxed) {
                return Err(decompressed_limit_err(max_decompressed));
            }
            return Err(AppError::bad_request(format!("不是合法的 gzip 流: {e}")));
        }
    };
    for entry_res in &mut iter {
        let entry = match entry_res {
            Ok(e) => {
                normalized_seen = true;
                e
            }
            Err(e) => {
                if exceeded.load(Ordering::Relaxed) {
                    return Err(decompressed_limit_err(max_decompressed));
                }
                if !normalized_seen {
                    return Err(AppError::bad_request(format!("不是合法的 gzip 流: {e}")));
                }
                return Err(AppError::new(
                    StatusCode::BAD_REQUEST,
                    codes::BAD_TAR,
                    format!("解析 tar 失败: {e}"),
                ));
            }
        };
        entries_count += 1;
        if entries_count > MAX_ENTRIES {
            return Err(too_many());
        }
        let raw_name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let unprefixed = raw_name.strip_prefix("./").unwrap_or(&raw_name);
        let unprefixed = unprefixed.strip_prefix('/').unwrap_or(unprefixed);
        let name = clean_tar_name(unprefixed);
        if name.is_empty() || name == "." || name == ".." || name.starts_with("../") {
            skipped += 1;
            traversal += 1;
            continue;
        }
        let (first, rel) = match name.split_once('/') {
            Some((a, b)) => (a, b),
            None => (name.as_str(), ""),
        };
        let Some(tt) = transfer_type(first) else {
            skipped += 1;
            continue;
        };
        if !(tt.enabled)(win) {
            skipped += 1;
            if skipped_set.insert(tt.name.to_string()) {
                skipped_types.push(tt.name.to_string());
            }
            continue;
        }
        if rel.is_empty() {
            continue;
        }
        let Some(safe_rel) = safe_profile_rel(rel) else {
            skipped += 1;
            traversal += 1;
            continue;
        };
        let abs = profile_dir.join(safe_rel);
        if !abs.starts_with(profile_dir) {
            skipped += 1;
            traversal += 1;
            continue;
        }
        let etype = entry.header().entry_type();
        let is_dir = etype.is_dir();
        if !is_dir && etype != EntryType::Continuous && !etype.is_file() {
            skipped += 1;
            continue;
        }
        if !path_allowed_for_type(tt, rel, is_dir) {
            skipped += 1;
            traversal += 1;
            continue;
        }
        if is_dir {
            if let Err(e) = fs::create_dir_all(&abs) {
                return Err(fs_err(format!("建目录失败: {e}")));
            }
        } else {
            let size = entry.header().size().unwrap_or(0);
            if size > MAX_SINGLE_FILE {
                skipped += 1;
                continue;
            }
            if bytes_total.saturating_add(size) > MAX_TOTAL_EXTRACT {
                return Err(AppError::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    codes::TOO_LARGE,
                    format!("解包总量超过 {MAX_TOTAL_EXTRACT} 字节"),
                ));
            }
            if let Some(parent) = abs.parent()
                && let Err(e) = fs::create_dir_all(parent)
            {
                return Err(fs_err(format!("建目录失败: {e}")));
            }
            let mut f = match OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&abs)
            {
                Ok(f) => f,
                Err(e) => return Err(fs_err(format!("写文件失败: {e}"))),
            };
            let copied = match std::io::copy(&mut entry.take(size), &mut f) {
                Ok(n) => n,
                Err(e) => {
                    if exceeded.load(Ordering::Relaxed) {
                        return Err(decompressed_limit_err(max_decompressed));
                    }
                    return Err(fs_err(format!("写文件失败: {e}")));
                }
            };
            if let Err(e) = f.flush() {
                return Err(fs_err(format!("关闭文件失败: {e}")));
            }
            files += 1;
            bytes_total += copied;
            *types.entry(tt.name.to_string()).or_insert(0) += 1;
        }
    }
    let mut out = Map::new();
    out.insert("ok".into(), json!(true));
    out.insert("types".into(), json!(types));
    out.insert("files".into(), json!(files));
    out.insert("skipped".into(), json!(skipped));
    out.insert("skippedTypes".into(), json!(skipped_types));
    out.insert("bytes".into(), json!(bytes_total));
    if traversal > 0 {
        out.insert("traversalBlocked".into(), json!(traversal));
    }
    Ok(out)
}

// ---- updates ----

const CLIENT_VERSION: &str = "0.1.0";

fn leading_int(s: &str) -> i64 {
    let end = s.bytes().take_while(u8::is_ascii_digit).count();
    s[..end].parse::<i64>().unwrap_or(0)
}

fn compare_version(a: &str, b: &str) -> i32 {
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
    let root = app.home().join("kernel");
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
    if whorl_kernel::detect_flavor_from_path(Path::new(&app.kernel_path))
        == whorl_kernel::KernelFlavor::MiniBlink
    {
        // MiniBlink 是 DLL，没有 `--version`；版本以 SDK 文件版本常量标识。
        v = whorl_miniblink::MINIBLINK_VERSION.to_string();
    } else if let Some(parsed) = query_kernel_version(app.kernel_path.clone()).await {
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
    let root = app.home().join("kernel");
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
    if !kernel_path.is_empty()
        && let Some(parent) = Path::new(kernel_path).parent().and_then(Path::file_name)
        && let Some(e) = whorl_kernel::lookup_dir(&parent.to_string_lossy())
    {
        return e;
    }
    whorl_kernel::lookup(current_version).unwrap_or_else(|| whorl_kernel::Entry {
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
    let current = current_kernel_version(&app).await;
    let path = app.kernel_path.clone();
    let size_bytes = fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(0);
    let entry = entry_for_kernel_path(&path, &current);
    let mut installed_at = fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .map(|t| {
            chrono::DateTime::<Local>::from(t)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default();
    if !entry.published_at.is_empty() {
        installed_at = entry.published_at.clone();
    }
    let mut rows = Vec::new();
    let flavor = whorl_kernel::detect_flavor_from_path(Path::new(&path));
    let is_mb = flavor == whorl_kernel::KernelFlavor::MiniBlink;
    let current_type = if is_mb { "miniblink" } else { "chrome" };
    rows.push(json!({
        "id": "k1", "version": current, "type": current_type, "coreType": current_type,
        "size": go_number(size_bytes as f64 / (1024.0 * 1024.0)), "sizeBytes": size_bytes,
        "installed": true, "available": false, "status": "installed",
        "publishedAt": installed_at,
        "minMajor": if is_mb { 0 } else { whorl_kernel::KERNEL_MAJOR_CURRENT },
        "minKernelMajor": if is_mb { 0 } else { whorl_kernel::KERNEL_MAJOR_CURRENT },
        "path": path, "downloadUrl": "", "sha256": entry.sha256,
        "downloadReady": entry_downloadable(&entry),
    }));
    let dirs = installed_dirs(&app);
    let root = app.home().join("kernel");
    for (idx, e) in whorl_kernel::entries().into_iter().enumerate() {
        let ready = entry_downloadable(&e);
        let installed = dirs.contains(&e.dir_name) || e.version == current;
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
    let path = app.kernel_path.clone();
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

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct KernelDownloadInput {
    version: String,
    force: bool,
}

const KERNEL_DOWNLOAD_KEYS: &[&str] = &["version", "force"];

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
    let Some(entry) = whorl_kernel::lookup(&version) else {
        return AppError::not_found(format!(
            "版本 {version} 不在内置清单里（可下载版本见 GET /kernel/versions 的 available:true 行）"
        ))
        .into_response();
    };
    let Some((job, created)) = crate::kernel_jobs::start_download(&app, &version, input.force)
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

// ---- proxies：批量导入 / 检测 ----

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
    let mut added = Vec::new();
    for p in parsed {
        if let Ok(saved) = app.store.add_proxy(p) {
            added.push(saved);
        }
    }
    let views = new_proxy_views(&added);
    ok(&json!({
        "imported": views, "count": added.len(), "failed": failed, "failedN": failed.len(),
    }))
}

/// `POST /proxies/{id}/check`：连通性/出口检测 → 写回代理 → 按出口时区对齐绑定窗口。
pub async fn check_proxy(State(app): State<SharedApp>, req: Request) -> Response {
    let id = path_segment(req.uri().path(), 1);
    let Some(mut p) = app.store.get_proxy(&id) else {
        return AppError::not_found(format!("代理不存在: {id}")).into_response();
    };
    let res: CheckResult = match tokio::time::timeout(Duration::from_secs(40), check(&p)).await {
        Ok(r) => r,
        Err(_) => CheckResult {
            error: "操作超时".to_string(),
            ..CheckResult::default()
        },
    };
    apply_result(&mut p, &res);
    let _ = app.store.put_proxy(p.clone());
    if !res.ok {
        return ok(&json!({
            "ok": false, "error": res.error, "latencyMs": res.latency_ms,
            "proxy": new_proxy_view(&p),
        }));
    }
    let realigned = realign_windows_of_proxy(&app, &p);
    ok(&json!({
        "ok": true, "result": res, "proxy": new_proxy_view(&p), "realigned": realigned,
    }))
}

fn realign_windows_of_proxy(app: &App, p: &Proxy) -> Vec<Value> {
    let mut out = Vec::new();
    for w in app.store.list_windows() {
        if w.proxy_id != p.id {
            continue;
        }
        let mut align: crate::model_ext::AlignResult = crate::model_ext::AlignResult::default();
        let Ok((Some(after), true)) = app.store.patch_window(&w.id, |x| {
            align = crate::model_ext::align(x, Some(p));
        }) else {
            continue;
        };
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

/// `POST /windows/arrange`：探测每个存活环境的 Browser window bounds，统一算网格，
/// 逐个 `setWindowBounds` 并读回。参数错误 400 `invalid`；没有可排窗口 200 `ok:false`。
pub async fn arrange_windows(State(app): State<SharedApp>, req: Request) -> Response {
    let input: ArrangeRequest = match read_struct(req, ARRANGE_KEYS).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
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
    let mut applied: Vec<Value> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut live_windows = 0usize;
    let mut zero_cdp_windows = 0usize;
    let mut zero_cdp_ids: Vec<String> = Vec::new();
    let mut cols = 0i64;
    let mut rows = 0i64;
    // 整体 20s（Go `arrangeTotalTimeout` + `context.WithTimeout(r.Context(), 20s)`）：
    // 逐操作 8s 只是单步上限，N 个窗口最坏 N×(8+8+8+8)s。超时按 Go 语义返回已收集的
    // 部分结果（仍 200）；被丢弃的 future 里挂着的 CDP 连接由 `Client` 的 Drop 关闭。
    let timed_out = tokio::time::timeout(Duration::from_secs(20), async {
        let mut cands: Vec<Window> = Vec::new();
        if input.window_ids.is_empty() {
            for w in app.store.list_windows() {
                if crate::runtime::live_session(&app, &w.id).await.is_some() {
                    cands.push(w);
                }
            }
        } else {
            for id in &input.window_ids {
                let Some(w) = app.store.get_window(id) else {
                    skipped.push(arrange_skip(id, "", "not_found"));
                    continue;
                };
                if crate::runtime::live_session(&app, id).await.is_none() {
                    skipped.push(arrange_skip(id, &w.name, "not_running"));
                    continue;
                }
                cands.push(w);
            }
        }
        let mut ready: Vec<ReadyWindow> = Vec::new();
        let mut os_ready: Vec<ReadyOsWindow> = Vec::new();
        let mut seen: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
        let mut seen_os: HashSet<u64> = HashSet::new();
        for w in &cands {
            let live = crate::runtime::live_session(&app, &w.id).await;
            if let Some(s) = &live {
                live_windows += 1;
                if s.port == 0 {
                    // 零 CDP 回退：按内核 pid 查找真实可见 OS 顶层窗口；找到则纳入统一网格，
                    // 找不到（fake pid / 无头 / 无 DISPLAY）仍按原逻辑计入 zero_cdp_windows。
                    let mut found = Vec::new();
                    if s.pid > 0 {
                        let pid = s.pid;
                        let listed = tokio::task::spawn_blocking(move || {
                            whorl_proc::window::find_top_level_windows_for_pid(pid)
                        })
                        .await;
                        match listed {
                            Ok(Ok(list)) => {
                                for info in list {
                                    if seen_os.insert(info.handle) {
                                        found.push(info);
                                    }
                                }
                            }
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
                    if !found.is_empty() {
                        for info in found {
                            os_ready.push(ReadyOsWindow {
                                win: w.clone(),
                                info,
                            });
                        }
                        continue;
                    }
                    zero_cdp_windows += 1;
                    zero_cdp_ids.push(w.id.clone());
                    skipped.push(arrange_skip(
                        &w.id,
                        &w.name,
                        &crate::runtime::cdp_unavailable_message("窗口排列"),
                    ));
                    continue;
                }
            }
            let port = live.as_ref().map(|s| s.port);
            let client = match arrange_connect(&app, &w.id, port).await {
                Ok(c) => c,
                Err(e) => {
                    skipped.push(arrange_skip(&w.id, &w.name, &format!("no_cdp: {e}")));
                    continue;
                }
            };
            let _guard = whorl_launcher::targetlock::target_lock(&w.id).await;
            let target =
                match tokio::time::timeout(Duration::from_secs(8), client.first_page()).await {
                    Ok(Ok(t)) => t,
                    Ok(Err(e)) => {
                        client.close();
                        skipped.push(arrange_skip(
                            &w.id,
                            &w.name,
                            &format!("no_cdp: 没有 page target: {e}"),
                        ));
                        continue;
                    }
                    Err(_) => {
                        client.close();
                        skipped.push(arrange_skip(
                            &w.id,
                            &w.name,
                            "no_cdp: 没有 page target: 操作超时",
                        ));
                        continue;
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
                    skipped.push(arrange_skip(&w.id, &w.name, &reason));
                    continue;
                }
                Err(_) => {
                    client.close();
                    skipped.push(arrange_skip(&w.id, &w.name, "get_window_failed: 操作超时"));
                    continue;
                }
            };
            drop(_guard);
            let (cdp_window_id, _, _, _, _, state) = cdp_window_info(&info);
            if let Some(prev) = seen.get(&cdp_window_id) {
                client.close();
                skipped.push(arrange_skip(
                    &w.id,
                    &w.name,
                    &format!("duplicate_window: 与 {prev} 共用 CDP windowId {cdp_window_id}"),
                ));
                continue;
            }
            seen.insert(cdp_window_id, w.id.clone());
            ready.push(ReadyWindow {
                win: w.clone(),
                client,
                target_id: target.target_id,
                cdp_window_id,
                state,
            });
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
            for (rw, cell) in ready.iter().zip(cells.iter()) {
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
                applied.push(Value::Object(item));
            }
            for (rw, cell) in os_ready.iter().zip(cells.iter().skip(ready.len())) {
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
                let set_res = tokio::task::spawn_blocking(move || {
                    whorl_proc::window::set_window_bounds(handle, target)
                })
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
                applied.push(Value::Object(item));
            }
            for rw in &ready {
                rw.client.close();
            }
        }
    })
    .await
    .is_err();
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
    let probed_ok = res.checked && res.error.is_empty();
    if probed_ok && let Some(mut p) = px.clone() {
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
        let _ = app.store.put_proxy(p);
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
            align_note = ar.note;
        }) {
            Ok((Some(updated), true)) => current_win = updated,
            Ok(_) => return AppError::not_found(format!("窗口不存在: {id}")).into_response(),
            Err(e) => return store_err(e).into_response(),
        }
    }
    let exit_tz = res.exit_timezone.trim();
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
