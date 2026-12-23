/* views/extensions.js — 视图 9：扩展市场。
 *
 * 结构照 proxies.js：视图头 + 工具条 + 表格 + 弹窗。
 * 三个来源徽标（upload / crx / webstore / builtin）只靠 tag 的线宽与文字区分，
 * 不加第二个染色（DESIGN.md §11-1）。
 *
 * 诚信约定：上传与 Web Store 安装的成功/失败都以 app/core 的响应为准；
 * mock 模式下后端的 error.message 会被原样 toast 出来，不吞、不改写成"安装成功"。 */

import { extOps } from '../api.js';
import { icon } from '../icons.js';
import {
  esc, toast, confirmDialog, openModal, fmtTime, skeletonRows,
  emptyState, errorBox, withLoading, debounce, createViewGuard
} from '../ui.js';

const SOURCE = {
  upload: { t: '本地上传', cls: 'tag--plain' },
  crx: { t: 'CRX 包', cls: 'tag--plain' },
  webstore: { t: 'Web Store', cls: 'tag--ink' },
  builtin: { t: '内核自带', cls: 'tag--accent' }
};

/* 32 位扩展 ID：a–p 之间的 32 个小写字母（Chromium 的扩展 ID 就是这套字母表）。 */
const STORE_ID_RE = /^[a-p]{32}$/;

function fmtBytes(n) {
  const v = Number(n);
  if (!Number.isFinite(v) || v <= 0) return '—';
  if (v < 1024) return v + ' B';
  if (v < 1024 * 1024) return (v / 1024).toFixed(0) + ' KB';
  return (v / 1024 / 1024).toFixed(1) + ' MB';
}

/* iconUrl 可能是 data URI（mock 与真实后端都允许），也可能是空串。
   空的时候退回"首字母占位方块"，不用外部图片、也不发额外请求。 */
function iconCell(x) {
  if (x.iconUrl) {
    return `<img class="ext-ico" src="${esc(x.iconUrl)}" alt="" width="24" height="24" loading="lazy">`;
  }
  const letter = String(x.name || '?').trim().charAt(0).toUpperCase() || '?';
  return `<span class="ext-ico ext-ico--blank" aria-hidden="true">${esc(letter)}</span>`;
}

export async function renderExtensions(root) {
  const isCurrent = createViewGuard(root, '#x-body');
  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">扩展市场</h1>
          <p class="view__sub">扩展按环境隔离安装：同一个包可以在 A 环境启用、在 B 环境停用，互不影响加载。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="x-store">${icon('globe', 16)}<span>从 Web Store 安装</span></button>
          <button class="btn btn--primary" type="button" id="x-upload">${icon('upload', 16)}<span>上传扩展</span></button>
          <input class="sr-only" type="file" id="x-file" accept=".zip,.crx" aria-hidden="true" tabindex="-1">
        </div>
      </div>
      <div id="x-toolbar"></div>
      <div id="x-body"></div>
    </div>`;

  const state = { q: '', source: 'all', rows: [], loading: true, error: null, busyId: '' };

  const body = root.querySelector('#x-body');
  const toolbarHost = root.querySelector('#x-toolbar');

  function drawSkeleton() {
    body.innerHTML = `<div class="panel panel__body--flush" aria-busy="true" aria-label="正在加载扩展列表">${skeletonRows(6, 7)}</div>`;
  }

  function drawError(e) {
    body.innerHTML = '';
    body.appendChild(errorBox({
      title: '扩展列表加载失败',
      desc: '本机 OpenAPI 服务没有响应，且离线数据同样不可读。',
      code: String(e && e.message ? e.message : e).slice(0, 100),
      actionLabel: '重试',
      onAction: load
    }));
  }

  function visible() {
    const q = state.q.trim().toLowerCase();
    return state.rows.filter((x) => {
      if (state.source !== 'all' && x.source !== state.source) return false;
      if (!q) return true;
      return (String(x.name) + ' ' + String(x.description) + ' ' + String(x.id)).toLowerCase().includes(q);
    });
  }

  function drawToolbar() {
    const el = document.createElement('div');
    el.className = 'toolbar';
    el.innerHTML = `
      <div class="search">
        ${icon('search', 16)}
        <input type="search" id="x-q" placeholder="搜索扩展名称、说明或扩展 ID" aria-label="搜索扩展" autocomplete="off" value="${esc(state.q)}">
        <span class="search__hint">/</span>
      </div>
      <div class="select-wrap">
        ${icon('chevron-down', 16)}
        <select id="x-source" aria-label="按来源筛选">
          <option value="all"${state.source === 'all' ? ' selected' : ''}>全部来源</option>
          <option value="upload"${state.source === 'upload' ? ' selected' : ''}>本地上传</option>
          <option value="crx"${state.source === 'crx' ? ' selected' : ''}>CRX 包</option>
          <option value="webstore"${state.source === 'webstore' ? ' selected' : ''}>Web Store</option>
          <option value="builtin"${state.source === 'builtin' ? ' selected' : ''}>内核自带</option>
        </select>
      </div>
      <span class="toolbar__spacer"></span>
      <span class="mono muted" id="x-count" aria-live="polite">—</span>`;

    const input = el.querySelector('#x-q');
    input.addEventListener('input', debounce(() => {
      state.q = input.value;
      drawBody();
    }, 160));
    el.querySelector('#x-source').addEventListener('change', (ev) => {
      state.source = ev.currentTarget.value;
      drawBody();
    });
    toolbarHost.replaceChildren(el);
    return el;
  }

  function drawBody() {
    if (!toolbarHost.firstChild) drawToolbar();
    const count = root.querySelector('#x-count');
    const rows = visible();
    if (count) count.textContent = `${rows.length} / ${state.rows.length} 个扩展`;

    if (!state.rows.length) {
      body.innerHTML = '';
      body.appendChild(emptyState({
        iconName: 'puzzle', num: '00', title: '还没有安装扩展',
        desc: '上传一个 zip / crx 包，或粘贴 Chrome Web Store 的 32 位扩展 ID 从商店拉取。',
        actionLabel: '上传扩展',
        onAction: () => root.querySelector('#x-file').click()
      }));
      return;
    }
    if (!rows.length) {
      body.innerHTML = '';
      body.appendChild(emptyState({
        iconName: 'search', title: '没有匹配的扩展',
        desc: `当前搜索与来源筛选下没有结果。清空条件可以看到全部 ${state.rows.length} 个扩展。`,
        actionLabel: '清空筛选',
        onAction: () => {
          state.q = ''; state.source = 'all';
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
        <span class="panel__title">已安装扩展</span>
        <span class="panel__note">${state.rows.filter((x) => x.enabled).length} 个启用 / ${state.rows.length} 个</span>
        <span class="grow"></span>
        <span class="tag tag--plain">extensions/</span>
      </div>
      <div class="table-wrap">
        <table class="table">
          <thead><tr>
            <th class="ext-c-ico" aria-label="图标"></th>
            <th class="c-name">名称</th>
            <th>版本</th>
            <th class="c-hide-sm">来源</th>
            <th class="num c-hide-md">大小</th>
            <th class="c-hide-md">安装时间</th>
            <th class="ext-c-switch">启用</th>
            <th class="c-actions">操作</th>
          </tr></thead>
          <tbody>
            ${rows.map((x) => `
              <tr data-xid="${esc(x.id)}" data-busy="${state.busyId === x.id ? '1' : '0'}">
                <td class="ext-c-ico">${iconCell(x)}</td>
                <td class="c-name">
                  <span class="cell-name">
                    <span class="cell-name__t">${esc(x.name)}</span>
                    <span class="cell-name__r mono">${esc(x.id)}</span>
                    <span class="cell-sub trunc" style="max-width:46ch">${esc(x.description || '无说明')}</span>
                  </span>
                </td>
                <td class="mono">${esc(x.version || '—')}</td>
                <td class="c-hide-sm">
                  <span class="tag ${(SOURCE[x.source] || SOURCE.upload).cls}">${esc((SOURCE[x.source] || SOURCE.upload).t)}</span>
                  <span class="cell-sub mono" style="display:block">MV${esc(x.manifestVersion || '?')}</span>
                </td>
                <td class="num mono muted c-hide-md">${esc(fmtBytes(x.sizeBytes))}</td>
                <td class="mono muted c-hide-md">${esc(fmtTime(x.createdAt))}</td>
                <td class="ext-c-switch">
                  <label class="switch">
                    <input type="checkbox" data-xact="toggle" data-xid="${esc(x.id)}" ${x.enabled ? 'checked' : ''}
                      aria-label="${esc(x.name)} 启用开关">
                  </label>
                </td>
                <td class="c-actions">
                  <span class="row-actions">
                    <button class="icon-btn icon-btn--sm" type="button" data-xact="bind" data-xid="${esc(x.id)}" aria-label="把 ${esc(x.name)} 绑定到环境" title="绑定到环境">${icon('link', 16)}</button>
                    <button class="icon-btn icon-btn--sm" type="button" data-xact="detail" data-xid="${esc(x.id)}" aria-label="查看 ${esc(x.name)} 的详情">${icon('info', 16)}</button>
                    <button class="icon-btn icon-btn--sm" type="button" data-xact="del" data-xid="${esc(x.id)}" aria-label="删除 ${esc(x.name)}">${icon('trash', 16)}</button>
                  </span>
                </td>
              </tr>`).join('')}
          </tbody>
        </table>
      </div>`;
    body.innerHTML = '';
    body.appendChild(panel);

    panel.addEventListener('change', (e) => {
      const box = e.target.closest('[data-xact="toggle"]');
      if (box) toggleEnabled(box.dataset.xid, box.checked, box);
    });
    panel.addEventListener('click', (e) => {
      const b = e.target.closest('[data-xact]');
      if (!b || b.tagName === 'INPUT') return;
      const x = state.rows.find((r) => r.id === b.dataset.xid);
      if (!x) return;
      if (b.dataset.xact === 'detail') openDetail(x);
      if (b.dataset.xact === 'del') askDelete(x);
      if (b.dataset.xact === 'bind') openBind(x);
    });
  }

  /* 开关：先改本地（勾选框已经是新态），失败就回滚勾选并 toast。
     不做"乐观写在 rows 里再整体重绘"——重绘会把用户手里的焦点弄丢。 */
  async function toggleEnabled(id, next, box) {
    const i = state.rows.findIndex((r) => r.id === id);
    if (i < 0) return;
    const prev = state.rows[i].enabled;
    box.disabled = true;
    try {
      const x = await extOps.update(id, { enabled: next });
      state.rows[i] = Object.assign({}, state.rows[i], x || {}, { enabled: next });
      toast(next ? '扩展已启用' : '扩展已停用', { desc: state.rows[i].name, type: 'ok', ms: 2600 });
    } catch (err) {
      box.checked = prev;
      toast('切换开关失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
    } finally {
      box.disabled = false;
    }
  }

  function askDelete(x) {
    confirmDialog({
      title: '删除扩展',
      desc: `将从本机删除 <b>${esc(x.name)}</b>（${esc(x.version || '—')}）并清理它的 profile 目录。已经加载它的环境下次启动才会生效。`,
      okLabel: '删除', danger: true
    }).then(async (ok) => {
      if (!ok) return;
      try {
        await extOps.remove(x.id);
        state.rows = state.rows.filter((r) => r.id !== x.id);
        drawBody();
        toast('扩展已删除', { desc: x.name, type: 'ok' });
      } catch (err) {
        toast('删除失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
      }
    });
  }

  function openDetail(x) {
    openModal({
      title: x.name,
      sub: `${SOURCE[x.source] ? SOURCE[x.source].t : x.source} · v${x.version || '—'}`,
      size: 'md',
      body: `
        <div class="row row--tight mb4">
          ${iconCell(x)}
          <span class="mono muted" style="font-size:var(--text-micro)">${esc(x.id)}</span>
        </div>
        <p class="muted" style="font-size:var(--text-small);line-height:1.6;max-width:68ch">${esc(x.description || '这个扩展没有填写说明。')}</p>
        <dl class="kv mt4">
          <dt>Manifest</dt><dd>version ${esc(x.manifestVersion || '—')}</dd>
          <dt>大小</dt><dd>${esc(fmtBytes(x.sizeBytes))}</dd>
          <dt>安装时间</dt><dd>${esc(fmtTime(x.createdAt))}</dd>
          <dt>当前状态</dt><dd>${x.enabled ? '已启用' : '已停用'}</dd>
          <dt>磁盘路径</dt><dd>${esc(x.path || '—')}</dd>
          <dt>来源地址</dt><dd>${x.sourceUrl ? `<a class="ext-link" href="${esc(x.sourceUrl)}" target="_blank" rel="noopener noreferrer">${esc(x.sourceUrl)}</a>` : '—'}</dd>
        </dl>`,
      foot: `<button class="btn" type="button" data-close>关闭</button>`
    });
  }

  /* ── 绑定到环境 ──
   *
   * 反方向入口：window-form 里是「给环境挑插件」，这里是「给插件挑环境」。
   * 后端 POST /extensions/{id}/bind|unbind 一直有，但之前只有前者，
   * 于是扩展页看不出这个包被哪个环境用着 —— 空壳审计的 9 条之一。
   *
   * 绑定写的是 window.pluginId 数组，生效点是下一次 open 的 --load-extension。 */
  function openBind(x) {
    import('../api.js').then(async ({ api }) => {
      let wins = [];
      try {
        const d = await api.listWindows();
        wins = Array.isArray(d) ? d : (d.items || []);
      } catch (err) {
        toast('读取环境列表失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
        return;
      }
      // 已绑定 = pluginId 里含这个扩展 id；两者都是字符串数组，直接查。
      const bound = wins.filter((w) => Array.isArray(w.pluginId) && w.pluginId.includes(x.id));
      openModal({
        title: `绑定「${x.name}」`,
        sub: '勾选的环境会在下次启动内核时通过 --load-extension 加载这个包。取消勾选即解绑。',
        size: 'md',
        body: wins.length
          ? `<div class="stack" id="b-list" style="max-height:44vh;overflow:auto">
              ${wins.map((w) => `<label class="row row--tight" style="padding:var(--s2) 0;border-bottom:1px solid var(--hair)">
                <input class="chk" type="checkbox" data-wid="${esc(w.id)}" ${bound.some((b) => b.id === w.id) ? 'checked' : ''}>
                <span class="grow trunc">${esc(w.name)}</span>
                <span class="mono muted" style="font-size:var(--text-micro)">${esc(w.osType || '')} · ${esc(w.id)}</span>
              </label>`).join('')}
            </div>`
          : `<p class="muted">还没有环境。先到「窗口管理」建一个。</p>`,
        foot: `<button class="btn" type="button" data-close>取消</button>
               <button class="btn btn--primary" type="button" data-save ${wins.length ? '' : 'disabled'}>保存</button>`,
        onMount: ({ root: r, close }) => {
          r.querySelector('[data-save]').addEventListener('click', async (ev) => {
            const btn = ev.currentTarget;
            await withLoading(btn, async () => {
              const boxes = Array.from(r.querySelectorAll('[data-wid]'));
              let boundN = 0, unboundN = 0;
              const problems = [];
              for (const box of boxes) {
                const wid = box.dataset.wid;
                const wasBound = bound.some((b) => b.id === wid);
                if (box.checked && !wasBound) {
                  try { await extOps.bind(x.id, wid); boundN += 1; } catch (e) { problems.push(`${wid}: ${e.message || e}`); }
                } else if (!box.checked && wasBound) {
                  try { await extOps.unbind(x.id, wid); unboundN += 1; } catch (e) { problems.push(`${wid}: ${e.message || e}`); }
                }
              }
              if (problems.length) {
                toast('部分绑定未生效', { desc: problems.slice(0, 3).join('；'), type: 'error', ms: 7000 });
              } else {
                toast('绑定已更新', { desc: `新增 ${boundN} 个，解绑 ${unboundN} 个`, type: 'ok' });
                close();
              }
            })();
          });
        }
      });
    });
  }

  /* ── 上传：input[type=file] 的 change 只触发一次，处理完必须把 value 清掉，
        否则连续上传同一个文件不会再触发。 ── */
  const fileInput = root.querySelector('#x-file');
  fileInput.addEventListener('change', async () => {
    const file = fileInput.files && fileInput.files[0];
    fileInput.value = '';
    if (!file) return;
    if (!/\.(zip|crx)$/i.test(file.name)) {
      toast('文件格式不支持', { desc: '只接受 .zip 或 .crx', type: 'error' });
      return;
    }
    const btn = root.querySelector('#x-upload');
    await withLoading(btn, async () => {
      try {
        const r = await extOps.upload(file);
        const ext = r && r.extension;
        toast('扩展已上传', { desc: ext ? `${ext.name} · ${fmtBytes(ext.sizeBytes)}` : file.name, type: 'ok' });
        state.q = ''; state.source = 'all';
        toolbarHost.replaceChildren();
        await load();
      } catch (err) {
        /* 后端 error.message 原样回显：包损坏、manifest 缺失、版本重复都靠这句话定位 */
        toast('上传失败', { desc: String(err && err.message ? err.message : err), type: 'error', ms: 7000 });
      }
    })();
  });

  root.querySelector('#x-upload').addEventListener('click', () => fileInput.click());

  /* ── Web Store 安装 ── */
  root.querySelector('#x-store').addEventListener('click', () => {
    openModal({
      title: '从 Chrome Web Store 安装',
      sub: '粘贴扩展详情页 URL 里的 32 位 ID，由本机服务代下载并解包',
      size: 'sm',
      body: `
        <div class="field">
          <label class="field__label" for="x-sid">扩展 ID <span class="req">*</span></label>
          <input class="input input--mono" id="x-sid" maxlength="32" spellcheck="false" autocomplete="off"
            placeholder="cjpalhdlnbpafiamejdnhcphjbkeiagm" aria-describedby="x-sid-desc">
          <div class="field__desc" id="x-sid-desc">
            32 位，只用 a–p 的小写字母，例如 <code>cjpalhdlnbpafiamejdnhcphjbkeiagm</code>（uBlock Origin）。
          </div>
          <div class="field__err" id="x-sid-err" hidden></div>
        </div>
        <div class="mt4" id="x-store-state" aria-live="polite"></div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go>安装</button>`,
      onMount: ({ root: r, close }) => {
        const input = r.querySelector('#x-sid');
        const errLine = r.querySelector('#x-sid-err');
        const lineState = r.querySelector('#x-store-state');
        const go = r.querySelector('[data-go]');

        const setErr = (msg) => {
          if (!msg) {
            errLine.hidden = true;
            input.classList.remove('input--err');
            input.removeAttribute('aria-invalid');
            return;
          }
          errLine.hidden = false;
          errLine.textContent = msg;
          input.classList.add('input--err');
          input.setAttribute('aria-invalid', 'true');
        };

        input.addEventListener('input', () => {
          const v = input.value.trim();
          if (!v) { setErr(''); go.disabled = true; return; }
          if (!STORE_ID_RE.test(v)) {
            setErr(`格式不对：需要 32 位 a–p 小写字母，当前 ${v.length} 位。`);
            go.disabled = true;
            return;
          }
          setErr('');
          go.disabled = false;
        });

        go.disabled = true;
        go.addEventListener('click', async () => {
          const id = input.value.trim();
          if (!STORE_ID_RE.test(id)) { setErr('格式不对：需要 32 位 a–p 小写字母。'); return; }
          go.disabled = true;
          go.setAttribute('aria-busy', 'true');
          go.innerHTML = '<span class="btn__spinner"></span><span>下载中…</span>';
          lineState.innerHTML = `<span class="status-cell"><span class="btn__spinner" style="color:var(--muted)"></span>
            <span class="status-cell__t">正在从 Web Store 下载 cj…${esc(id.slice(-6))}</span></span>`;
          try {
            const d = await extOps.installFromWebstore(id);
            const ext = d && (d.extension || d);
            close();
            toast('扩展已安装', {
              desc: [ext && ext.name, ext && ext.version ? 'v' + ext.version : '', d && d.httpStatus ? 'HTTP ' + d.httpStatus : '']
                .filter(Boolean).join(' · ') || id,
              type: 'ok'
            });
            state.q = ''; state.source = 'all';
            toolbarHost.replaceChildren();
            await load();
          } catch (err) {
            go.disabled = false;
            go.removeAttribute('aria-busy');
            go.innerHTML = '重试安装';
            lineState.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
              <div class="grow"><div class="errorbox__title">安装失败</div>
              <div class="errorbox__desc">${esc(String(err && err.message ? err.message : err))}</div></div></div>`;
            /* 后端 error.message 原样 toast：403/找不到 ID/网络被墙的原文对定位有用 */
            toast('Web Store 安装失败', { desc: String(err && err.message ? err.message : err), type: 'error', ms: 7000 });
          }
        });
      }
    });
  });

  async function load() {
    if (!isCurrent()) return;
    state.loading = true;
    drawSkeleton();
    try {
      const d = await extOps.list({ q: state.q, source: state.source === 'all' ? '' : state.source });
      if (!isCurrent()) return;
      state.rows = (d && d.items) || [];
      state.error = null;
      state.loading = false;
      drawToolbar();
      drawBody();
    } catch (e) {
      if (!isCurrent()) return;
      state.loading = false;
      state.error = e;
      drawToolbar();
      drawError(e);
    }
  }

  drawToolbar();
  await load();
}
