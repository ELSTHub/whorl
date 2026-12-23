/* app.js — 壳层 + hash 路由 + 全局交互。 */

import { icon } from './icons.js';
import { api, state, isMock, setWorkspace, setRole, initHostConnection } from './api.js';
import { maybeShowKernelOnboarding } from './onboarding.js';
import { $, $$, esc, toast, openMenu, initMisc } from './ui.js';
import { renderWindows } from './views/windows.js';
import { renderProxies } from './views/proxies.js';
import { renderNetwork } from './views/network.js';
import { renderSync } from './views/sync.js';
import { renderKernel } from './views/kernel.js';
import { renderApi } from './views/api.js';
import { renderSettings } from './views/settings.js';
import { renderExtensions } from './views/extensions.js';
import { renderAccounts } from './views/accounts.js';
import { renderRpa } from './views/rpa.js';
import { renderWorkspaces } from './views/workspaces.js';
import { renderUpdates } from './views/updates.js';
import { renderAgent } from './views/agent.js';
import { renderMail } from './views/mail.js';
import { openWindowForm } from './views/window-form.js';

window.__errs = [];
window.addEventListener('error', (e) => window.__errs.push(String(e.message)));
window.addEventListener('unhandledrejection', (e) => window.__errs.push('reject: ' + String(e.reason && e.reason.message ? e.reason.message : e.reason)));

const ROUTES = [
  { path: 'windows', label: '窗口管理', ico: 'monitor', group: '环境', render: renderWindows },
  { path: 'windows/new', label: '新建窗口', ico: 'plus', group: '环境', render: null },
  { path: 'proxies', label: '代理中心', ico: 'network', group: '资源', render: renderProxies },
  { path: 'network', label: '网络设置', ico: 'globe', group: '资源', render: renderNetwork },
  { path: 'extensions', label: '扩展市场', ico: 'puzzle', group: '资源', render: renderExtensions },
  { path: 'accounts', label: '账号池', ico: 'users', group: '资源', render: renderAccounts },
  { path: 'sync', label: '多窗口同步', ico: 'layers', group: '自动化' },
  { path: 'kernel', label: '内核管理', ico: 'cpu', group: '自动化' },
  { path: 'rpa', label: 'RPA 脚本', ico: 'workflow', group: '自动化', render: renderRpa },
  { path: 'workspaces', label: '工作空间', ico: 'users', group: '团队', render: renderWorkspaces },
  { path: 'mail', label: '邮件收信', ico: 'inbox', group: '自动化', render: renderMail },
  { path: 'agent', label: 'Agent 接口', ico: 'zap', group: '接入', render: renderAgent },
  { path: 'updates', label: '版本更新', ico: 'download', group: '接入', render: renderUpdates },
  { path: 'api', label: '本机 OpenAPI', ico: 'terminal', group: '接入' },
  { path: 'settings', label: '设置', ico: 'settings', group: '接入' }
];

const LS_NAV = 'whorl.navCollapsed';
/* 与 app.css「窄屏强制图标栏」的断点保持一致 */
const NAV_NARROW = '(max-width: 1119px)';

const root = $('#app');
const viewHost = $('#view');
const navHost = $('#nav');

/* 折叠态唯一宿主是 .app（CSS 只认 .app[data-nav]）。这里在 <body> 解析完的最早时机就设好，
   连首帧都不带 --d2 过渡滑入。 */
function readNavPref() { return localStorage.getItem(LS_NAV) === '1'; }

function applyNavInstant(collapsed) {
  const a = document.getElementById('app');
  if (!a) return;
  const want = collapsed ? 'collapsed' : 'wide';
  if (a.dataset.nav === want) return;   /* index.html 的预置脚本已经设好，就不要再动 */
  a.classList.add('no-anim');
  a.dataset.nav = want;
  void a.offsetWidth;            /* 强制回流，让瞬切这一帧定下来 */
  requestAnimationFrame(() => a.classList.remove('no-anim'));
}

applyNavInstant(readNavPref());

function navCollapsed() { return root.dataset.nav === 'collapsed'; }

function isNarrowNav() { return window.matchMedia(NAV_NARROW).matches; }

/* 两处开关（#nav-toggle / #tb-nav）的 aria 状态始终跟着 dataset 走 */
function syncNavAria() {
  const collapsed = navCollapsed();
  const label = collapsed ? '展开侧边栏' : '折叠侧边栏';
  ['nav-toggle', 'tb-nav'].forEach((id) => {
    const b = document.getElementById(id);
    if (!b) return;
    b.setAttribute('aria-pressed', String(collapsed));
    b.setAttribute('aria-label', label);
  });
}

/* 唯一写入口：dataset + localStorage + aria 三处一起变，不留第二套状态 */
function setNavCollapsed(collapsed, persist = true) {
  root.dataset.nav = collapsed ? 'collapsed' : 'wide';
  if (persist) {
    try { localStorage.setItem(LS_NAV, collapsed ? '1' : '0'); } catch (e) { /* 存储不可用就算了 */ }
  }
  syncNavAria();
}

/* 窄屏由 CSS 强制图标栏，按钮此时不动状态、也不写 localStorage，免得两边打架 */
function toggleNav() {
  if (isNarrowNav()) return;
  setNavCollapsed(!navCollapsed());
}

function currentPath() {
  const h = location.hash.replace(/^#\/?/, '');
  if (!h) return 'windows';
  return h.split('?')[0].replace(/\/$/, '') || 'windows';
}

function navMarkup() {
  const groups = [];
  ROUTES.forEach((r) => {
    if (!groups.length || groups[groups.length - 1].name !== r.group) groups.push({ name: r.group, items: [] });
    groups[groups.length - 1].items.push(r);
  });
  return groups.map((g) => `
    <div class="nav__group-label">${esc(g.name)}</div>
    ${g.items.map((r) => `
      <a class="nav__link" href="#/${r.path}" data-path="${r.path}">
        ${icon(r.ico, 20)}
        <span class="nav__label">${esc(r.label)}</span>
        ${r.path === 'windows' ? '<span class="nav__count" id="nav-win-count">—</span>' : ''}
      </a>`).join('')}`).join('');
}

function renderNav() {
  navHost.innerHTML = `
    <div class="nav__brand">
      <span class="nav__mark">W</span>
      <span class="nav__name">Whorl</span>
      <span class="nav__ver">0.1.0</span>
    </div>
    <nav class="nav__list" aria-label="主导航">${navMarkup()}</nav>
    <div class="nav__foot">
      <button class="icon-btn" type="button" id="nav-toggle" aria-label="${navCollapsed() ? '展开侧边栏' : '折叠侧边栏'}" aria-pressed="${navCollapsed()}">${icon('panel-left', 16)}</button>
    </div>`;
  navHost.querySelector('#nav-toggle').addEventListener('click', toggleNav);
  syncNavAria();
}

function markActive(path) {
  $$('.nav__link', navHost).forEach((a) => {
    const p = a.dataset.path;
    const active = p === path || (path === 'windows/new' && p === 'windows') || (path.startsWith('windows/') && p === 'windows');
    if (active) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  });
}

function renderTopbar() {
  $('#topbar').innerHTML = `
    <button class="icon-btn" type="button" id="tb-nav" aria-label="${navCollapsed() ? '展开侧边栏' : '折叠侧边栏'}" aria-pressed="${navCollapsed()}">${icon('panel-left', 16)}</button>
    <button class="ws-picker" type="button" id="tb-ws">
      <span class="ws-picker__dot"></span>
      <span id="tb-ws-name">本机工作空间</span>
      <span class="ws-picker__meta" id="tb-ws-meta">/ — 环境</span>
      <span class="ws-picker__meta" id="tb-ws-role">owner</span>
      ${icon('chevron-down', 16)}
    </button>
    <span class="topbar__spacer"></span>
    <span class="tag tag--plain" id="tb-mode">—</span>
    <button class="icon-btn" type="button" id="tb-bell" aria-label="通知">${icon('bell', 16)}</button>
    <button class="who" type="button" id="tb-who" aria-label="用户菜单">
      <span class="who__avatar">N</span>
      <span class="who__name">Whorl</span>
      <span class="who__role">local</span>
      ${icon('chevron-down', 16)}
    </button>`;

  $('#tb-nav').addEventListener('click', toggleNav);
  syncNavAria();

  $('#tb-mode').innerHTML = '<span class="dot dot--running" style="margin-right:4px"></span>' + (state.mockMode === 'on' ? '离线演示' : '本机服务');

  /* 工作空间切换器：列表真从 GET /workspaces 读，选中项写入 state.workspace，
     后续所有请求带 X-Workspace 头 —— 切换之后列表由后端过滤，不是前端筛。
     环境数由 refreshBadge() 从后端读回来后填。 */
  $('#tb-ws').addEventListener('click', async (e) => {
    const anchor = e.currentTarget;
    let list = [];
    try {
      list = await api.listWorkspaces();
    } catch (err) {
      toast('工作空间列表读取失败', { desc: String(err.message || err), type: 'error' });
      return;
    }
    const items = [{ label: '切换工作空间' }];
    list.forEach((w) => {
      const cur = w.id === state.workspace;
      items.push({
        text: `${w.name}${cur ? ' · 当前' : ''}（${w.windows || 0} 环境）`,
        icon: cur ? 'check' : 'users',
        onSelect: async () => {
          if (cur) return;
          setWorkspace(w.id);
          toast('已切换工作空间', { desc: `${w.name} · ${w.windows || 0} 个环境`, type: 'ok' });
          await refreshBadge();
          renderTopbar();
          if (location.hash.replace(/^#\/?/, '').split('?')[0] === 'windows') {
            location.hash = '#/windows';
            route();
          } else {
            route();
          }
        }
      });
    });
    items.push('-');
    items.push({ text: '管理工作空间…', icon: 'sliders', onSelect: () => { location.hash = '#/workspaces'; } });
    items.push({ text: '本机 OpenAPI', icon: 'terminal', onSelect: () => { location.hash = '#/api'; } });
    openMenu(anchor, items, { align: 'left' });
  });

  $('#tb-bell').addEventListener('click', (e) => {
    openMenu(e.currentTarget, [
      { label: '通知' },
      { text: '内核自检结果见「内核管理」', icon: 'cpu' },
      { text: '代理连通性见「代理中心」', icon: 'activity' }
    ]);
  });

  $('#tb-who').addEventListener('click', (e) => {
    openMenu(e.currentTarget, [
      { label: '本机单用户 · 无云端账号' },
      { text: '本机 OpenAPI', icon: 'terminal' },
      { text: '设置', icon: 'settings' },
      '-',
      { text: '退出登录', icon: 'power', danger: true }
    ]);
  });
}

async function refreshBadge() {
  try {
    const rows = await api.listWindows();
    const el = document.getElementById('nav-win-count');
    if (el) el.textContent = String(rows.length);
    // 顶栏的工作空间名字与环境数：都从后端读，不写死
    const meta = document.getElementById('tb-ws-meta');
    if (meta) meta.textContent = `/ ${rows.length} 环境`;
    const nameEl = document.getElementById('tb-ws-name');
    if (nameEl) {
      try {
        const me = await api.currentWorkspace();
        if (me && me.workspace) {
          nameEl.textContent = me.workspace.name || me.workspace.id;
          const roleEl = document.getElementById('tb-ws-role');
          if (roleEl) roleEl.textContent = me.role || 'owner';
        }
      } catch (e) { /* 名字回退到静态文案 */ }
    }
  } catch (e) { /* 忽略角标失败 */ }
}

let renderToken = 0;

async function route() {
  const path = currentPath();
  const token = ++renderToken;
  markActive(path);
  viewHost.innerHTML = '';
  viewHost.scrollTop = 0;
  document.querySelector('.main').scrollTop = 0;

  if (path === 'windows/new') {
    await renderWindows(viewHost, {});
    if (token !== renderToken) return;
    const created = await openWindowForm(null);
    if (created) {
      location.hash = '#/windows';
      toast('已创建并返回列表', { desc: created.name, type: 'ok' });
      await refreshBadge();
    } else {
      location.hash = '#/windows';
    }
    return;
  }

  const m = /^windows\/([^/]+)$/.exec(path);
  if (m) {
    await renderWindows(viewHost, {});
    if (token !== renderToken) return;
    const raw = decodeURIComponent(m[1]);
    let id = raw;
    try {
      const list = await api.listWindows();
      const hit = list.find((w) => w.id === raw)
        || list.find((w) => String(w.seq) === raw)
        || list.find((w) => w.name === raw);
      if (hit) id = hit.id;
    } catch (e) { /* 直接按原值尝试 */ }
    const r = await openWindowForm(id);
    if (r) { await refreshBadge(); }
    if (location.hash.includes('windows/')) location.hash = '#/windows';
    return;
  }

  const map = {
    windows: renderWindows,
    proxies: renderProxies,
    network: renderNetwork,
    sync: renderSync,
    kernel: renderKernel,
    api: renderApi,
    settings: renderSettings,
    extensions: renderExtensions,
    accounts: renderAccounts,
    rpa: renderRpa
  };
  /* map 是历史遗留的显式表（sync / kernel 两条 ROUTES 至今没有 render 字段）。
     新视图只在 ROUTES 里带 render，这里补一条兜底，免得再漏一次。 */
  const fn = map[path] || (ROUTES.find((r) => r.path === path) || {}).render;
  if (!fn) {
    viewHost.innerHTML = `
      <div class="view">
        <div class="empty">
          <div class="empty__num">404</div>
          <div class="empty__title">没有这个视图</div>
          <p class="empty__desc">路由 <code>#/${esc(path)}</code> 不存在。可用的视图在左侧导航里。</p>
          <a class="btn btn--primary" href="#/windows">回到窗口管理</a>
        </div>
      </div>`;
    return;
  }
  try {
    await fn(viewHost, {});
    if (token !== renderToken) return;
    const n = navHost.querySelector('#nav-win-count');
    if (path === 'windows') { const c = viewHost.querySelector('#w-total'); if (c && n) n.textContent = c.textContent; }
    await refreshBadge();
  } catch (e) {
    console.error(e);
    viewHost.innerHTML = `
      <div class="view">
        <div class="errorbox" role="alert">
          ${icon('alert-triangle', 20)}
          <div class="grow">
            <div class="errorbox__title">视图渲染失败</div>
            <div class="errorbox__desc">${esc(String(e && e.message ? e.message : e))}</div>
          </div>
          <div class="errorbox__act"><button class="btn btn--sm" type="button" id="v-reload">重试</button></div>
        </div>
      </div>`;
    const b = viewHost.querySelector('#v-reload');
    if (b) b.addEventListener('click', route);
  }
}

/* 启动（root.dataset.nav 已在模块顶部按 localStorage 设好，首帧就是对的） */
/* 窄屏本来就是 CSS 强制的图标栏，这里只把 dataset/aria 对齐显示形态，不落盘 */
if (isNarrowNav()) root.dataset.nav = 'collapsed';
renderNav();
renderTopbar();
initMisc();
window.addEventListener('hashchange', route);
/* 跨断点时让按钮文案/aria 回到与真实形态一致：窄屏是 CSS 强制图标栏，状态不写盘 */
window.matchMedia(NAV_NARROW).addEventListener('change', (e) => {
  if (e.matches) setNavCollapsed(true, false);
  else setNavCollapsed(localStorage.getItem(LS_NAV) === '1', false);
  syncNavAria();
});
if (!location.hash) location.hash = '#/windows';

/* 先完成宿主握手（Tauri Sidecar 的 baseUrl/apiKey），再挂载路由与引导。 */
(async () => {
  try { await initHostConnection(); } catch (e) { /* 握手失败按原有地址继续 */ }
  route();
  refreshBadge();
  maybeShowKernelOnboarding().catch(() => {});
  api.health().then((h) => {
    if (h && h.version) {
      const el = document.getElementById('tb-mode');
      if (el) el.title = `${h.status} · v${h.version} · ${h.kernel}`;
    }
  }).catch(() => {});
})();
