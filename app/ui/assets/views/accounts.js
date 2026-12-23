/* views/accounts.js — 视图 10：账号池。
 *
 * 结构照 proxies.js：统计条 + 工具条 + 表格 + 弹窗。
 * 密码永不出现在列表里（后端不下发明文，响应里也只有 hasPassword），
 * 预览弹窗只显示"已保存密码 / 未保存密码"。
 *
 * 填表（fill）是唯一会往真实页面里写字的动作：失败时按后端 code 分支给话术，
 * 不把 window_not_running / no_password / page_error 混成一句"操作失败"。 */

import { accountOps, api } from '../api.js';
import { icon } from '../icons.js';
import {
  esc, toast, confirmDialog, openModal, fmtTime, skeletonRows,
  emptyState, errorBox, withLoading, debounce, createViewGuard, formatApiError
} from '../ui.js';

const PLATFORM = {
  facebook: { t: 'Facebook', ab: 'FB' },
  twitter: { t: 'Twitter / X', ab: 'X' },
  tiktok: { t: 'TikTok', ab: 'TT' },
  custom: { t: '自定义站点', ab: '--' }
};

const STATUS = {
  active: { t: '正常', dot: 'running' },
  banned: { t: '封禁', dot: 'error' },
  unverified: { t: '未验证', dot: 'unknown' }
};

const FILL_ERR = {
  window_not_running: '环境没在运行：先在内核管理里启动它，再回来填表。',
  cdp_unavailable: '当前窗口为生产零 CDP 模式，填表需要调试端口：请以 --debug-cdp 或 WHORL_DESKTOP_DEBUG_CDP=1 启动后重试。',
  no_password: '这个账号没有保存密码，填表拿不到第二个字段。',
  form_not_found: '当前页没有登录表单。环境刚打开会停在 new-tab —— 在上面填「登录页 URL」，或先手动打开登录页。',
  page_error: '页面自动化出错：登录页可能改版或被拦截，看后端 message 里的具体选择器。'
};

/* platformLoginUrl 与后端 rpa.LoginURLFor 保持一致（内置三平台，custom 没有默认页）。
   只用来做输入框的 placeholder —— 真值永远以后端为准，前端不重复实现"导航到哪"。 */
function platformLoginUrl(platform) {
  return {
    facebook: 'https://www.facebook.com/login',
    twitter: 'https://x.com/i/flow/login',
    tiktok: 'https://www.tiktok.com/login'
  }[platform] || '';
}

function shortWin(id) {
  const s = String(id || '');
  return s.length > 8 ? s.slice(0, 8) : s;
}

export async function renderAccounts(root) {
  const isCurrent = createViewGuard(root, '#a-body');
  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">账号池</h1>
          <p class="view__sub">账号按环境隔离保存；密码只在本机加密存储，接口不回传明文，填表由内核直接注入。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="a-import">${icon('upload', 16)}<span>批量导入</span></button>
          <button class="btn btn--primary" type="button" id="a-add">${icon('plus', 16)}<span>添加账号</span></button>
        </div>
      </div>
      <div id="a-stats"></div>
      <div id="a-toolbar"></div>
      <div id="a-body"></div>
    </div>`;

  const view = root.querySelector('.view');
  const statsHost = root.querySelector('#a-stats');
  const toolbarHost = root.querySelector('#a-toolbar');
  const body = root.querySelector('#a-body');

  const state = {
    q: '', platform: 'all', status: 'all', groupId: 'all',
    rows: [], groups: [], loading: true, error: null
  };

  function drawSkeleton() {
    body.innerHTML = `<div class="panel panel__body--flush" aria-busy="true" aria-label="正在加载账号列表">${skeletonRows(6, 8)}</div>`;
  }

  function drawStats() {
    const rows = state.rows;
    const by = (s) => rows.filter((a) => a.status === s).length;
    const bound = rows.filter((a) => (a.boundWindowIds || []).length).length;
    const pct = (n) => (rows.length ? Math.round((n / rows.length) * 100) : 0);
    statsHost.innerHTML = `
      <div class="stats">
        <div class="stat">
          <span class="stat__k">账号总数</span>
          <span class="stat__v">${rows.length}</span>
          <span class="stat__u">${rows.filter((a) => a.hasPassword).length} 个已保存密码</span>
          <span class="stat__bar"><i style="width:100%"></i></span>
        </div>
        <div class="stat">
          <span class="stat__k">正常</span>
          <span class="stat__v">${by('active')}</span>
          <span class="stat__u">占 ${pct(by('active'))}%</span>
          <span class="stat__bar"><i style="width:${pct(by('active'))}%"></i></span>
        </div>
        <div class="stat">
          <span class="stat__k">封禁</span>
          <span class="stat__v ${by('banned') ? 'stat__v--accent' : ''}">${by('banned')}</span>
          <span class="stat__u">${by('unverified') ? `${by('unverified')} 个未验证` : '没有未验证账号'}</span>
          <span class="stat__bar"><i style="width:${pct(by('banned'))}%"></i></span>
        </div>
        <div class="stat">
          <span class="stat__k">已绑定环境</span>
          <span class="stat__v">${bound}</span>
          <span class="stat__u">${rows.length - bound} 个账号还没绑环境</span>
          <span class="stat__bar"><i style="width:${pct(bound)}%"></i></span>
        </div>
      </div>`;
  }

  function visible() {
    const q = state.q.trim().toLowerCase();
    return state.rows.filter((a) => {
      if (state.platform !== 'all' && a.platform !== state.platform) return false;
      if (state.status !== 'all' && a.status !== state.status) return false;
      if (state.groupId !== 'all' && a.groupId !== state.groupId) return false;
      if (!q) return true;
      return [a.username, a.email, a.phone, a.note, a.id].join(' ').toLowerCase().includes(q);
    });
  }

  function drawToolbar() {
    const el = document.createElement('div');
    el.className = 'toolbar';
    el.innerHTML = `
      <div class="search">
        ${icon('search', 16)}
        <input type="search" id="a-q" placeholder="搜索用户名、邮箱、手机或备注" aria-label="搜索账号" autocomplete="off" value="${esc(state.q)}">
        <span class="search__hint">/</span>
      </div>
      <div class="select-wrap">
        ${icon('chevron-down', 16)}
        <select id="a-platform" aria-label="按平台筛选">
          <option value="all">全部平台</option>
          ${Object.keys(PLATFORM).map((k) => `<option value="${k}"${state.platform === k ? ' selected' : ''}>${esc(PLATFORM[k].t)}</option>`).join('')}
        </select>
      </div>
      <div class="select-wrap">
        ${icon('chevron-down', 16)}
        <select id="a-status" aria-label="按状态筛选">
          <option value="all">全部状态</option>
          ${Object.keys(STATUS).map((k) => `<option value="${k}"${state.status === k ? ' selected' : ''}>${esc(STATUS[k].t)}</option>`).join('')}
        </select>
      </div>
      <div class="select-wrap">
        ${icon('chevron-down', 16)}
        <select id="a-group" aria-label="按分组筛选">
          <option value="all">全部分组</option>
          ${state.groups.map((g) => `<option value="${esc(g.id)}"${state.groupId === g.id ? ' selected' : ''}>${esc(g.name)}</option>`).join('')}
        </select>
      </div>
      <span class="toolbar__spacer"></span>
      <span class="mono muted" id="a-count" aria-live="polite">—</span>`;

    const input = el.querySelector('#a-q');
    input.addEventListener('input', debounce(() => { state.q = input.value; drawBody(); }, 160));
    el.querySelector('#a-platform').addEventListener('change', (e) => { state.platform = e.currentTarget.value; drawBody(); });
    el.querySelector('#a-status').addEventListener('change', (e) => { state.status = e.currentTarget.value; drawBody(); });
    el.querySelector('#a-group').addEventListener('change', (e) => { state.groupId = e.currentTarget.value; drawBody(); });
    toolbarHost.replaceChildren(el);
  }

  function drawError(e) {
    body.innerHTML = '';
    body.appendChild(errorBox({
      title: '账号列表加载失败',
      desc: '本机 OpenAPI 服务没有响应，且离线数据同样不可读。',
      code: String(e && e.message ? e.message : e).slice(0, 100),
      actionLabel: '重试',
      onAction: load
    }));
  }

  function drawBody() {
    const count = root.querySelector('#a-count');
    const rows = visible();
    if (count) count.textContent = `${rows.length} / ${state.rows.length} 个账号`;

    if (!state.rows.length) {
      body.innerHTML = '';
      body.appendChild(emptyState({
        iconName: 'users', num: '00', title: '账号池是空的',
        desc: '可以逐条添加，或把「平台,用户名,密码,邮箱」按行粘进批量导入。',
        actionLabel: '批量导入',
        onAction: () => openImport(load)
      }));
      return;
    }
    if (!rows.length) {
      body.innerHTML = '';
      body.appendChild(emptyState({
        iconName: 'search', title: '没有匹配的账号',
        desc: `当前筛选下没有结果。清空条件能看到全部 ${state.rows.length} 个账号。`,
        actionLabel: '清空筛选',
        onAction: () => {
          state.q = ''; state.platform = 'all'; state.status = 'all'; state.groupId = 'all';
          toolbarHost.replaceChildren();
          drawToolbar();
          drawBody();
        }
      }));
      return;
    }

    const panel = document.createElement('div');
    panel.className = 'panel panel__body--flush';
    panel.innerHTML = `
      <div class="panel__head">
        <span class="panel__title">账号列表</span>
        <span class="panel__note">密码列只显示是否已保存，明文不回传</span>
        <span class="grow"></span>
        <span class="tag tag--plain">accounts/</span>
      </div>
      <div class="table-wrap">
        <table class="table">
          <thead><tr>
            <th class="acc-c-plat">平台</th>
            <th class="c-name">用户名</th>
            <th class="c-hide-sm">邮箱</th>
            <th class="c-hide-md">分组</th>
            <th class="c-hide-md">状态</th>
            <th class="c-hide-sm">绑定环境</th>
            <th class="c-actions">操作</th>
          </tr></thead>
          <tbody>
            ${rows.map((a) => {
              const p = PLATFORM[a.platform] || PLATFORM.custom;
              const s = STATUS[a.status] || STATUS.unverified;
              const binds = a.boundWindowIds || [];
              return `
                <tr data-aid="${esc(a.id)}">
                  <td class="acc-c-plat">
                    <span class="acc-plat" title="${esc(p.t)}"><span class="acc-plat__ab">${esc(p.ab)}</span></span>
                  </td>
                  <td class="c-name">
                    <span class="cell-name">
                      <span class="cell-name__t">${esc(a.username || '—')}</span>
                      <span class="cell-name__r">${esc(a.note || p.t)}</span>
                    </span>
                  </td>
                  <td class="trunc c-hide-sm muted" style="max-width:200px">${esc(a.email || '—')}</td>
                  <td class="c-hide-md">${esc(groupName(a.groupId))}</td>
                  <td class="c-hide-md">
                    <span class="status-cell ${a.status === 'active' ? 'status-cell--running' : ''}">
                      <span class="dot dot--${s.dot}"></span>
                      <span class="status-cell__t">${esc(s.t)}</span>
                    </span>
                  </td>
                  <td class="c-hide-sm mono">
                    ${binds.length
                      ? `<span title="${esc(binds.join(', '))}">${esc(shortWin(binds[0]))}${binds.length > 1 ? ` <span class="muted">+${binds.length - 1}</span>` : ''}</span>`
                      : '<span class="muted">未绑定</span>'}
                  </td>
                  <td class="c-actions">
                    <span class="row-actions">
                      <button class="icon-btn icon-btn--sm" type="button" data-aact="fill" data-aid="${esc(a.id)}" aria-label="给 ${esc(a.username)} 填表">${icon('zap', 16)}</button>
                      <button class="icon-btn icon-btn--sm" type="button" data-aact="bind" data-aid="${esc(a.id)}" aria-label="绑定 ${esc(a.username)} 到环境">${icon('link', 16)}</button>
                      <button class="icon-btn icon-btn--sm" type="button" data-aact="edit" data-aid="${esc(a.id)}" aria-label="编辑 ${esc(a.username)}">${icon('pencil', 16)}</button>
                      <button class="icon-btn icon-btn--sm" type="button" data-aact="del" data-aid="${esc(a.id)}" aria-label="删除 ${esc(a.username)}">${icon('trash', 16)}</button>
                    </span>
                  </td>
                </tr>`;
            }).join('')}
          </tbody>
        </table>
      </div>`;
    body.innerHTML = '';
    body.appendChild(panel);

    panel.addEventListener('click', (e) => {
      const b = e.target.closest('[data-aact]');
      if (!b) return;
      const a = state.rows.find((r) => r.id === b.dataset.aid);
      if (!a) return;
      const act = b.dataset.aact;
      if (act === 'fill') openFill(a, load);
      if (act === 'bind') openBind(a, load);
      if (act === 'edit') openEdit(a, load);
      if (act === 'del') askDelete(a);
    });
  }

  function groupName(id) {
    if (!id) return '未分组';
    const g = state.groups.find((x) => x.id === id);
    return g ? g.name : id;
  }

  function askDelete(a) {
    confirmDialog({
      title: '删除账号',
      desc: `将从账号池删除 <b>${esc(a.username)}</b>${a.boundWindowIds && a.boundWindowIds.length ? `，它绑定在 ${a.boundWindowIds.length} 个环境上（绑定会一并解除）` : ''}。密码同时被销毁，无法恢复。`,
      okLabel: '删除', danger: true
    }).then(async (ok) => {
      if (!ok) return;
      try {
        await accountOps.remove(a.id);
        state.rows = state.rows.filter((r) => r.id !== a.id);
        drawStats();
        drawBody();
        toast('账号已删除', { desc: a.username, type: 'ok' });
      } catch (err) {
        toast('删除失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
      }
    });
  }

  /* ── 添加 / 编辑 ── */
  function openEdit(a, reload) {
    const isEdit = Boolean(a);
    const groups = state.groups.length ? state.groups : [{ id: 'g1', name: '默认分组' }];
    openModal({
      title: isEdit ? '编辑账号' : '添加账号',
      sub: isEdit ? '密码留空表示不修改；填了才会覆盖已存的密码' : '密码只在本机加密存储，接口不回传明文',
      body: `
        <div class="fieldset__grid">
          <div class="field">
            <label class="field__label" for="ae-plat">平台 <span class="req">*</span></label>
            <div class="select-wrap" style="width:100%">
              <select id="ae-plat" style="width:100%">
                ${Object.keys(PLATFORM).map((k) => `<option value="${k}"${isEdit && a.platform === k ? ' selected' : ''}>${esc(PLATFORM[k].t)}</option>`).join('')}
              </select>
            </div>
          </div>
          <div class="field">
            <label class="field__label" for="ae-status">状态</label>
            <div class="select-wrap" style="width:100%">
              <select id="ae-status" style="width:100%">
                ${Object.keys(STATUS).map((k) => `<option value="${k}"${isEdit && a.status === k ? ' selected' : ''}>${esc(STATUS[k].t)}</option>`).join('')}
              </select>
            </div>
          </div>
          <div class="field">
            <label class="field__label" for="ae-user">用户名 <span class="req">*</span></label>
            <input class="input" id="ae-user" value="${esc(isEdit ? a.username : '')}" autocomplete="off" placeholder="marla.whitfield">
          </div>
          <div class="field">
            <label class="field__label" for="ae-pass">密码${isEdit ? '' : ' <span class="req">*</span>'}</label>
            <input class="input input--mono" id="ae-pass" type="password" autocomplete="new-password"
              placeholder="${isEdit ? (a.hasPassword ? '已保存（留空不改）' : '尚未保存') : '登录密码'}">
          </div>
          <div class="field">
            <label class="field__label" for="ae-mail">邮箱</label>
            <input class="input input--mono" id="ae-mail" value="${esc(isEdit ? a.email : '')}" autocomplete="off">
          </div>
          <div class="field">
            <label class="field__label" for="ae-phone">手机</label>
            <input class="input input--mono" id="ae-phone" value="${esc(isEdit ? a.phone : '')}" autocomplete="off">
          </div>
          <div class="field">
            <label class="field__label" for="ae-group">分组</label>
            <div class="select-wrap" style="width:100%">
              <select id="ae-group" style="width:100%">
                ${groups.map((g) => `<option value="${esc(g.id)}"${isEdit && a.groupId === g.id ? ' selected' : ''}>${esc(g.name)}</option>`).join('')}
              </select>
            </div>
          </div>
          <div class="field field--full">
            <label class="field__label" for="ae-note">备注</label>
            <input class="input" id="ae-note" value="${esc(isEdit ? a.note : '')}" placeholder="FB 主号 · 投放组 A">
          </div>
        </div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go>${isEdit ? '保存修改' : '保存'}</button>`,
      onMount: ({ root: r, close }) => {
        const go = r.querySelector('[data-go]');
        const userEl = r.querySelector('#ae-user');
        const passEl = r.querySelector('#ae-pass');
        go.addEventListener('click', async () => {
          const username = userEl.value.trim();
          const password = passEl.value;
          if (!username) {
            userEl.classList.add('input--err');
            userEl.setAttribute('aria-invalid', 'true');
            toast('用户名不能为空', { type: 'error' });
            return;
          }
          if (!isEdit && !password) {
            passEl.classList.add('input--err');
            passEl.setAttribute('aria-invalid', 'true');
            toast('新建账号需要密码', { type: 'error' });
            return;
          }
          const payload = {
            platform: r.querySelector('#ae-plat').value,
            status: r.querySelector('#ae-status').value,
            username,
            email: r.querySelector('#ae-mail').value.trim(),
            phone: r.querySelector('#ae-phone').value.trim(),
            groupId: r.querySelector('#ae-group').value,
            note: r.querySelector('#ae-note').value.trim()
          };
          if (password) payload.password = password;
          await withLoading(go, async () => {
            try {
              if (isEdit) await accountOps.update(a.id, payload);
              else await accountOps.create(payload);
              close();
              toast(isEdit ? '账号已更新' : '账号已添加', { desc: username, type: 'ok' });
              await reload();
            } catch (err) {
              toast(isEdit ? '保存失败' : '添加失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
            }
          })();
        });
      }
    });
  }

  /* ── 批量导入：平台,用户名,密码,邮箱（逗号或 Tab），空行跳过，坏行列出但不阻断 ── */
  const SAMPLE = [
    '# 平台,用户名,密码,邮箱 —— 以 # 开头的行是注释',
    'facebook,new.acc.01,Pw_9f3a2c,new.acc.01@outlook.com',
    'twitter\tx.matrix.07\tPw_7d1b4e\tx.matrix.07@proton.me',
    'tiktok,tt.uk.05,Pw_2c8a91,tt.uk.05@gmail.com',
    'custom'
  ].join('\n');

  function parseAccounts(text) {
    const ok = [];
    const failed = [];
    String(text || '').split(/\r?\n/).forEach((line, i) => {
      const raw = line.trim();
      const lineNo = i + 1;
      if (!raw || raw.startsWith('#')) return;
      const parts = raw.split(/\s*[\t,]\s*/).map((s) => s.trim());
      const platform = (parts[0] || '').toLowerCase();
      if (!PLATFORM[platform]) {
        failed.push({ lineNo, raw, reason: `平台 "${parts[0] || ''}" 不认识（只支持 facebook/twitter/tiktok/custom）` });
        return;
      }
      const username = parts[1] || '';
      const password = parts[2] || '';
      if (!username) { failed.push({ lineNo, raw, reason: '缺少用户名（第 2 列）' }); return; }
      if (!password) { failed.push({ lineNo, raw, reason: '缺少密码（第 3 列）' }); return; }
      ok.push({ platform, username, password, email: parts[3] || '', status: 'active', phone: '', note: '批量导入' });
    });
    return { ok, failed };
  }

  function openImport(reload) {
    openModal({
      title: '批量导入账号',
      sub: '每行一个账号，逗号或 Tab 分隔；解析失败的行不会阻断合法行',
      body: `
        <div class="field">
          <label class="field__label" for="ai-text">账号列表</label>
          <textarea class="input input--code" id="ai-text" spellcheck="false"
            placeholder="平台,用户名,密码,邮箱">${esc(SAMPLE)}</textarea>
          <div class="field__desc">
            列顺序：<code>平台,用户名,密码,邮箱</code>；平台只接受 <code>facebook</code> / <code>twitter</code> / <code>tiktok</code> / <code>custom</code>；
            邮箱可留空；<code>#</code> 开头按注释跳过。
          </div>
        </div>
        <div class="row mt4" style="justify-content:space-between">
          <span class="mono" id="ai-count" aria-live="polite">解析到 0 条 / 失败 0 条</span>
          <button class="btn btn--sm" type="button" id="ai-sample">${icon('terminal', 16)}<span>填入示例</span></button>
        </div>
        <div id="ai-preview" class="mt2"></div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go disabled>导入全部</button>`,
      onMount: ({ root: r, close }) => {
        const ta = r.querySelector('#ai-text');
        const out = r.querySelector('#ai-count');
        const prev = r.querySelector('#ai-preview');
        const go = r.querySelector('[data-go]');
        let parsed = { ok: [], failed: [] };

        const update = () => {
          parsed = parseAccounts(ta.value);
          out.textContent = `解析到 ${parsed.ok.length} 条 / 失败 ${parsed.failed.length} 条`;
          out.style.color = parsed.failed.length ? 'var(--accent)' : 'var(--ink)';
          go.disabled = parsed.ok.length === 0;
          if (!parsed.ok.length && !parsed.failed.length) { prev.innerHTML = ''; return; }
          prev.innerHTML = `
            <div class="panel panel__body--flush">
              <table class="table">
                <thead><tr><th>行</th><th>平台</th><th>用户名</th><th class="c-hide-sm">邮箱</th><th>结果</th></tr></thead>
                <tbody>
                  ${parsed.ok.map((v) => `<tr>
                    <td class="mono muted">—</td>
                    <td><span class="tag tag--plain">${esc((PLATFORM[v.platform] || PLATFORM.custom).ab)}</span></td>
                    <td class="mono">${esc(v.username)}</td>
                    <td class="mono muted c-hide-sm trunc" style="max-width:180px">${esc(v.email || '—')}</td>
                    <td><span class="status-cell status-cell--running"><span class="dot dot--running"></span><span class="status-cell__t">就绪</span></span></td>
                  </tr>`).join('')}
                  ${parsed.failed.map((f) => `<tr>
                    <td class="mono muted">${f.lineNo}</td>
                    <td colspan="2" class="mono muted trunc" style="max-width:220px">${esc(f.raw)}</td>
                    <td class="c-hide-sm"></td>
                    <td><span class="status-cell"><span class="dot dot--error"></span><span class="status-cell__t" style="color:var(--accent)">${esc(f.reason)}</span></span></td>
                  </tr>`).join('')}
                </tbody>
              </table>
            </div>`;
        };
        ta.addEventListener('input', update);
        update();
        r.querySelector('#ai-sample').addEventListener('click', () => { ta.value = SAMPLE; update(); });

        go.addEventListener('click', async () => {
          await withLoading(go, async () => {
            try {
              const d = await accountOps.batch(parsed.ok);
              close();
              toast('批量导入完成', {
                desc: `${d && d.imported !== undefined ? d.imported : parsed.ok.length} 个账号已写入${parsed.failed.length ? ` · ${parsed.failed.length} 行被跳过` : ''}`,
                type: 'ok'
              });
              await reload();
            } catch (err) {
              toast('批量导入失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
            }
          })();
        });
      }
    });
  }

  /* ── 窗口选择器：running 优先，其次是 stopped；返回 Promise<string|null> ── */
  function pickWindow({ title, sub, submitLabel }) {
    return new Promise((resolve) => {
      let settled = false;
      const done = (v) => { if (!settled) { settled = true; resolve(v); } };
      openModal({
        title,
        sub,
        size: 'sm',
        body: `<div id="aw-list" aria-busy="true">${skeletonRows(4, 4)}</div>`,
        foot: `<button class="btn" type="button" data-close>取消</button>
               <button class="btn btn--primary" type="button" data-go disabled>${esc(submitLabel)}</button>`,
        onClose: () => done(null),
        onMount: ({ root: r, close }) => {
          const host = r.querySelector('#aw-list');
          const go = r.querySelector('[data-go]');
          let chosen = '';
          let wins = [];

          (async () => {
            try {
              const list = await api.listWindows();
              wins = (list || []).slice().sort((a, b) => {
                const ra = a.status === 'running' ? 0 : 1;
                const rb = b.status === 'running' ? 0 : 1;
                return ra - rb || String(a.name).localeCompare(String(b.name));
              });
            } catch (err) {
              host.innerHTML = '';
              host.appendChild(errorBox({
                title: '环境列表不可读',
                desc: '拿不到窗口列表就没法选目标环境。',
                code: String(err && err.message ? err.message : err).slice(0, 80),
                actionLabel: '重试',
                onAction: () => close()
              }));
              return;
            }
            if (!wins.length) {
              host.innerHTML = '<p class="muted" style="font-size:var(--text-small)">本机还没有环境，先去「窗口管理」建一个。</p>';
              return;
            }
            host.removeAttribute('aria-busy');
            host.innerHTML = `
              <div class="acc-picker" role="radiogroup" aria-label="选择目标环境">
                ${wins.map((w) => `
                  <label class="acc-picker__row" data-wid="${esc(w.id)}">
                    <input type="radio" name="aw-pick" value="${esc(w.id)}">
                    <span class="grow">
                      <span class="acc-picker__t">${esc(w.name)}</span>
                      <span class="acc-picker__m mono">${esc(w.id)} · ${esc(w.osVersion || '')}</span>
                    </span>
                    <span class="status-cell ${w.status === 'running' ? 'status-cell--running' : ''}">
                      <span class="dot dot--${w.status === 'running' ? 'running' : 'stopped'}"></span>
                      <span class="status-cell__t">${w.status === 'running' ? '运行中' : '已停止'}</span>
                    </span>
                  </label>`).join('')}
              </div>`;
            host.addEventListener('change', (e) => {
              const radio = e.target.closest('input[name="aw-pick"]');
              if (!radio) return;
              chosen = radio.value;
              go.disabled = false;
              host.querySelectorAll('.acc-picker__row').forEach((row) => {
                row.dataset.checked = String(row.dataset.wid === chosen);
              });
            });
            host.querySelector('.acc-picker__row').focus();
          })();

          go.addEventListener('click', () => {
            if (!chosen) return;
            done(chosen);
            close();
          });
        }
      });
    });
  }

  /* ── 绑定 ── */
  async function openBind(a, reload) {
    const windowId = await pickWindow({
      title: `绑定 ${a.username}`,
      sub: '绑定后这个环境启动时会自动带出该账号的登录信息',
      submitLabel: '绑定'
    });
    if (!windowId) return;
    try {
      await accountOps.bind(a.id, windowId);
      toast('账号已绑定', { desc: `${a.username} → ${shortWin(windowId)}`, type: 'ok' });
      await reload();
    } catch (err) {
      toast('绑定失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
    }
  }

  /* ── 填表 ── */
  async function openFill(a, reload) {
    const windowId = await pickWindow({
      title: `填表：${a.username}`,
      sub: `${(PLATFORM[a.platform] || PLATFORM.custom).t} · 只填用户名与密码，不点提交`,
      submitLabel: '填入'
    });
    if (!windowId) return;

    if (!a.hasPassword) {
      openModal({
        title: '这个账号没有保存密码',
        sub: '填表需要密码明文，后端不会回传，所以只能空手去',
        size: 'sm',
        body: `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
          <div class="grow"><div class="errorbox__title">no_password</div>
          <div class="errorbox__desc">先在「编辑账号」里补一次密码，再回来填表。</div></div></div>`,
        foot: `<button class="btn" type="button" data-close>知道了</button>
               <button class="btn btn--primary" type="button" data-go>去补密码</button>`,
        onMount: ({ root: r, close }) => {
          r.querySelector('[data-go]').addEventListener('click', () => { close(); openEdit(a, reload); });
        }
      });
      return;
    }

    openModal({
      title: `填表：${a.username}`,
      sub: `目标环境 ${shortWin(windowId)} · 可留空走平台默认选择器`,
      size: 'sm',
      body: `
        <div class="fieldset__grid">
          <div class="field field--full">
            <label class="field__label" for="af-url">登录页 URL（选填）</label>
            <input class="input input--mono" id="af-url" placeholder="${esc(platformLoginUrl(a.platform) || 'https://example.com/login')}">
            <div class="field__desc">
              给了就先导航到这个页面再填（环境刚打开停在 new-tab，不给就只能靠手动切页）。
              留空则用平台内置登录页（facebook / twitter / tiktok）；
              <b>custom 平台留空时不会自动导航</b>，当前页没有表单会直接报错。
            </div>
          </div>
          <div class="field field--full">
            <label class="field__label" for="af-user">用户名选择器</label>
            <input class="input input--mono" id="af-user" placeholder="${a.platform === 'twitter' ? 'input[name="text"]' : '#email'}">
          </div>
          <div class="field field--full">
            <label class="field__label" for="af-pass">密码选择器</label>
            <input class="input input--mono" id="af-pass" placeholder="${a.platform === 'twitter' ? 'input[name="password"]' : '#pass'}">
          </div>
          <div class="field field--full">
            <label class="field__label" for="af-submit">提交按钮选择器（留空则不点）</label>
            <input class="input input--mono" id="af-submit" placeholder="[type=submit]">
          </div>
        </div>
        <p class="help mt4">留空的选择器由后端按平台默认值兜底。填了就只用你给的这个。</p>
        <div class="mt4" id="af-state" aria-live="polite"></div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go>填入</button>`,
      onMount: ({ root: r, close }) => {
        const go = r.querySelector('[data-go]');
        const line = r.querySelector('#af-state');
        go.addEventListener('click', async () => {
          const selectors = {};
          const u = r.querySelector('#af-user').value.trim();
          const p = r.querySelector('#af-pass').value.trim();
          const s = r.querySelector('#af-submit').value.trim();
          if (u) selectors.username = u;
          if (p) selectors.password = p;
          if (s) selectors.submit = s;

          await withLoading(go, async () => {
            try {
              const loginUrlEl = r.querySelector('#af-url');
              const loginUrl = loginUrlEl ? loginUrlEl.value.trim() : '';
              const d = await accountOps.fill(a.id, windowId,
                Object.keys(selectors).length ? selectors : undefined, loginUrl || undefined);
              if (d && d.error) {
                const code = d.error.code || 'page_error';
                line.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
                  <div class="grow"><div class="errorbox__title">${esc(code)}</div>
                  <div class="errorbox__desc">${esc(FILL_ERR[code] || '后端拒绝了这个动作。')} ${esc(d.error.message || '')}</div></div></div>`;
                toast('填表失败', { desc: d.error.message || code, type: 'error', ms: 7000 });
                return;
              }
              close();
              const filled = (d && d.filled) || ['username', 'password'];
              toast(`已填入 ${filled.join('/')}`, {
                desc: [d && d.url, d && d.message].filter(Boolean).join(' · ') || '页面已就绪，等人工确认后提交',
                type: 'ok', ms: 6000
              });
              await reload();
            } catch (err) {
              const code = err && err.code;
              if (line && line.isConnected) {
                line.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
                  <div class="grow"><div class="errorbox__title">${esc(code || '请求失败')}</div>
                  <div class="errorbox__desc">${esc(FILL_ERR[code] || formatApiError(err))}</div></div></div>`;
              }
              toast('填表失败', { desc: FILL_ERR[code] || formatApiError(err), type: 'error' });
            }
          })();
        });
      }
    });
  }

  async function load() {
    state.loading = true;
    drawSkeleton();
    if (!statsHost.children.length) statsHost.innerHTML = `<div class="stats">${'<div class="stat"><span class="sk sk--line" style="width:60%"></span></div>'.repeat(4)}</div>`;
    try {
      const [acc, groups] = await Promise.all([
        accountOps.list({ platform: state.platform === 'all' ? '' : state.platform, status: state.status === 'all' ? '' : state.status, groupId: state.groupId === 'all' ? '' : state.groupId }),
        api.listGroups().catch(() => [])
      ]);
      if (!isCurrent()) return;
      state.rows = (acc && acc.items) || [];
      state.groups = groups || [];
      state.error = null;
      state.loading = false;
      drawStats();
      drawToolbar();
      drawBody();
    } catch (e) {
      if (!isCurrent()) return;
      state.loading = false;
      state.error = e;
      statsHost.innerHTML = '';
      drawToolbar();
      drawError(e);
    }
  }

  root.querySelector('#a-add').addEventListener('click', () => openEdit(null, load));
  root.querySelector('#a-import').addEventListener('click', () => openImport(load));

  drawToolbar();
  await load();
  void view;
}
