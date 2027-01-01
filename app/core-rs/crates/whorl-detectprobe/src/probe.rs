//! 独立探针脚本的嵌入、执行与结果解析。

use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// 探针脚本源，编译期原样嵌入自 `probe.js`。
const PROBE_JS: &str = include_str!("probe.js");

/// 探针脚本运行 / 解析失败。
#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("detectprobe: nil Evaluator")]
    NilEvaluator,
    #[error("运行探针脚本失败: {0}")]
    Eval(String),
    #[error("探针脚本没有返回结果")]
    EmptyResult,
    #[error("解析探针结果失败: {0}")]
    Parse(String),
    #[error("探针结果没有 items")]
    NoItems,
}

/// Evaluator 是探测所需的最小能力：在页面 session 上执行一段 JS 并读回 JSON 值。
/// 用 trait 是为了单测可注入假实现，不依赖真浏览器。
pub trait Evaluator: Send + Sync {
    /// 执行 `expr`，返回 JSON 值。失败用可读字符串描述。
    fn eval<'a>(
        &'a self,
        session_id: &'a str,
        expr: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>>;
}

/// 返回脚本源，供测试和不依赖嵌入的调用方使用。
#[must_use]
pub fn probe_script() -> &'static str {
    PROBE_JS
}

#[derive(Debug, Serialize, Deserialize)]
struct ProbeResult {
    #[serde(default)]
    items: Vec<super::report::Item>,
    #[serde(default)]
    context: Option<Value>,
    #[serde(default)]
    limits: Vec<String>,
}

/// 在 `session_id` 对应的页面上下文里运行独立探针脚本，解析为 items/context/limits。
///
/// 对应 Go `Probe(ctx, ev, sessionID)`；Rust 侧 `ev` 以 `Option` 表达 Go 的 nil 接口。
pub async fn probe(
    ev: Option<&dyn Evaluator>,
    session_id: &str,
) -> Result<(Vec<super::report::Item>, Option<Value>, Vec<String>), ProbeError> {
    let ev = ev.ok_or(ProbeError::NilEvaluator)?;
    let raw = ev
        .eval(session_id, PROBE_JS)
        .await
        .map_err(ProbeError::Eval)?;
    if raw.is_null() {
        // Go：CDP 的 result.value 缺失（JS 返回 undefined）时 RawMessage 为空
        // → "探针脚本没有返回结果"。
        return Err(ProbeError::EmptyResult);
    }
    let pr: ProbeResult =
        serde_json::from_value(raw).map_err(|e| ProbeError::Parse(e.to_string()))?;
    if pr.items.is_empty() {
        return Err(ProbeError::NoItems);
    }
    Ok((pr.items, pr.context, pr.limits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Item, summarize};
    use std::sync::Mutex;

    struct FakeEvaluator {
        last_expr: Mutex<String>,
        reply: Result<Value, String>,
    }

    impl FakeEvaluator {
        fn ok(reply: &str) -> Self {
            Self {
                last_expr: Mutex::new(String::new()),
                reply: Ok(serde_json::from_str(reply).unwrap_or(Value::Null)),
            }
        }
        fn raw(reply: Value) -> Self {
            Self {
                last_expr: Mutex::new(String::new()),
                reply: Ok(reply),
            }
        }
    }

    impl Evaluator for FakeEvaluator {
        fn eval<'a>(
            &'a self,
            _session_id: &'a str,
            expr: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
            *self.last_expr.lock().unwrap() = expr.to_string();
            let reply = self.reply.clone();
            Box::pin(async move { reply })
        }
    }

    #[tokio::test]
    async fn parses_result() {
        let fe = FakeEvaluator::ok(
            r#"{"items":[{"id":"native.functions","ok":true,"detail":"ok"},{"id":"webgl.platform","ok":false,"detail":"bad"}],"context":{"url":"http://127.0.0.1/"},"limits":["x"]}"#,
        );
        let (items, pctx, limits) = probe(Some(&fe), "S1").await.unwrap();
        assert_eq!(*fe.last_expr.lock().unwrap(), probe_script());
        assert_eq!(items.len(), 2);
        assert!(items[0].ok);
        assert!(!items[1].ok);
        assert!(pctx.is_some());
        assert_eq!(limits, vec!["x".to_string()]);
        let s = summarize(&items);
        assert_eq!((s.red, s.green, s.total), (1, 1, 2));

        // value 缺失（JS undefined）→ 探针脚本没有返回结果。
        assert!(matches!(
            probe(Some(&FakeEvaluator::raw(Value::Null)), "S1").await,
            Err(ProbeError::EmptyResult)
        ));
        assert!(matches!(
            probe(Some(&FakeEvaluator::ok(r#"{"items":[]}"#)), "S1").await,
            Err(ProbeError::NoItems)
        ));
        assert!(matches!(
            probe(Some(&FakeEvaluator::ok(r#"{"items":"bad"}"#)), "S1").await,
            Err(ProbeError::Parse(_))
        ));
    }

    #[tokio::test]
    async fn nil_evaluator_and_eval_error() {
        assert!(matches!(
            probe(None, "S1").await,
            Err(ProbeError::NilEvaluator)
        ));
        let fe = FakeEvaluator {
            last_expr: Mutex::new(String::new()),
            reply: Err("boom".into()),
        };
        match probe(Some(&fe), "S1").await {
            Err(ProbeError::Eval(msg)) => {
                assert_eq!(ProbeError::Eval(msg).to_string(), "运行探针脚本失败: boom")
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn script_has_core_checks() {
        let s = probe_script();
        for id in [
            "native.functions",
            "toString.function.prototype",
            "toString.crossrealm",
            "native.receiver",
            "descriptors.shape",
            "iframe.consistency",
            "iframe.crossorigin.consistency",
            "matchmedia.consistency",
            "webgl.platform",
            "webgl.webgpu.consistency",
            "clienthints.parity",
            "locale.timezone.consistency",
        ] {
            assert!(s.contains(id), "probe script missing check id {id:?}");
        }
    }

    #[test]
    fn script_is_independent_of_injection_layer() {
        let script = probe_script();
        for marker in ["nxInject", "CFG.", "whorl-fp-probe"] {
            assert!(
                !script.contains(marker),
                "probe script contains injection-layer marker {marker:?}"
            );
        }
        assert!(
            script.len() >= 1000,
            "probe script looks truncated: {}",
            script.len()
        );
        // 字节级一致：嵌入的脚本就是同目录的 probe.js（现为唯一真源）。
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/probe.js");
        let raw = std::fs::read_to_string(&src).unwrap();
        let raw_lf = raw.replace("\r\n", "\n");
        assert_eq!(script.as_bytes(), raw_lf.as_bytes());
        let _ = Item {
            id: String::new(),
            ok: false,
            detail: String::new(),
        };
    }
}
