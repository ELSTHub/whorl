#!/usr/bin/env node
/**
 * Whorl 指纹质量基准门禁（AliasMode 2026-12 指纹质量基准核心项）。
 *
 * 零第三方依赖（Node >= 22 内置 http / crypto / child_process / fetch / WebSocket）。
 * 在隔离临时 WHORL_HOME 启动 `whorl serve --debug-cdp`，创建 A/B/C 三个默认窗口，
 * 在 127.0.0.1 本地探针页内完成离线断言：
 *   1. 14 分防关联（官方信用公式：14 × min(canvas,webgl) × min(其余 5 项)）
 *      - Canvas 2D 场景图与 WebGL 着色三角形在 A/B/C 之间两两不同且异于本机原版 Chrome
 *      - 任一 canvas/WebGL 挂已知答案测试时，其信用压到 0.25
 *   2. 15e 已知答案绘图：纯色块精确、黑/红文字无彩色噪点、WebGL clear 精确、
 *      着色器整数色精确、单次 6 顶点与分两次 3 顶点像素一致
 *   3. 15b 字宽：Arial / Times New Roman / Courier New 相对本机 stock Chrome 偏差 <= 2%
 *      （允许上游 1~4‰ 的 profile 字体微缩放，拦截字体回退或严重偏移）
 *   4. 15a 同页重复读取一致：canvas / WebGL / audio 同页两次结果一致
 *   5. 15d 重启稳定：同一窗口关闭再打开后 Canvas 与 Audio 哈希不变
 *   6. native-code 与 webdriver：关键 API 均为 [native code] 且 navigator.webdriver 为 false
 *
 * 用法：
 *   node scripts/verify-benchmark-gate.mjs [--whorl <exe>] [--kernel <chrome.exe>] [--stock <chrome.exe>] [--json <out.json>]
 * 退出码：0 = 全部 PASS；1 = 任一检查 FAIL。
 */

import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/**
 * 官方四分类信用规则（只看 A、B 是否相同；C 用于区分「三家全同的非原版值」与部分重复）。
 */
export function computeBenchmarkScore(sig, stock, gfxKnownAnswerPass) {
  const entries = {
    canvas: [sig.canvas, stock?.canvas || ''],
    webgl: [sig.webgl, stock?.webgl || ''],
    audio: [sig.audio, stock?.audio || ''],
    textMetrics: [sig.textMetrics, stock?.textMetrics || ''],
    domRect: [sig.domRect, stock?.domRect || ''],
    fonts: [sig.fonts, stock?.fonts || ''],
    voices: [sig.voices, stock?.voices || ''],
  };
  const credit = {};
  const classes = {};
  for (const [k, [vals, stockVal]] of Object.entries(entries)) {
    const isGfx = k === 'canvas' || k === 'webgl';
    if (vals[0] !== vals[1]) {
      credit[k] = 1;
      classes[k] = 'different';
    } else if (vals.every((v) => v === vals[0]) && stockVal && vals[0] === stockVal) {
      credit[k] = isGfx ? 0.25 : 1;
      classes[k] = 'stock';
    } else if (vals.every((v) => v === vals[0])) {
      credit[k] = 0;
      classes[k] = 'vendor_value';
    } else {
      credit[k] = isGfx ? 0.25 : 0.5;
      classes[k] = 'unknown';
    }
  }
  const gfxCap = gfxKnownAnswerPass ? 1 : 0.25;
  const minGfx = Math.min(credit.canvas, credit.webgl, gfxCap);
  const minOther = Math.min(credit.audio, credit.textMetrics, credit.domRect, credit.fonts, credit.voices);
  return { score: Number((14 * minGfx * minOther).toFixed(2)), credit, classes };
}

/**
 * measureText 字宽线性度只读诊断（16px×4.5 / 72px / 720px÷10 与 1/256 px 对齐情况）。
 * 上游修复前仅输出 DIAG，不参与 PASS/FAIL 与退出码判定。
 */
export function evaluateMeasureTextLinearity(samples) {
  const w16 = samples?.w16;
  const w72 = samples?.w72;
  const w720 = samples?.w720;
  const valid = Number.isFinite(w16) && Number.isFinite(w72) && Number.isFinite(w720);
  const scaled16 = Number.isFinite(w16) ? w16 * 4.5 : NaN;
  const px72 = Number.isFinite(w72) ? w72 : NaN;
  const scaled720 = Number.isFinite(w720) ? w720 / 10 : NaN;
  const spread = valid ? Math.max(scaled16, px72, scaled720) - Math.min(scaled16, px72, scaled720) : NaN;
  const frac256 = Number.isFinite(px72) ? Math.abs(px72 * 256 - Math.round(px72 * 256)) : NaN;
  return {
    valid,
    scaled16,
    px72,
    scaled720,
    spread,
    frac256,
    linearAligned: Boolean(valid && spread <= 1e-6 && frac256 <= 0.001),
  };
}

const PROBE_SRC = String.raw`
(async () => {
  function fnv1a(bytes) {
    let h = 0x811c9dc5;
    for (let i = 0; i < bytes.length; i++) {
      h ^= bytes[i];
      h = Math.imul(h, 0x01000193) >>> 0;
    }
    return (h >>> 0).toString(16).padStart(8, '0') + ':' + bytes.length;
  }
  function hashStr(s) { return fnv1a(new TextEncoder().encode(s)); }
  function drawScene(ctx, w, h) {
    ctx.textBaseline = 'alphabetic';
    ctx.fillStyle = '#f60'; ctx.fillRect(125, 1, 62, 20);
    ctx.fillStyle = '#069'; ctx.font = '11pt "Times New Roman"'; ctx.fillText('Cwm fjordbank gly \u{1F603}', 2, 15);
    ctx.fillStyle = 'rgba(102, 204, 0, 0.2)'; ctx.font = '18pt Arial'; ctx.fillText('Cwm fjordbank gly \u{1F603}', 4, 45);
    ctx.globalCompositeOperation = 'multiply';
    for (const [c, x, y] of [['#f2f', 40, 40], ['#2ff', 80, 40], ['#ff2', 60, 80]]) {
      ctx.fillStyle = c; ctx.beginPath(); ctx.arc(x, y + 20, 40, 0, Math.PI * 2, true); ctx.closePath(); ctx.fill();
    }
    ctx.fillStyle = '#f9c'; ctx.beginPath(); ctx.arc(200, 80, 50, 0, Math.PI * 2, true); ctx.arc(200, 80, 20, 0, Math.PI * 2, true); ctx.fill('evenodd');
    ctx.globalCompositeOperation = 'source-over';
    const g = ctx.createLinearGradient(0, 0, w, 0); g.addColorStop(0, 'red'); g.addColorStop(0.5, 'green'); g.addColorStop(1, 'blue');
    ctx.fillStyle = g; ctx.fillRect(0, h - 12, w, 12);
    ctx.shadowBlur = 8; ctx.shadowColor = 'black'; ctx.fillStyle = 'white'; ctx.font = '16px "Segoe UI"';
    ctx.fillText('Whorl snow \u2603 \u2211 \u0416 \u6F22\u5B57', 10, h - 20);
    ctx.shadowBlur = 0;
  }

  const drawOnce2d = () => {
    const c = document.createElement('canvas'); c.width = 280; c.height = 60;
    const ctx = c.getContext('2d');
    ctx.fillStyle = '#f60'; ctx.fillRect(10, 5, 120, 40);
    ctx.fillStyle = '#069'; ctx.font = '16px Arial'; ctx.fillText('Whorl 0123456789', 4, 30);
    ctx.strokeStyle = 'rgba(102, 204, 0, 0.7)'; ctx.beginPath(); ctx.arc(200, 30, 20, 0, Math.PI * 2); ctx.stroke();
    return fnv1a(ctx.getImageData(0, 0, c.width, c.height).data);
  };
  const cPix1 = drawOnce2d();
  await new Promise((r) => setTimeout(r, 30));
  const cPix2 = drawOnce2d();

  const gc = document.createElement('canvas'); gc.width = 256; gc.height = 128;
  const gl = gc.getContext('webgl', { preserveDrawingBuffer: true, antialias: false });
  let webglH = '', webglRepeat = false;
  if (gl) {
    const vs = gl.createShader(gl.VERTEX_SHADER);
    gl.shaderSource(vs, 'attribute vec2 p; varying vec2 v; void main(){ v=p; gl_Position=vec4(p,0.,1.); }'); gl.compileShader(vs);
    const fs = gl.createShader(gl.FRAGMENT_SHADER);
    gl.shaderSource(fs, 'precision highp float; varying vec2 v; void main(){ gl_FragColor=vec4(v.x*0.5+0.5, v.y*0.5+0.5, 0.6, 1.); }'); gl.compileShader(fs);
    const pr = gl.createProgram(); gl.attachShader(pr, vs); gl.attachShader(pr, fs); gl.linkProgram(pr); gl.useProgram(pr);
    const b = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, b);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.9,-0.8, 0.95,-0.6, -0.2,0.9, 0.3,-0.7, 0.9,0.85, -0.5,0.6]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(pr, 'p'); gl.enableVertexAttribArray(loc); gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    const drawOnce = () => {
      gl.viewport(0, 0, 256, 128); gl.clearColor(0.1, 0.2, 0.3, 1); gl.clear(gl.COLOR_BUFFER_BIT);
      gl.drawArrays(gl.TRIANGLES, 0, 6);
      const px = new Uint8Array(256 * 128 * 4); gl.readPixels(0, 0, 256, 128, gl.RGBA, gl.UNSIGNED_BYTE, px);
      return px;
    };
    const p1 = drawOnce(), p2 = drawOnce();
    webglH = fnv1a(p1);
    webglRepeat = fnv1a(p1) === fnv1a(p2);
  }

  async function audioHash() {
    const ac = new OfflineAudioContext(1, 5000, 44100);
    const osc = ac.createOscillator(); osc.type = 'triangle'; osc.frequency.value = 10000;
    const comp = ac.createDynamicsCompressor();
    comp.threshold.value = -50; comp.knee.value = 40; comp.ratio.value = 12; comp.attack.value = 0; comp.release.value = 0.25;
    osc.connect(comp); comp.connect(ac.destination); osc.start(0);
    const buf = await ac.startRendering();
    const copy = new Float32Array(buf.getChannelData(0).slice(4500, 5000));
    return fnv1a(new Uint8Array(copy.buffer));
  }
  const a1 = await audioHash(), a2 = await audioHash();

  const ka = {};
  {
    const t = document.createElement('canvas'); t.width = 200; t.height = 80;
    const tc = t.getContext('2d', { willReadFrequently: true });
    tc.fillStyle = '#fff'; tc.fillRect(0, 0, 200, 80);
    tc.fillStyle = '#000'; tc.fillRect(0, 0, 50, 50); tc.fillStyle = '#f00'; tc.fillRect(60, 0, 50, 50);
    const fd = tc.getImageData(0, 0, 200, 80).data;
    const px = (x, y) => [fd[(y*200+x)*4], fd[(y*200+x)*4+1], fd[(y*200+x)*4+2], fd[(y*200+x)*4+3]];
    ka.flatColorsExact = JSON.stringify(px(10, 10)) === '[0,0,0,255]' && JSON.stringify(px(70, 10)) === '[255,0,0,255]' && JSON.stringify(px(150, 10)) === '[255,255,255,255]';

    tc.fillStyle = '#fff'; tc.fillRect(0, 0, 200, 80);
    tc.fillStyle = '#000'; tc.font = 'bold 40px Arial'; tc.textBaseline = 'top'; tc.fillText('Hamb', 5, 10);
    const bd = tc.getImageData(0, 0, 200, 80).data;
    let blackOther = 0;
    for (let i = 0; i < bd.length; i += 4) if (bd[i] !== bd[i+1] || bd[i+1] !== bd[i+2]) blackOther++;
    tc.fillStyle = '#fff'; tc.fillRect(0, 0, 200, 80);
    tc.fillStyle = '#f00'; tc.fillText('Hamb', 5, 10);
    const rd = tc.getImageData(0, 0, 200, 80).data;
    let redOther = 0;
    for (let i = 0; i < rd.length; i += 4) if (!(rd[i] >= rd[i+1] && rd[i+1] === rd[i+2])) redOther++;
    ka.textColorPass = blackOther === 0 && redOther === 0;
    ka.blackTextColored = blackOther;
    ka.redTextOffHue = redOther;

    const wc = document.createElement('canvas'); wc.width = 32; wc.height = 32;
    const wgl = wc.getContext('webgl', { preserveDrawingBuffer: true, antialias: false });
    if (wgl) {
      wgl.viewport(0, 0, 32, 32);
      wgl.clearColor(0.2, 0.4, 0.6, 1.0); wgl.clear(wgl.COLOR_BUFFER_BIT);
      const cp = new Uint8Array(4); wgl.readPixels(16, 16, 1, 1, wgl.RGBA, wgl.UNSIGNED_BYTE, cp);
      ka.glClearExact = cp[0] === 51 && cp[1] === 102 && cp[2] === 153 && cp[3] === 255;
      const mkSh = (type, src) => { const s = wgl.createShader(type); wgl.shaderSource(s, src); wgl.compileShader(s); return s; };
      const p = wgl.createProgram();
      wgl.attachShader(p, mkSh(wgl.VERTEX_SHADER, 'attribute vec2 p; void main(){ gl_Position = vec4(p, 0.0, 1.0); }'));
      wgl.attachShader(p, mkSh(wgl.FRAGMENT_SHADER, 'precision highp float; void main(){ gl_FragColor = vec4(51.0/255.0, 102.0/255.0, 153.0/255.0, 1.0); }'));
      wgl.linkProgram(p); wgl.useProgram(p);
      const buf = wgl.createBuffer(); wgl.bindBuffer(wgl.ARRAY_BUFFER, buf);
      wgl.bufferData(wgl.ARRAY_BUFFER, new Float32Array([-1,-1, 1,-1, -1,1, -1,1, 1,-1, 1,1]), wgl.STATIC_DRAW);
      const loc = wgl.getAttribLocation(p, 'p'); wgl.enableVertexAttribArray(loc); wgl.vertexAttribPointer(loc, 2, wgl.FLOAT, false, 0, 0);
      wgl.clearColor(0, 0, 0, 1); wgl.clear(wgl.COLOR_BUFFER_BIT);
      wgl.drawArrays(wgl.TRIANGLES, 0, 6);
      const one = new Uint8Array(32 * 32 * 4); wgl.readPixels(0, 0, 32, 32, wgl.RGBA, wgl.UNSIGNED_BYTE, one);
      wgl.clear(wgl.COLOR_BUFFER_BIT);
      wgl.drawArrays(wgl.TRIANGLES, 0, 3); wgl.drawArrays(wgl.TRIANGLES, 3, 3);
      const two = new Uint8Array(32 * 32 * 4); wgl.readPixels(0, 0, 32, 32, wgl.RGBA, wgl.UNSIGNED_BYTE, two);
      let same = true, whole = true;
      for (let i = 0; i < one.length; i++) {
        if (one[i] !== two[i]) same = false;
        if (i % 4 !== 3 && one[i] !== [51, 102, 153][i % 4]) whole = false;
      }
      ka.glOneVsTwoCallsSame = same;
      ka.glShaderWholeNumbersPass = whole;
    } else {
      ka.glClearExact = false; ka.glOneVsTwoCallsSame = false; ka.glShaderWholeNumbersPass = false;
    }
  }
  const gfxKnownAnswerPass = Boolean(ka.flatColorsExact && ka.textColorPass && ka.glClearExact && ka.glOneVsTwoCallsSame && ka.glShaderWholeNumbersPass);

  const tc2 = document.createElement('canvas').getContext('2d');
  const fontWidths = {};
  for (const f of ['Arial', 'Times New Roman', 'Courier New']) {
    tc2.font = '16px "' + f + '"';
    fontWidths[f] = tc2.measureText('Cwm fjordbank glyphs vext quiz').width;
  }
  const tlinCtx = document.createElement('canvas').getContext('2d');
  tlinCtx.font = '16px Arial';
  const tlinW16 = tlinCtx.measureText('mmMwWLliI0fiflO&1').width;
  tlinCtx.font = '72px Arial';
  const tlinW72 = tlinCtx.measureText('mmMwWLliI0fiflO&1').width;
  tlinCtx.font = '720px Arial';
  const tlinW720 = tlinCtx.measureText('mmMwWLliI0fiflO&1').width;
  const textLinearitySamples = { w16: tlinW16, w72: tlinW72, w720: tlinW720 };
  const holder = document.createElement('div'); document.body.appendChild(holder);
  const rectParts = [];
  for (const f of ['Arial', 'Times New Roman', 'Courier New', 'Segoe UI']) {
    const sp = document.createElement('span'); sp.style.fontFamily = f; sp.style.fontSize = '16px'; sp.textContent = 'Cwm fjordbank glyphs vext quiz';
    holder.appendChild(sp);
    const r = sp.getBoundingClientRect();
    rectParts.push([r.width, r.height, sp.offsetWidth, sp.offsetHeight]);
    sp.remove();
  }
  holder.remove();

  const fontCandidates = ['Arial', 'Arial Black', 'Arial Narrow', 'Bahnschrift', 'Calibri', 'Cambria', 'Cambria Math', 'Candara', 'Cascadia Code', 'Cascadia Mono', 'Century Gothic', 'Comic Sans MS', 'Consolas', 'Constantia', 'Corbel', 'Courier New', 'Dubai', 'Ebrima', 'Franklin Gothic Medium', 'Gabriola', 'Gadugi', 'Georgia', 'Impact', 'Ink Free', 'Javanese Text', 'Leelawadee UI', 'Lucida Console', 'Lucida Handwriting', 'Lucida Sans Unicode', 'Malgun Gothic', 'Microsoft Himalaya', 'Microsoft JhengHei', 'Microsoft JhengHei UI', 'Microsoft Sans Serif', 'Microsoft YaHei', 'Microsoft YaHei UI', 'MingLiU', 'MS Gothic', 'MS PGothic', 'MS UI Gothic', 'Myanmar Text', 'Nirmala UI', 'Palatino Linotype', 'Segoe Print', 'Segoe Script', 'Segoe UI', 'Segoe UI Emoji', 'Segoe UI Historic', 'Segoe UI Symbol', 'SimHei', 'SimSun', 'Sitka', 'Sitka Banner', 'Sitka Display', 'Sitka Heading', 'Sitka Small', 'Sitka Subheading', 'Sitka Text', 'Sylfaen', 'Tahoma', 'Times New Roman', 'Trebuchet MS', 'Verdana', 'Yu Gothic', 'Yu Gothic UI', 'Garamond', 'Book Antiqua', 'Bookman Old Style', 'Century Schoolbook', 'Arial Rounded MT Bold', 'Bell MT', 'Bodoni MT', 'Bradley Hand ITC', 'Britannic Bold', 'Brush Script MT', 'Calisto MT', 'Centaur', 'Cooper Black', 'Copperplate Gothic Bold', 'Curlz MT', 'Elephant', 'Engravers MT', 'Felix Titling', 'Forte', 'Freestyle Script', 'Gill Sans MT', 'Goudy Old Style', 'Haettenschweiler', 'Harlow Solid Italic', 'High Tower Text', 'Imprint MT Shadow', 'Juice ITC', 'Kristen ITC', 'Mistral', 'Monotype Corsiva', 'Old English Text MT', 'Onyx', 'Palace Script MT', 'Papyrus', 'Perpetua', 'Perpetua Titling MT', 'Playbill', 'Poor Richard', 'Pristina', 'Rage Italic', 'Ravie', 'Rockwell', 'Script MT Bold', 'Showcard Gothic', 'Stencil', 'Viner Hand ITC', 'Vivaldi', 'Vladimir Script'];
  // Upstream visibleFonts(): compare against a guaranteed-missing family under 3 fallbacks.
  const fctx = document.createElement('canvas').getContext('2d');
  const fw = (family, fallback) => { fctx.font = '72px "' + family + '", ' + fallback; return fctx.measureText('mmmmmmmmmmlli1WQ@#&').width; };
  const baseMissing = { monospace: fw('__whorl_no_such_font__', 'monospace'), serif: fw('__whorl_no_such_font__', 'serif'), 'sans-serif': fw('__whorl_no_such_font__', 'sans-serif') };
  const fontsFound = fontCandidates.filter((f) => ['monospace', 'serif', 'sans-serif'].some((fb) => fw(f, fb) !== baseMissing[fb]));

  let voices = speechSynthesis.getVoices();
  for (let i = 0; i < 40 && voices.length === 0; i++) {
    await new Promise((r) => setTimeout(r, 250));
    voices = speechSynthesis.getVoices();
  }

  const nat = (fn) => { try { return Function.prototype.toString.call(fn).includes('[native code]'); } catch { return false; } };
  const uaDesc = Object.getOwnPropertyDescriptor(Navigator.prototype, 'userAgent');

  window.__benchResult = {
    hashes: {
      canvas: cPix1,
      webgl: webglH,
      audio: a1,
      textMetrics: hashStr(JSON.stringify(fontWidths)),
      domRect: hashStr(JSON.stringify(rectParts)),
      fonts: hashStr(fontsFound.join(',')),
      voices: hashStr(voices.filter((v) => v.localService !== false).map((v) => v.name + '|' + v.lang).sort().join(';')),
    },
    repeatSame: { canvas: cPix1 === cPix2, webgl: webglRepeat, audio: a1 === a2 },
    fontWidths,
    textLinearitySamples,
    geometry: {
      scrW: screen.width, scrH: screen.height, aw: screen.availWidth, ah: screen.availHeight,
      dpr: devicePixelRatio, sx: screenX, sy: screenY, ow: outerWidth, oh: outerHeight,
    },
    fontsMissing: fontCandidates.filter((f) => !fontsFound.includes(f)),
    gfxKnownAnswerPass,
    knownAnswer: ka,
    native: {
      allOk: [nat(HTMLCanvasElement.prototype.toDataURL), nat(CanvasRenderingContext2D.prototype.getImageData), nat(HTMLCanvasElement.prototype.getContext), nat(CanvasRenderingContext2D.prototype.measureText), nat(window.speechSynthesis.getVoices.bind(window.speechSynthesis)), nat(uaDesc && uaDesc.get)].every(Boolean),
      webdriver: navigator.webdriver === true,
    },
  };
})();
`;

function parseArgs(argv) {
  const opts = { whorl: '', kernel: '', stock: '', jsonOut: '', keepHome: false, headful: false, noiseOff: false, help: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--help' || a === '-h') opts.help = true;
    else if (a === '--whorl') opts.whorl = argv[++i] || '';
    else if (a === '--kernel') opts.kernel = argv[++i] || '';
    else if (a === '--stock') opts.stock = argv[++i] || '';
    else if (a === '--json') opts.jsonOut = argv[++i] || '';
    else if (a === '--keep-home') opts.keepHome = true;
    else if (a === '--headful') opts.headful = true;
    else if (a === '--noise-off') opts.noiseOff = true;
    else throw new Error(`未知参数: ${a}`);
  }
  return opts;
}

async function freePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.once('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const p = srv.address().port;
      srv.close(() => resolve(p));
    });
  });
}

async function getJson(url, timeoutMs = 2000) {
  const ctrl = new AbortController();
  const t = setTimeout(() => ctrl.abort(), timeoutMs);
  try {
    const r = await fetch(url, { signal: ctrl.signal });
    if (!r.ok) throw new Error(`HTTP ${r.status}`);
    return await r.json();
  } finally {
    clearTimeout(t);
  }
}

async function pageTargetWs(port) {
  for (let i = 0; i < 60; i++) {
    try {
      const tabs = await getJson(`http://127.0.0.1:${port}/json/list`, 2000);
      const page = tabs.find((t) => t.type === 'page' && !String(t.url).startsWith('devtools://'));
      if (page?.webSocketDebuggerUrl) return page.webSocketDebuggerUrl;
    } catch {}
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`CDP 127.0.0.1:${port} 在超时内未就绪`);
}

class Cdp {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.id = 0;
    this.pending = new Map();
  }
  connect() {
    return new Promise((resolve, reject) => {
      const ws = new WebSocket(this.wsUrl);
      this.ws = ws;
      ws.addEventListener('open', () => resolve(), { once: true });
      ws.addEventListener('error', (e) => reject(new Error(e.message || 'WebSocket error')), { once: true });
      ws.addEventListener('message', (ev) => {
        const m = JSON.parse(String(ev.data));
        if (m.id && this.pending.has(m.id)) {
          const p = this.pending.get(m.id);
          this.pending.delete(m.id);
          clearTimeout(p.timer);
          if (m.error) p.reject(new Error(JSON.stringify(m.error)));
          else p.resolve(m.result || {});
        }
      });
    });
  }
  send(method, params = {}) {
    return new Promise((resolve, reject) => {
      const id = ++this.id;
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`CDP ${method} timeout`));
      }, 60000);
      this.pending.set(id, { resolve, reject, timer });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async evaluate(expression) {
    const r = await this.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(`页面执行异常: ${JSON.stringify(r.exceptionDetails).slice(0, 300)}`);
    return r.result?.value;
  }
  close() {
    try { this.ws?.close(); } catch {}
  }
}

async function probeOnCdp(port, url) {
  const wsUrl = await pageTargetWs(port);
  const cdp = new Cdp(wsUrl);
  await cdp.connect();
  try {
    await cdp.send('Page.enable');
    await cdp.send('Page.navigate', { url });
    await new Promise((r) => setTimeout(r, 1200));
    return await cdp.evaluate(`(async () => {
      (0, eval)(${JSON.stringify(PROBE_SRC)});
      const t0 = Date.now();
      while (!window.__benchResult && Date.now() - t0 < 30000) await new Promise((r) => setTimeout(r, 200));
      return window.__benchResult;
    })()`);
  } finally {
    cdp.close();
  }
}

function findExisting(explicit, candidates) {
  if (explicit) {
    const p = path.resolve(explicit);
    if (!fs.existsSync(p)) throw new Error(`指定文件不存在: ${p}`);
    return p;
  }
  for (const c of candidates.filter(Boolean)) {
    const p = path.isAbsolute(c) ? c : path.join(REPO_ROOT, c);
    if (fs.existsSync(p)) return p;
  }
  return '';
}

async function sampleBareKernel(exe, extraArgs, udd, url) {
  fs.mkdirSync(udd, { recursive: true });
  const port = await freePort();
  const outFd = fs.openSync(path.join(udd, 'chrome.log'), 'w');
  const child = spawn(exe, [
    `--user-data-dir=${udd}`, '--no-first-run', '--no-default-browser-check',
    '--window-size=1280,800', '--force-device-scale-factor=1',
    ...(process.platform === 'win32' ? ['--disable-gpu-sandbox'] : []),
    `--remote-debugging-port=${port}`, ...extraArgs, url,
  ], { stdio: ['ignore', outFd, outFd], windowsHide: true });
  try {
    return await probeOnCdp(port, url);
  } finally {
    try { spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }); } catch {}
  }
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log('用法: node scripts/verify-benchmark-gate.mjs [--whorl <exe>] [--kernel <chrome.exe>] [--stock <chrome.exe>] [--json <out.json>] [--headful]');
    process.exit(0);
  }

  const exeSuffix = process.platform === 'win32' ? '.exe' : '';
  const kernelRel = process.platform === 'win32'
    ? 'aliasmode-chromium-159.0.8154.113-windows-x64'
    : 'aliasmode-chromium-159.0.8154.113-linux-x64';

  const candidates = [
    'app/core-rs/target/release/whorl' + exeSuffix,
    'app/core-rs/target/debug/whorl' + exeSuffix,
  ];
  const kernelCandidates = [
    `data/kernel/${kernelRel}/chrome${exeSuffix}`,
    `vendor/${kernelRel}/chrome${exeSuffix}`,
    `kernel/${kernelRel}/chrome${exeSuffix}`,
  ];
  if (process.platform === 'win32') {
    try {
      const ps = spawnSync('powershell', ['-NoProfile', '-Command', "Get-ItemProperty 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKCU:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*' -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq 'Whorl' -and $_.InstallLocation } | ForEach-Object { $_.InstallLocation.Trim('\"') }"], { encoding: 'utf8', windowsHide: true });
      for (const line of String(ps.stdout || '').split(/\r?\n/).map((s) => s.trim()).filter(Boolean)) {
        kernelCandidates.push(path.join(line, 'kernel', kernelRel, `chrome${exeSuffix}`));
      }
    } catch {}
  }

  const resolveKernelArg = (raw) => {
    if (!raw) return '';
    const p = path.resolve(raw);
    if (!fs.existsSync(p)) throw new Error(`指定内核路径不存在: ${p}`);
    if (fs.statSync(p).isFile()) return p;
    const sub = path.join(p, `chrome${exeSuffix}`);
    if (fs.existsSync(sub)) return sub;
    const nested = path.join(p, kernelRel, `chrome${exeSuffix}`);
    if (fs.existsSync(nested)) return nested;
    return '';
  };

  const whorlExe = findExisting(opts.whorl || process.env.WHORL_BIN || '', candidates);
  const kernelArg = opts.kernel || process.env.WHORL_KERNEL || '';
  const kernelExe = kernelArg ? resolveKernelArg(kernelArg) : findExisting('', kernelCandidates);
  const stockExe = findExisting(opts.stock || process.env.WHORL_STOCK_CHROME || '', [
    'C:/Program Files/Google/Chrome/Application/chrome.exe',
    'C:/Program Files (x86)/Google/Chrome/Application/chrome.exe',
  ]);
  if (!whorlExe || !kernelExe) {
    if (process.env.WHORL_BENCH_GATE_OPTIONAL === '1') {
      console.warn(`[benchmark-gate] SKIP 缺少前置二进制：whorl=${whorlExe || '未找到'} kernel=${kernelExe || '未找到'}`);
      process.exit(0);
    }
    console.error(`[benchmark-gate] 缺少前置二进制：whorl=${whorlExe || '未找到'} kernel=${kernelExe || '未找到'}（请先用 --whorl / --kernel 指定）`);
    process.exit(1);
  }

  const checks = [];
  const addCheck = (id, ok, detail) => {
    checks.push({ id, status: ok ? 'PASS' : 'FAIL', detail });
    const s = JSON.stringify(detail);
    console.log(`${ok ? 'PASS' : 'FAIL'} ${id}  ${s.length > 260 ? s.slice(0, 260) + '…' : s}`);
    return ok;
  };
  const diagnostics = [];
  const addDiag = (id, status, detail) => {
    diagnostics.push({ id, status, detail });
    console.log(`DIAG ${id} [${status}] ${JSON.stringify(detail)}`);
  };

  const probeHtml = '<!doctype html><html><head><meta charset="utf-8"><title>whorl-benchmark-probe</title></head><body>probe</body></html>';
  const httpServer = http.createServer((_req, res) => {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' });
    res.end(probeHtml);
  });
  await new Promise((resolve) => httpServer.listen(0, '127.0.0.1', resolve));
  const probeUrl = `http://127.0.0.1:${httpServer.address().port}/probe`;

  const home = path.join(os.tmpdir(), `whorl-bench-gate-${process.pid}`);
  fs.mkdirSync(home, { recursive: true });
  const servePort = await freePort();
  const base = `http://127.0.0.1:${servePort}`;
  const env = { ...process.env, WHORL_HOME: home, WHORL_KERNEL: kernelExe };
  env.WHORL_WINDOWS_HEADFUL = opts.headful ? '1' : '0';
  delete env.WHORL_ALLOW_ORIGINS;

  const serveOutChunks = [];
  let serveOutBuf = '';
  const serve = spawn(whorlExe, ['serve', '--home', home, '--addr', `127.0.0.1:${servePort}`, '--debug-cdp', '--print-key'], {
    env, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true,
  });
  serve.stdout.on('data', (d) => { serveOutBuf += d.toString(); });
  serve.stderr.on('data', (d) => { serveOutChunks.push(d.toString()); });

  let cleanupDone = false;
  const cleanup = async () => {
    if (cleanupDone) return;
    cleanupDone = true;
    try { serve.kill(); } catch {}
    if (process.platform === 'win32') {
      const safeHome = home.replace(/'/g, "''");
      try {
        spawnSync('powershell', ['-NoProfile', '-Command', `Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" | Where-Object { $_.CommandLine -like '*${safeHome}*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }`], { stdio: 'ignore', windowsHide: true });
      } catch {}
    }
    await new Promise((r) => setTimeout(r, 1200));
    if (!opts.keepHome) {
      try { fs.rmSync(home, { recursive: true, force: true }); } catch {}
    }
    try { httpServer.close(); } catch {}
  };

  const api = async (key, method, p, body) => {
    const r = await fetch(base + p, {
      method,
      headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' },
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
    const txt = await r.text();
    if (!r.ok) throw new Error(`${method} ${p} -> HTTP ${r.status}: ${txt.slice(0, 200)}`);
    return txt ? JSON.parse(txt) : {};
  };

  const findWindowCdpPort = (wid) => {
    const rtPath = path.join(home, 'runtime.json');
    if (fs.existsSync(rtPath)) {
      try {
        const rt = JSON.parse(fs.readFileSync(rtPath, 'utf8'));
        const items = Array.isArray(rt) ? rt : (rt.windows || rt.sessions || Object.values(rt));
        for (const v of items) {
          if (v && typeof v === 'object' && (v.windowId === wid || v.id === wid || v.window_id === wid) && Number(v.port) > 0) {
            return Number(v.port);
          }
        }
      } catch {}
    }
    return 0;
  };

  const openAndProbe = async (key, wid) => {
    await api(key, 'POST', `/windows/${encodeURIComponent(wid)}/open`, {});
    let port = 0;
    for (let i = 0; i < 50 && !port; i++) {
      port = findWindowCdpPort(wid);
      if (!port) await new Promise((r) => setTimeout(r, 200));
    }
    if (!port && process.platform === 'win32') {
      const ps = spawnSync('powershell', ['-NoProfile', '-Command', `(Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" | Where-Object { $_.CommandLine -like '*${wid}*' -and $_.CommandLine -notlike '*--type=*' }).CommandLine`], { encoding: 'utf8', windowsHide: true });
      const m = String(ps.stdout || '').match(/remote-debugging-port=(\d+)/);
      if (m) port = Number(m[1]);
    }
    if (!port) throw new Error(`窗口 ${wid} 未暴露 debug CDP 端口（确认 serve 带了 --debug-cdp）`);
    return probeOnCdp(port, probeUrl);
  };

  try {
    let apiKey = '';
    for (let i = 0; i < 60; i++) {
      const m = serveOutBuf.match(/whorl_[a-f0-9]{48}/);
      if (m) { apiKey = m[0]; break; }
      try { await getJson(`${base}/health`, 1000); } catch {}
      await new Promise((r) => setTimeout(r, 250));
    }
    if (!apiKey) throw new Error('未从 whorl serve 输出中获取到 api-key');
    let healthy = false;
    for (let i = 0; i < 40; i++) {
      try { await getJson(`${base}/health`, 1000); healthy = true; break; } catch {}
      await new Promise((r) => setTimeout(r, 250));
    }
    if (!healthy) throw new Error(`隔离 serve 未就绪: ${serveOutChunks.join('').slice(0, 300)}`);

    const stockSample = stockExe
      ? await sampleBareKernel(stockExe, opts.headful ? [] : ['--headless=new'], path.join(os.tmpdir(), `whorl-stock-ref-${process.pid}`), probeUrl).catch((e) => {
          console.log(`[benchmark-gate] stock Chrome 基线采集失败，字宽参照回退到窗口中位数：${e.message}`);
          return null;
        })
      : null;

    const ids = [];
    const gateSeeds = [1001, 1002, 1003];
    for (let i = 0; i < 3; i++) {
      const label = String.fromCharCode(65 + i);
      const created = await api(apiKey, 'POST', '/windows', {
        name: `bench-gate-${label}`,
        count: 1,
        seed: gateSeeds[i],
        osType: 'windows',
        coreType: 'chrome',
        coreVersion: '159.0.8154.113',
        // Must mirror the default UI create request (WindowFormModal); --noise-off is a self-test regression case.
        fingerprintNoise: !opts.noiseOff,
        hostGpu: false,
        hideMediaDevices: false,
        screenPreset: null,
        windowWidth: 1280,
        windowHeight: 800,
      });
      const wid = created.id || (Array.isArray(created) && created[0]?.id);
      if (!wid) throw new Error(`创建窗口 ${label} 失败: ${JSON.stringify(created).slice(0, 200)}`);
      ids.push(wid);
    }

    const windows = [];
    for (const wid of ids) windows.push(await openAndProbe(apiKey, wid));
    if (windows.some((w) => !w || w.native === undefined)) {
      throw new Error(`探针返回不完整: ${JSON.stringify(windows.map((w) => Object.keys(w || {})))}`);
    }

    const gfxKaAll = windows.every((w) => w.gfxKnownAnswerPass);
    const sigFull = {};
    for (const k of ['canvas', 'webgl', 'audio', 'textMetrics', 'domRect', 'fonts', 'voices']) {
      sigFull[k] = windows.map((w) => w.hashes[k]);
    }
    const stockHashes = stockSample?.hashes || null;
    const scored = computeBenchmarkScore(sigFull, stockHashes || {}, gfxKaAll);

    const pairwiseDiff = (arr) => arr[0] !== arr[1] && arr[1] !== arr[2] && arr[0] !== arr[2];
    addCheck('14pt.canvas-pairwise-different', pairwiseDiff(sigFull.canvas), sigFull.canvas);
    addCheck('14pt.webgl-pairwise-different', pairwiseDiff(sigFull.webgl), sigFull.webgl);
    if (stockHashes) {
      addCheck('14pt.not-stock-canvas-webgl', sigFull.canvas[0] !== stockHashes.canvas && sigFull.webgl[0] !== stockHashes.webgl, { stockCanvas: stockHashes.canvas, stockWebgl: stockHashes.webgl });
    }
    addCheck('14pt.official-credit-score-14', scored.score === 14, { score: scored.score, classes: scored.classes });

    addCheck('15e.known-answer-drawing-all-pass', gfxKaAll, windows.map((w) => w.knownAnswer));
    addCheck('15a.same-page-repeat-identical', windows.every((w) => w.repeatSame.canvas && w.repeatSame.webgl && w.repeatSame.audio), windows.map((w) => w.repeatSame));

    let maxRelDiff = 0;
    const sampleDetails = [];
    for (const f of ['Arial', 'Times New Roman', 'Courier New']) {
      const ref = stockSample?.fontWidths?.[f] || windows[0].fontWidths[f];
      for (let i = 0; i < 3; i++) {
        const w = windows[i].fontWidths[f];
        const rel = ref > 0 ? Math.abs(w - ref) / ref : 1;
        maxRelDiff = Math.max(maxRelDiff, rel);
        sampleDetails.push(`${f}#${i}=${w}(${Number((rel * 100).toFixed(3))}%)`);
      }
    }
    addCheck('15b.font-widths-match-stock-2pct', maxRelDiff <= 0.02, { maxRelDiffPct: Number((maxRelDiff * 100).toFixed(3)), samples: sampleDetails.slice(0, 3) });
    // Read-only diagnostic only: upstream measureText linearity under --fingerprint-noise is a known boundary.
    const runLinearityDiag = (target, samples) => {
      const lin = evaluateMeasureTextLinearity(samples);
      const status = !lin.valid ? 'SKIP' : lin.linearAligned ? 'ALIGNED' : 'DRIFT';
      addDiag('diag.measureText-linearity', status, { target, ...lin });
      return lin;
    };
    if (stockSample) runLinearityDiag('stock', stockSample.textLinearitySamples);
    for (let i = 0; i < windows.length; i++) {
      windows[i].textLinearity = runLinearityDiag(`window-${String.fromCharCode(65 + i)}`, windows[i].textLinearitySamples);
    }
    addCheck('14.native-code-and-webdriver-clean', windows.every((w) => w.native.allOk && !w.native.webdriver), windows.map((w) => w.native));

    const geoOk = windows.every((w) => {
      const g = w.geometry;
      if (!g) return false;
      return g.ow <= g.aw && g.oh <= g.ah && g.sx >= 0 && g.sy >= 0 &&
        g.sx + g.ow <= g.scrW && g.sy + g.oh <= g.scrH && g.ah <= g.scrH && g.ah > 0;
    });
    addCheck('geo.window-fits-inside-screen', geoOk, windows.map((w) => w.geometry));

    await api(apiKey, 'POST', `/windows/${encodeURIComponent(ids[0])}/close`, {});
    await new Promise((r) => setTimeout(r, 1500));
    const afterRestart = await openAndProbe(apiKey, ids[0]);
    addCheck('15d.restart-canvas-audio-stable', afterRestart?.hashes?.canvas === windows[0].hashes.canvas && afterRestart?.hashes?.audio === windows[0].hashes.audio, {
      before: [windows[0].hashes.canvas, windows[0].hashes.audio],
      after: [afterRestart?.hashes?.canvas, afterRestart?.hashes?.audio],
    });

    if (opts.jsonOut) {
      const outPath = path.resolve(opts.jsonOut);
      fs.mkdirSync(path.dirname(outPath), { recursive: true });
      fs.writeFileSync(outPath, JSON.stringify({ score14: scored.score, classes: scored.classes, credit: scored.credit, checks, diagnostics, windows }, null, 2), 'utf8');
    }
  } catch (err) {
    addCheck('runner.completed-without-error', false, String(err?.message || err));
  } finally {
    await cleanup();
  }

  const failed = checks.filter((c) => c.status === 'FAIL').length;
  console.log(`\n[benchmark-gate] ${checks.length - failed} PASS, ${failed} FAIL`);
  process.exit(failed ? 1 : 0);
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  main().catch((e) => { console.error(e); process.exit(1); });
}
