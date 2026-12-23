//! 「先认领、再新建」（Go `adopt.go`）。

use whorl_model::{Proxy, Window};

use crate::LauncherError;
use crate::open::{Manager, OpenOptions, Session};

/// runtime 记录所有权（Go `RecordOwnership`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecordOwnership {
    /// 记录是否本会话所写。
    pub owned: bool,
    /// 本会话启动时的 pid。
    pub pid: u32,
}

impl Manager {
    /// 先认领已有实例，认领不到才新建（Go `Manager.AdoptOrOpen`）。
    ///
    /// 返回 `(session, ownership, optional_warning_err)`：
    /// - 复用成功：`owned=false`，收尾不可关；
    /// - 新建成功：`owned=true`，必要时收尾关掉；
    /// - 有记录但不可用：返回 `Err`，不新建第二个内核。
    ///
    /// # Errors
    /// 已有记录但 pid 不存在/不是该 profile/端口归属不符/CDP 不可达、或新建失败。
    pub async fn adopt_or_open(
        &self,
        w: &Window,
        p: Option<&Proxy>,
        script: &str,
        opts: OpenOptions,
    ) -> Result<(Session, RecordOwnership, Option<String>), LauncherError> {
        match self.adopt_existing(w, script).await {
            Ok(Some(s)) => {
                let pid = s.pid;
                return Ok((s, RecordOwnership { owned: false, pid }, None));
            }
            Ok(None) => {}
            Err(e) => return Err(e),
        }
        let mut opts = opts;
        if !script.is_empty() {
            opts.inject_script = script.to_string();
        }
        let s = self.open(w, p, opts).await?;
        let own = RecordOwnership {
            owned: true,
            pid: s.pid,
        };
        let warn = s.warnings.first().cloned();
        Ok((s, own, warn))
    }
}

/// 函数式入口（与 `Manager::adopt_or_open` 等价，便于按模块路径调用）。
///
/// # Errors
/// 同 [`Manager::adopt_or_open`]。
pub async fn adopt_or_open(
    m: &Manager,
    w: &Window,
    p: Option<&Proxy>,
    script: &str,
    opts: OpenOptions,
) -> Result<(Session, RecordOwnership, Option<String>), LauncherError> {
    m.adopt_or_open(w, p, script, opts).await
}
