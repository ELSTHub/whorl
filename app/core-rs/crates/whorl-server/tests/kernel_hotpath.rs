//! 内核路径热更新、macOS `.app` 完整性、`DELETE /kernel` 与 `kernel_not_found` 集成测试。

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::http::Method;
use common::{Resp, send};
use serde_json::json;
use whorl_model::Window;
use whorl_server::error::codes;
use whorl_server::runtime::{
    AdoptOk, BoxFuture, OpenRequest, PlanRequest, PlanView, RuntimeError, RuntimeOwnership,
    SessionView, WindowRuntime,
};
use whorl_server::{App, Config, build_router};
use whorl_store::Store;

const MAC_DIR: &str = "aliasmode-chromium-159.0.8154.34-macos-arm64";
const MAC_REL_EXEC: &str = "Chromium.app/Contents/MacOS/Chromium";

fn plant_macos_root(parent: &Path) -> PathBuf {
    let root = parent.join(MAC_DIR);
    let exec = root.join(MAC_REL_EXEC);
    std::fs::create_dir_all(exec.parent().unwrap()).unwrap();
    std::fs::write(&exec, b"macho-chromium-main-binary").unwrap();
    std::fs::write(
        root.join("kernel.json"),
        br#"{"version":"159.0.8154.34","dirName":"aliasmode-chromium-159.0.8154.34-macos-arm64"}"#,
    )
    .unwrap();
    let fw = root.join("Chromium.app/Contents/Frameworks/F.framework/F");
    std::fs::create_dir_all(fw.parent().unwrap()).unwrap();
    std::fs::write(fw, b"framework-bytes").unwrap();
    root
}

fn server_for(home: &Path, kernel_path: &str) -> (Arc<App>, Router, String, tempfile::TempDir) {
    let store = Store::open(home).expect("store open");
    let key = store.ensure_api_key().expect("api key");
    let mut cfg = Config::new(store, key.clone());
    cfg.kernel_path = kernel_path.to_string();
    cfg.preopen_locale_align = false;
    let app = Arc::new(App::new(cfg));
    let router = build_router(app.clone());
    (app, router, key, tempfile::tempdir().unwrap())
}

async fn call(router: &Router, method: Method, path: &str, key: &str) -> Resp {
    send(router, method, path, Some(key), &[], None).await
}

#[tokio::test]
async fn app_effective_kernel_path_discovers_and_updates_cache() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let (_app_empty, _r0, _k0, _d0) = server_for(home, "");
    let store = Store::open(home).unwrap();
    let key = store.ensure_api_key().unwrap();
    let mut cfg = Config::new(store, key);
    cfg.kernel_path = String::new();
    cfg.preopen_locale_align = false;
    let app = Arc::new(App::new(cfg));

    // 启动时没有内核：返回空串（/kernel/integrity 仍 400）。
    assert_eq!(app.effective_kernel_path(), "");
    let router0 = build_router(app.clone());
    let r0 = call(
        &router0,
        Method::POST,
        "/kernel/integrity",
        &app.current_key(),
    )
    .await;
    assert_eq!(r0.code(), 400);
    assert_eq!(r0.err_msg(), "未配置内核路径（KernelPath 为空）");

    // 下载落到 <home>/kernel 后：无需重启后端，effective_kernel_path 立即发现并写回缓存。
    let root = plant_macos_root(&home.join("kernel"));
    let want_exec = root.join(MAC_REL_EXEC).to_string_lossy().into_owned();
    assert_eq!(
        PathBuf::from(&app.effective_kernel_path()),
        PathBuf::from(&want_exec)
    );
    assert_eq!(
        PathBuf::from(app.configured_kernel_path()),
        PathBuf::from(&want_exec)
    );

    // cfg.kernel_path = "/x/chrome" 的契约：home/kernel 为空时保留原配置路径（测不可读目录）。
    let dir2 = tempfile::tempdir().unwrap();
    let (app2, _r, _k, _d) = server_for(dir2.path(), "/x/chrome");
    assert_eq!(app2.effective_kernel_path(), "/x/chrome");

    // home/kernel 下出现真实文件后，失效的旧路径自动切到新文件。
    let root2 = plant_macos_root(&dir2.path().join("kernel"));
    let want2 = root2.join(MAC_REL_EXEC).to_string_lossy().into_owned();
    assert_eq!(
        PathBuf::from(app2.effective_kernel_path()),
        PathBuf::from(&want2)
    );
}

#[tokio::test]
async fn manager_hot_discovers_kernel_without_restart_or_default_home() {
    // 直接用 Manager（App 默认运行时内部也是同一个 Manager）：构造时无内核，落盘后立即可用。
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let m = whorl_launcher::Manager::new(home, "");
    assert_eq!(m.effective_kernel_path(), PathBuf::new());
    let root = plant_macos_root(&home.join("kernel"));
    let want = root.join(MAC_REL_EXEC);
    assert_eq!(m.effective_kernel_path(), want);
    assert_eq!(m.kernel_path(), want);
}

#[tokio::test]
async fn kernel_integrity_macos_app_bundle_via_post_and_versions_rows() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let root = plant_macos_root(&home.join("kernel"));
    let exec = root.join(MAC_REL_EXEC);
    let (app, router, key, _d) = server_for(home, "");
    assert!(app.effective_kernel_path().ends_with("Chromium"));

    // POST /kernel/integrity 强制重算：必须定位到 <root>（含 3 个文件 + kernel.json 等）而不是 MacOS 目录。
    let r = call(&router, Method::POST, "/kernel/integrity", &key).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true, "{}", r.raw);
    assert_eq!(r.json["version"], "159.0.8154.34");
    assert_eq!(
        r.json["files"], 3,
        "3 个文件（主程序、framework、kernel.json）: {}",
        r.raw
    );
    assert_eq!(r.json["chromeSha256"].as_str().unwrap().len(), 64);
    assert_eq!(
        r.json["expectedDigest"],
        whorl_kernel::expected_digest(MAC_DIR)
    );

    // GET /kernel/versions：k1 installed=true，macOS arm64 清单行 installed=true 且 path 指向 .app 内可执行文件。
    let r = call(&router, Method::GET, "/kernel/versions", &key).await;
    assert_eq!(r.code(), 200);
    let rows = r.json["items"].as_array().unwrap();
    assert_eq!(rows[0]["id"], "k1");
    assert_eq!(rows[0]["installed"], true);
    assert_eq!(rows[0]["status"], "installed");
    assert!(rows[0]["sizeBytes"].as_i64().unwrap() > 0);
    assert_eq!(
        PathBuf::from(r.json["current"]["path"].as_str().unwrap()),
        PathBuf::from(&exec)
    );
    let current_ver = r.json["current"]["version"].as_str().unwrap_or("");
    let platform_rows = whorl_kernel::entries();
    for (idx, e) in platform_rows.iter().enumerate() {
        let row = &rows[idx + 1];
        assert_eq!(row["id"], format!("k{}", idx + 2));
        let expected_installed = e.dir_name == MAC_DIR || e.version == current_ver;
        assert_eq!(row["installed"], expected_installed, "row={row}");
        assert_eq!(
            row["status"],
            if expected_installed {
                "installed"
            } else {
                "available"
            }
        );
        if expected_installed && e.dir_name == MAC_DIR {
            assert_eq!(
                PathBuf::from(row["path"].as_str().unwrap()),
                root.join(MAC_REL_EXEC)
            );
        }
    }
    if whorl_kernel::current_target() == whorl_kernel::TARGET_MACOS_ARM64 {
        assert_eq!(
            rows[1..]
                .iter()
                .filter(|x| x["version"] == "159.0.8154.34")
                .count(),
            1
        );
    }

    // 非空但已失效的旧 kernel_path + home/kernel 有真实内核时，GET /kernel/versions 走热切换。
    app.set_kernel_path("/stale/old/chrome");
    let r = call(&router, Method::GET, "/kernel/versions", &key).await;
    assert_eq!(
        PathBuf::from(r.json["current"]["path"].as_str().unwrap()),
        exec
    );
}

#[tokio::test]
async fn kernel_versions_missing_k1_is_missing_not_installed() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    // 外部配置的路径不存在且 home/kernel 为空 → k1 为 missing，不误报 installed。
    let (_app, router, key, _d) = server_for(home, "/nonexistent/external/chrome");
    let r = call(&router, Method::GET, "/kernel/versions", &key).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["items"][0]["installed"], false);
    assert_eq!(r.json["items"][0]["status"], "missing");

    // 放入与本机 entries() 第一条一致的已安装目录：清单行按真实目录标记 installed 并给出非空路径。
    let entry = whorl_kernel::entries()
        .into_iter()
        .next()
        .expect("manifest entry");
    let dir_path = home.join("kernel").join(&entry.dir_name);
    let exec_path = dir_path.join(whorl_kernel::exec_name());
    std::fs::create_dir_all(exec_path.parent().unwrap()).unwrap();
    std::fs::write(&exec_path, b"fake-kernel-binary").unwrap();

    let r = call(&router, Method::GET, "/kernel/versions", &key).await;
    let rows = r.json["items"].as_array().unwrap();
    let row = rows
        .iter()
        .find(|x| x["path"] == exec_path.to_string_lossy().as_ref())
        .or_else(|| rows.iter().find(|x| x["id"] == "k2"))
        .expect("k2 row");
    assert_eq!(row["installed"], true, "row={row}");
    assert_eq!(row["status"], "installed");
}

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn delete_kernel_removes_only_managed_and_preserves_external() {
    let _serial = SERIAL.lock().await;
    let home_dir = tempfile::tempdir().unwrap();
    let home = home_dir.path();
    let root = plant_macos_root(&home.join("kernel"));
    let dl = home.join("kernel").join(".downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("cached.zip"), vec![0u8; 1234]).unwrap();
    let keep_file = home.join("keep.txt");
    std::fs::write(&keep_file, b"keep-me").unwrap();

    // 外部内核目录（模拟 WHORL_KERNEL / vendor）：绝不能被删除。
    let ext_dir = tempfile::tempdir().unwrap();
    let ext_exec = ext_dir.path().join("external-chrome");
    std::fs::write(&ext_exec, b"external-binary").unwrap();
    let ext_str = ext_exec.to_string_lossy().into_owned();

    // 情形 A：settings.kernel_path 指向外部路径 → 保留设置，清 App 缓存。
    let (app, router, key, _d) = server_for(home, &ext_str);
    app.store
        .patch_settings(|st| st.kernel_path = ext_str.clone())
        .unwrap();

    let r = call(&router, Method::DELETE, "/kernel", &key).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(r.json["ok"], true);
    let removed: Vec<String> = serde_json::from_value(r.json["removed"].clone()).unwrap();
    assert!(
        removed.contains(&MAC_DIR.to_string()),
        "removed={removed:?}"
    );
    assert!(removed.contains(&".downloads".to_string()));
    // kernel.json + 主程序 + framework 共 25 + 13 + kernel.json 字节数，至少大于主程序与 zip。
    let freed = r.json["freedBytes"].as_u64().unwrap();
    assert!(freed > 1234 + 25 + 13, "freedBytes={freed}");

    assert!(!root.exists(), "托管内核目录应被删除");
    assert!(keep_file.exists(), "home 下非 kernel 目录的文件必须保留");
    assert!(ext_exec.is_file(), "外部内核绝不能被删");
    assert_eq!(app.store.settings().kernel_path, ext_str);
    assert_eq!(app.configured_kernel_path(), "");
    assert_eq!(
        app.effective_kernel_path(),
        ext_str,
        "外部 settings 路径仍可生效"
    );

    // 情形 B：settings.kernel_path 位于 <home>/kernel 内 → 一并清空。
    let root2 = plant_macos_root(&home.join("kernel"));
    let inner_exec = root2.join(MAC_REL_EXEC).to_string_lossy().into_owned();
    app.store
        .patch_settings(|st| st.kernel_path = inner_exec.clone())
        .unwrap();
    app.set_kernel_path(&inner_exec);
    let r = call(&router, Method::DELETE, "/kernel", &key).await;
    assert_eq!(r.code(), 200, "{}", r.raw);
    assert_eq!(app.store.settings().kernel_path, "");
    assert_eq!(
        app.effective_kernel_path(),
        "",
        "内部内核已删且没有外部路径时返回空"
    );

    // 情形 C：没有可删条目且配置了外部路径 → 200 ok:true + note 说明外部路径未删。
    app.set_kernel_path("");
    let r = call(&router, Method::DELETE, "/kernel", &key).await;
    assert_eq!(r.code(), 200);
    assert_eq!(r.json["ok"], true);
    assert!(r.json["removed"].as_array().unwrap().is_empty());
    assert_eq!(r.json["freedBytes"], 0);
    assert!(r.json["note"].as_str().unwrap().contains("没有可移除"));

    let r = call(&router, Method::GET, "/kernel/versions", &key).await;
    assert_eq!(r.json["items"][0]["installed"], false);
    assert_eq!(r.json["items"][0]["status"], "missing");
}

#[tokio::test]
async fn delete_kernel_returns_409_for_running_window_and_running_job() {
    let _serial = SERIAL.lock().await;
    let home_dir = tempfile::tempdir().unwrap();
    let home = home_dir.path();
    let root = plant_macos_root(&home.join("kernel"));
    let (app, router, key, _d) = server_for(home, "");
    let home_s = home.to_string_lossy().into_owned();

    // 运行中窗口（runtime.json 里登记当前测试进程 pid，必定存活）→ 409。
    let rec = whorl_launcher::runtime::RuntimeRecord {
        window_id: "win_running_test".to_string(),
        pid: i64::from(std::process::id()),
        port: 0,
        ..Default::default()
    };
    assert!(whorl_launcher::runtime::pid_alive(rec.pid));
    whorl_launcher::runtime::put_runtime(&home_s, &rec).unwrap();

    let r = call(&router, Method::DELETE, "/kernel", &key).await;
    assert_eq!(r.code(), 409, "{}", r.raw);
    assert_eq!(r.err_code(), codes::ALREADY_RUNNING);
    assert!(root.exists(), "409 时绝不能删除内核目录");
    let _ = whorl_launcher::runtime::remove_runtime(&home_s, "win_running_test");

    // 下载中 job 的 409 分支在 `kernel_jobs.rs` 内部单测覆盖（可在测完调私有 finish_job 清理全局表，避免污染并行用例）。
    assert_eq!(app.configured_kernel_path(), "");
}

// ---- kernel_not_found 映射 ----

struct KernelMissingRuntime {
    msg: &'static str,
}

impl WindowRuntime for KernelMissingRuntime {
    fn name(&self) -> &'static str {
        "fake-kernel-missing"
    }
    fn session(&self, _id: &str) -> Option<SessionView> {
        None
    }
    fn list(&self) -> Vec<SessionView> {
        Vec::new()
    }
    fn open<'a>(&'a self, _req: OpenRequest) -> BoxFuture<'a, Result<SessionView, RuntimeError>> {
        let m = self.msg;
        Box::pin(async move { Err(RuntimeError::Failed(m.to_string())) })
    }
    fn adopt_or_open<'a>(
        &'a self,
        _req: whorl_server::runtime::AdoptRequest,
    ) -> BoxFuture<'a, Result<AdoptOk, RuntimeError>> {
        Box::pin(async { Err(RuntimeError::Failed("unused".into())) })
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
        Box::pin(async { Err(RuntimeError::Failed("unused".into())) })
    }
    fn plan_launch(&self, _req: PlanRequest) -> Result<PlanView, RuntimeError> {
        Err(RuntimeError::Failed("unused".into()))
    }
}

#[tokio::test]
async fn open_missing_kernel_maps_to_kernel_not_found() {
    for (msg, want_code) in [
        (
            "未找到指纹内核（chrome）。请按以下任一方式提供：",
            codes::KERNEL_NOT_FOUND,
        ),
        ("内核不可用: /no/such/chrome\n提示", codes::KERNEL_NOT_FOUND),
        ("普通启动失败", codes::OPEN_FAILED),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let key = store.ensure_api_key().unwrap();
        store
            .add_window(Window {
                name: "km-test".into(),
                ..Window::default()
            })
            .unwrap();
        let win_id = store.list_windows()[0].id.clone();
        let mut cfg = Config::new(store, key.clone());
        cfg.runtime = Some(Arc::new(KernelMissingRuntime { msg }));
        cfg.preopen_locale_align = false;
        let app = Arc::new(App::new(cfg));
        let router = build_router(app);
        let r = send(
            &router,
            Method::POST,
            &format!("/windows/{win_id}/open"),
            Some(&key),
            &[],
            Some(json!({})),
        )
        .await;
        assert_eq!(r.code(), 500, "msg={msg}: {}", r.raw);
        assert_eq!(r.err_code(), want_code, "msg={msg}: {}", r.raw);
    }
}

#[tokio::test]
async fn kernel_update_info_reports_available_without_switching_until_user_installs() {
    if whorl_kernel::default_version() != "159.0.8154.113" {
        return;
    }
    let Some(old_entry) = whorl_kernel::lookup_for(whorl_kernel::platform(), "159.0.8154.34")
    else {
        return;
    };
    let Some(new_entry) = whorl_kernel::lookup_for(whorl_kernel::platform(), "159.0.8154.113")
    else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let old_root = home.join("kernel").join(&old_entry.dir_name);
    let old_exe = old_root.join(&old_entry.exec_rel_path);
    std::fs::create_dir_all(old_exe.parent().unwrap()).unwrap();
    std::fs::write(&old_exe, b"old").unwrap();

    let store = Store::open(home).expect("store open");
    store
        .patch_settings(|st| st.kernel_path = old_exe.to_string_lossy().into_owned())
        .unwrap();
    let app = Arc::new(App::new(Config::new(store, "k".to_string())));

    // 未同意升级：effective_kernel_path 必须保持 .34，但 kernel_update_info 报告有可用更新
    assert_eq!(
        std::fs::canonicalize(app.effective_kernel_path()).unwrap(),
        std::fs::canonicalize(&old_exe).unwrap()
    );
    let info = app.kernel_update_info();
    assert_eq!(info["available"], true);
    assert_eq!(info["currentVersion"], "159.0.8154.34");
    assert_eq!(info["targetVersion"], "159.0.8154.113");
    assert_eq!(info["downloaded"], false);

    // 用户下载完新版后：downloaded=true，但在用户确认前仍用旧内核
    let new_root = home.join("kernel").join(&new_entry.dir_name);
    let new_exe = new_root.join(&new_entry.exec_rel_path);
    std::fs::create_dir_all(new_exe.parent().unwrap()).unwrap();
    std::fs::write(&new_exe, b"new").unwrap();
    assert_eq!(app.kernel_update_info()["downloaded"], true);
    assert_eq!(
        std::fs::canonicalize(app.effective_kernel_path()).unwrap(),
        std::fs::canonicalize(&old_exe).unwrap()
    );

    // 用户确认后（下载流程写入路径）：切到新内核并持久化
    app.set_kernel_path(new_exe.to_string_lossy().into_owned());
    assert_eq!(app.kernel_update_info()["available"], false);
}
