//! 扩展包管理：zip / crx 解包、路径穿越防护、Web Store 下载、限额（Go `internal/extmgr` 的直译）。
//!
//! 落盘布局：`<home>/extensions/<id>/` —— 解包后的目录，直接喂给 `--load-extension`。

pub mod extmgr;

pub use extmgr::{
    ALLOWED_EXT, BLOCKED_EXT, DIR_NAME, DownloadResult, ERR_BAD_PACKAGE, ErrBadPackage, ExtError,
    LocalImport, MAX_ENTRIES, MAX_PACKAGE_BYTES, MAX_PATH_LEN, MAX_UNPACKED_BYTES, Manifest,
    Options, Unpacked, WEBSTORE_DETAIL_URL, WEBSTORE_URL, check_entry_name, crx_id_for_dir,
    dir_for, dir_size, download_url, download_web_store, home as ext_home, home, id_for_path,
    import_local_dir, mime_by_ext, pick_icon, remove, resolve_msg, strip_crx, strip_json_comments,
    unpack, valid_id, valid_web_store_id, webstore_detail_url, webstore_status_note, webstore_url,
};
