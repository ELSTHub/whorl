//! 单机工作空间角色矩阵与工作空间归一（Go `workspace.go`）。

use std::fmt;
use std::str::FromStr;

use crate::WORKSPACE_DEFAULT_ID;

/// 角色名常量模块。
pub mod role {
    /// 所有者。
    pub const OWNER: &str = "owner";
    /// 管理员。
    pub const ADMIN: &str = "admin";
    /// 操作员。
    pub const OPERATOR: &str = "operator";
    /// 只读成员。
    pub const VIEWER: &str = "viewer";
}

/// 权限点常量模块（read 是隐式的：所有角色都能读，不在表里）。
pub mod permission {
    /// 改工作空间。
    pub const WORKSPACE_WRITE: &str = "workspace.write";
    /// 删工作空间。
    pub const WORKSPACE_DELETE: &str = "workspace.delete";
    /// 改成员。
    pub const MEMBER_WRITE: &str = "member.write";
    /// 改额度。
    pub const QUOTA_WRITE: &str = "quota.write";
    /// 改环境。
    pub const WINDOW_WRITE: &str = "window.write";
    /// 改代理。
    pub const PROXY_WRITE: &str = "proxy.write";
    /// 改分组。
    pub const GROUP_WRITE: &str = "group.write";
    /// 改设置。
    pub const SETTINGS_WRITE: &str = "settings.write";
    /// 执行 Agent 动作。
    pub const AGENT_EXECUTE: &str = "agent.execute";
}

/// 合法角色，顺序即权限从高到低。
pub const ROLES: [&str; 4] = [role::OWNER, role::ADMIN, role::OPERATOR, role::VIEWER];

/// 全部 9 个权限点，顺序同 Go `roleMatrix[RoleOwner]`。
pub const PERMISSIONS: [&str; 9] = [
    permission::WORKSPACE_WRITE,
    permission::WORKSPACE_DELETE,
    permission::MEMBER_WRITE,
    permission::QUOTA_WRITE,
    permission::WINDOW_WRITE,
    permission::PROXY_WRITE,
    permission::GROUP_WRITE,
    permission::SETTINGS_WRITE,
    permission::AGENT_EXECUTE,
];

/// 强类型角色，可与 `&str` 互转；JSON 里仍用字符串。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// 所有者：全部权限。
    Owner,
    /// 管理员：除删除工作空间外全部。
    Admin,
    /// 操作员：环境/代理/分组写 + Agent 执行。
    Operator,
    /// 只读。
    Viewer,
}

/// 强类型权限点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// `workspace.write`
    WorkspaceWrite,
    /// `workspace.delete`
    WorkspaceDelete,
    /// `member.write`
    MemberWrite,
    /// `quota.write`
    QuotaWrite,
    /// `window.write`
    WindowWrite,
    /// `proxy.write`
    ProxyWrite,
    /// `group.write`
    GroupWrite,
    /// `settings.write`
    SettingsWrite,
    /// `agent.execute`
    AgentExecute,
}

impl Role {
    /// 角色名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => role::OWNER,
            Self::Admin => role::ADMIN,
            Self::Operator => role::OPERATOR,
            Self::Viewer => role::VIEWER,
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl AsRef<str> for Role {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for Role {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            role::OWNER => Ok(Self::Owner),
            role::ADMIN => Ok(Self::Admin),
            role::OPERATOR => Ok(Self::Operator),
            role::VIEWER => Ok(Self::Viewer),
            _ => Err(()),
        }
    }
}

impl Permission {
    /// 权限点名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WorkspaceWrite => permission::WORKSPACE_WRITE,
            Self::WorkspaceDelete => permission::WORKSPACE_DELETE,
            Self::MemberWrite => permission::MEMBER_WRITE,
            Self::QuotaWrite => permission::QUOTA_WRITE,
            Self::WindowWrite => permission::WINDOW_WRITE,
            Self::ProxyWrite => permission::PROXY_WRITE,
            Self::GroupWrite => permission::GROUP_WRITE,
            Self::SettingsWrite => permission::SETTINGS_WRITE,
            Self::AgentExecute => permission::AGENT_EXECUTE,
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl AsRef<str> for Permission {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for Permission {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            permission::WORKSPACE_WRITE => Ok(Self::WorkspaceWrite),
            permission::WORKSPACE_DELETE => Ok(Self::WorkspaceDelete),
            permission::MEMBER_WRITE => Ok(Self::MemberWrite),
            permission::QUOTA_WRITE => Ok(Self::QuotaWrite),
            permission::WINDOW_WRITE => Ok(Self::WindowWrite),
            permission::PROXY_WRITE => Ok(Self::ProxyWrite),
            permission::GROUP_WRITE => Ok(Self::GroupWrite),
            permission::SETTINGS_WRITE => Ok(Self::SettingsWrite),
            permission::AGENT_EXECUTE => Ok(Self::AgentExecute),
            _ => Err(()),
        }
    }
}

/// Go `ValidRole`。
#[must_use]
pub fn valid_role(role: &str) -> bool {
    ROLES.contains(&role)
}

/// Go `RoleCan`：`perm` 为空 = 读操作，恒 `true`（哪怕角色名未知）；未知角色恒 `false`。
#[must_use]
pub fn role_can(role: &str, perm: &str) -> bool {
    if perm.is_empty() {
        return true;
    }
    let allowed: &[&str] = match role {
        role::OWNER => &PERMISSIONS,
        role::ADMIN => &[
            permission::WORKSPACE_WRITE,
            permission::MEMBER_WRITE,
            permission::QUOTA_WRITE,
            permission::WINDOW_WRITE,
            permission::PROXY_WRITE,
            permission::GROUP_WRITE,
            permission::SETTINGS_WRITE,
            permission::AGENT_EXECUTE,
        ],
        role::OPERATOR => &[
            permission::WINDOW_WRITE,
            permission::PROXY_WRITE,
            permission::GROUP_WRITE,
            permission::AGENT_EXECUTE,
        ],
        role::VIEWER => &[],
        _ => return false,
    };
    allowed.contains(&perm)
}

/// 角色是否有某权限；接受 `&str`、[`Role`]、[`Permission`]。
#[must_use]
pub fn has_permission(role: impl AsRef<str>, perm: impl AsRef<str>) -> bool {
    role_can(role.as_ref(), perm.as_ref())
}

/// 返回角色拥有的全部权限点（稳定顺序，owner 9 / admin 8 / operator 4 / viewer 0）。
#[must_use]
pub fn permissions_for(role: impl AsRef<str>) -> Vec<&'static str> {
    let role = role.as_ref();
    PERMISSIONS
        .iter()
        .copied()
        .filter(|p| role_can(role, p))
        .collect()
}

/// Go `RoleRank`：越小越高；未知角色返回 `ROLES.len()`。
#[must_use]
pub fn role_rank(role: &str) -> i64 {
    ROLES
        .iter()
        .position(|r| *r == role)
        .map_or(ROLES.len() as i64, |i| i as i64)
}

/// Go `WorkspaceOf`：两端 trim；空串归 `default`。
#[must_use]
pub fn workspace_of(id: &str) -> String {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        WORKSPACE_DEFAULT_ID.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Go `InWorkspace`：两端都先 [`workspace_of`] 归一。
#[must_use]
pub fn in_workspace(record_workspace: &str, want: &str) -> bool {
    workspace_of(record_workspace) == workspace_of(want)
}
