#!/usr/bin/env node
/* p0-2-fakesuccess.mjs —— ACC-ALL P0-2 的回归测试（真后端 + 真浏览器）。
 *
 * 断言的是"后端明确拒绝时，UI 不许弹成功"：
 *
 *   1. 上传一个**路径穿越 zip**（后端确定回 400 invalid_extension）
 *      → 必须出现 error toast，且**没有**「扩展已上传」这类 success toast；
 *   2. 网络面板里那条请求必须是 400（证明我们真的打到了后端，不是 mock）；
 *   3. 对照组：上传一个合法 zip → 必须是 success toast（证明测试本身没写死）。
 *
 * 用法：
 *   node app/scripts/p0-2-fakesuccess.mjs            # 自起 serve + 静态站
 *   KEEP=1 node app/scripts/p0-2-fakesuccess.mjs     # 跑完不杀进程
 *
 * 依赖 playwright-core（nodeenv 里已有）与本机 chromium，不额外装包。
 */
import { spawn } from 'node:child_process';
import { mkdirSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');            // app/
const REPO = path.resolve(ROOT, '..');
const CORE = path.join(ROOT, 'core-rs');
const UI = path.join(ROOT, 'ui');
const DATA = process.env.P02_HOME || path.join(REPO, 'data-p02');
const TMP = path.join(REPO, 'work', 'p02');
const API_PORT = Number(process.env.API_PORT || 52812);
const WEB_PORT = Number(process.env.WEB_PORT || 8121);
const BASE = `http://127.0.0.1:${API_PORT}`;
const PLAYWRIGHT_CHROME = '/root/.cache/ms-playwright/chromium-1255/chrome-linux64/chrome';

const require = createRequire(path.join(REPO, 'nodeenv', 'x.js'));
const { chromium } = require('playwright-core');

const procs = [];
const track = (p) => { procs.push(p); return p; };
function shutdown() {
  for (const p of procs) {
    if (!p.killed && p.exitCode === null) { try { p.kill('SIGTERM'); } catch { /* ignore */ } }
  }
}
process.on('SIGINT', () => { shutdown(); process.exit(130); });

function run(cmd, args, opts = {}) {
  const p = track(spawn(cmd, args, { stdio: ['ignore', 'pipe', 'pipe'], ...opts }));
  p.stdout.on('data', () => {});
  p.stderr.on('data', () => {});
  return p;
}

async function waitHttp(url, timeoutMs = 30000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    try { const r = await fetch(url); if (r.ok) return true; } catch { /* retry */ }
    await sleep(200);
  }
  return false;
}

const results = [];
let failures = 0;
const ok = (n, d = '') => { results.push(`PASS  ${n}${d ? ' · ' + d : ''}`); console.log(`\x1b[32mPASS\x1b[0m  ${n}${d ? ' · ' + d : ''}`); };
const bad = (n, d = '') => { failures += 1; results.push(`FAIL  ${n}${d ? ' · ' + d : ''}`); console.log(`\x1b[31mFAIL\x1b[0m  ${n}${d ? ' · ' + d : ''}`); };

/* 用 Go 写 zip 太绕：这里直接手搓 zip 结构（store 模式、无压缩）。
   条目名里带 `../` 就是后端必拒的那条 —— 不依赖任何外部工具。 */
function makeZip(entries) {
  const chunks = [];
  const central = [];
  let offset = 0;
  for (const [name, content] of entries) {
    const nameBuf = Buffer.from(name, 'utf8');
    const data = Buffer.from(content, 'utf8');
    const crc = crc32(data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);      // version needed
    local.writeUInt16LE(0x0800, 6);  // utf8 flag
    local.writeUInt16LE(0, 8);       // store
    local.writeUInt16LE(0, 10);      // time
    local.writeUInt16LE(0, 12);      // date
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBuf.length, 26);
    local.writeUInt16LE(0, 28);
    chunks.push(local, nameBuf, data);
    const cen = Buffer.alloc(46);
    cen.writeUInt32LE(0x02014b50, 0);
    cen.writeUInt16LE(20, 4);
    cen.writeUInt16LE(20, 6);
    cen.writeUInt16LE(0x0800, 8);
    cen.writeUInt16LE(0, 10);
    cen.writeUInt16LE(0, 12);
    cen.writeUInt16LE(0, 14);
    cen.writeUInt32LE(crc, 16);
    cen.writeUInt32LE(data.length, 20);
    cen.writeUInt32LE(data.length, 24);
    cen.writeUInt16LE(nameBuf.length, 28);
    cen.writeUInt16LE(0, 30);
    cen.writeUInt16LE(0, 32);
    cen.writeUInt16LE(0, 34);
    cen.writeUInt16LE(0, 36);
    cen.writeUInt32LE(0, 38);
    cen.writeUInt32LE(offset, 42);
    central.push(cen, nameBuf);
    offset += local.length + nameBuf.length + data.length;
  }
  const cenBuf = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(cenBuf.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...chunks, cenBuf, end]);
}

let CRC_TABLE = null;
function crc32(buf) {
  if (!CRC_TABLE) {
    CRC_TABLE = new Int32Array(256);
    for (let n = 0; n < 256; n++) {
      let c = n;
      for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
      CRC_TABLE[n] = c;
    }
  }
  let c = -1;
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ -1) >>> 0;
}

const MANIFEST = JSON.stringify({
  manifest_version: 3, name: 'P02 Demo', version: '1.0.0',
  content_scripts: [{ matches: ['<all_urls>'], js: ['cs.js'], run_at: 'document_start' }]
});

async function main() {
  mkdirSync(TMP, { recursive: true });
  if (!process.env.P02_KEEP_DATA) rmSync(DATA, { recursive: true, force: true });
  mkdirSync(DATA, { recursive: true });

  const bin = path.join(CORE, 'target', 'release', 'whorl');
  if (!existsSync(bin)) throw new Error('先构建 Rust 后端：cargo build --manifest-path app/core-rs/Cargo.toml --release --bin whorl');

  const keyProc = run(bin, ['apikey', '--home', DATA]);
  const KEY = await new Promise((res, rej) => {
    let out = '';
    keyProc.stdout.on('data', (d) => { out += d; });
    keyProc.on('exit', (c) => (c === 0 ? res(out.trim()) : rej(new Error('apikey 失败'))));
  });

  const serve = run(bin, ['serve', '--port', String(API_PORT), '--home', DATA]);
  if (!(await waitHttp(`${BASE}/health`))) throw new Error(`后端没起来 ${API_PORT}`);
  const web = run('python3', ['-m', 'http.server', String(WEB_PORT), '--bind', '127.0.0.1'], { cwd: UI });
  if (!(await waitHttp(`http://127.0.0.1:${WEB_PORT}/index.html`))) throw new Error('静态站没起来');
  ok('环境就绪', `api=${API_PORT} web=${WEB_PORT} key=${KEY.slice(0, 8)}…`);

  // 前端必须先真连后端：mockMode=off 走 ?mock=0；auto 模式下 4xx 现在也会上抛，
  // 但测试要钉的是"打到真后端"，所以显式 off。
  const browser = await chromium.launch({
    executablePath: PLAYWRIGHT_CHROME, headless: true,
    args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu']
  });
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: 'zh-CN' });

  async function newPage() {
    const page = await ctx.newPage();
    await page.addInitScript(([base, key]) => {
      localStorage.setItem('whorl.baseUrl', base);
      localStorage.setItem('whorl.apiKey', key);
      localStorage.setItem('whorl.mockPreferred', '0');   // 强制真后端
    }, [BASE, KEY]);
    await page.goto(`http://127.0.0.1:${WEB_PORT}/index.html?mock=0#/extensions`, { waitUntil: 'domcontentloaded' });
    await sleep(1200);
    return page;
  }

  /* 抓 toast：toast 是 [class*=toast] 里的文字；同时抓 HTTP 状态码。 */
  async function uploadAndCollect(page, filePath) {
    const net = [];
    page.on('response', (r) => {
      if (r.url().includes('/extensions/upload')) net.push(r.status());
    });
    const input = await page.$('input[type=file]');
    if (!input) throw new Error('扩展页没有 input[type=file]');
    await input.setInputFiles(filePath);
    await sleep(1800);
    const toasts = await page.evaluate(() => Array.from(document.querySelectorAll('[class*=toast]'))
      .map((e) => e.innerText.replace(/\s+/g, ' ').trim()).filter(Boolean));
    return { net, toasts };
  }

  // ---- 用例 1：路径穿越 zip → 后端 400 → 必须 error、不许 success ----
  const evilZip = path.join(TMP, 'trav-evil.zip');
  writeFileSync(evilZip, makeZip([
    ['manifest.json', MANIFEST],
    ['cs.js', '/*x*/'],
    ['../evil-outside.txt', 'pwn']
  ]));

  const p1 = await newPage();
  const r1 = await uploadAndCollect(p1, evilZip);
  console.log('  网络:', JSON.stringify(r1.net), 'toast:', JSON.stringify(r1.toasts));
  if (!r1.net.includes(400)) bad('非法 zip 必须打到真后端并 400', `实际状态 ${JSON.stringify(r1.net)}`);
  else ok('非法 zip 后端 400', `HTTP ${r1.net.join(',')}`);

  const hasSuccess = r1.toasts.some((t) => /扩展已上传|已上传/.test(t));
  const hasError = r1.toasts.some((t) => /上传失败/.test(t));
  if (hasSuccess) bad('非法 zip 不许出现 success toast', JSON.stringify(r1.toasts));
  else ok('非法 zip 无 success toast');
  if (!hasError) bad('非法 zip 必须出现 error toast', JSON.stringify(r1.toasts));
  else ok('非法 zip 有 error toast', r1.toasts.find((t) => /上传失败/.test(t)));
  await p1.close();

  // ---- 用例 2：合法 zip → 必须 success（证明用例 1 不是"永远不弹成功"） ----
  const goodZip = path.join(TMP, 'good.zip');
  writeFileSync(goodZip, makeZip([
    ['manifest.json', MANIFEST],
    ['cs.js', '/*x*/']
  ]));
  const p2 = await newPage();
  const r2 = await uploadAndCollect(p2, goodZip);
  console.log('  网络:', JSON.stringify(r2.net), 'toast:', JSON.stringify(r2.toasts));
  if (!r2.net.includes(200)) bad('合法 zip 应 200', JSON.stringify(r2.net));
  else ok('合法 zip 后端 200');
  if (!r2.toasts.some((t) => /扩展已上传/.test(t))) bad('合法 zip 应有 success toast', JSON.stringify(r2.toasts));
  else ok('合法 zip 有 success toast');
  await p2.close();

  await browser.close();

  // ---- 用例 3：账号导入 / RPA 保存 的 400 也必须冒出去（同一条纪律） ----
  const auth = { Authorization: `Bearer ${KEY}`, 'Content-Type': 'application/json' };
  const badAcc = await fetch(`${BASE}/accounts/batch`, {
    method: 'POST', headers: auth, body: JSON.stringify({ accounts: [{ username: '' }] })
  });
  // 后端对"全部跳过"的批次仍可能 201；这条只记录，不作为断言（避免测死后端语义）。
  console.log(`  参考：/accounts/batch 空用户名 → HTTP ${badAcc.status}`);

  console.log('\n' + results.join('\n'));
  if (failures > 0) { console.log(`\n${failures} 项失败`); process.exit(1); }
  console.log('\n全部通过');
}

main().then(() => {
  if (!process.env.KEEP) { shutdown(); setTimeout(() => process.exit(0), 300); }
}).catch((e) => {
  console.error('ERROR', e);
  shutdown();
  process.exit(1);
});
