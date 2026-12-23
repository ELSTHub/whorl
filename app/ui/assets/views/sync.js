/* views/sync.js — 视图 5：多窗口同步（1 主 N 从 + 一键排列）。 */

import { api } from '../api.js';
import { icon } from '../icons.js';
import { esc, toast, statusText, createViewGuard, formatApiError } from '../ui.js';

/* gridPreview —— 与 Go 侧 /windows/arrange 同一套网格公式的纯函数版本。
 *
 * 抽出来的理由：预览格子里写死的 "960×540" 永远对不上真实重排结果，用户看到的
 * 是"4 列"实际拿到的是"w=460"。这里按后端公式算，预览标签直接显示算出来的 w×h。
 *
 *   w = floor((screenW - gap*(cols+1)) / cols)
 *   x = gap + column * (w + gap)
 *   h = floor((screenH - gap*(rows+1)) / rows)
 *   y = gap + row * (h + gap)
 *
 * rows = max(1, ceil(n/cols))，列数/间距按后端的 clamp 收敛（列 1..12，间距 >=0）。
 * 无副作用、不读 DOM —— 便于在调试器里单独验算。
 */
export function gridPreview(n, columns, gap, screenW, screenH) {
  const count = Math.max(0, Math.round(Number(n) || 0));
  const cols = Math.max(1, Math.min(12, Math.round(Number(columns) || 1)));
  const g = Math.max(0, Math.round(Number(gap) || 0));
  const sw = Number(screenW) > 0 ? Math.round(Number(screenW)) : 1920;
  const sh = Number(screenH) > 0 ? Math.round(Number(screenH)) : 1080;
  const rows = Math.max(1, Math.ceil(count / cols));
  const w = Math.floor((sw - g * (cols + 1)) / cols);
  const h = Math.floor((sh - g * (rows + 1)) / rows);
  const cells = Array.from({ length: count }, (_, i) => {
    const column = i % cols;
    const row = Math.floor(i / cols);
    return {
      column, row,
      left: g + column * (w + g),
      top: g + row * (h + g),
      width: w, height: h
    };
  });
  return { n: count, columns: cols, rows, gap: g, screenW: sw, screenH: sh, width: w, height: h, cells };
}

/* 取当前屏幕尺寸；拿不到（无 window.screen / 0 值）回落 1920×1080。 */
function screenSize() {
  const s = typeof window !== 'undefined' && window.screen ? window.screen : null;
  const w = s && Number(s.width) > 0 ? Math.round(s.width) : 0;
  const h = s && Number(s.height) > 0 ? Math.round(s.height) : 0;
  return { width: w || 1920, height: h || 1080 };
}

export async function renderSync(root) {
  const isCurrent = createViewGuard(root);
  const [st, windows, status] = await Promise.all([
    api.syncState(),
    api.listWindows(),
    api.getSyncStatus().catch(() => null)
  ]);
  if (!isCurrent()) return;
  // 运行时状态以后端 /sync/status 为准（Web 模式与桌面壳同一入口）。
  const state = status && typeof status === 'object'
    ? Object.assign({}, st, {
      running: Boolean(status.running),
      masterId: status.masterId || st.masterId,
      slaveIds: Array.isArray(status.slaveIds) && (status.running || status.masterId) ? status.slaveIds : st.slaveIds
    })
    : st;
  const running = windows.filter((w) => w.status === 'running');
  const candidates = windows.length ? windows : [];

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">多窗口同步</h1>
          <p class="view__sub">主窗口的点击、滚动、键盘输入会按比例广播到所有从窗口，用于同平台多账号同时操作。</p>
        </div>
        <div class="view__actions">
          <button class="btn btn--primary" type="button" id="s-toggle">
            ${icon(state.running ? 'square' : 'play', 16)}<span>${state.running ? '停止同步' : '启动同步'}</span>
          </button>
        </div>
      </div>

      <div class="panel">
        <div class="panel__head">
          <span class="panel__title">同步拓扑</span>
          <span class="panel__note">1 主 ${state.slaveIds.length} 从 · ${state.running ? '主 · 进行中' : '未启动'}</span>
          <span class="grow"></span>
          <span class="tag tag--plain">${esc(state.running ? 'live' : 'idle')}</span>
        </div>
        <div class="panel__body panel__body--flush">
          <div class="syncmap" id="s-map"></div>
        </div>
      </div>

      <div class="section-title"><span class="section-title__n">02</span><span>角色分配</span></div>
      <div class="panel">
        <div class="panel__body">
          <div class="fieldset__grid">
            <div class="field">
              <label class="field__label" for="s-master">主窗口</label>
              <div class="select-wrap" style="width:100%">
                <select id="s-master" style="width:100%">
                  ${candidates.map((w) => `<option value="${w.id}" ${w.id === state.masterId ? 'selected' : ''}>${esc(w.name)} · ${esc(statusText[w.status])}</option>`).join('')}
                </select>
              </div>
              <div class="field__desc">只有运行中的窗口可以当主窗口；从窗口必须与主窗口同分辨率。</div>
            </div>
            <div class="field">
              <span class="field__label">从窗口（可多选）</span>
              <div class="switch-grid" id="s-slaves">
                ${candidates.filter((w) => w.id !== state.masterId).map((w) => `
                  <label class="switch-row">
                    <input class="chk" type="checkbox" value="${w.id}" ${state.slaveIds.includes(w.id) ? 'checked' : ''}>
                    <span class="switch-row__text">
                      <span class="switch__t">${esc(w.name)}</span>
                      <span class="switch-row__d">${esc(w.osVersion)} · ${esc(statusText[w.status])}</span>
                    </span>
                  </label>`).join('')}
              </div>
            </div>
          </div>
        </div>
      </div>

      <div class="section-title"><span class="section-title__n">03</span><span>一键排列</span></div>
      <div class="panel">
        <div class="panel__body">
          <div class="row" style="align-items:flex-end;gap:var(--s4)">
            <div class="field" style="width:140px">
              <label class="field__label" for="s-cols">列数</label>
              <input class="input input--mono" id="s-cols" type="number" value="${state.columns}" min="1" max="6">
            </div>
            <div class="field" style="width:140px">
              <label class="field__label" for="s-gap">间距 (px)</label>
              <input class="input input--mono" id="s-gap" type="number" value="${state.gap}" min="0" max="48" step="4">
            </div>
            <button class="btn" type="button" id="s-arrange">${icon('columns-3', 16)}<span>应用到全部窗口</span></button>
            <button class="btn btn--ghost" type="button" id="s-reset">恢复平铺</button>
          </div>
          <div class="mt4">
            <div class="row mb2" style="justify-content:space-between">
              <span class="mono muted" id="s-summary">排列预览</span>
              <span class="help" id="s-preview-note">按屏幕尺寸计算，间距会从每列宽度里扣除</span>
            </div>
            <div class="preview" id="s-preview"></div>
          </div>
        </div>
      </div>
    </div>`;

  function drawMap() {
    const master = windows.find((w) => w.id === state.masterId);
    const slaves = windows.filter((w) => state.slaveIds.includes(w.id));
    root.querySelector('#s-map').innerHTML = `
      <div class="nodebox nodebox--master">
        <span class="nodebox__k">主窗口</span>
        <span class="nodebox__v">${esc(master ? master.name : '未选择')}</span>
        <span class="nodebox__m">${master ? esc(master.proxy ? master.proxy.exitIp : '直连') : '—'} · ${state.running ? '进行中' : '待启动'}</span>
      </div>
      <span class="chain__arrow">${icon('arrow-right', 16)}</span>
      <div class="syncmap__fan">
        ${slaves.length ? slaves.map((w) => `
          <div class="syncmap__link">
            <span class="syncmap__line ${state.running ? 'syncmap__line--live' : ''}"></span>
            ${icon('chevron-right', 16)}
            <span class="nodebox" style="min-width:0;flex:1">
              <span class="nodebox__k">从窗口</span>
              <span class="nodebox__v">${esc(w.name)}</span>
              <span class="nodebox__m">${esc(w.proxy ? w.proxy.exitIp : '直连')} · ${esc(statusText[w.status])}</span>
            </span>
          </div>`).join('') : '<p class="muted" style="font-size:var(--text-small)">还没有选择从窗口，勾选上方列表里的任意环境。</p>'}
      </div>`;
  }

  /* 读列数/间距的单一入口：输入框空（或全是空白）时回落到 state 里的上一次值，
     清空输入框不该突然变成 1 列 / 0 间距；再按后端同样的范围收敛。 */
  function numOr(el, fallback) {
    const s = el && el.value !== undefined && el.value !== null ? String(el.value).trim() : '';
    if (s === '') return fallback;
    const v = Number(s);
    return Number.isFinite(v) ? v : fallback;
  }
  function readCols() {
    return Math.max(1, Math.min(12, Math.round(numOr(root.querySelector('#s-cols'), state.columns) || 1)));
  }
  function readGap() {
    const v = Math.round(numOr(root.querySelector('#s-gap'), state.gap));
    return Math.max(0, Number.isFinite(v) ? v : 0);
  }

  /* 预览 n 用运行中窗口数（/windows/arrange 只排 running 的）；一个都没跑时回落
     候选窗口数，并在标题上标"未运行"——否则用户会以为 12 个窗口都排好了。 */
  function previewModel() {
    const cols = readCols();
    const gap = readGap();
    const live = running.length;
    const n = live || candidates.length;
    const scr = screenSize();
    const m = gridPreview(n, cols, gap, scr.width, scr.height);
    m.live = live;
    m.estimated = live === 0;
    return m;
  }

  function drawPreview() {
    const m = previewModel();
    const prev = root.querySelector('#s-preview');
    const sum = root.querySelector('#s-summary');
    const note = root.querySelector('#s-preview-note');
    if (sum) {
      sum.textContent = m.n === 0
        ? '排列预览 · 暂无环境'
        : `排列预览${m.estimated ? '（未运行）' : ''} · ${m.n} 窗 / ${m.columns}列 × ${m.rows}行 · 单元 ${m.width}×${m.height}`;
    }
    if (note) {
      note.textContent = m.n === 0
        ? '还没有可排列的窗口，先创建环境'
        : m.estimated
          ? `按屏幕 ${m.screenW}×${m.screenH} 计算；当前没有运行中的窗口，这里按候选窗口数预览`
          : `按屏幕 ${m.screenW}×${m.screenH} 计算，间距 ${m.gap}px 会从每列宽度里扣除`;
    }
    prev.style.gridTemplateColumns = `repeat(${m.columns}, 1fr)`;
    prev.style.gap = m.gap + 'px';
    // 空位补齐到整行，保持网格形状与真实排列一致
    const blanks = m.rows * m.columns - m.n;
    const cells = m.cells.map((c, i) => {
      const first = i === 0;
      return `<div class="preview__win ${first ? 'preview__win--master' : ''}" title="第 ${c.row + 1} 行第 ${c.column + 1} 列 · ${c.left},${c.top}">${first ? '主' : '从'} ${i + 1}<br><span style="opacity:.6">${c.width}×${c.height}</span></div>`;
    }).join('');
    prev.innerHTML = cells + Array.from({ length: Math.max(0, blanks) }, () => '<div class="preview__win" style="opacity:.25">空位</div>').join('');
  }

  drawMap();
  drawPreview();

  root.querySelector('#s-master').addEventListener('change', (e) => {
    state.masterId = e.target.value;
    state.slaveIds = state.slaveIds.filter((id) => id !== state.masterId);
    drawMap(); drawPreview();
    syncMute();
  });

  function syncMute() {
    const host = root.querySelector('#s-slaves');
    host.innerHTML = candidates.filter((w) => w.id !== state.masterId).map((w) => `
      <label class="switch-row">
        <input class="chk" type="checkbox" value="${w.id}" ${state.slaveIds.includes(w.id) ? 'checked' : ''}>
        <span class="switch-row__text">
          <span class="switch__t">${esc(w.name)}</span>
          <span class="switch-row__d">${esc(w.osVersion)} · ${esc(statusText[w.status])}</span>
        </span>
      </label>`).join('');
  }

  root.querySelector('#s-slaves').addEventListener('change', (e) => {
    const id = e.target.value;
    if (!id) return;
    if (e.target.checked) {
      if (!state.slaveIds.includes(id)) state.slaveIds.push(id);
    } else {
      state.slaveIds = state.slaveIds.filter((x) => x !== id);
    }
    state.slaveIds = state.slaveIds.filter((x) => x !== state.masterId);
    drawMap(); drawPreview();
  });

  root.querySelector('#s-cols').addEventListener('input', drawPreview);
  root.querySelector('#s-gap').addEventListener('input', drawPreview);
  root.querySelector('#s-cols').addEventListener('change', drawPreview);
  root.querySelector('#s-gap').addEventListener('change', drawPreview);

  root.querySelector('#s-arrange').addEventListener('click', async (e) => {
    const btn = e.currentTarget;
    const label = btn.innerHTML;
    btn.disabled = true;
    btn.setAttribute('aria-busy', 'true');
    btn.innerHTML = '<span class="btn__spinner"></span><span>排列中</span>';
    const columns = readCols();
    const gap = readGap();
    state.columns = columns;
    state.gap = gap;
    const scr = screenSize();
    try {
      // 先落偏好，再让后端按真实网格重排（/windows/arrange 只动 running 的窗口）
      await api.saveSyncState(state);
      const res = await api.arrangeWindows({ columns, gap, display: { width: scr.width, height: scr.height } });
      const count = Number(res && res.count) || 0;
      const applied = (res && Array.isArray(res.applied)) ? res.applied : [];
      const failed = applied.filter((a) => a.error);
      const rows = (res && res.rows) || Math.max(1, Math.ceil(count / columns));
      const realCols = (res && res.columns) || columns;
      const realGap = (res && res.gap) !== undefined ? res.gap : gap;
      if (count > 0) {
        let desc = `${count} 个窗口 · ${realCols} 列 × ${rows} 行 · 间距 ${realGap}px`;
        if (failed.length) desc += ` · ${failed.length} 个失败`;
        toast('排列已应用', { desc, type: 'ok' });
      } else {
        toast('没有运行中的窗口', {
          desc: '先启动至少一个内核，排列只作用于正在运行的窗口',
          type: 'error'
        });
      }
      // 按后端回的真实网格重画预览，保证"看到的"和"排出来的"一致
      drawPreview();
    } catch (err) {
      if (isCurrent()) toast('排列失败', { desc: formatApiError(err), type: 'error' });
    } finally {
      if (btn.isConnected) {
        btn.disabled = false;
        btn.removeAttribute('aria-busy');
        btn.innerHTML = label;
      }
    }
  });

  root.querySelector('#s-reset').addEventListener('click', () => {
    root.querySelector('#s-cols').value = '1';
    root.querySelector('#s-gap').value = '0';
    drawPreview();
    toast('已恢复平铺预览', { type: 'ok' });
  });

  const toggle = root.querySelector('#s-toggle');
  toggle.addEventListener('click', async () => {
    if (!state.running && !state.slaveIds.length) {
      toast('至少选择一个从窗口', { desc: '同步需要一个主窗口和 1 个以上从窗口', type: 'error' });
      return;
    }
    const nextRunning = !state.running;
    try {
      // 直调 whorl-server 的 /sync/start | /sync/stop：Web 模式与桌面壳走同一套后端控制器。
      const res = nextRunning
        ? await api.startSync(state.masterId, state.slaveIds, {})
        : await api.stopSync();
      state.running = Boolean(res && typeof res.running === 'boolean' ? res.running : nextRunning);
      await api.saveSyncState(state);
      if (!isCurrent()) return;
      const slaveCount = Array.isArray(res && res.slaveIds) ? res.slaveIds.length : state.slaveIds.length;
      toggle.innerHTML = state.running
        ? `${icon('square', 16)}<span>停止同步</span>`
        : `${icon('play', 16)}<span>启动同步</span>`;
      root.querySelector('.panel__note').textContent = `1 主 ${slaveCount} 从 · ${state.running ? '主 · 进行中' : '未启动'}`;
      drawMap();
      toast(state.running ? '同步已启动' : '同步已停止', {
        desc: state.running
          ? `${slaveCount} 个从窗口正在跟随主窗口输入`
          : '各窗口恢复独立操作',
        type: 'ok'
      });
    } catch (err) {
      if (isCurrent()) toast('同步操作失败', { desc: formatApiError(err), type: 'error' });
    }
  });
}
