/**
 * 07-profile-launcher.js — 完整可跑：一个 profile = 一个 browser 进程 + 全套指纹
 *
 * 这是「Node 注入实现骨架」的总装文件。它把 01~06 六个模块拼起来：
 *   01 canvas / 02 webgl / 03 audio / 04 navigator / 05 webrtc / 06 proxy
 *
 * 两种运行模式：
 *   (A) CHROME_EXE 指向 fingerprint-chromium  -> 指纹由内核 flag 完成，
 *       JS 注入作为「补刀」只处理内核没管的项（如 RTCPeerConnection 过滤）
 *   (B) CHROME_EXE 指向官方 Chromium/Chrome  -> 全靠 JS 注入，能力弱一档
 *
 * 依赖：playwright-core（不要装 playwright 全量包，避免下浏览器）
 *   npm i playwright-core
 *
 * 运行：
 *   CHROME_EXE=/path/to/chrome node 07-profile-launcher.js
 *   CHROME_EXE=/path/to/chrome HEADFUL=1 node 07-profile-launcher.js   # 需 Xvfb
 */
'use strict';

const path = require('path');
const fs = require('fs');
const { chromium } = require('playwright-core');

const canvasMod = require('./01-canvas.js');
const webglMod = require('./02-webgl.js');
const audioMod = require('./03-audio.js');
const navMod = require('./04-navigator.js');
const wrtcMod = require('./05-webrtc.js');
const proxyMod = require('./06-proxy.js');

/** 一个 profile 的完整描述（也是你数据库里该存的 schema） */
const PROFILE = {
  id: 'prof-0001',
  seed: 12345,
  platform: 'windows',            // windows | macos | linux
  platformVersion: '10.0.0',
  brand: 'Chrome',                // Chrome | Edge | Opera | Vivaldi
  brandVersion: null,
  hardwareConcurrency: 16,
  deviceMemory: 8,
  locale: 'en-US',
  languages: ['en-US', 'en'],
  timezone: 'America/New_York',
  timezoneOffset: 300,            // 分钟，纽约 EST = 300
  screen: { width: 1920, height: 1080, availWidth: 1920, availHeight: 1040, colorDepth: 24, pixelDepth: 24 },
  devicePixelRatio: 1,
  gpu: {
    vendor: 'Google Inc. (NVIDIA)',
    renderer: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
  },
  webrtc: { mode: 'strip', publicIp: '203.0.113.9' },
  proxy: null,                     // { type:'socks5', host:'10.0.0.5', port:1080, username, password }
  userDataDir: './profiles/prof-0001',
};

/** 由 profile 推导 UA —— 必须和 platform / brand 自洽，否则 UA-CH 与 UA 打架 */
function buildUA(p) {
  const ver = p.brandVersion || '150.0.0.0';
  const chromeVer = '150.0.0.0';
  const osPart = {
    windows: 'Windows NT 10.0; Win64; x64',
    macos: 'Macintosh; Intel Mac OS X 10_15_7',
    linux: 'X11; Linux x86_64',
  }[p.platform] || 'X11; Linux x86_64';
  const brandSuffix = {
    Chrome: '',
    Edge: ` Edg/${ver}`,
    Opera: ` OPR/${ver}`,
    Vivaldi: ` Vivaldi/${ver}`,
  }[p.brand] || '';
  return `Mozilla/5.0 (${osPart}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${chromeVer} Safari/537.36${brandSuffix}`;
}

/** 组装内核启动参数（fingerprint-chromium 专用） */
function buildChromeArgs(p, opts = {}) {
  const args = [
    '--no-sandbox',
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-features=Translate,OptimizationHints',
    `--fingerprint=${p.seed}`,
    `--fingerprint-platform=${p.platform}`,
  ];
  if (p.platformVersion) args.push(`--fingerprint-platform-version=${p.platformVersion}`);
  if (p.brand) args.push(`--fingerprint-brand=${p.brand}`);
  if (p.brandVersion) args.push(`--fingerprint-brand-version=${p.brandVersion}`);
  if (p.hardwareConcurrency) args.push(`--fingerprint-hardware-concurrency=${p.hardwareConcurrency}`);
  if (p.deviceMemory) args.push(`--fingerprint-memory=${p.deviceMemory}`); // 实测有效（README 未记载）
  if (p.locale) args.push(`--lang=${p.locale}`, `--accept-lang=${p.languages.join(',')}`);
  if (p.timezone) args.push(`--timezone=${p.timezone}`);
  if (p.proxy) args.push(`--proxy-server=${proxyMod.proxyArg(p.proxy)}`);
  args.push('--force-webrtc-ip-handling-policy=disable_non_proxied_udp');
  if (opts.headless === false) {
    args.push(`--window-size=${p.screen.width},${p.screen.height}`);
  }
  return args;
}

/** 收集所有要注入的 JS（顺序有讲究：navigator 最先，webgl 最后覆盖） */
function buildInjectionScripts(p) {
  return [
    navMod.build({
      hardwareConcurrency: p.hardwareConcurrency,
      deviceMemory: p.deviceMemory,
      platform: p.platform === 'windows' ? 'Win32' : p.platform === 'macos' ? 'MacIntel' : 'Linux x86_64',
      userAgent: buildUA(p),
      languages: p.languages,
      webdriver: false,
      screen: p.screen,
      devicePixelRatio: p.devicePixelRatio,
      timezone: p.timezone,
      timezoneOffset: p.timezoneOffset,
      locale: p.locale,
      uaPlatform: p.platform === 'windows' ? 'Windows' : p.platform === 'macos' ? 'macOS' : 'Linux',
      platformVersion: p.platformVersion,
      uaFullVersion: '150.0.0.0',
      uaBrands: p.brand === 'Chrome'
        ? [{ brand: 'Not;A=Brand', version: '8' }, { brand: 'Chromium', version: '150' }, { brand: 'Google Chrome', version: '150' }]
        : [{ brand: 'Not;A=Brand', version: '8' }, { brand: 'Chromium', version: '150' }],
    }),
    canvasMod.build({ seed: p.seed, noise: 2 }),
    webglMod.build({ vendor: p.gpu.vendor, renderer: p.gpu.renderer, seed: p.seed, noise: 1 }),
    audioMod.build({ seed: p.seed, noise: 1e-7 }),
    wrtcMod.build({ mode: p.webrtc.mode, publicIp: p.webrtc.publicIp }),
  ];
}

async function launchProfile(p) {
  const exe = process.env.CHROME_EXE;
  if (!exe) throw new Error('set CHROME_EXE to a chrome/chromium binary');

  fs.mkdirSync(p.userDataDir, { recursive: true });
  const headful = process.env.HEADFUL === '1';

  const ctx = await chromium.launchPersistentContext(p.userDataDir, {
    executablePath: exe,
    headless: !headful,
    args: buildChromeArgs(p, { headless: headful }),
    viewport: null,                      // 用真实窗口，别被 viewport 覆盖
    locale: p.locale,
    timezoneId: p.timezone,              // Playwright 层再保一道
    ignoreDefaultArgs: ['--enable-automation'],
  });

  // 注入：evaluateOnNewDocument 对已存在的 page 和新 page 都要过一遍
  const scripts = buildInjectionScripts(p);
  for (const s of scripts) {
    await ctx.addInitScript(s);
  }

  return ctx;
}

/** 自检：读回指纹，验证注入是否生效 */
async function selfCheck(ctx) {
  const page = ctx.pages()[0] || await ctx.newPage();
  await page.goto('about:blank');
  return page.evaluate(() => {
    const n = navigator, s = screen;
    const c = document.createElement('canvas');
    const g = c.getContext('2d');
    g.fillStyle = '#f60'; g.fillRect(0, 0, 50, 20);
    g.font = '14px Arial'; g.fillStyle = '#069'; g.fillText('Fp!', 2, 15);
    const d = c.toDataURL();
    let h = 0; for (let i = 0; i < d.length; i++) h = (h * 31 + d.charCodeAt(i)) | 0;
    const gl = document.createElement('canvas').getContext('webgl');
    const ext = gl && gl.getExtension('WEBGL_debug_renderer_info');
    return {
      platform: n.platform,
      hardwareConcurrency: n.hardwareConcurrency,
      deviceMemory: n.deviceMemory,
      languages: n.languages,
      webdriver: n.webdriver,
      screen: `${s.width}x${s.height}@${s.colorDepth}`,
      timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
      tzOffset: new Date().getTimezoneOffset(),
      canvasHash: h,
      gpu: ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : null,
    };
  });
}

module.exports = { PROFILE, buildUA, buildChromeArgs, buildInjectionScripts, launchProfile, selfCheck };

if (require.main === module) {
  (async () => {
    console.log('=== profile:', PROFILE.id);
    console.log('=== args:', buildChromeArgs(PROFILE).join(' '));
    if (!process.env.CHROME_EXE) {
      console.log('\n[skip launch] CHROME_EXE not set — args/injection generation OK');
      return;
    }
    const ctx = await launchProfile(PROFILE);
    const fp = await selfCheck(ctx);
    console.log('\n=== self-check ===');
    console.log(JSON.stringify(fp, null, 2));
    await ctx.close();
  })().catch(e => { console.error('ERR', e.message); process.exit(1); });
}
