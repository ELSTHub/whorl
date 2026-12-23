/* views/updates.js — 视图：「版本更新」（#25 的本地等价物）。
 *
 * 原版从 api.whorl.invalid 拉客户端/内核/插件更新。单机版把结论换成
 * 「本机文件能证明的事实」：<home>/kernel/ 下已装的版本、编译期版本常量、
 * <home>/client-versions.json 与 extension-versions.json 两份本地清单。
 *
 * 诚信约定（上一轮"假进度条"的教训）：
 *   - 不画任何百分比、不设动画进度条；
 *   - 「有更新」完全由后端 updateReady 决定，按钮 disabled 时写明为什么不亮；
 *   - 「检查更新」按钮真调 **POST /updates/check**（重新扫盘），不是本地重绘；
 *     首次渲染走 GET /updates（读现状）。两个动作共用同一个后端处理函数，
 *     分开是为了在日志里能分辨"谁触发的扫描"。
 */

import { api, state } from '../api.js';
import { icon } from '../icons.js';
import { esc, toast, skeletonRows, createViewGuard } from '../ui.js';

const COMP_TEXT = {
  client: { t: '客户端', d: '当前运行的 whorl 二进制' },
  kernel: { t: '内核', d: 'Chromium 内核（指纹能力的实际执行者）' },
  extension: { t: '注入扩展', d: 'MV3 content script（主注入机制）' }
};

function fmtTime(ms) {
  if (!ms) return '—';
  const d = new Date(Number(ms));
  if (Number.isNaN(d.getTime())) return '—';
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}:${String(d.getSeconds()).padStart(2, '0')}`;
}

export async function renderUpdates(root) {
  const isCurrent = createViewGuard(root, '#u-body');
  let payload = null;
  let busy = false;

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">版本更新</h1>
          <p class="view__sub">本机版不连云端更新服务：结论来自内核目录实际内容与本地清单文件。没有更高版本时显示「已是最新」。</p>
        </div>
        <div class="view__actions">
          <button class="btn btn--primary" type="button" id="u-check">${icon('refresh-cw', 16)}<span>检查更新</span></button>
        </div>
      </div>
      <div id="u-body"><div class="panel panel__body--flush" aria-busy="true">${skeletonRows(3, 5)}</div></div>
      <p class="help mt4" id="u-note">—</p>
    </div>`;

  const body = root.querySelector('#u-body');
  const note = root.querySelector('#u-note');
  const btn = root.querySelector('#u-check');

  /* force=true 时走 POST /updates/check（用户主动点检查），否则 GET /updates。
     两者后端同一处理函数，区别只在语义与日志 —— UI 之前只走 GET，
     于是 POST /updates/check 成了"后端有、UI 没入口"的 9 条之一。 */
  async function load(force) {
    busy = true;
    btn.disabled = true;
    btn.setAttribute('aria-busy', 'true');
    try {
      payload = force ? await api.updatesCheck() : await api.updates();
      if (!isCurrent()) return;
    } catch (e) {
      if (!isCurrent()) return;
      payload = null;
      body.innerHTML = `<div class="errorbox" role="alert">
        ${icon('alert-triangle', 20)}
        <div class="grow"><div class="errorbox__title">更新检查失败</div>
        <div class="errorbox__desc">${esc(String(e.message || e))}</div></div>
        <div class="errorbox__act"><button class="btn btn--sm" type="button" id="u-retry">重试</button></div>
      </div>`;
      const rb = body.querySelector('#u-retry');
      if (rb) rb.addEventListener('click', load);
      busy = false;
      btn.disabled = false;
      btn.removeAttribute('aria-busy');
      return;
    }
    busy = false;
    btn.disabled = false;
    btn.removeAttribute('aria-busy');
    draw();
  }

  function draw() {
    const items = (payload && payload.items) || [];
    const updatable = (payload && payload.updatable) || 0;
    body.innerHTML = `
      <div class="panel panel__body--flush">
        <div class="panel__head">
          <span class="panel__title">三项组件</span>
          <span class="panel__note">${updatable} 项可更新 · 检查于 ${fmtTime(payload && payload.checkedAt)}</span>
          <span class="grow"></span>
          <span class="tag tag--plain">channel: ${esc((payload && payload.channel) || 'local')}</span>
        </div>
        <div class="table-wrap" style="max-height:none">
          <table class="table">
            <thead><tr>
              <th>组件</th><th>当前版本</th><th>可用版本</th>
              <th class="c-hide-md">来源</th><th>状态</th><th class="c-hide-md">说明</th>
            </tr></thead>
            <tbody>
              ${items.map((it) => {
                const meta = COMP_TEXT[it.component] || { t: it.component, d: '' };
                const ready = Boolean(it.updateReady);
                return `
                <tr>
                  <td class="cell-name">
                    <span class="cell-name__t">${esc(meta.t)}</span>
                    <span class="cell-sub">${esc(meta.d)}</span>
                  </td>
                  <td class="mono">${esc(it.current || '—')}</td>
                  <td class="mono">${ready ? esc(it.available) : '<span class="muted">已是最新</span>'}</td>
                  <td class="mono muted c-hide-md">${esc(it.source || '—')}</td>
                  <td>
                    <span class="status-cell ${ready ? 'status-cell--running' : ''}">
                      <span class="dot dot--${ready ? 'running' : 'stopped'}"></span>
                      <span class="status-cell__t">${ready ? (it.downloaded ? '已就绪' : '可更新') : '最新'}</span>
                    </span>
                  </td>
                  <td class="muted c-hide-md" style="max-width:420px;white-space:normal;line-height:1.5">${esc(it.notes || '')}</td>
                </tr>`;
              }).join('')}
            </tbody>
          </table>
        </div>
      </div>`;

    if (state.mockMode === 'on') {
      note.textContent = '当前是离线演示数据（?mock=1）：显示的是三行示例，不代表本机真实版本。';
    } else {
      note.textContent = (payload && payload.note) || '来源：本机文件';
    }
  }

  btn.addEventListener('click', async () => {
    if (busy) return;
    await load(true);
    if (payload) {
      toast(payload.updatable > 0 ? `发现 ${payload.updatable} 项更新` : '已是最新',
        { desc: payload.updatable > 0 ? '详见下表' : '本机文件里没有更高版本', type: 'ok' });
    }
  });

  await load();
}
