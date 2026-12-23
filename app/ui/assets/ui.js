/* ui.js — 交互原语：toast / modal / drawer / confirm / 可搜索选择器 / 菜单 / 格式化。
   只依赖 icons.js 与 tokens。 */

import { icon } from './icons.js';

export const $ = (sel, root = document) => root.querySelector(sel);
export const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

export function esc(s) {
  return String(s == null ? '' : s)
    .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;').replace(/'/g, '&#39;');
}

const pad = (n) => String(n).padStart(2, '0');

export function fmtTime(iso) {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  const t = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (sameDay) return '今天 ' + t;
  const diff = Math.round((now - d) / 86400000);
  if (diff === 1) return '昨天 ' + t;
  if (diff > 1 && diff < 7) return `${diff} 天前`;
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${t}`;
}

/* 视图级防过期异步回调守卫：每个视图每次 render 递增代数；路由切走或重绘后
   旧请求的回填统一 no-op，避免写入已卸载 DOM 或覆盖新视图。 */
const viewGenerations = new WeakMap();
export function createViewGuard(root, sentinelSel = null) {
  const gen = (viewGenerations.get(root) || 0) + 1;
  viewGenerations.set(root, gen);
  return () => {
    if (viewGenerations.get(root) !== gen) return false;
    if (!root || !root.isConnected) return false;
    if (sentinelSel && !root.querySelector(sentinelSel)) return false;
    return true;
  };
}

/* 将后端错误（尤其是生产零 CDP 模式下的 409 cdp_unavailable）翻译为可操作提示。 */
export function formatApiError(err, fallback = '操作失败') {
  const code = err && (err.code || (err.body && err.body.error && err.body.error.code));
  const msg = (err && err.message) || String(err || fallback);
  if (code === 'cdp_unavailable') {
    return `${msg}（当前为生产零 CDP 模式；如需调试端口请以 --debug-cdp 或 WHORL_DESKTOP_DEBUG_CDP=1 启动）`;
  }
  return msg || fallback;
}

export function fmtLatency(ms) {
  if (!ms) return '—';
  return ms + 'ms';
}

export const statusText = { running: '运行中', stopped: '已停止', error: '异常', unknown: '未检测' };

/* injectionLostText 是"内核在跑但注入链已断"这一状态的名字。
 *
 * 它不能折进 statusText.running：这种窗口看起来完全正常（进程活着、端口开着），
 * 实际后续每次导航都在读真机指纹 —— 比"没打开"危险得多（ACCEPTANCE-3 的 P2-1）。
 * 所以它是**独立的警示态**，与 running 并行显示，不覆盖运行状态本身。 */
export const injectionLostText = '注入已断';
export const injectionLostTip = '注入已丢失，需重新打开：内核仍在运行，但后续导航会读到真实指纹';
export const protoText = { socks5: 'SOCKS5', http: 'HTTP', https: 'HTTPS' };

/* ── Toast ── */
let toastHost = null;
function ensureToasts() {
  if (!toastHost || !document.body.contains(toastHost)) {
    toastHost = document.createElement('div');
    toastHost.className = 'toasts';
    toastHost.setAttribute('role', 'status');
    toastHost.setAttribute('aria-live', 'polite');
    document.body.appendChild(toastHost);
  }
  return toastHost;
}

export function toast(title, { desc = '', type = 'info', ms = 4000 } = {}) {
  const host = ensureToasts();
  const el = document.createElement('div');
  el.className = 'toast toast--' + type;
  el.innerHTML = `
    ${icon(type === 'error' ? 'alert-triangle' : type === 'ok' ? 'check-circle' : 'info', 16)}
    <div>
      <div class="toast__t">${esc(title)}</div>
      ${desc ? `<div class="toast__d">${esc(desc)}</div>` : ''}
    </div>
    <button class="icon-btn icon-btn--sm" type="button" aria-label="关闭提示">${icon('x', 16)}</button>`;
  el.querySelector('button').addEventListener('click', () => el.remove());
  host.appendChild(el);
  while (host.children.length > 3) host.firstElementChild.remove();
  if (ms) setTimeout(() => el.remove(), ms);
  return el;
}

/* ── 焦点陷阱 ── */
const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function trap(container, onClose) {
  const prev = document.activeElement;
  const items = () => $$(FOCUSABLE, container).filter((n) => n.offsetParent !== null);
  const first = items()[0];
  if (first) first.focus();
  const onKey = (e) => {
    if (e.key === 'Escape') { e.preventDefault(); onClose(); return; }
    if (e.key !== 'Tab') return;
    const list = items();
    if (!list.length) return;
    const i = list.indexOf(document.activeElement);
    if (e.shiftKey && (i <= 0)) { e.preventDefault(); list[list.length - 1].focus(); }
    else if (!e.shiftKey && i === list.length - 1) { e.preventDefault(); list[0].focus(); }
  };
  container.addEventListener('keydown', onKey);
  return () => {
    container.removeEventListener('keydown', onKey);
    if (prev && prev.focus) prev.focus();
  };
}

/* ── 模态 ── */
export function openModal({ title, sub = '', body = '', foot = '', size = 'md', onMount, onClose }) {
  const scrim = document.createElement('div');
  scrim.className = 'modal-scrim';
  scrim.innerHTML = `
    <div class="modal ${size === 'sm' ? 'modal--sm' : ''}" role="dialog" aria-modal="true" aria-label="${esc(title)}">
      <div class="modal__head">
        <div class="grow">
          <div class="modal__title" id="modalTitle">${esc(title)}</div>
          ${sub ? `<div class="modal__sub">${esc(sub)}</div>` : ''}
        </div>
        <button class="icon-btn" type="button" data-close aria-label="关闭">${icon('x', 16)}</button>
      </div>
      <div class="modal__body">${body}</div>
      ${foot ? `<div class="modal__foot">${foot}</div>` : ''}
    </div>`;
  document.body.appendChild(scrim);
  const dialog = scrim.querySelector('.modal');
  let release = trap(dialog, () => close());
  function close() {
    release();
    scrim.remove();
    if (onClose) onClose();
  }
  scrim.addEventListener('click', (e) => { if (e.target === scrim) close(); });
  scrim.addEventListener('click', (e) => {
    if (e.target.closest('[data-close]')) close();
  });
  if (onMount) onMount({ root: dialog, close });
  return { root: dialog, close };
}

export function confirmDialog({ title, desc, okLabel = '确认', cancelLabel = '取消', danger = false, note = '' }) {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v) => { if (!done) { done = true; resolve(v); } };
    const m = openModal({
      title,
      sub: note,
      size: 'sm',
      body: `<p class="muted" style="font-size:var(--text-small);line-height:1.6;max-width:52ch">${desc}</p>`,
      foot: `<button class="btn" type="button" data-cancel>${esc(cancelLabel)}</button>
             <button class="btn ${danger ? '' : 'btn--primary'}" type="button" data-ok>${esc(okLabel)}</button>`,
      onClose: () => finish(false),
      onMount: ({ root, close }) => {
        root.querySelector('[data-cancel]').addEventListener('click', () => { finish(false); close(); });
        root.querySelector('[data-ok]').addEventListener('click', () => { finish(true); close(); });
        root.querySelector('[data-ok]').focus();
      }
    });
    if (danger) m.root.querySelector('[data-ok]').classList.add('btn--danger');
  });
}

/* ── 抽屉 ── */
export function openDrawer({ title, sub = '', head = '', body = '', foot = '', onMount, onClose, labelledBy = '' }) {
  const scrim = document.createElement('div');
  scrim.className = 'drawer-scrim';
  scrim.innerHTML = `
    <section class="drawer" role="dialog" aria-modal="true" aria-label="${esc(title)}">
      <div class="drawer__head">
        <div class="grow">
          <div class="view__title" style="font-size:var(--text-body)">${esc(title)}</div>
          ${sub ? `<div class="view__sub">${esc(sub)}</div>` : ''}
        </div>
        ${head}
        <button class="icon-btn" type="button" data-close aria-label="关闭">${icon('x', 16)}</button>
      </div>
      <div class="drawer__body">${body}</div>
      ${foot ? `<div class="drawer__foot">${foot}</div>` : ''}
    </section>`;
  document.body.appendChild(scrim);
  const panel = scrim.querySelector('.drawer');
  const release = trap(panel, () => close());
  function close() { release(); scrim.remove(); if (onClose) onClose(); }
  scrim.addEventListener('click', (e) => {
    if (e.target === scrim || e.target.closest('[data-close]')) close();
  });
  if (onMount) onMount({ root: panel, close });
  return { root: panel, close };
}

/* ── 上下文菜单 ── */
export function openMenu(anchor, items, { align = 'right' } = {}) {
  const r = anchor.getBoundingClientRect();
  const menu = document.createElement('div');
  menu.className = 'menu';
  menu.setAttribute('role', 'menu');
  menu.innerHTML = items.map((it, i) => {
    if (it === '-') return '<div class="menu__sep"></div>';
    if (it.label) return `<div class="menu__label">${esc(it.label)}</div>`;
    return `<button class="menu__item ${it.danger ? 'menu__item--danger' : ''}" type="button" role="menuitem" data-i="${i}">
      ${it.icon ? icon(it.icon, 16) : ''}<span>${esc(it.text)}</span></button>`;
  }).join('');
  document.body.appendChild(menu);
  const mw = menu.offsetWidth;
  let left = align === 'right' ? r.right - mw : r.left;
  left = Math.max(8, Math.min(left, window.innerWidth - mw - 8));
  let top = r.bottom + 4;
  const mh = menu.offsetHeight;
  if (top + mh > window.innerHeight - 8) top = Math.max(8, r.top - mh - 4);
  menu.style.left = left + 'px';
  menu.style.top = top + 'px';

  const off = (e) => {
    if (!menu.contains(e.target) && e.target !== anchor) destroy();
  };
  const onKey = (e) => { if (e.key === 'Escape') destroy(); };
  function destroy() {
    menu.remove();
    document.removeEventListener('mousedown', off, true);
    document.removeEventListener('keydown', onKey);
  }
  setTimeout(() => {
    document.addEventListener('mousedown', off, true);
    document.addEventListener('keydown', onKey);
  }, 0);
  menu.addEventListener('click', (e) => {
    const b = e.target.closest('[data-i]');
    if (!b) return;
    const it = items[Number(b.dataset.i)];
    destroy();
    if (it && it.onSelect) it.onSelect();
  });
  const first = menu.querySelector('.menu__item');
  if (first) first.focus();
  return { close: destroy };
}

/* ── 可搜索选择器 ── */
export function combo({
  items, value, getValue = (x) => x.code, getLabel = (x) => x.label,
  getMeta = () => '', onChange, placeholder = '请选择', searchPlaceholder = '搜索', emptyText = '没有匹配项', id = ''
}) {
  const wrap = document.createElement('div');
  wrap.className = 'combo';
  const cur = items.find((x) => getValue(x) === value) || null;
  wrap.innerHTML = `
    <button class="combo__trigger" type="button" aria-haspopup="listbox" aria-expanded="false" ${id ? `id="${id}"` : ''}>
      <span class="combo__val ${cur ? 'mono' : 'muted'}">${esc(cur ? getLabel(cur) : placeholder)}</span>
      ${icon('chevron-down', 16)}
    </button>`;
  const trigger = wrap.querySelector('.combo__trigger');
  let panel = null;

  function close() {
    if (!panel) return;
    panel.remove();
    panel = null;
    trigger.setAttribute('aria-expanded', 'false');
    document.removeEventListener('mousedown', outside, true);
  }
  function outside(e) {
    if (panel && !panel.contains(e.target) && !wrap.contains(e.target)) close();
  }
  function open() {
    if (panel) return close();
    panel = document.createElement('div');
    panel.className = 'combo__panel';
    panel.innerHTML = `
      <div class="combo__search"><input class="input" type="search" placeholder="${esc(searchPlaceholder)}" aria-label="${esc(searchPlaceholder)}"></div>
      <div class="combo__list" role="listbox" tabindex="-1"></div>`;
    wrap.appendChild(panel);
    trigger.setAttribute('aria-expanded', 'true');
    const input = panel.querySelector('input');
    const list = panel.querySelector('.combo__list');
    const draw = (q) => {
      const qq = (q || '').trim().toLowerCase();
      const hits = items.filter((it) => {
        if (!qq) return true;
        return (getLabel(it) + ' ' + getMeta(it) + ' ' + getValue(it)).toLowerCase().includes(qq);
      });
      list.innerHTML = hits.length ? hits.map((it) => {
        const v = getValue(it);
        return `<button class="combo__opt" type="button" role="option" aria-selected="${v === value}" data-v="${esc(v)}">
          <span>${esc(getLabel(it))}</span><span class="mono">${esc(getMeta(it))}</span></button>`;
      }).join('') : `<div class="combo__empty">${esc(emptyText)}</div>`;
    };
    draw('');
    input.addEventListener('input', () => draw(input.value));
    list.addEventListener('click', (e) => {
      const b = e.target.closest('[data-v]');
      if (!b) return;
      value = b.dataset.v;
      const it = items.find((x) => getValue(x) === value);
      trigger.querySelector('.combo__val').textContent = it ? getLabel(it) : placeholder;
      trigger.querySelector('.combo__val').classList.toggle('mono', !!it);
      trigger.querySelector('.combo__val').classList.toggle('muted', !it);
      close();
      trigger.focus();
      if (onChange) onChange(value, it);
    });
    input.addEventListener('keydown', (e) => {
      const opts = $$('.combo__opt', list);
      const idx = opts.indexOf(document.activeElement);
      if (e.key === 'ArrowDown') { e.preventDefault(); (opts[idx + 1] || opts[0])?.focus(); }
      if (e.key === 'ArrowUp') { e.preventDefault(); (opts[idx - 1] || opts[opts.length - 1])?.focus(); }
      if (e.key === 'Escape') { e.preventDefault(); close(); trigger.focus(); }
    });
    panel.addEventListener('keydown', (e) => { if (e.key === 'Escape') { close(); trigger.focus(); } });
    setTimeout(() => document.addEventListener('mousedown', outside, true), 0);
    input.focus();
  }
  trigger.addEventListener('click', open);
  return { el: wrap, open, close, get value() { return value; }, set value(v) { value = v; } };
}

/* ── 复制 ── */
export async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    toast('已复制到剪贴板', { type: 'ok', ms: 2400 });
    return true;
  } catch (e) {
    toast('复制失败', { desc: '浏览器未授予剪贴板权限，请手动选择文本', type: 'error' });
    return false;
  }
}

/* ── 按钮 loading 态 ── */
export function withLoading(btn, fn) {
  return async (...args) => {
    if (btn.dataset.busy === '1') return;
    const label = btn.innerHTML;
    btn.dataset.busy = '1';
    btn.disabled = true;
    btn.setAttribute('aria-busy', 'true');
    btn.innerHTML = '<span class="btn__spinner"></span><span>处理中</span>';
    try {
      return await fn(...args);
    } finally {
      btn.dataset.busy = '0';
      btn.disabled = false;
      btn.removeAttribute('aria-busy');
      btn.innerHTML = label;
    }
  };
}

export function debounce(fn, ms = 200) {
  let t = 0;
  return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); };
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/* ── 骨架 ── */
export function skeletonRows(n = 6, cols = 9) {
  let out = '';
  for (let i = 0; i < n; i += 1) {
    out += '<div class="sk-row">';
    out += '<div class="sk" style="width:16px;height:16px;border-radius:var(--radius-sm)"></div>';
    out += '<div class="sk sk--line" style="width:34%"></div>';
    for (let c = 2; c < cols; c += 1) out += `<div class="sk sk--line-s" style="width:${40 + ((i + c) % 4) * 12}px"></div>`;
    out += '</div>';
  }
  return out;
}

export function errorBox({ title, desc, code = '', actionLabel = '重试', onAction }) {
  const wrap = document.createElement('div');
  wrap.className = 'errorbox';
  wrap.setAttribute('role', 'alert');
  wrap.innerHTML = `
    ${icon('alert-triangle', 20)}
    <div class="grow">
      <div class="errorbox__title">${esc(title)}</div>
      <div class="errorbox__desc">${desc}${code ? ` <code>${esc(code)}</code>` : ''}</div>
    </div>
    <div class="errorbox__act"><button class="btn btn--sm" type="button" data-act>${esc(actionLabel)}</button></div>`;
  if (onAction) wrap.querySelector('[data-act]').addEventListener('click', onAction);
  return wrap;
}

export function emptyState({ iconName = 'inbox', num = '', title, desc, actionLabel, onAction, compact = false }) {
  const wrap = document.createElement('div');
  wrap.className = 'empty' + (compact ? ' empty--compact' : '');
  wrap.innerHTML = `
    <div class="empty__ico">${icon(iconName, 24)}</div>
    ${num ? `<div class="empty__num">${esc(num)}</div>` : ''}
    <div class="empty__title">${esc(title)}</div>
    <p class="empty__desc">${esc(desc)}</p>
    ${actionLabel ? `<button class="btn btn--primary" type="button" data-act>${icon('plus', 16)}<span>${esc(actionLabel)}</span></button>` : ''}`;
  if (actionLabel && onAction) wrap.querySelector('[data-act]').addEventListener('click', onAction);
  return wrap;
}

export function sectionTitle(text, n = '') {
  return `<div class="section-title">${n ? `<span class="section-title__n">${esc(n)}</span>` : ''}<span>${esc(text)}</span></div>`;
}

export function initMisc() {
  /* 图表以外的小交互统一在这里挂 */
  document.addEventListener('keydown', (e) => {
    if (e.key === '/' && !/input|textarea|select/i.test(document.activeElement.tagName)) {
      const s = document.querySelector('.search input');
      if (s) { e.preventDefault(); s.focus(); }
    }
  });
}

/* fallbackText / fallbackTip 是"注入在跑但主机制（扩展）没加载"这一状态的名字。
 *
 * 与 injectionLost 的区别：injectionLost 是"注入彻底没了"（页面会读到真实指纹），
 * fallback 是"注入还在，但靠 CDP 兜底撑着"——每页多两次导航、一次性 POST 结果页会丢内容。
 * 这个区别必须让用户看见（ACCEPTANCE-4 硬要求 3）：否则用户以为一切正常，
 * 却在提交表单后拿到一个空结果页，根本不知道原因在哪。
 */
export const fallbackText = '兜底注入';
export const fallbackTip = '扩展注入未生效，当前由 CDP 兜底（每个新页面多两次导航，一次性 POST 结果页会丢内容）。检查内核是否支持 --load-extension。';
