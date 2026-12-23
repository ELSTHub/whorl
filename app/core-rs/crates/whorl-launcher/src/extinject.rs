//! 注入扩展写入/探活（Go `extinject.go`）。
//! 写扩展复用 `whorl-inject` 的原子写；目录级跨进程锁用 `whorl-proc::DirLock`。

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use whorl_cdp::{Client, applied_probe_js, error_text, marker_hint_of};

/// `WriteInjectExtension(profileDir, script)`：加目录锁后写 manifest.json + inject.js。
pub fn write_inject_extension(profile_dir: &str, script: &str) -> Result<String, String> {
    if profile_dir.is_empty() || script.is_empty() {
        return Err("扩展注入: profile 目录或脚本为空".to_string());
    }
    let dir = std::path::Path::new(profile_dir).join(crate::DIR_INJECT_EXT);
    std::fs::create_dir_all(&dir).map_err(|e| format!("扩展注入: 建目录失败: {e}"))?;
    let lock = match whorl_proc::DirLock::acquire(&dir) {
        Ok(l) => Some(l),
        Err(e) => {
            tracing::warn!(target: "inject", error = %e, "[inject] 扩展目录加锁失败（继续写，rename 仍原子）");
            None
        }
    };
    let out = whorl_inject::write_inject_extension(profile_dir, script).map_err(|e| e.to_string());
    drop(lock);
    out
}

/// `RemoveInjectExtension(profileDir)`。
pub fn remove_inject_extension(profile_dir: &str) -> Result<(), String> {
    whorl_inject::remove_inject_extension(profile_dir).map_err(|e| e.to_string())
}

/// `injectExtReady(dir)`（轻量残骸检查）。
#[must_use]
pub fn inject_ext_ready(dir: &str) -> bool {
    whorl_inject::inject_ext_ready(dir)
}

static SCRUB_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 删除 Chromium profile 里本注入扩展留下的路径/锁文件/扩展记录（best-effort）。
///
/// 只处理 `<profile>/whorl-inject-ext.lock`、`Default/Secure Preferences` 和
/// `Default/Preferences` 的 `extensions.settings` 中确属本扩展的条目
/// （`path` 以 `whorl-inject-ext` 结尾、等于 profile 内扩展目录，或 `manifest.name ==
/// "WhorlInject"`）。其它扩展与其它偏好原样保留；JSON 解析失败时整份文件不动。
/// 若 `Secure Preferences` 的受保护 macs 因删除本扩展条目而变化，同时删除已失效的
/// `protection.super_mac` / `protection.super_encrypted_hash`（无法在无 Chromium
/// 种子的情况下重算），避免残留旧摘要被 Chromium 判成篡改；它们会在下次加载/写回时
/// 由 Chromium 重新生成。详见 [`scrub_prefs_file`] 内的说明。
/// 不删除 `<profile>/whorl-inject-ext` 目录本身（可能仍被运行中的内核使用）。
pub fn scrub_extension_traces(profile_dir: &str) {
    if profile_dir.is_empty() {
        return;
    }
    let root = Path::new(profile_dir);
    let ext_dir = crate::paths::join(&[profile_dir, crate::DIR_INJECT_EXT]);
    let ext_norm = normalize_pref_path(&ext_dir);
    let lock = PathBuf::from(format!("{ext_dir}.lock"));
    if let Err(e) = std::fs::remove_file(&lock)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(target: "inject", "[inject] 清理扩展锁文件失败 {}: {e}", lock.display());
    }
    for (rel, scrub_macs) in [
        ("Default/Secure Preferences", true),
        ("Default/Preferences", false),
    ] {
        scrub_prefs_file(&root.join(rel), &ext_norm, scrub_macs);
    }
}

/// 浏览器已退出后调用：先 [`scrub_extension_traces`]，再删 `<profile>/whorl-inject-ext`。
/// best-effort，不返回错误；只应在确认该 profile 的内核进程已经退出后调用。
pub fn cleanup_after_close(profile_dir: &str) {
    if profile_dir.is_empty() {
        return;
    }
    scrub_extension_traces(profile_dir);
    let dir = Path::new(profile_dir).join(crate::DIR_INJECT_EXT);
    if let Err(e) = std::fs::remove_dir_all(&dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(target: "inject", "[inject] 清理扩展目录失败 {}: {e}", dir.display());
    }
}

/// 启动时清理陈旧残留：仅当 profile 里存在本扩展的目录、锁文件或偏好条目，且
/// `runtime.json` 里没有任何 `user_data_dir` 等于该 profile 的存活 pid 记录时，
/// 才调用 [`cleanup_after_close`]。返回是否执行了清理。
///
/// 调用方必须已确认没有复用/接管该 profile 的现有实例并持有 profile 锁（见
/// `Manager::open` 的 `profile_guard`）；存活记录检查是跨进程/其它窗口的兜底。
/// runtime.json 缺失或解析失败时沿用 [`crate::runtime::list_runtime`] 的空表回落。
pub(crate) fn cleanup_stale_traces_if_no_live(home: &str, profile_dir: &str) -> bool {
    if home.is_empty() || profile_dir.is_empty() {
        return false;
    }
    let live = crate::runtime::list_runtime(home)
        .into_iter()
        .any(|rec| rec.user_data_dir == profile_dir && crate::runtime::pid_alive(rec.pid));
    if live {
        return false;
    }
    if !has_stale_extension_traces(profile_dir) {
        return false;
    }
    cleanup_after_close(profile_dir);
    true
}

fn has_stale_extension_traces(profile_dir: &str) -> bool {
    let root = Path::new(profile_dir);
    let ext_dir = crate::paths::join(&[profile_dir, crate::DIR_INJECT_EXT]);
    let lock = PathBuf::from(format!("{ext_dir}.lock"));
    if std::fs::symlink_metadata(&ext_dir).is_ok() || std::fs::symlink_metadata(&lock).is_ok() {
        return true;
    }
    let ext_norm = normalize_pref_path(&ext_dir);
    ["Default/Secure Preferences", "Default/Preferences"]
        .iter()
        .any(|rel| prefs_have_our_extension(&root.join(rel), &ext_norm))
}

fn prefs_have_our_extension(path: &Path, ext_norm: &str) -> bool {
    let Ok(raw) = std::fs::read(path) else {
        return false;
    };
    let Ok(doc) = serde_json::from_slice::<Value>(&raw) else {
        return false;
    };
    doc.get("extensions")
        .and_then(|ext| ext.get("settings"))
        .and_then(Value::as_object)
        .is_some_and(|settings| {
            settings
                .values()
                .any(|entry| is_our_extension_entry(entry, ext_norm))
        })
}

fn normalize_pref_path(path: &str) -> String {
    let s = path.replace('\\', "/");
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() && s.starts_with('/') {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn pref_path_is_ext(path: &str, ext_norm: &str) -> bool {
    let norm = normalize_pref_path(path);
    let same = if cfg!(windows) {
        norm.eq_ignore_ascii_case(ext_norm)
    } else {
        norm == ext_norm
    };
    if same {
        return true;
    }
    norm.rsplit('/').next().is_some_and(|last| {
        if cfg!(windows) {
            last.eq_ignore_ascii_case(crate::DIR_INJECT_EXT)
        } else {
            last == crate::DIR_INJECT_EXT
        }
    })
}

fn is_our_extension_entry(entry: &Value, ext_norm: &str) -> bool {
    let Some(obj) = entry.as_object() else {
        return false;
    };
    if obj
        .get("manifest")
        .and_then(|m| m.get("name"))
        .and_then(Value::as_str)
        == Some("WhorlInject")
    {
        return true;
    }
    obj.get("path")
        .and_then(Value::as_str)
        .is_some_and(|p| pref_path_is_ext(p, ext_norm))
}

fn scrub_prefs_file(path: &Path, ext_norm: &str, scrub_macs: bool) {
    let Ok(raw) = std::fs::read(path) else {
        return;
    };
    let Ok(mut doc) = serde_json::from_slice::<Value>(&raw) else {
        return; // 半截文件/非 JSON：不碰
    };
    let Some(root) = doc.as_object_mut() else {
        return;
    };
    let Some(settings) = root
        .get_mut("extensions")
        .and_then(Value::as_object_mut)
        .and_then(|ext| ext.get_mut("settings"))
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    let mut removed_ids: Vec<String> = Vec::new();
    settings.retain(|id, entry| {
        let ours = is_our_extension_entry(entry, ext_norm);
        if ours {
            removed_ids.push(id.clone());
        }
        !ours
    });
    if removed_ids.is_empty() {
        return;
    }
    // Secure Preferences 的 `protection.macs.extensions.settings` 以扩展 id 为键记录每条
    // 扩展偏好的 legacy HMAC；启用 encrypted pref hashing 的 Chromium（见
    // services/preferences/tracked/pref_hash_store_impl.cc）另在
    // `protection.macs.extensions.settings_encrypted_hash` 下以同一 id 记录加密哈希。
    // 这里只从两处删掉刚从 `extensions.settings` 移除的那些 id 的键；其它扩展（如
    // Chromium 自带 PDF Viewer）的 mac / 密文键与其它 `protection.macs`、`protection`
    // 字段原样保留。`Default/Preferences` 不参与 mac 清理，也不会凭空创建 protection。
    if scrub_macs {
        let mut macs_modified = false;
        if let Some(macs_settings) = root
            .get_mut("protection")
            .and_then(Value::as_object_mut)
            .and_then(|p| p.get_mut("macs"))
            .and_then(Value::as_object_mut)
            .and_then(|m| m.get_mut("extensions"))
            .and_then(Value::as_object_mut)
            .and_then(|e| e.get_mut("settings"))
            .and_then(Value::as_object_mut)
        {
            for id in &removed_ids {
                macs_modified |= macs_settings.remove(id).is_some();
            }
        }
        if let Some(enc_settings) = root
            .get_mut("protection")
            .and_then(Value::as_object_mut)
            .and_then(|p| p.get_mut("macs"))
            .and_then(Value::as_object_mut)
            .and_then(|m| m.get_mut("extensions"))
            .and_then(Value::as_object_mut)
            .and_then(|e| e.get_mut("settings_encrypted_hash"))
            .and_then(Value::as_object_mut)
        {
            for id in &removed_ids {
                macs_modified |= enc_settings.remove(id).is_some();
            }
        }
        // 为什么删 super 摘要是更安全的一侧：
        // Chromium 的 PrefHashStoreImpl 在事务开始时校验 `protection.super_mac`
        // （对 `protection.macs` 全体的 HMAC）和 `protection.super_encrypted_hash`
        // （只对 `protection.macs` 中 `*_encrypted_hash` 子树）。旧摘要覆盖的是删键前
        // 的集合，我们没有 Chromium 的 HMAC seed / OSCrypt 密钥，无法重算：
        //   * 留着旧 `super_mac`：校验必然失败；
        //   * 留着旧 `super_encrypted_hash`：若刚改动过密文子树则校验失败并置
        //     mismatch，没有逐项 authenticator 的受保护偏好会被标成
        //     UNTRUSTED_UNKNOWN_VALUE（Windows 默认强制组下可能触发整项重置）。
        // 删除这两项后 Chromium 视为“尚无 super 摘要”：`super_mac` 为空跳过校验，随后
        // `PrefHashFilter::FinalizeFilterOnLoad` 的 `StampSuperHmac()` 标记 dirty（加密
        // 校验路径在 encryptor 可用时会重算 super_encrypted_hash），下次序列化时按剩余的
        // `protection.macs` 重新生成。逐项的其它扩展 authenticator 未被动过，仍可独立通过
        // 校验；整个 `protection` 只在原本已有 mac 键被删除时才清理，不会凭空创建。
        // 残余风险：两次运行之间若某个受保护偏好没有任何逐项 authenticator、只剩对 super
        // 摘要的信任，它在这段窗口里也会按“未初始化”处理并被 Chromium 重新建档；这是
        // 无法重签摘要时的固有代价，比保留必然失配的旧摘要范围更小。
        if macs_modified
            && let Some(protection) = root.get_mut("protection").and_then(Value::as_object_mut)
        {
            protection.remove("super_mac");
            protection.remove("super_encrypted_hash");
        }
    }
    let Ok(out) = serde_json::to_vec(&doc) else {
        return;
    };
    if let Err(e) = write_json_atomic(path, &out) {
        tracing::debug!(target: "inject", "[inject] 回写扩展痕迹清理结果失败 {}: {e}", path.display());
    }
}

fn write_json_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let base = path.file_name().and_then(|n| n.to_str()).unwrap_or("prefs");
    let mut last_err: Option<std::io::Error> = None;
    for _ in 0..16 {
        let seq = SCRUB_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(
            ".{base}.{}.{}.tmp",
            std::process::id(),
            seq ^ (whorl_inject::rand_hex6().len() as u64 * 0x9e37)
        ));
        let mut f = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(e);
                continue;
            }
            Err(e) => return Err(e),
        };
        if let Err(e) = f.write_all(data).and_then(|_| f.sync_all()) {
            drop(f);
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        drop(f);
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        return Ok(());
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("temp name exhausted")))
}

/// 启动参数用的注入扩展版本号（Go `InjectExtensionVersion`）。
#[must_use]
pub fn inject_extension_version() -> String {
    serde_json::from_str::<Value>(whorl_inject::INJECT_EXT_MANIFEST)
        .ok()
        .and_then(|v| v.get("version").and_then(Value::as_str).map(str::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1.0".to_string())
}

async fn probe_once(c: &Client, url: &str, probe: &str, attempt: usize) -> bool {
    let u = format!("{}?probe={attempt}", url.trim_end_matches('/'));
    let tid = match tokio::time::timeout(Duration::from_millis(1800), c.create_target(&u)).await {
        Ok(Ok(t)) if !t.is_empty() => t,
        _ => return false,
    };
    let mut ok = false;
    if let Ok(Ok(sid)) = tokio::time::timeout(Duration::from_millis(1200), c.attach(&tid)).await {
        for _ in 0..8 {
            if let Ok(Ok(Value::Bool(true))) =
                tokio::time::timeout(Duration::from_millis(700), c.eval(&sid, probe)).await
            {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let _ = tokio::time::timeout(Duration::from_millis(600), c.close_target(&tid)).await;
    ok
}

/// `probeExtensionActive(c, script)`：每轮新开 target 读标记，总预算 8s。
pub async fn probe_extension_active(c: &Client, script: &str) -> bool {
    let Ok((url, stop)) = crate::selfcheck::start_probe_server().await else {
        return false;
    };
    let probe = applied_probe_js(&marker_hint_of(script));
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut attempt = 0usize;
    let mut found = false;
    loop {
        if Instant::now() >= deadline || c.is_closed() {
            break;
        }
        if probe_once(c, &url, &probe, attempt).await {
            found = true;
            break;
        }
        attempt += 1;
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    stop.stop();
    let _ = error_text;
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_manifest_and_script_and_is_idempotent() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_str().unwrap();
        let first = write_inject_extension(p, "window.__a=1").unwrap();
        assert!(inject_ext_ready(&first));
        let second = write_inject_extension(p, "window.__b=2").unwrap();
        assert_eq!(first, second);
        assert_eq!(
            std::fs::read_to_string(d.path().join("whorl-inject-ext/inject.js")).unwrap(),
            "window.__b=2"
        );
        assert_eq!(inject_extension_version(), "1.0");
        remove_inject_extension(p).unwrap();
        assert!(!inject_ext_ready(&first));
        assert!(write_inject_extension("", "x").is_err());
        assert!(write_inject_extension(p, "").is_err());
    }

    /// Go TestWriteInjectExtension：MV3 清单关键字段 + inject.js 原样写入 + ready。
    #[test]
    fn manifest_fields_and_verbatim_script() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_str().unwrap();
        let script = "window.__fpv1__={applied:true};/* 原样 */";
        let dir = write_inject_extension(p, script).unwrap();
        assert_eq!(
            std::path::Path::new(&dir),
            d.path().join(crate::DIR_INJECT_EXT),
            "扩展目录应在 profile 内: {dir}"
        );
        let man =
            std::fs::read_to_string(std::path::Path::new(&dir).join("manifest.json")).unwrap();
        let v: Value = serde_json::from_str(&man).expect("manifest 必须是合法 JSON");
        assert_eq!(v["manifest_version"], 3, "{man}");
        let cs = &v["content_scripts"][0];
        assert_eq!(cs["run_at"], "document_start", "{man}");
        assert_eq!(cs["world"], "MAIN", "{man}");
        assert_eq!(cs["all_frames"], true, "{man}");
        assert_eq!(cs["match_about_blank"], true, "{man}");
        assert_eq!(cs["js"][0], "inject.js", "{man}");
        let js = std::fs::read_to_string(std::path::Path::new(&dir).join("inject.js")).unwrap();
        assert_eq!(js, script, "inject.js 必须原样写入（不再包一层）");
        assert!(inject_ext_ready(&dir), "生成完的目录应判定为 ready");
    }

    /// Go TestInjectExtReadyRejectsBroken：残骸不会被判成可用。
    #[test]
    fn inject_ext_ready_rejects_broken() {
        assert!(!inject_ext_ready(""), "空路径不该 ready");
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_str().unwrap();
        assert!(!inject_ext_ready(p), "空目录不该 ready");
        // manifest 存在但 inject.js 缺失 → 不可用
        std::fs::write(
            d.path().join("manifest.json"),
            r#"{"manifest_version":3,"content_scripts":[{"matches":["<all_urls>"]}]}"#,
        )
        .unwrap();
        assert!(!inject_ext_ready(p), "缺 inject.js 不该 ready");
        // manifest 版本不对 → 不可用
        std::fs::write(d.path().join("manifest.json"), r#"{"manifest_version":2}"#).unwrap();
        std::fs::write(d.path().join("inject.js"), "1").unwrap();
        assert!(!inject_ext_ready(p), "MV2 不该 ready");
    }

    /// Go TestWriteInjectExtensionConcurrent：并发写同一 profile 不得产生半成品。
    #[test]
    fn write_inject_extension_concurrent() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_str().unwrap().to_string();
        const N: usize = 5;
        let scripts: Vec<String> = (0..N).map(|i| format!("/* writer {i} */\n")).collect();
        let handles: Vec<_> = scripts
            .clone()
            .into_iter()
            .map(|s| {
                let p = p.clone();
                std::thread::spawn(move || write_inject_extension(&p, &s))
            })
            .collect();
        let dirs: Vec<String> = handles
            .into_iter()
            .map(|h| h.join().expect("线程 panic").expect("并发写入者失败"))
            .collect();
        assert!(dirs.iter().all(|x| x == &dirs[0]), "{dirs:?}");
        let dir = d.path().join(crate::DIR_INJECT_EXT);
        assert!(
            inject_ext_ready(dir.to_str().unwrap()),
            "并发写完之后扩展目录必须仍然 ready（不能是残骸）"
        );
        for e in std::fs::read_dir(&dir).unwrap() {
            let name = e.unwrap().file_name().to_string_lossy().to_string();
            assert!(
                name == "manifest.json" || name == "inject.js",
                "目录里残留非扩展文件: {name}"
            );
        }
        let got = std::fs::read_to_string(dir.join("inject.js")).unwrap();
        assert!(
            scripts.contains(&got),
            "inject.js 不是任何一个写入者的完整内容（被写坏了）: {got:?}"
        );
    }

    /// Go TestWriteInjectExtensionConcurrentSameScript：高并发同脚本（固定 .tmp 名必炸的场景）。
    #[test]
    fn write_inject_extension_concurrent_same_script() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_str().unwrap().to_string();
        const N: usize = 16;
        let handles: Vec<_> = (0..N)
            .map(|_| {
                let p = p.clone();
                std::thread::spawn(move || write_inject_extension(&p, "/* same */"))
            })
            .collect();
        for h in handles {
            h.join().expect("线程 panic").expect("并发写同一脚本失败");
        }
        assert!(
            inject_ext_ready(d.path().join(crate::DIR_INJECT_EXT).to_str().unwrap()),
            "并发后扩展目录不可用"
        );
    }

    fn write_prefs(path: &Path, doc: &Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec_pretty(doc).unwrap()).unwrap();
    }

    fn fixture_prefs(profile: &Path) -> Value {
        let ext = crate::paths::join(&[profile.to_str().unwrap(), crate::DIR_INJECT_EXT]);
        serde_json::json!({
            "browser": {"has_seen_welcome_page": true},
            "intl": {"accept_languages": "en-US,en"},
            "extensions": {
                "settings": {
                    "WhorlInjectId": {
                        "path": ext,
                        "location": 4,
                        "manifest": {"name": "WhorlInject", "version": "1.0", "manifest_version": 3}
                    },
                    "other@id": {
                        "path": "/opt/other-extension",
                        "location": 4,
                        "manifest": {"name": "Other Extension", "version": "2.0", "manifest_version": 3}
                    }
                }
            },
            "protection": {
                "macs": {
                    "extensions": {"settings": {"WhorlInjectId": "stale", "other@id": "other-mac"}},
                    "other_subtree": {"keep": "untouched"}
                },
                "super_mac": "orig-super-mac",
                "super_encrypted_hash": "orig-super-hash"
            }
        })
    }

    #[test]
    fn scrub_removes_only_our_extension_entry_and_lock() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let default = p.join("Default");
        std::fs::create_dir_all(&default).unwrap();
        let secure = default.join("Secure Preferences");
        let prefs = default.join("Preferences");
        let doc = fixture_prefs(p);
        write_prefs(&secure, &doc);
        // Preferences 不带 protection（Chromium 只把 macs 放在 Secure Preferences）。
        let mut plain = doc.clone();
        if let Some(obj) = plain.as_object_mut() {
            obj.remove("protection");
        }
        write_prefs(&prefs, &plain);
        let ext = p.join(crate::DIR_INJECT_EXT);
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(ext.join("manifest.json"), whorl_inject::INJECT_EXT_MANIFEST).unwrap();
        let lock = p.join(format!("{}.lock", crate::DIR_INJECT_EXT));
        std::fs::write(&lock, b"lock").unwrap();

        scrub_extension_traces(p.to_str().unwrap());

        assert!(!lock.exists(), "锁文件应被删除");
        for path in [&secure, &prefs] {
            let v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            let settings = v["extensions"]["settings"].as_object().unwrap();
            assert!(
                !settings.contains_key("WhorlInjectId"),
                "本扩展条目应被删除: {v}"
            );
            assert!(
                settings.contains_key("other@id"),
                "其它扩展条目必须保留: {v}"
            );
            assert_eq!(v["browser"]["has_seen_welcome_page"], true);
            assert_eq!(v["intl"]["accept_languages"], "en-US,en");
        }
        let sv: Value = serde_json::from_slice(&std::fs::read(&secure).unwrap()).unwrap();
        assert!(
            !sv["protection"]["macs"]["extensions"]["settings"]
                .as_object()
                .unwrap()
                .contains_key("WhorlInjectId"),
            "被删扩展的 macs 键应同步删除: {sv}"
        );
        assert_eq!(
            sv["protection"]["macs"]["extensions"]["settings"]["other@id"], "other-mac",
            "其它扩展的 macs 键必须保留: {sv}"
        );
        assert_eq!(
            sv["protection"]["macs"]["other_subtree"]["keep"], "untouched",
            "其它 protection.macs 子树不得改动: {sv}"
        );
        assert!(
            sv["protection"].get("super_mac").is_none(),
            "删过 macs 后旧的 super_mac 已失效，必须删除让 Chromium 重算: {sv}"
        );
        assert!(
            sv["protection"].get("super_encrypted_hash").is_none(),
            "删过 macs 后旧的 super_encrypted_hash 已失效，必须删除让 Chromium 重算: {sv}"
        );
        let pv: Value = serde_json::from_slice(&std::fs::read(&prefs).unwrap()).unwrap();
        assert!(
            pv.get("protection").is_none(),
            "Preferences 不应凭空多出 protection: {pv}"
        );
        assert!(
            ext.is_dir(),
            "scrub_extension_traces 不得删除仍可能被使用的扩展目录"
        );
        // 没有扩展记录/锁的第二次调用不改写文件。
        let before = std::fs::read(&secure).unwrap();
        scrub_extension_traces(p.to_str().unwrap());
        assert_eq!(std::fs::read(&secure).unwrap(), before);
    }

    #[test]
    fn scrub_matches_requested_path_and_name_rules_and_leaves_bad_json_untouched() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let default = p.join("Default");
        std::fs::create_dir_all(&default).unwrap();
        let secure = default.join("Secure Preferences");
        let mut doc = fixture_prefs(p);
        doc["extensions"]["settings"]["native-WhorlInject"] = serde_json::json!({
            "path": "/opt/store-WhorlInject",
            "location": 1,
            "manifest": {"name": "WhorlInject", "version": "9.9", "manifest_version": 3}
        });
        doc["extensions"]["settings"]["other@id"]["path"] =
            Value::String(r"/opt/other/unrelated-ext".into());
        doc["extensions"]["settings"]["path-only@id"] = serde_json::json!({
            "path": r"C:\Users\fixture\Profile\whorl-inject-ext",
            "location": 4,
            "manifest": {"name": "Not WhorlInject", "version": "1.0", "manifest_version": 3}
        });
        write_prefs(&secure, &doc);
        let prefs = default.join("Preferences");
        std::fs::write(&prefs, b"{ not valid json").unwrap();
        let bad_before = std::fs::read(&prefs).unwrap();

        scrub_extension_traces(p.to_str().unwrap());

        let v: Value = serde_json::from_slice(&std::fs::read(&secure).unwrap()).unwrap();
        let settings = v["extensions"]["settings"].as_object().unwrap();
        assert!(!settings.contains_key("WhorlInjectId"));
        assert!(
            !settings.contains_key("native-WhorlInject"),
            "manifest.name == WhorlInject 的条目按规则删除"
        );
        assert!(
            !settings.contains_key("path-only@id"),
            "path 以 whorl-inject-ext 结尾的条目应按规则删除"
        );
        assert!(settings.contains_key("other@id"), "其它路径扩展应保留");
        let macs = v["protection"]["macs"]["extensions"]["settings"]
            .as_object()
            .unwrap();
        assert!(
            !macs.contains_key("WhorlInjectId"),
            "被删扩展的 macs 键也必须清掉: {v}"
        );
        assert!(
            macs.contains_key("other@id"),
            "其它扩展的 macs 键应保留: {v}"
        );
        assert!(
            v["protection"].get("super_mac").is_none(),
            "macs 变更后旧 super_mac 应删除，避免 Chromium 判成篡改: {v}"
        );
        assert!(
            v["protection"].get("super_encrypted_hash").is_none(),
            "macs 变更后旧 super_encrypted_hash 应删除: {v}"
        );
        assert_eq!(
            v["protection"]["macs"]["other_subtree"]["keep"], "untouched",
            "其它 protection.macs 子树不得改动: {v}"
        );
        assert_eq!(
            std::fs::read(&prefs).unwrap(),
            bad_before,
            "坏 JSON 必须原样不动"
        );
    }

    #[test]
    fn scrub_cleans_encrypted_mac_keys_and_only_drops_super_when_macs_changed() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let default = p.join("Default");
        std::fs::create_dir_all(&default).unwrap();
        let secure = default.join("Secure Preferences");
        // 受保护 macs 里只在 settings_encrypted_hash 下有本扩展的加密哈希键（legacy
        // settings 里没有）：删除该键同样算改动了 macs，旧 super 摘要要删；其它扩展的
        // 加密哈希键保留。
        let mut doc = fixture_prefs(p);
        doc["protection"]["macs"]["extensions"]["settings"]
            .as_object_mut()
            .unwrap()
            .remove("WhorlInjectId");
        doc["protection"]["macs"]["extensions"]
            .as_object_mut()
            .unwrap()
            .insert(
                "settings_encrypted_hash".to_string(),
                serde_json::json!({"WhorlInjectId": "enc-ours", "other@id": "enc-other"}),
            );
        write_prefs(&secure, &doc);
        scrub_extension_traces(p.to_str().unwrap());
        let v: Value = serde_json::from_slice(&std::fs::read(&secure).unwrap()).unwrap();
        assert!(
            !v["extensions"]["settings"]
                .as_object()
                .unwrap()
                .contains_key("WhorlInjectId")
        );
        let enc = v["protection"]["macs"]["extensions"]["settings_encrypted_hash"]
            .as_object()
            .unwrap();
        assert!(
            !enc.contains_key("WhorlInjectId"),
            "被删扩展的加密哈希键也应清掉: {v}"
        );
        assert_eq!(enc["other@id"], "enc-other");
        assert!(
            v["protection"].get("super_mac").is_none(),
            "macs 有变更必须删除旧 super_mac: {v}"
        );
        assert!(
            v["protection"].get("super_encrypted_hash").is_none(),
            "macs 有变更必须删除旧 super_encrypted_hash: {v}"
        );
        assert_eq!(
            v["protection"]["macs"]["other_subtree"]["keep"],
            "untouched"
        );

        // 条目不属于本扩展（manifest.name/path 都不匹配）时整份文件原样不动，super 摘要保留。
        let mut untouched = fixture_prefs(p);
        untouched["extensions"]["settings"]["WhorlInjectId"] = serde_json::json!({
            "path": "/tmp/other-ext",
            "location": 4,
            "manifest": {"name": "Other", "version": "1.0", "manifest_version": 3}
        });
        write_prefs(&secure, &untouched);
        scrub_extension_traces(p.to_str().unwrap());
        let v2: Value = serde_json::from_slice(&std::fs::read(&secure).unwrap()).unwrap();
        assert_eq!(
            v2, untouched,
            "没有删除任何本扩展条目/键时不得改写 Secure Preferences"
        );
        assert_eq!(v2["protection"]["super_mac"], "orig-super-mac");
        assert_eq!(v2["protection"]["super_encrypted_hash"], "orig-super-hash");
    }

    #[test]
    fn bad_json_secure_preferences_is_untouched_even_with_our_entries() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let default = p.join("Default");
        std::fs::create_dir_all(&default).unwrap();
        let secure = default.join("Secure Preferences");
        let bad = br#"{"extensions":{"settings":{"WhorlInjectId":{"manifest":{"name":"WhorlInject"}}},"protection":{"macs":"#;
        std::fs::write(&secure, bad).unwrap();
        let ext = p.join(crate::DIR_INJECT_EXT);
        std::fs::create_dir_all(&ext).unwrap();

        scrub_extension_traces(p.to_str().unwrap());
        assert_eq!(
            std::fs::read(&secure).unwrap(),
            bad,
            "坏的 Secure Preferences 必须原样不动"
        );
        assert!(ext.is_dir(), "scrub 只清偏好与锁，不删目录");
    }

    #[test]
    fn cleanup_after_close_scrubs_and_removes_extension_dir_only() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let default = p.join("Default");
        std::fs::create_dir_all(&default).unwrap();
        let secure = default.join("Secure Preferences");
        write_prefs(&secure, &fixture_prefs(p));
        let ext = p.join(crate::DIR_INJECT_EXT);
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(ext.join("manifest.json"), whorl_inject::INJECT_EXT_MANIFEST).unwrap();
        std::fs::write(p.join(format!("{}.lock", crate::DIR_INJECT_EXT)), b"lock").unwrap();
        let keep = p.join("keep.txt");
        std::fs::write(&keep, b"profile data").unwrap();

        cleanup_after_close(p.to_str().unwrap());

        assert!(!ext.exists(), "cleanup_after_close 应删除扩展目录");
        assert!(!p.join(format!("{}.lock", crate::DIR_INJECT_EXT)).exists());
        let v: Value = serde_json::from_slice(&std::fs::read(&secure).unwrap()).unwrap();
        let settings = v["extensions"]["settings"].as_object().unwrap();
        assert!(!settings.contains_key("WhorlInjectId"));
        assert!(settings.contains_key("other@id"));
        assert_eq!(
            std::fs::read(&keep).unwrap(),
            b"profile data",
            "不得删除其它 profile 文件"
        );
        cleanup_after_close("");
        scrub_extension_traces("");
    }

    fn seed_stale_profile(profile: &Path) {
        let default = profile.join("Default");
        std::fs::create_dir_all(&default).unwrap();
        let doc = fixture_prefs(profile);
        write_prefs(&default.join("Secure Preferences"), &doc);
        write_prefs(&default.join("Preferences"), &doc);
        let ext = profile.join(crate::DIR_INJECT_EXT);
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(ext.join("manifest.json"), whorl_inject::INJECT_EXT_MANIFEST).unwrap();
        std::fs::write(ext.join("inject.js"), "window.__stale=1").unwrap();
        std::fs::write(
            profile.join(format!("{}.lock", crate::DIR_INJECT_EXT)),
            b"lock",
        )
        .unwrap();
    }

    fn assert_traces_cleaned(profile: &Path) {
        assert!(
            !profile.join(crate::DIR_INJECT_EXT).exists(),
            "扩展目录应被清理"
        );
        assert!(
            !profile
                .join(format!("{}.lock", crate::DIR_INJECT_EXT))
                .exists(),
            "锁文件应被清理"
        );
        for rel in ["Default/Secure Preferences", "Default/Preferences"] {
            let v: Value =
                serde_json::from_slice(&std::fs::read(profile.join(rel)).unwrap()).unwrap();
            let settings = v["extensions"]["settings"].as_object().unwrap();
            assert!(
                !settings.contains_key("WhorlInjectId"),
                "{rel} 的 WhorlInject 条目应被清理: {v}"
            );
            assert!(
                settings.contains_key("other@id"),
                "{rel} 的其它扩展条目应保留: {v}"
            );
        }
        let sv: Value = serde_json::from_slice(
            &std::fs::read(profile.join("Default/Secure Preferences")).unwrap(),
        )
        .unwrap();
        let macs = sv["protection"]["macs"]["extensions"]["settings"]
            .as_object()
            .unwrap();
        assert!(
            !macs.contains_key("WhorlInjectId"),
            "Secure Preferences 的残留 macs 键应被清理: {sv}"
        );
        assert!(
            macs.contains_key("other@id"),
            "其它扩展的 macs 键应保留: {sv}"
        );
    }

    fn assert_traces_present(profile: &Path) {
        assert!(
            profile.join(crate::DIR_INJECT_EXT).is_dir(),
            "存活实例的扩展目录不得被删"
        );
        assert!(
            profile
                .join(format!("{}.lock", crate::DIR_INJECT_EXT))
                .exists(),
            "存活实例的锁文件不得被删"
        );
        for rel in ["Default/Secure Preferences", "Default/Preferences"] {
            let v: Value =
                serde_json::from_slice(&std::fs::read(profile.join(rel)).unwrap()).unwrap();
            let settings = v["extensions"]["settings"].as_object().unwrap();
            assert!(
                settings.contains_key("WhorlInjectId"),
                "{rel} 的条目被误删: {v}"
            );
        }
        let sv: Value = serde_json::from_slice(
            &std::fs::read(profile.join("Default/Secure Preferences")).unwrap(),
        )
        .unwrap();
        assert!(
            sv["protection"]["macs"]["extensions"]["settings"]
                .as_object()
                .unwrap()
                .contains_key("WhorlInjectId"),
            "存活实例的 macs 键被误删: {sv}"
        );
    }

    #[test]
    fn stale_cleanup_cleans_profile_without_live_runtime_record() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        let h = home.to_str().unwrap();
        let profile = crate::paths::join(&[h, crate::DIR_PROFILES, "win_stale"]);
        seed_stale_profile(Path::new(&profile));

        // 无 runtime.json：陈旧残留清理并返回 true。
        assert!(cleanup_stale_traces_if_no_live(h, &profile));
        assert_traces_cleaned(Path::new(&profile));

        // 再次调用：没有残留时不动文件、返回 false（不重写偏好）。
        let before = std::fs::read(Path::new(&profile).join("Default/Secure Preferences")).unwrap();
        assert!(!cleanup_stale_traces_if_no_live(h, &profile));
        assert_eq!(
            std::fs::read(Path::new(&profile).join("Default/Secure Preferences")).unwrap(),
            before
        );

        // 同 profile 但 pid 已死的 runtime 记录不构成存活：仍应清理。
        seed_stale_profile(Path::new(&profile));
        let dead = crate::runtime::RuntimeRecord {
            window_id: "win_old".to_string(),
            pid: 0,
            user_data_dir: profile.clone(),
            ..crate::runtime::RuntimeRecord::default()
        };
        crate::runtime::put_runtime(h, &dead).unwrap();
        assert!(cleanup_stale_traces_if_no_live(h, &profile));
        assert_traces_cleaned(Path::new(&profile));
    }

    #[test]
    fn stale_cleanup_keeps_profile_with_live_runtime_record() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        let h = home.to_str().unwrap();
        let profile = crate::paths::join(&[h, crate::DIR_PROFILES, "win_live"]);
        seed_stale_profile(Path::new(&profile));
        let live_pid = i64::from(std::process::id());
        assert!(crate::runtime::pid_alive(live_pid));
        let live = crate::runtime::RuntimeRecord {
            window_id: "win_live".to_string(),
            pid: live_pid,
            user_data_dir: profile.clone(),
            ..crate::runtime::RuntimeRecord::default()
        };
        crate::runtime::put_runtime(h, &live).unwrap();

        assert!(
            !cleanup_stale_traces_if_no_live(h, &profile),
            "有存活记录时不得清理"
        );
        assert_traces_present(Path::new(&profile));

        // 另一个 profile 的存活记录不应阻止本 profile 清理。
        let other_profile = crate::paths::join(&[h, crate::DIR_PROFILES, "win_other"]);
        seed_stale_profile(Path::new(&other_profile));
        let other_live = crate::runtime::RuntimeRecord {
            window_id: "win_other".to_string(),
            pid: live_pid,
            user_data_dir: other_profile.clone(),
            ..crate::runtime::RuntimeRecord::default()
        };
        crate::runtime::put_runtime(h, &other_live).unwrap();
        // 把本 profile 的记录改成已死 pid：另一个 profile 的存活记录不构成保护。
        let dead = crate::runtime::RuntimeRecord {
            window_id: "win_live".to_string(),
            pid: 0,
            user_data_dir: profile.clone(),
            ..crate::runtime::RuntimeRecord::default()
        };
        crate::runtime::put_runtime(h, &dead).unwrap();
        assert!(cleanup_stale_traces_if_no_live(h, &profile));
        assert_traces_cleaned(Path::new(&profile));
        assert_traces_present(Path::new(&other_profile));

        assert!(!cleanup_stale_traces_if_no_live("", &profile));
        assert!(!cleanup_stale_traces_if_no_live(h, ""));
    }
}
