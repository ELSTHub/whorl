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
        "AccountFill",
        obj_schema(
            vec![
                (
                    "windowId",
                    str_d("在哪个运行中的环境里填（必填，环境没跑 → 409 window_not_running）"),
                ),
                (
                    "accountId",
                    str_d("仅 /accounts/fill 需要；/accounts/{id}/fill 由路径给出"),
                ),
                (
                    "loginUrl",
                    str_d(
                        "登录页地址。**给了就先导航过去再填**（环境默认停在 new-tab）；留空则用平台内置登录页，custom 平台留空且当前页没有表单 → 422 form_not_found",
                    ),
                ),
                (
                    "selectors",
                    obj_schema(
                        vec![
                            (
                                "username",
                                str_d("用户名输入框选择器，可给逗号分隔的多候选"),
                            ),
                            ("password", str_d("密码输入框选择器")),
                            ("submit", str_d("提交按钮选择器；只有 submit=true 时才点")),
                        ],
                        &[],
                    ),
                ),
                (
                    "submit",
                    bool_d("填完是否点提交按钮，默认 false（人工核对后再登）"),
                ),
                ("timeout", int_d("整体超时毫秒数，默认 20000")),
            ],
            &["windowId"],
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
        "MailConfig",
        obj_schema(
            vec![
                ("host", str_d("IMAP 主机")),
                ("port", int_d("端口；0 = 按 tls 取默认（993/143）")),
                (
                    "username",
                    str_d(
                        "登录账号。别名：account；只给 mailbox 且值形如邮箱地址时也会被当作 username",
                    ),
                ),
                (
                    "password",
                    str_d("密码；留空 = 沿用已保存的（不会因为编辑表单而清空）"),
                ),
                ("tls", bool_d("隐式 TLS（993）")),
                ("insecure", bool_d("跳过证书校验（自签的本机服务器）")),
                ("mailbox", str_d("收件箱目录，缺省 INBOX。别名：folder")),
                ("folder", str_d("mailbox 的别名")),
                ("account", str_d("username 的别名")),
            ],
            &["host", "username"],
        ),
    );
    add(
        "Workspace",
        obj_schema(vec![("name", str_d("工作空间名"))], &["name"]),
    );
    add(
        "Member",
        obj_schema(
            vec![
                (
                    "name",
                    str_d("成员名（本机版没有 userId 概念，成员就是一条名字+角色）"),
                ),
                (
                    "role",
                    enum_d(&["owner", "admin", "operator", "viewer"], "缺省 operator"),
                ),
            ],
            &["name"],
        ),
    );
    add(
        "Quota",
        obj_schema(
            vec![
                ("maxWindows", int_d("窗口额度")),
                ("maxProxies", int_d("代理额度")),
            ],
            &[],
        ),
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
        "Script",
        obj_schema(
            vec![
                ("name", str_d("")),
                ("description", str_d("")),
                ("onError", enum_d(&["stop", "continue"], "缺省 stop")),
                (
                    "steps",
                    arr_d(
                        obj_schema(
                            vec![
                                (
                                    "action",
                                    enum_d(
                                        &[
                                            "navigate",
                                            "click",
                                            "type",
                                            "wait",
                                            "eval",
                                            "screenshot",
                                            "assert",
                                        ],
                                        "",
                                    ),
                                ),
                                ("selector", str_d("click/type 用")),
                                ("url", str_d("navigate 用")),
                                ("value", str_d("type 的值 / assert 的表达式")),
                                ("ms", int_d("wait 毫秒")),
                            ],
                            &["action"],
                        ),
                        "",
                    ),
                ),
            ],
            &["name", "steps"],
        ),
    );
    add(
        "ScriptRun",
        obj_schema(
            vec![(
                "windowIds",
                arr_d(
                    str_d(""),
                    "在哪些环境上跑；空 = 该脚本上次用的（必须显式给）",
                ),
            )],
            &["windowIds"],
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
        obj_schema(vec![("id", str_d("32 位商店 id，或整条商店 URL"))], &["id"]),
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
        "SyncSwitches",
        obj_schema(
            vec![
                ("cookies", bool_d("导出/导入是否包含 cookies")),
                ("storage", bool_d("")),
                ("history", bool_d("")),
                ("bookmarks", bool_d("")),
                ("passwords", bool_d("")),
                ("extensions", bool_d("")),
                ("preferences", bool_d("")),
                ("localStorage", bool_d("")),
                ("indexedDB", bool_d("")),
                ("serviceWorkers", bool_d("")),
            ],
            // 同 WindowCreate：Go 传的是 `objSchema(props, "")` → `"required":[""]`。
            &[""],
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
        "put /windows/{id}" => (
            r(JSON_OBJECT),
            "局部更新，白名单字段与创建同一份（applyPatch）。",
        ),
        "post /windows/{id}/import" => (
            obj_schema(vec![("path", str_d("本机绝对路径"))], &["path"]),
            "也接受 application/gzip 原始 body。",
        ),
        "post /windows/arrange" => (r("Arrange"), ""),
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
        "post /windows/{id}/risk-check" => (obj_schema(vec![], &[]), ""),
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
        // ---- 内核 / 设置 / 同步 ----
        "post /kernel/download" => (r("KernelDownload"), ""),
        "post /kernel/integrity" => (
            obj_schema(vec![("force", bool_d("忽略 60s 缓存"))], &[]),
            "",
        ),
        "put /settings" => (r("Settings"), ""),
        "put /sync" => (r("SyncSwitches"), ""),
        "post /sync/start" => (
            obj_schema(
                vec![
                    ("masterId", str_d("主窗口 id（运行中，非零 CDP）")),
                    (
                        "slaveIds",
                        arr_d(str_d(""), "从窗口 id 列表（至少一个，主窗口会被剔除）"),
                    ),
                    (
                        "opts",
                        json!({
                            "type": "object",
                            "additionalProperties": true,
                            "description": "{scale, forwardClick, forwardWheel, forwardKey}"
                        }),
                    ),
                ],
                &["masterId", "slaveIds"],
            ),
            "",
        ),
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
        // ---- 账号池（新增域 1）----
        "post /accounts" => (r("Account"), ""),
        "post /accounts/batch" => (
            r("AccountBatch"),
            "顶层 platform 作为整批默认值（单条显式 platform 优先）；单条不合格只跳过不整批失败。",
        ),
        "post /accounts/fill" => (r("AccountFill"), "不带 id 版，body 里要 accountId。"),
        "post /accounts/{id}/fill" => (r("AccountFill"), ""),
        "put /accounts/{id}" => (
            r("Account"),
            "password 传空串=不改，显式 clearPassword=true 才清。",
        ),
        "post /accounts/{id}/bind" => (r("BindRef"), ""),
        "post /accounts/{id}/unbind" => (r("BindRef"), ""),
        // ---- RPA（新增域 2）----
        "post /scripts" => (r("Script"), ""),
        "put /scripts/{id}" => (r("Script"), ""),
        "post /scripts/{id}/run" => (
            r("ScriptRun"),
            "202 立即返回 run 列表；日志走 GET /runs/{id}/logs 轮询。",
        ),
        "post /runs/{id}/cancel" => (obj_schema(vec![], &[]), ""),
        // ---- 工作空间 / 成员 / 额度（新增域 3）----
        "post /workspaces" => (r("Workspace"), "只吃 name；额度与 owner 成员自动补。"),
        "put /workspaces/{id}" => (r("Workspace"), "只改名字，id 不可变。"),
        "post /workspaces/{id}/members" => (
            r("Member"),
            "字段是 name + role（没有 userId —— 本机版成员就是名字）。",
        ),
        "put /workspaces/{id}/members/{mid}" => (r("Member"), ""),
        "put /workspaces/{id}/quota" => (r("Quota"), ""),
        // ---- 邮件（新增域 4）----
        "post /mail/config" => (
            r("MailConfig"),
            "字段名是 mailbox（别名 folder）、username（别名 account）；密码留空=沿用。",
        ),
        "post /mail/extract-code" => (
            obj_schema(
                vec![
                    ("subject", str_d("按主题子串过滤")),
                    ("regex", str_d("自定义正则，默认内置「验证码附近数字」")),
                    ("limit", int_d("最多看几封，默认 20")),
                ],
                &[],
            ),
            "",
        ),
        "post /mail/test" => (obj_schema(vec![], &[]), ""),
        // ---- Agent / 更新 ----
        "post /agent/execute" => (
            obj_schema(
                vec![
                    ("action", str_d("8 个动作之一，见 GET /agent/schema")),
                    ("params", r(JSON_OBJECT)),
                ],
                &["action"],
            ),
            "",
        ),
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
            let body = match body_spec(&key) {
                Some((schema, desc)) => json_body(schema, desc),
                None => json_body(r(JSON_OBJECT), ""),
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
