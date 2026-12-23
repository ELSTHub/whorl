/* views/rpa.js — 视图 11：RPA 脚本。
 *
 * 左侧脚本列表，右侧详情/编辑器；运行弹窗多选环境，随后对每个 run 轮询
 * GET /runs/{id}/logs?after=n（1s 间隔，最多 120 次，终态即停）。
 *
 * 轮询是这里唯一有"后台状态"的东西，所以规则写死在这：
 *   - 弹窗关闭 / 视图切走 → 立刻停（stopped 标志 + 清 timer）
 *   - 到 120 次还没终态 → 停并给一句"轮询超时"，不假装成功
 *   - 每次失败不中断其它 run，只在这条 run 上标错误
 * 日志按 seq 去重，不整块重绘 DOM——重绘会把用户刚滚动到的位置弹回去。 */

import { rpaOps, api } from '../api.js';
import { icon } from '../icons.js';
import {
  esc, toast, confirmDialog, openModal, openDrawer, fmtTime, skeletonRows,
  emptyState, errorBox, withLoading, debounce, createViewGuard, formatApiError
} from '../ui.js';

const ACTIONS = [
  { v: 'navigate', t: 'navigate · 打开网址', hint: '需要 URL' },
  { v: 'click', t: 'click · 点击', hint: '需要选择器' },
  { v: 'type', t: 'type · 输入', hint: '需要选择器 + 值' },
  { v: 'wait', t: 'wait · 等待', hint: '选择器或毫秒' },
  { v: 'eval', t: 'eval · 执行 JS', hint: '需要表达式' },
  { v: 'screenshot', t: 'screenshot · 截图', hint: '无参数' },
  { v: 'assert', t: 'assert · 断言', hint: '表达式 + 期望值' }
];

const ACTION_TEXT = {
  navigate: '打开', click: '点击', type: '输入', wait: '等待',
  eval: '执行', screenshot: '截图', assert: '断言', cancel: '取消'
};

const RUN_STATUS = {
  pending: { t: '排队中', dot: 'unknown' },
  running: { t: '运行中', dot: 'running' },
  success: { t: '成功', dot: 'running' },
  /* partial 是 onError=continue 下"跑完了但有步骤失败"的终态（ACC-ALL P1）。
     它必须与 success 视觉可分：调用方/用户看见绿点会当成功，而脚本其实挂了半步。 */
  partial: { t: '部分失败', dot: 'partial' },
  failed: { t: '失败', dot: 'error' },
  cancelled: { t: '已取消', dot: 'stopped' }
};

const POLL_MS = 1000;
const POLL_MAX = 120;

const blankStep = () => ({ action: 'navigate', selector: '', value: '', url: '', timeout: 15000 });

function emptyScript() {
  return {
    id: '', name: '未命名脚本', description: '', onError: 'stop',
    steps: [blankStep()], createdAt: null, updatedAt: null
  };
}

const hhmmss = (ts) => {
  if (!ts) return '—';
  const d = new Date(Number(ts));
  if (Number.isNaN(d.getTime())) return '—';
  const p = (n) => String(n).padStart(2, '0');
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
};

export async function renderRpa(root) {
  const isCurrent = createViewGuard(root, '#r-body');
  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">RPA 脚本</h1>
          <p class="view__sub">脚本是一串按序执行的动作；一次运行可以同时打到多个环境，每个环境一条独立日志。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="r-new">${icon('plus', 16)}<span>新建脚本</span></button>
          <button class="btn btn--primary" type="button" id="r-run" disabled>${icon('play', 16)}<span>运行</span></button>
        </div>
      </div>
      <div id="r-body"></div>
    </div>`;

  const body = root.querySelector('#r-body');
  const runBtn = root.querySelector('#r-run');

  const state = {
    scripts: [], loading: true, error: null,
    selectedId: '',         // 选中的脚本 id；'' 表示新建草稿
    draft: null,            // 编辑中的对象（副本，保存前不污染列表）
    dirty: false,
    runs: [], runsLoading: false, runsError: null
  };

  function drawSkeleton() {
    body.innerHTML = `
      <div class="rpa">
        <div class="panel panel__body--flush" aria-busy="true">${skeletonRows(5, 4)}</div>
        <div class="panel panel__body--flush" aria-busy="true">${skeletonRows(6, 5)}</div>
      </div>`;
  }

  function drawError(e) {
    body.innerHTML = '';
    body.appendChild(errorBox({
      title: '脚本列表加载失败',
      desc: '本机 OpenAPI 服务没有响应，且离线数据同样不可读。',
      code: String(e && e.message ? e.message : e).slice(0, 100),
      actionLabel: '重试',
      onAction: load
    }));
  }

  function selectScript(id) {
    const hit = state.scripts.find((s) => s.id === id) || null;
    state.selectedId = id;
    state.draft = hit ? structuredClone(hit) : emptyScript();
    state.dirty = false;
    runBtn.disabled = !state.selectedId;
    drawBody();
    loadRuns(id);
  }

  function drawBody() {
    const list = state.scripts;
    body.innerHTML = `
      <div class="rpa">
        <div class="panel panel__body--flush rpa__list">
          <div class="panel__head">
            <span class="panel__title">脚本</span>
            <span class="panel__note">${list.length} 个</span>
          </div>
          ${list.length ? `<div class="rpa__items" role="listbox" aria-label="脚本列表">
            ${list.map((s) => `
              <button class="rpa__item" type="button" role="option" data-sid="${esc(s.id)}"
                aria-selected="${s.id === state.selectedId}">
                <span class="rpa__item-t">${esc(s.name)}</span>
                <span class="rpa__item-m mono">${(s.steps || []).length} 步 · ${esc(fmtTime(s.updatedAt || s.createdAt))}</span>
              </button>`).join('')}
          </div>` : `<div class="rpa__none muted">还没有脚本。点右上「新建脚本」开始。</div>`}
        </div>
        <div id="r-editor" class="rpa__editor"></div>
      </div>
      <div class="section-title"><span class="section-title__n">02</span><span>历史运行</span></div>
      <div id="r-runs"></div>`;

    body.querySelector('.rpa__items')?.addEventListener('click', (e) => {
      const b = e.target.closest('[data-sid]');
      if (!b) return;
      if (state.dirty) {
        confirmDialog({
          title: '放弃未保存的修改？',
          desc: `「${esc(state.draft && state.draft.name ? state.draft.name : '当前脚本')}」有未保存的改动，切换脚本会丢掉它们。`,
          okLabel: '放弃并切换', danger: true
        }).then((ok) => { if (ok) selectScript(b.dataset.sid); });
        return;
      }
      selectScript(b.dataset.sid);
    });

    drawEditor();
    drawRuns();
  }

  /* ── 编辑器 ── */
  function drawEditor() {
    const host = body.querySelector('#r-editor');
    if (!host) return;
    if (!state.draft) {
      host.innerHTML = `<div class="panel"><div class="panel__body">
        ${emptyState({ iconName: 'workflow', title: '左边选一个脚本', desc: '或点右上「新建脚本」写第一个。', compact: true }).outerHTML}
      </div></div>`;
      return;
    }
    const d = state.draft;
    const isNew = !d.id;
    host.innerHTML = `
      <div class="panel">
        <div class="panel__head">
          <span class="panel__title">${isNew ? '新建脚本' : '编辑脚本'}</span>
          <span class="panel__note mono">${esc(d.id || '尚未保存')}</span>
          <span class="grow"></span>
          ${state.dirty ? '<span class="tag tag--accent">未保存</span>' : ''}
          ${d.id ? `<button class="btn btn--sm" type="button" id="r-del">${icon('trash', 16)}<span>删除</span></button>` : ''}
          <button class="btn btn--sm btn--primary" type="button" id="r-save">${icon('check', 16)}<span>保存</span></button>
        </div>
        <div class="panel__body">
          <div class="fieldset__grid">
            <div class="field">
              <label class="field__label" for="r-name">名称 <span class="req">*</span></label>
              <input class="input" id="r-name" value="${esc(d.name)}" placeholder="TikTok 每日签到">
            </div>
            <div class="field">
              <label class="field__label" for="r-onerr">失败策略</label>
              <div class="row" style="gap:var(--s4)">
                <label class="row row--tight" style="gap:var(--s1);cursor:pointer">
                  <input class="chk" type="radio" name="r-onerr" value="stop" ${d.onError === 'stop' ? 'checked' : ''}>
                  <span style="font-size:var(--text-small)">stop · 出错即停</span>
                </label>
                <label class="row row--tight" style="gap:var(--s1);cursor:pointer">
                  <input class="chk" type="radio" name="r-onerr" value="continue" ${d.onError === 'continue' ? 'checked' : ''}>
                  <span style="font-size:var(--text-small)">continue · 跳过继续</span>
                </label>
              </div>
            </div>
            <div class="field field--full">
              <label class="field__label" for="r-desc">描述</label>
              <input class="input" id="r-desc" value="${esc(d.description)}" placeholder="这个脚本做什么，什么时候跑">
            </div>
          </div>

          <div class="section-title"><span class="section-title__n">01</span><span>步骤（${d.steps.length}）</span></div>
          <div class="table-wrap rpa__steps">
            <table class="table">
              <thead><tr>
                <th class="c-seq">#</th>
                <th class="rpa-c-act">动作</th>
                <th>选择器</th>
                <th>值 / URL</th>
                <th class="rpa-c-to num">超时 ms</th>
                <th class="c-actions">操作</th>
              </tr></thead>
              <tbody>${d.steps.map(stepRow).join('')}</tbody>
            </table>
          </div>
          <div class="row mt4">
            <button class="btn btn--sm" type="button" id="r-add">${icon('plus', 16)}<span>添加步骤</span></button>
            <span class="grow"></span>
            <span class="help">动作切换会清掉不适用的字段，避免提交后端时带上无意义的值。</span>
          </div>
        </div>
      </div>`;

    const panel = host.querySelector('.panel');

    panel.addEventListener('input', (e) => {
      const t = e.target;
      if (t.id === 'r-name') { state.draft.name = t.value; markDirty(); }
      if (t.id === 'r-desc') { state.draft.description = t.value; markDirty(); }
      const cell = t.closest('[data-step]');
      if (cell && t.dataset.field) {
        const i = Number(cell.dataset.step);
        const f = t.dataset.field;
        const v = f === 'timeout' ? Number(t.value) || 0 : t.value;
        state.draft.steps[i][f] = v;
        markDirty();
      }
    });

    panel.addEventListener('change', (e) => {
      const t = e.target;
      if (t.name === 'r-onerr') { state.draft.onError = t.value; markDirty(); return; }
      const row = t.closest('[data-step]');
      if (!row) return;
      const i = Number(row.dataset.step);
      if (t.dataset.field === 'action') {
        state.draft.steps[i] = applyActionDefaults(state.draft.steps[i], t.value);
        markDirty();
        drawEditor();
      }
    });

    panel.addEventListener('click', (e) => {
      const b = e.target.closest('[data-sact]');
      if (!b) return;
      const i = Number(b.dataset.step);
      const act = b.dataset.sact;
      const steps = state.draft.steps;
      if (act === 'up' && i > 0) { [steps[i - 1], steps[i]] = [steps[i], steps[i - 1]]; markDirty(); drawEditor(); return; }
      if (act === 'down' && i < steps.length - 1) { [steps[i + 1], steps[i]] = [steps[i], steps[i + 1]]; markDirty(); drawEditor(); return; }
      if (act === 'del') {
        if (steps.length <= 1) { toast('至少保留一步', { type: 'error' }); return; }
        steps.splice(i, 1);
        markDirty();
        drawEditor();
      }
    });

    host.querySelector('#r-add').addEventListener('click', () => {
      const last = state.draft.steps[state.draft.steps.length - 1];
      state.draft.steps.push(Object.assign(blankStep(), { timeout: last ? last.timeout : 15000 }));
      markDirty();
      drawEditor();
    });

    host.querySelector('#r-save').addEventListener('click', (e) => save(e.currentTarget));

    const delBtn = host.querySelector('#r-del');
    if (delBtn) delBtn.addEventListener('click', () => askDelete());
  }

  /* 动作切换时的字段清理：navigate 只留 url；screenshot 清空 selector/value/url；
     wait 保留 selector 与 value（毫秒）；其余按需保留。 */
  function applyActionDefaults(step, action) {
    const out = { action, selector: '', value: '', url: '', timeout: Number(step.timeout) || 15000 };
    if (action === 'navigate') { out.url = step.url || ''; return out; }
    if (action === 'screenshot') return out;
    if (action === 'wait') {
      out.selector = step.selector || '';
      out.value = /^\d+$/.test(String(step.value)) ? String(step.value) : '';
      return out;
    }
    if (action === 'eval') { out.value = step.value || ''; return out; }
    if (action === 'assert') { out.selector = step.selector || ''; out.value = step.value || ''; return out; }
    out.selector = step.selector || '';
    out.value = step.action === action ? (step.value || '') : '';
    return out;
  }

  function stepRow(s, i) {
    const a = s.action || 'navigate';
    const place =
      a === 'navigate' ? { label: 'URL', ph: 'https://www.tiktok.com/foryou', dis: true }
        : a === 'wait' ? { label: '毫秒（或用左侧选择器）', ph: '12000', dis: false }
          : a === 'screenshot' ? { label: '—', ph: '无参数', dis: true }
            : { label: a === 'assert' ? '期望值' : '值', ph: a === 'eval' ? 'navigator.userAgent' : '{{account.username}}', dis: false };
    const selDis = a === 'navigate' || a === 'screenshot' || a === 'eval';
    return `
      <tr data-step="${i}">
        <td class="c-seq">${String(i + 1).padStart(2, '0')}</td>
        <td class="rpa-c-act">
          <div class="select-wrap" style="width:100%">
            <select data-field="action" aria-label="第 ${i + 1} 步的动作">
              ${ACTIONS.map((x) => `<option value="${x.v}"${x.v === a ? ' selected' : ''}>${esc(x.t)}</option>`).join('')}
            </select>
          </div>
        </td>
        <td>
          <input class="input input--mono rpa-input" data-field="selector" value="${esc(s.selector || '')}"
            placeholder="${selDis ? '此动作不需要' : '#email'}" ${selDis ? 'disabled' : ''} aria-label="第 ${i + 1} 步的选择器">
        </td>
        <td>
          ${a === 'navigate'
            ? `<input class="input input--mono rpa-input" data-field="url" value="${esc(s.url || '')}" placeholder="https://…" aria-label="第 ${i + 1} 步的 URL">`
            : `<input class="input input--mono rpa-input" data-field="value" value="${esc(s.value || '')}"
                placeholder="${esc(place.ph)}" ${place.dis ? 'disabled' : ''} aria-label="第 ${i + 1} 步的值">`}
        </td>
        <td class="rpa-c-to">
          <input class="input input--mono rpa-input num" type="number" min="0" step="1000"
            data-field="timeout" value="${Number(s.timeout) || 0}" aria-label="第 ${i + 1} 步的超时">
        </td>
        <td class="c-actions">
          <span class="row-actions">
            <button class="icon-btn icon-btn--sm" type="button" data-sact="up" data-step="${i}" ${i === 0 ? 'disabled' : ''} aria-label="上移">${icon('chevron-left', 16)}</button>
            <button class="icon-btn icon-btn--sm" type="button" data-sact="down" data-step="${i}" ${i === state.draft.steps.length - 1 ? 'disabled' : ''} aria-label="下移">${icon('chevron-right', 16)}</button>
            <button class="icon-btn icon-btn--sm" type="button" data-sact="del" data-step="${i}" aria-label="删除这一步">${icon('trash', 16)}</button>
          </span>
        </td>
      </tr>`;
  }

  function markDirty() {
    if (state.dirty) return;
    state.dirty = true;
    const head = body.querySelector('#r-editor .panel__head');
    if (!head) return;
    const spacer = head.querySelector('.grow');
    if (spacer && !head.querySelector('.tag--accent')) {
      spacer.insertAdjacentHTML('afterend', '<span class="tag tag--accent">未保存</span>');
    }
  }

  function validate() {
    const d = state.draft;
    if (!String(d.name || '').trim()) return '脚本名称不能为空';
    if (!d.steps.length) return '至少要有一步';
    for (let i = 0; i < d.steps.length; i += 1) {
      const s = d.steps[i];
      const n = i + 1;
      if (s.action === 'navigate' && !String(s.url || '').trim()) return `第 ${n} 步 navigate 缺 URL`;
      if ((s.action === 'click' || s.action === 'type') && !String(s.selector || '').trim()) return `第 ${n} 步 ${s.action} 缺选择器`;
      if (s.action === 'type' && !String(s.value || '').trim()) return `第 ${n} 步 type 缺要输入的值`;
      if (s.action === 'wait' && !String(s.selector || '').trim() && !Number(s.value)) return `第 ${n} 步 wait 需要选择器或毫秒`;
      if (s.action === 'eval' && !String(s.value || '').trim()) return `第 ${n} 步 eval 缺表达式`;
      if (s.action === 'assert' && !String(s.value || '').trim()) return `第 ${n} 步 assert 缺期望值`;
    }
    return '';
  }

  async function save(btn) {
    const err = validate();
    if (err) { toast('保存前先补齐', { desc: err, type: 'error' }); return; }
    const d = state.draft;
    const payload = {
      name: d.name.trim(),
      description: d.description.trim(),
      onError: d.onError === 'continue' ? 'continue' : 'stop',
      steps: d.steps.map((s) => ({
        action: s.action,
        selector: s.selector || '',
        value: String(s.value == null ? '' : s.value),
        url: s.url || '',
        timeout: Number(s.timeout) || 0
      }))
    };
    await withLoading(btn, async () => {
      try {
        const saved = d.id ? await rpaOps.update(d.id, payload) : await rpaOps.create(payload);
        toast(d.id ? '脚本已保存' : '脚本已创建', { desc: payload.name, type: 'ok' });
        await load();
        if (saved && saved.id) selectScript(saved.id);
      } catch (e) {
        toast('保存失败', { desc: String(e && e.message ? e.message : e), type: 'error' });
      }
    })();
  }

  function askDelete() {
    const d = state.draft;
    if (!d || !d.id) return;
    confirmDialog({
      title: '删除脚本',
      desc: `将删除 <b>${esc(d.name)}</b> 及其 ${d.steps.length} 步定义。历史运行记录保留，但不再能从这个脚本发起新运行。`,
      okLabel: '删除', danger: true
    }).then(async (ok) => {
      if (!ok) return;
      try {
        await rpaOps.remove(d.id);
        state.scripts = state.scripts.filter((s) => s.id !== d.id);
        state.selectedId = '';
        state.draft = state.scripts.length ? structuredClone(state.scripts[0]) : null;
        if (state.draft) state.selectedId = state.draft.id;
        state.dirty = false;
        runBtn.disabled = !state.selectedId;
        drawBody();
        toast('脚本已删除', { desc: d.name, type: 'ok' });
      } catch (e) {
        toast('删除失败', { desc: String(e && e.message ? e.message : e), type: 'error' });
      }
    });
  }

  /* ── 历史运行 ── */
  function drawRuns() {
    const host = body.querySelector('#r-runs');
    if (!host) return;
    if (state.runsLoading) {
      host.innerHTML = `<div class="panel panel__body--flush" aria-busy="true">${skeletonRows(3, 5)}</div>`;
      return;
    }
    if (state.runsError) {
      host.innerHTML = '';
      host.appendChild(errorBox({
        title: '历史运行读取失败',
        desc: '拿不到 /runs 的结果。',
        code: String(state.runsError.message || state.runsError).slice(0, 90),
        actionLabel: '重试',
        onAction: () => loadRuns(state.selectedId)
      }));
      return;
    }
    if (!state.runs.length) {
      host.innerHTML = `<div class="panel"><div class="panel__body">
        ${emptyState({
          iconName: 'clock', title: '还没有运行记录',
          desc: state.selectedId ? '点右上「运行」把这些步骤打到选中的环境上。' : '先选一个脚本。',
          compact: true
        }).outerHTML}
      </div></div>`;
      return;
    }
    host.innerHTML = `
      <div class="panel panel__body--flush">
        <div class="panel__head">
          <span class="panel__title">最近运行</span>
          <span class="panel__note">${state.runs.length} 条${state.selectedId ? ' · 只看当前脚本' : ''}</span>
          <span class="grow"></span>
          <button class="btn btn--sm" type="button" id="r-runs-refresh">${icon('refresh-cw', 16)}<span>刷新</span></button>
        </div>
        <div class="table-wrap">
          <table class="table">
            <thead><tr>
              <th>运行 ID</th><th>脚本</th><th class="c-hide-sm">环境</th><th>状态</th>
              <th class="c-hide-md num">日志</th><th class="c-hide-md">开始</th><th class="c-actions">操作</th>
            </tr></thead>
            <tbody>
              ${state.runs.map((r) => {
                const s = RUN_STATUS[r.status] || RUN_STATUS.pending;
                const sc = state.scripts.find((x) => x.id === r.scriptId);
                return `<tr data-rid="${esc(r.id)}">
                  <td class="mono muted">${esc(String(r.id).slice(-10))}</td>
                  <td class="trunc" style="max-width:180px">${esc(sc ? sc.name : r.scriptId)}</td>
                  <td class="mono c-hide-sm">${esc(r.windowId || '—')}</td>
                  <td>
                    <span class="status-cell ${r.status === 'running' || r.status === 'success' ? 'status-cell--running' : r.status === 'partial' ? 'status-cell--partial' : ''}">
                      <span class="dot dot--${s.dot}"></span><span class="status-cell__t">${esc(s.t)}</span>
                    </span>
                  </td>
                  <td class="num mono muted c-hide-md">${(r.logs || []).length}</td>
                  <td class="mono muted c-hide-md">${esc(fmtTime(r.startedAt))}</td>
                  <td class="c-actions">
                    <span class="row-actions">
                      <button class="icon-btn icon-btn--sm" type="button" data-rract="logs" data-rid="${esc(r.id)}" aria-label="查看完整日志">${icon('terminal', 16)}</button>
                      ${r.status === 'running' || r.status === 'pending'
                        ? `<button class="icon-btn icon-btn--sm" type="button" data-rract="cancel" data-rid="${esc(r.id)}" aria-label="取消运行" title="取消运行">${icon('square', 16)}</button>`
                        : ''}
                    </span>
                  </td>
                </tr>`;
              }).join('')}
            </tbody>
          </table>
        </div>
      </div>`;

    host.querySelector('#r-runs-refresh').addEventListener('click', (e) => loadRuns(state.selectedId, e.currentTarget));
    host.addEventListener('click', async (e) => {
      const logsBtn = e.target.closest('[data-rract="logs"]');
      if (logsBtn) { openRunLogs(logsBtn.dataset.rid); return; }
      const cancelBtn = e.target.closest('[data-rract="cancel"]');
      if (!cancelBtn) return;
      // POST /runs/{id}/cancel 一直有端点没有入口（空壳审计的一条）。
      // 成功之后不弹成功 toast：终态会由轮询那一路自己刷成「已取消」，
      // 这里只需要在失败时说话。
      const okDel = await confirmDialog({
        title: '取消运行',
        desc: '正在执行的脚本会被中断，已跑完的步骤保留在日志里。',
        okLabel: '取消运行', cancelLabel: '继续跑', danger: true
      });
      if (!okDel) return;
      try {
        await rpaOps.cancel(cancelBtn.dataset.rid);
        await loadRuns(state.selectedId);
      } catch (err) {
        toast('取消失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
      }
    });
  }

  async function loadRuns(scriptId, btn) {
    state.runsLoading = true;
    state.runsError = null;
    if (btn) { btn.disabled = true; btn.setAttribute('aria-busy', 'true'); }
    drawRuns();
    try {
      const d = await rpaOps.listRuns(scriptId ? { scriptId } : {});
      if (!isCurrent()) return;
      state.runs = (d && d.items) || [];
    } catch (e) {
      if (!isCurrent()) return;
      state.runsError = e;
    }
    state.runsLoading = false;
    if (btn && btn.isConnected) { btn.disabled = false; btn.removeAttribute('aria-busy'); }
    if (isCurrent()) drawRuns();
  }

  async function openRunLogs(runId) {
    const m = openDrawer({
      title: '运行日志',
      sub: runId,
      body: `<div aria-busy="true">${skeletonRows(5, 4)}</div>`,
      foot: `<span class="spacer"></span><button class="btn" type="button" data-close>关闭</button>`,
      onMount: async ({ root: r }) => {
        const host = r.querySelector('.drawer__body');
        try {
          const run = await rpaOps.getRun(runId);
          const s = RUN_STATUS[run.status] || RUN_STATUS.pending;
          host.removeAttribute('aria-busy');
          host.innerHTML = `
            <div class="row mb4">
              <span class="status-cell ${run.status === 'running' || run.status === 'success' ? 'status-cell--running' : run.status === 'partial' ? 'status-cell--partial' : ''}">
                <span class="dot dot--${s.dot}"></span><span class="status-cell__t">${esc(s.t)}</span>
              </span>
              <span class="mono muted" style="font-size:var(--text-micro)">${esc(run.windowId || '')}</span>
              <span class="grow"></span>
              <span class="mono muted" style="font-size:var(--text-micro)">${esc(hhmmss(run.startedAt))} → ${esc(run.endedAt ? hhmmss(run.endedAt) : '进行中')}</span>
            </div>
            ${run.error ? `<div class="errorbox mb4" style="margin:0 0 var(--s4)">${icon('alert-triangle', 20)}
              <div class="grow"><div class="errorbox__title">运行以错误结束</div>
              <div class="errorbox__desc">${esc(run.error)}</div></div></div>` : ''}
            ${logTable(run.logs || [])}`;
        } catch (e) {
          host.innerHTML = '';
          host.appendChild(errorBox({
            title: '日志读取失败',
            desc: '这个 run 的完整日志拉不到。',
            code: String(e && e.message ? e.message : e).slice(0, 90),
            actionLabel: '重试',
            onAction: () => openRunLogs(runId)
          }));
        }
      }
    });
    void m;
  }

  function logTable(logs) {
    if (!logs.length) return '<p class="muted" style="font-size:var(--text-small)">这次运行没有产生日志。</p>';
    return `
      <div class="panel panel__body--flush">
        <div class="table-wrap" style="max-height:none">
          <table class="table">
            <thead><tr><th class="c-seq">seq</th><th>时间</th><th class="c-hide-sm">步骤</th><th>动作</th><th class="c-hide-sm">结果</th><th>消息</th></tr></thead>
            <tbody>
              ${logs.map((l) => `<tr>
                <td class="c-seq">${esc(l.seq)}</td>
                <td class="mono muted">${esc(hhmmss(l.at))}</td>
                <td class="mono c-hide-sm">${l.stepIndex >= 0 ? String(Number(l.stepIndex) + 1).padStart(2, '0') : '—'}</td>
                <td class="mono">${esc(ACTION_TEXT[l.action] || l.action)}</td>
                <td class="c-hide-sm">
                  <span class="status-cell ${l.ok ? 'status-cell--running' : ''}">
                    <span class="dot dot--${l.ok ? 'running' : 'error'}"></span>
                    <span class="status-cell__t">${l.ok ? '成功' : '失败'}</span>
                  </span>
                </td>
                <td class="trunc" style="max-width:44ch" title="${esc(l.message || '')}">${esc(l.message || '')}
                  ${l.value ? `<span class="cell-sub mono" style="display:block">${esc(l.value)}</span>` : ''}
                </td>
              </tr>`).join('')}
            </tbody>
          </table>
        </div>
      </div>`;
  }

  /* ── 运行弹窗：多选环境 → POST /run → 每条 run 各自轮询 ── */
  function openRun() {
    const d = state.draft;
    if (!d || !d.id) { toast('先保存脚本再运行', { type: 'error' }); return; }

    openModal({
      title: `运行：${d.name}`,
      sub: '选一个或多个环境；每个环境独立一条运行记录',
      body: `
        <div id="rr-list" aria-busy="true">${skeletonRows(4, 4)}</div>
        <div class="row mt4">
          <button class="btn btn--sm" type="button" id="rr-all">全选运行中</button>
          <span class="grow"></span>
          <span class="mono muted" id="rr-count" aria-live="polite">已选 0 个</span>
        </div>
        <div id="rr-log" class="mt4"></div>`,
      foot: `<button class="btn" type="button" data-close>关闭</button>
             <button class="btn btn--primary" type="button" data-go disabled>开始运行</button>`,
      onMount: ({ root: r, close }) => {
        const host = r.querySelector('#rr-list');
        const countEl = r.querySelector('#rr-count');
        const go = r.querySelector('[data-go]');
        const logHost = r.querySelector('#rr-log');
        const selected = new Set();
        let wins = [];
        let stopped = false;
        let timers = [];

        const stopAll = () => {
          stopped = true;
          timers.forEach((t) => clearTimeout(t));
          timers = [];
        };

        const syncCount = () => {
          countEl.textContent = `已选 ${selected.size} 个`;
          go.disabled = selected.size === 0;
        };

        (async () => {
          try {
            wins = await api.listWindows();
          } catch (e) {
            host.innerHTML = '';
            host.appendChild(errorBox({
              title: '环境列表不可读', desc: '没有环境可选。',
              code: String(e && e.message ? e.message : e).slice(0, 80),
              actionLabel: '重试', onAction: () => close()
            }));
            return;
          }
          wins = (wins || []).slice().sort((a, b) => {
            const ra = a.status === 'running' ? 0 : 1;
            const rb = b.status === 'running' ? 0 : 1;
            return ra - rb || String(a.name).localeCompare(String(b.name));
          });
          if (!wins.length) { host.innerHTML = '<p class="muted" style="font-size:var(--text-small)">本机还没有环境。</p>'; return; }
          host.removeAttribute('aria-busy');
          host.innerHTML = `<div class="rpa__pick">
            ${wins.map((w) => `<label class="rpa__pick-row">
              <input class="chk" type="checkbox" value="${esc(w.id)}" ${w.status === 'running' ? 'data-running="1"' : ''}>
              <span class="grow">
                <span class="acc-picker__t">${esc(w.name)}</span>
                <span class="acc-picker__m mono">${esc(w.id)}</span>
              </span>
              <span class="status-cell ${w.status === 'running' ? 'status-cell--running' : ''}">
                <span class="dot dot--${w.status === 'running' ? 'running' : 'stopped'}"></span>
                <span class="status-cell__t">${w.status === 'running' ? '运行中' : '已停止'}</span>
              </span>
            </label>`).join('')}
          </div>`;
          host.addEventListener('change', (e) => {
            const box = e.target.closest('input[type="checkbox"]');
            if (!box) return;
            if (box.checked) selected.add(box.value); else selected.delete(box.value);
            syncCount();
          });
        })();

        r.querySelector('#rr-all').addEventListener('click', () => {
          host.querySelectorAll('input[data-running="1"]').forEach((box) => { box.checked = true; selected.add(box.value); });
          syncCount();
        });

        /* 单条 run 的轮询：seq 去重，终态即停，120 次封顶。 */
        function pollRun(runId, card) {
          const logBody = card.querySelector('[data-log]');
          const badge = card.querySelector('[data-badge]');
          const meta = card.querySelector('[data-meta]');
          let after = 0;
          let tries = 0;

          const setBadge = (status) => {
            const s = RUN_STATUS[status] || RUN_STATUS.pending;
            const tone = status === 'running' || status === 'success' ? 'status-cell--running'
              : status === 'partial' ? 'status-cell--partial' : '';
            badge.innerHTML = `<span class="status-cell ${tone}" data-status="${esc(status)}">
              <span class="dot dot--${s.dot}"></span><span class="status-cell__t">${esc(s.t)}</span></span>`;
          };

          const append = (logs) => {
            logs.forEach((l) => {
              if (Number(l.seq) <= after) return;
              after = Number(l.seq);
              const tr = document.createElement('div');
              tr.className = 'rpa-log';
              tr.dataset.ok = l.ok ? '1' : '0';
              tr.innerHTML = `<span class="rpa-log__t mono">${esc(hhmmss(l.at))}</span>
                <span class="rpa-log__s mono">${l.stepIndex >= 0 ? String(Number(l.stepIndex) + 1).padStart(2, '0') : '—'}</span>
                <span class="rpa-log__a mono">${esc(ACTION_TEXT[l.action] || l.action)}</span>
                <span class="rpa-log__r">${l.ok ? '成功' : '失败'}</span>
                <span class="rpa-log__m">${esc(l.message || '')}${l.value ? ` <span class="muted mono">${esc(l.value)}</span>` : ''}</span>`;
              logBody.appendChild(tr);
              logBody.scrollTop = logBody.scrollHeight;
            });
          };

          const tick = async () => {
            if (stopped || !card.isConnected) return;
            if (tries >= POLL_MAX) {
              setBadge('failed');
              append([{ seq: after + 1, at: Date.now(), stepIndex: -1, action: 'poll', ok: false, message: `轮询超时：${POLL_MAX} 次 × ${POLL_MS}ms 仍未见终态，已停止跟踪` }]);
              meta.textContent = '轮询超时，状态未知';
              return;
            }
            tries += 1;
            let d = null;
            try {
              d = await rpaOps.runLogs(runId, after);
            } catch (e) {
              /* 单次失败不立刻放弃，记一行继续；后端挂着就靠 MAX 次兜底 */
              append([{ seq: after + 1, at: Date.now(), stepIndex: -1, action: 'poll', ok: false, message: '取日志失败：' + String(e && e.message ? e.message : e) }]);
            }
            if (stopped || !card.isConnected) return;
            if (d) {
              append(d.logs || []);
              after = Number(d.next || after);
              setBadge(d.status);
              if (d.status !== 'running' && d.status !== 'pending') {
                meta.textContent = d.status === 'success' ? '已完成'
                  : d.status === 'partial' ? '已完成，但有步骤失败'
                  : d.status === 'failed' ? '以失败结束' : '已取消';
                loadRuns(state.selectedId);
                return;
              }
            }
            const t = setTimeout(tick, POLL_MS);
            timers.push(t);
          };
          tick();
        }

        go.addEventListener('click', async () => {
          const ids = Array.from(selected);
          if (!ids.length) return;
          await withLoading(go, async () => {
            let runs = [];
            try {
              const d = await rpaOps.run(state.draft.id, ids);
              runs = (d && d.runs) || [];
            } catch (e) {
              const msg = formatApiError(e);
              if (logHost && logHost.isConnected) {
                logHost.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
                  <div class="grow"><div class="errorbox__title">发起运行失败</div>
                  <div class="errorbox__desc">${esc(msg)}</div></div></div>`;
              }
              toast('运行失败', { desc: msg, type: 'error' });
              return;
            }
            if (!runs.length) {
              logHost.innerHTML = '<p class="muted" style="font-size:var(--text-small)">后端没有返回任何 run。</p>';
              return;
            }
            logHost.innerHTML = runs.map((run) => `
              <div class="panel rpa-run" data-run="${esc(run.id)}" style="margin-top:var(--s3)">
                <div class="panel__head">
                  <span class="panel__title mono">${esc(String(run.id).slice(-10))}</span>
                  <span class="panel__note mono">${esc(run.windowId || '')}</span>
                  <span class="grow"></span>
                  <span data-badge>${'<span class="status-cell"><span class="dot dot--unknown"></span><span class="status-cell__t">排队中</span></span>'}</span>
                  <span class="mono muted" data-meta style="font-size:var(--text-micro)">等待日志</span>
                </div>
                <div class="rpa-logbox" data-log aria-live="polite"></div>
              </div>`).join('');
            runs.forEach((run) => {
              const card = logHost.querySelector(`[data-run="${CSS.escape(run.id)}"]`);
              if (card) pollRun(run.id, card);
            });
            toast('已发起运行', { desc: `${runs.length} 个环境 · 日志实时追加`, type: 'ok' });
          })();
        });

        /* 弹窗从 DOM 上摘掉就把所有轮询掐掉，别让定时器在后台跑。
           为什么不用 transitionend：scrim 上监听的是冒泡事件，弹窗内部任何一个
           元素（按钮、卡片）的过渡结束都会冒到这里，第一帧就会误触发 stopAll，
           日志于是永远不出现。只认"弹窗真的不在文档里了"。 */
        const observer = new MutationObserver(() => {
          if (!document.body.contains(r)) { stopAll(); observer.disconnect(); }
        });
        observer.observe(document.body, { childList: true, subtree: true });
      },
      onClose: () => { /* onMount 里的 observer 会兜住 */ }
    });
  }

  runBtn.addEventListener('click', () => {
    if (!state.selectedId) return;
    if (state.dirty) { toast('先保存改动再运行', { desc: '运行的是磁盘上的版本，不是编辑器里的草稿。', type: 'error' }); return; }
    openRun();
  });

  root.querySelector('#r-new').addEventListener('click', () => {
    state.selectedId = '';
    state.draft = emptyScript();
    state.dirty = false;
    runBtn.disabled = true;
    drawBody();
    const nameEl = body.querySelector('#r-name');
    if (nameEl) nameEl.focus();
  });

  async function load() {
    if (!isCurrent()) return;
    state.loading = true;
    drawSkeleton();
    try {
      const d = await rpaOps.listScripts();
      if (!isCurrent()) return;
      state.scripts = (d && d.items) || [];
      state.error = null;
      state.loading = false;
      if (!state.selectedId && !state.draft && state.scripts.length) {
        state.selectedId = state.scripts[0].id;
        state.draft = structuredClone(state.scripts[0]);
      } else if (state.selectedId) {
        const hit = state.scripts.find((s) => s.id === state.selectedId);
        state.draft = hit ? structuredClone(hit) : state.draft;
      }
      if (!state.scripts.length && !state.draft) state.draft = null;
      runBtn.disabled = !state.selectedId;
      drawBody();
      loadRuns(state.selectedId);
    } catch (e) {
      if (!isCurrent()) return;
      state.loading = false;
      state.error = e;
      drawError(e);
    }
  }

  await load();
  void debounce;
}
