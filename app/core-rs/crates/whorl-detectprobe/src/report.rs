//! 检测结论的数据结构与红绿项统计。
//!
//! 本 crate 是与注入层完全独立的检测自评探针：JS 探针、最小 CDP 客户端与
//! runtime.json 读取都在本 crate 内自写，不依赖注入 / 指纹生成 / 启动器那座依赖山，
//! 避免用被检对象自己的实现给它打分。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 单项检测结论。`detail` 是给人看的一段可读证据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub ok: bool,
    pub detail: String,
}

/// 红绿项计数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Summary {
    pub total: usize,
    pub green: usize,
    pub red: usize,
}

/// 一次检测的完整输出。`summary` 放在字段末尾，便于阅读。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub tool: String,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub port: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub started_at: String,
    pub duration_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<String>,
    pub items: Vec<Item>,
    pub summary: Summary,
}

// Go `Port int json:"port,omitempty"`：0 视为未设置。
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

/// 统计 items 的红绿项。不含任何隐藏的"软项"逻辑：`ok=false` 就计红。
pub fn summarize(items: &[Item]) -> Summary {
    let mut s = Summary {
        total: items.len(),
        ..Summary::default()
    };
    for it in items {
        if it.ok {
            s.green += 1;
        } else {
            s.red += 1;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, ok: bool) -> Item {
        Item {
            id: id.into(),
            ok,
            detail: String::new(),
        }
    }

    #[test]
    fn summarize_counts_green_red() {
        let s = summarize(&[item("a", true), item("b", false), item("c", true)]);
        assert_eq!(
            s,
            Summary {
                total: 3,
                green: 2,
                red: 1
            }
        );
    }

    #[test]
    fn summarize_empty() {
        assert_eq!(summarize(&[]), Summary::default());
    }

    #[test]
    fn report_json_field_names() {
        let r = Report {
            tool: "detectprobe".into(),
            port: 0,
            target_id: String::new(),
            url: "http://127.0.0.1:9333".into(),
            started_at: "2026-01-01T00:00:00Z".into(),
            duration_ms: 12,
            context: Some(serde_json::json!({"ua": "x"})),
            limits: vec!["l".into()],
            items: vec![item("a", true)],
            summary: Summary {
                total: 1,
                green: 1,
                red: 0,
            },
        };
        let v = serde_json::to_value(&r).unwrap();
        let obj = v.as_object().unwrap();
        assert!(obj.get("port").is_none());
        assert!(obj.get("targetId").is_none());
        assert_eq!(obj["url"], "http://127.0.0.1:9333");
        assert_eq!(obj["startedAt"], "2026-01-01T00:00:00Z");
        assert_eq!(obj["durationMs"], 12);
        assert_eq!(obj["context"]["ua"], "x");
        assert_eq!(obj["limits"][0], "l");
        assert_eq!(obj["items"][0]["id"], "a");
        assert_eq!(obj["items"][0]["ok"], true);
        assert_eq!(obj["summary"]["red"], 0);
    }
}
