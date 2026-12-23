//! Go `rpa.go`：RPA 脚本与运行记录（日志追加、列表默认不带日志、裁剪最近 keep 条）。

use super::*;
use whorl_model::LogEntry;
use whorl_model::defaults::normalize_script;

impl Store {
    /// 返回全部脚本副本（新的在前）。
    #[must_use]
    pub fn list_scripts(&self) -> Vec<Script> {
        let mut out = self.with_data(|d| d.scripts.clone());
        out.reverse();
        out
    }

    /// 按 id 查脚本。
    #[must_use]
    pub fn get_script(&self, id: &str) -> Option<Script> {
        self.with_data(|d| d.scripts.iter().find(|x| x.id == id).cloned())
    }

    /// 分配 `scr_<hex>`、规范化（超时补 10000ms、未知 onError 归 stop）并写入。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn add_script(&self, x: Script) -> Result<Script, StoreError> {
        let mut x = x;
        self.try_update(|d| -> Result<Script, StoreError> {
            if x.id.is_empty() {
                x.id = whorl_model::new_id("scr")?;
            }
            normalize_script(&mut x);
            let now = whorl_model::now_millis();
            if x.created_at == 0 {
                x.created_at = now;
            }
            x.updated_at = now;
            d.scripts.push(x.clone());
            Ok(x)
        })
    }

    /// 覆盖脚本（不存在则追加），先规范化并刷新 `updated_at`。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_script(&self, x: Script) -> Result<(), StoreError> {
        let mut x = x;
        normalize_script(&mut x);
        x.updated_at = whorl_model::now_millis();
        self.update(|d| {
            if let Some(slot) = d.scripts.iter_mut().find(|s| s.id == x.id) {
                *slot = x.clone();
            } else {
                d.scripts.push(x.clone());
            }
        })
    }

    /// 删除脚本；返回是否命中。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn delete_script(&self, id: &str) -> Result<bool, StoreError> {
        self.update(|d| {
            let before = d.scripts.len();
            d.scripts.retain(|s| s.id != id);
            d.scripts.len() != before
        })
    }

    /// 追加一条运行记录（空 id 分配 `run_<hex>`，空 `started_at` 补当前毫秒）。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn add_run(&self, r: Run) -> Result<Run, StoreError> {
        let mut r = r;
        self.try_update(|d| -> Result<Run, StoreError> {
            if r.id.is_empty() {
                r.id = whorl_model::new_id("run")?;
            }
            if r.started_at == 0 {
                r.started_at = whorl_model::now_millis();
            }
            d.runs.push(r.clone());
            Ok(r)
        })
    }

    /// 局部更新运行记录（id 不可改；不改 started_at/ended_at）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn patch_run(
        &self,
        id: &str,
        f: impl FnOnce(&mut Run),
    ) -> Result<(Option<Run>, bool), StoreError> {
        self.update(|d| {
            if let Some(r) = d.runs.iter_mut().find(|x| x.id == id) {
                f(r);
                r.id = id.to_string();
                return (Some(r.clone()), true);
            }
            (None, false)
        })
    }

    /// 追加一条日志：`seq = 当前日志数 + 1`，`at` 为空补当前毫秒。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn append_run_log(&self, id: &str, e: LogEntry) -> Result<(Option<Run>, bool), StoreError> {
        self.patch_run(id, |r| {
            let mut e = e.clone();
            e.seq = r.logs.len() as i64 + 1;
            if e.at == 0 {
                e.at = whorl_model::now_millis();
            }
            r.logs.push(e);
        })
    }

    /// 按 id 查运行记录（含完整日志）。
    #[must_use]
    pub fn get_run(&self, id: &str) -> Option<Run> {
        self.with_data(|d| d.runs.iter().find(|r| r.id == id).cloned())
    }

    /// 按 scriptId / windowId 过滤（空 = 不过滤），新的在前；`include_logs=false` 时清空日志。
    #[must_use]
    pub fn list_runs(&self, script_id: &str, window_id: &str, include_logs: bool) -> Vec<Run> {
        self.with_data(|d| {
            let mut out: Vec<Run> = d
                .runs
                .iter()
                .filter(|r| {
                    (script_id.is_empty() || r.script_id == script_id)
                        && (window_id.is_empty() || r.window_id == window_id)
                })
                .map(|r| {
                    let mut r = r.clone();
                    if !include_logs {
                        r.logs.clear();
                    }
                    r
                })
                .collect();
            out.reverse();
            out
        })
    }

    /// 只保留最近 `keep` 条（`keep <= 0` 归 200）；Runs 是追加序（旧→新），保留尾部。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn prune_runs(&self, keep: i64) -> Result<(), StoreError> {
        let keep = if keep <= 0 { 200 } else { keep as usize };
        self.update(|d| {
            if d.runs.len() <= keep {
                return;
            }
            let start = d.runs.len() - keep;
            d.runs = d.runs[start..].to_vec();
        })
    }
}
