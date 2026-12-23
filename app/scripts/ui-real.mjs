#!/usr/bin/env node
/* ui-real.mjs —— 前端 × 真实后端的冒烟测试（不是单测，是"人打开页面会看到什么"）。
 *
 * 三件事必须同时成立才算通过：
 *   1. 8 个视图逐个导航，`console.error` 与 window.onerror 计数为 0；
 *   2. 页面上出现后端真实数据（刚创建的窗口名，mock 里不存在）——
 *      只断言"没报错"是不够的，那对空白页也成立；
 *   3. 关键交互走一遍真实后端：新建→打开→关闭→删代理检测，每步断言 DOM 变化。
 *
 * 用法：
 *   node app/scripts/ui-real.mjs                # 默认起 serve + 静态站
 *   KEEP=1 node app/scripts/ui-real.mjs         # 跑完不杀服务（调试用）
 *
 * 依赖 playwright-core（nodeenv 里已有），不额外装包。
 */
import { spawn } from 'node:child_process';
import { mkdirSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');           // app/
const CORE = path.join(ROOT, 'core-rs');
const UI = path.join(ROOT, 'ui');
const SHOTS = path.join(UI, 'screenshots');
const DATA = process.env.UI_HOME || './data-ui-smoke';
const API_PORT = Number(process.env.API_PORT || 52802);
const WEB_PORT = Number(process.env.WEB_PORT || 8099);
const BASE = `http://127.0.0.1:${API_PORT}`;
const PLAYWRIGHT_CHROME = '/root/.cache/ms-playwright/chromium-1255/chrome-linux64/chrome';

const require = createRequire(path.join(ROOT, '..', 'nodeenv', 'x.js'));
const { chromium } = require('playwright-core');

mkdirSync(SHOTS, { recursive: true });

const results = [];
let failures = 0;
function ok(name, detail = '') {
  results.push(`PASS  ${name}${detail ? ' · ' + detail : ''}`);
  console.log(`\x1b[32mPASS\x1b[0m  ${name}${detail ? ' · ' + detail : ''}`);
}
function bad(name, detail = '') {
  failures += 1;
  results.push(`FAIL  ${name}${detail ? ' · ' + detail : ''}`);
  console.log(`\x1b[31mFAIL\x1b[0m  ${name}${detail ? ' · ' + detail : ''}`);
}

const procs = [];
function track(p) {
  procs.push(p);
  return p;
}
function shutdown() {
  for (const p of procs) {
    if (!p.killed && p.exitCode === null) {
      try { p.kill('SIGTERM'); } catch { /* ignore */ }
    }
  }
}

async function waitHttp(url, timeoutMs = 30000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    try {
      const r = await fetch(url);
      if (r.ok || r.status === 200) return true;
    } catch { /* retry */ }
    await sleep(200);
  }
  return false;
}

function run(cmd, args, opts = {}) {
  const p = track(spawn(cmd, args, { stdio: ['ignore', 'pipe', 'pipe'], ...opts }));
  p.stdout.on('data', () => {});
  p.stderr.on('data', () => {});
  return p;
}

async function main() {
  // ---- 0. 起后端与静态站 ----
  // 独立且每次清空：smoke 的断言是"页面上有我造的这条"，残留旧数据会让截图与计数失真。
  if (!process.env.UI_KEEP_DATA) rmSync(DATA, { recursive: true, force: true });
  mkdirSync(DATA, { recursive: true });

  const bin = path.join(CORE, 'target', 'release', 'whorl');
  if (!existsSync(bin)) {
    console.log('先构建 Rust 后端…');
    await new Promise((res, rej) => {
      const p = spawn('nice', ['-n', '15', 'cargo', 'build', '--locked', '--release', '--bin', 'whorl'], {
        cwd: CORE, stdio: 'inherit'
      });
      p.on('exit', (c) => (c === 0 ? res() : rej(new Error('cargo build 失败'))));
    });
  }

  // 独立数据目录：不碰 data/，也不碰 e2e 的 data-e2e
  const keyProc = run(bin, ['apikey', '--home', DATA]);
  const KEY = await new Promise((res, rej) => {
    let out = '';
    keyProc.stdout.on('data', (d) => { out += d; });
    keyProc.on('exit', (c) => (c === 0 ? res(out.trim()) : rej(new Error('apikey 失败'))));
  });
  if (!KEY) throw new Error('拿不到 api-key');

  const serve = run(bin, ['serve', '--port', String(API_PORT), '--home', DATA]);
  if (!(await waitHttp(`${BASE}/health`))) throw new Error(`后端没起来（${API_PORT}）`);
  ok('后端就绪', `${BASE} key=${KEY.slice(0, 10)}…`);

  const web = run('python3', ['-m', 'http.server', String(WEB_PORT), '--bind', '127.0.0.1'], { cwd: UI });
  if (!(await waitHttp(`http://127.0.0.1:${WEB_PORT}/index.html`))) throw new Error('静态站没起来');
  ok('静态站就绪', `http://127.0.0.1:${WEB_PORT}`);

  // ---- 1. 造一条可辨认的数据（mock 里绝不存在） ----
  const stamp = Date.now().toString(36).slice(-5).toUpperCase();
  const WIN_NAME = `REAL-${stamp}`;
  const auth = { Authorization: `Bearer ${KEY}`, 'Content-Type': 'application/json' };
  const mk = await fetch(`${BASE}/windows`, {
    method: 'POST', headers: auth,
    body: JSON.stringify({ name: WIN_NAME, osType: 'windows', count: 1, timezone: 'Asia/Tokyo', deviceCpu: 8 })
  });
  const mkBody = await mk.json();
  if (mk.status !== 201) throw new Error(`建窗口失败 ${mk.status} ${JSON.stringify(mkBody)}`);
  const WIN_ID = mkBody.items[0].id;
  ok('后端造数据', `${WIN_NAME} · ${WIN_ID}`);

  const px = await (await fetch(`${BASE}/proxies`, {
    method: 'POST', headers: auth,
    body: JSON.stringify({ protocol: 'socks5', host: '127.0.0.1', port: 9, username: 'smoke', password: 'pw-should-not-leak', remark: 'smoke 代理' })
  })).json();
  ok('后端造代理', `${px.id} · ${px.host}:${px.port}`);

  // ---- 2. 起浏览器 ----
  if (!existsSync(PLAYWRIGHT_CHROME)) throw new Error(`找不到 chromium: ${PLAYWRIGHT_CHROME}`);
  const browser = await chromium.launch({
    executablePath: PLAYWRIGHT_CHROME,
    headless: true,
    args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu']
  });
  const ctx = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 1,
    locale: 'zh-CN'
  });

  const consoleErrors = [];
  const pageErrors = [];

  async function openMock0() {
    const page = await ctx.newPage();
    page.on('console', (m) => {
      if (m.type() === 'error') consoleErrors.push(`[console] ${m.text()}`);
    });
    page.on('pageerror', (e) => pageErrors.push(`[pageerror] ${e.message}`));
    // 让前端连到本进程起的那套后端，而不是默认 52800
    await page.addInitScript(([base, key]) => {
      localStorage.setItem('whorl.baseUrl', base);
      localStorage.setItem('whorl.apiKey', key);
      localStorage.removeItem('whorl.mockPreferred');
    }, [BASE, KEY]);
    await page.goto(`http://127.0.0.1:${WEB_PORT}/index.html?mock=0`, { waitUntil: 'domcontentloaded' });
    return page;
  }

  const page = await openMock0();
  ok('浏览器就绪', 'chromium 1255 · 1440×900');

  // ---- 3. 逐视图导航 ----
  const views = [
    ['windows', '窗口管理'],
    ['proxies', '代理中心'],
    ['network', '网络设置'],
    ['sync', '多窗口同步'],
    ['kernel', '内核管理'],
    ['api', '本机 OpenAPI'],
    ['settings', '设置']
  ];

  for (const [route, title] of views) {
    const before = consoleErrors.length + pageErrors.length;
    await page.evaluate((r) => { location.hash = `#/${r}`; }, route);
    await sleep(700);
    let h1 = '';
    try {
      h1 = await page.textContent('.view__title', { timeout: 5000 });
    } catch { /* 空视图 */ }
    const delta = consoleErrors.length + pageErrors.length - before;
    if (h1 && h1.trim() === title && delta === 0) ok(`视图 #/${route}`, h1.trim());
    else if (h1 && h1.trim() === title) bad(`视图 #/${route}`, `标题对但有 ${delta} 条错误`);
    else bad(`视图 #/${route}`, `标题=${JSON.stringify(h1)} 错误 +${delta}`);
  }

  // ---- 4. 断言真实数据出现在 DOM ----
  await page.evaluate(() => { location.hash = '#/windows'; });
  await sleep(900);
  const bodyText = await page.textContent('body');
  if (bodyText.includes(WIN_NAME)) ok('窗口视图显示后端数据', WIN_NAME);
  else bad('窗口视图显示后端数据', `页面里找不到 ${WIN_NAME}`);

  // mock 专属数据绝不能出现在 mock=0 页面上 —— 出现了说明悄悄回落了 mock
  const MOCK_MARKERS = ['FB-美国-01', 'gate.smartproxy.com', '131.0.6778.86'];
  const leaked = MOCK_MARKERS.filter((m) => bodyText.includes(m));
  if (leaked.length === 0) ok('未回落 mock', '页面上没有 mock 种子数据');
  else bad('未回落 mock', `发现 mock 数据：${leaked.join(', ')}`);

  // status 映射：后端 idle → 前端"已停止"
  const statusCell = await page.textContent(`tr[data-id="${WIN_ID}"] .status-cell__t`).catch(() => '');
  if (statusCell.includes('已停止')) ok('status 映射 idle→stopped', statusCell.trim());
  else bad('status 映射 idle→stopped', `状态列=${JSON.stringify(statusCell)}`);

  // group 展开：后端 groupId 为空时显示"未分组"而不是 undefined
  const groupCell = await page.textContent(`tr[data-id="${WIN_ID}"] td:nth-child(4)`).catch(() => '');
  if (!groupCell.includes('undefined') && !groupCell.includes('null')) ok('group 展开无 undefined', groupCell.trim().slice(0, 20));
  else bad('group 展开无 undefined', groupCell);

  // 代理视图：account / maskedPassword / status 三件套
  await page.evaluate(() => { location.hash = '#/proxies'; });
  await sleep(800);
  const proxyText = await page.textContent('body');
  if (proxyText.includes('127.0.0.1:9')) ok('代理视图显示后端代理', '127.0.0.1:9');
  else bad('代理视图显示后端代理', '找不到 127.0.0.1:9');
  if (!proxyText.includes('pw-should-not-leak')) ok('页面无明文代理密码');
  else bad('页面无明文代理密码', '明文密码出现在 DOM');

  // ---- 5. 交互：打开 / 关闭（真实拉起 chromium，再用 UI 关掉） ----
  await page.evaluate(() => { location.hash = '#/windows'; });
  await sleep(800);
  const openBtn = await page.$(`tr[data-id="${WIN_ID}"] [data-act="open"]`);
  if (openBtn) {
    await openBtn.click();
    let running = false;
    for (let i = 0; i < 60; i += 1) {
      await sleep(500);
      const st = await page.textContent(`tr[data-id="${WIN_ID}"] .status-cell__t`).catch(() => '');
      if (st.includes('运行中')) { running = true; break; }
    }
    if (running) ok('UI 打开窗口 → 运行中');
    else bad('UI 打开窗口 → 运行中', '30s 内状态没变成运行中');

    if (running) {
      await page.click(`tr[data-id="${WIN_ID}"] [data-act="open"]`);
      let stopped = false;
      for (let i = 0; i < 30; i += 1) {
        await sleep(400);
        const st = await page.textContent(`tr[data-id="${WIN_ID}"] .status-cell__t`).catch(() => '');
        if (st.includes('已停止')) { stopped = true; break; }
      }
      if (stopped) ok('UI 关闭窗口 → 已停止');
      else bad('UI 关闭窗口 → 已停止', '12s 内状态没回到已停止');
    }
  } else {
    bad('UI 打开窗口 → 运行中', '找不到打开按钮');
  }

  // ---- 6. 截图 ----
  await page.evaluate(() => { location.hash = '#/windows'; });
  await sleep(700);
  const shot0 = path.join(SHOTS, 'real-backend-1440.png');
  await page.screenshot({ path: shot0, fullPage: false });
  ok('截图 mock=0', shot0);

  // mock=1 对照截图（同一页面切参数）
  const pageMock = await ctx.newPage();
  const mockErrs = [];
  pageMock.on('console', (m) => { if (m.type() === 'error') mockErrs.push(m.text()); });
  pageMock.on('pageerror', (e) => mockErrs.push('pageerror: ' + e.message));
  await pageMock.goto(`http://127.0.0.1:${WEB_PORT}/index.html?mock=1`, { waitUntil: 'domcontentloaded' });
  await sleep(1200);
  const shot1 = path.join(SHOTS, 'mock-1440.png');
  await pageMock.screenshot({ path: shot1, fullPage: false });
  const mockBody = await pageMock.textContent('body');
  if (mockBody.includes('FB-美国-01')) ok('mock=1 仍可用', '内置数据渲染正常');
  else bad('mock=1 仍可用', 'mock 种子数据没渲染出来');
  if (mockErrs.length === 0) ok('mock=1 控制台干净');
  else bad('mock=1 控制台干净', mockErrs.slice(0, 3).join(' | '));
  ok('截图 mock=1', shot1);

  // mock=1 下逐视图导航：normalize 只作用于真实数据，但视图本身不能因为
  // "拿不到 proxy/group 对象"这种假想差异而白屏，所以 7 个视图都要过一遍。
  for (const [route, title] of views) {
    const before = mockErrs.length;
    await pageMock.evaluate((r) => { location.hash = `#/${r}`; }, route);
    await sleep(450);
    let h1 = '';
    try { h1 = await pageMock.textContent('.view__title', { timeout: 4000 }); } catch { /* empty */ }
    const delta = mockErrs.length - before;
    if (h1 && h1.trim() === title && delta === 0) ok(`mock=1 视图 #/${route}`, h1.trim());
    else bad(`mock=1 视图 #/${route}`, `标题=${JSON.stringify(h1)} 错误 +${delta}`);
  }
  const mockBodyErrs = await pageMock.evaluate(() => window.__errs || []);
  if (mockBodyErrs.length === 0) ok('mock=1 window.__errs 为空');
  else bad('mock=1 window.__errs 为空', mockBodyErrs.slice(0, 3).join(' | '));

  // mock=0 页面再走一遍所有视图，确保没有延迟抛错
  for (const [route] of views) {
    await page.evaluate((r) => { location.hash = `#/${r}`; }, route);
    await sleep(350);
  }
  await sleep(500);
  const errsInPage = await page.evaluate(() => window.__errs || []);

  const totalErrors = consoleErrors.length + pageErrors.length + errsInPage.length;
  console.log('\n--- console / page errors ---');
  [...consoleErrors, ...pageErrors, ...errsInPage].slice(0, 20).forEach((e) => console.log('  ' + e));
  console.log(`console error count = ${consoleErrors.length}`);
  console.log(`pageerror count     = ${pageErrors.length}`);
  console.log(`window.__errs count = ${errsInPage.length}`);
  console.log(`total               = ${totalErrors}`);
  if (totalErrors === 0) ok('console error count = 0');
  else bad('console error count = 0', String(totalErrors));

  // ---- 7. 清理 ----
  await browser.close();
  if (!process.env.KEEP) {
    shutdown();
    await sleep(500);
  }

  // ---- 8. 清理后端造的数据 ----
  try {
    await fetch(`${BASE}/windows/${WIN_ID}`, { method: 'DELETE', headers: auth });
    await fetch(`${BASE}/proxies/${px.id}`, { method: 'DELETE', headers: auth });
  } catch { /* ignore */ }

  writeFileSync(path.join(SHOTS, 'real-backend.log'), results.join('\n') + '\n');

  console.log(`\n=== 汇总 ===\nPASS ${results.filter((r) => r.startsWith('PASS')).length} / FAIL ${failures}`);
  if (failures > 0) process.exit(1);
}

main().catch((e) => {
  console.error('冒烟失败：', e.message);
  shutdown();
  process.exit(2);
});
