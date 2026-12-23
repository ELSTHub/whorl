/* views/windows.js — 视图 1：窗口管理主页。工具条 + 表格/卡片 + 批量条 + 三态。 */

import { api, state as apiState, seed } from '../api.js';
import { icon } from '../icons.js';
import {
  esc, toast, confirmDialog, openMenu, fmtTime, statusText, injectionLostText, injectionLostTip,
  fallbackText, fallbackTip, skeletonRows,
  emptyState, errorBox, withLoading, debounce, sleep, createViewGuard, formatApiError
} from '../ui.js';
import { openWindowForm } from './window-form.js';

const LS_VIEW = 'whorl.viewMode';
const LS_NAV = 'whorl.navCollapsed';

const filterState = {
  q: '',
  groupId: 'all',
  status: 'all',
  mode: localStorage.getItem(LS_VIEW) || 'table',
  selected: new Set(),
  rows: [],
  groups: [],
  loading: true,
  error: null
};

export async function renderWindows(root, ctx) {
  const isCurrent = createViewGuard(root, '#w-body');
  filterState.selected.clear();
  filterState.loading = true;
  filterState.error = null;

  root.innerHTML = `
    <div class="view">
      <div class="view__head">
        <div class="view__titles">
          <h1 class="view__title">窗口管理</h1>
          <p class="view__sub">当前工作空间的环境、资源绑定与指纹配置。共 <span class="mono" id="w-total">—</span> 个环境，<span class="mono" id="w-run">—</span> 个正在运行。</p>
        </div>
        <div class="view__actions">
          <button class="btn" type="button" id="btn-batch">${icon('layers', 16)}<span>批量创建</span></button>
          <button class="btn btn--primary" type="button" id="btn-new">${icon('plus', 16)}<span>新建窗口</span></button>
        </div>
      </div>
      <div id="w-toolbar"></div>
      <div id="w-body"></div>
      <div id="w-batch"></div>
    </div>`;

  root.querySelector('#w-toolbar').appendChild(buildToolbar());
  root.querySelector('#w-body').appendChild(buildSkeleton());

  root.querySelector('#btn-new').addEventListener('click', async () => {
    const created = await openWindowForm(null);
    if (created) location.hash = '#/windows';
    await load();
  });
  root.querySelector('#btn-batch').addEventListener('click', () => openBatchModal(load));

  try {
    const [rows, groups] = await Promise.all([api.listWindows(), api.listGroups()]);
    if (!isCurrent()) return;
    filterState.rows = rows;
    filterState.groups = groups;
    filterState.loading = false;
    renderBody();
    notifyIpChanges(rows);
  } catch (e) {
    if (!isCurrent()) return;
    filterState.loading = false;
    filterState.error = e;
    renderError(e);
  }

  async function load() {
    if (!isCurrent()) return;
    filterState.loading = true;
    renderBody();
    try {
      const [rows, groups] = await Promise.all([api.listWindows(), api.listGroups()]);
      if (!isCurrent()) return;
      filterState.rows = rows;
      filterState.groups = groups;
      filterState.error = null;
      renderBody();
      // 刷新后新出现的出口变化也要弹（同一环境同一条 last 只弹一次）
      notifyIpChanges(rows);
    } catch (e) {
      if (!isCurrent()) return;
      filterState.error = e;
    }
    if (!isCurrent()) return;
    filterState.loading = false;
    renderBody();
  }
  filterState.reload = load;

  function visibleRows() {
    const q = filterState.q.trim().toLowerCase();
    return filterState.rows.filter((w) => {
      if (filterState.groupId !== 'all') {
        if (filterState.groupId === 'none' && w.groupId) return false;
        if (filterState.groupId !== 'none' && w.groupId !== filterState.groupId) return false;
      }
      if (filterState.status !== 'all' && w.status !== filterState.status) return false;
      if (!q) return true;
      const hay = [w.name, w.remark, w.osVersion, w.coreVersion, w.platformId,
        w.proxy ? [w.proxy.host, w.proxy.exitIp, w.proxy.country, String(w.proxy.port)].join(' ') : '',
        w.userAgent].join(' ').toLowerCase();
      return hay.includes(q);
    });
  }

  function buildToolbar() {
    const el = document.createElement('div');
    el.className = 'toolbar';
    el.innerHTML = `
      <div class="search">
        ${icon('search', 16)}
        <input type="search" id="w-q" placeholder="搜索窗口标题、备注、代理 IP 或平台账号" aria-label="搜索环境" autocomplete="off">
        <span class="search__hint">/</span>
      </div>
      <div class="select-wrap">
        ${icon('chevron-down', 16)}
        <select id="w-group" aria-label="按分组筛选">
          <option value="all">全部分组</option>
          <option value="none">未分组</option>
          ${filterState.groups.map((g) => `<option value="${g.id}">${esc(g.name)} · ${g.count}</option>`).join('')}
        </select>
      </div>
      <button class="btn btn--sm" type="button" id="w-groups" title="管理分组">${icon('folder', 16)}<span>分组</span></button>
      <div class="segmented" role="group" aria-label="状态筛选">
        <button type="button" data-status="all" aria-pressed="true">全部</button>
        <button type="button" data-status="running" aria-pressed="false">运行中</button>
        <button type="button" data-status="stopped" aria-pressed="false">已停止</button>
      </div>
      <span class="toolbar__sep"></span>
      <div class="segmented" role="group" aria-label="视图切换">
        <button type="button" data-mode="table" aria-pressed="${filterState.mode === 'table'}" aria-label="表格视图" title="表格视图">${icon('table', 16)}</button>
        <button type="button" data-mode="cards" aria-pressed="${filterState.mode === 'cards'}" aria-label="卡片视图" title="卡片视图">${icon('layout-grid', 16)}</button>
      </div>
      <span class="toolbar__spacer"></span>
      <button class="btn btn--sm" type="button" id="w-reset" ${''}>${icon('refresh-cw', 16)}<span>重置指纹</span></button>
      <button class="btn btn--sm" type="button" id="w-import">${icon('upload', 16)}<span>导入</span></button>
      <button class="btn btn--sm" type="button" id="w-export">${icon('download', 16)}<span>导出</span></button>`;

    const input = el.querySelector('#w-q');
    input.addEventListener('input', debounce(() => {
      filterState.q = input.value;
      renderBody();
    }, 160));

    el.querySelector('#w-group').addEventListener('change', (e) => {
      filterState.groupId = e.target.value;
      renderBody();
    });

    /* 分组管理入口（ACC-ALL 空壳清理）。
       后端一直有 PUT/DELETE /groups/{id}，但 UI 只有"移动到分组"的下拉，
       于是建错名字的分组既改不了也删不掉 —— 用户只能去改 store。 */
    el.querySelector('#w-groups').addEventListener('click', () => openGroupsModal(load));

    el.querySelectorAll('[data-status]').forEach((b) => {
      b.addEventListener('click', () => {
        filterState.status = b.dataset.status;
        el.querySelectorAll('[data-status]').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
        renderBody();
      });
    });

    el.querySelectorAll('[data-mode]').forEach((b) => {
      b.addEventListener('click', () => {
        filterState.mode = b.dataset.mode;
        localStorage.setItem(LS_VIEW, filterState.mode);
        el.querySelectorAll('[data-mode]').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
        renderBody();
      });
    });

    el.querySelector('#w-reset').addEventListener('click', () => {
      const ids = filterState.selected.size
        ? Array.from(filterState.selected)
        : visibleRows().slice(0, 1).map((w) => w.id);
      if (!ids.length) { toast('没有可重置的环境', { type: 'error' }); return; }
      openResetModal(ids, load);
    });

    el.querySelector('#w-import').addEventListener('click', () => openImportModal(load));
    el.querySelector('#w-export').addEventListener('click', () => openExportModal());
    return el;
  }

  function buildSkeleton() {
    const el = document.createElement('div');
    el.className = 'panel panel__body panel__body--flush';
    el.innerHTML = `<div aria-busy="true" aria-label="正在加载环境列表">${skeletonRows(7, 9)}</div>`;
    return el;
  }

  function renderError(e) {
    const host = root.querySelector('#w-body');
    if (!host) return;
    host.innerHTML = '';
    host.appendChild(errorBox({
      title: '环境列表加载失败',
      desc: `本机服务 ${apiState.baseUrl} 没有响应，已尝试回落离线数据但同样失败。`,
      code: String(e && e.message ? e.message : e).slice(0, 90),
      actionLabel: '重新加载',
      onAction: () => load()
    }));
    host.appendChild(emptyState({
      iconName: 'server',
      title: '本机 OpenAPI 服务未启动',
      desc: '在项目根目录运行 ./start.sh --web（或 ./start.sh --serve），或把设置页的模式切到「离线演示」直接使用内置数据。',
      actionLabel: '新建窗口',
      onAction: () => openWindowForm(null).then((r) => { if (r) load(); })
    }));
  }

  function renderBody() {
    const host = root.querySelector('#w-body');
    if (!host) return;
    if (filterState.loading) {
      host.innerHTML = '';
      host.appendChild(buildSkeleton());
      host.appendChild(buildSkeleton());
      return;
    }
    if (filterState.error) { renderError(filterState.error); return; }

    const rows = visibleRows();
    const total = filterState.rows.length;
    const running = filterState.rows.filter((w) => w.status === 'running').length;
    root.querySelector('#w-total').textContent = String(total);
    root.querySelector('#w-run').textContent = String(running);

    host.innerHTML = '';
    if (!rows.length) {
      host.appendChild(emptyState(
        total === 0
          ? {
              iconName: 'monitor', num: '00', title: '还没有窗口环境',
              desc: '创建第一个窗口后，这里会显示它的操作系统、代理出口、指纹摘要与最后打开时间。',
              actionLabel: '新建窗口',
              onAction: async () => { const c = await openWindowForm(null); if (c) load(); }
            }
          : {
              iconName: 'search', title: '没有匹配的环境',
              desc: '当前搜索条件与状态筛选下没有任何环境，清空条件可以看到全部 ' + total + ' 个窗口。',
              actionLabel: '清空筛选',
              onAction: () => {
                filterState.q = ''; filterState.groupId = 'all'; filterState.status = 'all';
                const t = buildToolbar();
                root.querySelector('#w-toolbar').replaceChildren(t);
                renderBody();
              }
            }
      ));
      renderBatch();
      return;
    }

    if (filterState.mode === "table") {
      host.appendChild(buildTable(rows));
      host.appendChild(buildCards(rows, true));
    } else {
      host.appendChild(buildCards(rows, false));
    }
    renderBatch();
  }

  function proxyCell(w) {
    if (!w.proxy) return '<span class="muted">直连 · 未绑定</span>';
    const p = w.proxy;
    const bad = p.status === 'error';
    return `<span class="row-cell">
      <span class="flag">${esc(p.flag || '--')}</span>
      <span class="mono"${bad ? ' style="color:var(--accent)"' : ''}>${esc(p.exitIp || p.host)}</span>
      <span class="muted" style="font-size:var(--text-micro)">${esc((p.country || '').slice(0, 2))}</span></span>`;
  }

  function fpCell(w) {
    /* 品牌列读 w.brand（后端 model.Window 字段），以前是写死的 "Chrome/Win"：
     * 品牌现在能在「指纹」Tab 里改（Chrome/Edge/Opera/Vivaldi），写死会让列表
     * 与编辑页显示不一致 —— 用户改成 Opera、列表还报 Chrome。 */
    const brand = (w.brand || '').trim() || 'Chrome';
    const plat = w.osType === 'macos' ? 'MacIntel' : w.osType === 'linux' ? 'Linux' : 'Win32';
    const gpu = (w.webGlVersion || '').includes('Apple') ? 'Apple GPU' : 'NVIDIA';
    return `<div class="fp-summary" title="${esc(w.userAgent || "")}">
      <span>${esc(brand)} · ${esc(plat)}</span>
      <span class="fp-summary__l2">${w.deviceCpu}C · ${w.deviceMemory}G · ${esc(gpu)}</span>
    </div>`;
  }

  /* injectionLostTag 渲染"注入已断"警示。
   *
   * 为什么必须显示（ACCEPTANCE-3 P2-1）：injectionLost 的窗口仍然 running ——
   * 进程活着、端口开着、状态点还是实心 —— 但后续每次导航都会读到真实指纹。
   * 只给绿色"运行中"等于把最危险的状态伪装成最安全的状态。
   *
   * 视觉上只用 devtool 族唯一那一个 accent（不新增色、不堆颜色）：
   * accent 文字 + accent 描边的 tag + lucide alert-triangle，颜色语义统一。
   * title 带完整解释，键盘焦点可达，所以不只靠 hover 才能读到原因。
   */
  function injectionLostTag(w) {
    if (!w.injectionLost) return '';
    // 没在跑就谈不上"注入丢了"（后端也只对 running 的窗口标这个）
    if (w.status !== 'running') return '';
    return `<span class="tag tag--accent tag--warn" title="${esc(injectionLostTip)}"
      role="alert" aria-label="${esc(injectionLostTip)}">${icon('alert-triangle', 16)}${esc(injectionLostText)}</span>`;
  }

  /* fallbackTag 渲染"靠 CDP 兜底撑着"的提示（ACCEPTANCE-4 硬要求 3）。
   *
   * 只在 injectionMode === 'fallback' 且窗口真在跑时显示。用中性描边而不是 accent 实心：
   * 它不是故障（页面确实带补丁），而是一种"你要知道代价"的状态。
   */
  function fallbackTag(w) {
    if (w.injectionMode !== 'fallback' || w.status !== 'running') return '';
    return `<span class="tag tag--warn" title="${esc(fallbackTip)}"
      role="status" aria-label="${esc(fallbackTip)}">${icon('shield-alert', 16)}${esc(fallbackText)}</span>`;
  }

  /* profileModeTag：Daily 档（系统 Chrome/Edge，零注入）低调标注；stealth 默认不占位。 */
  function profileModeTag(w) {
    if (String(w.profileMode || '').toLowerCase() !== 'daily') return '';
    const tip = 'Daily 档：系统 Chrome / Edge 原生启动，不加载注入扩展、不输出 --fingerprint*';
    return ` <span class="tag tag--plain" title="${esc(tip)}">Daily</span>`;
  }

  /* riskTag 渲染"出口国家变过"的警示（/windows 的 risk 字段，无风险时后端不给）。
   *
   * 为什么只读不加请求：列表一次拉全量，悬停/点击再打接口会在几百行里打出几百个请求；
   * 详情后端已经随 list 给了（risk.last），没有需要补的东西。
   * 视觉沿用 tag--warn（注入已断那套），不新增颜色。 */
  function riskTip(r) {
    const l = (r && r.last) || {};
    if (!l || !l.from) return `${(r && r.count) || 0} 次出口变化`;
    const at = fmtRiskTime(l.at);
    return `最后一次：${l.from} → ${l.to || '?'}${at ? `（${at}）` : ''}`;
  }

  /* 风险时间要绝对时间（跨天看列表时"2 天前"没法对账），所以不走 fmtTime。 */
  function fmtRiskTime(iso) {
    if (!iso) return '';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    const p2 = (x) => String(x).padStart(2, '0');
    return `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())} ${p2(d.getHours())}:${p2(d.getMinutes())}`;
  }

  function riskTag(w) {
    const r = w.risk;
    if (!r || !(Number(r.count) > 0)) return '';
    const tip = riskTip(r);
    // 点一下看历史事件并可按需重检 —— 这两个端点（GET risk-events / POST risk-check）
    // 后端一直有，UI 之前只显示一个数字标签，是"后端有、UI 没入口"的一条。
    return `<button class="tag tag--warn" type="button" title="${esc(tip)}"
      aria-label="${esc(tip)}" data-risk="${esc(w.id)}"
      style="border:0;cursor:pointer">${icon('alert-triangle', 16)}出口变化 ${Number(r.count)}</button>`;
  }

  /* 出口 IP / 时区对齐校验 + 出口国家变化历史（risk-check / risk-events 的 UI 入口）。 */
  function openRiskModal(windowId, reload) {
    import('../ui.js').then(({ openModal }) => {
      openModal({
        title: '出口 IP 与时区对齐',
        sub: '经当前窗口绑定代理探测出口 IP 与时区，校验是否与窗口声明的时区/语言一致；不会在代理失败时直连泄漏真实 IP。',
        size: 'md',
        body: `<div class="panel" id="rk-align" aria-live="polite">
                 <div class="panel__body"><p class="muted" style="font-size:var(--text-small)">正在经绑定代理探测出口 IP 与时区…</p></div>
               </div>
               <div class="panel mt4">
                 <div class="panel__head"><span class="panel__title">出口归属地变化历史</span></div>
                 <div class="panel__body" id="rk-body" aria-busy="true"><p class="muted" style="font-size:var(--text-small)">读取中…</p></div>
               </div>`,
        foot: `<button class="btn" type="button" data-close>关闭</button>
               <button class="btn" type="button" id="rk-check">${icon('refresh-cw', 16)}<span>仅校验</span></button>
               <button class="btn btn--primary" type="button" id="rk-align-btn">${icon('globe', 16)}<span>一键对齐时区</span></button>`,
        onMount: ({ root }) => {
          const alignEl = root.querySelector('#rk-align');
          const body = root.querySelector('#rk-body');
          let probeSeq = 0;

          const draw = async () => {
            try {
              const d = await api.riskEvents(windowId);
              const rows = (d && d.events) || [];
              if (!rows.length) {
                body.innerHTML = `<p class="muted" style="font-size:var(--text-small)">还没有记录到出口变化（首次检测只记基线，不算变化）。</p>`;
                return;
              }
              body.innerHTML = `<table class="table">
                <thead><tr><th>时间</th><th>从</th><th>到</th><th class="c-hide-sm">出口 IP</th></tr></thead>
                <tbody>${rows.slice().reverse().map((e) => `<tr>
                  <td class="mono muted">${esc(fmtRiskTime(e.at))}</td>
                  <td class="mono">${esc(e.from || '—')}</td>
                  <td class="mono">${esc(e.to || '—')}</td>
                  <td class="mono muted c-hide-sm">${esc(e.exitIp || '—')}</td>
                </tr>`).join('')}</tbody></table>`;
            } catch (err) {
              body.innerHTML = `<p class="muted" style="font-size:var(--text-small)">读取失败：${esc(String(err && err.message ? err.message : err))}</p>`;
            }
          };

          const drawAlign = (r) => {
            const data = r || {};
            const probed = Boolean(data.checked && !data.error);
            const tzTag = probed
              ? (data.timezoneMatch
                  ? `<span class="tag tag--plain">${icon('check-circle', 16)}时区一致</span>`
                  : `<span class="tag tag--warn">${icon('alert-triangle', 16)}时区不一致</span>`)
              : `<span class="tag tag--plain">${icon('info', 16)}未校验</span>`;
            const localeTag = probed
              ? (data.localeMatch
                  ? `<span class="tag tag--plain">${icon('check-circle', 16)}语言一致</span>`
                  : `<span class="tag tag--warn">${icon('alert-triangle', 16)}语言不一致</span>`)
              : `<span class="tag tag--plain">${icon('info', 16)}未校验</span>`;
            const overallTag = !probed
              ? ''
              : (data.timezoneMatch && data.localeMatch
                  ? `<span class="tag tag--plain">${icon('check-circle', 16)}已对齐</span>`
                  : `<span class="tag tag--warn">${icon('alert-triangle', 16)}未完全对齐</span>`);
            const geo = [data.country, data.city, data.isp].filter((v) => v != null && String(v).trim() !== '').map(String);
            const canForce = !data.aligned && data.checked && !data.error && !data.timezoneMatch
              && (data.timezoneManual || data.autoTimezoneFromProxy === false);

            alignEl.innerHTML = `
              <div class="panel__head">
                <span class="panel__title">出口与时区对齐状态</span>
                <span class="grow"></span>
                ${overallTag}
              </div>
              <div class="panel__body">
                <dl class="kv">
                  <dt>出口 IP</dt><dd>${esc(data.exitIp || '—')}</dd>
                  ${geo.length ? `<dt>国家 / 城市 / ISP</dt><dd>${esc(geo.join(' / '))}</dd>` : ''}
                  <dt>出口时区 / 窗口时区</dt>
                  <dd><div class="row">
                    <span class="mono">${esc(data.exitTimezone || '—')}</span>
                    <span class="muted">vs</span>
                    <span class="mono">${esc(data.declaredTimezone || '—')}</span>
                    ${tzTag}
                  </div></dd>
                  <dt>窗口语言</dt>
                  <dd><div class="row">
                    <span class="mono">${esc(data.declaredLocale || '—')}</span>
                    ${localeTag}
                  </div></dd>
                  ${data.timezoneManual || data.autoTimezoneFromProxy === false
                    ? `<dt>时区设置</dt><dd><span class="muted" style="font-family:inherit">${esc([
                        data.timezoneManual ? '手工设置时区' : '',
                        data.autoTimezoneFromProxy === false ? '已关闭自动对齐' : ''
                      ].filter(Boolean).join(' · '))}</span></dd>`
                    : ''}
                </dl>
                ${data.restartRequired ? `<div class="row mt2"><span class="tag tag--warn" role="status">${icon('alert-triangle', 16)}已更新配置，窗口正在运行，重启后生效</span></div>` : ''}
                ${data.warning ? `<div class="row mt2"><span class="tag tag--warn">${icon('alert-triangle', 16)}${data.baseline ? `首次记录出口归属地：${esc(data.warning.to || data.to || '')}` : `出口国家变化：${esc(data.warning.from || data.from || '?')} → ${esc(data.warning.to || data.to || '?')}`}</span></div>` : ''}
                ${data.alignNote ? `<p class="help mt2">${esc(String(data.alignNote))}</p>` : ''}
                ${!probed && !data.error ? `<p class="help mt2">本次未完成出口探测（请确认窗口已绑定代理且当前不是直连模式）。</p>` : ''}
                ${data.error ? `<div class="errorbox mt2" style="margin-bottom:0">${icon('alert-triangle', 20)}
                  <div class="grow"><div class="errorbox__title">出口探测失败</div>
                  <div class="errorbox__desc">${esc(String(data.error))}</div></div></div>` : ''}
                ${canForce ? `<div class="row mt4">
                  <button class="btn btn--sm" type="button" id="rk-force-align">强制对齐（覆盖手工设置）</button>
                  <span class="help">将清除手工时区标记并恢复按代理自动对齐</span>
                </div>` : ''}
              </div>`;
          };

          const runProbe = async (opts) => {
            const seq = ++probeSeq;
            alignEl.setAttribute('aria-busy', 'true');
            let r = null;
            try {
              r = await api.riskCheck(windowId, opts || {});
            } catch (err) {
              if (seq !== probeSeq || !document.body.contains(alignEl)) return;
              alignEl.removeAttribute('aria-busy');
              const msg = String(err && err.message ? err.message : err);
              drawAlign({ checked: false, error: msg });
              toast('检测失败', { desc: msg, type: 'error' });
              return;
            }
            if (seq !== probeSeq || !document.body.contains(alignEl)) return;
            alignEl.removeAttribute('aria-busy');
            drawAlign(r || {});

            if (r && (r.aligned || r.localeRepaired || r.warning || r.baseline)) {
              if (typeof reload === 'function') reload();
            }
            if (document.body.contains(body)) await draw();

            if (!document.body.contains(alignEl)) return;
            if (!r) return;
            if (r.error) {
              toast('出口探测失败', { desc: String(r.error), type: 'error' });
            } else if (r.restartRequired) {
              toast('已更新配置，重启后生效', {
                desc: ['窗口正在运行，重启后生效', r.alignNote || ''].filter(Boolean).join(' · '),
                type: 'info'
              });
            } else if (r.aligned || r.localeRepaired) {
              const parts = [];
              if (r.aligned) parts.push(`时区 ${r.declaredTimezone || r.exitTimezone || ''}`.trim());
              if (r.localeRepaired) parts.push(`语言已调整为 ${r.declaredLocale || ''}`.trim());
              toast(r.aligned ? '出口时区已对齐' : '窗口语言已对齐', {
                desc: [parts.join(' · '), r.alignNote || ''].filter(Boolean).join(' · ') || '时区与语言配置已更新',
                type: 'ok'
              });
            } else if (r.warning && !r.baseline) {
              toast('出口国家变化', { desc: `${r.warning.from || r.from || '?'} → ${r.warning.to || r.to || '?'}`, type: 'error' });
            } else if (!r.checked) {
              toast('未执行出口探测', { desc: r.alignNote || '请确认窗口已绑定代理且未处于直连模式', type: 'info' });
            } else if (!r.timezoneMatch || !r.localeMatch) {
              const diff = [];
              if (!r.timezoneMatch) diff.push(`出口时区 ${r.exitTimezone || '?'} vs 窗口时区 ${r.declaredTimezone || '?'}`);
              if (!r.localeMatch) diff.push(`窗口语言 ${r.declaredLocale || '?'} 与出口不匹配`);
              toast('时区或语言不一致', { desc: diff.join('；'), type: 'info' });
            } else {
              toast('校验完成：时区与语言一致', {
                desc: [r.exitIp ? `出口 ${r.exitIp}` : '', r.exitTimezone || ''].filter(Boolean).join(' · ') || '无需改动',
                type: 'ok'
              });
            }
          };

          draw();
          runProbe({ force: true, align: false });

          alignEl.addEventListener('click', (e) => {
            const forceBtn = e.target.closest('#rk-force-align');
            if (!forceBtn) return;
            withLoading(forceBtn, () => runProbe({ force: true, align: true, overrideManual: true }))();
          });

          root.querySelector('#rk-check').addEventListener('click', (ev) => {
            const btn = ev.currentTarget;
            withLoading(btn, () => runProbe({ force: true, align: false }))();
          });
          root.querySelector('#rk-align-btn').addEventListener('click', (ev) => {
            const btn = ev.currentTarget;
            withLoading(btn, () => runProbe({ force: true, align: true }))();
          });
        }
      });
    });
  }

  /* 列表加载后的一次性 IP 变化通知：只对 ipChangeNoticeSwitch === true 的环境弹，
     同一环境同一条 last 只弹一次（sessionStorage 记账），换页面回来不重复骚扰。 */
  const NOTICE_KEY = 'whorl.ipNoticeSeen';
  function noticeSeen(id, at) {
    try {
      const raw = sessionStorage.getItem(NOTICE_KEY);
      const map = raw ? JSON.parse(raw) : {};
      return map[id] === String(at || '');
    } catch (e) { return false; }
  }
  function markNoticeSeen(id, at) {
    try {
      const raw = sessionStorage.getItem(NOTICE_KEY);
      const map = raw ? JSON.parse(raw) : {};
      map[id] = String(at || '');
      sessionStorage.setItem(NOTICE_KEY, JSON.stringify(map));
    } catch (e) { /* 隐私模式写不进就每次都弹，可接受 */ }
  }

  function notifyIpChanges(rows) {
    const hits = rows.filter((w) => w.ipChangeNoticeSwitch === true
      && w.risk && Number(w.risk.count) > 0 && w.risk.last
      && !noticeSeen(w.id, w.risk.last.at));
    hits.slice(0, 3).forEach((w) => {
      const l = w.risk.last;
      toast('IP 归属地变化', {
        desc: `${w.name}：${l.from || '?'} → ${l.to || '?'}`,
        type: 'error'
      });
      markNoticeSeen(w.id, l.at);
    });
    if (hits.length > 3) {
      toast(`另有 ${hits.length - 3} 个环境出口变化`, { desc: '状态列有「出口变化」标记，悬停看详情', type: 'error' });
    }
  }

  function actionsCell(w) {
    return `<span class="row-actions">
      <button class="icon-btn icon-btn--sm" type="button" data-act="open" data-id="${w.id}" aria-label="打开 ${esc(w.name)}" title="打开">${icon('play', 16)}</button>
      <button class="icon-btn icon-btn--sm" type="button" data-act="edit" data-id="${w.id}" aria-label="编辑 ${esc(w.name)}" title="编辑">${icon('pencil', 16)}</button>
      <button class="icon-btn icon-btn--sm" type="button" data-act="copy" data-id="${w.id}" aria-label="复制 ${esc(w.name)}" title="复制">${icon('copy', 16)}</button>
      <button class="icon-btn icon-btn--sm" type="button" data-act="align-exit" data-id="${w.id}" aria-label="校验/对齐出口 ${esc(w.name)}" title="校验/对齐出口">${icon('globe', 16)}</button>
      <button class="icon-btn icon-btn--sm" type="button" data-act="more" data-id="${w.id}" aria-label="更多操作 ${esc(w.name)}" title="更多">${icon('more-horizontal', 16)}</button>
    </span>`;
  }

  function buildTable(rows, mobileOnly) {
    const wrap = document.createElement('div');
    wrap.className = 'panel panel__body--flush';
    wrap.dataset.mobile = mobileOnly ? 'only' : 'desk';
    const allChecked = rows.every((w) => filterState.selected.has(w.id));
    const someChecked = rows.some((w) => filterState.selected.has(w.id));
    wrap.innerHTML = `
      <div class="table-wrap">
        <table class="table">
          <thead>
            <tr>
              <th class="c-check"><input class="chk" type="checkbox" id="chk-all" aria-label="全选当前列表" ${allChecked ? 'checked' : ''}></th>
              <th class="c-seq">序号</th>
              <th>窗口标题 / 备注</th>
              <th>分组</th>
              <th class="c-hide-md">操作系统</th>
              <th class="c-hide-md">内核</th>
              <th>代理</th>
              <th>指纹摘要</th>
              <th class="c-hide-md">最后打开</th>
              <th class="c-status">状态</th>
              <th class="c-actions">操作</th>
            </tr>
          </thead>
          <tbody>
            ${rows.map((w) => `
              <tr data-id="${w.id}" data-selected="${filterState.selected.has(w.id)}">
                <td class="c-check"><input class="chk" type="checkbox" data-row="${w.id}" ${filterState.selected.has(w.id) ? 'checked' : ''} aria-label="选择 ${esc(w.name)}"></td>
                <td class="c-seq num">${String(w.seq).padStart(2, '0')}</td>
                <td class="c-name">
                  <div class="cell-name">
                    <span class="cell-name__t">${esc(w.name)}${w.status === 'error' ? ` <span class="tag tag--accent">${icon('alert-triangle', 16)}风险</span>` : ''}${profileModeTag(w)}</span>
                    <span class="cell-name__r">${esc(w.remark || '无备注')}</span>
                  </div>
                </td>
                <td><span class="tag tag--plain">${esc(w.group ? w.group.name : '未分组')}</span></td>
                <td class="c-hide-md"><span class="mono" style="font-size:var(--text-micro)">${esc(w.osVersion)}</span></td>
                <td class="c-hide-md"><span class="mono" style="font-size:var(--text-micro)">${esc(w.coreVersion)}</span><br><span class="cell-sub">${esc(w.coreType)}</span></td>
                <td class="c-proxy">${proxyCell(w)}</td>
                <td>${fpCell(w)}</td>
                <td class="c-hide-md c-time"><span class="mono" style="font-size:var(--text-micro)">${esc(fmtTime(w.lastOpenAt))}</span></td>
                <td class="c-status">
                  <span class="status-stack">
                    <span class="status-cell ${w.status === 'running' ? 'status-cell--running' : ''}">
                      <span class="dot dot--${w.status}"></span>
                      <span class="status-cell__t">${esc(statusText[w.status] || w.status)}</span>
                    </span>
                    ${injectionLostTag(w)}${fallbackTag(w)}${riskTag(w)}
                  </span>
                </td>
                <td class="c-actions">${actionsCell(w)}</td>
              </tr>`).join('')}
          </tbody>
        </table>
      </div>`;

    const all = wrap.querySelector('#chk-all');
    all.indeterminate = someChecked && !allChecked;
    all.addEventListener('change', () => {
      rows.forEach((w) => { if (all.checked) filterState.selected.add(w.id); else filterState.selected.delete(w.id); });
      renderBody();
    });
    wrap.addEventListener('click', onRowClick);
    wrap.addEventListener('change', (e) => {
      const id = e.target.dataset.row;
      if (!id) return;
      if (e.target.checked) filterState.selected.add(id); else filterState.selected.delete(id);
      const tr = wrap.querySelector(`tr[data-id="${id}"]`);
      if (tr) tr.dataset.selected = String(e.target.checked);
      renderBatch();
    });
    return wrap;
  }

  function buildCards(rows, mobileOnly) {
    const el = document.createElement("div");
    el.className = mobileOnly ? "cards dv-cards-mobile" : "cards";
    el.innerHTML = rows.map((w) => `
      <article class="card" data-id="${w.id}" data-selected="${filterState.selected.has(w.id)}">
        <div class="card__top">
          <input class="chk" type="checkbox" data-row="${w.id}" ${filterState.selected.has(w.id) ? 'checked' : ''} aria-label="选择 ${esc(w.name)}">
          <div class="grow">
            <div class="card__name">${esc(w.name)}</div>
            <div class="card__remark">#${String(w.seq).padStart(2, '0')} · ${esc(w.remark || '无备注')}</div>
          </div>
          <span class="status-cell ${w.status === 'running' ? 'status-cell--running' : ''}">
            <span class="dot dot--${w.status}"></span>
          </span>
          ${injectionLostTag(w)}${fallbackTag(w)}${riskTag(w)}
        </div>
        <dl class="card__meta">
          <dt>分组</dt><dd>${esc(w.group ? w.group.name : '未分组')}</dd>
          <dt>系统</dt><dd>${esc(w.osVersion)}</dd>
          <dt>内核</dt><dd>${esc(w.coreVersion)}${String(w.profileMode || '').toLowerCase() === 'daily' ? ' · Daily' : ''}</dd>
          <dt>代理</dt><dd>${w.proxy ? esc(w.proxy.flag + ' ' + (w.proxy.exitIp || w.proxy.host) + ' · ' + w.proxy.country) : '直连'}</dd>
          <dt>指纹</dt><dd>${esc(((w.brand || '').trim() || 'Chrome') + ' · ' + (w.osType === 'macos' ? 'MacIntel' : w.osType === 'linux' ? 'Linux' : 'Win32'))}</dd>
          <dt>最后</dt><dd>${esc(fmtTime(w.lastOpenAt))}</dd>
        </dl>
        <div class="card__foot">${actionsCell(w)}</div>
      </article>`).join('');
    el.addEventListener('click', onRowClick);
    el.addEventListener('change', (e) => {
      const id = e.target.dataset.row;
      if (!id) return;
      if (e.target.checked) filterState.selected.add(id); else filterState.selected.delete(id);
      const card = el.querySelector(`.card[data-id="${id}"]`);
      if (card) card.dataset.selected = String(e.target.checked);
      renderBatch();
    });
    return el;
  }

  async function onRowClick(e) {
    // 出口变化标签是独立入口（不是行内动作），要先于 [data-act] 判定 ——
    // 它渲染在状态列里，与 [data-act] 按钮同属一行。
    const riskEl = e.target.closest('[data-risk]');
    if (riskEl) {
      e.stopPropagation();
      openRiskModal(riskEl.dataset.risk, load);
      return;
    }
    const btn = e.target.closest('[data-act]');
    if (!btn) return;
    const id = btn.dataset.id;
    const row = filterState.rows.find((w) => w.id === id);
    if (!row) return;
    const act = btn.dataset.act;

    if (act === 'open') {
      await withLoading(btn, async () => {
        try {
          if (row.status === 'running') {
            await api.closeWindow(id);
            toast('已关闭窗口', { desc: row.name, type: 'ok' });
          } else {
            const r = await api.openWindow(id);
            const cdpLabel = Number(r && r.port) > 0 ? `调试端口 ${r.port}` : '零 CDP 生产模式';
            toast('内核已启动', { desc: `${row.name} · pid ${r.pid} · ${cdpLabel}`, type: 'ok' });
          }
          await load();
        } catch (err) {
          toast('操作失败', { desc: String(err.message || err), type: 'error' });
        }
      })();
      return;
    }
    if (act === 'edit') {
      const r = await openWindowForm(id);
      if (r) load();
      return;
    }
    if (act === 'copy') {
      try {
        const copy = Object.assign({}, row);
        delete copy.proxy; delete copy.group;
        copy.name = row.name + '-副本';
        copy.status = 'stopped';
        copy.lastOpenAt = null;
        await api.createWindow(copy);
        toast('已复制环境', { desc: copy.name + ' · 指纹逐字段沿用源环境', type: 'ok' });
        load();
      } catch (err) {
        toast('复制失败', { desc: String(err.message || err), type: 'error' });
      }
      return;
    }
    if (act === 'align-exit') {
      openRiskModal(id, load);
      return;
    }
    if (act === 'more') {
      openMenu(btn, [
        { label: '环境' },
        { text: '读取启动参数', icon: 'terminal', onSelect: () => openArgsModal(id) },
        { text: '校验实际指纹', icon: 'shield', onSelect: () => openVerifyModal(id) },
        { text: '校验/对齐出口', icon: 'globe', onSelect: () => openRiskModal(id, load) },
        { text: '重新随机指纹', icon: 'shuffle', onSelect: () => openResetModal([id], load) },
        '-',
        { text: '移动到分组', icon: 'folder', onSelect: () => openMoveModal([id], load) },
        { text: '删除窗口', icon: 'trash', danger: true, onSelect: () => openDeleteModal([id], row.name, load) }
      ]);
    }
  }

  function renderBatch() {
    const host = root.querySelector('#w-batch');
    if (!host) return;
    const n = filterState.selected.size;
    host.innerHTML = '';
    if (!n) return;
    const bar = document.createElement('div');
    bar.className = 'batchbar';
    bar.setAttribute('role', 'region');
    bar.setAttribute('aria-label', '批量操作');
    bar.innerHTML = `
      <span class="batchbar__count">已选 <b>${n}</b> 个</span>
      <span class="batchbar__sep"></span>
      <button class="btn btn--sm" type="button" data-b="open">${icon('play', 16)}<span>打开</span></button>
      <button class="btn btn--sm" type="button" data-b="close">${icon('square', 16)}<span>关闭</span></button>
      <button class="btn btn--sm" type="button" data-b="reset">${icon('refresh-cw', 16)}<span>重置指纹</span></button>
      <button class="btn btn--sm" type="button" data-b="move">${icon('folder', 16)}<span>移动到分组</span></button>
      <button class="btn btn--sm" type="button" data-b="delete">${icon('trash', 16)}<span>删除</span></button>
      <span class="batchbar__sep"></span>
      <button class="icon-btn icon-btn--sm" type="button" data-b="clear" aria-label="取消选择">${icon('x', 16)}</button>`;
    bar.addEventListener('click', async (e) => {
      const b = e.target.closest('[data-b]');
      if (!b) return;
      const ids = Array.from(filterState.selected);
      const what = b.dataset.b;
      if (what === 'clear') { filterState.selected.clear(); renderBody(); return; }
      if (what === 'reset') { openResetModal(ids, load); return; }
      if (what === 'delete') { openDeleteModal(ids, ids.length + ' 个环境', load); return; }
      if (what === 'move') { openMoveModal(ids, load); return; }
      if (what === 'open' || what === 'close') {
        await withLoading(b, async () => {
          let ok = 0;
          for (const id of ids) {
            try {
              if (what === 'open') await api.openWindow(id);
              else await api.closeWindow(id);
              ok += 1;
            } catch (err) { /* 单个失败不阻断整批 */ }
          }
          toast(what === 'open' ? '批量启动完成' : '批量关闭完成', {
            desc: `${ok}/${ids.length} 个环境执行成功`, type: ok === ids.length ? 'ok' : 'error'
          });
          filterState.selected.clear();
          await load();
        })();
      }
    });
    host.appendChild(bar);
  }

  document.body.dataset.viewReady = '1';
}

/* ── 批量创建 ── */
function openBatchModal(reload) {
  import('../ui.js').then(({ openModal }) => {
    openModal({
      title: '批量创建窗口',
      sub: '单次最多 20 个，一次提交后由服务端逐个创建（本页面不逐条刷新进度）',
      body: `
        <div class="fieldset__grid">
          <div class="field">
            <label class="field__label" for="b-count">数量</label>
            <input class="input input--mono" id="b-count" type="number" value="5" min="1" max="20">
            <div class="field__desc">单机版没有团队配额，本页单次上限 20 个</div>
          </div>
          <div class="field">
            <label class="field__label" for="b-prefix">名称前缀</label>
            <input class="input input--mono" id="b-prefix" value="FB-美国" autocomplete="off">
            <div class="field__desc">生成规则：前缀-两位序号，如 FB-美国-01</div>
          </div>
          <div class="field field--full">
            <span class="field__label">系统类型</span>
            <div class="radiocards">
              <label class="radiocard" data-checked="true"><input type="radio" name="bos" value="windows" checked><span class="radiocard__t">Windows</span><span class="radiocard__d">Win32 UA · NVIDIA GPU</span></label>
              <label class="radiocard"><input type="radio" name="bos" value="macos"><span class="radiocard__t">macOS</span><span class="radiocard__d">MacIntel UA · Apple GPU</span></label>
              <label class="radiocard"><input type="radio" name="bos" value="linux"><span class="radiocard__t">Linux</span><span class="radiocard__d">X11 UA · Mesa GPU</span></label>
            </div>
          </div>
        </div>
        <div id="b-progress" class="mt4" hidden>
          <div class="row" style="justify-content:space-between"><span class="muted">正在创建</span><span class="mono" id="b-count-label">0 / 0</span></div>
          <div class="progress mt2"><i id="b-bar" style="width:0%"></i></div>
        </div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go>开始创建</button>`,
      onMount: ({ root, close }) => {
        root.querySelectorAll('.radiocard').forEach((c) => {
          c.addEventListener('click', () => {
            root.querySelectorAll('.radiocard').forEach((x) => x.dataset.checked = String(x === c));
          });
        });
        root.querySelector('[data-go]').addEventListener('click', async (e) => {
          const btn = e.currentTarget;
          const count = Math.max(1, Math.min(20, Number(root.querySelector('#b-count').value) || 1));
          const prefix = root.querySelector('#b-prefix').value.trim() || 'WIN';
          const osType = root.querySelector('input[name="bos"]:checked').value;
          const box = root.querySelector('#b-progress');
          box.hidden = false;
          btn.disabled = true;
          btn.setAttribute('aria-busy', 'true');
          btn.innerHTML = '<span class="btn__spinner"></span><span>创建中</span>';
          const created = await api.batchCreate({ count, namePrefix: prefix, osType });
          root.querySelector('#b-bar').style.width = '100%';
          root.querySelector('#b-count-label').textContent = `${count} / ${count}`;
          await sleep(320);
          close();
          toast('批量创建完成', { desc: `已生成 ${created.length} 个环境，名称 ${prefix}-xx`, type: 'ok' });
          if (reload) reload();
        });
      }
    });
  });
}

/* ── 重置指纹 ── */
function openResetModal(ids, reload) {
  import('../ui.js').then(({ openModal }) => {
    openModal({
      title: '重置指纹',
      sub: `将为选中的 ${ids.length} 个窗口重新生成指纹。`,
      size: 'sm',
      body: `
        <p class="muted" style="font-size:var(--text-small);line-height:1.6">User Agent、WebGL、Canvas 等指纹字段将被随机值覆盖。已登录的站点可能因为指纹变化要求二次验证。</p>
        <div class="panel mt4"><div class="panel__body">
          <dl class="kv">
            <dt>受影响窗口</dt><dd>${ids.length} 个</dd>
            <dt>覆盖字段</dt><dd>userAgent / webGlFirm / webGlVersion / canvasSeed</dd>
            <dt>保持不变</dt><dd>代理绑定、分组、平台账号、Cookie</dd>
          </dl>
        </div></div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go>开始重置</button>`,
      onMount: ({ root, close }) => {
        root.querySelector('[data-go]').addEventListener('click', async (e) => {
          const btn = e.currentTarget;
          btn.disabled = true;
          btn.setAttribute('aria-busy', 'true');
          btn.innerHTML = '<span class="btn__spinner"></span><span>生成中</span>';
          let ok = 0;
          const failed = [];
          for (const id of ids) {
            try {
              await api.regenerate(id);
              ok += 1;
            } catch (err) {
              failed.push(`${id}: ${formatApiError(err)}`);
            }
          }
          close();
          const summary = failed.length
            ? `${ok}/${ids.length} 成功；失败 ${failed.length} 个（${failed[0]}${failed.length > 1 ? ' 等' : ''}）`
            : `${ok}/${ids.length} 个环境生成完成`;
          toast(failed.length ? '部分指纹重置失败' : '指纹已重置', { desc: summary, type: failed.length ? 'error' : 'ok' });
          if (reload) reload();
        });
      }
    });
  });
}

/* ── 分组管理（新建 / 改名 / 删除）──
 *
 * 这四条端点后端早就齐了（GET/POST /groups、PUT/DELETE /groups/{id}），
 * UI 之前只有"移动到分组"的下拉，于是分组建成什么样就永远是什么样
 * （改不了名、删不掉空分组）—— 空壳审计里"后端有、UI 没入口"的一条。
 *
 * 语义与后端一致：删除分组**不删环境**，只把那些窗口的 groupId 清空。 */
function openGroupsModal(reload) {
  import('../ui.js').then(({ openModal }) => {
    openModal({
      title: '管理分组',
      sub: '分组只影响筛选与显示；删除分组不会删除环境，环境会回到「未分组」。',
      size: 'sm',
      body: `<div class="field">
          <label class="field__label" for="g-name">新建分组</label>
          <div class="row">
            <input class="input grow" id="g-name" placeholder="例如：电商-美区" maxlength="40" autocomplete="off">
            <button class="btn btn--primary" type="button" id="g-add">新建</button>
          </div>
        </div>
        <div class="mt4" id="g-list" aria-busy="true"></div>`,
      foot: `<button class="btn" type="button" data-close>关闭</button>`,
      onMount: ({ root, close }) => {
        const list = root.querySelector('#g-list');
        const nameIn = root.querySelector('#g-name');

        const draw = () => {
          const groups = filterState.groups;
          if (!groups.length) {
            list.innerHTML = '<p class="muted" style="font-size:var(--text-small)">还没有分组。</p>';
            return;
          }
          list.innerHTML = groups.map((g) => `
            <div class="row" data-gid="${esc(g.id)}" style="padding:var(--s2) 0;border-bottom:1px solid var(--hair)">
              <input class="input grow mono" value="${esc(g.name)}" maxlength="40" aria-label="分组名">
              <span class="muted mono" style="font-size:var(--text-micro)">${g.count || 0} 个环境</span>
              <button class="btn btn--sm" type="button" data-act="save">保存</button>
              <button class="icon-btn icon-btn--sm" type="button" data-act="del" aria-label="删除分组">${icon('trash-2', 16)}</button>
            </div>`).join('');
        };
        draw();

        list.addEventListener('click', async (e) => {
          const btn = e.target.closest('[data-act]');
          if (!btn) return;
          const row = btn.closest('[data-gid]');
          const gid = row.dataset.gid;
          const name = row.querySelector('input').value.trim();
          if (btn.dataset.act === 'save') {
            if (!name) { toast('分组名不能为空', { type: 'error' }); return; }
            try {
              await api.updateGroup(gid, { name });
              toast('分组已改名', { desc: name, type: 'ok' });
              if (reload) await reload();
              draw();
            } catch (err) {
              toast('改名失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
            }
            return;
          }
          // 删除：先确认，再调后端。
          const okDel = await confirmDialog({
            title: '删除分组',
            desc: `删除分组「${name || gid}」。组内环境不会被删除，会回到「未分组」。`,
            okLabel: '删除', danger: true
          });
          if (!okDel) return;
          try {
            await api.deleteGroup(gid);
            toast('分组已删除', { desc: '组内环境已回到未分组', type: 'ok' });
            if (reload) await reload();
            draw();
          } catch (err) {
            toast('删除失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
          }
        });

        root.querySelector('#g-add').addEventListener('click', async () => {
          const name = nameIn.value.trim();
          if (!name) { toast('分组名不能为空', { type: 'error' }); return; }
          try {
            await api.createGroup(name);
            nameIn.value = '';
            toast('分组已创建', { desc: name, type: 'ok' });
            if (reload) await reload();
            draw();
          } catch (err) {
            toast('创建失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
          }
        });
        void close;
      }
    });
  });
}

/* ── 移动分组 ── */
function openMoveModal(ids, reload) {
  import('../ui.js').then(({ openModal }) => {
    const groups = filterState.groups;
    openModal({
      title: '移动到分组',
      sub: `将 ${ids.length} 个环境移动到目标分组`,
      size: 'sm',
      body: `<div class="field">
        <label class="field__label" for="m-group">目标分组</label>
        <div class="select-wrap" style="width:100%">
          <select id="m-group" style="width:100%">
            ${groups.map((g) => `<option value="${g.id}">${esc(g.name)}</option>`).join('')}
            <option value="">未分组</option>
          </select>
        </div>
        <div class="field__desc">只改这些窗口的 groupId；空分组不会自动删除，需要单独删除分组。</div>
      </div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go>移动</button>`,
      onMount: ({ root, close }) => {
        root.querySelector('[data-go]').addEventListener('click', async () => {
          const gid = root.querySelector('#m-group').value;
          for (const id of ids) await api.updateWindow(id, { groupId: gid });
          close();
          toast('已移动分组', { desc: `${ids.length} 个环境已更新`, type: 'ok' });
          if (reload) reload();
        });
      }
    });
  });
}

/* ── 删除 ──
 *
 * 后端 handleDeleteWindow 的真实顺序：判活 → 真活着就 Close → 归档 profile 到
 * <home>/archives/<id>-<yyyyMMdd-HHmmss>.tar.gz（跳过 Default/Cache、Default/Code Cache、
 * Default/GPUCache，不跟 symlink）→ 删 store 记录 → RemoveAll(profile 目录)。
 * 归档/删目录失败不阻塞删除，失败原因在响应的 archiveError / profileError 里。
 * 下面两句文案必须与这条链逐字对得上，别写「N 天内可恢复」这类后端没实现的话。 */
function baseName(p) {
  const s = String(p || '');
  const i = s.lastIndexOf('/');
  return i >= 0 ? s.slice(i + 1) : s;
}

function openDeleteModal(ids, label, reload) {
  confirmDialog({
    title: '删除环境',
    desc: `将删除 ${label}，其独立 user-data-dir 会先归档到 archives/ 再删除。Cookie、登录态与本地存储会一并丢失，操作不可撤销。`,
    okLabel: '删除',
    danger: true,
    note: '归档为 archives/<id>-<时间>.tar.gz（不含 Cache/Code Cache/GPUCache），可用它手工恢复环境数据'
  }).then(async (ok) => {
    if (!ok) return;
    let n = 0;
    const archived = [];
    const problems = [];
    for (const id of ids) {
      try {
        const r = await api.deleteWindow(id);
        n += 1;
        /* 读不到 archived 就按「无归档」算，不假装归档成功 */
        const p = r && typeof r.archived === 'string' ? r.archived : '';
        if (p) archived.push(p);
        if (r && r.archiveError) problems.push(r.archiveError);
        if (r && r.profileError) problems.push(r.profileError);
      } catch (e) { /* 继续 */ }
    }
    filterState.selected.clear();
    const archTxt = archived.length
      ? (archived.length === 1 ? baseName(archived[0]) : `${archived.length} 个包`)
      : '无归档';
    toast('已删除环境', {
      desc: `${n} 个环境已删除 · 归档 ${archTxt}`
        + (problems.length ? ` · ${problems.length} 处未完成（归档或删目录），详见服务端日志` : ''),
      type: problems.length ? 'error' : 'ok'
    });
    if (reload) reload();
  });
}

/* ── 启动参数 / 指纹校验 ── */
function openArgsModal(id) {
  import('../ui.js').then(({ openModal, copyText }) => {
    api.windowArgs(id).then((args) => {
      openModal({
        title: '启动参数',
        sub: '内核实际收到的命令行，仅本机可见',
        body: `<div class="code"><button class="btn btn--sm copy-btn" type="button" data-copy>${icon('copy', 16)}<span>复制</span></button>
          <pre><span class="code__prompt">$</span> chrome ${args.map((a) => esc(a)).join(' \\\n    ')}</pre></div>`,
        foot: `<button class="btn" type="button" data-close>关闭</button>`,
        onMount: ({ root }) => {
          root.querySelector('[data-copy]').addEventListener('click', () => copyText('chrome ' + args.join(' ')));
        }
      });
    });
  });
}

function openVerifyModal(id) {
  import('../ui.js').then(({ openModal }) => {
    api.verify(id).then((v) => {
      const rows = [
        ['navigator.userAgent', v.navigator.userAgent],
        ['navigator.platform', v.navigator.platform],
        ['hardwareConcurrency', String(v.navigator.hardwareConcurrency)],
        ['deviceMemory', String(v.navigator.deviceMemory) + ' GB'],
        ['maxTouchPoints', String(v.navigator.maxTouchPoints)],
        ['languages', v.navigator.languages.join(', ')],
        ['WebGL vendor', v.webgl.vendor],
        ['WebGL renderer', v.webgl.renderer],
        ['Intl timezone', v.timezone],
        ['WebRTC', v.webrtc]
      ];
      /* normVerify 把 core 的比对结果映射成 [{field, expected, actual, pass, hard, note}]；
         老版本/降级数据里可能只有 expected/actual 而没有 pass，这时按 expected !== actual 判。
         只有 pass === false（或没有 pass 且不相等）的行才进「不一致字段」。
         all 为空时不宣称"全部一致"——那是没有数据，不是比对通过。 */
      const all = Array.isArray(v.rows) ? v.rows : [];
      const failed = all.filter((r) => {
        if (!r) return false;
        if (typeof r.pass === 'boolean') return !r.pass;
        return String(r.expected) !== String(r.actual);
      });
      let failBlock;
      if (failed.length) {
        failBlock = `<div class="errorbox mt4" style="margin-bottom:0">${icon('alert-triangle', 20)}
             <div class="grow"><div class="errorbox__title">不一致字段 ${failed.length} / ${all.length}</div>
             <dl class="kv mt2">${failed.map((r) => `<dt>${esc(r.field)}</dt>
               <dd>期望 ${esc(r.expected)} · 实测 ${esc(r.actual)}${r.note ? ` · ${esc(r.note)}` : ''}</dd>`).join('')}</dl>
             </div></div>`;
      } else if (all.length) {
        failBlock = `<p class="help mt4">本次 ${all.length} 项比对全部一致。</p>`;
      } else {
        /* 没有 rows：离线演示数据本来就不做比对，降级到 mock 时同理。
           这里不许写"全部一致"——没有比对结果 != 比对通过。 */
        const offline = apiState.mockMode === 'on' || apiState.degraded;
        failBlock = `<p class="help mt4">本次没有逐项比对结果（${offline ? '离线演示数据不做比对' : '服务端未返回 rows'}），下面只有读回值，不构成"一致"的结论。</p>`;
      }
      openModal({
        title: '指纹校验',
        sub: '从运行中的内核读回实际值，与配置逐项比对',
        body: `<dl class="kv">${rows.map(([k, val]) => `<dt>${esc(k)}</dt><dd>${esc(val)}</dd>`).join('')}</dl>
               ${failBlock}
               <p class="help mt2">校验时间 ${esc(v.checkedAt)}；校验发现问题时，本节会列出不一致的字段；窗口列表不额外做风险标记。</p>`,
        foot: `<button class="btn" type="button" data-close>关闭</button>`
      });
    }).catch((e) => toast('校验失败', { desc: formatApiError(e), type: 'error' }));
  });
}

/* ── 导入 / 导出（窗口级 tar.gz，按 8 项开关过滤类型） ── */

const TYPES = api.EXPORT_TYPES;

function selectedWindows() {
  return filterState.rows.filter((w) => filterState.selected.has(w.id));
}

function typeLabel(name) {
  const t = TYPES.find((x) => x.name === name);
  return t ? t.label : name;
}

function typeNames(text) {
  return String(text || '').split(',').map((s) => s.trim()).filter(Boolean);
}

function saveBlob(blob, filename) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.style.display = 'none';
  document.body.appendChild(a);
  a.click();
  a.remove();
  /* 立刻 revoke 会让部分浏览器拿到空文件，延后一拍 */
  setTimeout(() => URL.revokeObjectURL(url), 4000);
}

function openImportModal(reload) {
  import('../ui.js').then(({ openModal }) => {
    const picked = selectedWindows();
    if (!picked.length) {
      toast('先在列表里选中一个环境', { desc: '导入是窗口级操作，包里的数据会写进选中的那个环境。', type: 'error' });
      return;
    }
    const target = picked[0];

    openModal({
      title: '导入环境数据',
      sub: `目标环境 ${target.name} · 读取 tar.gz 后按包内类型写回该环境目录`,
      size: 'sm',
      body: `
        <label class="field__label" for="imp-file">选择本机导出的 tar.gz</label>
        <input class="input" id="imp-file" type="file" accept=".gz,.tgz,application/gzip" style="padding-top:8px">
        <p class="help mt2">包内只包含导出时开关为开的类型；未包含的类型保持目标环境现状不变。</p>
        <p class="help mt2">目标环境必须处于关闭状态：运行中的内核正持着 Cookies / Login Data / Local Storage 的锁，导入会被拒绝（409 already_running）。请先关闭该环境再导入。</p>
        <div id="imp-out" class="mt4" hidden></div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go>开始导入</button>`,
      onMount: ({ root, close }) => {
        root.querySelector('[data-go]').addEventListener('click', async (e) => {
          const btn = e.currentTarget;
          const file = root.querySelector('#imp-file').files[0];
          const out = root.querySelector('#imp-out');
          if (!file) { toast('没有选择文件', { desc: '先选一个 .tar.gz 再导入。', type: 'error' }); return; }
          btn.disabled = true;
          btn.setAttribute('aria-busy', 'true');
          btn.innerHTML = '<span class="btn__spinner"></span><span>导入中</span>';
          try {
            const buf = await file.arrayBuffer();
            const r = await api.importWindow(target.id, buf);
            const imported = Object.keys(r.types || {});
            close();
            toast('导入完成', {
              desc: `${target.name} · ${r.files || 0} 个文件 · 类型 ${imported.length} 类`
                + (r.skipped ? ` · 跳过 ${r.skipped} 类` : ''),
              type: 'ok'
            });
            if (reload) reload();
          } catch (err) {
            btn.disabled = false;
            btn.removeAttribute('aria-busy');
            btn.innerHTML = '开始导入';
            if (out) {
              out.hidden = false;
              out.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
                <div class="grow"><div class="errorbox__title">导入失败</div>
                <div class="errorbox__desc">${esc(String(err && err.message ? err.message : err))}</div></div></div>`;
            }
            toast('导入失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
          }
        });
      }
    });
  });
}

function openExportModal() {
  import('../ui.js').then(({ openModal }) => {
    /* 有勾选就导出勾选的；没勾选就导出列表里全部，弹窗会写明是哪些。 */
    const sel = selectedWindows();
    const picked = sel.length ? sel : filterState.rows.slice();
    if (!picked.length) {
      toast('没有可导出的环境', { desc: '列表为空，先创建或导入环境。', type: 'error' });
      return;
    }
    const first = picked[0];
    const def = new Set(api.defaultExportTypes(first));

    openModal({
      title: picked.length > 1 ? `导出 ${picked.length} 个环境` : `导出 ${first.name}`,
      sub: (sel.length ? '每个环境打一个 tar.gz；只包含下面勾选的类型'
        : '未勾选环境，将导出列表全部 ' + picked.length + ' 个；只包含下面勾选的类型'),
      size: 'sm',
      body: `
        <div class="row mb2">
          <span class="field__label">包含类型</span>
          <span class="grow"></span>
          <button class="btn btn--sm" type="button" data-all="1">全选</button>
          <button class="btn btn--sm" type="button" data-all="0">全不选</button>
        </div>
        <div class="switch-grid" id="exp-types">
          ${TYPES.map((t) => `<label class="switch-row">
            <input class="chk" type="checkbox" data-type="${t.name}" ${def.has(t.name) ? 'checked' : ''}>
            <span class="switch-row__text"><span class="switch__t">${esc(t.label)}</span>
            <span class="switch-row__d mono">${esc(t.name)}</span></span>
          </label>`).join('')}
        </div>
        <p class="help mt4">默认按${picked.length > 1 ? '第一个选中环境' : '该环境'}的 8 项开关预勾；关掉的类型在服务端会被跳过，并在 <code>X-Whorl-Skipped</code> 里列出。</p>
        <div id="exp-out" class="mt4" hidden></div>`,
      foot: `<button class="btn" type="button" data-close>取消</button>
             <button class="btn btn--primary" type="button" data-go>打包导出</button>`,
      onMount: ({ root, close }) => {
        root.querySelectorAll('[data-all]').forEach((b) => {
          b.addEventListener('click', () => {
            const on = b.dataset.all === '1';
            root.querySelectorAll('input[data-type]').forEach((c) => { c.checked = on; });
          });
        });

        root.querySelector('[data-go]').addEventListener('click', async (e) => {
          const btn = e.currentTarget;
          const checks = Array.from(root.querySelectorAll('input[data-type]'));
          const types = checks.filter((c) => c.checked).map((c) => c.dataset.type);
          const out = root.querySelector('#exp-out');
          if (!types.length) {
            toast('没有选择类型', { desc: '至少勾一类，否则导出包是空的。', type: 'error' });
            return;
          }
          btn.disabled = true;
          btn.setAttribute('aria-busy', 'true');
          btn.innerHTML = '<span class="btn__spinner"></span><span>打包中</span>';

          const skipped = new Set();
          const notes = new Set();
          let done = 0;
          const failed = [];
          try {
            for (const w of picked) {
              try {
                const r = await api.exportWindow(w.id, types);
                saveBlob(r.blob, r.filename);
                /* 连续触发多个下载会被浏览器当成自动下载拦截，隔一拍再下一个 */
                if (picked.length > 1) await sleep(250);
                typeNames(r.headers && r.headers.skipped).forEach((n) => skipped.add(n));
                if (r.headers && r.headers.note) notes.add(r.headers.note);
                done += 1;
              } catch (err) {
                failed.push(`${w.name}: ${String(err && err.message ? err.message : err)}`);
              }
            }
            close();
            if (!done) throw new Error(failed[0] || '全部导出失败');
            const skipTxt = skipped.size ? ` · 跳过 ${skipped.size} 类（因开关关闭：${Array.from(skipped).map(typeLabel).join('、')}）` : '';
            toast(`导出 ${done} 个环境${skipTxt}`, {
              desc: [
                notes.size ? Array.from(notes).join('；') : '',
                failed.length ? `${failed.length} 个失败：${failed[0]}` : ''
              ].filter(Boolean).join(' · '),
              type: failed.length ? 'error' : 'ok'
            });
          } catch (err) {
            btn.disabled = false;
            btn.removeAttribute('aria-busy');
            btn.innerHTML = '打包导出';
            if (out) {
              out.hidden = false;
              out.innerHTML = `<div class="errorbox" style="margin:0">${icon('alert-triangle', 20)}
                <div class="grow"><div class="errorbox__title">导出失败</div>
                <div class="errorbox__desc">${esc(String(err && err.message ? err.message : err))}</div></div></div>`;
            }
            toast('导出失败', { desc: String(err && err.message ? err.message : err), type: 'error' });
          }
        });
      }
    });
  });
}
