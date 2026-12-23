/* views/workspaces.js — 视图：工作空间 / 成员 / 额度（#31/#32/#33 的本地等价物）。
 *
 * 三块内容一页放完：顶部工作空间列表（可建/改名/删除），中部成员与角色矩阵，
 * 右侧额度（maxWindows / maxProxies 可改，used 现算）。
 *
 * 诚信约定：能做什么完全由后端 /workspaces/current 返回的 permissions 决定 ——
 * 没权限的按钮直接 disabled 并写清原因，不在前端"假装点了会成功"。
 */

import { api, state, setWorkspace, setRole } from '../api.js';
import { icon } from '../icons.js';
import { esc, toast, confirmDialog, openModal, skeletonRows, createViewGuard } from '../ui.js';

const ROLE_TEXT = {
  owner: '所有者 · 全部权限',
  admin: '管理员 · 除删工作空间外',
  operator: '操作员 · 只能改环境/代理',
  viewer: '只读 · 不能写'
};

const ROLE_PERMS = {
  owner: ['建/改/删工作空间', '改成员与额度', '改设置', '增删改环境与代理', '执行 Agent 动作'],
  admin: ['改成员与额度', '改设置', '增删改环境与代理', '执行 Agent 动作'],
  operator: ['增删改环境与代理', '执行 Agent 动作'],
  viewer: ['只读查看']
};

function fmtDate(ms) {
  if (!ms) return '—';
  const d = new Date(Number(ms));
  if (Number.isNaN(d.getTime())) return '—';
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

export async function renderWorkspaces(root) {
  const isCurrent = createViewGuard(root, '#ws-body');
  let list = [];
  let me = null;
  let members = [];
  let quota = null;
  let error = null;

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">工作空间</h1>
          <p class="view__sub">单机版的「团队」：每个工作空间独立持有环境、代理与分组，列表按当前空间过滤。切换入口在顶栏。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="ws-add">${icon('plus', 16)}<span>新建工作空间</span></button>
        </div>
      </div>
      <div id="ws-body"><div class="panel panel__body--flush" aria-busy="true">${skeletonRows(4, 5)}</div></div>
      <div id="ws-members" class="mt4"></div>
      <div id="ws-quota" class="mt4"></div>
    </div>`;

  const body = root.querySelector('#ws-body');

  async function load() {
    try {
      list = await api.listWorkspaces();
      me = await api.currentWorkspace();
      if (!isCurrent()) return;
      error = null;
    } catch (e) {
      if (!isCurrent()) return;
      error = e;
      list = [];
      me = null;
    }
  }

  async function loadDetail() {
    const cur = (me && me.workspace && me.workspace.id) || state.workspace;
    try {
      members = await api.listMembers(cur);
    } catch (e) { members = []; }
    try {
      quota = await api.getQuota(cur);
    } catch (e) { quota = null; }
  }

  await load();
  await loadDetail();

  function perms() {
    return new Set((me && me.permissions) || []);
  }

  function draw() {
    if (error) {
      body.innerHTML = '';
      body.innerHTML = `<div class="errorbox" role="alert">
        ${icon('alert-triangle', 20)}
        <div class="grow"><div class="errorbox__title">工作空间读取失败</div>
        <div class="errorbox__desc">${esc(String(error.message || error))}</div></div></div>`;
      return;
    }
    const curID = (me && me.workspace && me.workspace.id) || 'default';
    const canWrite = perms().has('workspace.write');
    const canDelete = perms().has('workspace.delete');

    body.innerHTML = `
      <div class="panel panel__body--flush">
        <div class="panel__head">
          <span class="panel__title">全部工作空间</span>
          <span class="panel__note">${list.length} 个 · 当前：${esc(curID)}</span>
          <span class="grow"></span>
          <span class="tag tag--plain">X-Workspace: ${esc(curID)}</span>
        </div>
        <div class="table-wrap">
          <table class="table">
            <thead><tr>
              <th>名称</th><th class="c-hide-md">ID</th><th class="num">环境</th>
              <th class="num">代理</th><th class="num">成员</th><th class="c-hide-md">创建</th>
              <th class="c-actions">操作</th>
            </tr></thead>
            <tbody>
              ${list.map((w) => `
                <tr data-wid="${esc(w.id)}" data-selected="${w.id === curID}">
                  <td class="cell-name">
                    <span class="cell-name__t">${esc(w.name)}</span>
                    ${w.id === curID ? '<span class="tag tag--plain" style="margin-left:var(--s2)">当前</span>' : ''}
                  </td>
                  <td class="mono muted c-hide-md">${esc(w.id)}</td>
                  <td class="num mono">${w.windows || 0}</td>
                  <td class="num mono">${w.proxies || 0}</td>
                  <td class="num mono">${w.members || 0}</td>
                  <td class="mono muted c-hide-md">${fmtDate(w.createdAt)}</td>
                  <td class="c-actions">
                    <button class="btn btn--sm" type="button" data-act="switch" data-wid="${esc(w.id)}"
                      ${w.id === curID ? 'disabled title="已经是当前工作空间"' : ''}>切换</button>
                    <button class="btn btn--sm" type="button" data-act="edit" data-wid="${esc(w.id)}"
                      ${canWrite ? '' : 'disabled title="当前角色没有 workspace.write 权限"'}>改名</button>
                    <button class="btn btn--sm btn--danger" type="button" data-act="del" data-wid="${esc(w.id)}"
                      ${(canDelete && w.id !== 'default') ? '' : `disabled title="${w.id === 'default' ? '默认工作空间不能删除' : '只有 owner 能删工作空间'}"`}>删除</button>
                  </td>
                </tr>`).join('')}
            </tbody>
          </table>
        </div>
      </div>`;

    body.querySelectorAll('[data-act]').forEach((b) => {
      b.addEventListener('click', () => {
        const act = b.dataset.act;
        const wid = b.dataset.wid;
        if (act === 'switch') return switchTo(wid);
        if (act === 'edit') return editWorkspace(wid);
        if (act === 'del') return removeWorkspace(wid);
      });
    });
  }

  function drawMembers() {
    const host = root.querySelector('#ws-members');
    const curID = (me && me.workspace && me.workspace.id) || 'default';
    const canMember = perms().has('member.write');
    host.innerHTML = `
      <div class="panel panel__body--flush">
        <div class="panel__head">
          <span class="panel__title">成员与角色</span>
          <span class="panel__note">${members.length} 人 · 单机版用 X-Role 头演示权限矩阵</span>
          <span class="grow"></span>
          <button class="btn btn--sm" type="button" id="ws-add-member"
            ${canMember ? '' : 'disabled title="当前角色没有 member.write 权限"'}>${icon('plus', 16)}<span>加成员</span></button>
        </div>
        <div class="panel__body">
          <div class="cards">
            ${Object.keys(ROLE_TEXT).map((r) => `
              <div class="card" data-role="${r}" data-selected="${state.role === r}">
                <div class="card__top">
                  <span class="card__name">${esc(ROLE_TEXT[r].split(' · ')[0])}</span>
                  <span class="grow"></span>
                  <span class="tag tag--plain">${esc(r)}</span>
                </div>
                <div class="card__remark">${esc(ROLE_TEXT[r].split(' · ')[1] || '')}</div>
                <ul class="card__meta" style="grid-template-columns:1fr;margin-top:var(--s2)">
                  ${(ROLE_PERMS[r] || []).map((p) => `<li style="list-style:none;color:var(--muted);font-size:var(--text-micro)">· ${esc(p)}</li>`).join('')}
                </ul>
                <div class="card__foot">
                  <button class="btn btn--sm" type="button" data-role-set="${r}"
                    ${state.role === r ? 'disabled' : ''}>${state.role === r ? '正在使用' : '以此角色操作'}</button>
                </div>
              </div>`).join('')}
          </div>
        </div>
        <div class="table-wrap" style="max-height:none">
          <table class="table">
            <thead><tr><th>成员</th><th>角色</th><th class="c-hide-md">加入时间</th><th class="c-actions">操作</th></tr></thead>
            <tbody>
              ${members.map((m) => `
                <tr data-mid="${esc(m.id)}">
                  <td class="cell-name"><span class="cell-name__t">${esc(m.name)}</span></td>
                  <td><span class="tag tag--plain">${esc(m.role)}</span></td>
                  <td class="mono muted c-hide-md">${fmtDate(m.createdAt)}</td>
                  <td class="c-actions">
                    <button class="btn btn--sm" type="button" data-mact="role" data-mid="${esc(m.id)}"
                      ${canMember ? '' : 'disabled title="当前角色没有 member.write 权限"'}>改角色</button>
                    <button class="btn btn--sm btn--danger" type="button" data-mact="del" data-mid="${esc(m.id)}"
                      ${canMember ? '' : 'disabled title="当前角色没有 member.write 权限"'}>移除</button>
                  </td>
                </tr>`).join('') || '<tr><td colspan="4" class="muted">还没有成员</td></tr>'}
            </tbody>
          </table>
        </div>
      </div>`;

    host.querySelectorAll('[data-role-set]').forEach((b) => {
      b.addEventListener('click', async () => {
        setRole(b.dataset.roleSet);
        toast('已切换操作角色', { desc: `后续请求带 X-Role: ${b.dataset.roleSet}`, type: 'ok' });
        await load();
        await loadDetail();
        draw();
        drawMembers();
        drawQuota();
      });
    });
    const addBtn = host.querySelector('#ws-add-member');
    if (addBtn) addBtn.addEventListener('click', () => addMember(curID));
    host.querySelectorAll('[data-mact]').forEach((b) => {
      b.addEventListener('click', async () => {
        const mid = b.dataset.mid;
        if (b.dataset.mact === 'role') return changeRole(curID, mid);
        try {
          await api.deleteMember(curID, mid);
          toast('成员已移除', { type: 'ok' });
          await loadDetail();
          drawMembers();
          draw();
        } catch (e) {
          toast('移除失败', { desc: String(e.message || e), type: 'error' });
        }
      });
    });
  }

  function drawQuota() {
    const host = root.querySelector('#ws-quota');
    const canQuota = perms().has('quota.write');
    const q = quota || { maxWindows: 0, maxProxies: 0, usedWindows: 0, usedProxies: 0 };
    const winPct = q.maxWindows ? Math.min(100, Math.round((q.usedWindows / q.maxWindows) * 100)) : 0;
    const pxPct = q.maxProxies ? Math.min(100, Math.round((q.usedProxies / q.maxProxies) * 100)) : 0;
    host.innerHTML = `
      <div class="panel">
        <div class="panel__head">
          <span class="panel__title">额度</span>
          <span class="panel__note">超限时创建接口返回 403 quota_exceeded</span>
        </div>
        <div class="panel__body">
          <div class="row" style="gap:var(--s6);align-items:flex-end">
            <div class="field">
              <label class="field__label" for="ws-q-win">环境上限</label>
              <input class="input input--mono" id="ws-q-win" type="number" min="1" value="${q.maxWindows}" ${canQuota ? '' : 'disabled'}>
              <div class="field__desc">已用 <span class="mono">${q.usedWindows}</span> / ${q.maxWindows}（${winPct}%）</div>
            </div>
            <div class="field">
              <label class="field__label" for="ws-q-px">代理上限</label>
              <input class="input input--mono" id="ws-q-px" type="number" min="1" value="${q.maxProxies}" ${canQuota ? '' : 'disabled'}>
              <div class="field__desc">已用 <span class="mono">${q.usedProxies}</span> / ${q.maxProxies}（${pxPct}%）</div>
            </div>
            <button class="btn btn--primary" type="button" id="ws-q-save"
              ${canQuota ? '' : 'disabled title="当前角色没有 quota.write 权限"'}>保存额度</button>
          </div>
        </div>
      </div>`;
    host.querySelector('#ws-q-save').addEventListener('click', async () => {
      const curID = (me && me.workspace && me.workspace.id) || 'default';
      try {
        quota = await api.putQuota(curID, {
          maxWindows: Number(host.querySelector('#ws-q-win').value) || 200,
          maxProxies: Number(host.querySelector('#ws-q-px').value) || 50
        });
        toast('额度已更新', { desc: `环境 ${quota.maxWindows} / 代理 ${quota.maxProxies}`, type: 'ok' });
        await load();
        draw();
        drawQuota();
      } catch (e) {
        toast('额度更新失败', { desc: String(e.message || e), type: 'error' });
      }
    });
  }

  async function switchTo(id) {
    setWorkspace(id);
    toast('已切换工作空间', { desc: `后续列表按 ${id} 过滤`, type: 'ok' });
    await load();
    await loadDetail();
    draw();
    drawMembers();
    drawQuota();
    // 顶栏的名字与计数也一起更新
    document.dispatchEvent(new CustomEvent('whorl:workspace-changed', { detail: { id } }));
  }

  function editWorkspace(id) {
    const cur = list.find((w) => w.id === id);
    if (!cur) return;
    openModal({
      title: '重命名工作空间',
      sub: `id 不可变：${id}`,
      body: `<div class="field"><label class="field__label" for="ws-edit-name">名称</label>
        <input class="input" id="ws-edit-name" value="${esc(cur.name)}" maxlength="64"></div>`,
      foot: '<button class="btn" type="button" data-close>取消</button><button class="btn btn--primary" type="button" id="ws-edit-ok">保存</button>',
      onMount(dlg) {
        dlg.querySelector('#ws-edit-ok').addEventListener('click', async () => {
          const name = dlg.querySelector('#ws-edit-name').value.trim();
          if (!name) return toast('名称不能为空', { type: 'error' });
          try {
            await api.updateWorkspace(id, { name });
            toast('已改名', { type: 'ok' });
            dlg.querySelector('[data-close]').click();
            await load();
            draw();
          } catch (e) {
            toast('改名失败', { desc: String(e.message || e), type: 'error' });
          }
        });
      }
    });
  }

  async function removeWorkspace(id) {
    const cur = list.find((w) => w.id === id);
    const ok = await confirmDialog({
      title: '删除工作空间',
      desc: `将删除「${cur ? cur.name : id}」。其中的环境/代理/分组不会删除，会迁回 default。`,
      confirmText: '删除'
    });
    if (!ok) return;
    try {
      const r = await api.deleteWorkspace(id);
      toast('工作空间已删除', { desc: `迁回 default：${r.windows || 0} 个环境`, type: 'ok' });
      if (state.workspace === id) setWorkspace('default');
      await load();
      await loadDetail();
      draw();
      drawMembers();
      drawQuota();
    } catch (e) {
      toast('删除失败', { desc: String(e.message || e), type: 'error' });
    }
  }

  function addMember(wsID) {
    openModal({
      title: '添加成员',
      sub: '单机版没有真实登录，成员表用于演示角色矩阵',
      body: `
        <div class="field"><label class="field__label" for="mem-name">名称</label>
          <input class="input" id="mem-name" placeholder="例如 operator-01" maxlength="64"></div>
        <div class="field"><label class="field__label" for="mem-role">角色</label>
          <select class="input" id="mem-role">
            ${Object.keys(ROLE_TEXT).map((r) => `<option value="${r}"${r === 'operator' ? ' selected' : ''}>${esc(ROLE_TEXT[r])}</option>`).join('')}
          </select></div>`,
      foot: '<button class="btn" type="button" data-close>取消</button><button class="btn btn--primary" type="button" id="mem-ok">添加</button>',
      onMount(dlg) {
        dlg.querySelector('#mem-ok').addEventListener('click', async () => {
          const name = dlg.querySelector('#mem-name').value.trim();
          if (!name) return toast('名称不能为空', { type: 'error' });
          try {
            await api.createMember(wsID, { name, role: dlg.querySelector('#mem-role').value });
            toast('成员已添加', { type: 'ok' });
            dlg.querySelector('[data-close]').click();
            await loadDetail();
            drawMembers();
            draw();
          } catch (e) {
            toast('添加失败', { desc: String(e.message || e), type: 'error' });
          }
        });
      }
    });
  }

  function changeRole(wsID, mid) {
    const m = members.find((x) => x.id === mid);
    if (!m) return;
    openModal({
      title: '修改角色',
      sub: m.name,
      body: `<div class="field"><label class="field__label" for="mr-role">角色</label>
        <select class="input" id="mr-role">
          ${Object.keys(ROLE_TEXT).map((r) => `<option value="${r}"${r === m.role ? ' selected' : ''}>${esc(ROLE_TEXT[r])}</option>`).join('')}
        </select></div>`,
      foot: '<button class="btn" type="button" data-close>取消</button><button class="btn btn--primary" type="button" id="mr-ok">保存</button>',
      onMount(dlg) {
        dlg.querySelector('#mr-ok').addEventListener('click', async () => {
          try {
            await api.updateMember(wsID, mid, { role: dlg.querySelector('#mr-role').value });
            toast('角色已更新', { type: 'ok' });
            dlg.querySelector('[data-close]').click();
            await loadDetail();
            drawMembers();
          } catch (e) {
            toast('更新失败', { desc: String(e.message || e), type: 'error' });
          }
        });
      }
    });
  }

  root.querySelector('#ws-add').addEventListener('click', () => {
    openModal({
      title: '新建工作空间',
      sub: '会自动创建 200/50 的默认额度与一个 owner 成员',
      body: `<div class="field"><label class="field__label" for="ws-name">名称</label>
        <input class="input" id="ws-name" placeholder="例如 团队 B" maxlength="64"></div>`,
      foot: '<button class="btn" type="button" data-close>取消</button><button class="btn btn--primary" type="button" id="ws-ok">创建</button>',
      onMount(dlg) {
        dlg.querySelector('#ws-ok').addEventListener('click', async () => {
          const name = dlg.querySelector('#ws-name').value.trim();
          if (!name) return toast('名称不能为空', { type: 'error' });
          try {
            const ws = await api.createWorkspace({ name });
            toast('工作空间已创建', { desc: `${ws.name} · ${ws.id}`, type: 'ok' });
            dlg.querySelector('[data-close]').click();
            await load();
            draw();
          } catch (e) {
            toast('创建失败', { desc: String(e.message || e), type: 'error' });
          }
        });
      }
    });
  });

  draw();
  drawMembers();
  drawQuota();
}
