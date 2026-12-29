//! `Store` 窗口回收站（软删除 / 恢复 / 彻底删除 / 清空）与 `deleted_at` 序列化兼容测试。

use serde_json::json;
use tempfile::TempDir;
use whorl_model::defaults::default_window_fingerprint;
use whorl_model::{Window, os_type, status};
use whorl_store::{Data, Store};

fn win(name: &str) -> Window {
    let mut w = default_window_fingerprint(os_type::WINDOWS);
    w.name = name.to_string();
    w.remark = format!("备注-{name}");
    w.seed = 4242;
    w.proxy_id = "px_trash_keep".to_string();
    w
}

fn ids_of(ws: &[Window]) -> Vec<&str> {
    ws.iter().map(|w| w.id.as_str()).collect()
}

#[test]
fn deleted_at_json_omits_zero_and_round_trips_nonzero() {
    assert_eq!(Window::JSON_KEYS.last(), Some(&"deletedAt"));

    let w = win("normal");
    assert_eq!(w.deleted_at, 0);
    let v = serde_json::to_value(&w).expect("serialize normal window");
    assert!(v.get("deletedAt").is_none(), "零值 deletedAt 必须省略: {v}");

    // 缺键与 null 均按零值处理。
    let missing: Window = serde_json::from_value(json!({"id": "win_x", "name": "x"})).unwrap();
    assert_eq!(missing.deleted_at, 0);
    let null_val: Window =
        serde_json::from_value(json!({"id": "win_x", "name": "x", "deletedAt": null})).unwrap();
    assert_eq!(null_val.deleted_at, 0);

    // 非零值序列化与往返。
    let mut trashed = w.clone();
    trashed.deleted_at = 1_800_000_000_123_i64;
    let tv = serde_json::to_value(&trashed).expect("serialize trashed window");
    assert_eq!(tv["deletedAt"], json!(1_800_000_000_123_i64));
    let back: Window = serde_json::from_value(tv).expect("deserialize trashed window");
    assert_eq!(back, trashed);

    // Data 落盘形状同样省略零值。
    let data = Data {
        windows: vec![w.clone(), trashed.clone()],
        ..Data::default()
    };
    let dv = serde_json::to_value(&data).unwrap();
    assert!(dv["windows"][0].get("deletedAt").is_none());
    assert_eq!(dv["windows"][1]["deletedAt"], json!(1_800_000_000_123_i64));
    let dback: Data = serde_json::from_value(dv).unwrap();
    assert_eq!(dback.windows[0].deleted_at, 0);
    assert_eq!(dback.windows[1].deleted_at, 1_800_000_000_123_i64);
}

#[test]
fn trash_window_soft_deletes_once_and_persists() {
    let dir = TempDir::new().expect("tempdir");
    let store = Store::open(dir.path()).expect("open store");

    let mut input = win("待删");
    input.status = status::RUNNING.to_string();
    let saved = store.add_window(input).expect("add window");

    let ts = 1_800_000_111_222;
    let (trashed, ok) = store.trash_window(&saved.id, ts).expect("trash");
    assert!(ok);
    let trashed = trashed.expect("Some window");
    assert_eq!(trashed.deleted_at, ts);
    assert_eq!(trashed.updated_at, ts);
    assert_eq!(trashed.status, status::IDLE);
    assert_eq!(trashed.seq, saved.seq);
    assert_eq!(trashed.seed, saved.seed);
    assert_eq!(trashed.proxy_id, "px_trash_keep");
    assert_eq!(trashed.remark, saved.remark);

    // 重复移入返回 (None, false)，且不覆盖首次 deleted_at。
    let (again, ok_again) = store
        .trash_window(&saved.id, ts + 999)
        .expect("trash again");
    assert!(!ok_again && again.is_none());
    assert_eq!(store.get_window_any(&saved.id).unwrap().deleted_at, ts);

    // 不存在 id 返回 (None, false)。
    let (missing, ok_missing) = store
        .trash_window("win_missing", ts)
        .expect("trash missing");
    assert!(!ok_missing && missing.is_none());

    // 加密落盘重开后仍在回收站。
    drop(store);
    let reopened = Store::open(dir.path()).expect("reopen store");
    assert!(reopened.get_window(&saved.id).is_none());
    assert_eq!(
        reopened.get_window_any(&saved.id).map(|w| w.deleted_at),
        Some(ts)
    );
}

#[test]
fn list_and_get_distinguish_active_and_trashed() {
    let dir = TempDir::new().expect("tempdir");
    let store = Store::open(dir.path()).expect("open store");

    let a = store.add_window(win("a")).unwrap();
    let b = store.add_window(win("b")).unwrap();
    let c = store.add_window(win("c")).unwrap();
    let d = store.add_window(win("d")).unwrap();

    // 制造相同 deleted_at 以校验同值按 seq 降序。
    store.trash_window(&b.id, 2_000).unwrap();
    store.trash_window(&c.id, 2_000).unwrap();
    store.trash_window(&d.id, 3_000).unwrap();

    assert_eq!(ids_of(&store.list_windows()), vec![a.id.as_str()]);
    assert!(store.get_window(&b.id).is_none());
    assert!(store.get_window(&d.id).is_none());
    assert_eq!(store.get_window(&a.id).unwrap().id, a.id);

    assert_eq!(
        store
            .list_all_windows()
            .iter()
            .map(|w| w.seq)
            .collect::<Vec<_>>(),
        vec![a.seq, b.seq, c.seq, d.seq]
    );
    assert_eq!(store.list_all_windows().len(), 4);
    assert_eq!(
        store.get_window_any(&b.id).map(|w| w.deleted_at),
        Some(2_000)
    );
    assert!(store.get_window_any("win_nope").is_none());

    assert_eq!(
        ids_of(&store.list_trashed_windows()),
        vec![d.id.as_str(), c.id.as_str(), b.id.as_str()]
    );
}

#[test]
fn restore_windows_restores_only_trashed_and_keeps_fields() {
    let dir = TempDir::new().expect("tempdir");
    let store = Store::open(dir.path()).expect("open store");

    let a = store.add_window(win("a")).unwrap();
    let b = store.add_window(win("b")).unwrap();
    let c = store.add_window(win("c")).unwrap();

    store.trash_window(&b.id, 5_000).unwrap();
    store.trash_window(&c.id, 6_000).unwrap();

    // ids 混入正常窗口、不存在 id 与重复 id，均只恢复命中的回收站窗口一次。
    let ids = vec![
        b.id.clone(),
        a.id.clone(),
        "win_missing".to_string(),
        b.id.clone(),
    ];
    let restored = store.restore_windows(&ids).expect("restore");
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].id, b.id);
    assert_eq!(restored[0].deleted_at, 0);
    assert_eq!(restored[0].status, status::IDLE);
    assert_eq!(restored[0].seq, b.seq);
    assert_eq!(restored[0].proxy_id, b.proxy_id);
    assert_eq!(restored[0].seed, b.seed);
    assert!(restored[0].updated_at >= b.updated_at);

    // 正常窗口 a 不在 ids 且未被误改，c 未被恢复。
    assert_eq!(store.get_window(&a.id).unwrap(), a);
    assert_eq!(store.get_window(&b.id).unwrap().seq, b.seq);
    assert!(store.get_window(&c.id).is_none());

    drop(store);
    let reopened = Store::open(dir.path()).expect("reopen store");
    assert_eq!(reopened.list_windows().len(), 2);
    assert_eq!(
        ids_of(&reopened.list_trashed_windows()),
        vec![c.id.as_str()]
    );
}

#[test]
fn purge_and_empty_trash_never_remove_normal_windows() {
    let dir = TempDir::new().expect("tempdir");
    let store = Store::open(dir.path()).expect("open store");

    let a = store.add_window(win("a")).unwrap();
    let b = store.add_window(win("b")).unwrap();
    let c = store.add_window(win("c")).unwrap();
    let d = store.add_window(win("d")).unwrap();

    store.trash_window(&b.id, 100).unwrap();
    store.trash_window(&c.id, 200).unwrap();

    // purge 同时传入正常窗口 id 与不存在 id：绝不误删正常窗口。
    let purged = store
        .purge_trashed_windows(&[b.id.clone(), a.id.clone(), "win_missing".to_string()])
        .expect("purge");
    assert_eq!(ids_of(&purged), vec![b.id.as_str()]);
    assert!(store.get_window_any(&b.id).is_none());
    assert_eq!(store.get_window(&a.id).unwrap().id, a.id);
    assert_eq!(store.get_window(&d.id).unwrap().id, d.id);
    assert_eq!(ids_of(&store.list_trashed_windows()), vec![c.id.as_str()]);

    // 再移入 a，清空回收站只删回收站项，保留正常窗口 d。
    store.trash_window(&a.id, 300).unwrap();
    let emptied = store.empty_trash().expect("empty trash");
    assert_eq!(emptied.len(), 2);
    let emptied_ids = ids_of(&emptied);
    assert!(emptied_ids.contains(&c.id.as_str()) && emptied_ids.contains(&a.id.as_str()));

    assert!(store.list_trashed_windows().is_empty());
    assert_eq!(ids_of(&store.list_windows()), vec![d.id.as_str()]);
    assert_eq!(store.list_all_windows().len(), 1);
    assert!(store.empty_trash().unwrap().is_empty());
    assert!(store.purge_trashed_windows(&[]).unwrap().is_empty());

    // 旧 delete_window 保持原物理删除语义（可删正常窗口与回收站窗口）。
    assert!(store.delete_window(&d.id).unwrap());
    assert!(store.get_window_any(&d.id).is_none());
    assert!(!store.delete_window(&d.id).unwrap());
}
