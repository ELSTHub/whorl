//! Go `workspace.go`：工作空间 / 成员 / 额度 / 邮件配置（以及 default 三件套补全）。

use super::*;
use whorl_model::QUOTA_EXCEEDED_MESSAGE;
use whorl_model::defaults::default_quota;
use whorl_model::{Member, Workspace, in_workspace, valid_role, workspace_of};

impl Store {
    /// 对外暴露的 default 补全（一次 Update、一次落盘）。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn ensure_workspace_defaults(&self) -> Result<(), StoreError> {
        self.update(|d| {
            ensure_workspace_defaults(d);
        })
    }

    /// 全部工作空间：default 排最前，其余保持存储顺序。
    #[must_use]
    pub fn list_workspaces(&self) -> Vec<Workspace> {
        self.with_data(|d| {
            let mut out: Vec<Workspace> = d
                .workspaces
                .iter()
                .filter(|w| w.id != WORKSPACE_DEFAULT_ID)
                .cloned()
                .collect();
            for w in d.workspaces.iter().filter(|w| w.id == WORKSPACE_DEFAULT_ID) {
                out.insert(0, w.clone());
            }
            out
        })
    }

    /// 按 id 查工作空间（空串/空白归 `default`）。
    #[must_use]
    pub fn get_workspace(&self, id: &str) -> Option<Workspace> {
        let id = workspace_of(id);
        self.with_data(|d| d.workspaces.iter().find(|w| w.id == id).cloned())
    }

    /// 建工作空间：空 id 分配 `ws_<hex>`；拒绝手工建 `default` 与重复 id；自动补额度与 owner 成员。
    ///
    /// # Errors
    /// 随机源、业务规则或落盘失败；失败不落盘。
    pub fn add_workspace(&self, w: Workspace) -> Result<Workspace, StoreError> {
        let mut w = w;
        self.try_update(|d| -> Result<Workspace, StoreError> {
            if w.id.is_empty() {
                w.id = whorl_model::new_id("ws")?;
            }
            if w.id == WORKSPACE_DEFAULT_ID {
                return Err(StoreError::Other(format!(
                    "不能手工创建 id 为 {id:?} 的工作空间",
                    id = WORKSPACE_DEFAULT_ID
                )));
            }
            if d.workspaces.iter().any(|x| x.id == w.id) {
                return Err(StoreError::Other(format!("工作空间 id 重复: {}", w.id)));
            }
            w.normalize_defaults();
            d.workspaces.push(w.clone());
            d.quotas.push(default_quota(&w.id));
            let owner = w.owner.clone();
            d.members.push(Member {
                id: whorl_model::new_id("mem")?,
                workspace_id: w.id.clone(),
                name: owner,
                role: role::OWNER.to_string(),
                created_at: whorl_model::now_millis(),
            });
            Ok(w)
        })
    }

    /// 改名 / 改 owner（id 不可变；空 owner 不改）。
    ///
    /// # Errors
    /// 未找到返回 [`StoreError::WorkspaceNotFound`]；落盘失败。
    pub fn put_workspace(&self, w: Workspace) -> Result<(), StoreError> {
        self.try_update(|d| -> Result<(), StoreError> {
            for slot in &mut d.workspaces {
                if slot.id != w.id {
                    continue;
                }
                slot.name = w.name.clone();
                if !w.owner.is_empty() {
                    slot.owner = w.owner.clone();
                }
                return Ok(());
            }
            Err(StoreError::WorkspaceNotFound)
        })
    }

    /// 删工作空间、其成员与额度；把它名下的窗口/代理/分组迁到 `default`。
    /// 返回 `(迁移的窗口数, 代理数, 分组数)`。
    ///
    /// # Errors
    /// 默认工作空间不可删、不存在、落盘失败。
    pub fn delete_workspace(&self, id: &str) -> Result<(i64, i64, i64), StoreError> {
        let id = workspace_of(id);
        if id == WORKSPACE_DEFAULT_ID {
            return Err(StoreError::Other("默认工作空间不能删除".to_string()));
        }
        self.try_update(|d| -> Result<(i64, i64, i64), StoreError> {
            let before = d.workspaces.len();
            d.workspaces.retain(|w| w.id != id);
            if d.workspaces.len() == before {
                return Err(StoreError::WorkspaceNotFound);
            }
            d.members.retain(|m| m.workspace_id != id);
            d.quotas.retain(|q| q.workspace_id != id);
            let mut windows = 0;
            let mut proxies = 0;
            let mut groups = 0;
            for w in &mut d.windows {
                if in_workspace(&w.workspace_id, &id) {
                    w.workspace_id = WORKSPACE_DEFAULT_ID.to_string();
                    windows += 1;
                }
            }
            for p in &mut d.proxies {
                if in_workspace(&p.workspace_id, &id) {
                    p.workspace_id = WORKSPACE_DEFAULT_ID.to_string();
                    proxies += 1;
                }
            }
            for g in &mut d.groups {
                if in_workspace(&g.workspace_id, &id) {
                    g.workspace_id = WORKSPACE_DEFAULT_ID.to_string();
                    groups += 1;
                }
            }
            // 迁移到 default 后，如果 default 的额度上限低于现有总数，自动抬高上限
            // 避免出现 used > max 导致 default 后续无法新建窗口/代理。
            ensure_workspace_defaults(d);
            let default_wins = d
                .windows
                .iter()
                .filter(|w| in_workspace(&w.workspace_id, WORKSPACE_DEFAULT_ID))
                .count() as i64;
            let default_proxies = d
                .proxies
                .iter()
                .filter(|p| in_workspace(&p.workspace_id, WORKSPACE_DEFAULT_ID))
                .count() as i64;
            if let Some(q) = d
                .quotas
                .iter_mut()
                .find(|q| q.workspace_id == WORKSPACE_DEFAULT_ID)
            {
                if q.max_windows > 0 && default_wins > q.max_windows {
                    q.max_windows = default_wins;
                }
                if q.max_proxies > 0 && default_proxies > q.max_proxies {
                    q.max_proxies = default_proxies;
                }
            }
            Ok((windows, proxies, groups))
        })
    }

    // ---- Members ----

    /// 某工作空间的成员（空/空白归 default）。
    #[must_use]
    pub fn list_members(&self, workspace_id: &str) -> Vec<Member> {
        let ws = workspace_of(workspace_id);
        self.with_data(|d| {
            d.members
                .iter()
                .filter(|m| m.workspace_id == ws)
                .cloned()
                .collect()
        })
    }

    /// 按 id 查成员。
    #[must_use]
    pub fn get_member(&self, id: &str) -> Option<Member> {
        self.with_data(|d| d.members.iter().find(|m| m.id == id).cloned())
    }

    /// 加成员：工作空间必须存在、角色合法、名字非空；空 id 分配 `mem_<hex>`。
    ///
    /// # Errors
    /// 工作空间不存在、角色/名字非法、随机源或落盘失败；失败不落盘。
    pub fn add_member(&self, m: Member) -> Result<Member, StoreError> {
        let mut m = m;
        self.try_update(|d| -> Result<Member, StoreError> {
            m.workspace_id = workspace_of(&m.workspace_id);
            if !d.workspaces.iter().any(|w| w.id == m.workspace_id) {
                return Err(StoreError::WorkspaceNotFound);
            }
            if !valid_role(&m.role) {
                return Err(StoreError::Other(role_error()));
            }
            if m.name.is_empty() {
                return Err(StoreError::Other("name 不能为空".to_string()));
            }
            if m.id.is_empty() {
                m.id = whorl_model::new_id("mem")?;
            }
            if m.created_at == 0 {
                m.created_at = whorl_model::now_millis();
            }
            d.members.push(m.clone());
            Ok(m)
        })
    }

    /// 改成员（name / role）；角色与名字都重新校验。
    ///
    /// # Errors
    /// 成员不存在、角色/名字非法、落盘失败；失败不落盘。
    pub fn put_member(&self, m: Member) -> Result<(), StoreError> {
        self.try_update(|d| -> Result<(), StoreError> {
            for slot in &mut d.members {
                if slot.id != m.id {
                    continue;
                }
                if !valid_role(&m.role) {
                    return Err(StoreError::Other(role_error()));
                }
                if m.name.is_empty() {
                    return Err(StoreError::Other("name 不能为空".to_string()));
                }
                slot.name = m.name.clone();
                slot.role = m.role.clone();
                return Ok(());
            }
            Err(StoreError::Other(format!("成员不存在: {}", m.id)))
        })
    }

    /// 删成员：最后一个 owner 不可删（否则该工作空间无人可管理）。返回是否命中。
    ///
    /// # Errors
    /// 最后一个 owner、落盘失败；失败不落盘。
    pub fn delete_member(&self, id: &str) -> Result<bool, StoreError> {
        self.try_update(|d| -> Result<bool, StoreError> {
            let Some(pos) = d.members.iter().position(|m| m.id == id) else {
                return Ok(false);
            };
            let target = d.members[pos].clone();
            if target.role == role::OWNER {
                let owners = d
                    .members
                    .iter()
                    .filter(|m| m.workspace_id == target.workspace_id && m.role == role::OWNER)
                    .count();
                if owners <= 1 {
                    return Err(StoreError::Other(
                        "不能删除最后一个 owner（该工作空间将无人可管理）".to_string(),
                    ));
                }
            }
            d.members.remove(pos);
            Ok(true)
        })
    }

    // ---- Quota ----

    /// 返回额度视图（用量现算：窗口/代理按 `in_workspace` 计数）。
    #[must_use]
    pub fn quota_of(&self, workspace_id: &str) -> Quota {
        let ws = workspace_of(workspace_id);
        self.with_data(|d| {
            let q = d
                .quotas
                .iter()
                .find(|x| x.workspace_id == ws)
                .cloned()
                .unwrap_or_else(|| default_quota(&ws));
            let windows = d
                .windows
                .iter()
                .filter(|w| in_workspace(&w.workspace_id, &ws))
                .count();
            let proxies = d
                .proxies
                .iter()
                .filter(|p| in_workspace(&p.workspace_id, &ws))
                .count();
            q.fill_used(windows as i64, proxies as i64)
        })
    }

    /// 某工作空间的窗口数。
    #[must_use]
    pub fn count_windows(&self, ws: &str) -> i64 {
        let ws = workspace_of(ws);
        self.with_data(|d| {
            d.windows
                .iter()
                .filter(|w| in_workspace(&w.workspace_id, &ws))
                .count() as i64
        })
    }

    /// 某工作空间的代理数。
    #[must_use]
    pub fn count_proxies(&self, ws: &str) -> i64 {
        let ws = workspace_of(ws);
        self.with_data(|d| {
            d.proxies
                .iter()
                .filter(|p| in_workspace(&p.workspace_id, &ws))
                .count() as i64
        })
    }

    /// 写额度：工作空间必须存在；`Normalize`（<=0 归默认、用量清零）后覆盖或追加。
    ///
    /// # Errors
    /// 工作空间不存在或落盘失败；失败不落盘。
    pub fn put_quota(&self, q: Quota) -> Result<(), StoreError> {
        let mut q = q;
        self.try_update(|d| -> Result<(), StoreError> {
            q.workspace_id = workspace_of(&q.workspace_id);
            if !d.workspaces.iter().any(|w| w.id == q.workspace_id) {
                return Err(StoreError::WorkspaceNotFound);
            }
            q.normalize();
            if let Some(slot) = d
                .quotas
                .iter_mut()
                .find(|x| x.workspace_id == q.workspace_id)
            {
                *slot = q.clone();
            } else {
                d.quotas.push(q.clone());
            }
            Ok(())
        })
    }

    // ---- Mail ----

    /// 读取已保存的邮件配置（`host` 与 `username` 都非空才算存在）。
    #[must_use]
    pub fn mail_config(&self) -> (MailConfig, bool) {
        self.with_data(|d| {
            let c = d.mail.clone();
            let ok = !c.host.is_empty() && !c.username.is_empty();
            (c, ok)
        })
    }

    /// 保存邮件配置。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn put_mail_config(&self, c: MailConfig) -> Result<(), StoreError> {
        self.update(|d| d.mail = c)
    }

    /// 清空邮件配置。
    ///
    /// # Errors
    /// 落盘失败。
    pub fn clear_mail_config(&self) -> Result<(), StoreError> {
        self.update(|d| d.mail = MailConfig::default())
    }
}

fn role_error() -> String {
    format!("role 必须是 {:?} 之一", whorl_model::ROLES)
}

/// Go `wsscope.go` 的 `FilterWindows`：按工作空间过滤并保持 seq 顺序（稳定）。
#[must_use]
pub fn filter_windows(list: Vec<Window>, ws: &str) -> Vec<Window> {
    let mut out: Vec<Window> = list
        .into_iter()
        .filter(|w| in_workspace(&w.workspace_id, ws))
        .collect();
    whorl_model::sort_windows(&mut out);
    out
}

/// Go `wsscope.go` 的 `FilterProxies`。
#[must_use]
pub fn filter_proxies(list: Vec<Proxy>, ws: &str) -> Vec<Proxy> {
    list.into_iter()
        .filter(|p| in_workspace(&p.workspace_id, ws))
        .collect()
}

/// Go `wsscope.go` 的 `FilterGroups`。
#[must_use]
pub fn filter_groups(list: Vec<Group>, ws: &str) -> Vec<Group> {
    list.into_iter()
        .filter(|g| in_workspace(&g.workspace_id, ws))
        .collect()
}

impl Store {
    /// Go `wsscope.go` 的 `AddWindowsQuota`：在同一个写闭包内做额度闸门 + 追加。
    /// 超额时一条都不写，错误文案 `额度提示（当前 u/m，本次要建 n）`。
    ///
    /// # Errors
    /// 超额返回 [`StoreError::QuotaExceeded`]；随机源或落盘失败；失败不落盘。
    pub fn add_windows_quota(
        &self,
        ws: &str,
        wins: Vec<Window>,
    ) -> Result<Vec<Window>, StoreError> {
        let ws = workspace_of(ws);
        self.try_update(|d| -> Result<Vec<Window>, StoreError> {
            let mut q = d
                .quotas
                .iter()
                .find(|x| x.workspace_id == ws)
                .cloned()
                .unwrap_or_else(|| default_quota(&ws));
            q.normalize();
            let used = d
                .windows
                .iter()
                .filter(|w| in_workspace(&w.workspace_id, &ws))
                .count() as i64;
            let want = wins.len() as i64;
            if used + want > q.max_windows {
                return Err(StoreError::QuotaExceeded(format!(
                    "{QUOTA_EXCEEDED_MESSAGE}（当前 {used}/{}，本次要建 {want}）",
                    q.max_windows
                )));
            }
            let now = whorl_model::now_millis();
            let mut out = Vec::with_capacity(wins.len());
            for mut w in wins {
                d.seq += 1;
                w.seq = d.seq;
                if w.id.is_empty() {
                    w.id = whorl_model::new_window_id(d.seq)?;
                }
                w.workspace_id = ws.clone();
                if w.created_at == 0 {
                    w.created_at = now;
                }
                w.updated_at = now;
                if w.status.is_empty() {
                    w.status = status::IDLE.to_string();
                }
                d.windows.push(w.clone());
                out.push(w);
            }
            Ok(out)
        })
    }

    /// Go `wsscope.go` 的 `AddProxyQuota`：代理额度闸门 + 追加；超额不写入。
    ///
    /// # Errors
    /// 超额返回 [`StoreError::QuotaExceeded`]；随机源或落盘失败；失败不落盘。
    pub fn add_proxy_quota(&self, ws: &str, p: Proxy) -> Result<Proxy, StoreError> {
        let ws = workspace_of(ws);
        let mut p = p;
        self.try_update(|d| -> Result<Proxy, StoreError> {
            let mut q = d
                .quotas
                .iter()
                .find(|x| x.workspace_id == ws)
                .cloned()
                .unwrap_or_else(|| default_quota(&ws));
            q.normalize();
            let used = d
                .proxies
                .iter()
                .filter(|x| in_workspace(&x.workspace_id, &ws))
                .count() as i64;
            if used + 1 > q.max_proxies {
                return Err(StoreError::QuotaExceeded(format!(
                    "{QUOTA_EXCEEDED_MESSAGE}（代理 {used}/{}）",
                    q.max_proxies
                )));
            }
            if p.id.is_empty() {
                p.id = whorl_model::new_id("px")?;
            }
            let now = whorl_model::now_millis();
            if p.created_at == 0 {
                p.created_at = now;
            }
            p.updated_at = now;
            p.workspace_id = ws.clone();
            d.proxies.push(p.clone());
            Ok(p)
        })
    }
}
