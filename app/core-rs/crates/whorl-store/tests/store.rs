//! Go `store_test.go` / `domains_test.go` / `workspace_test.go` 的逐用例移植，
//! 外加主备回落、legacy key、api-key 生命周期与额度闸门的回归。

use std::fs;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use tempfile::TempDir;
use whorl_model::defaults::{default_network_state, default_window_fingerprint};
use whorl_model::workspace::role;
use whorl_model::{
    Account, Extension, Group, LogEntry, Member, NetworkState, Proxy, Quota, Relay, Run, Script,
    Settings, Step, SyncState, Window, Workspace, account_status, on_error, os_type, platform,
    run_status, status, touch_device, webrtc,
};
use whorl_store::{
    Data, FILE_KEY, FILE_PREVIOUS, FILE_STORE, KEY_PREFIX, MailConfig, Store, StoreError,
    filter_groups, filter_proxies, filter_windows,
};

fn open(dir: &TempDir) -> Store {
    Store::open(dir.path()).expect("open store")
}

fn win(name: &str) -> Window {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = name.to_string();
    w
}

fn raw_main(dir: &TempDir) -> String {
    fs::read_to_string(dir.path().join(FILE_STORE)).expect("read main-store.json")
}

fn decode_b64_env(raw: &str) -> (Vec<u8>, Vec<u8>, Vec<u8>, u32) {
    let env: serde_json::Value = serde_json::from_str(raw).expect("envelope json");
    let iv = BASE64
        .decode(env["iv"].as_str().expect("iv"))
        .expect("iv b64");
    let tag = BASE64
        .decode(env["authTag"].as_str().expect("authTag"))
        .expect("tag b64");
    let body = BASE64
        .decode(env["data"].as_str().expect("data"))
        .expect("data b64");
    let version = env["version"].as_u64().expect("version") as u32;
    (iv, tag, body, version)
}

// ---- store_test.go ----

#[test]
fn window_and_new_proxy_commit_together() {
    let dir = TempDir::new().unwrap();
    let s = open(&dir);
    let p = Proxy {
        id: "px_first".into(),
        ..Proxy::default()
    };
    let saved = s.add_window_with_proxy(win("first"), Some(p)).unwrap();
    assert_eq!(saved.proxy_id, "px_first");
    assert!(!dir.path().join(FILE_PREVIOUS).exists());
    let first = raw_main(&dir);
    let (patched, found) = s
        .patch_window_with_proxy(&saved.id, Some(Proxy::default()), |w| {
            w.id.clear();
            w.proxy_id = "stale".into();
        })
        .unwrap();
    assert!(found);
    let patched = patched.unwrap();
    assert_eq!(patched.id, saved.id);
    assert!(patched.proxy_id.starts_with("px_"));
    assert_ne!(patched.proxy_id, saved.proxy_id);
    assert_eq!(
        fs::read_to_string(dir.path().join(FILE_PREVIOUS)).unwrap(),
        first
    );
    let reopened = open(&dir);
    assert_eq!(reopened.list_proxies().len(), 2);
    let w = reopened.get_window(&saved.id).unwrap();
    assert_eq!(w.proxy_id, patched.proxy_id);
    let p = reopened.get_proxy(&w.proxy_id).unwrap();
    assert!(p.created_at > 0 && p.updated_at >= p.created_at);
}

#[test]
fn missing_window_and_failed_persist_leave_no_proxy() {
    let dir = TempDir::new().unwrap();
    let s = open(&dir);
    let saved = s.add_window(win("first")).unwrap();
    let (w, found) = s
        .patch_window_with_proxy("missing", Some(Proxy::default()), |_| panic!("missing"))
        .unwrap();
    assert!(!found && w.is_none());
    assert!(s.list_proxies().is_empty());
    fs::create_dir(dir.path().join(whorl_store::FILE_TMP)).unwrap();
    assert!(
        s.add_window_with_proxy(win("second"), Some(Proxy::default()))
            .is_err()
    );
    assert!(
        s.patch_window_with_proxy(&saved.id, Some(Proxy::default()), |w| w.name.clear())
            .is_err()
    );
    let reopened = open(&dir);
    assert_eq!(reopened.list_windows().len(), 1);
    assert_eq!(reopened.get_window(&saved.id).unwrap().name, "first");
    assert!(reopened.list_proxies().is_empty());
}

// TestRoundTrip
#[test]
fn round_trip_reopen_sees_window_and_api_key() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let saved = s.add_window(win("加密测试")).expect("AddWindow");
    let key = s.ensure_api_key().expect("EnsureAPIKey");
    assert!(key.starts_with(KEY_PREFIX));
    assert_eq!(key.len(), KEY_PREFIX.len() + 48);

    let s2 = open(&dir);
    let got = s2.get_window(&saved.id).expect("重开后窗口应在");
    assert_eq!(got.name, "加密测试");
    assert!(!s2.api_key().is_empty(), "api-key 没持久化");
    assert_eq!(s2.api_key(), key);
    assert_eq!(got.id, saved.id);
    assert_eq!(got.seq, 1);
    assert_eq!(saved.status, status::IDLE);
    assert_eq!(got.updated_at, saved.updated_at);
}

// TestEncryptedOnDisk
#[test]
fn encrypted_on_disk_envelope_and_key_size() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let mut w = win("SECRET_NAME_MARKER");
    w.remark = "SECRET_REMARK_MARKER".to_string();
    s.add_window(w).expect("add");
    let raw = raw_main(&dir);
    for marker in ["SECRET_NAME_MARKER", "SECRET_REMARK_MARKER"] {
        assert!(
            !raw.contains(marker),
            "明文 {marker} 出现在磁盘文件里，加密没生效"
        );
    }
    for field in ["\"iv\"", "\"authTag\"", "\"data\""] {
        assert!(raw.contains(field), "信封缺字段 {field}");
    }
    let (iv, tag, body, version) = decode_b64_env(&raw);
    assert_eq!(iv.len(), 12, "nonce 必须 12 字节");
    assert_eq!(tag.len(), 16, "authTag 必须 16 字节");
    assert!(!body.is_empty());
    assert_eq!(version, 1);

    #[cfg(windows)]
    {
        let blob = fs::read(dir.path().join(whorl_store::FILE_KEY_DPAPI)).expect("read dpapi key");
        let key = whorl_store::unprotect_key(&blob).expect("unprotect key");
        assert_eq!(key.len(), 32, "解保护后的密钥必须是 32 字节（AES-256）");
        assert!(
            !dir.path().join(FILE_KEY).exists(),
            "Windows 不应留下明文 main-store.key"
        );
        assert!(blob.len() > 32, "DPAPI 密文应包含头部与认证数据");
    }
    #[cfg(not(windows))]
    {
        let key = fs::read(dir.path().join(FILE_KEY)).expect("read key");
        assert_eq!(key.len(), 32, "密钥必须是 32 字节（AES-256）");
        let meta = fs::metadata(dir.path().join(FILE_KEY)).expect("stat key");
        assert!(meta.is_file(), "密钥不是普通文件");
        assert!(meta.len() > 0);
    }
}

// TestPreviousBackup
#[test]
fn previous_backup_created_on_second_write_and_holds_old_version() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let saved = s.add_window(win("v1")).expect("add");
    assert!(
        !dir.path().join(FILE_PREVIOUS).exists(),
        "首写不应有 .previous"
    );
    assert!(
        !dir.path().join("main-store.json.tmp").exists(),
        "写完后不应残留 .tmp"
    );

    let mut w2 = saved.clone();
    w2.name = "v2".to_string();
    s.put_window(w2).expect("put");
    assert!(
        dir.path().join(FILE_PREVIOUS).exists(),
        "没生成 .previous 备份"
    );
    assert!(
        !dir.path().join("main-store.json.tmp").exists(),
        "不应残留 .tmp"
    );

    // 备份里是 v1：主文件损坏时 Open 应从 .previous 恢复并回写（Go：主文件不存在则按空库处理，
    // 只有"存在但读不了"才回退备份）。
    fs::write(dir.path().join(FILE_STORE), b"{corrupt").expect("corrupt main");
    let recovered = open(&dir);
    let got = recovered.get_window(&saved.id).expect("应从备份恢复");
    assert_eq!(got.name, "v1", ".previous 应是上一版（v1）");
    assert!(
        dir.path().join(FILE_STORE).exists(),
        "从备份恢复后应回写主文件"
    );
}

#[test]
fn duplicate_proxy_id_is_rejected_across_handles() {
    let dir = TempDir::new().unwrap();
    let first = open(&dir);
    let second = open(&dir);
    let saved = first.add_proxy(Proxy::default()).unwrap();
    assert!(second.add_proxy(saved.clone()).is_err());
    assert_eq!(first.list_proxies().len(), 1);
    assert!(first.get_proxy(&saved.id).is_some());
}

// TestDeleteProxyClearsWindowRef
#[test]
fn delete_proxy_clears_window_ref() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let p = s
        .add_proxy(Proxy {
            host: "1.2.3.4".to_string(),
            port: 8080,
            protocol: "http".to_string(),
            ..Proxy::default()
        })
        .expect("AddProxy");
    assert!(
        p.id.starts_with("px_") && p.id.len() == 9,
        "px_ + 6 hex: {}",
        p.id
    );
    let mut w = win("t");
    w.proxy_id = p.id.clone();
    let saved = s.add_window(w).expect("add");
    assert!(s.delete_proxy(&p.id).expect("delete proxy"));
    let got = s.get_window(&saved.id).expect("window");
    assert_eq!(got.proxy_id, "", "删代理后窗口 proxyId 未清空");
    assert!(
        !s.delete_proxy(&p.id).expect("再次删除"),
        "重复删除应返回 false"
    );
}

// TestCrossProcessVisibility
#[test]
fn cross_process_visibility_and_cross_instance_writes() {
    let dir = TempDir::new().expect("tempdir");
    let cli = open(&dir);
    let srv = open(&dir);

    let created = cli.add_window(win("cli建的")).expect("cli add");
    assert!(
        srv.get_window(&created.id).is_some(),
        "另一个进程看不到新建的环境（多进程同步失效）"
    );
    assert_eq!(srv.list_windows().len(), 1);

    srv.add_window(win("serve建的")).expect("srv add");
    let cli2 = open(&dir);
    assert_eq!(cli2.list_windows().len(), 2, "交叉写入后应有 2 个环境");
    assert_eq!(cli.list_windows().len(), 2, "已打开句柄也自动看到最新写入");

    let (patched, found) = srv
        .patch_window(&created.id, |x| x.name = "serve改的".to_string())
        .expect("patch");
    assert!(found);
    assert_eq!(patched.expect("hit").name, "serve改的");
    let got = cli2.get_window(&created.id).expect("window");
    assert_eq!(got.name, "serve改的", "字段更新未同步");
    // 两次写入都保留：默认 old7 下 seq 应递增到 2。
    let seqs: Vec<i64> = cli2.list_windows().iter().map(|w| w.seq).collect();
    assert_eq!(seqs, [1, 2], "按 seq 稳定排序");
}

// ---- domains_test.go ----

// TestAccountCRUDAndFilter
#[test]
fn account_crud_and_filter() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let a = s
        .add_account(Account {
            platform: "facebook".to_string(),
            username: "alice".to_string(),
            password: "pw1".to_string(),
            ..Account::default()
        })
        .expect("add");
    assert!(
        !a.id.is_empty() && a.status == account_status::ACTIVE,
        "默认值没补: {a:?}"
    );
    assert!(
        a.id.starts_with("acc_") && a.id.len() == 10,
        "acc_ + 6 hex: {}",
        a.id
    );
    assert!(a.created_at > 0 && a.updated_at > 0);
    s.add_account(Account {
        platform: "twitter".to_string(),
        username: "bob".to_string(),
        status: account_status::BANNED.to_string(),
        ..Account::default()
    })
    .expect("bob");
    s.add_account(Account {
        platform: "facebook".to_string(),
        username: "carol".to_string(),
        group_id: "g1".to_string(),
        status: account_status::UNVERIFIED.to_string(),
        ..Account::default()
    })
    .expect("carol");

    assert_eq!(s.list_accounts("", "", "").len(), 3);
    assert_eq!(s.list_accounts("facebook", "", "").len(), 2);
    assert_eq!(s.list_accounts("", account_status::BANNED, "").len(), 1);
    let g = s.list_accounts("", "", "g1");
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].username, "carol");
    // 新的在前：carol 最后加入，应排第一。
    let all = s.list_accounts("", "", "");
    assert_eq!(
        all.iter().map(|x| x.username.as_str()).collect::<Vec<_>>(),
        ["carol", "bob", "alice"]
    );

    let (up, found) = s
        .patch_account(&a.id, |x| x.note = "改了".to_string())
        .expect("patch");
    assert!(found);
    let up = up.expect("hit");
    assert_eq!(up.note, "改了");
    assert_eq!(up.password, "pw1", "patch 不该动密码");

    assert!(s.delete_account(&a.id).expect("delete"));
    assert!(s.get_account(&a.id).is_none(), "删了还能查到");
    assert!(!s.delete_account(&a.id).expect("again"), "重复删除 false");
    let (miss, found) = s
        .patch_account("acc_nope", |_| panic!("不应被调用"))
        .expect("patch missing");
    assert!(miss.is_none() && !found);
}

// TestAccountBatchAndBind
#[test]
fn account_batch_import_and_bind_queries() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let input = vec![
        Account {
            platform: "facebook".to_string(),
            username: "u1".to_string(),
            ..Account::default()
        },
        Account {
            platform: "twitter".to_string(),
            username: "u2".to_string(),
            ..Account::default()
        },
        Account {
            platform: "tiktok".to_string(),
            username: "u3".to_string(),
            ..Account::default()
        },
    ];
    let saved = s.batch_add_accounts(input).expect("batch");
    assert_eq!(saved.len(), 3);
    let mut ids = std::collections::HashSet::new();
    for a in &saved {
        assert!(ids.insert(a.id.clone()), "id 重复: {}", a.id);
        assert!(
            [platform::FACEBOOK, platform::TWITTER, platform::TIKTOK]
                .contains(&a.platform.as_str()),
            "批量导入应保留合法平台: {}",
            a.platform
        );
    }
    // 批量导入相同 id 时换新 id，不覆盖已有。
    let dup = s
        .batch_add_accounts(vec![Account {
            id: saved[0].id.clone(),
            username: "copy".to_string(),
            ..Account::default()
        }])
        .expect("batch dup");
    assert_ne!(dup[0].id, saved[0].id, "已存在 id 应换新");
    assert_eq!(s.list_accounts("", "", "").len(), 4);

    s.bind_account(&saved[0].id, "win_a").expect("bind");
    s.bind_account(&saved[0].id, "win_a")
        .expect("bind again (idempotent)");
    s.bind_account(&saved[0].id, "win_b").expect("bind b");
    s.bind_account(&saved[1].id, "win_a").expect("bind u2");
    assert_eq!(
        s.accounts_for_window("win_a").len(),
        2,
        "win_a 应绑 2 个账号"
    );
    let a0 = s.get_account(&saved[0].id).expect("u1");
    assert_eq!(a0.window_ids, ["win_a", "win_b"], "重复绑定没去重");
    assert!(a0.bound_to("win_a") && !a0.bound_to("win_c"));

    let (unbound, found) = s.unbind_account(&saved[0].id, "win_a").expect("unbind");
    assert!(found);
    assert_eq!(unbound.expect("hit").window_ids, ["win_b"]);
    let (again, _) = s
        .unbind_account(&saved[0].id, "win_not_bound")
        .expect("unbind missing");
    assert_eq!(again.expect("hit").window_ids, ["win_b"], "解绑幂等");
    let (miss, found) = s
        .unbind_account("acc_nope", "win_a")
        .expect("unbind unknown");
    assert!(miss.is_none() && !found);

    let s2 = open(&dir);
    assert_eq!(
        s2.accounts_for_window("win_a").len(),
        1,
        "重开后绑定关系丢了"
    );
    // TouchAccount 静默刷新 lastUsedAt（不存在也不报错）。
    s.touch_account(&saved[0].id);
    assert!(s.get_account(&saved[0].id).expect("u1").last_used_at > 0);
    s.touch_account("acc_nope");
}

// TestScriptsAndRuns
#[test]
fn scripts_and_runs_crud_logs_and_prune() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let scr = s
        .add_script(Script {
            name: "登录检查".to_string(),
            steps: vec![
                Step {
                    action: "navigate".to_string(),
                    url: "https://example.com".to_string(),
                    ..Step::default()
                },
                Step {
                    action: "assert".to_string(),
                    value: "document.title.length > 0".to_string(),
                    ..Step::default()
                },
            ],
            ..Script::default()
        })
        .expect("add script");
    assert!(
        scr.id.starts_with("scr_") && scr.id.len() == 10,
        "scr_ + 6 hex: {}",
        scr.id
    );
    assert_eq!(scr.on_error, on_error::STOP, "默认失败策略应为 stop");
    assert_eq!(scr.steps[0].timeout, 10000, "默认超时没补");
    assert!(scr.created_at > 0 && scr.updated_at > 0);

    let run = s
        .add_run(Run {
            script_id: scr.id.clone(),
            window_id: "win_1".to_string(),
            status: run_status::PENDING.to_string(),
            ..Run::default()
        })
        .expect("add run");
    assert!(
        run.id.starts_with("run_") && run.id.len() == 10,
        "run_ + 6 hex: {}",
        run.id
    );
    assert!(run.logs.is_empty());
    assert!(run.started_at > 0);
    for i in 0..3i64 {
        let (r, ok) = s
            .append_run_log(
                &run.id,
                LogEntry {
                    step_index: i,
                    action: "eval".to_string(),
                    ok: true,
                    message: "ok".to_string(),
                    ..LogEntry::default()
                },
            )
            .expect("append");
        assert!(ok);
        assert_eq!(r.expect("hit").logs.len(), (i + 1) as usize);
    }
    let got = s.get_run(&run.id).expect("get run");
    assert_eq!(got.logs.len(), 3);
    for (i, e) in got.logs.iter().enumerate() {
        assert_eq!(e.seq, i as i64 + 1, "seq 应从 1 递增");
        assert_ne!(e.at, 0, "时间戳没填");
        assert_eq!(e.step_index, i as i64);
    }
    // 显式 at 不被覆盖。
    let (r, _) = s
        .append_run_log(
            &run.id,
            LogEntry {
                at: 123456,
                action: "wait".to_string(),
                ..LogEntry::default()
            },
        )
        .expect("append explicit at");
    let r = r.expect("hit");
    assert_eq!(r.logs[3].at, 123456);
    assert_eq!(r.logs[3].seq, 4);

    // 列表默认不带日志；按 script 过滤。
    let list = s.list_runs(&scr.id, "", false);
    assert_eq!(list.len(), 1, "按脚本过滤");
    assert!(list[0].logs.is_empty(), "列表不该带日志");
    assert_eq!(
        s.list_runs(&scr.id, "", true)[0].logs.len(),
        4,
        "include_logs=true 带完整日志"
    );
    assert!(s.list_runs("scr_other", "", true).is_empty());
    assert_eq!(s.list_runs("", "win_1", false).len(), 1);
    assert!(s.list_runs("", "win_nope", false).is_empty());

    // PruneRuns：再追加 10 条 → 11 条，保留最近 5 条。
    for _ in 0..10 {
        s.add_run(Run {
            script_id: scr.id.clone(),
            window_id: "w".to_string(),
            status: run_status::SUCCESS.to_string(),
            ..Run::default()
        })
        .expect("add run bulk");
    }
    s.prune_runs(5).expect("prune");
    let list = s.list_runs("", "", false);
    assert_eq!(list.len(), 5, "裁剪后应剩 5 条");
    // 新的在前：最后加入的 10 条 window_id 都是 "w"，最旧那条带 "win_1" 的已被裁掉。
    assert!(
        list.iter().all(|r| r.window_id == "w"),
        "应保留尾部（最新）5 条"
    );
    // keep<=0 归 200：当前 5 条 <= 200，不变。
    s.prune_runs(0).expect("prune default");
    assert_eq!(s.list_runs("", "", false).len(), 5);

    // 删脚本。
    assert!(s.delete_script(&scr.id).expect("delete script"));
    assert!(s.get_script(&scr.id).is_none());
    assert!(!s.delete_script(&scr.id).expect("again"));
}

// TestExtensionStoreCRUD
#[test]
fn extension_store_crud_metadata_only() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let e = s
        .add_extension(Extension {
            name: "X".to_string(),
            version: "1".to_string(),
            path: "/tmp/x".to_string(),
            enabled: true,
            ..Extension::default()
        })
        .expect("add ext");
    assert!(e.id.starts_with("ext_") && e.id.len() == 10, "没有分配 id");
    assert!(e.created_at > 0, "没有 createdAt");
    assert_eq!(e.source, "upload");
    assert_eq!(e.manifest_version, 3);
    assert_eq!(s.enabled_extension_dirs(), vec!["/tmp/x".to_string()]);

    let (patched, found) = s
        .patch_extension(&e.id, |x| x.enabled = false)
        .expect("patch");
    assert!(found);
    assert!(!patched.expect("hit").enabled);
    assert!(s.enabled_extension_dirs().is_empty(), "禁用后仍返回");

    let (old, found) = s.delete_extension(&e.id).expect("delete");
    assert!(found);
    assert_eq!(old.path, "/tmp/x");
    assert!(s.get_extension(&e.id).is_none(), "删了还能查");
    let (old, found) = s.delete_extension(&e.id).expect("delete missing");
    assert!(!found && old.path.is_empty());

    // 排序：按 CreatedAt 升序稳定。
    let mut a = Extension {
        id: "ext_a".to_string(),
        name: "a".to_string(),
        created_at: 20,
        ..Extension::default()
    };
    let b = Extension {
        id: "ext_b".to_string(),
        name: "b".to_string(),
        created_at: 10,
        ..Extension::default()
    };
    s.put_extension(a.clone()).expect("put a");
    s.put_extension(b.clone()).expect("put b");
    assert_eq!(
        s.list_extensions()
            .iter()
            .map(|x| x.id.as_str())
            .collect::<Vec<_>>(),
        ["ext_b", "ext_a"]
    );
    a.created_at = 10;
    s.put_extension(a).expect("put a again"); // 覆盖同一 id
    assert_eq!(s.list_extensions().len(), 2, "put 覆盖不是追加");
}

// TestStoreHoldsNewDomainsEncrypted
#[test]
fn new_domains_are_encrypted_on_disk() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.add_account(Account {
        platform: "facebook".to_string(),
        username: "SECRET_USER_MARK".to_string(),
        password: "SECRET_PASS_MARK".to_string(),
        ..Account::default()
    })
    .expect("add acc");
    s.add_script(Script {
        name: "SECRET_SCRIPT_MARK".to_string(),
        steps: vec![Step {
            action: "wait".to_string(),
            value: "100".to_string(),
            ..Step::default()
        }],
        ..Script::default()
    })
    .expect("add script");
    s.update(|_| ()).expect("Save");
    let raw = raw_main(&dir);
    for marker in ["SECRET_USER_MARK", "SECRET_PASS_MARK", "SECRET_SCRIPT_MARK"] {
        assert!(!raw.contains(marker), "明文 {marker} 出现在磁盘上");
    }
}

// ---- workspace_test.go ----

// TestDefaultWorkspaceOnEmptyStore
#[test]
fn default_workspace_on_empty_store() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let list = s.list_workspaces();
    assert_eq!(list.len(), 1, "空库应只有 default");
    assert_eq!(list[0].id, "default");
    assert_eq!(list[0].name, "本机工作空间");
    assert_eq!(list[0].owner, "local");
    let q = s.quota_of("default");
    assert_eq!((q.max_windows, q.max_proxies), (200, 50));
    assert_eq!((q.used_windows, q.used_proxies), (0, 0));
    let ms = s.list_members("default");
    assert_eq!(ms.len(), 1, "应有 1 个 owner");
    assert_eq!(ms[0].role, role::OWNER);
    assert_eq!(ms[0].id, "mem_local_owner");
    assert_eq!(ms[0].name, "local");
    // 空串 / 空白 workspaceId 一律归 default。
    assert!(s.get_workspace("").is_some());
    assert!(s.get_workspace("   ").is_some());
    assert_eq!(s.list_members("").len(), 1);
    assert!(s.get_member("mem_local_owner").is_some());

    // 落盘再重开仍有 default 三件套。
    s.update(|_| ()).expect("persist");
    let s2 = open(&dir);
    assert_eq!(s2.list_workspaces().len(), 1);
    assert!(s2.list_members("default")[0].created_at > 0);
}

// TestOldStoreWithoutWorkspacesGetsDefault
#[test]
fn old_store_without_workspaces_gets_default() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.add_window(win("老数据")).expect("add");
    let s2 = open(&dir);
    assert!(
        s2.get_workspace("default").is_some(),
        "重开后应仍有 default 工作空间"
    );
    let got = filter_windows(s2.list_windows(), "default");
    assert_eq!(got.len(), 1, "空 workspaceId 的老记录应归 default");
    assert_eq!(got[0].workspace_id, "", "过滤不改记录");
}

// TestAddWindowsQuotaAtomic
#[test]
fn add_windows_quota_is_atomic_on_overflow() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.put_quota(Quota {
        workspace_id: "default".to_string(),
        max_windows: 2,
        max_proxies: 5,
        ..Quota::default()
    })
    .expect("put quota");
    let added = s
        .add_windows_quota("default", vec![win("a"), win("b")])
        .expect("2 条应成功");
    assert_eq!(added.len(), 2);
    assert_eq!(added[0].seq, 1);
    assert_eq!(added[1].seq, 2);
    assert!(
        added[0].id.starts_with("win_") && added[0].id.ends_with("_0001"),
        "win_<hex>_0001: {}",
        added[0].id
    );
    assert!(
        added[1].id.ends_with("_0002"),
        "win_<hex>_0002: {}",
        added[1].id
    );
    assert_eq!(added[0].workspace_id, "default");

    let err = s
        .add_windows_quota("default", vec![win("c")])
        .expect_err("第 3 条应超额");
    assert!(err.is_quota_exceeded(), "应识别为额度错误: {err:?}");
    assert_eq!(
        err.to_string(),
        "该团队窗口额度已满，请切换团队或变更套餐（当前 2/2，本次要建 1）"
    );
    assert_eq!(s.count_windows("default"), 2, "失败后应仍是 2 条");
    // 失败不消耗 seq，也不落盘任何新窗口。
    let persisted = open(&dir).list_windows();
    assert_eq!(persisted.len(), 2, "超额后磁盘也应是 2 条");
    // 批量 3 条整体失败（不是写 2 条）。
    s.put_quota(Quota {
        workspace_id: "default".to_string(),
        max_windows: 4,
        ..Quota::default()
    })
    .expect("put quota 4");
    let err = s
        .add_windows_quota("default", vec![win("x"), win("y"), win("z")])
        .expect_err("3 条超额");
    assert!(err.to_string().contains("当前 2/4，本次要建 3"), "{err}");
    assert_eq!(s.count_windows("default"), 2, "整批失败一条都不写");
    // put_quota 规范化：<=0 归默认，用量清零。
    let q = s
        .data()
        .quotas
        .iter()
        .find(|q| q.workspace_id == "default")
        .cloned()
        .expect("quota");
    assert_eq!((q.max_windows, q.used_windows, q.used_proxies), (4, 0, 0));
}

// TestFilterIsolation
#[test]
fn filter_isolation_across_windows_proxies_groups() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let ws = s
        .add_workspace(Workspace {
            name: "B".to_string(),
            ..Workspace::default()
        })
        .expect("add ws");
    assert!(
        ws.id.starts_with("ws_") && ws.id.len() == 9,
        "ws_ + 6 hex: {}",
        ws.id
    );
    assert_eq!(ws.owner, "local");
    assert!(ws.created_at > 0);
    assert_eq!(s.list_workspaces()[0].id, "default", "default 排最前");
    assert_eq!(s.list_workspaces()[1].id, ws.id);
    assert_eq!(
        s.list_members(&ws.id).len(),
        1,
        "新工作空间自动补 owner 成员"
    );
    assert_eq!(s.quota_of(&ws.id).max_windows, 200, "新工作空间自动补额度");

    s.add_windows_quota("default", vec![win("d1")]).expect("d1");
    s.add_windows_quota(&ws.id, vec![win("b1"), win("b2")])
        .expect("b1 b2");
    s.add_proxy_quota(
        &ws.id,
        Proxy {
            host: "1.1.1.1".to_string(),
            port: 1,
            ..Proxy::default()
        },
    )
    .expect("proxy");
    s.add_group(Group {
        name: "gB".to_string(),
        workspace_id: ws.id.clone(),
        ..Group::default()
    })
    .expect("group");

    assert_eq!(
        filter_windows(s.list_windows(), "default").len(),
        1,
        "default 应有 1 个环境"
    );
    assert_eq!(
        filter_windows(s.list_windows(), &ws.id).len(),
        2,
        "B 应有 2 个环境"
    );
    assert_eq!(
        filter_proxies(s.list_proxies(), "default").len(),
        0,
        "default 不应看到 B 的代理"
    );
    assert_eq!(filter_proxies(s.list_proxies(), &ws.id).len(), 1);
    assert_eq!(
        filter_groups(s.list_groups(), &ws.id).len(),
        1,
        "B 应有 1 个分组"
    );
    assert_eq!(s.count_windows(&ws.id), 2);
    assert_eq!(s.count_proxies(&ws.id), 1);
    assert_eq!(s.count_proxies("default"), 0);
    assert_eq!(s.quota_of(&ws.id).fill_used(2, 1), s.quota_of(&ws.id));
    let q = s.quota_of(&ws.id);
    assert_eq!((q.used_windows, q.used_proxies), (2, 1), "用量现算");
}

// TestDeleteWorkspaceMovesRecords
#[test]
fn delete_workspace_moves_records_to_default() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let ws = s
        .add_workspace(Workspace {
            name: "临时".to_string(),
            ..Workspace::default()
        })
        .expect("add ws");
    s.add_windows_quota(&ws.id, vec![win("t1"), win("t2")])
        .expect("add wins");
    s.add_proxy_quota(
        &ws.id,
        Proxy {
            host: "h".to_string(),
            port: 1,
            ..Proxy::default()
        },
    )
    .expect("add proxy");
    s.add_group(Group {
        name: "g".to_string(),
        workspace_id: ws.id.clone(),
        ..Group::default()
    })
    .expect("add group");

    let (wins, prox, grps) = s.delete_workspace(&ws.id).expect("删失败");
    assert_eq!(
        (wins, prox, grps),
        (2, 1, 1),
        "应迁 2 环境 / 1 代理 / 1 分组"
    );
    assert_eq!(s.count_windows("default"), 2, "迁回后 default 应有 2 条");
    assert_eq!(s.count_proxies("default"), 1);
    assert_eq!(filter_groups(s.list_groups(), "default").len(), 1);
    assert!(s.get_workspace(&ws.id).is_none(), "工作空间应已删除");
    assert!(s.list_members(&ws.id).is_empty(), "成员应随工作空间删除");
    let data = s.data();
    let qs: Vec<&str> = data
        .quotas
        .iter()
        .map(|q| q.workspace_id.as_str())
        .collect();
    assert_eq!(qs, ["default"], "额度应随工作空间删除");

    let err = s.delete_workspace("default").expect_err("default 不应可删");
    assert_eq!(err.to_string(), "默认工作空间不能删除");
    assert_eq!(
        s.delete_workspace(" ")
            .expect_err("空白=default")
            .to_string(),
        "默认工作空间不能删除"
    );
    let err = s.delete_workspace("ws_missing").expect_err("不存在");
    assert!(matches!(err, StoreError::WorkspaceNotFound));
    assert_eq!(err.to_string(), "工作空间不存在");
}

// TestMemberLastOwner
#[test]
fn last_owner_cannot_be_deleted_but_second_owner_enables_it() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let ms = s.list_members("default");
    assert_eq!(ms.len(), 1);
    let err = s
        .delete_member(&ms[0].id)
        .expect_err("最后一个 owner 不应可删");
    assert_eq!(
        err.to_string(),
        "不能删除最后一个 owner（该工作空间将无人可管理）"
    );
    // 失败不落盘：成员仍在。
    assert_eq!(s.list_members("default").len(), 1);

    let added = s
        .add_member(Member {
            workspace_id: "default".to_string(),
            name: "x".to_string(),
            role: role::OWNER.to_string(),
            ..Member::default()
        })
        .expect("add owner");
    assert!(added.id.starts_with("mem_") && added.id.len() == 10);
    assert!(added.created_at > 0);
    assert!(s.delete_member(&ms[0].id).expect("有两个 owner 时应可删"));
    assert_eq!(s.list_members("default").len(), 1);
    assert!(!s.delete_member("mem_missing").expect("不存在返回 false"));
    // 空白 workspaceId 归 default。
    let in_default = s
        .add_member(Member {
            workspace_id: "  ".to_string(),
            name: "y".to_string(),
            role: role::VIEWER.to_string(),
            ..Member::default()
        })
        .expect("add viewer");
    assert_eq!(in_default.workspace_id, "default");
    // 角色非法 / 名字空。
    let err = s
        .add_member(Member {
            workspace_id: "default".to_string(),
            name: "z".to_string(),
            role: "root".to_string(),
            ..Member::default()
        })
        .expect_err("bad role");
    assert!(err.to_string().starts_with("role 必须是 ["), "{err}");
    let err = s
        .add_member(Member {
            workspace_id: "default".to_string(),
            name: String::new(),
            role: role::VIEWER.to_string(),
            ..Member::default()
        })
        .expect_err("empty name");
    assert_eq!(err.to_string(), "name 不能为空");
    let err = s
        .add_member(Member {
            workspace_id: "ws_missing".to_string(),
            name: "z".to_string(),
            role: role::VIEWER.to_string(),
            ..Member::default()
        })
        .expect_err("missing ws");
    assert!(matches!(err, StoreError::WorkspaceNotFound));
    // PutMember 改 name/role。
    s.put_member(Member {
        id: added.id.clone(),
        workspace_id: "ignored".to_string(),
        name: "改名".to_string(),
        role: role::OPERATOR.to_string(),
        ..Member::default()
    })
    .expect("put member");
    let got = s.get_member(&added.id).expect("member");
    assert_eq!(
        (
            got.name.as_str(),
            got.role.as_str(),
            got.workspace_id.as_str()
        ),
        ("改名", "operator", "default")
    );
    let err = s
        .put_member(Member {
            id: "mem_missing".to_string(),
            name: "n".to_string(),
            role: role::VIEWER.to_string(),
            ..Member::default()
        })
        .expect_err("missing member");
    assert_eq!(err.to_string(), "成员不存在: mem_missing");
}

// TestMailConfigEncrypted
#[test]
fn mail_config_encrypted_and_roundtrips() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    assert_eq!(s.mail_config(), (MailConfig::default(), false));
    s.put_mail_config(MailConfig {
        host: "imap.test".to_string(),
        port: 993,
        username: "u@test".to_string(),
        password: "MAIL_SECRET_MARKER".to_string(),
        tls: true,
        ..MailConfig::default()
    })
    .expect("put mail");
    let raw = raw_main(&dir);
    assert!(
        !raw.contains("MAIL_SECRET_MARKER"),
        "邮件密码明文出现在磁盘文件里"
    );
    let s2 = open(&dir);
    let (c, ok) = s2.mail_config();
    assert!(ok, "host 与 username 都有应判存在");
    assert_eq!(c.password, "MAIL_SECRET_MARKER");
    assert_eq!(
        (c.host.as_str(), c.port, c.tls, c.insecure),
        ("imap.test", 993, true, false)
    );
    // 只有 host 没 username 不判存在。
    s.put_mail_config(MailConfig {
        host: "imap.test".to_string(),
        ..MailConfig::default()
    })
    .expect("put partial");
    assert!(!s.mail_config().1);
    s.clear_mail_config().expect("clear");
    assert_eq!(s.mail_config(), (MailConfig::default(), false));
}

// ---- 追加：契约/眉角回归 ----

#[test]
fn empty_home_and_legacy_key_prefix() {
    let err = Store::open(Path::new("")).expect_err("空目录");
    assert!(matches!(err, StoreError::EmptyDir));
    assert_eq!(err.to_string(), "store: 数据目录为空");

    // legacy key：文件长于 32 字节时取前 32 字节（Go store.go:147 `b[:32]`）。
    let dir = TempDir::new().expect("tempdir");
    let mut key = [0u8; 64];
    for (i, b) in key.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(3).wrapping_add(7);
    }
    fs::write(dir.path().join(FILE_KEY), key).expect("write long key");
    let s = open(&dir);
    s.add_window(win("legacy")).expect("add with legacy key");
    #[cfg(windows)]
    {
        let blob = fs::read(dir.path().join(whorl_store::FILE_KEY_DPAPI)).expect("read dpapi key");
        assert_eq!(
            whorl_store::unprotect_key(&blob).expect("unprotect"),
            &key[..32],
            "迁移时应保留旧密钥的前 32 字节"
        );
        assert!(
            !dir.path().join(FILE_KEY).exists(),
            "迁移成功后应移除旧明文密钥"
        );
    }
    #[cfg(not(windows))]
    assert_eq!(
        fs::read(dir.path().join(FILE_KEY))
            .expect("key untouched")
            .len(),
        64,
        "已有 key 不改写"
    );
    // 用前 32 字节 + 独立构造的密文验证：另一实例（短 key 文件）无法解 → 说明只有前 32 字节参与。
    let good_key_prefix = {
        let mut k = [0u8; 32];
        k.copy_from_slice(&key[..32]);
        k
    };
    let short = TempDir::new().expect("tempdir");
    fs::write(short.path().join(FILE_KEY), good_key_prefix).expect("write short key");
    fs::copy(dir.path().join(FILE_STORE), short.path().join(FILE_STORE)).expect("copy main");
    let s2 = open(&short);
    assert_eq!(s2.list_windows().len(), 1, "前 32 字节相同的 key 应能解");
    assert_eq!(s2.list_windows()[0].name, "legacy");
}

/// 存量 `main-store.key` 权限过宽时重新打开收紧为 0600。
#[cfg(unix)]
#[test]
fn existing_key_permissions_tightened_to_0600() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().expect("tempdir");
    let kp = dir.path().join(FILE_KEY);
    fs::write(&kp, [0x5Au8; 32]).expect("write key");
    fs::set_permissions(&kp, fs::Permissions::from_mode(0o644)).expect("chmod 0644");
    let s = open(&dir);
    s.add_window(win("perm")).expect("add window");
    drop(s);
    let mode = fs::metadata(&kp).expect("stat key").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "已存在的 0644 key 必须收紧为 0600");
}

#[test]
fn corrupt_main_falls_back_to_previous_and_both_corrupt_reports_corrupt() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let w = s.add_window(win("one")).expect("add");
    s.put_window(Window {
        name: "two".to_string(),
        ..w.clone()
    })
    .expect("put");
    assert!(dir.path().join(FILE_PREVIOUS).exists());
    // 把主文件截断成垃圾，备份仍可读 → Open 应从备份恢复并回写。
    fs::write(dir.path().join(FILE_STORE), b"{not-json").expect("corrupt main");
    let s2 = open(&dir);
    assert_eq!(s2.get_window(&w.id).expect("window").name, "one");
    let raw = raw_main(&dir);
    let (iv, tag, _, version) = decode_b64_env(&raw);
    assert_eq!(
        (iv.len(), tag.len(), version),
        (12, 16, 1),
        "恢复后的主文件应是合法信封"
    );

    // 两个都坏 → StoreError::Corrupt，文案含 Go 前缀。
    fs::write(dir.path().join(FILE_STORE), b"garbage").expect("corrupt main");
    fs::write(dir.path().join(FILE_PREVIOUS), b"garbage too").expect("corrupt prev");
    let err = Store::open(dir.path()).expect_err("both corrupt");
    assert!(
        matches!(err, StoreError::Corrupt(_)),
        "应为 Corrupt: {err:?}"
    );
    assert!(
        err.to_string()
            .starts_with("store 解密失败（主文件与备份均不可读: "),
        "{err}"
    );

    // 错误 key（密钥文件被换）→ 解密失败。
    let dir2 = TempDir::new().expect("tempdir");
    let s = open(&dir2);
    s.add_window(win("x")).expect("add");
    #[cfg(windows)]
    {
        let blob = whorl_store::protect_key(&[0x11u8; 32]).expect("protect wrong key");
        fs::write(dir2.path().join(whorl_store::FILE_KEY_DPAPI), blob)
            .expect("replace dpapi key with wrong protected key");
    }
    #[cfg(not(windows))]
    fs::write(dir2.path().join(FILE_KEY), [0x11u8; 32]).expect("wrong key");
    let err = Store::open(dir2.path()).expect_err("wrong key must fail");
    assert!(matches!(err, StoreError::Corrupt(_)), "{err:?}");
    assert!(
        err.to_string()
            .contains("cipher: message authentication failed"),
        "{err}"
    );
}

#[test]
fn api_key_lifecycle() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    assert_eq!(s.api_key(), "", "新库没有 api-key");
    let k1 = s.ensure_api_key().expect("ensure");
    assert_eq!(
        k1,
        s.ensure_api_key().expect("ensure again"),
        "已有 key 不重新生成"
    );
    let d = s.data();
    assert_eq!(d.settings.api_key, k1);
    assert!(d.settings.api_key_created_at > 0);
    assert_eq!(d.settings.api_key_last_used_at, 0);
    assert_eq!(d.settings.api_key.len(), 54, "whorl_ + 24 字节 hex = 54");
    assert!(
        k1[6..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_eq!(KEY_PREFIX, "whorl_");

    s.touch_api_key(424242).expect("touch");
    assert_eq!(s.settings().api_key_last_used_at, 424242);
    // 重开：key 持久化。
    let s2 = open(&dir);
    assert_eq!(s2.api_key(), k1);
    let k2 = s2.reset_api_key().expect("reset");
    assert_ne!(k2, k1, "reset 应生成新 key");
    let d = s2.data();
    assert_eq!(d.settings.api_key, k2);
    assert_eq!(d.settings.api_key_last_used_at, 0, "reset 清零 lastUsed");
    assert_eq!(s.api_key(), k2, "旧句柄下一次读看到新 key");
    // 已保存的自定义 key 原样保留，store 不改写。
    s2.patch_settings(|st| st.api_key = "whorl_custom0123".to_string())
        .expect("set custom");
    assert_eq!(s2.api_key(), "whorl_custom0123");
    assert_eq!(
        s2.ensure_api_key().expect("ensure keeps custom"),
        "whorl_custom0123"
    );
}

#[test]
fn closure_error_does_not_persist_or_leak() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.add_window(win("keep")).expect("add");
    let before = raw_main(&dir);

    let err = s
        .try_update(|d| -> Result<(), StoreError> {
            d.windows[0].name = "should-not-persist".to_string();
            d.seq = 999;
            Err(StoreError::Other("boom".to_string()))
        })
        .expect_err("closure Err");
    assert_eq!(err.to_string(), "boom");
    assert_eq!(raw_main(&dir), before, "闭包 Err 时磁盘必须逐字节不变");
    assert_eq!(s.data().windows[0].name, "keep", "失败后的内存改动不得泄漏");
    assert_eq!(s.data().seq, 1);

    // ModelError 也能进入 try_update。
    let err = s
        .try_update(|d| -> Result<(), whorl_model::ModelError> {
            d.windows[0].name = "mutated".to_string();
            Err(whorl_model::ModelError::Validation(
                "name 不能为空".to_string(),
            ))
        })
        .expect_err("model err");
    assert!(matches!(err, StoreError::Model(_)));
    assert_eq!(err.to_string(), "name 不能为空");
    assert_eq!(s.data().windows[0].name, "keep");

    // try_update 成功时同样落盘。
    let seq = s
        .try_update(|d| -> Result<i64, StoreError> {
            d.seq += 1;
            Ok(d.seq)
        })
        .expect("ok");
    assert_eq!(seq, 2);
    assert_eq!(open(&dir).data().seq, 2);
}

#[test]
fn data_and_with_data_return_copies_not_live_state() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.add_window(win("orig")).expect("add");
    let mut snapshot = s.data();
    snapshot.windows[0].name = "changed-in-snapshot".to_string();
    snapshot.windows.clear();
    assert_eq!(
        s.data().windows.len(),
        1,
        "data() 是深拷贝，改快照不影响存储"
    );
    assert_eq!(s.data().windows[0].name, "orig");
    let len = s.with_data(|d| d.windows.len());
    assert_eq!(len, 1);
    // with_data 里不能写；拿到的是 &Data。
    let name = s.with_data(|d| d.windows[0].name.clone());
    assert_eq!(name, "orig");
}

#[test]
fn put_upserts_and_seq_only_for_windows() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    // put_window 未命中：分配 seq 并插入；命中：覆盖不改 seq。
    s.put_window(Window {
        id: "win_custom".to_string(),
        name: "a".to_string(),
        ..Window::default()
    })
    .expect("put new");
    s.put_window(Window {
        id: "win_custom".to_string(),
        name: "b".to_string(),
        ..Window::default()
    })
    .expect("put existing");
    let ws = s.data();
    assert_eq!(ws.windows.len(), 1);
    assert_eq!(ws.windows[0].name, "b");
    // Go PutWindow 是整条覆盖：命中时不做任何字段保留（seq 取调用方传入值）。
    assert_eq!(ws.windows[0].seq, 0, "整条覆盖，seq 取传入记录");
    assert!(ws.windows[0].updated_at > 0);
    // 显式带 seq 的覆盖保留传入 seq。
    s.put_window(Window {
        id: "win_custom".to_string(),
        name: "c".to_string(),
        seq: 7,
        ..Window::default()
    })
    .expect("put with seq");
    assert_eq!(s.get_window("win_custom").expect("w").seq, 7);

    // put_proxy / put_group 未命中只追加，不动 seq。
    s.put_proxy(Proxy {
        id: "px_x".to_string(),
        port: 1,
        ..Proxy::default()
    })
    .expect("put proxy");
    s.put_group(Group {
        id: "grp_x".to_string(),
        name: "g".to_string(),
        ..Group::default()
    })
    .expect("put group");
    assert_eq!(s.data().seq, 1, "非窗口域不消耗 seq");
    s.add_window(win("next")).expect("add");
    assert_eq!(s.get_window("next"), None, "窗口 id 自动生成，不能用名字查");
    let ids: Vec<String> = s.list_windows().iter().map(|w| w.id.clone()).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.iter().any(|id| id.ends_with("_0002")), "{ids:?}");
}

#[test]
fn delete_group_clears_window_ref_and_group_crud() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let g = s
        .add_group(Group {
            name: "g".to_string(),
            color: "#fff".to_string(),
            ..Group::default()
        })
        .expect("add group");
    assert!(g.id.starts_with("grp_") && g.id.len() == 10);
    assert!(g.created_at > 0 && g.updated_at > 0);
    assert_eq!(s.get_group(&g.id).expect("get").name, "g");
    let mut w = win("w");
    w.group_id = g.id.clone();
    let saved = s.add_window(w).expect("add w");
    s.put_group(Group {
        id: g.id.clone(),
        name: "g2".to_string(),
        ..Group::default()
    })
    .expect("put g");
    assert_eq!(s.get_group(&g.id).expect("g").name, "g2", "put 覆盖名字");
    assert!(s.delete_group(&g.id).expect("delete g"));
    assert_eq!(
        s.get_window(&saved.id).expect("w").group_id,
        "",
        "删分组后窗口 groupId 未清空"
    );
    assert!(!s.delete_group(&g.id).expect("delete again"));
    assert_eq!(s.list_groups().len(), 0);
}

#[test]
fn settings_patch_is_merge_semantics() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.put_settings(Settings {
        api_key: "whorl_keep".to_string(),
        kernel_path: "C:/kernel/chrome.exe".to_string(),
        start_port: 9300,
        theme: "dark".to_string(),
        ..Settings::default()
    })
    .expect("put settings");
    s.patch_settings(|st| st.theme = "light".to_string())
        .expect("patch");
    let st = s.settings();
    assert_eq!(st.theme, "light");
    assert_eq!(st.api_key, "whorl_keep", "patch 不得抹掉 apiKey");
    assert_eq!(st.kernel_path, "C:/kernel/chrome.exe");
    assert_eq!(st.start_port, 9300);
    // 重开持久化。
    assert_eq!(open(&dir).settings().theme, "light");
}

#[test]
fn sync_and_network_state_defaults_without_builtin_relay() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    // 空库：Sync 零值 → 返回基线；Network 空 mode → 不预置节点的 system 基线。
    let st = s.sync_state();
    assert_eq!((st.columns, st.gap), (3, 8));
    assert!(st.slave_ids.is_empty());
    let n = s.network_state();
    assert_eq!(n.mode, "system");
    assert_eq!(n.relay.id, "");
    assert_eq!(n.relay.host, "");
    assert_eq!(n.relay.port, 0);
    assert_eq!(n.relay.protocol, "socks5");
    assert!(n.relay.username.is_empty() && n.relay.password.is_empty());
    // DefaultNetworkState 不预置节点 ID、地址、端口或凭据。
    assert_eq!(default_network_state().relay, Relay::default());

    // 仅持久化节点 ID：不补任何地址、端口或默认内置节点。
    s.update(|d| {
        d.network = NetworkState {
            mode: "relay".to_string(),
            relay: Relay {
                id: "corp-relay".to_string(),
                ..Relay::default()
            },
            updated_at: String::new(),
        }
    })
    .expect("set network");
    let n = s.network_state();
    assert_eq!(n.relay.id, "corp-relay");
    assert_eq!(n.relay.host, "");
    assert_eq!(n.relay.port, 0);
    assert_eq!(n.relay.protocol, "socks5");
    assert_eq!(s.data().network.relay.host, "", "Network() 不回写磁盘");
    // 使用者显式填写的地址、端口保留，不需要任何内置节点。
    s.update(|d| {
        d.network.relay.host = "192.0.2.20".to_string();
        d.network.relay.port = 1080;
    })
    .expect("explicit host and port");
    let n = s.network_state();
    assert_eq!(n.relay.host, "192.0.2.20", "显式 host 保留");
    assert_eq!(n.relay.port, 1080, "显式 port 保留");
    assert_eq!(n.relay.protocol.as_str(), "socks5");
    assert!(n.relay.username.is_empty() && n.relay.password.is_empty());

    // PutNetwork：空 mode → system，空 protocol → socks5。
    s.put_network(NetworkState::default())
        .expect("put network default");
    let raw = s.data().network;
    assert_eq!(raw.mode, "system");
    assert_eq!(raw.relay.protocol, "socks5");

    // PutSync：columns<=0 → 3；gap<0 → 0；SlaveIDs 空 Vec。
    s.put_sync(SyncState {
        master_id: "win_1".to_string(),
        columns: 0,
        gap: -5,
        ..SyncState::default()
    })
    .expect("put sync");
    let st = s.data().sync;
    assert_eq!(st.master_id, "win_1");
    assert_eq!((st.columns, st.gap), (3, 0));
    assert!(st.slave_ids.is_empty());
    s.put_sync(SyncState {
        running: true,
        columns: 5,
        gap: 12,
        slave_ids: vec!["a".to_string()],
        ..SyncState::default()
    })
    .expect("put sync 2");
    let st = open(&dir).sync_state();
    assert_eq!((st.running, st.columns, st.gap), (true, 5, 12));
    assert_eq!(st.slave_ids, ["a"]);
}

#[test]
fn proxy_quota_exceeded_and_workspace_error_texts() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.put_quota(Quota {
        workspace_id: "default".to_string(),
        max_proxies: 1,
        ..Quota::default()
    })
    .expect("set quota");
    let p = s
        .add_proxy_quota(
            "default",
            Proxy {
                host: "h1".to_string(),
                port: 1,
                ..Proxy::default()
            },
        )
        .expect("first proxy");
    assert!(p.id.starts_with("px_"));
    assert_eq!(p.workspace_id, "default");
    assert!(p.created_at > 0 && p.updated_at > 0);
    let err = s
        .add_proxy_quota(
            "default",
            Proxy {
                host: "h2".to_string(),
                port: 1,
                ..Proxy::default()
            },
        )
        .expect_err("over quota");
    assert!(err.is_quota_exceeded());
    assert_eq!(
        err.to_string(),
        "该团队窗口额度已满，请切换团队或变更套餐（代理 1/1）"
    );
    assert_eq!(s.list_proxies().len(), 1, "超额不追加");

    // 不能手工创建 id=default。
    let err = s
        .add_workspace(Workspace {
            id: "default".to_string(),
            name: "x".to_string(),
            ..Workspace::default()
        })
        .expect_err("manual default");
    assert_eq!(err.to_string(), "不能手工创建 id 为 \"default\" 的工作空间");
    let ws = s
        .add_workspace(Workspace {
            name: "A".to_string(),
            ..Workspace::default()
        })
        .expect("add ws");
    let err = s
        .add_workspace(Workspace {
            id: ws.id.clone(),
            name: "dup".to_string(),
            ..Workspace::default()
        })
        .expect_err("dup id");
    assert_eq!(err.to_string(), format!("工作空间 id 重复: {}", ws.id));
    // PutWorkspace 改名，空 owner 不改。
    s.put_workspace(Workspace {
        id: ws.id.clone(),
        name: "A2".to_string(),
        owner: String::new(),
        ..Workspace::default()
    })
    .expect("put ws");
    let got = s.get_workspace(&ws.id).expect("ws");
    assert_eq!((got.name.as_str(), got.owner.as_str()), ("A2", "local"));
    s.put_workspace(Workspace {
        id: ws.id.clone(),
        name: "A3".to_string(),
        owner: "alice".to_string(),
        ..Workspace::default()
    })
    .expect("put ws owner");
    assert_eq!(s.get_workspace(&ws.id).expect("ws").owner, "alice");
    let err = s
        .put_workspace(Workspace {
            id: "ws_missing".to_string(),
            name: "n".to_string(),
            ..Workspace::default()
        })
        .expect_err("missing ws");
    assert!(matches!(err, StoreError::WorkspaceNotFound));
    // PutQuota 对不存在的工作空间报 NotFound。
    let err = s
        .put_quota(Quota {
            workspace_id: "ws_missing".to_string(),
            ..Quota::default()
        })
        .expect_err("quota missing ws");
    assert!(matches!(err, StoreError::WorkspaceNotFound));
    // 手工窗口写入不走 quota（Go AddWindow 无闸门；只有 AddWindowsQuota 有）。
    s.add_window(win("manual"))
        .expect("manual add bypasses quota");
    assert_eq!(s.data().windows.len(), 1);
}

#[test]
fn delete_workspace_with_empty_workspace_id_records_not_migrated() {
    // Go InWorkspace("", id) 对非 default 的 id 为 false：空串记录属于 default，不迁移。
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let ws = s
        .add_workspace(Workspace {
            name: "B".to_string(),
            ..Workspace::default()
        })
        .expect("ws");
    s.add_window(win("legacy-empty-ws"))
        .expect("legacy window with empty workspaceId");
    let (w, p, g) = s.delete_workspace(&ws.id).expect("delete");
    assert_eq!((w, p, g), (0, 0, 0));
    let got = s.data().windows;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].workspace_id, "", "不属于被删工作空间的记录不动");
    assert_eq!(s.count_windows("default"), 1);
    // 删除后重建同名不会复用已删 id。
    let ws2 = s
        .add_workspace(Workspace {
            name: "B".to_string(),
            ..Workspace::default()
        })
        .expect("ws2");
    assert_ne!(ws2.id, ws.id);
}

#[test]
fn encrypted_with_go_exported_key_roundtrip_through_file() {
    // 写一个完整 Data，用 Store 的 update 落盘，再用 whorl_model 的 relay 字符串形态验证解码。
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let w = s.add_window(win("r")).expect("add");
    let data: Data = s.data();
    assert_eq!(data.windows[0].id, w.id);
    assert_eq!(data.settings.api_key, "");
    assert_eq!(data.mail, MailConfig::default());
    assert_eq!(data.network, NetworkState::default());
    assert_eq!(data.sync, SyncState::default());
    // relay 字段以裸字符串出现在磁盘明文里 → 重新加载能被 Relay 自定义反序列化接受。
    s.update(|d| {
        d.network = NetworkState {
            mode: "relay".to_string(),
            relay: Relay {
                id: "branch-relay".to_string(),
                ..Relay::default()
            },
            updated_at: String::new(),
        };
    })
    .expect("set relay");
    let s2 = open(&dir);
    assert_eq!(s2.data().network.relay.id, "branch-relay");
    assert_eq!(s2.data().network.relay.host, "", "磁盘上只有 id");
    assert_eq!(s2.network_state().relay.host, "", "不按 ID 编造地址");
    // 触摸形态字段落盘。
    let mut tablet = win("tablet");
    tablet.touch_device_type = touch_device::TABLET.to_string();
    tablet.web_rtc = webrtc::REAL.to_string();
    tablet.canvas_random_switch = false;
    s2.add_window(tablet).expect("add tablet");
    let got = open(&dir)
        .list_windows()
        .into_iter()
        .find(|x| x.name == "tablet")
        .expect("tablet");
    assert_eq!(got.touch_device_type, "tablet");
    assert_eq!(got.web_rtc, webrtc::REAL);
    assert!(!got.canvas_random_switch);
    assert!(
        !got.max_touch_points_set,
        "MaxTouchPointsSet 是 json:\"-\" 的判别位，不落盘"
    );
}

#[test]
fn cross_handle_concurrent_updates_do_not_lose_writes() {
    let dir = TempDir::new().expect("tempdir");
    // 先初始化密钥与空库，再让多个独立 Store::open 句柄跨线程并发写。
    let _init = open(&dir);
    let path = dir.path().to_path_buf();
    let threads = 4usize;
    let per_thread = 10usize;
    let mut handles = Vec::with_capacity(threads);
    for t in 0..threads {
        let p = path.clone();
        handles.push(std::thread::spawn(move || {
            let st = Store::open(&p).expect("independent open");
            for i in 0..per_thread {
                st.add_window(win(&format!("t{t}-w{i}")))
                    .expect("concurrent add_window");
            }
        }));
    }
    for h in handles {
        h.join().expect("thread join");
    }
    let verify = open(&dir);
    assert_eq!(
        verify.list_windows().len(),
        threads * per_thread,
        "独立 Store::open 句柄并发写不应丢更新"
    );
}

#[test]
fn delete_workspace_keeps_default_quota_within_bounds() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.put_quota(Quota {
        workspace_id: "default".to_string(),
        max_windows: 1,
        max_proxies: 1,
        ..Quota::default()
    })
    .expect("set default quota");
    s.add_windows_quota("default", vec![win("d1")])
        .expect("fill default");

    let ws = s
        .add_workspace(Workspace {
            name: "overflow-src".to_string(),
            ..Workspace::default()
        })
        .expect("add ws");
    s.add_windows_quota(&ws.id, vec![win("w1"), win("w2")])
        .expect("add ws wins");

    let (moved_w, _, _) = s.delete_workspace(&ws.id).expect("delete ws");
    assert_eq!(moved_w, 2);
    let q = s.quota_of("default");
    assert_eq!(q.used_windows, 3);
    assert!(
        q.max_windows >= q.used_windows,
        "迁移后 default 配额上限应不小于实际用量: {q:?}"
    );
}

// ---- 只读内存快照缓存（Arc<Data> + metadata (len, modified) 锚点）----

#[test]
fn read_cache_hits_share_arc_and_skip_redundant_loads() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    s.add_window(win("加密窗口标记甲")).expect("add w0");

    let a = s.read_snapshot();
    let b = s.read_snapshot();
    assert!(
        std::sync::Arc::ptr_eq(&a, &b),
        "metadata 未变时重复 read_snapshot 必须命中同一 Arc"
    );
    // 磁盘密文仍然是 AES-256-GCM 信封（缓存只存内存，不改磁盘加密格式）。
    let raw = raw_main(&dir);
    assert!(!raw.contains("加密窗口标记甲"), "磁盘不得出现明文窗口名");
    let (iv, tag, body, _) = decode_b64_env(&raw);
    assert_eq!((iv.len(), tag.len()), (12, 16));
    assert!(!body.is_empty());

    // clone 句柄共享缓存与失效锚点。
    let cloned = s.clone();
    assert!(
        std::sync::Arc::ptr_eq(&a, &cloned.read_snapshot()),
        "clone 句柄必须共享同一只读缓存"
    );
}

#[test]
fn read_cache_invalidates_immediately_after_local_writes() {
    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let before = s.read_snapshot();
    let w = s.add_window(win("first")).expect("add");
    let after_add = s.read_snapshot();
    assert_eq!(after_add.windows.len(), 1);
    assert!(
        !std::sync::Arc::ptr_eq(&before, &after_add),
        "本地写入后快照必须立即更新"
    );

    s.patch_window(&w.id, |x| x.name = "second".to_string())
        .expect("patch");
    assert_eq!(s.get_window(&w.id).unwrap().name, "second");

    s.put_proxy(Proxy {
        id: "px_local".into(),
        host: "127.0.0.1".into(),
        port: 8080,
        ..Proxy::default()
    })
    .expect("put proxy");
    assert_eq!(s.list_proxies().len(), 1);
    assert_eq!(s.list_proxies()[0].id, "px_local");

    s.patch_settings(|st| st.default_os_type = "macos".to_string())
        .expect("patch settings");
    assert_eq!(s.settings().default_os_type, "macos");

    // try_update 失败时不落盘也不污染缓存。
    let cached = s.read_snapshot();
    let _ = s.try_update(|d| -> Result<(), StoreError> {
        d.windows.clear();
        Err(StoreError::Other("abort".into()))
    });
    assert_eq!(s.list_windows().len(), 1, "失败闭包的改动不得进入缓存");
    assert!(
        std::sync::Arc::ptr_eq(&cached, &s.read_snapshot()),
        "失败写操作不得替换现有缓存"
    );
}

#[test]
fn read_cache_penetrates_on_external_process_and_handle_changes() {
    let dir = TempDir::new().expect("tempdir");
    let s1 = open(&dir);
    let other_handle = open(&dir);
    let w = s1.add_window(win("v1")).expect("add");
    let cached1 = s1.read_snapshot();
    assert_eq!(cached1.windows[0].name, "v1");
    assert!(
        std::sync::Arc::ptr_eq(&cached1, &s1.read_snapshot()),
        "外部写入前必须命中缓存"
    );

    // 独立句柄（独立锁、独立缓存）写盘 → s1 下次读取由 metadata 变化穿透。
    other_handle
        .patch_window(&w.id, |x| x.name = "from-other-handle".to_string())
        .expect("other patch");
    assert_eq!(
        s1.get_window(&w.id).unwrap().name,
        "from-other-handle",
        "独立 Store 句柄写盘后必须立刻穿透缓存"
    );

    // 模拟外部进程用**同一密钥**原子替换文件（其他目录复制的文件密钥不同，按设计不能跨目录解密）。
    let other_same_key = open(&dir);
    let tmp_main = dir.path().join("external-tmp.json");
    fs::copy(dir.path().join(FILE_STORE), &tmp_main).expect("copy encrypted file");
    other_same_key
        .add_window(win("external-proc-win"))
        .expect("other add ext");
    other_same_key
        .patch_settings(|st| st.theme = "external-dark".to_string())
        .expect("other set theme");
    // 把 other_same_key 刚写好的密文用旧副本（w 的 v1）替换再换回来，强制不同 len/mtime。
    fs::rename(
        dir.path().join(FILE_STORE),
        dir.path().join("moved-aside.json"),
    )
    .expect("move aside");
    other_same_key
        .add_window(win("external-second-marker-1234567890-extra-bytes"))
        .expect("other add longer");
    fs::rename(
        dir.path().join(FILE_STORE),
        dir.path().join("pending-external.json"),
    )
    .expect("rename new main");
    fs::rename(
        dir.path().join("moved-aside.json"),
        dir.path().join(FILE_STORE),
    )
    .expect("restore");
    let _ = s1.read_snapshot();
    fs::rename(
        dir.path().join("pending-external.json"),
        dir.path().join(FILE_STORE),
    )
    .expect("atomic replace back");
    let _ = tmp_main;

    let snap = s1.read_snapshot();
    assert!(
        snap.windows.iter().any(|x| x.name == "external-proc-win"),
        "外部进程替换密文文件后 metadata 变化必须穿透重新解密读盘"
    );
    assert_eq!(snap.settings.theme, "external-dark");

    // 外部直接覆写内容（不经 Store）：用 new 窗口内容增加字节长度，确保 len 必变。
    other_same_key
        .add_window(win("external-again-with-much-longer-name-0123456789abcdef"))
        .expect("other add 2");
    assert!(
        s1.read_snapshot()
            .windows
            .iter()
            .any(|x| x.name.starts_with("external-again")),
        "外部再次写入主文件后必须读到最新数据"
    );
}

#[test]
fn read_cache_multi_thread_concurrent_reads_and_writes_are_consistent() {
    use std::sync::{Arc, Barrier};

    let dir = TempDir::new().expect("tempdir");
    let s = Arc::new(open(&dir));
    for i in 0..10 {
        s.add_window(win(&format!("seed-{i}"))).expect("seed add");
    }

    let barrier = Arc::new(Barrier::new(9));
    let mut handles = Vec::new();
    for t in 0..8 {
        let st = Arc::clone(&s);
        let bar = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            bar.wait();
            for _ in 0..120 {
                let snap = st.read_snapshot();
                // 同一 Arc 快照必须自洽（不撕裂、seq 不重复、不回退到 10 条以下）。
                assert!(snap.windows.len() >= 10, "并发读不能看到丢失写入的快照");
                let seqs: std::collections::HashSet<i64> =
                    snap.windows.iter().map(|w| w.seq).collect();
                assert_eq!(
                    seqs.len(),
                    snap.windows.len(),
                    "seq 由 store 分配，快照内不允许重复 seq"
                );
                // 写进行中两次独立读取之间允许有新增；只要求第二次读到的条数 >= 第一次。
                let n1 = st.list_windows().len();
                let n2 = st.list_windows().len();
                assert!(n2 >= n1, "并发单写者下读取条数不得回退: {n1} -> {n2}");
                if t % 2 == 0 {
                    let first_id = snap.windows[0].id.clone();
                    assert!(st.get_window(&first_id).is_some());
                }
            }
        }));
    }
    {
        let st = Arc::clone(&s);
        let bar = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            bar.wait();
            for i in 0..20 {
                st.add_window(win(&format!("concurrent-{i}")))
                    .expect("concurrent add");
            }
        }));
    }
    for h in handles {
        h.join().expect("join");
    }
    assert_eq!(s.list_windows().len(), 30);
    assert_eq!(open(&dir).list_windows().len(), 30, "磁盘与内存快照一致");
}

#[test]
fn auth_api_key_handles_writes_cross_process_rotation_and_corruption() {
    let dir = TempDir::new().expect("tempdir");
    let s1 = open(&dir);
    let key1 = s1.ensure_api_key().expect("ensure key");
    assert_eq!(s1.auth_api_key().expect("warm after ensure"), key1);

    // 进程内无关写入刷新 auth_cache 后仍返回当前 key。
    s1.add_window(win("post-write-auth")).expect("add window");
    assert_eq!(s1.auth_api_key().expect("warm after write"), key1);

    // 跨进程轮换并强制还原 mtime，且新旧 key 等长（长度不变）：必须立即穿透并返回新 key。
    let path = dir.path().join(FILE_STORE);
    let old_meta = fs::metadata(&path).expect("meta");
    let old_mtime = old_meta.modified().expect("mtime");
    let old_len = old_meta.len();

    let s2 = open(&dir);
    let key2 = s2.reset_api_key().expect("reset key from other handle");
    assert_ne!(key1, key2);
    assert_eq!(key1.len(), key2.len());
    fs::File::options()
        .write(true)
        .open(&path)
        .expect("open for mtime")
        .set_modified(old_mtime)
        .expect("restore mtime");
    // 确认文件长度可能相同（相同毫秒或接近长度）且 mtime 完全还原。
    let _ = old_len;
    assert_eq!(
        s1.auth_api_key().expect("cross-process rotation"),
        key2,
        "跨进程轮换即使 mtime 未变也必须立即生效"
    );

    // 主文件损坏时即使 auth_cache 已热且 .previous 完好，也必须 fail-closed（绝不回退）。
    assert!(dir.path().join(FILE_PREVIOUS).exists());
    fs::write(&path, b"{corrupt").expect("corrupt main");
    assert!(
        s1.auth_api_key().is_err(),
        "主文件损坏时 auth_api_key 必须报错，不能复用旧缓存或 .previous"
    );

    // 主文件缺失时同样 fail-closed。
    fs::remove_file(&path).expect("remove main");
    assert!(
        s1.auth_api_key().is_err(),
        "主文件缺失时 auth_api_key 必须报错"
    );
}

#[test]
fn auth_api_key_reads_legacy_uppercase_settings_and_apikey() {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::{Aes256Gcm, Key, Nonce};

    let dir = TempDir::new().expect("tempdir");
    let s = open(&dir);
    let _ = s.ensure_api_key().expect("init key file");

    // 用当前 store 的对称密钥手工加密一份旧版大写键名的明文 JSON。
    #[cfg(not(windows))]
    let raw_key = fs::read(dir.path().join(FILE_KEY)).expect("read key");
    #[cfg(windows)]
    let raw_key = whorl_store::unprotect_key(
        &fs::read(dir.path().join(whorl_store::FILE_KEY_DPAPI)).expect("read dpapi key"),
    )
    .expect("unprotect key");

    let key_arr: [u8; 32] = raw_key[..32].try_into().expect("32-byte key");
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(key_arr));
    let iv = [7u8; 12];
    let plain = br#"{"Windows":[{"ID":"win_1","Name":"legacy"}],"Settings":{"ApiKey":"whorl_legacy_upper_key"}}"#;
    let sealed = cipher
        .encrypt(
            &Nonce::from(iv),
            Payload {
                msg: plain,
                aad: &[],
            },
        )
        .expect("encrypt");
    let (body, tag) = sealed.split_at(sealed.len() - 16);
    let envelope = serde_json::json!({
        "iv": BASE64.encode(iv),
        "authTag": BASE64.encode(tag),
        "data": BASE64.encode(body),
        "version": 1,
    });
    fs::write(
        dir.path().join(FILE_STORE),
        serde_json::to_vec_pretty(&envelope).unwrap(),
    )
    .expect("write legacy envelope");

    assert_eq!(
        s.auth_api_key().expect("decode legacy uppercase key"),
        "whorl_legacy_upper_key"
    );
}

#[test]
fn add_windows_with_proxy_commits_batch_in_single_persist() {
    let dir = TempDir::new().unwrap();
    let s = open(&dir);

    let before_empty = s.persist_count();
    assert!(
        s.add_windows_with_proxy(Vec::new(), None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        s.persist_count(),
        before_empty,
        "空批量且无代理不得触发落盘"
    );

    let batch: Vec<Window> = (1..=10).map(|i| win(&format!("batch-{i}"))).collect();
    let px = Proxy {
        id: "px_batch_1".into(),
        host: "127.0.0.1".into(),
        port: 8080,
        ..Proxy::default()
    };
    let before = s.persist_count();
    let saved = s.add_windows_with_proxy(batch, Some(px)).unwrap();
    assert_eq!(
        s.persist_count(),
        before + 1,
        "10 个窗口 + 1 个代理必须只落盘一次"
    );
    assert_eq!(saved.len(), 10);
    for (idx, w) in saved.iter().enumerate() {
        assert_eq!(w.seq, i64::try_from(idx + 1).unwrap());
        assert!(w.id.starts_with("win_"));
        assert_eq!(w.proxy_id, "px_batch_1");
        assert_eq!(w.status, "idle");
        assert!(w.created_at > 0 && w.updated_at >= w.created_at);
    }

    // 重复代理 ID 必须整批回滚且不落盘。
    let dup = Proxy {
        id: "px_batch_1".into(),
        ..Proxy::default()
    };
    let before_fail = s.persist_count();
    assert!(
        s.add_windows_with_proxy(vec![win("dup-1"), win("dup-2")], Some(dup))
            .is_err()
    );
    assert_eq!(s.persist_count(), before_fail, "失败事务不得落盘");
    assert_eq!(open(&dir).list_windows().len(), 10);
    assert_eq!(open(&dir).list_proxies().len(), 1);
}

#[test]
fn add_proxies_commits_batch_in_single_persist_and_skips_duplicates() {
    let dir = TempDir::new().unwrap();
    let s = open(&dir);

    let before_empty = s.persist_count();
    assert!(s.add_proxies(Vec::new()).unwrap().is_empty());
    assert_eq!(s.persist_count(), before_empty, "空代理列表不得落盘");

    let proxies = vec![
        Proxy {
            id: "px_dup".into(),
            host: "10.0.0.1".into(),
            port: 8001,
            ..Proxy::default()
        },
        Proxy {
            id: "px_dup".into(),
            host: "10.0.0.2".into(),
            port: 8002,
            ..Proxy::default()
        },
        Proxy {
            host: "10.0.0.3".into(),
            port: 8003,
            ..Proxy::default()
        },
    ];
    let before = s.persist_count();
    let added = s.add_proxies(proxies).unwrap();
    assert_eq!(s.persist_count(), before + 1, "批量导入代理只落盘一次");
    assert_eq!(added.len(), 2, "重复 ID 跳过，其余合法代理正常落盘");
    assert_eq!(added[0].id, "px_dup");
    assert!(added[1].id.starts_with("px_"));
    assert_eq!(open(&dir).list_proxies().len(), 2);
}
