//! Go `account.go`：平台账号池 CRUD 与绑定查询（新的在前；绑定用 `window_ids`）。

use super::*;
use whorl_model::defaults::normalize_account;

impl Store {
    /// 按 platform/status/groupId 过滤（空 = 不过滤），新的在前。
    #[must_use]
    pub fn list_accounts(&self, platform: &str, status: &str, group_id: &str) -> Vec<Account> {
        self.with_data(|d| {
            let mut out: Vec<Account> = d
                .accounts
                .iter()
                .filter(|a| {
                    (platform.is_empty() || a.platform == platform)
                        && (status.is_empty() || a.status == status)
                        && (group_id.is_empty() || a.group_id == group_id)
                })
                .cloned()
                .collect();
            out.reverse();
            out
        })
    }

    /// 按 id 查账号。
    #[must_use]
    pub fn get_account(&self, id: &str) -> Option<Account> {
        self.with_data(|d| d.accounts.iter().find(|a| a.id == id).cloned())
    }

    /// 分配 `acc_<hex>`（撞 id 最多重试 8 次）、补默认值并写入。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn add_account(&self, a: Account) -> Result<Account, StoreError> {
        let mut a = a;
        self.try_update(|d| -> Result<Account, StoreError> {
            if a.id.is_empty() {
                a.id = whorl_model::new_id("acc")?;
            }
            for _ in 0..8 {
                let dup = d.accounts.iter().any(|x| x.id == a.id);
                if !dup {
                    break;
                }
                a.id = whorl_model::new_id("acc")?;
            }
            normalize_account(&mut a);
            let now = whorl_model::now_millis();
            if a.created_at == 0 {
                a.created_at = now;
            }
            a.updated_at = now;
            d.accounts.push(a.clone());
            Ok(a)
        })
    }

    /// 批量导入（一次 Update、一次落盘）：空 id 或已存在 id 生成新 `acc_<hex>`。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn batch_add_accounts(&self, list: Vec<Account>) -> Result<Vec<Account>, StoreError> {
        let now = whorl_model::now_millis();
        self.try_update(|d| -> Result<Vec<Account>, StoreError> {
            let mut out = Vec::with_capacity(list.len());
            for item in &list {
                let mut a = item.clone();
                if a.id.is_empty() || d.accounts.iter().any(|x| x.id == a.id) {
                    a.id = whorl_model::new_id("acc")?;
                }
                normalize_account(&mut a);
                if a.created_at == 0 {
                    a.created_at = now;
                }
                a.updated_at = now;
                d.accounts.push(a.clone());
                out.push(a);
            }
            Ok(out)
        })
    }

    /// 覆盖整条账号记录（不存在则追加），先补默认值。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_account(&self, a: Account) -> Result<(), StoreError> {
        let mut a = a;
        normalize_account(&mut a);
        a.updated_at = whorl_model::now_millis();
        self.update(|d| {
            if let Some(slot) = d.accounts.iter_mut().find(|x| x.id == a.id) {
                *slot = a.clone();
            } else {
                d.accounts.push(a.clone());
            }
        })
    }

    /// 局部更新（id 不可改，`updated_at` 强制刷新）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn patch_account(
        &self,
        id: &str,
        f: impl FnOnce(&mut Account),
    ) -> Result<(Option<Account>, bool), StoreError> {
        self.update(|d| {
            if let Some(a) = d.accounts.iter_mut().find(|x| x.id == id) {
                f(a);
                a.id = id.to_string();
                a.updated_at = whorl_model::now_millis();
                return (Some(a.clone()), true);
            }
            (None, false)
        })
    }

    /// 删除账号；返回是否命中。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn delete_account(&self, id: &str) -> Result<bool, StoreError> {
        self.update(|d| {
            let before = d.accounts.len();
            d.accounts.retain(|a| a.id != id);
            d.accounts.len() != before
        })
    }

    /// 把账号绑到环境（幂等）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn bind_account(
        &self,
        id: &str,
        window_id: &str,
    ) -> Result<(Option<Account>, bool), StoreError> {
        self.patch_account(id, |a| {
            if !a.bound_to(window_id) {
                a.window_ids.push(window_id.to_string());
            }
        })
    }

    /// 解绑（幂等：没绑过也成功）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn unbind_account(
        &self,
        id: &str,
        window_id: &str,
    ) -> Result<(Option<Account>, bool), StoreError> {
        self.patch_account(id, |a| a.window_ids.retain(|w| w != window_id))
    }

    /// 反查：某环境绑定的全部账号（存储顺序）。
    #[must_use]
    pub fn accounts_for_window(&self, window_id: &str) -> Vec<Account> {
        self.with_data(|d| {
            d.accounts
                .iter()
                .filter(|a| a.bound_to(window_id))
                .cloned()
                .collect()
        })
    }

    /// 记录账号最近一次被使用（失败静默，对应 Go `TouchAccount`）。
    pub fn touch_account(&self, id: &str) {
        let _ = self.patch_account(id, |a| a.last_used_at = whorl_model::now_millis());
    }
}
