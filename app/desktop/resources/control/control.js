'use strict';
/**
 * control.js — 接管控制面板的 renderer。
 *
 * 只经由 window.whorl.env.* 说话（preload 白名单），不碰 node / require / ipcRenderer。
 * 截图轮询放在这里而不是主进程：面板关掉就自然停，不会在后台白烧 CDP 帧。
 */

const app = document.getElementById('app');
const dotEl = document.getElementById('dot');
const envNameEl = document.getElementById('envName');
const envMetaEl = document.getElementById('envMeta');
const modeBadge = document.getElementById('modeBadge');
const gridEl = document.getElementById('grid');
const shotEl = document.getElementById('shot');
const shotEmpty = document.getElementById('shotEmpty');
const shotEmptyText = document.getElementById('shotEmptyText');
const hudFps = document.getElementById('hudFps');
const hudSize = document.getElementById('hudSize');
const hudAt = document.getElementById('hudAt');
const urlEl = document.getElementById('url');
const codeEl = document.getElementById('code');
const outEl = document.getElementById('out');
const btnGo = document.getElementById('btnGo');
const btnEval = document.getElementById('btnEval');
const btnVerify = document.getElementById('btnVerify');
const btnClose = document.getElementById('btnClose');
const btnList = document.getElementById('btnList');

const api = (window.whorl && window.whorl.env) || null;

const qs = new URLSearchParams(location.search);
let currentId = qs.get('env') || null;
let envs = new Map();        // id -> {id,pid,port,window,alive,headful,...}
let thumbs = new Map();      // id -> {img, node}
let mainTimer = null;        // 主图 2fps
let thumbTimer = null;       // 缩略图 1fps
let mainFrames = 0;
let mainWindowStart = Date.now();
let busy = false;

function setOut(text, kind) {
  outEl.textContent = text;
  outEl.dataset.kind = kind || '';
}

function esc(s) {
  return String(s == null ? '' : s);
}

function fmtGeom(w) {
  if (!w || !w.geometry) return '—';
  const g = w.geometry;
  return `${g.width}×${g.height}+${g.x}+${g.y}`;
}

function setState(state) {
  app.dataset.state = state;
}

async function refreshList() {
  if (!api) return;
  try {
    const list = await api.list();
    if (!list.ok) throw new Error(list.error || 'list failed');
    const data = list.data || [];
    const next = new Map();
    for (const e of data) next.set(e.id, e);
    envs = next;
    renderThumbs();
    if (!currentId && data.length) selectEnv(data[0].id);
    else if (currentId) paintHeader();
  } catch (e) {
    setOut(`环境列表读取失败：${e.message}`, 'error');
  }
}

function renderThumbs() {
  const ids = [...envs.keys()];
  // 清掉不再存在的
  for (const [id, t] of thumbs) {
    if (!envs.has(id)) { t.node.remove(); thumbs.delete(id); }
  }
  for (const id of ids) {
    let t = thumbs.get(id);
    if (!t) {
      const node = document.createElement('button');
      node.type = 'button';
      node.className = 'thumb';
      node.dataset.id = id;
      const img = document.createElement('img');
      img.alt = `${id} 缩略图`;
      img.dataset.blank = '1';
      const name = document.createElement('span');
      name.className = 'thumb__name';
      const eid = document.createElement('span');
      eid.className = 'thumb__id';
      node.append(img, name, eid);
      node.addEventListener('click', () => selectEnv(id));
      gridEl.appendChild(node);
      t = { img, node, name, eid, applying: false };
      thumbs.set(id, t);
    }
    const e = envs.get(id) || {};
    t.name.textContent = e.alive === false ? `${id}（已退出）` : id;
    t.eid.textContent = e.port ? `:${e.port}` : '—';
    t.node.setAttribute('aria-current', String(id === currentId));
  }
}

function paintHeader() {
  const e = envs.get(currentId) || null;
  if (!e) {
    envNameEl.textContent = '未选择环境';
    envMetaEl.textContent = '—';
    modeBadge.textContent = 'idle';
    btnClose.disabled = true;
    setState('empty');
    return;
  }
  envNameEl.textContent = e.id;
  const win = e.window ? `${e.window.hex} ${fmtGeom(e.window)}` : '无 X 窗口';
  envMetaEl.textContent = `pid ${e.pid} · cdp :${e.port} · ${e.display || '?'} · ${win}`;
  modeBadge.textContent = e.alive === false ? 'exited' : (e.headful ? 'headful' : 'headless');
  btnClose.disabled = e.alive === false;
  setState(e.alive === false ? 'error' : 'live');
}

function selectEnv(id) {
  currentId = id;
  paintHeader();
  renderThumbs();
  shotEl.dataset.blank = '1';
  const e = envs.get(id);
  if (e && e.port) urlEl.value = urlEl.value || '';
  setOut(`已切换到 ${id}。截图轮询启动。`, 'ok');
  restartTimers();
  tickMain();
  tickThumbs();
}

function stopTimers() {
  if (mainTimer) { clearInterval(mainTimer); mainTimer = null; }
  if (thumbTimer) { clearInterval(thumbTimer); thumbTimer = null; }
}

function restartTimers() {
  stopTimers();
  if (!api) return;
  mainTimer = setInterval(tickMain, 500);      // 2 fps
  thumbTimer = setInterval(tickThumbs, 1000);  // 1 fps
}

async function shoot(id, quality) {
  const r = await api.screenshot(id, { quality });
  if (!r.ok) throw new Error(r.error || 'screenshot failed');
  return r.data;
}

async function tickMain() {
  if (!currentId || !api) return;
  const id = currentId;
  try {
    const d = await shoot(id, 62);
    if (id !== currentId) return;
    shotEl.src = `data:image/${d.format};base64,${d.data}`;
    shotEl.dataset.blank = '0';
    mainFrames += 1;
    const now = Date.now();
    const fps = (mainFrames / Math.max(0.001, (now - mainWindowStart) / 1000));
    if (now - mainWindowStart > 2000) { hudFps.textContent = `${(mainFrames / ((now - mainWindowStart) / 1000)).toFixed(1)} fps`; mainFrames = 0; mainWindowStart = now; }
    hudSize.textContent = `${d.window ? fmtGeom(d.window) : '—'} · ${Math.round(d.bytes / 1024)} KB`;
    hudAt.textContent = new Date(d.at).toLocaleTimeString('zh-CN', { hour12: false });
    if (app.dataset.state === 'error') setState('live');
  } catch (e) {
    shotEmptyText.textContent = `截图失败：${e.message}`;
    setOut(`截图失败：${e.message}`, 'error');
    setState('error');
  }
}

async function tickThumbs() {
  if (!api) return;
  for (const [id, t] of thumbs) {
    if (t.applying) continue;
    t.applying = true;
    shoot(id, 40).then((d) => {
      t.img.src = `data:image/${d.format};base64,${d.data}`;
      t.img.dataset.blank = '0';
    }).catch(() => { /* 单个环境的缩略图失败不影响别的 */ })
      .finally(() => { t.applying = false; });
  }
}

async function doNavigate() {
  if (!currentId) return setOut('先选一个环境', 'error');
  const url = urlEl.value.trim();
  if (!url) return setOut('地址为空', 'error');
  btnGo.disabled = true;
  setOut(`导航到 ${url} …`, 'ok');
  try {
    const r = await api.navigate(currentId, url);
    if (!r.ok) throw new Error(r.error || 'navigate failed');
    const d = r.data;
    setOut(`已导航：${d.url}\nreadyState=${d.readyState}\ntitle=${d.title}`, 'ok');
    tickMain();
  } catch (e) {
    setOut(`导航失败：${e.message}`, 'error');
  } finally { btnGo.disabled = false; }
}

async function doEval() {
  if (!currentId) return setOut('先选一个环境', 'error');
  const code = codeEl.value.trim() || 'document.title';
  btnEval.disabled = true;
  try {
    const r = await api.eval(currentId, code);
    if (!r.ok) throw new Error(r.error || 'eval failed');
    const v = r.data.value;
    const text = typeof v === 'string' ? v : JSON.stringify(v, null, 2);
    setOut(`// ${code}\n${text}`, 'ok');
  } catch (e) {
    setOut(`运行失败：${e.message}`, 'error');
  } finally { btnEval.disabled = false; }
}

async function doVerify() {
  if (!currentId) return setOut('先选一个环境', 'error');
  btnVerify.disabled = true;
  setOut('读回指纹中（跑在同一个 live session 上，不重开浏览器）…', 'ok');
  try {
    const r = await api.verify(currentId);
    if (!r.ok) throw new Error(r.error || 'verify failed');
    const d = r.data;
    const bad = (d.rows || []).filter((x) => !x.pass);
    const lines = [
      `PASS ${d.pass}/${d.total}   耗时 ${d.elapsedMs}ms   port ${d.port}   ephemeral=${d.ephemeral}`,
    ];
    for (const row of (d.rows || []).slice(0, 24)) {
      lines.push(`${row.pass ? '✓' : '✗'} ${row.field.padEnd(30)} 期望=${row.expected}  实际=${row.actual}`);
    }
    if (bad.length) lines.push(`\n未通过 ${bad.length} 项：`, ...bad.map((x) => `  · ${x.field}: ${x.actual} (期望 ${x.expected})`));
    setOut(lines.join('\n'), bad.length ? 'error' : 'ok');
  } catch (e) {
    setOut(`指纹读回失败：${e.message}`, 'error');
  } finally { btnVerify.disabled = false; }
}

async function doClose() {
  if (!currentId) return;
  btnClose.disabled = true;
  try {
    const r = await api.close(currentId);
    if (!r.ok) throw new Error(r.error || 'close failed');
    const d = r.data;
    setOut(`已关闭 ${d.id}\npid=${d.pid}  X 窗口消失=${d.windowGone}  进程退出=${d.processGone}`, 'ok');
    await refreshList();
  } catch (e) {
    setOut(`关闭失败：${e.message}`, 'error');
    btnClose.disabled = false;
  }
}

async function doOpenPanel() {
  if (!currentId) return setOut('先选一个环境', 'error');
  const r = await api.openPanel(currentId);
  setOut(r.ok ? `面板窗口 ${r.data.id}` : `面板失败：${r.error}`, r.ok ? 'ok' : 'error');
}

function wire() {
  if (!api) {
    setOut('preload 未提供 window.whorl.env —— 面板必须在 Electron 壳里运行', 'error');
    setState('error');
    return;
  }
  btnGo.addEventListener('click', doNavigate);
  btnEval.addEventListener('click', doEval);
  btnVerify.addEventListener('click', doVerify);
  btnClose.addEventListener('click', doClose);
  btnList.addEventListener('click', async () => { await refreshList(); setOut(`环境列表：${[...envs.keys()].join(', ') || '（空）'}`, 'ok'); });
  urlEl.addEventListener('keydown', (e) => { if (e.key === 'Enter') doNavigate(); });
  codeEl.addEventListener('keydown', (e) => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) doEval(); });

  if (window.whorl && typeof window.whorl.on === 'function') {
    window.whorl.on('env-open', (p) => { refreshList().then(() => { if (p && p.id) selectEnv(p.id); }); });
    window.whorl.on('env-close', () => refreshList());
    window.whorl.on('control-target', (p) => { if (p && p.id) { refreshList().then(() => selectEnv(p.id)); } });
  }
}

wire();
refreshList().then(() => { if (currentId) selectEnv(currentId); });
// 列表刷新（4s 一次，比缩略图慢）：接住别处打开的/关掉的环境
setInterval(refreshList, 4000);
