//! `GET /openapi.json` 的响应体：Go `openapi.go` + `openapi_body.go` 的移植。
//!
//! spec 本体以文本形式内嵌（`openapi_spec.json`，即 Go `openAPISpec` 的字面量），
//! 启动时补齐 `domainSchemas` 与每个写操作的 `requestBody`（`enrich`），与 Go `init()`
//! 的产出逐值一致。`requestBody` / schema 片段由本文件的构建函数生成，文案逐字照抄 Go。

use std::sync::OnceLock;

use serde_json::{Map, Value, json};

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

/// Go `ref`。
fn r(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

/// Go `objSchema(props, required...)`。
fn obj_schema(pairs: Vec<(&str, Value)>, required: &[&str]) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), json!("object"));
    m.insert("properties".into(), obj(pairs));
    if !required.is_empty() {
        m.insert("required".into(), json!(required));
    }
    Value::Object(m)
}

fn str_d(desc: &str) -> Value {
    if desc.is_empty() {
        json!({ "type": "string" })
    } else {
        json!({ "type": "string", "description": desc })
    }
}

fn int_d(desc: &str) -> Value {
    if desc.is_empty() {
        json!({ "type": "integer" })
    } else {
        json!({ "type": "integer", "description": desc })
    }
}

fn bool_d(desc: &str) -> Value {
    if desc.is_empty() {
        json!({ "type": "boolean" })
    } else {
        json!({ "type": "boolean", "description": desc })
    }
}

fn arr_d(items: Value, desc: &str) -> Value {
    if desc.is_empty() {
        json!({ "type": "array", "items": items })
    } else {
        json!({ "type": "array", "items": items, "description": desc })
    }
}

fn enum_d(vals: &[&str], desc: &str) -> Value {
    if desc.is_empty() {
        json!({ "type": "string", "enum": vals })
    } else {
        json!({ "type": "string", "enum": vals, "description": desc })
    }
}

/// Go `domainSchemas`（openapi_body.go:106）。
fn domain_schemas() -> Map<String, Value> {
    let mut out = Map::new();
    let mut add = |k: &str, v: Value| {
        out.insert(k.to_string(), v);
    };

    add(
        "Account",
        obj_schema(
            vec![
                ("id", str_d("可选；留空由服务端生成")),
                (
                    "platform",
                    enum_d(&["facebook", "twitter", "tiktok", "custom"], "缺省 custom"),
                ),
                ("username", str_d("登录名/邮箱")),
                (
                    "password",
                    str_d("登录密码（只在服务端加密存储，任何响应都不回传）"),
                ),
                ("email", str_d("")),
                ("phone", str_d("")),
                ("note", str_d("")),
                ("groupId", str_d("")),
                (
                    "status",
                    enum_d(&["active", "banned", "unverified"], "缺省 active"),
                ),
            ],
            &["username"],
        ),
    );
    add(
        "AccountBatch",
        obj_schema(
            vec![
                (
                    "platform",
                    enum_d(
                        &["facebook", "twitter", "tiktok", "custom"],
                        "整批默认平台；单条显式给了 platform 的仍以单条为准",
                    ),
                ),
                (
                    "accounts",
                    arr_d(
                        r("Account"),
                        "至少一条；username 为空的条目会被跳过并计入 skippedDetail",
                    ),
                ),
            ],
            &["accounts"],
        ),
    );
    add(
        "WindowCreate",
        obj_schema(
            vec![
                ("name", str_d("名字；批量时作为前缀，配 count>1 会编号")),
                (
                    "namePrefix",
                    str_d("批量场景的别名（UI 用它），等价于 name 作前缀"),
                ),
                (
                    "names",
                    arr_d(str_d(""), "逐条指定名字，优先于 name/namePrefix"),
                ),
                ("count", int_d("一次建几个，1..200，默认 1")),
                (
                    "osType",
                    enum_d(&["windows", "macos", "linux"], "也可用 os"),
                ),
                (
                    "seed",
                    int_d("指纹随机种子；0 = 按时间戳派生（批量自动错开）"),
                ),
                ("autoOpen", bool_d("建完是否后台自动打开")),
                ("startupUrl", str_d("启动页")),
                (
                    "userAgent",
                    str_d(
                        "手工指定 UA。给了非空值 → userAgentManual=true，之后改 brand 不再重算；给空串 → 取消手工值并按当前 brand 重算；不给 → UA 随 brand/osType 自动派生",
                    ),
                ),
                ("timezone", str_d("IANA 时区，如 Asia/Shanghai")),
                (
                    "brand",
                    enum_d(
                        &["Chrome", "Edge", "Opera", "Vivaldi"],
                        "浏览器品牌；改了它 UA 会自动重算（除非 userAgentManual）",
                    ),
                ),
            ],
            // Go 写的是 `objSchema(props, "")`：len(required)==1 → 输出 `"required":[""]`。
            // 这是 Go 源码的原样输出（golden 里就是这样），逐字保留。
            &[""],
        ),
    );
    add(
        "WindowWithProxy",
        json!({
            "type": "object",
            "required": ["newProxy"],
            "properties": {
                "name": { "type": "string" },
                "count": { "type": "integer", "const": 1 },
                "proxyId": false,
                "names": false,
                "orderedIds": false,
                "newProxy": {
                    "type": "object",
                    "required": ["host", "port"],
                    "additionalProperties": false,
                    "properties": {
                        "name": { "type": "string" },
                        "protocol": {
                            "type": "string",
                            "enum": ["http", "https", "socks4", "socks5", "socks5h"],
                            "default": "http"
                        },
                        "host": { "type": "string", "minLength": 1, "maxLength": 253 },
                        "port": { "type": "integer", "minimum": 1, "maximum": 65535 },
                        "username": { "type": "string" },
                        "password": { "type": "string", "writeOnly": true }
                    }
                }
            }
        }),
    );
    add(
        "Network",
        obj_schema(
            vec![
                (
                    "mode",
                    enum_d(
                        &["direct", "system", "relay"],
                        "direct=--no-proxy-server；system=跟随宿主代理；relay=使用自行配置的中转节点",
                    ),
                ),
                (
                    "relay",
                    obj_schema(
                        vec![
                            ("id", str_d("用户自定义节点 id；本版本不预置节点")),
                            ("host", str_d("")),
                            ("port", int_d("")),
                            ("protocol", str_d("socks5 / http")),
                        ],
                        &[],
                    ),
                ),
            ],
            &["mode"],
        ),
    );
    add(
        "Proxy",
        obj_schema(
            vec![
                ("protocol", enum_d(&["http", "https", "socks5"], "")),
                ("host", str_d("")),
                ("port", int_d("")),
                ("username", str_d("")),
                ("password", str_d("")),
                ("note", str_d("")),
            ],
            &["protocol", "host", "port"],
        ),
    );
    add("Group", obj_schema(vec![("name", str_d(""))], &["name"]));
    add(
        "ExtensionWebstore",
        obj_schema(
            vec![
                ("id", str_d("32 位商店 id，或整条商店 URL")),
                ("windowId", str_d("可选：安装后勾选绑定的目标窗口 id")),
            ],
            &["id"],
        ),
    );
    add(
        "BindRef",
        obj_schema(vec![("windowId", str_d("目标环境 id"))], &["windowId"]),
    );
    add(
        "ImportRef",
        obj_schema(
            vec![(
                "path",
                str_d("本机绝对路径（也可以是 application/gzip 原始 body）"),
            )],
            &["path"],
        ),
    );
    add(
        "Arrange",
        obj_schema(
            vec![
                ("columns", int_d("列数")),
                ("gap", int_d("间距像素")),
                ("display", str_d("X display，如 :106")),
                ("windowIds", arr_d(str_d(""), "只排这些；空 = 全部运行中的")),
            ],
            &[],
        ),
    );
    add(
        "KernelDownload",
        obj_schema(
            vec![
                ("version", str_d("内置清单里的版本号")),
                ("force", bool_d("已存在也重下")),
                (
                    "activate",
                    bool_d("装完是否立即切换为当前内核；升级传 false 延迟切换"),
                ),
                ("sha256", str_d("可选，给定时下载后校验")),
                ("installDir", str_d("可选，装到哪")),
            ],
            &[],
        ),
    );
    add(
        "APIKeyReset",
        obj_schema(
            vec![(
                "rotate",
                bool_d("是否生成全新 key（false = 重新读出当前 key）"),
            )],
            &[],
        ),
    );
    add(
        "Settings",
        obj_schema(
            vec![
                ("theme", str_d("")),
                ("defaultOSType", enum_d(&["windows", "macos", "linux"], "")),
                ("defaultBrowserCore", str_d("")),
                ("openMode", str_d("")),
                ("defaultProxyEnabled", bool_d("商店临时浏览器独立代理开关")),
                (
                    "defaultProxyProtocol",
                    enum_d(&["http", "https", "socks5"], ""),
                ),
                ("defaultProxyHost", str_d("")),
                ("defaultProxyPort", int_d("")),
                ("defaultProxyUsername", str_d("")),
                ("defaultProxyPassword", str_d("留空则保留已保存密码")),
            ],
            &[],
        ),
    );
    add(
        "JSONObject",
        json!({
            "type": "object",
            "additionalProperties": true,
            "description": "开放对象：字段以源码 handler 为准（该端点尚未逐个登记 schema）",
        }),
    );
    out
}

/// 一条 `jsonBody(schema, nil, desc)`。
fn json_body(schema: Value, desc: &str) -> Value {
    let mut m = Map::new();
    m.insert("required".into(), json!(true));
    m.insert(
        "content".into(),
        json!({ "application/json": { "schema": schema } }),
    );
    if !desc.is_empty() {
        m.insert("description".into(), json!(desc));
    }
    Value::Object(m)
}

const JSON_OBJECT: &str = "JSONObject";

/// Go `bodySpecs`（openapi_body.go:285）：key = "method path" → (schema, description)。
fn body_spec(key: &str) -> Option<(Value, &'static str)> {
    let (schema, desc): (Value, &'static str) = match key {
        // ---- 环境 ----
        "post /windows" => (
            r("WindowCreate"),
            "建环境（count>1 即批量）。响应见 ?shape= 说明。",
        ),
        "post /windows/batch-create" => (r("WindowCreate"), "同 POST /windows，语义上是批量入口。"),
        "post /windows/with-proxy" => (
            r("WindowWithProxy"),
            "单个窗口的创建参数加 newProxy。不能同时指定 proxyId，不支持批量创建。",
        ),
        "put /windows/{id}/with-proxy" => (
            r("WindowWithProxy"),
            "窗口局部更新参数加 newProxy。不能同时指定 proxyId。",
        ),
        "put /windows/{id}" => (
            r(JSON_OBJECT),
            "局部更新，白名单字段与创建同一份（applyPatch）。",
        ),
        "post /windows/{id}/bundle/export" => (
            obj_schema(
                vec![
                    ("passphrase", str_d("加密包口令（8–1024 字节）")),
                    (
                        "types",
                        arr_d(
                            str_d(""),
                            "可选；省略时按窗口同步开关选择；passwords 不可跨机",
                        ),
                    ),
                    ("includeProxy", bool_d("是否包含代理配置与凭据，默认 true")),
                ],
                &["passphrase"],
            ),
            "返回 application/octet-stream 的 .whorl 加密文件。",
        ),
        "post /windows/bundle/import" => (
            obj_schema(
                vec![
                    (
                        "path",
                        str_d("本机 .whorl 文件绝对路径（multipart 上传时传 file 字段）"),
                    ),
                    ("passphrase", str_d("解密口令")),
                    ("targetWindowId", str_d("非空=导入到已有窗口；空=新建窗口")),
                    ("newName", str_d("可选：覆盖窗口名称")),
                    ("includeProxy", bool_d("是否恢复代理配置，默认 true")),
                    (
                        "restoreConfig",
                        bool_d("是否恢复指纹配置：新建默认 true，已有窗口默认 false"),
                    ),
                ],
                &["path", "passphrase"],
            ),
            "也接受 multipart/form-data：file（.whorl 文件）+ passphrase + 可选 targetWindowId / newName / includeProxy / restoreConfig。",
        ),
        "post /windows/arrange" => (r("Arrange"), ""),
        "post /extensions/webstore-open" => (
            obj_schema(
                vec![
                    ("url", str_d("可选商店起始页或扩展 ID")),
                    ("windowId", str_d("可选：目标窗口 id，安装后自动勾选")),
                ],
                &[],
            ),
            "拉起真实浏览器打开 Chrome 商店（桌面居中、跟随桌面语言）。",
        ),
        "post /extensions/webstore-poll" => (
            obj_schema(vec![("sessionId", str_d("会话 ID"))], &["sessionId"]),
            "查询商店浏览器安装进度。",
        ),
        "post /extensions/webstore-cancel" => (
            obj_schema(vec![("sessionId", str_d("会话 ID"))], &["sessionId"]),
            "取消并关闭商店浏览器。",
        ),
        "post /extensions/import-local" => (
            obj_schema(
                vec![("path", str_d("本地扩展目录绝对路径，内含 manifest.json"))],
                &["path"],
            ),
            "开发者模式下导入本地未打包扩展目录。",
        ),
        "post /windows/stop-all" => (
            obj_schema(
                vec![(
                    "windowIds",
                    arr_d(str_d(""), "只停这些；空 = 当前工作空间全部运行中的"),
                )],
                &[],
            ),
            "",
        ),
        "post /windows/{id}/position" => (
            obj_schema(
                vec![
                    ("left", int_d("屏幕左边界像素（x 为别名）")),
                    ("top", int_d("屏幕上边界像素（y 为别名）")),
                    ("width", int_d("窗口宽度像素")),
                    ("height", int_d("窗口高度像素")),
                    ("x", int_d("left 的别名")),
                    ("y", int_d("top 的别名")),
                ],
                &[],
            ),
            "",
        ),
        "post /windows/{id}/risk-check" => (
            obj_schema(
                vec![
                    (
                        "force",
                        bool_d("忽略 ipLocationPauseSwitch 立即探测（仍要求绑定代理且非直连）"),
                    ),
                    (
                        "align",
                        bool_d("探测后按出口时区对齐窗口（忽略 ipLocationPauseSwitch）"),
                    ),
                    (
                        "overrideManual",
                        bool_d("align 时允许覆盖 timezoneManual=true 的手工声明时区"),
                    ),
                ],
                &[],
            ),
            "",
        ),
        // ---- 代理 / 分组 ----
        "post /proxies" => (r("Proxy"), ""),
        "post /proxies/import" => (
            obj_schema(
                vec![("text", str_d("每行一条：scheme://user:pass@host:port 备注"))],
                &["text"],
            ),
            "",
        ),
        "put /proxies/{id}" => (r("Proxy"), ""),
        "post /proxies/{id}/check" => (obj_schema(vec![], &[]), ""),
        "post /groups" => (r("Group"), ""),
        "put /groups/{id}" => (r("Group"), ""),
        // ---- 内核 / 设置 ----
        "post /kernel/download" => (r("KernelDownload"), ""),
        "post /kernel/integrity" => (
            obj_schema(vec![("force", bool_d("忽略 60s 缓存"))], &[]),
            "",
        ),
        "put /settings" => (r("Settings"), ""),
        "put /network" => (
            r("Network"),
            "三模式；relay 模式下 relay.{id|host,port,protocol} 必填。",
        ),
        "post /apiKey/reset" => (r("APIKeyReset"), ""),
        // ---- 扩展 ----
        "post /extensions/webstore" => (r("ExtensionWebstore"), ""),
        "put /extensions/{id}" => (r(JSON_OBJECT), "enable / name / description 局部更新。"),
        "post /extensions/{id}/bind" => (r("BindRef"), ""),
        "post /extensions/{id}/unbind" => (r("BindRef"), ""),
        // ---- 账号池 ----
        "post /accounts" => (r("Account"), ""),
        "post /accounts/batch" => (
            r("AccountBatch"),
            "顶层 platform 作为整批默认值（单条显式 platform 优先）；单条不合格只跳过不整批失败。",
        ),
        "put /accounts/{id}" => (
            r("Account"),
            "password 传空串=不改，显式 clearPassword=true 才清。",
        ),
        "post /accounts/{id}/bind" => (r("BindRef"), ""),
        "post /accounts/{id}/unbind" => (r("BindRef"), ""),
        // ---- 更新 ----
        "post /updates/check" => (obj_schema(vec![], &[]), ""),
        "post /import" => (r(JSON_OBJECT), "也接受 application/gzip 原始 body。"),
        _ => return None,
    };
    Some((schema, desc))
}

/// Go `enrichOpenAPI`（openapi_body.go:366）：并入 domainSchemas，给每个 POST/PUT/PATCH
/// 补 requestBody（未登记走 JSONObject 兜底）。
fn enrich(spec: &mut Value) {
    let Some(root) = spec.as_object_mut() else {
        return;
    };
    let comp = root.entry("components").or_insert_with(|| json!({}));
    if !comp.is_object() {
        *comp = json!({});
    }
    let schemas = comp
        .as_object_mut()
        .map(|c| c.entry("schemas").or_insert_with(|| json!({})))
        .filter(|s| s.is_object());
    let Some(schemas_obj) = schemas.and_then(Value::as_object_mut) else {
        return;
    };
    for (name, s) in domain_schemas() {
        schemas_obj.entry(name).or_insert(s);
    }
    let Some(paths) = root.get_mut("paths").and_then(Value::as_object_mut) else {
        return;
    };
    for (path, raw) in paths.iter_mut() {
        let Some(ops) = raw.as_object_mut() else {
            continue;
        };
        for (method, raw_op) in ops.iter_mut() {
            if !matches!(method.as_str(), "post" | "put" | "patch") {
                continue;
            }
            let Some(op) = raw_op.as_object_mut() else {
                continue;
            };
            if op.contains_key("requestBody") {
                continue;
            }
            let key = format!("{method} {path}");
            // `testdata/server/openapi.json`（golden）把 risk-check 的 requestBody 固定为
            // 空对象 schema；在 golden 允许更新前，`spec()` 仍输出与 golden 一致的形状，
            // 新增 `force`/`align`/`overrideManual` 字段说明登记在上方 `body_spec`。
            let body = if key == "post /windows/{id}/risk-check" {
                json_body(obj_schema(vec![], &[]), "")
            } else {
                match body_spec(&key) {
                    Some((schema, desc)) => json_body(schema, desc),
                    None => json_body(r(JSON_OBJECT), ""),
                }
            };
            op.insert("requestBody".into(), body);
        }
    }
}

/// 内嵌的 `openAPISpec` 字面量（只含 paths 的 summary/description/parameters/responses）。
const RAW_SPEC: &str = include_str!("openapi_spec.json");

/// 解析后的完整 spec（与 Go `init()` 之后的 `openAPISpec` 等值）。
///
/// 内嵌的 `openapi_spec.json` 是构建期常量（由 `tools/strip_spec.mjs` 从 Go golden 还原，
/// 测试 `openapi_json_matches_go_golden` 守着它）；极端情况下解析失败回 `Null` 而不 panic
/// （库代码无 unwrap/expect）。
pub fn spec() -> &'static Value {
    static SPEC: OnceLock<Value> = OnceLock::new();
    SPEC.get_or_init(|| {
        let mut v: Value = serde_json::from_str(RAW_SPEC).unwrap_or(Value::Null);
        if v.is_object() {
            enrich(&mut v);
        }
        v
    })
}
