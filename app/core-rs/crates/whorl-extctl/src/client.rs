//! `Server` 上的类型化双向控制方法（导航/快照/交互/标签/Cookie/下载）。
//!
//! 全部公开签名已冻结；底层通过 `WsHub` 双向 WebSocket 通道收发 `ControlCommand`，
//! 并将扩展回传的 JSON `Value` 反序列化为强类型结果（格式不符时返回 `ControlError::Protocol`）。

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
    ControlCommand, ControlError, CookieItem, DownloadItem, ElementLocation, Server,
    SnapshotResult, TabInfo, WaitCondition,
};

const WAIT_FOR_MAX_GRACE: Duration = Duration::from_secs(2);

fn decode<T: DeserializeOwned>(v: Value) -> Result<T, ControlError> {
    serde_json::from_value(v).map_err(|e| ControlError::protocol(e.to_string()))
}

fn decode_vec<T: DeserializeOwned>(
    v: Value,
    wrapper_keys: &[&str],
) -> Result<Vec<T>, ControlError> {
    if v.is_array() {
        return decode(v);
    }
    if let Some(obj) = v.as_object() {
        for key in wrapper_keys {
            if let Some(inner) = obj.get(*key)
                && inner.is_array()
            {
                return decode(inner.clone());
            }
        }
    }
    decode(v)
}

impl Server {
    /// 扩展控制面 WS 当前是否已连接。
    #[must_use]
    pub fn is_control_connected(&self) -> bool {
        self.ws_hub.is_connected()
    }

    /// 等待扩展控制面 WS 连接就绪，最多等待 `timeout`。
    ///
    /// # Errors
    /// 超时或控制通道已关闭时返回错误。
    pub async fn wait_control_ready(&self, timeout: Duration) -> Result<(), ControlError> {
        self.ws_hub.wait_connected(timeout).await
    }

    /// 发送一条 `ControlCommand` 并返回扩展回传的原始 JSON 结果。
    ///
    /// # Errors
    /// 未连接、超时、通道关闭或扩展执行失败时返回 [`ControlError`]。
    pub async fn send_command(&self, cmd: ControlCommand) -> Result<Value, ControlError> {
        self.ws_hub.send(cmd).await
    }

    /// 导航当前标签页到 `url`。
    pub async fn navigate(&self, url: &str) -> Result<(), ControlError> {
        self.send_command(ControlCommand::Navigate {
            url: url.to_string(),
            new_tab: false,
        })
        .await
        .map(|_| ())
    }

    /// 采集当前页面的精简 A11y/DOM 快照。
    pub async fn snapshot(&self) -> Result<SnapshotResult, ControlError> {
        let v = self
            .send_command(ControlCommand::Snapshot { max_nodes: None })
            .await?;
        decode(v)
    }

    /// 点击快照引用元素（如 `e1`）。
    pub async fn click_ref(&self, ref_id: &str) -> Result<(), ControlError> {
        self.send_command(ControlCommand::ClickRef {
            ref_id: ref_id.to_string(),
        })
        .await
        .map(|_| ())
    }

    /// 向快照引用元素输入文本。
    pub async fn type_ref(&self, ref_id: &str, text: &str) -> Result<(), ControlError> {
        self.send_command(ControlCommand::TypeRef {
            ref_id: ref_id.to_string(),
            text: text.to_string(),
        })
        .await
        .map(|_| ())
    }

    /// 模拟按键（如 `Enter`）。
    pub async fn press_key(&self, key: &str) -> Result<(), ControlError> {
        self.send_command(ControlCommand::PressKey {
            key: key.to_string(),
        })
        .await
        .map(|_| ())
    }

    /// 平滑滚动并定位快照引用元素，返回其视口矩形与视口尺寸。
    pub async fn locate_ref(&self, ref_id: &str) -> Result<ElementLocation, ControlError> {
        let v = self
            .send_command(ControlCommand::LocateRef {
                ref_id: ref_id.to_string(),
            })
            .await?;
        decode(v)
    }

    /// 在快照引用元素上执行拟人化悬停。
    pub async fn hover_ref(&self, ref_id: &str) -> Result<(), ControlError> {
        self.send_command(ControlCommand::HoverRef {
            ref_id: ref_id.to_string(),
        })
        .await
        .map(|_| ())
    }

    /// 分步平滑滚动当前页面 `(delta_x, delta_y)` CSS 像素。
    pub async fn scroll(&self, delta_x: f64, delta_y: f64) -> Result<(), ControlError> {
        self.send_command(ControlCommand::Scroll { delta_x, delta_y })
            .await
            .map(|_| ())
    }

    /// 等待满足 `condition`，最多等待 `timeout`。
    pub async fn wait_for(
        &self,
        condition: WaitCondition,
        timeout: Duration,
    ) -> Result<(), ControlError> {
        let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        let rpc_timeout = timeout.saturating_add(timeout.min(WAIT_FOR_MAX_GRACE));
        self.ws_hub
            .send_with_timeout(
                ControlCommand::WaitFor {
                    condition,
                    timeout_ms,
                },
                rpc_timeout,
            )
            .await
            .map(|_| ())
    }

    /// 截取页面 PNG 截图，返回 base64 字符串。
    pub async fn screenshot(&self) -> Result<String, ControlError> {
        let v = self
            .send_command(ControlCommand::Screenshot { full_page: false })
            .await?;
        if let Some(s) = v.as_str() {
            return Ok(s.to_string());
        }
        if let Some(obj) = v.as_object() {
            for key in ["data", "base64", "image", "png"] {
                if let Some(s) = obj.get(key).and_then(Value::as_str) {
                    return Ok(s.to_string());
                }
            }
        }
        decode(v)
    }

    /// 列出当前浏览器所有标签页。
    pub async fn tabs_list(&self) -> Result<Vec<TabInfo>, ControlError> {
        let v = self.send_command(ControlCommand::TabsList).await?;
        decode_vec(v, &["tabs", "items"])
    }

    /// 新建标签页并打开 `url`。
    pub async fn tab_new(&self, url: &str) -> Result<TabInfo, ControlError> {
        let v = self
            .send_command(ControlCommand::TabNew {
                url: url.to_string(),
            })
            .await?;
        if v.get("id").is_none()
            && let Some(tab) = v.get("tab")
        {
            return decode(tab.clone());
        }
        decode(v)
    }

    /// 激活指定 `tab_id` 的标签页。
    pub async fn tab_activate(&self, tab_id: i64) -> Result<(), ControlError> {
        self.send_command(ControlCommand::TabActivate { tab_id })
            .await
            .map(|_| ())
    }

    /// 关闭指定 `tab_id` 的标签页。
    pub async fn tab_close(&self, tab_id: i64) -> Result<(), ControlError> {
        self.send_command(ControlCommand::TabClose { tab_id })
            .await
            .map(|_| ())
    }

    /// 获取 Cookie；`url` 为 `None` 时返回全部 Cookie。
    pub async fn cookies_get(&self, url: Option<&str>) -> Result<Vec<CookieItem>, ControlError> {
        let v = self
            .send_command(ControlCommand::CookiesGet {
                url: url.map(str::to_string),
            })
            .await?;
        decode_vec(v, &["cookies", "items"])
    }

    /// 写入一条 Cookie。
    pub async fn cookies_set(&self, cookie: CookieItem) -> Result<(), ControlError> {
        self.send_command(ControlCommand::CookiesSet { cookie })
            .await
            .map(|_| ())
    }

    /// 删除指定 `url` 下名为 `name` 的 Cookie。
    pub async fn cookies_delete(&self, name: &str, url: &str) -> Result<(), ControlError> {
        self.send_command(ControlCommand::CookiesDelete {
            name: name.to_string(),
            url: url.to_string(),
        })
        .await
        .map(|_| ())
    }

    /// 列出最近下载项。
    pub async fn downloads_list(&self) -> Result<Vec<DownloadItem>, ControlError> {
        let v = self.send_command(ControlCommand::DownloadsList).await?;
        decode_vec(v, &["downloads", "items"])
    }

    /// 请求扩展优雅关闭全部浏览器窗口，返回扩展是否已安排关闭。
    pub async fn browser_close(&self) -> Result<bool, ControlError> {
        let v = self.send_command(ControlCommand::BrowserClose).await?;
        Ok(v.get("closing").and_then(Value::as_bool).unwrap_or(true))
    }
}
