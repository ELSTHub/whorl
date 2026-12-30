//! 前端契约投影层（Go `wire.go`）：`proxyView` / `groupView` / `windowView`。
//!
//! model 是"核心里怎么想"，wire 是"UI 怎么读"。Rust 侧不定义重复的投影 struct，
//! 而是从 `serde_json::to_value(model)` 得到的对象上按 Go 结构体的字段顺序插派生字段。

use std::collections::HashMap;

use serde_json::{Map, Value, json};
pub use whorl_model::country::country_code;
use whorl_model::{Group, Proxy, Window};
use whorl_store::Store;

use crate::model_ext::expected_physical_from_expected;

// ---- 数值 wire 口径（Go `encoding/json`） ----

/// Go `encoding/json` 口径的 `f64` → JSON Number。
///
/// Go 的 `floatEncoder` 对整值输出**不带小数点**的定点文本（`0` / `1` / `120`），
/// 而 serde_json 的 `ryu` 会输出 `0.0` / `1.0` / `1e+16` —— 按字节比对响应体或做 body 哈希
/// 缓存的客户端会判为不一致。这里按 [`whorl_inject::gofmt::format_float_go`]（Go 口径文本，
/// `1e-6~1e21` 走定点最短、否则 `e` 格式并补 `+`）判形：
///
/// - 文本是纯十进制整数且落在 `i64`/`u64` 内 → 用整数 Number（输出与 Go 逐字一致）；
/// - 其余（带小数 / 科学计数 / 超范围）→ 保持 `f64`，交 serde_json 输出。
///
/// 已知边界（`serde_json::Number` 无法承载任意文本，未在 wire 上出现）：
/// `[1e-6, 1e-5)` 的非整值 Go 输出 `0.000001` 而 ryu 输出 `1e-6`；`|v| >= 2^63` 的整值
/// Go 输出全数字而 ryu 输出 `1e+20`；`-0.0` Go 输出 `-0` 而 ryu 输出 `-0.0`。
#[must_use]
pub fn go_number(v: f64) -> Value {
    // 快速路径：`1e-6~1e21` 内的整数值在 `format_float_go` 下输出纯十进制整数文本，
    // 解析回 `i64` 后与逐字格式化结果完全一致，省去每次 String 分配与解析。
    if v.fract() == 0.0 && v.abs() < 1.0e15 {
        return Value::Number((v as i64).into());
    }
    let text = whorl_inject::gofmt::format_float_go(v);
    if let Ok(i) = text.parse::<i64>() {
        return Value::Number(i.into());
    }
    if let Ok(u) = text.parse::<u64>() {
        return Value::Number(u.into());
    }
    serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
}

/// 递归把 `Value` 里所有 `f64` Number 归一成 Go 口径（见 [`go_number`]）。
///
/// 只作用于 **HTTP 响应**的 wire 层：model 本身与 store 落盘格式不受影响。
pub fn go_numbers(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if n.is_f64()
                && let Some(f) = n.as_f64()
            {
                *v = go_number(f);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(go_numbers),
        Value::Object(m) => m.values_mut().for_each(go_numbers),
        _ => {}
    }
}

fn into_object(v: Value) -> Map<String, Value> {
    match v {
        // model 里的 f64（longitude / latitude / lat / lon）在这里统一归一成 Go 口径文本。
        Value::Object(mut m) => {
            m.values_mut().for_each(go_numbers);
            m
        }
        _ => Map::new(),
    }
}

// ---- proxy ----

/// Go `proxyStatus`：把 lastCheckOk / lastError / lastCheckAt 折成 UI 三态。
pub fn proxy_status(p: &Proxy) -> &'static str {
    if p.last_check_at == 0 {
        return "unknown";
    }
    if p.last_check_ok {
        return "ok";
    }
    if !p.last_error.is_empty() {
        return "error";
    }
    "unknown"
}

/// Go `maskSecret`：只回长度信息，不回显任何字符。
pub fn mask_secret(s: &str) -> &'static str {
    if s.is_empty() { "" } else { "***" }
}

/// Go `proxyRaw`：粘贴格式回显，密码位打码。
pub fn proxy_raw(p: &Proxy) -> String {
    let scheme = if p.protocol.is_empty() {
        "http"
    } else {
        &p.protocol
    };
    let auth = if p.username.is_empty() {
        String::new()
    } else {
        format!("{}:{}@", p.username, mask_secret(&p.password))
    };
    let mut s = format!("{scheme}://{auth}{}:{}", p.host, p.port);
    if !p.remark.is_empty() {
        s.push(' ');
        s.push_str(&p.remark);
    }
    s
}

/// Go `newProxyView`：model 全字段（去掉明文 password）+ UI 派生字段。
pub fn new_proxy_view(p: &Proxy) -> Map<String, Value> {
    let mut v = into_object(serde_json::to_value(p).unwrap_or(Value::Null));
    // 外层 Password 字段带 omitempty 且恒为空串：内嵌 model.Proxy.Password 永远不回显。
    v.remove("password");
    v.insert("hasPassword".into(), json!(!p.password.is_empty()));
    v.insert("account".into(), json!(p.username));
    v.insert("maskedPassword".into(), json!(mask_secret(&p.password)));
    v.insert("status".into(), json!(proxy_status(p)));
    v.insert("latency".into(), json!(p.latency_ms));
    v.insert("flag".into(), json!(country_code(&p.country)));
    v.insert("renewable".into(), json!(false));
    v.insert("raw".into(), json!(proxy_raw(p)));
    v
}

/// Go `newProxyViews`。
pub fn new_proxy_views(list: &[Proxy]) -> Vec<Value> {
    list.iter()
        .map(|p| Value::Object(new_proxy_view(p)))
        .collect()
}

/// 窗口绑定的代理（不存在返回 `None`）。
#[must_use]
pub fn proxy_of_window(store: &Store, win: &Window) -> Option<Proxy> {
    if win.proxy_id.is_empty() {
        return None;
    }
    store.get_proxy(&win.proxy_id)
}

// ---- group ----

/// Go `groupViews`：全部分组 + 每个分组下的窗口数。
pub fn group_views(store: &Store) -> Vec<Value> {
    let groups = store.list_groups();
    let wins = store.list_windows();
    let mut counts: HashMap<String, i64> = HashMap::new();
    for w in &wins {
        if !w.group_id.is_empty() {
            *counts.entry(w.group_id.clone()).or_insert(0) += 1;
        }
    }
    groups
        .iter()
        .map(|g| {
            let mut v = into_object(serde_json::to_value(g).unwrap_or(Value::Null));
            v.insert(
                "count".into(),
                json!(counts.get(&g.id).copied().unwrap_or(0)),
            );
            Value::Object(v)
        })
        .collect()
}

/// Go `groupView{Group: g, Count: count}`。
pub fn group_view(g: &Group, count: i64) -> Value {
    let mut v = into_object(serde_json::to_value(g).unwrap_or(Value::Null));
    v.insert("count".into(), json!(count));
    Value::Object(v)
}

// ---- window ----

/// Go `decorator`：一次性建好 proxy / group 视图索引（每个代理/分组只序列化一次）。
pub struct Decorator {
    proxy_views: HashMap<String, Value>,
    group_views: HashMap<String, Value>,
}

/// Go `newDecorator`：建好全部代理 / 分组 / 计数的索引（共享一次只读快照）。
pub fn new_decorator(store: &Store) -> Decorator {
    let snap = store.read_snapshot();
    new_decorator_from(&snap)
}

/// 基于已加载的 [`whorl_store::Data`] 快照构建 decorator，不再重复读盘。
pub fn new_decorator_from(data: &whorl_store::Data) -> Decorator {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for w in &data.windows {
        if !w.group_id.is_empty() {
            *counts.entry(w.group_id.clone()).or_insert(0) += 1;
        }
    }
    let proxy_views = data
        .proxies
        .iter()
        .map(|p| (p.id.clone(), Value::Object(new_proxy_view(p))))
        .collect();
    let group_views = data
        .groups
        .iter()
        .map(|g| {
            (
                g.id.clone(),
                group_view(g, counts.get(&g.id).copied().unwrap_or(0)),
            )
        })
        .collect();
    Decorator {
        proxy_views,
        group_views,
    }
}

impl Decorator {
    /// Go `decorate`：把 proxyId / groupId 展开成对象。
    pub fn decorate(&self, w: &Window) -> Map<String, Value> {
        let proxy = if w.proxy_id.is_empty() {
            Value::Null
        } else {
            self.proxy_views
                .get(&w.proxy_id)
                .cloned()
                .unwrap_or(Value::Null)
        };
        let group = if w.group_id.is_empty() {
            Value::Null
        } else {
            self.group_views
                .get(&w.group_id)
                .cloned()
                .unwrap_or(Value::Null)
        };
        decorate_window(w, proxy, group)
    }
}

fn decorate_window(w: &Window, proxy: Value, group: Value) -> Map<String, Value> {
    let mut v = into_object(serde_json::to_value(w).unwrap_or(Value::Null));
    v.insert("proxy".into(), proxy);
    v.insert("group".into(), group);
    v.insert("running".into(), json!(false));
    v.insert("effectiveWindowWidth".into(), json!(0));
    v.insert("effectiveWindowHeight".into(), json!(0));
    v.insert("expectedScreen".into(), expected_screen(w));
    v
}

#[derive(Clone, Copy)]
struct BaseScreen {
    screen_width: i64,
    screen_height: i64,
    avail_width: i64,
    avail_height: i64,
    device_pixel_ratio: f64,
}

fn os_slot(os_type: &str) -> u8 {
    match os_type {
        "macos" => 1,
        "linux" => 2,
        _ => 0,
    }
}

fn avail_height_for(w: &Window, screen_height: i64) -> i64 {
    if screen_height <= 0 {
        return screen_height;
    }
    let ah = screen_height - whorl_fpgen::taskbar_for(w, screen_height);
    if ah <= 0 { screen_height } else { ah }
}

/// 按归一化 `(os_type, seed)` 缓存基础屏幕尺寸，并叠加当前窗口的 `screenPreset` 与 `taskbarHeight` 覆盖。
pub(crate) fn screen_fingerprint(w: &Window) -> whorl_fpgen::Fingerprint {
    use std::cell::RefCell;

    thread_local! {
        static SCREENS: RefCell<HashMap<(u8, i64), BaseScreen>> = RefCell::new(HashMap::new());
    }

    let key = (os_slot(&w.os_type), w.seed);
    let base = SCREENS
        .with(|c| c.borrow().get(&key).copied())
        .unwrap_or_else(|| {
            let full = whorl_fpgen::generate(&w.os_type, w.seed);
            let b = BaseScreen {
                screen_width: full.screen_width,
                screen_height: full.screen_height,
                avail_width: full.avail_width,
                avail_height: full.avail_height,
                device_pixel_ratio: full.device_pixel_ratio,
            };
            SCREENS.with(|c| {
                let mut g = c.borrow_mut();
                if g.len() >= 4096 {
                    g.clear();
                }
                g.insert(key, b);
            });
            b
        });

    let mut fp = whorl_fpgen::Fingerprint {
        screen_width: base.screen_width,
        screen_height: base.screen_height,
        avail_width: base.avail_width,
        avail_height: base.avail_height,
        device_pixel_ratio: base.device_pixel_ratio,
        ..whorl_fpgen::Fingerprint::default()
    };
    if let Some((sw, sh, dpr)) = w
        .screen_preset
        .as_deref()
        .and_then(whorl_fpgen::screen_preset_dims)
    {
        fp.screen_width = sw;
        fp.screen_height = sh;
        fp.avail_width = sw;
        fp.avail_height = avail_height_for(w, sh);
        fp.device_pixel_ratio = dpr;
    }
    fp
}

/// 列表与单条共用的派生屏幕视图（`expected_of` 的宽高/DPR + `expected_physical_from_expected` 的物理像素）。
fn expected_screen(w: &Window) -> Value {
    let fp = screen_fingerprint(w);
    let exp = whorl_fpgen::expected_of(w, &fp, 0);
    let (pw, ph) = expected_physical_from_expected(&exp, &fp);
    json!({
        "width": exp.screen_width,
        "height": exp.screen_height,
        "devicePixelRatio": go_number(exp.device_pixel_ratio),
        "physicalWidth": pw,
        "physicalHeight": ph,
    })
}

/// Go `alignView` 的替代：按窗口下标取对齐结果。
pub fn align_at(
    aligns: &[crate::model_ext::AlignResult],
    i: usize,
) -> Option<&crate::model_ext::AlignResult> {
    aligns.get(i)
}

/// 装饰单条窗口（只读取一次快照并只序列化当前窗口引用的 proxy / group）。
pub fn decorate_one(store: &Store, w: &Window) -> Map<String, Value> {
    if w.proxy_id.is_empty() && w.group_id.is_empty() {
        return decorate_window(w, Value::Null, Value::Null);
    }
    let snap = store.read_snapshot();
    let proxy = if w.proxy_id.is_empty() {
        Value::Null
    } else {
        snap.proxies
            .iter()
            .find(|p| p.id == w.proxy_id)
            .map(|p| Value::Object(new_proxy_view(p)))
            .unwrap_or(Value::Null)
    };
    let group = if w.group_id.is_empty() {
        Value::Null
    } else {
        snap.groups
            .iter()
            .find(|g| g.id == w.group_id)
            .map(|g| {
                let count = snap
                    .windows
                    .iter()
                    .filter(|win| win.group_id == w.group_id)
                    .count() as i64;
                group_view(g, count)
            })
            .unwrap_or(Value::Null)
    };
    decorate_window(w, proxy, group)
}

/// Go `s.withRuntime(v)`：补运行态（risk 摘要 / 端口 / 是否真活着 / 注入链 / 生效窗口尺寸）。
///
/// 委派 [`crate::runtime::with_runtime`]（唯一实现，含内存 Session 与 `runtime.json` 两源验活）。
pub fn with_runtime(
    app: &crate::app::App,
    v: Map<String, Value>,
    w: &Window,
) -> Map<String, Value> {
    crate::runtime::with_runtime(app, v, w)
}
