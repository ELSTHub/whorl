//! 加密存储：main-store.json + 密钥（Windows 为 DPAPI 保护的 main-store.key.dpapi，其余平台为 main-store.key），
//! AES-256-GCM 信封 {iv, authTag, data} 三段 base64，原子写与 .previous 回落。
//!
//! 对应 Go `internal/store`。公共入口是 [`Store`]：`open` / `data` / `update` / `with_data`，
//! 以及 API key 的 `api_key` / `ensure_api_key` / `reset_api_key` / `touch_api_key`。
//! 领域读写全部经 `data` / `update` 闭包完成（`Data` 的字段名与 Go 逐字对应）。
//!
//! 并发模型：写路径（`update` / `try_update`）仍由进程内 `Mutex` 与
//! `<home>/main-store.json.lock` 排它文件锁串行，并在锁内从磁盘重载；
//! 只读路径（`read_snapshot` / `with_data`）走 `Arc<Data>` + `RwLock` 进程内缓存，
//! 以 `main-store.json` 的 `(len, modified)` 为失效锚点，锚点不变直接命中内存，
//! 外部进程改盘导致 metadata 变化或进程内写盘成功时立即重新读盘 / 原子更新缓存。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use whorl_model::defaults::{default_network_state, default_quota, default_window_fingerprint};
use whorl_model::workspace::role;
use whorl_model::{
    Account, Extension, Group, LOCAL_OWNER, LogEntry, Member, ModelError, NetworkState, Proxy,
    Quota, Relay, Run, Script, Settings, Step, SyncState, WORKSPACE_DEFAULT_ID,
    WORKSPACE_DEFAULT_NAME, Window, WindowTemplate, Workspace, canonicalize_keys, network, status,
};

mod accounts;
#[cfg(windows)]
mod dpapi_windows;
mod extensions;
mod lock;
pub mod paths;
mod rpa;
mod workspaces;

#[cfg(windows)]
pub use dpapi_windows::{protect_key, unprotect_key};
pub use workspaces::{filter_groups, filter_proxies, filter_windows};

/// 主存储文件名（照抄原产品）。
pub const FILE_STORE: &str = "main-store.json";
/// 写入中的临时文件。
pub const FILE_TMP: &str = "main-store.json.tmp";
/// 上一版备份。
pub const FILE_PREVIOUS: &str = "main-store.json.previous";
/// 跨进程读写锁文件。
pub const FILE_LOCK: &str = "main-store.json.lock";
/// 密钥文件名。
pub const FILE_KEY: &str = "main-store.key";
/// Windows DPAPI 保护后的密钥文件名。
#[cfg(windows)]
pub const FILE_KEY_DPAPI: &str = "main-store.key.dpapi";
/// Windows 升级迁移旧数据目录后写入的一次性标记文件（内容为旧数据目录绝对路径）。
pub const FILE_MIGRATED_FROM: &str = ".migrated-from";
pub const FILE_CENTER_DEFAULT_APPLIED: &str = ".center-default-applied";
/// api-key 前缀。
pub const KEY_PREFIX: &str = "whorl_";

const NONCE_BYTES: usize = 12;
const TAG_BYTES: usize = 16;
const KEY_BYTES: usize = 32;
const ENVELOPE_VERSION: i64 = 1;

/// 磁盘上的信封格式：`iv` / `authTag` / `data` 三段 base64，`version` 恒为 1。
///
/// 反序列化是手写的（不 derive），对齐 Go `json.Unmarshal(raw, &env)` 的三条口径：
/// 1. 键名精确优先、其次大小写不敏感 —— `IV` / `AuthTag` / `Data` / `Version` 都能解；
/// 2. 缺键 = 零值 —— 老库没有 `version` 键照常解密（Go 解析后完全不校验它）；
/// 3. `null` = 零值；只有类型不符才报错（Go 返回 `UnmarshalTypeError`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Envelope {
    /// 12 字节 GCM nonce 的 base64。
    pub iv: String,
    /// 16 字节 GCM tag 的 base64（从 RustCrypto 输出的 `ct‖tag` 尾部拆出）。
    #[serde(rename = "authTag")]
    pub auth_tag: String,
    /// 密文（不含 tag）的 base64。
    pub data: String,
    /// 信封版本，新建时写 1。Go 侧是 `int` 且不参与校验，所以用 `i64` 不设范围
    /// （`-1` / `4294967296` 都能读），落盘恒写 1。
    pub version: i64,
}

impl Envelope {
    /// 全部 json 键（供大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &["iv", "authTag", "data", "version"];
}

/// Go 口径的中间形态：每个字段都是 `Option`（缺键 / `null` → `None` → 零值）。
#[derive(Deserialize)]
struct RawEnvelope {
    #[serde(default)]
    iv: Option<String>,
    #[serde(default, rename = "authTag")]
    auth_tag: Option<String>,
    #[serde(default)]
    data: Option<String>,
    #[serde(default)]
    version: Option<i64>,
}

impl<'de> Deserialize<'de> for Envelope {
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let mut v = Value::deserialize(d)?;
        canonicalize_keys(&mut v, Envelope::JSON_KEYS);
        let raw: RawEnvelope =
            serde_json::from_value(v).map_err(<D::Error as serde::de::Error>::custom)?;
        Ok(Envelope {
            iv: raw.iv.unwrap_or_default(),
            auth_tag: raw.auth_tag.unwrap_or_default(),
            data: raw.data.unwrap_or_default(),
            version: raw.version.unwrap_or_default(),
        })
    }
}

/// 本机保存的 IMAP 配置（密码随载荷加密）。对应 Go `store.MailConfig`。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MailConfig {
    /// IMAP 主机。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub host: String,
    /// IMAP 端口。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub port: i64,
    /// 登录名。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub username: String,
    /// 密码（整份载荷加密）。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub password: String,
    /// 是否 TLS。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub tls: bool,
    /// 是否跳过证书校验。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub insecure: bool,
    /// 邮箱文件夹。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub mailbox: String,
    /// 更新时间（unix 毫秒）。
    #[serde(
        default,
        rename = "updatedAt",
        deserialize_with = "whorl_model::null_as_default"
    )]
    pub updated_at: i64,
}

impl MailConfig {
    /// 全部 json 键（供大小写不敏感归一）。
    pub const JSON_KEYS: &'static [&'static str] = &[
        "host",
        "port",
        "username",
        "password",
        "tls",
        "insecure",
        "mailbox",
        "updatedAt",
    ];
}

/// [`Data`] 的全部 json 键（供大小写不敏感归一）。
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
    "templates",
    "seq",
    "updatedAt",
];

/// 模拟 Go `encoding/json` 的"键名不区分大小写"，对整棵 [`Data`] 树逐层归一。
///
/// Go 解码时每一层都生效（精确匹配优先，其次大小写不敏感），serde 则完全区分；
/// 而 [`Data`] 的每个字段都带 `#[serde(default)]` —— 于是 `Windows` / `Name` /
/// `Seed` / `ApiKey` 这类键会被当成**未知键静默丢弃**，得到一份全零 Data，
/// 且不报任何错。下一次 `update` 就把零值落盘，原数据被覆盖。
///
/// 只在读盘路径用：写盘由 `persist` 走 `to_vec`，键名已经是规范拼写。
fn canonicalize_data(v: &mut Value) {
    canonicalize_keys(v, DATA_KEYS);
    let Some(map) = v.as_object_mut() else {
        return;
    };

    // 顶层集合：逐元素按各自类型的键表归一。
    for (field, keys) in [
        ("windows", Window::JSON_KEYS),
        ("proxies", Proxy::JSON_KEYS),
        ("groups", Group::JSON_KEYS),
        ("accounts", Account::JSON_KEYS),
        ("extensions", Extension::JSON_KEYS),
        ("scripts", Script::JSON_KEYS),
        ("runs", Run::JSON_KEYS),
        ("workspaces", Workspace::JSON_KEYS),
        ("members", Member::JSON_KEYS),
        ("quotas", Quota::JSON_KEYS),
        ("templates", WindowTemplate::JSON_KEYS),
    ] {
        if let Some(Value::Array(items)) = map.get_mut(field) {
            for item in items.iter_mut() {
                canonicalize_keys(item, keys);
            }
        }
    }

    // 第二层：Script.steps / Run.logs。
    if let Some(Value::Array(scripts)) = map.get_mut("scripts") {
        for s in scripts.iter_mut() {
            if let Some(Value::Array(steps)) = s.as_object_mut().and_then(|m| m.get_mut("steps")) {
                for st in steps.iter_mut() {
                    canonicalize_keys(st, Step::JSON_KEYS);
                }
            }
        }
    }
    if let Some(Value::Array(runs)) = map.get_mut("runs") {
        for r in runs.iter_mut() {
            if let Some(Value::Array(logs)) = r.as_object_mut().and_then(|m| m.get_mut("logs")) {
                for lg in logs.iter_mut() {
                    canonicalize_keys(lg, LogEntry::JSON_KEYS);
                }
            }
        }
    }

    // 顶层单例对象。
    if let Some(settings) = map.get_mut("settings") {
        canonicalize_keys(settings, Settings::JSON_KEYS);
    }
    if let Some(sync) = map.get_mut("sync") {
        canonicalize_keys(sync, SyncState::JSON_KEYS);
    }
    if let Some(mail) = map.get_mut("mail") {
        canonicalize_keys(mail, MailConfig::JSON_KEYS);
    }
    if let Some(net) = map.get_mut("network") {
        canonicalize_keys(net, NetworkState::JSON_KEYS);
        if let Some(relay) = net.as_object_mut().and_then(|m| m.get_mut("relay")) {
            canonicalize_keys(relay, Relay::JSON_KEYS);
        }
    }
}

/// 解密后的顶层数据域，字段名与 Go `store.Data` 的 json tag 逐字一致。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Data {
    /// 浏览器环境。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub windows: Vec<Window>,
    /// 代理。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub proxies: Vec<Proxy>,
    /// 分组。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub groups: Vec<Group>,
    /// 窗口环境模板（旧库缺字段时默认空 Vec，空集合不落盘以保持历史库字节形状兼容）。
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "whorl_model::null_to_empty"
    )]
    pub templates: Vec<WindowTemplate>,
    /// 平台账号池。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub accounts: Vec<Account>,
    /// 扩展元数据。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub extensions: Vec<Extension>,
    /// RPA 脚本。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub scripts: Vec<Script>,
    /// RPA 运行记录。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub runs: Vec<Run>,
    /// 工作空间。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub workspaces: Vec<Workspace>,
    /// 工作空间成员。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub members: Vec<whorl_model::Member>,
    /// 工作空间额度。
    #[serde(default, deserialize_with = "whorl_model::null_to_empty")]
    pub quotas: Vec<Quota>,
    /// 邮件配置。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub mail: MailConfig,
    /// 全局设置。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub settings: Settings,
    /// 多窗口同步配置。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub sync: SyncState,
    /// 网络接入配置。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub network: NetworkState,
    /// 窗口序号分配器。
    #[serde(default, deserialize_with = "whorl_model::null_as_default")]
    pub seq: i64,
    /// 最后落盘时间（unix 毫秒）。
    #[serde(
        default,
        rename = "updatedAt",
        deserialize_with = "whorl_model::null_as_default"
    )]
    pub updated_at: i64,
}

/// store 层错误。变体文案逐字对应 Go；`Io` / `Json` 保留底层错误链。
#[derive(Debug, Error)]
pub enum StoreError {
    /// Go `errors.New("store: 数据目录为空")`。
    #[error("store: 数据目录为空")]
    EmptyDir,
    /// Go `fmt.Errorf("store: 建目录失败: %w", err)`。
    #[error("store: 建目录失败: {0}")]
    CreateDir(#[source] std::io::Error),
    /// Go `fmt.Errorf("store: 生成密钥失败: %w", err)`。
    #[error("store: 生成密钥失败: {0}")]
    GenerateKey(#[source] getrandom::Error),
    /// Go `fmt.Errorf("store: 写密钥失败: %w", err)`。
    #[error("store: 写密钥失败: {0}")]
    WriteKey(#[source] std::io::Error),
    /// Windows DPAPI 保护或解保护失败、或解出的密钥长度不是 32 字节。
    #[cfg(windows)]
    #[error("store: 密钥保护失败: {0}")]
    KeyProtect(String),
    /// 读写文件失败（Go 直接返回 `os` 错误）。
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// JSON 编解码失败（Go 直接返回 `encoding/json` 错误）。
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// 信封字段 base64 解码失败（Go 返回 `base64.CorruptInputError`）。
    #[error("{0}")]
    Base64(String),
    /// GCM 认证失败或 nonce 长度不对（Go 返回 `cipher: message authentication failed`）。
    #[error("cipher: message authentication failed")]
    Decrypt,
    /// Go `ErrCorrupt`：主文件与备份均不可读。`detail` 是 Go 外层文案。
    #[error("store 解密失败（主文件与备份均不可读: {0}）")]
    Corrupt(String),
    /// 闭包或领域校验返回的错误（Go 里 `Update` 直接透传 `fn` 的 error）。
    #[error(transparent)]
    Model(#[from] ModelError),
    /// Go `ErrQuotaExceeded` 带上下文的包装。
    #[error("{0}")]
    QuotaExceeded(String),
    /// Go `ErrWorkspaceNotFound`。
    #[error("工作空间不存在")]
    WorkspaceNotFound,
    /// 其他业务错误（逐字照抄 Go `fmt.Errorf` 文本）。
    #[error("{0}")]
    Other(String),
}

impl StoreError {
    /// 是否为额度用尽错误（对应 Go `errors.Is(err, ErrQuotaExceeded)`）。
    #[must_use]
    pub fn is_quota_exceeded(&self) -> bool {
        matches!(self, Self::QuotaExceeded(_))
    }
}

/// `main-store.json` 的文件身份锚点：`(字节长度, 修改时间)`。
#[derive(Debug, Clone, PartialEq, Eq)]
enum FileStamp {
    Present(u64, std::time::SystemTime),
    Missing,
    /// 读不到 mtime 或读取前后 metadata 不一致：永不命中缓存，下次读取强制重载。
    Unstable,
}

fn file_stamp(path: &Path) -> FileStamp {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => match m.modified() {
            Ok(mtime) => FileStamp::Present(m.len(), mtime),
            Err(_) => FileStamp::Unstable,
        },
        _ => FileStamp::Missing,
    }
}

struct ReadCacheEntry {
    stamp: FileStamp,
    data: Arc<Data>,
}

struct AuthCacheEntry {
    encrypted: Vec<u8>,
    key: String,
}

/// 加密存储句柄。`Clone` 共享同一把进程内互斥锁与只读快照缓存，跨句柄 / 跨进程通过
/// `<home>/main-store.json.lock` 排它文件锁串行。
pub struct Store {
    dir: PathBuf,
    key: [u8; KEY_BYTES],
    gate: std::sync::Arc<Mutex<()>>,
    /// 最近一次成功加载 / 落盘的副本（对应 Go 的内存副本 `s.data`），用于主文件暂时不可读时兜底。
    last_good: std::sync::Arc<Mutex<Option<Arc<Data>>>>,
    /// 只读内存缓存（`Arc<Data>` 只读共享，永不原地修改；metadata 锚点校验失效）。
    read_cache: std::sync::Arc<RwLock<Option<ReadCacheEntry>>>,
    auth_cache: Arc<RwLock<Option<AuthCacheEntry>>>,
    /// 本进程内成功落盘次数（跨克隆共享，用于观测与批量写回归测试）。
    persist_count: Arc<AtomicU64>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Clone for Store {
    fn clone(&self) -> Self {
        Self {
            dir: self.dir.clone(),
            key: self.key,
            gate: std::sync::Arc::clone(&self.gate),
            last_good: std::sync::Arc::clone(&self.last_good),
            read_cache: std::sync::Arc::clone(&self.read_cache),
            auth_cache: Arc::clone(&self.auth_cache),
            persist_count: Arc::clone(&self.persist_count),
        }
    }
}

impl Store {
    /// 打开（必要时创建）数据目录与密钥文件，加载主存储。
    ///
    /// 加载顺序：`main-store.json` → `main-store.json.previous` → 空库（带 default 工作空间）。
    /// 主文件损坏且备份可用时回写一份新的主文件；两者都不可读返回 [`StoreError::Corrupt`]。
    ///
    /// # Errors
    /// 目录/密钥/文件 IO 失败、密文认证失败、JSON 损坏等。
    pub fn open(home: &Path) -> Result<Store, StoreError> {
        if home.as_os_str().is_empty() {
            return Err(StoreError::EmptyDir);
        }
        fs::create_dir_all(home).map_err(StoreError::CreateDir)?;
        let _flock = lock::StoreFileLock::acquire(home)?;
        let key = load_or_create_key(home)?;
        let store = Store {
            dir: home.to_path_buf(),
            key,
            gate: std::sync::Arc::new(Mutex::new(())),
            last_good: std::sync::Arc::new(Mutex::new(None)),
            read_cache: std::sync::Arc::new(RwLock::new(None)),
            auth_cache: Arc::new(RwLock::new(None)),
            persist_count: Arc::new(AtomicU64::new(0)),
        };
        let store = match store.load() {
            Ok(d) => {
                store.remember(Arc::new(d));
                store
            }
            Err(main_err) => match store.load_from(&home.join(FILE_PREVIOUS)) {
                Ok(mut data) => {
                    ensure_workspace_defaults(&mut data);
                    store.persist(&mut data)?;
                    store
                }
                Err(prev_err) => {
                    // 只有"主文件与备份都不存在"才是全新目录（空库）。
                    // 主文件被删但备份还在时，必须走上面的备份分支恢复，
                    // 不能当空库 —— 那会让第一次 update 把整库清空。
                    if matches!(main_err, LoadError::Missing)
                        && matches!(prev_err, LoadError::Missing)
                    {
                        store
                    } else {
                        return Err(StoreError::Corrupt(format!("{main_err} / {prev_err}")));
                    }
                }
            },
        };
        // 先释放 open 持有的排它文件锁，避免迁移内部的 update 在另一文件句柄上重复加锁。
        drop(_flock);
        store.apply_migration_marker_if_present()?;
        store.apply_center_default_once()?;
        Ok(store)
    }

    /// 数据目录。
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.dir
    }

    /// 返回本进程内 `Store` 句柄（及其克隆）成功落盘的累计次数。
    #[must_use]
    pub fn persist_count(&self) -> u64 {
        self.persist_count.load(Ordering::Relaxed)
    }

    /// 返回当前数据的深拷贝快照（对应 Go `Store.Snapshot`）。外部进程改盘会被 metadata 校验捕获。
    #[must_use]
    pub fn data(&self) -> Data {
        self.with_data(Clone::clone)
    }

    /// 返回进程内只读共享快照 `Arc<Data>`，不持有任何锁、不深拷贝整库。
    ///
    /// - 缓存命中（`main-store.json` 的 `(len, modified)` 与缓存锚点一致）直接返回 `Arc`；
    /// - 外部进程写盘 / 原子替换 / 删除文件导致 metadata 变化时，立即穿透缓存重新加锁解密读盘；
    /// - 本进程任何写路径 `persist` 成功后立即原子替换缓存，下一次读取立刻命中新数据。
    #[must_use]
    pub fn read_snapshot(&self) -> Arc<Data> {
        let main = self.dir.join(FILE_STORE);
        let stamp = file_stamp(&main);
        if let Some(arc) = self.cached_if_stamp(&stamp) {
            return arc;
        }
        self.reload_snapshot(&main)
    }

    /// 在只读快照上访问当前数据（对应 Go `Store.Read`）。闭包执行期间不持有任何内部锁。
    pub fn with_data<R>(&self, f: impl FnOnce(&Data) -> R) -> R {
        let snap = self.read_snapshot();
        f(&snap)
    }

    /// 在写锁内修改数据并落盘（对应 Go `Store.Update`）。
    ///
    /// 闭包拿到的是磁盘上的最新数据（包含其他进程的写入）。若闭包返回 `Err`，
    /// 磁盘保持原样、不落盘；**但内存副本已被修改**——这里的副本是本次调用独有，
    /// 下一次调用会从磁盘重新加载，因此失败后的改动不会泄漏到后续读取。
    /// 成功时走 `tmp → sync → rename`，旧主文件留作 `.previous`。
    ///
    /// # Errors
    /// 闭包返回的错误原样透传；加密/落盘失败返回对应 IO 错误。
    pub fn update<R>(&self, f: impl FnOnce(&mut Data) -> R) -> Result<R, StoreError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _flock = lock::StoreFileLock::acquire(&self.dir)?;
        // 加载失败必须报错、**不落盘**：旧实现把任何失败当成空库，随后 persist
        // 把坏 main rename 成 .previous、再把空库 rename 成 main —— 主文件与备份
        // 同时变垃圾，整库数据不可恢复。
        let mut data = self.load_checked_for_write()?;
        let out = f(&mut data);
        self.persist(&mut data)?;
        Ok(out)
    }

    /// 在写锁内修改数据并落盘；闭包可返回 `Err` 以放弃落盘（对应 Go `Update(fn func(*Data) error)`）。
    /// 返回 `Err` 时磁盘不变，且同 [`Store::update`] 一样不保留内存改动。
    ///
    /// # Errors
    /// 闭包的错误原样透传（`Result<_, E>` 的 `E: Into<StoreError>`）；落盘失败返回 IO 错误。
    pub fn try_update<R, E: Into<StoreError>>(
        &self,
        f: impl FnOnce(&mut Data) -> Result<R, E>,
    ) -> Result<R, StoreError> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _flock = lock::StoreFileLock::acquire(&self.dir)?;
        let mut data = self.load_checked_for_write()?;
        let out = f(&mut data).map_err(Into::into)?;
        self.persist(&mut data)?;
        Ok(out)
    }

    /// 读当前 api-key（不生成）；空串表示没有。对应 Go `Store.Settings().APIKey`。
    #[must_use]
    pub fn api_key(&self) -> String {
        self.with_data(|d| d.settings.api_key.clone())
    }

    /// 鉴权只信当前主文件，不回退到备份或上一次可读的密钥。
    /// 轮换可能保留文件长度与修改时间，只有密文完全相同时才复用已解密的密钥。
    ///
    /// # Errors
    /// 主文件不可读、解密失败或数据格式错误。
    pub fn auth_api_key(&self) -> Result<String, StoreError> {
        let path = self.dir.join(FILE_STORE);
        let encrypted = match fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // 写入方可能正在将临时文件替换为主文件，等其释放锁后再读。
                let _flock = lock::StoreFileLock::acquire(&self.dir)?;
                fs::read(path)?
            }
            result => result?,
        };
        {
            let cache = self
                .auth_cache
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(entry) = cache.as_ref()
                && entry.encrypted == encrypted
            {
                return Ok(entry.key.clone());
            }
        }
        let key = self.decode_api_key(&encrypted)?;
        self.auth_cache_put(encrypted, key.clone());
        Ok(key)
    }

    /// 保证有一个 api-key，没有就生成并落盘（对应 Go `EnsureAPIKey`）。
    ///
    /// # Errors
    /// 生成随机数或落盘失败。
    pub fn ensure_api_key(&self) -> Result<String, StoreError> {
        let existing = self.api_key();
        if !existing.is_empty() {
            return Ok(existing);
        }
        self.reset_api_key()
    }

    /// 重新生成 api-key（`whorl_` + 24 随机字节 hex）并落盘，同时写 `apiKeyCreatedAt`、
    /// 清零 `apiKeyLastUsedAt`（对应 Go `ResetAPIKey`）。
    ///
    /// # Errors
    /// 随机数或落盘失败。
    pub fn reset_api_key(&self) -> Result<String, StoreError> {
        let key = new_api_key()?;
        let now = whorl_model::now_millis();
        self.update(|d| {
            d.settings.api_key = key.clone();
            d.settings.api_key_created_at = now;
            d.settings.api_key_last_used_at = 0;
        })?;
        Ok(key)
    }

    /// 记录 api-key 最近一次使用时间（对应 Go `TouchAPIKey`）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn touch_api_key(&self, at: i64) -> Result<(), StoreError> {
        self.update(|d| d.settings.api_key_last_used_at = at)
    }

    // ---- 领域辅助（Go store.go 的同名方法；均走 update 闭包）----

    /// 按 `seq` 稳定排序返回正常窗口副本（对应 Go `ListWindows`；不含回收站窗口）。
    #[must_use]
    pub fn list_windows(&self) -> Vec<Window> {
        let mut out: Vec<Window> = self.with_data(|d| {
            d.windows
                .iter()
                .filter(|w| w.deleted_at == 0)
                .cloned()
                .collect()
        });
        whorl_model::sort_windows(&mut out);
        out
    }

    /// 按 `seq` 稳定排序返回全部窗口副本（含回收站窗口）。
    #[must_use]
    pub fn list_all_windows(&self) -> Vec<Window> {
        let mut out = self.with_data(|d| d.windows.clone());
        whorl_model::sort_windows(&mut out);
        out
    }

    /// 返回回收站窗口（按 `deleted_at` 降序，同值按 `seq` 降序）。
    #[must_use]
    pub fn list_trashed_windows(&self) -> Vec<Window> {
        self.with_data(|d| {
            let mut out: Vec<Window> = d
                .windows
                .iter()
                .filter(|w| w.deleted_at > 0)
                .cloned()
                .collect();
            out.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at).then(b.seq.cmp(&a.seq)));
            out
        })
    }

    /// 按 id 查正常窗口（回收站窗口返回 `None`）。
    #[must_use]
    pub fn get_window(&self, id: &str) -> Option<Window> {
        self.with_data(|d| {
            d.windows
                .iter()
                .find(|w| w.id == id && w.deleted_at == 0)
                .cloned()
        })
    }

    /// 按 id 查窗口（忽略 `deleted_at`，含回收站窗口）。
    #[must_use]
    pub fn get_window_any(&self, id: &str) -> Option<Window> {
        self.with_data(|d| d.windows.iter().find(|w| w.id == id).cloned())
    }

    /// 分配 `seq` 与（空时）`win_<hex>_0001` 形式的 id 并写入（对应 Go `AddWindow`）。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn add_window(&self, w: Window) -> Result<Window, StoreError> {
        self.add_window_with_proxy(w, None)
    }

    /// 创建窗口，可在同一事务中新增并绑定代理。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn add_window_with_proxy(
        &self,
        w: Window,
        proxy: Option<Proxy>,
    ) -> Result<Window, StoreError> {
        let mut saved = self.add_windows_with_proxy(vec![w], proxy)?;
        Ok(saved.remove(0))
    }

    /// 批量创建窗口，可在同一事务中新增并绑定一个代理，整批只落盘一次。
    ///
    /// - 空列表且无代理时直接返回空列表，不触发写盘；
    /// - 若提供了 `proxy`，在同一次事务中插入一次代理，并将本次新建的所有窗口绑定到该代理 ID；
    /// - 每个窗口按顺序递增 `seq`、补齐空 `id` / `created_at` / `updated_at` / `status`。
    ///
    /// # Errors
    /// 随机源、代理 ID 冲突或落盘失败（失败时不落盘）。
    pub fn add_windows_with_proxy(
        &self,
        mut windows: Vec<Window>,
        proxy: Option<Proxy>,
    ) -> Result<Vec<Window>, StoreError> {
        if windows.is_empty() && proxy.is_none() {
            return Ok(Vec::new());
        }
        self.try_update(|d| -> Result<Vec<Window>, StoreError> {
            let proxy_id = match proxy {
                Some(p) => Some(Self::insert_proxy(&mut d.proxies, p)?.id),
                None => None,
            };
            let now = whorl_model::now_millis();
            for w in &mut windows {
                d.seq += 1;
                w.seq = d.seq;
                if w.id.is_empty() {
                    w.id = whorl_model::new_window_id(d.seq)?;
                }
                if w.created_at == 0 {
                    w.created_at = now;
                }
                w.updated_at = now;
                if w.status.is_empty() {
                    w.status = status::IDLE.to_string();
                }
                if let Some(ref pid) = proxy_id {
                    w.proxy_id = pid.clone();
                }
                d.windows.push(w.clone());
            }
            Ok(windows)
        })
    }

    /// 覆盖整条窗口记录（不存在则插入并分配 seq）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_window(&self, mut w: Window) -> Result<(), StoreError> {
        w.updated_at = whorl_model::now_millis();
        self.update(|d| {
            if let Some(slot) = d.windows.iter_mut().find(|x| x.id == w.id) {
                *slot = w.clone();
                return;
            }
            d.seq += 1;
            w.seq = d.seq;
            d.windows.push(w.clone());
        })
    }

    /// 局部更新窗口（id 不可改）；返回更新后的副本与是否命中。
    ///
    /// # Errors
    /// 闭包或落盘失败；闭包失败不落盘。
    pub fn patch_window(
        &self,
        id: &str,
        f: impl FnOnce(&mut Window),
    ) -> Result<(Option<Window>, bool), StoreError> {
        self.patch_window_with_proxy(id, None, f)
    }

    /// 仅当窗口存在时执行更新，并将可选的新代理与窗口一起落盘。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn patch_window_with_proxy(
        &self,
        id: &str,
        proxy: Option<Proxy>,
        f: impl FnOnce(&mut Window),
    ) -> Result<(Option<Window>, bool), StoreError> {
        self.try_update(|d| -> Result<_, StoreError> {
            if let Some(w) = d.windows.iter_mut().find(|x| x.id == id) {
                f(w);
                w.id = id.to_string();
                if let Some(p) = proxy {
                    w.proxy_id = Self::insert_proxy(&mut d.proxies, p)?.id;
                }
                w.updated_at = whorl_model::now_millis();
                return Ok((Some(w.clone()), true));
            }
            Ok((None, false))
        })
    }

    /// 软删除窗口（移入回收站）：仅对 `deleted_at == 0` 的窗口写入
    /// `deleted_at` / `updated_at = deleted_at_ms`、`status = status::IDLE`。
    /// 返回 `(Some(窗口), true)`；已删除或不存在返回 `(None, false)`。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn trash_window(
        &self,
        id: &str,
        deleted_at_ms: i64,
    ) -> Result<(Option<Window>, bool), StoreError> {
        self.update(|d| {
            if let Some(w) = d
                .windows
                .iter_mut()
                .find(|w| w.id == id && w.deleted_at == 0)
            {
                w.deleted_at = deleted_at_ms;
                w.updated_at = deleted_at_ms;
                w.status = status::IDLE.to_string();
                return (Some(w.clone()), true);
            }
            (None, false)
        })
    }

    /// 从回收站恢复窗口：仅对命中且 `deleted_at > 0` 的窗口清零 `deleted_at`、
    /// 刷新 `updated_at` 并置 `status = status::IDLE`，保留原 `seq` 与原相对顺序。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn restore_windows(&self, ids: &[String]) -> Result<Vec<Window>, StoreError> {
        self.update(|d| {
            let now = whorl_model::now_millis();
            let mut restored = Vec::new();
            for w in &mut d.windows {
                if w.deleted_at > 0 && ids.iter().any(|id| id == &w.id) {
                    w.deleted_at = 0;
                    w.updated_at = now;
                    w.status = status::IDLE.to_string();
                    restored.push(w.clone());
                }
            }
            restored
        })
    }

    /// 彻底删除指定回收站窗口：仅物理移除 `deleted_at > 0` 且 id 在 `ids` 中的窗口，
    /// 返回被移除的窗口列表（绝不误删正常窗口）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn purge_trashed_windows(&self, ids: &[String]) -> Result<Vec<Window>, StoreError> {
        self.update(|d| {
            let mut removed = Vec::new();
            d.windows.retain(|w| {
                if w.deleted_at > 0 && ids.iter().any(|id| id == &w.id) {
                    removed.push(w.clone());
                    false
                } else {
                    true
                }
            });
            removed
        })
    }

    /// 清空回收站：物理移除全部 `deleted_at > 0` 的窗口，返回被移除的窗口列表。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn empty_trash(&self) -> Result<Vec<Window>, StoreError> {
        self.update(|d| {
            let mut removed = Vec::new();
            d.windows.retain(|w| {
                if w.deleted_at > 0 {
                    removed.push(w.clone());
                    false
                } else {
                    true
                }
            });
            removed
        })
    }

    /// 物理删除窗口记录（不区分正常或回收站）；返回是否命中。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn delete_window(&self, id: &str) -> Result<bool, StoreError> {
        self.update(|d| {
            let before = d.windows.len();
            d.windows.retain(|w| w.id != id);
            d.windows.len() != before
        })
    }

    /// 返回代理副本。
    #[must_use]
    pub fn list_proxies(&self) -> Vec<Proxy> {
        self.with_data(|d| d.proxies.clone())
    }

    /// 按 id 查代理。
    #[must_use]
    pub fn get_proxy(&self, id: &str) -> Option<Proxy> {
        self.with_data(|d| d.proxies.iter().find(|p| p.id == id).cloned())
    }

    /// 分配 `px_<hex>` 并写入。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn add_proxy(&self, p: Proxy) -> Result<Proxy, StoreError> {
        self.try_update(|d| Self::insert_proxy(&mut d.proxies, p))
    }

    /// 批量写入代理（整批只落盘一次）。单条插入失败（如 ID 冲突）会跳过，确保其余合法代理正常落盘。
    ///
    /// # Errors
    /// 读取或落盘失败。
    pub fn add_proxies(&self, proxies: Vec<Proxy>) -> Result<Vec<Proxy>, StoreError> {
        if proxies.is_empty() {
            return Ok(Vec::new());
        }
        self.try_update(|d| -> Result<Vec<Proxy>, StoreError> {
            let mut added = Vec::with_capacity(proxies.len());
            for p in proxies {
                if let Ok(saved) = Self::insert_proxy(&mut d.proxies, p) {
                    added.push(saved);
                }
            }
            Ok(added)
        })
    }

    fn insert_proxy(proxies: &mut Vec<Proxy>, mut p: Proxy) -> Result<Proxy, StoreError> {
        if p.id.is_empty() {
            p.id = whorl_model::new_id("px")?;
        }
        if proxies.iter().any(|existing| existing.id == p.id) {
            return Err(StoreError::Other("代理 ID 已存在".into()));
        }
        let now = whorl_model::now_millis();
        if p.created_at == 0 {
            p.created_at = now;
        }
        p.updated_at = now;
        proxies.push(p.clone());
        Ok(p)
    }

    /// 覆盖整条代理记录（不存在则追加）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_proxy(&self, mut p: Proxy) -> Result<(), StoreError> {
        p.updated_at = whorl_model::now_millis();
        self.update(|d| {
            if let Some(slot) = d.proxies.iter_mut().find(|x| x.id == p.id) {
                *slot = p.clone();
            } else {
                d.proxies.push(p.clone());
            }
        })
    }

    /// 删除代理，并把引用它的窗口的 `proxy_id` 置空。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn delete_proxy(&self, id: &str) -> Result<bool, StoreError> {
        self.update(|d| {
            let before = d.proxies.len();
            d.proxies.retain(|p| p.id != id);
            let found = d.proxies.len() != before;
            if found {
                for w in &mut d.windows {
                    if w.proxy_id == id {
                        w.proxy_id.clear();
                    }
                }
            }
            found
        })
    }

    /// 返回分组副本。
    #[must_use]
    pub fn list_groups(&self) -> Vec<Group> {
        self.with_data(|d| d.groups.clone())
    }

    /// 按 id 查分组。
    #[must_use]
    pub fn get_group(&self, id: &str) -> Option<Group> {
        self.with_data(|d| d.groups.iter().find(|g| g.id == id).cloned())
    }

    /// 分配 `grp_<hex>` 并写入。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn add_group(&self, mut g: Group) -> Result<Group, StoreError> {
        self.try_update(|d| -> Result<Group, StoreError> {
            if g.id.is_empty() {
                g.id = whorl_model::new_id("grp")?;
            }
            let now = whorl_model::now_millis();
            if g.created_at == 0 {
                g.created_at = now;
            }
            g.updated_at = now;
            d.groups.push(g.clone());
            Ok(g)
        })
    }

    /// 覆盖分组（不存在则追加）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_group(&self, mut g: Group) -> Result<(), StoreError> {
        g.updated_at = whorl_model::now_millis();
        self.update(|d| {
            if let Some(slot) = d.groups.iter_mut().find(|x| x.id == g.id) {
                *slot = g.clone();
            } else {
                d.groups.push(g.clone());
            }
        })
    }

    /// 删除分组，并把成员的 `group_id` 置空。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn delete_group(&self, id: &str) -> Result<bool, StoreError> {
        self.update(|d| {
            let before = d.groups.len();
            d.groups.retain(|g| g.id != id);
            let found = d.groups.len() != before;
            if found {
                for w in &mut d.windows {
                    if w.group_id == id {
                        w.group_id.clear();
                    }
                }
            }
            found
        })
    }

    /// 返回窗口模板副本。
    #[must_use]
    pub fn list_templates(&self) -> Vec<WindowTemplate> {
        self.with_data(|d| d.templates.clone())
    }

    /// 按 id 查窗口模板。
    #[must_use]
    pub fn get_template(&self, id: &str) -> Option<WindowTemplate> {
        self.with_data(|d| d.templates.iter().find(|t| t.id == id).cloned())
    }

    /// 分配 `tpl_<hex>` 并写入模板。
    ///
    /// # Errors
    /// 模板校验失败、id 重复、随机源或落盘失败。
    pub fn add_template(&self, mut t: WindowTemplate) -> Result<WindowTemplate, StoreError> {
        self.try_update(|d| -> Result<WindowTemplate, StoreError> {
            t.name = t.name.trim().to_string();
            t.validate().map_err(|e| StoreError::Other(e.to_string()))?;
            if t.id.is_empty() {
                t.id = whorl_model::new_id("tpl").map_err(|e| StoreError::Other(e.to_string()))?;
            }
            if d.templates.iter().any(|existing| existing.id == t.id) {
                return Err(StoreError::Other("模板 ID 已存在".into()));
            }
            let now = whorl_model::now_millis();
            if t.created_at == 0 {
                t.created_at = now;
            }
            t.updated_at = now;
            d.templates.push(t.clone());
            Ok(t)
        })
    }

    /// 覆盖模板（不存在则追加；保留已有 `created_at`）。
    ///
    /// # Errors
    /// 模板校验失败或落盘失败。
    pub fn put_template(&self, mut t: WindowTemplate) -> Result<(), StoreError> {
        t.name = t.name.trim().to_string();
        t.validate().map_err(|e| StoreError::Other(e.to_string()))?;
        t.updated_at = whorl_model::now_millis();
        self.update(|d| {
            if let Some(slot) = d.templates.iter_mut().find(|x| x.id == t.id) {
                t.created_at = slot.created_at;
                *slot = t.clone();
            } else {
                if t.created_at == 0 {
                    t.created_at = t.updated_at;
                }
                d.templates.push(t.clone());
            }
        })
    }

    /// 删除模板（不影响已创建窗口，模板不含代理绑定）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn delete_template(&self, id: &str) -> Result<bool, StoreError> {
        self.update(|d| {
            let before = d.templates.len();
            d.templates.retain(|t| t.id != id);
            d.templates.len() != before
        })
    }

    /// 返回全局设置副本。
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.with_data(|d| d.settings.clone())
    }

    /// 覆盖全局设置。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_settings(&self, st: Settings) -> Result<(), StoreError> {
        self.update(|d| d.settings = st)
    }

    /// merge 语义修改设置（只改闭包动过的字段）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn patch_settings(&self, f: impl FnOnce(&mut Settings)) -> Result<(), StoreError> {
        self.update(|d| f(&mut d.settings))
    }

    /// 返回同步配置；零值字段给基线（`slaveIds=[] / columns=3 / gap=8`）。
    #[must_use]
    pub fn sync_state(&self) -> SyncState {
        self.with_data(|d| {
            let mut st = d.sync.clone();
            if st.columns == 0 {
                st.columns = 3;
            }
            if st.gap == 0 {
                st.gap = 8;
            }
            st
        })
    }

    /// 覆盖同步配置（`columns<=0` 归 3，`gap<0` 归 0）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_sync(&self, mut st: SyncState) -> Result<(), StoreError> {
        if st.columns <= 0 {
            st.columns = 3;
        }
        if st.gap < 0 {
            st.gap = 0;
        }
        self.update(|d| d.sync = st)
    }

    /// 返回网络接入配置；零值 mode 回落到 system，空 relay protocol 标注为 socks5。
    /// 只改返回值，不回写磁盘。独立分发版不预置节点、不从内置目录补 host/port；
    /// relay 地址必须由使用者显式配置。
    #[must_use]
    pub fn network_state(&self) -> NetworkState {
        self.with_data(|d| {
            let mut st = d.network.clone();
            if st.mode.is_empty() {
                st = default_network_state();
            }
            if st.relay.protocol.is_empty() {
                st.relay.protocol = "socks5".to_string();
            }
            st
        })
    }

    /// 覆盖网络接入配置（`mode` 空归 `system`，`relay.protocol` 空归 `socks5`）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_network(&self, mut st: NetworkState) -> Result<(), StoreError> {
        if st.mode.is_empty() {
            st.mode = network::SYSTEM.to_string();
        }
        if st.relay.protocol.is_empty() {
            st.relay.protocol = "socks5".to_string();
        }
        self.update(|d| d.network = st)
    }

    /// 新建默认指纹窗口并写入（`DefaultWindowFingerprint(os)` + [`Store::add_window`]）。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn create_default_window(&self, os: &str, name: &str) -> Result<Window, StoreError> {
        let mut w = default_window_fingerprint(os);
        w.name = name.to_string();
        self.add_window(w)
    }

    // ---- 内部：加载与落盘 ----

    /// 检查并应用 `<home>/.migrated-from`：把 `settings.kernel_path` 与 `extensions[].path`
    /// 中位于旧根目录下的绝对路径重写到当前数据目录，成功后删除标记（一次性执行）。
    ///
    /// 读取或更新失败时上抛错误且不删除标记，`main-store.json` 因 `update` 的原子写保持不变。
    fn apply_migration_marker_if_present(&self) -> Result<(), StoreError> {
        let marker = self.dir.join(FILE_MIGRATED_FROM);
        if !marker.is_file() {
            return Ok(());
        }
        let raw = fs::read_to_string(&marker)?;
        let old_root_str = raw.trim();
        if old_root_str.is_empty() {
            fs::remove_file(&marker)?;
            return Ok(());
        }

        let main_store = self.dir.join(FILE_STORE);
        if !main_store.is_file() {
            // 主库尚未落盘：保留标记，等后续打开已有主库时再一次性迁移。
            return Ok(());
        }

        let old_root = PathBuf::from(old_root_str);
        let new_root = self.dir.clone();
        self.update(|data| {
            if let Some(p) = rewrite_migrated_path(&data.settings.kernel_path, &old_root, &new_root)
            {
                data.settings.kernel_path = p;
            }
            for ext in &mut data.extensions {
                if let Some(p) = rewrite_migrated_path(&ext.path, &old_root, &new_root) {
                    ext.path = p;
                }
            }
        })?;
        fs::remove_file(&marker)?;
        Ok(())
    }

    fn apply_center_default_once(&self) -> Result<(), StoreError> {
        let marker = self.dir.join(FILE_CENTER_DEFAULT_APPLIED);
        if marker.is_file() {
            return Ok(());
        }
        if self.dir.join(FILE_STORE).is_file() {
            self.update(|data| {
                for w in &mut data.windows {
                    if w.screen_location == whorl_model::screen_location::TOP_LEFT {
                        w.screen_location = whorl_model::screen_location::CENTER.to_string();
                    }
                }
            })?;
        }
        fs::write(&marker, b"")?;
        Ok(())
    }

    /// 空库 + default 工作空间三件套（Go `Open` 在没有任何文件时的形状）。
    fn empty_data(&self) -> Data {
        let mut d = Data::default();
        ensure_workspace_defaults(&mut d);
        d
    }

    fn remember(&self, d: Arc<Data>) {
        *self
            .last_good
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(d);
    }

    fn last_good_arc(&self) -> Option<Arc<Data>> {
        self.last_good
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(Arc::clone)
    }

    fn cached_if_stamp(&self, stamp: &FileStamp) -> Option<Arc<Data>> {
        if !matches!(stamp, FileStamp::Present(..)) {
            return None;
        }
        self.read_cache
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .filter(|e| &e.stamp == stamp)
            .map(|e| Arc::clone(&e.data))
    }

    fn cache_put(&self, stamp: FileStamp, data: &Arc<Data>) {
        *self
            .read_cache
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(ReadCacheEntry {
            stamp,
            data: Arc::clone(data),
        });
    }

    fn cache_invalidate(&self) {
        *self
            .read_cache
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    fn auth_cache_put(&self, encrypted: Vec<u8>, key: String) {
        *self
            .auth_cache
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(AuthCacheEntry { encrypted, key });
    }

    /// 缓存未命中时的重载：在 `gate` + 文件锁内做 double-check（并发未命中只解密一次），
    /// 读取前后比对 `(len, modified)`，读取期间文件未变才写入缓存。
    fn reload_snapshot(&self, main: &Path) -> Arc<Data> {
        let _guard = self
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _flock = lock::StoreFileLock::acquire(&self.dir).ok();

        // 等锁期间可能已有其他线程或写路径刷新过缓存。
        let before = file_stamp(main);
        if let Some(arc) = self.cached_if_stamp(&before) {
            return arc;
        }

        match self.load_checked_arc() {
            Ok(arc) => {
                let after = file_stamp(main);
                if before == after && matches!(after, FileStamp::Present(..)) {
                    self.cache_put(after, &arc);
                } else {
                    // 读取期间主文件被外部改写：绝不把旧内容挂到新 metadata 上。
                    self.cache_invalidate();
                }
                arc
            }
            Err(_) => {
                // 主文件暂时不可读（外部进程正处于 rename 间隙 / 损坏）：回退 last_good，
                // 不写缓存，保证下一次读仍然重试磁盘。
                self.cache_invalidate();
                self.last_good_arc()
                    .unwrap_or_else(|| Arc::new(self.empty_data()))
            }
        }
    }

    /// 写路径加载：返回 owned `Data`（本次调用独享，闭包可自由修改而不污染 `Arc` 快照）。
    fn load_checked_for_write(&self) -> Result<Data, StoreError> {
        self.load_checked_arc().map(|arc| (*arc).clone())
    }

    /// 加载并要求成功（写路径与缓存重载共用）。
    ///
    /// 候选顺序：主文件 → （内存副本 / `.previous` 中 `updated_at` 更新的那个）→ 空库。
    /// **只有主文件与备份都不存在**才返回空库；解密失败 / JSON 损坏 / 权限错误
    /// 一律上抛，让调用方放弃本次写入 —— 绝不把"读失败"变成"库被重置"。
    ///
    /// 主文件不可读时为什么要在内存副本与 `.previous` 之间挑新的：`.previous` 是
    /// **上一次**落盘的结果，比本进程已经读到过的最新状态落后一个版本。Go 靠
    /// 进程内副本（`s.data`）保住最新，Rust 每次从磁盘重载，所以用 `last_good`
    /// 补上这一档，否则"主文件损坏后写一次"会静默回退到最后一次写入之前。
    fn load_checked_arc(&self) -> Result<Arc<Data>, StoreError> {
        match self.load() {
            Ok(d) => {
                let arc = Arc::new(d);
                self.remember(Arc::clone(&arc));
                Ok(arc)
            }
            Err(main_err) => {
                let prev_res = self.load_from(&self.dir.join(FILE_PREVIOUS));
                let cached = self.last_good_arc();

                // 内存副本与 .previous 里挑 updated_at 更新的那个。
                let (mut best, prev_err) = match prev_res {
                    Ok(p) => (Some(Arc::new(p)), None),
                    Err(e) => (None, Some(e)),
                };
                if let Some(c) = cached
                    && best.as_ref().is_none_or(|b| c.updated_at >= b.updated_at)
                {
                    best = Some(c);
                }
                if let Some(d) = best {
                    self.remember(Arc::clone(&d));
                    return Ok(d);
                }

                // 没有任何可用副本：只有"主文件与备份都不存在"才是全新目录。
                if matches!(main_err, LoadError::Missing)
                    && matches!(prev_err, Some(LoadError::Missing))
                {
                    Ok(Arc::new(self.empty_data()))
                } else {
                    let prev_msg = prev_err.map_or_else(|| "ok".to_string(), |e| e.to_string());
                    Err(StoreError::Corrupt(format!("{main_err} / {prev_msg}")))
                }
            }
        }
    }

    fn load(&self) -> Result<Data, LoadError> {
        self.load_from(&self.dir.join(FILE_STORE))
    }

    fn load_from(&self, path: &Path) -> Result<Data, LoadError> {
        let raw = fs::read(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                LoadError::Missing
            } else {
                LoadError::Other(e.to_string())
            }
        })?;
        self.decode_data(&raw)
            .map_err(|e| LoadError::Other(e.to_string()))
    }

    fn decode_data(&self, raw: &[u8]) -> Result<Data, StoreError> {
        let plain = self.decrypt(raw)?;
        // 先解成 Value 做键名归一（Go 口径：每层大小写不敏感），再转成 Data。
        // 直接 `from_slice::<Data>` 会把 `Windows` / `Name` / `Seed` 这类键当未知键
        // 静默丢掉，配合 `#[serde(default)]` 得到一份全零 Data 且不报错。
        let mut value: Value = serde_json::from_slice(&plain)?;
        canonicalize_data(&mut value);
        let mut d: Data = serde_json::from_value(value)?;
        ensure_workspace_defaults(&mut d);
        Ok(d)
    }

    /// 解密并仅流式提取 `settings.apiKey`，避免整库 `Value` 分配与全表键名归一。
    ///
    /// 与完整读库共用键名归一及反序列化逻辑，大小写不同的同名键按顺序覆盖。
    /// `settings` 或 `apiKey` 缺失或为 `null` 时返回空串，其余字段流式跳过但仍校验 JSON 合法性。
    fn decode_api_key(&self, raw: &[u8]) -> Result<String, StoreError> {
        let plain = self.decrypt(raw)?;
        let doc: AuthApiKeyDoc = serde_json::from_slice(&plain)?;
        Ok(doc.api_key)
    }

    fn persist(&self, data: &mut Data) -> Result<(), StoreError> {
        data.updated_at = whorl_model::now_millis();
        let plain = serde_json::to_vec(data)?;
        let enc = self.encrypt(&plain)?;
        let tmp = self.dir.join(FILE_TMP);
        let main = self.dir.join(FILE_STORE);
        let prev = self.dir.join(FILE_PREVIOUS);
        {
            let mut opts = OpenOptions::new();
            opts.create(true).truncate(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts.open(&tmp)?;
            f.write_all(&enc)?;
            f.sync_all()?;
        }
        if fs::metadata(&main).is_ok() {
            let _ = fs::remove_file(&prev);
            fs::rename(&main, &prev)?;
        }
        if let Err(e) = fs::rename(&tmp, &main) {
            let _ = fs::rename(&prev, &main);
            return Err(e.into());
        }
        // 尽力收紧权限（Windows 上无 POSIX 语义，忽略失败）。
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&main, fs::Permissions::from_mode(0o600));
        }
        // 写盘已提交（调用方持 gate + 文件锁）：立即同步 `last_good`、只读快照缓存与鉴权缓存，
        // 锚点取自落盘后的真实 metadata；随后释放锁后其它句柄立即读到新快照。
        let stamp = file_stamp(&main);
        let arc = Arc::new(data.clone());
        self.remember(Arc::clone(&arc));
        self.cache_put(stamp, &arc);
        self.auth_cache_put(enc, data.settings.api_key.clone());
        self.persist_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// 明文 → `{iv, authTag, data, version}`：12 B 随机 nonce，RustCrypto 输出 `ct‖tag`，
    /// 拆出尾部 16 B 作为 authTag。
    fn encrypt(&self, plain: &[u8]) -> Result<Vec<u8>, StoreError> {
        let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(self.key));
        let mut iv = [0u8; NONCE_BYTES];
        getrandom::fill(&mut iv).map_err(StoreError::GenerateKey)?;
        let nonce = Nonce::from(iv);
        let sealed = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plain,
                    aad: &[],
                },
            )
            .map_err(|_| StoreError::Decrypt)?;
        if sealed.len() < TAG_BYTES {
            return Err(StoreError::Decrypt);
        }
        let (body, tag) = sealed.split_at(sealed.len() - TAG_BYTES);
        let env = Envelope {
            iv: BASE64.encode(iv),
            auth_tag: BASE64.encode(tag),
            data: BASE64.encode(body),
            version: ENVELOPE_VERSION,
        };
        Ok(serde_json::to_vec_pretty(&env)?)
    }

    /// `{iv, authTag, data}` → 明文：三段 base64 解码后把 tag 拼回密文尾部交给 GCM。
    fn decrypt(&self, raw: &[u8]) -> Result<Vec<u8>, StoreError> {
        let env: Envelope = serde_json::from_slice(raw)?;
        let b64_err = |e: base64::DecodeError| StoreError::Base64(e.to_string());
        let iv = BASE64.decode(env.iv.as_bytes()).map_err(b64_err)?;
        let tag = BASE64.decode(env.auth_tag.as_bytes()).map_err(b64_err)?;
        let body = BASE64.decode(env.data.as_bytes()).map_err(b64_err)?;
        if iv.len() != NONCE_BYTES || tag.len() != TAG_BYTES {
            return Err(StoreError::Decrypt);
        }
        let mut sealed = Vec::with_capacity(body.len() + TAG_BYTES);
        sealed.extend_from_slice(&body);
        sealed.extend_from_slice(&tag);
        let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(self.key));
        let nonce_arr: [u8; NONCE_BYTES] =
            iv.as_slice().try_into().map_err(|_| StoreError::Decrypt)?;
        let nonce = Nonce::from(nonce_arr);
        cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &sealed,
                    aad: &[],
                },
            )
            .map_err(|_| StoreError::Decrypt)
    }
}

struct AuthApiKeyDoc {
    api_key: String,
}

impl<'de> Deserialize<'de> for AuthApiKeyDoc {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct DocVisitor;

        impl<'de> serde::de::Visitor<'de> for DocVisitor {
            type Value = AuthApiKeyDoc;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("store JSON object")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                // Preserve duplicate settings keys exactly as decode_data does.
                let mut settings = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if key.eq_ignore_ascii_case("settings") {
                        settings.insert(key, map.next_value::<Value>()?);
                    } else {
                        map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
                let mut doc = Value::Object(settings);
                canonicalize_data(&mut doc);
                let data: Data = serde_json::from_value(doc).map_err(serde::de::Error::custom)?;
                Ok(AuthApiKeyDoc {
                    api_key: data.settings.api_key,
                })
            }
        }

        deserializer.deserialize_map(DocVisitor)
    }
}

#[derive(Debug)]
enum LoadError {
    Missing,
    Other(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("open: no such file or directory"),
            Self::Other(s) => f.write_str(s),
        }
    }
}

#[cfg(not(windows))]
fn load_or_create_key(dir: &Path) -> Result<[u8; KEY_BYTES], StoreError> {
    let p = dir.join(FILE_KEY);
    if let Ok(b) = fs::read(&p)
        && b.len() >= KEY_BYTES
    {
        // 存量 key 顺手收紧为 0600（尽力而为，忽略失败）。
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
        }
        let mut key = [0u8; KEY_BYTES];
        key.copy_from_slice(&b[..KEY_BYTES]);
        return Ok(key);
    }
    let mut key = [0u8; KEY_BYTES];
    getrandom::fill(&mut key).map_err(StoreError::GenerateKey)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        // `create_new` + `mode(0o600)`：内核创建时原子给权限，避免先 0644 落盘再 chmod 的窗口。
        let open_new = || {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&p)
        };
        match open_new() {
            Ok(mut f) => {
                f.write_all(&key).map_err(StoreError::WriteKey)?;
                return Ok(key);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // 并发下另一进程已创建：复用其 key 并收紧权限。
                if let Ok(b) = fs::read(&p)
                    && b.len() >= KEY_BYTES
                {
                    let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
                    key.copy_from_slice(&b[..KEY_BYTES]);
                    return Ok(key);
                }
                // 残留短文件：删旧后重建（对齐原 `fs::write` 覆盖语义）。
                fs::remove_file(&p).map_err(StoreError::WriteKey)?;
            }
            Err(e) => return Err(StoreError::WriteKey(e)),
        }
        let mut f = open_new().map_err(StoreError::WriteKey)?;
        f.write_all(&key).map_err(StoreError::WriteKey)?;
        Ok(key)
    }
    #[cfg(not(unix))]
    {
        fs::write(&p, key).map_err(StoreError::WriteKey)?;
        Ok(key)
    }
}

#[cfg(windows)]
fn load_or_create_key(dir: &Path) -> Result<[u8; KEY_BYTES], StoreError> {
    let raw_path = dir.join(FILE_KEY);
    let dpapi_path = dir.join(FILE_KEY_DPAPI);

    // a) DPAPI 密钥存在时只信任它：任何读取/解密/长度错误都直接失败，绝不回落到旧密钥或生成新密钥。
    match fs::read(&dpapi_path) {
        Ok(blob) => {
            let plain = unprotect_key(&blob)?;
            let key: [u8; KEY_BYTES] = plain.try_into().map_err(|v: Vec<u8>| {
                StoreError::KeyProtect(format!(
                    "解出的密钥长度应为 {KEY_BYTES} 字节，实际 {} 字节",
                    v.len()
                ))
            })?;
            remove_legacy_key_best_effort(&raw_path);
            return Ok(key);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(StoreError::Io(e)),
    }

    // b) 旧版明文密钥存在且至少 32 字节：迁移前 32 字节到 DPAPI；失败时保留旧文件原样。
    match fs::read(&raw_path) {
        Ok(b) if b.len() >= KEY_BYTES => {
            let mut key = [0u8; KEY_BYTES];
            key.copy_from_slice(&b[..KEY_BYTES]);
            let blob = protect_key(&key)?;
            write_dpapi_atomic(dir, &blob)?;
            remove_legacy_key_best_effort(&raw_path);
            return Ok(key);
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(StoreError::Io(e)),
    }

    // c) 全新目录（或旧明文密钥不足 32 字节）：生成新密钥并只写 DPAPI 文件。
    let mut key = [0u8; KEY_BYTES];
    getrandom::fill(&mut key).map_err(StoreError::GenerateKey)?;
    let blob = protect_key(&key)?;
    write_dpapi_atomic(dir, &blob)?;
    remove_legacy_key_best_effort(&raw_path);
    Ok(key)
}

#[cfg(windows)]
fn write_dpapi_atomic(dir: &Path, blob: &[u8]) -> Result<(), StoreError> {
    let mut suffix = [0u8; 8];
    getrandom::fill(&mut suffix).map_err(StoreError::GenerateKey)?;
    let mut tmp_name = String::from("main-store.key.dpapi.");
    for byte in suffix {
        use std::fmt::Write as _;
        let _ = write!(tmp_name, "{byte:02x}");
    }
    tmp_name.push_str(".tmp");
    let tmp = dir.join(tmp_name);
    let dst = dir.join(FILE_KEY_DPAPI);
    let result = (|| -> std::io::Result<()> {
        {
            let mut f = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&tmp)?;
            f.write_all(blob)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &dst)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(StoreError::WriteKey(e));
    }
    Ok(())
}

#[cfg(windows)]
fn remove_legacy_key_best_effort(path: &Path) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %e, path = %path.display(), "移除旧版明文密钥失败");
    }
}

fn new_api_key() -> Result<String, StoreError> {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).map_err(StoreError::GenerateKey)?;
    let mut out = String::with_capacity(KEY_PREFIX.len() + b.len() * 2);
    out.push_str(KEY_PREFIX);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in b {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0F)] as char);
    }
    Ok(out)
}

fn has_windows_drive_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// 把路径按 `/` 与 `\` 拆成 `(前缀, 组件列表)`，折叠重复分隔符、`.` 与 `..`。
fn normalize_path_parts(s: &str) -> (String, Vec<String>) {
    let unified = s.replace('\\', "/");
    let prefix = if unified.starts_with("//") {
        "//"
    } else if unified.starts_with('/') {
        "/"
    } else {
        ""
    };
    let mut comps: Vec<String> = Vec::new();
    for seg in unified[prefix.len()..].split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if comps.last().is_some_and(|c| c != "..") {
                comps.pop();
            } else if prefix.is_empty() {
                comps.push(seg.to_string());
            }
            continue;
        }
        comps.push(seg.to_string());
    }
    (prefix.to_string(), comps)
}

/// 若 `path` 等于 `old_root` 或位于 `old_root` 目录边界之内，返回拼到 `new_root` 下的新路径。
///
/// - `/` 与 `\` 等价；`cfg!(windows)` 或任一参数带盘符（如 `C:`）时按 ASCII 大小写不敏感比对；
/// - 严格按组件边界匹配（`Whorl2` 不会命中 `Whorl`），未命中或新旧根相同返回 `None`。
#[must_use]
pub fn rewrite_migrated_path(path: &str, old_root: &Path, new_root: &Path) -> Option<String> {
    if path.is_empty() || old_root.as_os_str().is_empty() || new_root.as_os_str().is_empty() {
        return None;
    }
    let old_str = old_root.to_string_lossy();
    let new_str = new_root.to_string_lossy();
    let ignore_case = cfg!(windows)
        || has_windows_drive_prefix(path)
        || has_windows_drive_prefix(&old_str)
        || has_windows_drive_prefix(&new_str);

    let eq = |a: &str, b: &str| {
        if ignore_case {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };

    let (path_prefix, path_comps) = normalize_path_parts(path);
    let (old_prefix, old_comps) = normalize_path_parts(&old_str);
    let (new_prefix, new_comps) = normalize_path_parts(&new_str);

    if path_prefix != old_prefix || old_comps.len() > path_comps.len() {
        return None;
    }
    if !old_comps.iter().zip(&path_comps).all(|(o, p)| eq(o, p)) {
        return None;
    }

    let same_root = path_prefix == new_prefix
        && old_comps.len() == new_comps.len()
        && old_comps.iter().zip(&new_comps).all(|(o, n)| eq(o, n));
    if same_root || old_root == new_root {
        return None;
    }

    let mut out = PathBuf::from(new_root);
    for comp in &path_comps[old_comps.len()..] {
        out.push(comp);
    }
    Some(out.to_string_lossy().into_owned())
}

/// Go `Data.ensureWorkspaceDefaults`：空库补 default 工作空间 + 默认额度 + owner 成员。
fn ensure_workspace_defaults(d: &mut Data) -> bool {
    let mut changed = false;
    let now = whorl_model::now_millis();
    if d.workspaces.is_empty() {
        d.workspaces.push(Workspace {
            id: WORKSPACE_DEFAULT_ID.to_string(),
            name: WORKSPACE_DEFAULT_NAME.to_string(),
            owner: LOCAL_OWNER.to_string(),
            created_at: now,
        });
        changed = true;
    }
    if !d
        .quotas
        .iter()
        .any(|q| q.workspace_id == WORKSPACE_DEFAULT_ID)
    {
        d.quotas.push(default_quota(WORKSPACE_DEFAULT_ID));
        changed = true;
    }
    if !d
        .members
        .iter()
        .any(|m| m.workspace_id == WORKSPACE_DEFAULT_ID && m.role == role::OWNER)
    {
        d.members.push(whorl_model::Member {
            id: "mem_local_owner".to_string(),
            workspace_id: WORKSPACE_DEFAULT_ID.to_string(),
            name: LOCAL_OWNER.to_string(),
            role: role::OWNER.to_string(),
            created_at: now,
        });
        changed = true;
    }
    changed
}

#[cfg(test)]
mod canonicalize_tests {
    //! 读盘路径的键名归一回归（Go `encoding/json` 每层大小写不敏感）。
    //!
    //! 修复前：直接 `from_slice::<Data>` 会把 `Windows` / `Name` / `Seed` 当未知键
    //! 静默丢弃，配合 `#[serde(default)]` 得到全零 Data 且**不报任何错**，
    //! 下一次 `update` 就把零值落盘、原数据被覆盖。

    use super::*;
    use serde_json::json;

    #[test]
    fn upper_case_keys_read_real_values_instead_of_zero() {
        let mut v = json!({
            "Windows": [{"ID": "win_e_0001", "Name": "N5", "OSType": "windows", "Seed": 99}],
            "Proxies": [],
            "Settings": {"ApiKey": "whorl_w"},
            "Seq": 9,
            "UpdatedAt": 5
        });
        canonicalize_data(&mut v);
        let d: Data = serde_json::from_value(v).expect("归一后应能解析");

        assert_eq!(d.windows.len(), 1, "大写 Windows 必须被识别");
        assert_eq!(d.windows[0].id, "win_e_0001");
        assert_eq!(d.windows[0].name, "N5");
        assert_eq!(d.windows[0].os_type, "windows");
        assert_eq!(d.windows[0].seed, 99, "大写 Seed 必须读到真值，不是 0");
        assert_eq!(d.settings.api_key, "whorl_w");
        assert_eq!(d.seq, 9);
        assert_eq!(d.updated_at, 5);
    }

    #[test]
    fn uppercase_templates_and_fields_are_normalized() {
        let mut v = json!({
            "Templates": [{"ID": "tpl_abc001", "Name": "大写键", "OSType": "macos", "DeviceCPU": 8, "WebRTC": "webRtcProxy"}]
        });
        canonicalize_data(&mut v);
        let d: Data = serde_json::from_value(v).expect("归一后应能解析");
        assert_eq!(d.templates.len(), 1);
        assert_eq!(d.templates[0].id, "tpl_abc001");
        assert_eq!(d.templates[0].name, "大写键");
        assert_eq!(d.templates[0].os_type, "macos");
        assert_eq!(d.templates[0].device_cpu, 8);
        assert_eq!(d.templates[0].web_rtc, "webRtcProxy");
    }

    #[test]
    fn nested_step_and_log_keys_are_normalized() {
        let mut v = json!({
            "Scripts": [{"Name": "s1", "Steps": [{"Action": "navigate", "URL": "http://x/"}]}],
            "Runs": [{"ID": "run_1", "Logs": [{"Seq": 3, "OK": true}]}]
        });
        canonicalize_data(&mut v);
        let d: Data = serde_json::from_value(v).expect("归一后应能解析");

        assert_eq!(d.scripts.len(), 1);
        assert_eq!(d.scripts[0].name, "s1");
        assert_eq!(d.scripts[0].steps.len(), 1);
        assert_eq!(d.scripts[0].steps[0].action, "navigate");
        assert_eq!(d.scripts[0].steps[0].url, "http://x/");
        assert_eq!(d.runs.len(), 1);
        assert_eq!(d.runs[0].logs.len(), 1);
        assert_eq!(d.runs[0].logs[0].seq, 3);
    }

    #[test]
    fn exact_keys_and_unknown_keys_are_untouched() {
        let mut v = json!({
            "windows": [{"id": "win_1", "name": "ok"}],
            "unknownTop": 1
        });
        canonicalize_data(&mut v);
        let d: Data = serde_json::from_value(v).expect("应能解析");
        assert_eq!(d.windows.len(), 1);
        assert_eq!(d.windows[0].name, "ok");
    }

    #[test]
    fn legacy_profile_mode_in_main_store_is_ignored() {
        for mode in ["daily", "stealth"] {
            let mut v = json!({
                "windows": [{
                    "id": "win_old_1",
                    "name": "old",
                    "osType": "windows",
                    "profileMode": mode
                }]
            });
            canonicalize_data(&mut v);
            let d: Data = serde_json::from_value(v).expect("残留 profileMode 的旧盘数据必须可读");
            assert_eq!(d.windows.len(), 1);
            d.windows[0]
                .validate()
                .expect("加载后的普通 Window 必须通过 validate()");
            let out = serde_json::to_value(&d.windows[0]).unwrap();
            assert!(out.get("profileMode").is_none());
        }
    }
}

#[cfg(test)]
mod auth_cache_tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn persist_refreshes_auth_cache_for_unrelated_and_key_writes() {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let key1 = store.ensure_api_key().unwrap();

        // ensure_api_key persisted the store; auth_cache must already match on-disk ciphertext.
        let disk1 = fs::read(dir.path().join(FILE_STORE)).unwrap();
        {
            let guard = store.auth_cache.read().unwrap();
            let entry = guard.as_ref().expect("persist must populate auth_cache");
            assert_eq!(entry.encrypted, disk1);
            assert_eq!(entry.key, key1);
        }
        assert_eq!(store.auth_api_key().unwrap(), key1);

        // Unrelated store write produces a fresh GCM nonce and must still keep auth_cache warm.
        store
            .add_window(default_window_fingerprint(whorl_model::os_type::WINDOWS))
            .unwrap();
        let disk2 = fs::read(dir.path().join(FILE_STORE)).unwrap();
        assert_ne!(disk1, disk2, "fresh write must use a new random GCM nonce");
        {
            let guard = store.auth_cache.read().unwrap();
            let entry = guard
                .as_ref()
                .expect("persist after unrelated write must refresh auth_cache");
            assert_eq!(entry.encrypted, disk2);
            assert_eq!(entry.key, key1);
        }
        assert_eq!(store.auth_api_key().unwrap(), key1);

        // Key rotation via persist must also update auth_cache immediately.
        let key2 = store.reset_api_key().unwrap();
        assert_ne!(key1, key2);
        let disk3 = fs::read(dir.path().join(FILE_STORE)).unwrap();
        {
            let guard = store.auth_cache.read().unwrap();
            let entry = guard
                .as_ref()
                .expect("persist after reset_api_key must refresh auth_cache");
            assert_eq!(entry.encrypted, disk3);
            assert_eq!(entry.key, key2);
        }
        assert_eq!(store.auth_api_key().unwrap(), key2);
    }

    #[test]
    fn decode_api_key_handles_legacy_case_precedence_nulls_and_errors() {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let decode = |json: &str| {
            let enc = store.encrypt(json.as_bytes()).unwrap();
            store.decode_api_key(&enc)
        };

        // Standard and legacy uppercase keys.
        assert_eq!(
            decode(r#"{"windows":[{"id":"w1"}],"settings":{"apiKey":"whorl_std"}}"#).unwrap(),
            "whorl_std"
        );
        assert_eq!(
            decode(r#"{"Windows":[{"ID":"w1"}],"Settings":{"ApiKey":"whorl_legacy"}}"#).unwrap(),
            "whorl_legacy"
        );

        for json in [
            r#"{"Settings":{"ApiKey":"ci"},"settings":{"apiKey":"exact"}}"#,
            r#"{"settings":{"apiKey":"exact"},"Settings":{"ApiKey":"ci"}}"#,
            r#"{"settings":{"ApiKey":"ci","apiKey":"exact"}}"#,
            r#"{"settings":{"apiKey":"exact","ApiKey":"ci"}}"#,
            r#"{"settings":{"apiKey":"a","ApiKey":"b","apiKey":"c"}}"#,
            r#"{"settings":123,"Settings":{"ApiKey":"ci"}}"#,
        ] {
            let enc = store.encrypt(json.as_bytes()).unwrap();
            assert_eq!(
                store.decode_api_key(&enc).unwrap(),
                store.decode_data(&enc).unwrap().settings.api_key
            );
        }

        // Escaped JSON keys.
        assert_eq!(
            decode(r#"{"\u0073ettings":{"\u0061piKey":"whorl_escaped"}}"#).unwrap(),
            "whorl_escaped"
        );

        // Missing or null settings/apiKey yield empty string (matching decode_data).
        assert_eq!(decode(r#"{}"#).unwrap(), "");
        assert_eq!(decode(r#"{"settings":null}"#).unwrap(), "");
        assert_eq!(decode(r#"{"settings":{}}"#).unwrap(), "");
        assert_eq!(decode(r#"{"settings":{"apiKey":null}}"#).unwrap(), "");
        assert_eq!(
            decode(r#"{"settings":{"apiKey":null,"ApiKey":"ci"}}"#).unwrap(),
            "ci"
        );

        // Malformed / wrong-type payloads fail closed.
        assert!(decode(r#"[]"#).is_err());
        assert!(decode(r#"null"#).is_err());
        assert!(decode(r#"{"settings":123}"#).is_err());
        assert!(decode(r#"{"settings":{"apiKey":123}}"#).is_err());
        assert!(decode(r#"{"settings":{"apiKey":"ok"},"broken":}"#).is_err());
    }
}
