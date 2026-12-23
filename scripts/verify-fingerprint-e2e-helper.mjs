#!/usr/bin/env node
/**
 * L1 offline deep fingerprint probe helper for Whorl.
 *
 * Zero external dependencies (Node 24 built-in http, crypto, fetch, WebSocket).
 * Starts a local 127.0.0.1 HTTP server serving /probe and /echo-headers, opens /probe
 * in a running debug-CDP Chromium target, evaluates deep offline fingerprint checks
 * (HTTP headers vs JS, Dedicated Worker consistency, pure CSS @media vs screen,
 * Canvas/WebGL/Audio hashes + latency budgets, WebRTC local ICE candidates,
 * localStorage persistence/isolation marker), closes the probe tab, and prints JSON.
 *
 * Usage:
 *   node scripts/verify-fingerprint-e2e-helper.mjs --cdp-port <port> [--http-port <port>] [--set-marker <val>] [--timeout-ms <ms>]
 */

import http from 'node:http';
import crypto from 'node:crypto';

function parseArgs(argv) {
  const opts = {
    cdpPort: 0,
    httpPort: 0,
    setMarker: '',
    timeoutMs: 30000,
    help: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--help' || a === '-h') {
      opts.help = true;
    } else if (a === '--cdp-port') {
      opts.cdpPort = Number(argv[++i] || '0');
    } else if (a === '--http-port') {
      opts.httpPort = Number(argv[++i] || '0');
    } else if (a === '--set-marker') {
      opts.setMarker = String(argv[++i] ?? '');
    } else if (a === '--timeout-ms') {
      opts.timeoutMs = Number(argv[++i] || '30000');
    } else {
      throw new Error(`Unknown argument: ${a}`);
    }
  }
  return opts;
}

function sha256Hex(str) {
  return crypto.createHash('sha256').update(String(str)).digest('hex');
}

function buildProbeHtml() {
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>whorl-l1-offline-probe</title>
<style id="whorl-css-probe"></style>
</head>
<body>
<div id="css-probe-el">probe</div>
</body>
</html>`;
}

function buildEvalScript(setMarker) {
  const markerLiteral = JSON.stringify(setMarker || '');
  return `(async function () {
    function fnv1a(str) {
      let h = 2166136261 >>> 0;
      for (let i = 0; i < str.length; i++) {
        h ^= str.charCodeAt(i);
        h = Math.imul(h, 16777619) >>> 0;
      }
      return ('00000000' + h.toString(16)).slice(-8);
    }

    const nav = window.navigator || {};
    const markerKey = 'whorl_e2e_marker';
    let markerBefore = null;
    let markerAfter = null;
    let storageError = null;
    try {
      markerBefore = window.localStorage.getItem(markerKey);
      const toSet = ${markerLiteral};
      if (toSet) {
        window.localStorage.setItem(markerKey, toSet);
      }
      markerAfter = window.localStorage.getItem(markerKey);
    } catch (e) {
      storageError = String(e);
    }

    // 1. Navigator + UA-CH high entropy + Intl
    let uaDataHigh = null;
    try {
      if (nav.userAgentData && typeof nav.userAgentData.getHighEntropyValues === 'function') {
        uaDataHigh = await nav.userAgentData.getHighEntropyValues([
          'platform',
          'platformVersion',
          'architecture',
          'bitness',
          'model',
          'fullVersionList',
        ]);
      }
    } catch (e) {
      uaDataHigh = { error: String(e) };
    }

    const timezone = (() => {
      try { return Intl.DateTimeFormat().resolvedOptions().timeZone; } catch (e) { return 'ERR:' + e; }
    })();

    const basic = {
      userAgent: nav.userAgent,
      platform: nav.platform,
      language: nav.language,
      languages: Array.isArray(nav.languages) ? Array.from(nav.languages) : [],
      hardwareConcurrency: nav.hardwareConcurrency,
      deviceMemory: typeof nav.deviceMemory === 'undefined' ? null : nav.deviceMemory,
      maxTouchPoints: nav.maxTouchPoints,
      webdriver: nav.webdriver,
      timezone,
      timezoneOffset: new Date().getTimezoneOffset(),
      screen: {
        width: screen.width,
        height: screen.height,
        availWidth: screen.availWidth,
        availHeight: screen.availHeight,
        colorDepth: screen.colorDepth,
        pixelDepth: screen.pixelDepth,
        devicePixelRatio: window.devicePixelRatio,
      },
      uaData: nav.userAgentData ? {
        brands: nav.userAgentData.brands,
        mobile: nav.userAgentData.mobile,
        platform: nav.userAgentData.platform,
        highEntropy: uaDataHigh,
      } : null,
    };

    // 2. HTTP request headers vs JS consistency
    let httpHeaders = null;
    let httpError = null;
    try {
      const resp = await fetch('/echo-headers', { cache: 'no-store' });
      httpHeaders = await resp.json();
    } catch (e) {
      httpError = String(e);
    }

    // 3. Dedicated Worker consistency
    const workerResult = await new Promise((resolve) => {
      try {
        const code = \`
          self.onmessage = async () => {
            let high = null;
            try {
              if (self.navigator.userAgentData && self.navigator.userAgentData.getHighEntropyValues) {
                high = await self.navigator.userAgentData.getHighEntropyValues(['platform', 'fullVersionList']);
              }
            } catch (e) { high = { error: String(e) }; }
            self.postMessage({
              userAgent: self.navigator.userAgent,
              platform: self.navigator.platform,
              language: self.navigator.language,
              languages: Array.isArray(self.navigator.languages) ? Array.from(self.navigator.languages) : [],
              hardwareConcurrency: self.navigator.hardwareConcurrency,
              deviceMemory: typeof self.navigator.deviceMemory === 'undefined' ? null : self.navigator.deviceMemory,
              uaDataPlatform: self.navigator.userAgentData ? self.navigator.userAgentData.platform : null,
              high,
            });
          };
        \`;
        const blob = new Blob([code], { type: 'application/javascript' });
        const url = URL.createObjectURL(blob);
        const w = new Worker(url);
        const timer = setTimeout(() => {
          try { w.terminate(); } catch {}
          URL.revokeObjectURL(url);
          resolve({ error: 'worker timeout' });
        }, 4000);
        w.onmessage = (ev) => {
          clearTimeout(timer);
          try { w.terminate(); } catch {}
          URL.revokeObjectURL(url);
          resolve(ev.data);
        };
        w.onerror = (err) => {
          clearTimeout(timer);
          try { w.terminate(); } catch {}
          URL.revokeObjectURL(url);
          resolve({ error: String(err.message || err) });
        };
        w.postMessage('go');
      } catch (e) {
        resolve({ error: String(e) });
      }
    });

    // 4. Pure CSS @media stylesheet check vs screen.width / screen.height
    const cssMedia = (() => {
      try {
        const sw = screen.width;
        const sh = screen.height;
        const styleEl = document.getElementById('whorl-css-probe');
        const probeEl = document.getElementById('css-probe-el');
        styleEl.textContent =
          '#css-probe-el { z-index: 1; opacity: 1; }' +
          '@media (device-width: ' + sw + 'px) { #css-probe-el { z-index: 42; } }' +
          '@media (device-height: ' + sh + 'px) { #css-probe-el { opacity: 0.5; } }' +
          '@media (device-width: ' + (sw + 1) + 'px) { #css-probe-el { z-index: 99; } }';
        const cs = window.getComputedStyle(probeEl);
        const z = cs.zIndex;
        const op = cs.opacity;
        const jsW = window.matchMedia('(device-width: ' + sw + 'px)').matches;
        const jsH = window.matchMedia('(device-height: ' + sh + 'px)').matches;
        return {
          cssDeviceWidthMatches: z === '42',
          cssDeviceHeightMatches: op === '0.5',
          computedZIndex: z,
          computedOpacity: op,
          jsDeviceWidthMatches: jsW,
          jsDeviceHeightMatches: jsH,
        };
      } catch (e) {
        return { error: String(e) };
      }
    })();

    // 5. Canvas 2D hash + latency
    const canvas = (() => {
      const t0 = performance.now();
      try {
        const c = document.createElement('canvas');
        c.width = 240;
        c.height = 70;
        const ctx = c.getContext('2d');
        ctx.fillStyle = '#f5f5f5';
        ctx.fillRect(0, 0, 240, 70);
        ctx.fillStyle = '#ff6600';
        ctx.fillRect(10, 10, 90, 30);
        ctx.fillStyle = 'rgba(20, 120, 220, 0.75)';
        ctx.beginPath();
        ctx.arc(150, 35, 22, 0, Math.PI * 2);
        ctx.fill();
        ctx.textBaseline = 'top';
        ctx.font = '16px Arial, sans-serif';
        ctx.fillStyle = '#123456';
        ctx.fillText('whorl-l1-canvas-2026-πλ', 8, 42);
        const dataUrl = c.toDataURL();
        const img = ctx.getImageData(0, 0, 240, 70).data;
        let pixHash = 2166136261 >>> 0;
        for (let i = 0; i < img.length; i += 4) {
          pixHash ^= (img[i] ^ (img[i + 1] << 8) ^ (img[i + 2] << 16));
          pixHash = Math.imul(pixHash, 16777619) >>> 0;
        }
        return {
          dataUrlHash: fnv1a(dataUrl),
          dataUrlLen: dataUrl.length,
          pixelHash: ('00000000' + pixHash.toString(16)).slice(-8),
          durationMs: Math.round((performance.now() - t0) * 100) / 100,
        };
      } catch (e) {
        return { error: String(e), durationMs: Math.round((performance.now() - t0) * 100) / 100 };
      }
    })();

    // 6. WebGL readPixels hash + vendor/renderer + latency
    const webgl = (() => {
      const t0 = performance.now();
      try {
        const c = document.createElement('canvas');
        c.width = 128;
        c.height = 128;
        const gl = c.getContext('webgl') || c.getContext('experimental-webgl');
        if (!gl) return { error: 'no webgl context', durationMs: Math.round((performance.now() - t0) * 100) / 100 };
        const ext = gl.getExtension('WEBGL_debug_renderer_info');
        const vendor = ext ? String(gl.getParameter(ext.UNMASKED_VENDOR_WEBGL)) : String(gl.getParameter(gl.VENDOR));
        const renderer = ext ? String(gl.getParameter(ext.UNMASKED_RENDERER_WEBGL)) : String(gl.getParameter(gl.RENDERER));
        const vs = gl.createShader(gl.VERTEX_SHADER);
        gl.shaderSource(vs, 'attribute vec2 p; void main(){ gl_Position = vec4(p, 0.0, 1.0); }');
        gl.compileShader(vs);
        const fs = gl.createShader(gl.FRAGMENT_SHADER);
        gl.shaderSource(fs, 'precision mediump float; void main(){ gl_FragColor = vec4(0.25, 0.6, 0.85, 1.0); }');
        gl.compileShader(fs);
        const prog = gl.createProgram();
        gl.attachShader(prog, vs);
        gl.attachShader(prog, fs);
        gl.linkProgram(prog);
        gl.useProgram(prog);
        const buf = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, buf);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.8, -0.7, 0.8, -0.5, 0.0, 0.9]), gl.STATIC_DRAW);
        const loc = gl.getAttribLocation(prog, 'p');
        gl.enableVertexAttribArray(loc);
        gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
        gl.clearColor(0.1, 0.15, 0.2, 1.0);
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        const pixels = new Uint8Array(128 * 128 * 4);
        gl.readPixels(0, 0, 128, 128, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
        let h = 2166136261 >>> 0;
        for (let i = 0; i < pixels.length; i += 4) {
          h ^= (pixels[i] | (pixels[i + 1] << 8) | (pixels[i + 2] << 16));
          h = Math.imul(h, 16777619) >>> 0;
        }
        const lose = gl.getExtension('WEBGL_lose_context');
        if (lose) lose.loseContext();
        return {
          vendor,
          renderer,
          readPixelsHash: ('00000000' + h.toString(16)).slice(-8),
          durationMs: Math.round((performance.now() - t0) * 100) / 100,
        };
      } catch (e) {
        return { error: String(e), durationMs: Math.round((performance.now() - t0) * 100) / 100 };
      }
    })();

    // 7. OfflineAudioContext hash
    const audio = await (async () => {
      const t0 = performance.now();
      try {
        const Ctx = window.OfflineAudioContext || window.webkitOfflineAudioContext;
        if (!Ctx) return { error: 'no OfflineAudioContext', durationMs: 0 };
        const ctx = new Ctx(1, 4410, 44100);
        const osc = ctx.createOscillator();
        osc.type = 'triangle';
        osc.frequency.setValueAtTime(10000, ctx.currentTime);
        const comp = ctx.createDynamicsCompressor();
        comp.threshold.setValueAtTime(-50, ctx.currentTime);
        comp.knee.setValueAtTime(40, ctx.currentTime);
        comp.ratio.setValueAtTime(12, ctx.currentTime);
        comp.attack.setValueAtTime(0, ctx.currentTime);
        comp.release.setValueAtTime(0.25, ctx.currentTime);
        osc.connect(comp);
        comp.connect(ctx.destination);
        osc.start(0);
        const rendered = await ctx.startRendering();
        const ch = rendered.getChannelData(0);
        let sum = 0;
        const parts = [];
        for (let i = 450; i < 1000 && i < ch.length; i++) {
          sum += Math.abs(ch[i]);
          if (i % 10 === 0) parts.push(ch[i].toFixed(6));
        }
        return {
          hash: fnv1a(parts.join(',') + '|' + sum.toFixed(6)),
          sum: Number(sum.toFixed(6)),
          durationMs: Math.round((performance.now() - t0) * 100) / 100,
        };
      } catch (e) {
        return { error: String(e), durationMs: Math.round((performance.now() - t0) * 100) / 100 };
      }
    })();

    // 8. WebRTC local ICE candidate probe (strictly offline, no external STUN)
    const webrtc = await (async () => {
      try {
        const PC = window.RTCPeerConnection || window.webkitRTCPeerConnection;
        if (!PC) return { supported: false, candidates: [], hostIps: [] };
        const pc = new PC({ iceServers: [] });
        const candidates = [];
        const hostIps = [];
        pc.createDataChannel('whorl-l1');
        const done = new Promise((resolve) => {
          const timer = setTimeout(resolve, 1500);
          pc.onicecandidate = (ev) => {
            if (!ev.candidate) {
              clearTimeout(timer);
              resolve();
              return;
            }
            const cand = String(ev.candidate.candidate || '');
            candidates.push(cand);
            const m = cand.match(/(\\d{1,3}(?:\\.\\d{1,3}){3})/);
            if (m && m[1] !== '0.0.0.0' && m[1] !== '127.0.0.1') {
              hostIps.push(m[1]);
            }
          };
        });
        const offer = await pc.createOffer();
        await pc.setLocalDescription(offer);
        await done;
        try { pc.close(); } catch {}
        return {
          supported: true,
          candidateCount: candidates.length,
          candidates,
          nonLoopbackIps: Array.from(new Set(hostIps)),
        };
      } catch (e) {
        return { supported: true, error: String(e), candidateCount: 0, candidates: [], nonLoopbackIps: [] };
      }
    })();

    return {
      origin: location.origin,
      basic,
      httpHeaders,
      httpError,
      worker: workerResult,
      cssMedia,
      canvas,
      webgl,
      audio,
      webrtc,
      storage: { markerBefore, markerAfter, error: storageError },
    };
  })()`;
}

class CdpClient {
  constructor(wsUrl, timeoutMs) {
    this.wsUrl = wsUrl;
    this.timeoutMs = timeoutMs;
    this.nextId = 1;
    this.pending = new Map();
    this.ws = null;
  }

  async connect() {
    await new Promise((resolve, reject) => {
      const ws = new WebSocket(this.wsUrl);
      this.ws = ws;
      const timer = setTimeout(() => {
        try { ws.close(); } catch {}
        reject(new Error(`CDP WebSocket connect timeout (${this.timeoutMs}ms)`));
      }, Math.min(this.timeoutMs, 10000));
      ws.addEventListener('open', () => {
        clearTimeout(timer);
        resolve();
      });
      ws.addEventListener('error', (ev) => {
        clearTimeout(timer);
        reject(new Error(`CDP WebSocket error: ${ev.message || 'connection failed'}`));
      });
      ws.addEventListener('message', (ev) => {
        let msg;
        try { msg = JSON.parse(String(ev.data)); } catch { return; }
        if (typeof msg.id === 'number' && this.pending.has(msg.id)) {
          const entry = this.pending.get(msg.id);
          this.pending.delete(msg.id);
          clearTimeout(entry.timer);
          if (msg.error) {
            entry.reject(new Error(`CDP ${entry.method} error: ${JSON.stringify(msg.error)}`));
          } else {
            entry.resolve(msg.result || {});
          }
        }
      });
      ws.addEventListener('close', () => {
        for (const [id, entry] of this.pending.entries()) {
          clearTimeout(entry.timer);
          entry.reject(new Error(`CDP closed before response for #${id} (${entry.method})`));
        }
        this.pending.clear();
      });
    });
  }

  send(method, params = {}, sessionId = undefined) {
    return new Promise((resolve, reject) => {
      const id = this.nextId++;
      const payload = { id, method, params };
      if (sessionId) payload.sessionId = sessionId;
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`CDP ${method} timed out (${this.timeoutMs}ms)`));
      }, this.timeoutMs);
      this.pending.set(id, { resolve, reject, timer, method });
      this.ws.send(JSON.stringify(payload));
    });
  }

  close() {
    try { this.ws?.close(); } catch {}
  }
}

async function startLocalServer(httpPort) {
  const html = buildProbeHtml();
  const server = http.createServer((req, res) => {
    const urlPath = (req.url || '/').split('?')[0];
    if (urlPath === '/probe' || urlPath === '/') {
      res.writeHead(200, {
        'Content-Type': 'text/html; charset=utf-8',
        'Cache-Control': 'no-store',
        'Connection': 'close',
      });
      res.end(html);
      return;
    }
    if (urlPath === '/echo-headers') {
      const payload = {
        userAgent: req.headers['user-agent'] || '',
        acceptLanguage: req.headers['accept-language'] || '',
        secChUa: req.headers['sec-ch-ua'] || '',
        secChUaPlatform: req.headers['sec-ch-ua-platform'] || '',
        secChUaMobile: req.headers['sec-ch-ua-mobile'] || '',
      };
      res.writeHead(200, {
        'Content-Type': 'application/json; charset=utf-8',
        'Cache-Control': 'no-store',
        'Connection': 'close',
      });
      res.end(JSON.stringify(payload));
      return;
    }
    res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8', 'Connection': 'close' });
    res.end('not found\n');
  });

  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(httpPort, '127.0.0.1', () => resolve());
  });
  const addr = server.address();
  return { server, port: addr.port };
}

async function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log('Usage: node scripts/verify-fingerprint-e2e-helper.mjs --cdp-port <port> [--http-port <port>] [--set-marker <val>] [--timeout-ms <ms>]');
    process.exit(0);
  }
  if (!Number.isInteger(opts.cdpPort) || opts.cdpPort < 1 || opts.cdpPort > 65535) {
    throw new Error(`Invalid --cdp-port: ${opts.cdpPort}`);
  }

  const verResp = await fetch(`http://127.0.0.1:${opts.cdpPort}/json/version`);
  if (!verResp.ok) {
    throw new Error(`CDP /json/version HTTP ${verResp.status}`);
  }
  const verJson = await verResp.json();
  const wsUrl = verJson.webSocketDebuggerUrl;
  if (!wsUrl) {
    throw new Error('CDP /json/version missing webSocketDebuggerUrl');
  }

  const { server, port: boundHttpPort } = await startLocalServer(opts.httpPort);
  const probeUrl = `http://127.0.0.1:${boundHttpPort}/probe`;
  const client = new CdpClient(wsUrl, opts.timeoutMs);
  let targetId = '';

  try {
    await client.connect();
    const created = await client.send('Target.createTarget', { url: probeUrl });
    targetId = created.targetId;
    const attached = await client.send('Target.attachToTarget', { targetId, flatten: true });
    const sessionId = attached.sessionId;

    // Wait for /probe readyState === 'complete'
    const deadline = Date.now() + Math.min(opts.timeoutMs, 15000);
    while (Date.now() < deadline) {
      const r = await client.send(
        'Runtime.evaluate',
        {
          expression: 'JSON.stringify({ href: location.href, ready: document.readyState })',
          returnByValue: true,
        },
        sessionId
      );
      const val = r?.result?.value;
      if (typeof val === 'string') {
        const parsed = JSON.parse(val);
        if (parsed.href && parsed.href.startsWith(`http://127.0.0.1:${boundHttpPort}/probe`) && parsed.ready === 'complete') {
          break;
        }
      }
      await sleep(150);
    }

    const evalRes = await client.send(
      'Runtime.evaluate',
      {
        expression: buildEvalScript(opts.setMarker),
        awaitPromise: true,
        returnByValue: true,
      },
      sessionId
    );
    if (evalRes.exceptionDetails) {
      throw new Error(`Probe JS exception: ${JSON.stringify(evalRes.exceptionDetails)}`);
    }
    const probe = evalRes?.result?.value;
    if (!probe || typeof probe !== 'object') {
      throw new Error(`Unexpected probe return value: ${JSON.stringify(evalRes)}`);
    }
    probe.meta = {
      cdpPort: opts.cdpPort,
      httpPort: boundHttpPort,
      browserVersion: verJson.Browser || '',
      probeDigest: sha256Hex(JSON.stringify({
        ua: probe.basic?.userAgent,
        canvas: probe.canvas?.dataUrlHash,
        webgl: probe.webgl?.readPixelsHash,
        audio: probe.audio?.hash,
      })),
    };
    process.stdout.write(JSON.stringify(probe, null, 2) + '\n');
  } finally {
    if (targetId) {
      try { await client.send('Target.closeTarget', { targetId }); } catch {}
    }
    client.close();
    await new Promise((r) => server.close(() => r()));
  }
}

main().catch((err) => {
  process.stderr.write(`verify-fingerprint-e2e-helper: ${err?.stack || err}\n`);
  process.exit(1);
});
