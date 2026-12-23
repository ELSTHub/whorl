//! 键名归一：模拟 Go `encoding/json` 反序列化"键名不区分大小写"的那一半行为。
//!
//! Go 解码结构体时对每个键先找**精确匹配**的字段，找不到再做一次大小写不敏感匹配；
//! serde 则完全区分大小写。`canonicalize_keys` 只处理**顶层对象**：把与 `keys` 之一
//! 忽略大小写相等的键改成规范拼写；嵌套对象由调用方按类型分别处理（每个 generated
//! 结构体都带 `JSON_KEYS`）。
//!
//! 重复键的胜负与 Go 一致：按 JSON 文本顺序，后者覆盖前者。

use serde_json::Map;
use serde_json::Value;

/// 把 `value`（对象）里与 `keys` 之一忽略大小写相等的键改成规范拼写。非对象值原样不动。
pub fn canonicalize_keys(value: &mut Value, keys: &'static [&'static str]) {
    let Some(map) = value.as_object_mut() else {
        return;
    };
    // 快速路径：所有键都已精确匹配（或不在 keys 里）则不动。
    let needs = map.keys().any(|k| canonical_of(k, keys).is_some());
    if !needs {
        return;
    }
    let mut out = Map::new();
    for (k, v) in map.iter() {
        let target = match canonical_of(k, keys) {
            Some(c) => c.to_string(),
            None => k.clone(),
        };
        out.insert(target, v.clone());
    }
    *map = out;
}

/// 键 `k` 对应的规范拼写；精确匹配或不在 `keys` 里时返回 `None`。
fn canonical_of(k: &str, keys: &'static [&'static str]) -> Option<&'static str> {
    keys.iter()
        .find(|c| **c != k && c.eq_ignore_ascii_case(k))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Window;
    use serde_json::json;

    #[test]
    fn renames_case_variants_and_keeps_exact() {
        let mut v = json!({"Name": "a", "osType": "windows", "OSTYPE": "linux", "other": 1});
        canonicalize_keys(&mut v, Window::JSON_KEYS);
        assert_eq!(v, json!({"name": "a", "osType": "linux", "other": 1}));
    }

    #[test]
    fn non_object_untouched() {
        let mut v = json!([{"Name": "a"}]);
        canonicalize_keys(&mut v, Window::JSON_KEYS);
        assert_eq!(v, json!([{"Name": "a"}]));
    }

    #[test]
    fn later_wins_like_go() {
        let mut v = json!({"Name": 1, "name": 2});
        canonicalize_keys(&mut v, Window::JSON_KEYS);
        assert_eq!(v, json!({"name": 2}));
        let mut v = json!({"name": 2, "Name": 1});
        canonicalize_keys(&mut v, Window::JSON_KEYS);
        assert_eq!(v, json!({"name": 1}));
    }
}
