//! `--remote-debugging-pipe` 客户端：NUL 字节分隔的 JSON 帧，不经过 TCP 端口或 WebSocket。

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex as AsyncMutex, broadcast, oneshot, watch};

use crate::client::CdpEvent;
use crate::error::CdpError;

const READ_LIMIT: usize = 64 << 20;
const EVENT_CHANNEL_CAPACITY: usize = 4096;

struct Inner {
    writer: AsyncMutex<tokio::fs::File>,
    pending: StdMutex<HashMap<u64, oneshot::Sender<Result<Value, CdpError>>>>,
    next_id: std::sync::atomic::AtomicU64,
    events_tx: broadcast::Sender<CdpEvent>,
    closed_tx: watch::Sender<bool>,
}

#[derive(Clone)]
pub struct PipeCdp {
    inner: Arc<Inner>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let drained: Vec<_> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .map(|(_, tx)| tx)
            .collect();
        for tx in drained {
            let _ = tx.send(Err(CdpError::Closed));
        }
        self.closed_tx.send_replace(true);
    }
}

impl PipeCdp {
    pub fn new(mut reader: tokio::fs::File, writer: tokio::fs::File) -> Self {
        let (closed_tx, mut closed_rx) = watch::channel(false);
        let (events_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let inner = Arc::new(Inner {
            writer: AsyncMutex::new(writer),
            pending: StdMutex::new(HashMap::new()),
            next_id: std::sync::atomic::AtomicU64::new(0),
            events_tx,
            closed_tx: closed_tx.clone(),
        });
        let weak = Arc::downgrade(&inner);
        tokio::spawn(async move {
            let mut chunk = vec![0u8; 64 * 1024];
            let mut acc: Vec<u8> = Vec::with_capacity(64 * 1024);
            loop {
                tokio::select! {
                    _ = closed_rx.changed() => break,
                    r = reader.read(&mut chunk) => {
                        let Ok(n) = r else { break };
                        if n == 0 { break; }
                        acc.extend_from_slice(&chunk[..n]);
                        if acc.len() > READ_LIMIT {
                            acc.clear();
                            break;
                        }
                        while let Some(pos) = acc.iter().position(|b| *b == 0) {
                            let frame: Vec<u8> = acc.drain(..=pos).collect();
                            let text = String::from_utf8_lossy(&frame[..frame.len().saturating_sub(1)]).into_owned();
                            if let Some(s) = weak.upgrade() {
                                handle_text(&s, &text);
                            } else {
                                return;
                            }
                        }
                    }
                }
            }
            closed_tx.send_replace(true);
            if let Some(s) = weak.upgrade() {
                let drained: Vec<_> = s
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .drain()
                    .map(|(_, tx)| tx)
                    .collect();
                for tx in drained {
                    let _ = tx.send(Err(CdpError::ConnClosed));
                }
            }
        });
        Self { inner }
    }

    pub async fn send(
        &self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
    ) -> Result<Value, CdpError> {
        if self.is_closed() {
            return Err(CdpError::Closed);
        }
        let id = self
            .inner
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let (tx, rx) = oneshot::channel();
        self.inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, tx);
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(sid) = session_id {
            msg["sessionId"] = Value::String(sid.to_string());
        }
        let mut bytes = serde_json::to_vec(&msg).map_err(|e| CdpError::Json(e.to_string()))?;
        bytes.push(0);
        {
            let mut w = self.inner.writer.lock().await;
            if w.write_all(&bytes).await.is_err() {
                self.inner
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                return Err(CdpError::Closed);
            }
        }
        match tokio::time::timeout(Duration::from_secs(30), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(CdpError::ConnClosed),
            Err(_) => {
                self.inner
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                Err(CdpError::SendTimeout)
            }
        }
    }

    /// 只把命令写入管道，不等待回包（用于 `Target.setAutoAttach(waitForDebuggerOnStart=true)`
    /// 场景下按序发送 `Network.enable` / `Page.enable` 后紧接着 `Runtime.runIfWaitingForDebugger` 放行）。
    pub async fn send_nowait(
        &self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
    ) -> Result<(), CdpError> {
        if self.is_closed() {
            return Err(CdpError::Closed);
        }
        let id = self
            .inner
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let (tx, rx) = oneshot::channel();
        self.inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, tx);
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(sid) = session_id {
            msg["sessionId"] = Value::String(sid.to_string());
        }
        let mut bytes = serde_json::to_vec(&msg).map_err(|e| CdpError::Json(e.to_string()))?;
        bytes.push(0);
        {
            let mut w = self.inner.writer.lock().await;
            if w.write_all(&bytes).await.is_err() {
                self.inner
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                return Err(CdpError::Closed);
            }
        }
        // 后台收掉迟到回包（若对端永不回复则超时摘除，避免 pending 表泄漏）。
        let inner = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            match tokio::time::timeout(Duration::from_secs(30), rx).await {
                Ok(_) => {}
                Err(_) => {
                    if let Some(s) = inner.upgrade() {
                        s.pending
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&id);
                    }
                }
            }
        });
        Ok(())
    }

    #[must_use]
    pub fn events(&self) -> broadcast::Receiver<CdpEvent> {
        self.inner.events_tx.subscribe()
    }

    pub async fn create_target(&self, url: &str) -> Result<String, CdpError> {
        let res = self
            .send("Target.createTarget", json!({"url": url}), None)
            .await?;
        Ok(res
            .get("targetId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        *self.inner.closed_tx.borrow()
    }

    pub async fn closed(&self) {
        let mut rx = self.inner.closed_tx.subscribe();
        if *rx.borrow() {
            return;
        }
        while rx.changed().await.is_ok() {
            if *rx.borrow() {
                return;
            }
        }
    }

    pub fn close(&self) {
        self.inner.closed_tx.send_replace(true);
    }
}

fn handle_text(s: &Inner, text: &str) {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return;
    };
    if let Some(method) = v
        .get("method")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
    {
        let _ = s.events_tx.send(CdpEvent {
            method: method.to_string(),
            session_id: v
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            params: v.get("params").cloned().unwrap_or(Value::Null),
        });
        return;
    }
    let Some(id) = v.get("id").and_then(Value::as_u64).filter(|i| *i != 0) else {
        return;
    };
    let tx = s
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
    if let Some(tx) = tx {
        let res = match v.get("error").filter(|e| !e.is_null()) {
            Some(err) => Err(CdpError::Protocol {
                code: err.get("code").and_then(Value::as_i64).unwrap_or(0),
                message: err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            }),
            None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
        };
        let _ = tx.send(res);
    }
}
