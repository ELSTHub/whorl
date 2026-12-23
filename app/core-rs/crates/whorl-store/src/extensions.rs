//! Go `ext.go`：扩展元数据 CRUD（文件解包由 extmgr 负责，store 只存元数据）。

use super::*;
use whorl_model::defaults::normalize_extension;

impl Store {
    /// 返回全部扩展副本（按 `created_at` 升序，稳定）。
    #[must_use]
    pub fn list_extensions(&self) -> Vec<Extension> {
        let mut out = self.with_data(|d| d.extensions.clone());
        out.sort_by_key(|e| e.created_at);
        out
    }

    /// 按 id 查扩展。
    #[must_use]
    pub fn get_extension(&self, id: &str) -> Option<Extension> {
        self.with_data(|d| d.extensions.iter().find(|e| e.id == id).cloned())
    }

    /// 分配 `ext_<hex>`（撞 id 最多重试 8 次）、补默认值并写入。
    ///
    /// # Errors
    /// 随机源或落盘失败。
    pub fn add_extension(&self, e: Extension) -> Result<Extension, StoreError> {
        let mut e = e;
        self.try_update(|d| -> Result<Extension, StoreError> {
            if e.id.is_empty() {
                e.id = whorl_model::new_id("ext")?;
            }
            for _ in 0..8 {
                let dup = d.extensions.iter().any(|x| x.id == e.id);
                if !dup {
                    break;
                }
                e.id = whorl_model::new_id("ext")?;
            }
            normalize_extension(&mut e);
            if e.created_at == 0 {
                e.created_at = whorl_model::now_millis();
            }
            d.extensions.push(e.clone());
            Ok(e)
        })
    }

    /// 覆盖整条扩展记录（不存在则追加），先补默认值。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_extension(&self, e: Extension) -> Result<(), StoreError> {
        let mut e = e;
        normalize_extension(&mut e);
        self.update(|d| {
            if let Some(slot) = d.extensions.iter_mut().find(|x| x.id == e.id) {
                *slot = e.clone();
            } else {
                d.extensions.push(e.clone());
            }
        })
    }

    /// 局部更新扩展（id 不可改）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn patch_extension(
        &self,
        id: &str,
        f: impl FnOnce(&mut Extension),
    ) -> Result<(Option<Extension>, bool), StoreError> {
        self.update(|d| {
            if let Some(e) = d.extensions.iter_mut().find(|x| x.id == id) {
                f(e);
                e.id = id.to_string();
                return (Some(e.clone()), true);
            }
            (None, false)
        })
    }

    /// 删记录并返回旧值（调用方据此删目录）；未命中返回零值。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn delete_extension(&self, id: &str) -> Result<(Extension, bool), StoreError> {
        self.update(|d| {
            if let Some(idx) = d.extensions.iter().position(|e| e.id == id) {
                let old = d.extensions.remove(idx);
                return (old, true);
            }
            (Extension::default(), false)
        })
    }

    /// 启用中且 `path` 非空的扩展目录（`--load-extension` 的输入）。
    #[must_use]
    pub fn enabled_extension_dirs(&self) -> Vec<String> {
        self.list_extensions()
            .into_iter()
            .filter(|e| e.enabled && !e.path.is_empty())
            .map(|e| e.path)
            .collect()
    }
}
