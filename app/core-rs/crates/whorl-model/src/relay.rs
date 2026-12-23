//! 中转节点目录接口。
//!
//! 独立分发版本不预置、不发现、不硬编码任何节点地址或节点 ID。保留查询接口的
//! 形状以兼容调用方，但目录为空。中转节点必须由使用者在运行时显式配置；不要把
//! 示例地址或服务商预设写回这里，否则它们会随二进制一同分发。

use serde::Deserialize;
use serde_json::Value;

use crate::Relay;

fn null_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

fn null_i64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(Option::<i64>::deserialize(d)?.unwrap_or_default())
}

/// 对象形态的落点：独立于 `Relay`，避免自定义 `Deserialize` 再进 `relay_from_value` 递归。
/// Go 的 `json.Unmarshal` 对 string/int 字段收到 `null` 保持零值，这里同样放行。
#[derive(Deserialize)]
struct RelayObject {
    #[serde(default, rename = "id", deserialize_with = "null_string")]
    id: String,
    #[serde(default, rename = "host", deserialize_with = "null_string")]
    host: String,
    #[serde(default, rename = "port", deserialize_with = "null_i64")]
    port: i64,
    #[serde(default, rename = "protocol", deserialize_with = "null_string")]
    protocol: String,
    #[serde(default, rename = "username", deserialize_with = "null_string")]
    username: String,
    #[serde(default, rename = "password", deserialize_with = "null_string")]
    password: String,
}

impl From<RelayObject> for Relay {
    fn from(o: RelayObject) -> Self {
        Self {
            id: o.id,
            host: o.host,
            port: o.port,
            protocol: o.protocol,
            username: o.username,
            password: o.password,
        }
    }
}

/// 对象 → `Relay`：先按 Go 的规则做顶层键名归一（精确优先、其次大小写不敏感），
/// 再用独立结构体解析；未知键忽略、缺键取零值。
pub(crate) fn relay_object_from_value(v: &Value) -> Result<Relay, serde_json::Error> {
    let mut canonical = v.clone();
    crate::canonicalize_keys(&mut canonical, Relay::JSON_KEYS);
    serde_json::from_value::<RelayObject>(canonical).map(Relay::from)
}

/// 返回目录内容。独立版本没有内置节点，始终为空。
#[must_use]
pub fn relay_catalog() -> Vec<Relay> {
    Vec::new()
}

/// 查询内置节点。独立版本不预置节点，始终返回 `None`；不会按 ID 猜测地址。
#[must_use]
pub fn lookup_relay(id: &str) -> Option<Relay> {
    let _ = id;
    None
}

/// 可用内置节点 ID 列表。独立版本不预置节点，始终为空。
#[must_use]
pub fn relay_ids() -> Vec<String> {
    Vec::new()
}
