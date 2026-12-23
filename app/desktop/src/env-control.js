'use strict';
/**
 * env-control.js — 让「打开环境」真的出现一个浏览器窗口，并能从壳里接管它。
 *
 * ## 为什么是这个形状（方案 C：明确分离 + CDP 接管）
 *
 * 试过并否掉的路线：
 *   A.  WebContentsView 内嵌 —— 做不到。指纹内核是**外部** vendor chromium，
 *       不是 Electron 自己的渲染进程，contentView 塞不进别人的 HWND/XID。
 *   A'. X11 reparent（xdotool windowreparent）把外部 chromium 窗口塞进
 *       Electron 窗口 —— 能跑，但 WM 一重排、窗口一全屏、DPI 一变就散架，
 *       而且 Electron 的合成层不认识这个子窗口，拖拽/缩放全是毛刺。
 *   B.  占位子窗口 + xdotool windowmove/windowsize 跟随 —— 同上，尺寸对不齐
 *       就会在边框上露一条缝；多显示器/缩放比例下更糟。
 *   C.  **壳负责启动、窗口归系统、控制走 CDP**（本文件）。
 *       环境窗口是真实的顶层 X 窗口（用户能拖、能全屏、能切工作区），
 *       壳只做三件事：把 Go 切成有头模式、确认窗口真的出现、用 CDP 接管内容。
 *       AdsPower 桌面版就是这个结构：管理器窗口 + 独立环境窗口。
 *
 * ## 职责
 *
 *   - Xvfb 自管理：没有 DISPLAY（容器 / CI / 无头服务器）时自己拉一个，
 *     退出时连同 chromium 一起清掉；有 DISPLAY 就只借用不接管。
 *   - 有头启动：POST /windows/{id}/open（Linux 随请求带 per-window display；
 *     Windows 带原生窗口标记，宿主不探测 X display）。若 API 这条路失败，退回
 *     CLI `whorl open <id> --headful --detach`（Linux 另带 --display :N）。
 *   - 窗口存在性验证：xdotool 按 pid 找窗口 + xwininfo 读几何，拿到窗口 id 与尺寸；
 *     "进程起来了"不算证据，"X 窗口有尺寸"才算。
 *   - CDP 接管：截图 / 导航 / 执行 JS / 读回指纹，全部走该环境自己的 CDP 端口。
 *   - 关闭：POST close → 确认 X 窗口消失 → 进程清零。
 */

const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const { spawn, execFile } = require('node:child_process');

const { connectBrowser, httpJson } = require('./cdp');
const { redact } = require('./log-util');
const { IS_WIN, killProcessTree } = require('./platform');
const win32 = require('./win32-window');

const XVFB_WAIT_MS = 6000;
const XWIN_WAIT_MS = 12000;
const CLOSE_WAIT_MS = 8000;
const DEFAULT_GEOMETRY = { width: 1920, height: 1080 };
// Windows 原生窗口的 open 请求标记：服务端 OpenInput 只有 display 一个字段，
// 非空即强制本次有头；它不是 X display，Windows 宿主不探测，内核也不注入 DISPLAY。
const WINDOWS_NATIVE_OPEN_MARKER = 'win32-native';

/**
 * Windows 上"没有虚拟 display，窗口就是原生窗口"的 displayInfo 形状。
 *
 * `display: null` 是它的核心事实：Windows 没有 X11，Chromium 直接向桌面开窗，
 * 不存在一块"几何可指定的虚拟屏幕"。所有"必须有一块 display 才能继续"的
 * X11 逻辑（Xvfb 启动、xdpyinfo 读几何、xdotool 找窗口）在这条路径上都不适用。
 *
 * 注意：这里**不**伪造一个 `:99` 之类的值。伪造值会让下游 xdotool / xdpyinfo
 * 调用拿着一个不存在的 display 去试，错误会以更难懂的形式冒出来。
 */
function windowsNativeDisplay() {
  return {
    display: null,
    owned: false,
    number: null,
    screen: null,
    native: true,                 // 标记：原生窗口，无虚拟 display
    note: 'Windows 原生窗口（无 X11 / 无虚拟 display）',
    geometryPending: true,        // 屏幕几何伪装机制在 Windows 上尚未确定
  };
}

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

function exec(cmd, args, timeout = 10000, env) {
  return new Promise((resolve) => {
    execFile(cmd, args, { timeout, encoding: 'utf8', maxBuffer: 4 * 1024 * 1024, env: env || process.env }, (err, stdout, stderr) => {
      resolve({ ok: !err, stdout: stdout || '', stderr: stderr || '', error: err ? err.message : null });
    });
  });
}

function xdisplayOf(display) {
  // ":99" -> 99 ; "host:99.0" -> 99
  const m = /:(\d+)/.exec(display || '');
  return m ? Number(m[1]) : null;
}

class EnvControl {
  constructor(opts = {}) {
    this.host = opts.host || '127.0.0.1';
    this.port = Number(opts.port || 52800);
    this.home = opts.home || null;
    this.cliBin = opts.cliBin || null;
    this.log = opts.log || (() => {});
    this.apiKey = null;
    this.display = (opts.bootDisplay && opts.bootDisplay.display) || process.env.DISPLAY || null;
    this.bootDisplay = opts.bootDisplay || null;
    this.xvfb = null;                  // {child, display, number, screen, ownedByUs}
    // 每个窗口一块自己的 Xvfb：display -> {child, display, number, screen, ownedByUs}
    this.perWindowDisplays = new Map();
    // display -> {width, height}（真实像素几何，xdpyinfo 读回）
    this.displayGeometry = new Map();
    if (this.bootDisplay && this.bootDisplay.owned) {
      // 主进程在 app ready 之前就起好的那个 Xvfb：退出时要一起清
      this.xvfb = { child: { pid: this.bootDisplay.pid, kill: (sig) => { try { process.kill(this.bootDisplay.pid, sig); } catch { /* gone */ } } }, display: this.bootDisplay.display, number: xdisplayOf(this.bootDisplay.display), screen: this.bootDisplay.screen || null, ownedByUs: true };
      this.displayInfo = { display: this.bootDisplay.display, owned: true, number: xdisplayOf(this.bootDisplay.display), screen: this.bootDisplay.screen || null, pid: this.bootDisplay.pid };
    }
    this.sessions = new Map();         // id -> {id, pid, port, display, xwin, geometry, headful, startedAt, targetId, sessionId}
    this.facades = new Map();          // port -> BrowserFacade
    this._settingsCache = null;
    this._settingsApplied = false;
    this._closed = false;
  }

  get baseUrl() {
    return `http://${this.host}:${this.port}`;
  }

  setApiKey(key) {
    this.apiKey = key || null;
  }

  // ------------------------------------------------------------- REST ----

  request(method, p, body, timeout = 60000) {
    return new Promise((resolve, reject) => {
      const payload = body == null ? null : Buffer.from(JSON.stringify(body));
      const headers = { 'Content-Type': 'application/json' };
      if (this.apiKey) headers.Authorization = `Bearer ${this.apiKey}`;
      if (payload) headers['Content-Length'] = payload.length;
      const req = http.request({ host: this.host, port: this.port, method, path: p, headers, timeout }, (res) => {
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('end', () => {
          const text = Buffer.concat(chunks).toString('utf8');
          let json = null;
          try { json = text ? JSON.parse(text) : null; } catch { /* text */ }
          if (res.statusCode >= 400) {
            // Go 的错误体是 {"error":{"code","message"}}（见 writeErr），
            // 直接用 json.message 会拿到 undefined 并把 "[object Object]" 塞给用户。
            const apiErr = json && (json.error || json);
            const msg = (apiErr && (apiErr.message || apiErr.code))
              || (typeof json === 'string' ? json : '')
              || text
              || `HTTP ${res.statusCode}`;
            const err = new Error(msg);
            err.status = res.statusCode;
            err.code = apiErr && apiErr.code;
            err.body = json || text;
            reject(err);
            return;
          }
          resolve(json !== null ? json : text);
        });
      });
      req.setTimeout(timeout, () => req.destroy(new Error(`timeout ${timeout}ms ${method} ${p}`)));
      req.on('error', reject);
      if (payload) req.write(payload);
      req.end();
    });
  }

  // ---------------------------------------------------------- display ----

  /**
   * 确保有一个可用的 X display。
   *  - DISPLAY 已设置且 xdpyinfo 探得通 → 借用（ownedByUs=false）
   *  - 否则从 :101 起找一个没被占用的编号，自己拉 Xvfb（ownedByUs=true）
   * 返回 {display, owned, number, screen}
   *
   * ## Windows（win32）
   *
   * 没有 X11，也没有 Xvfb 这回事：Chromium 直接向桌面开窗。所以这里**不 spawn
   * 任何东西、不调 xdpyinfo**，直接返回一个标记为原生窗口的结果
   * （`display: null` + `native: true`）。
   *
   * 调用方契约：拿到 `display === null` 时必须跳过一切依赖 display 的操作
   * （几何设置、xdpyinfo、xdotool）。已逐一加上防护，见 open() / readGeometry()
   * / windowForPid()。
   */
  async ensureDisplay(preferred) {
    if (IS_WIN) {
      // 让 this.display / displayInfo 也落到"原生窗口"状态，避免上层的
      // `this.display || this.displayInfo` 读数自相矛盾。
      this.display = null;
      this.displayInfo = windowsNativeDisplay();
      if (!this._winNativeLogged) {
        this._winNativeLogged = true;
        this.log('env: Windows 原生窗口模式（无 Xvfb / 无虚拟 display；跳过 X11 几何逻辑）');
      }
      return this.displayInfo;
    }
    if (this.display && await this._displayAlive(this.display)) {
      // 借用外部 DISPLAY（xvfb-run / 真实桌面）时 displayInfo 可能是空的：
      // 这里补一个，调用方（open/applyHeadfulSettings）永远拿到完整对象。
      if (!this.displayInfo) {
        this.displayInfo = { display: this.display, owned: false, number: xdisplayOf(this.display), screen: null };
      }
      return this.displayInfo;
    }
    const candidates = [];
    if (preferred) candidates.push(preferred);
    if (process.env.DISPLAY) candidates.push(process.env.DISPLAY);
    for (const d of candidates) {
      if (await this._displayAlive(d)) {
        this.display = d;
        this.displayInfo = { display: d, owned: false, number: xdisplayOf(d), screen: null };
        this.log(`env: reuse existing DISPLAY ${d}`);
        return this.displayInfo;
      }
    }
    // 自己起一个
    for (let n = 101; n <= 130; n++) {
      const display = `:${n}`;
      if (fs.existsSync(`/tmp/.X11-unix/X${n}`)) continue;
      const r = await this._startXvfb(display);
      if (r) return r;
    }
    throw new Error('没有可用的 DISPLAY，且无法启动 Xvfb（检查 xvfb 是否安装）');
  }

  async _displayAlive(display) {
    if (!display) return false;
    const n = xdisplayOf(display);
    if (n == null) return false;
    if (!fs.existsSync(`/tmp/.X11-unix/X${n}`)) return false;
    const r = await exec('xdpyinfo', ['-display', display], 4000);
    return r.ok && /dimensions:/i.test(r.stdout);
  }

  async _startXvfb(display, geometry) {
    // win32: 没有 Xvfb 这个东西，也没有 /tmp/.X11-unix。永远不 spawn。
    // 调用方（ensureDisplay / ensureDisplayForScreen）在 Windows 分支已经提前
    // 返回，这里是双保险，防止将来有人绕过分支直接调进来。
    if (IS_WIN) {
      this.log('env: _startXvfb skipped (win32 has no X11)');
      return null;
    }
    // 几何必须可指定：有头模式下 CSS 引擎读的就是 X display 的真实尺寸，
    // 用一块 1920x1080 的固定 Xvfb 会让每个"1440x900 / 1600x900"的环境
    // 在 @media (device-width:1920px) 上全部命中（REALWORLD-TEST-3 N2）。
    const g = geometry || DEFAULT_GEOMETRY;
    const screen = `${g.width}x${g.height}x24`;
    const args = [display, '-screen', '0', screen, '-nolisten', 'tcp'];
    let child;
    try {
      child = spawn('Xvfb', args, { stdio: ['ignore', 'ignore', 'pipe'] });
    } catch (e) {
      return null;
    }
    let stderr = '';
    child.stderr.on('data', (d) => { stderr += String(d); });
    let spawnError = null;
    child.on('error', (e) => { spawnError = e; });
    const n = xdisplayOf(display);
    const deadline = Date.now() + XVFB_WAIT_MS;
    while (Date.now() < deadline) {
      if (spawnError) return null;
      if (fs.existsSync(`/tmp/.X11-unix/X${n}`)) {
        const alive = await this._displayAlive(display);
        if (alive) {
          // 单例字段只在"没有指定几何"（壳自己的 UI display）时占用：
          // 指定了几何的调用方拿返回值的 child 自己管（per-window），
          // 覆盖 this.xvfb 会让退出清理漏掉那块 display。
          if (!geometry) this.xvfb = { child, display, number: n, screen, ownedByUs: true };
          this.display = display;
          process.env.DISPLAY = display;
          if (!geometry) {
            this.displayInfo = { display, owned: true, number: n, screen, pid: child.pid };
          }
          child.stderr.removeAllListeners('data');
          child.stderr.resume();
          this.log(`env: started Xvfb ${display} ${screen} pid=${child.pid}`);
          // 返回值带上 child：per-window 调用方要靠它管理生命周期，
          // 同时保证 this.displayInfo 不被覆盖（壳自己的显示环境仍归单例管）。
          return { display, owned: true, number: n, screen, pid: child.pid, child };
        }
      }
      await sleep(120);
    }
    try { child.kill('SIGKILL'); } catch { /* gone */ }
    this.log(`env: Xvfb ${display} did not come up (${stderr.trim().slice(0, 200)})`);
    return null;
  }
  /**
   * 关掉所有由本进程起出来的 Xvfb（单例 + 每个窗口的那些）。
   *
   * 为什么会有"每个窗口一个"：有头模式的 CSS 只能靠 display 几何与期望分辨率
   * 相等来保持一致（ozone override 在 X11 后端被 RandR 几何覆盖，实测无效）。
   * 不同环境的期望分辨率不同，共用一块 display 必然有一半是错的。
   */
  /**
   * 读一个 display 的真实像素几何。
   *
   * 为什么要读回来而不是"我记得我传了什么"：几何是唯一能证明 CSS 不会泄漏的证据。
   * 传了 3200x1800 但 Xvfb 起来是 1920x1080（写错参数、display 复用、机器上另有
   * 同名 socket），只看参数会得到错误的"安全"结论 —— 这条判定错方向就是默认裸奔。
   */
  async readGeometry(display) {
    if (!display) return null;
    // win32: 没有 xdpyinfo，也没有可读的 X display 几何。改读真实桌面主屏几何
    // （user32 GetSystemMetrics），失败返回 null —— 调用方按"读不到 = 未知"处理。
    if (IS_WIN) {
      const scr = await win32.screenGeometry({ timeout: 8000 });
      if (!scr.ok || !scr.width || !scr.height) return null;
      const geo = { width: scr.width, height: scr.height };
      this.displayGeometry.set('win32-native', geo);
      return geo;
    }
    const r = await exec('xdpyinfo', ['-display', display], 5000);
    if (!r.ok) return null;
    const m = /dimensions:\s+(\d+)x(\d+)\s+pixels/i.exec(r.stdout || '');
    if (!m) return null;
    const geo = { width: Number(m[1]), height: Number(m[2]) };
    this.displayGeometry.set(display, geo);
    return geo;
  }

  /**
   * 为一个环境准备"几何正确"的 X display（有头模式专用）。
   *
   * ## 为什么必须 per-window（REALWORLD-TEST-3 N2 的正解）
   *
   * 无头时 --ozone-override-screen-size 改的是渲染引擎的 PhysicalDisplaySize，
   * screen.* 与 CSS @media device-width 天然同源。有头时这条链断在 X11 后端：
   * ozone 的 override 被 RandR 输出几何覆盖（实测 4 组组合全部无效，含
   * --ozone-platform=x11），两者都变成 X display 的真实几何。
   *
   * 而 --force-device-scale-factor 在有头下是生效的（实测 1600x900 的 Xvfb
   * + fdpr=1.5 → screen 1066x600@1.5、CSS 同步；+ fdpr=2 → 800x450@2）。
   * 于是：
   *
   *     screen.* = display 物理几何 / DPR
   *
   * 让 display 几何 == 期望 screen × DPR，screen.* 与 CSS 就同时正确 ——
   * 不需要改浏览器、不需要给 CSS 打补丁。反过来，任何"共用一块固定尺寸 display"
   * 的做法都必然让一半环境在一条 CSS 查询下现形。
   *
   * 回落策略（诚实优先）：
   *   - 借用的外部 display（DISPLAY 已设且活着）：只在几何恰好匹配时复用，
   *     否则**另起**一块 —— 借用一块错的 display 等于把风险静默带进默认路径。
   *   - 起不出来：返回 {display:null, leak:true}，调用方必须显式警告，不许静默降级。
   */
  async ensureDisplayForScreen(screen) {
    const want = {
      width: Math.max(1, Math.round((screen && screen.physicalWidth) || DEFAULT_GEOMETRY.width)),
      height: Math.max(1, Math.round((screen && screen.physicalHeight) || DEFAULT_GEOMETRY.height)),
    };

    // ## Windows：没有"几何可指定的虚拟屏幕"这回事
    //
    // Linux 的正解是"每个环境一块几何正好等于 期望 screen × DPR 的 Xvfb"。
    // Windows 没有 X11，也就没有能任意指定像素尺寸的虚拟输出；Chromium 的
    // 有头窗口直接落在真实桌面上，几何由真实显示器决定。
    //
    // 所以这里不假装能给出几何正确的 display，也不回一个 leak:true 让上层
    // 把它当"起不出来"抛错（那会让 Windows 上有头模式完全不可用）。返回
    // geometryPending 明确表示"屏幕几何伪装机制待定"。
    //
    // TODO(lead 决策)：Windows 有头模式下如何让 CSS @media (device-width)
    // 与伪造的 screen.* 一致 —— 候选方向是 --force-device-scale-factor 配合
    // SetWindowPos 固定窗口客户区尺寸，或在无头 + --ozone-override-screen-size
    // 上做（无头路径的 override 不依赖 X11）。当前未验证，不写死结论。
    if (IS_WIN) {
      return {
        display: null,
        owned: false,
        geometry: want,
        reused: false,
        leak: false,           // 不是"泄漏"，是"无从在 display 层控制"
        native: true,
        geometryPending: true,
        note: 'Windows 原生窗口：无虚拟 display，屏幕几何伪装机制待定（见 lead 决策）',
      };
    }

    const matches = async (d) => {
      const g = await this.readGeometry(d);
      return !!(g && g.width === want.width && g.height === want.height);
    };

    // 1) 已经为这个几何起过一块 → 复用
    for (const rec of this.perWindowDisplays.values()) {
      if (rec.screen === `${want.width}x${want.height}x24`) {
        const g = await this.readGeometry(rec.display);
        if (g && g.width === want.width && g.height === want.height) {
          return { display: rec.display, owned: true, geometry: g, reused: true, leak: false };
        }
      }
    }

    // 2) 外部 DISPLAY 几何恰好匹配 → 借用（不接管生命周期）
    const ext = this.display || process.env.DISPLAY || null;
    if (ext && await matches(ext)) {
      return { display: ext, owned: false, geometry: want, reused: true, leak: false };
    }

    // 3) 自己起一块
    for (let n = 101; n <= 145; n++) {
      const display = `:${n}`;
      if (fs.existsSync(`/tmp/.X11-unix/X${n}`)) continue;
      const info = await this._startXvfb(display, want);
      if (!info) continue;
      this.perWindowDisplays.set(display, {
        child: info.child, display, number: n,
        screen: `${want.width}x${want.height}x24`, ownedByUs: true,
      });
      const g = await this.readGeometry(display);
      if (!g || g.width !== want.width || g.height !== want.height) {
        // 起来了但几何不对：宁可报错也不假装安全。
        if (IS_WIN) killProcessTree(info.child.pid, { force: true });
        else try { info.child.kill('SIGTERM'); } catch { /* gone */ }
        this.perWindowDisplays.delete(display);
        this.log(`env: Xvfb ${display} 几何不符（要 ${want.width}x${want.height}，实际 ${g ? `${g.width}x${g.height}` : '读不到'}）`);
        continue;
      }
      this.log(`env: per-window Xvfb ${display} ${want.width}x${want.height} pid=${info.child.pid}`);
      return { display, owned: true, geometry: g, reused: false, leak: false };
    }
    return { display: null, owned: false, geometry: want, reused: false, leak: true,
      error: `找不到可用 display，也起不出 ${want.width}x${want.height} 的 Xvfb` };
  }

  stopDisplay() {
    const owned = [];
    const x = this.xvfb;
    this.xvfb = null;
    this.displayInfo = null;
    if (x && x.child) owned.push(x);
    for (const rec of this.perWindowDisplays.values()) owned.push(rec);
    this.perWindowDisplays.clear();
    this.displayGeometry.clear();
    if (!owned.length) return { stopped: false };
    const out = [];
    for (const rec of owned) {
      const pid = rec.child.pid;
      // win32: 没有 SIGTERM 优雅退出，kill() 一律是 TerminateProcess；
      // 这里走 taskkill /T /F，把 Xvfb 一系（若真被起过）整棵树带走。
      // 实际上 Windows 分支根本不会创建 Xvfb，这段是给"混合环境/误配"兜底的。
      if (IS_WIN) {
        const r = killProcessTree(pid, { force: true });
        this.log(`env: stopped display rec ${rec.display || '(native)'} pid=${pid} (${r.how})`);
      } else {
        try { rec.child.kill('SIGTERM'); } catch { /* gone */ }
        setTimeout(() => { try { process.kill(pid, 'SIGKILL'); } catch { /* gone */ } }, 1500).unref?.();
        this.log(`env: stopped Xvfb ${rec.display} pid=${pid}`);
      }
      out.push({ display: rec.display, pid });
    }
    return { stopped: true, displays: out, display: out[out.length - 1].display, pid: out[out.length - 1].pid };
  }

  // ------------------------------------------------------ settings sync ---

  /**
   * 把 Go 侧切成有头模式。
   * Go 的 handleOpen 读 settings.Headless / settings.Display —— 这是**不改 Go** 的唯一入口。
   * 幂等：同一 display 只 PUT 一次；退出时用 restoreSettings() 还原。
   */
  async applyHeadfulSettings(explicitDisplay) {
    if (!this.apiKey) throw new Error('env-control: 还没有 api-key（backend 未就绪）');
    // 指定了 display 就直接用（per-window 路径），不再走 ensureDisplay 的单例逻辑：
    // 那块 display 是 ensureDisplayForScreen 按环境几何专门起出来的。
    const info = explicitDisplay
      ? {
        display: explicitDisplay,
        owned: !!(this.perWindowDisplays.get(explicitDisplay)),
        number: xdisplayOf(explicitDisplay),
        screen: null,
      }
      : await this.ensureDisplay();
    if (this._settingsApplied && this._settingsCache && this._settingsCache.display === info.display) {
      return { ok: true, cached: true, ...info };
    }
    const cur = this._settingsCache || await this.request('GET', '/settings', null, 15000);
    if (!this._settingsCache) this._settingsCache = { headless: cur.headless, display: cur.display };
    await this.request('PUT', '/settings', { headless: false, display: info.display }, 15000);
    this._settingsApplied = true;
    this._settingsCache.display = info.display;
    this.log(`env: backend set headful (display=${info.display}, owned=${info.owned})`);
    return { ok: true, ...info, previous: this._settingsCache };
  }

  /** 退出时还原（best-effort）：把 display 写回原值，避免 store 里留一个死掉的 :101。 */
  async restoreSettings() {
    if (!this._settingsApplied || !this._settingsCache) return { restored: false };
    try {
      await this.request('PUT', '/settings', {
        headless: this._settingsCache.headless !== false,
        display: this._settingsCache.display || '',
      }, 8000);
      this.log('env: backend settings restored');
    } catch (e) {
      this.log(`env: restore settings failed: ${e.message}`);
    }
    this._settingsApplied = false;
    return { restored: true };
  }

  /**
   * 自愈：把 store 里残留的有头设置清掉。
   *
   * ## 为什么需要（FINAL-CHECK §五 A 的收尾）
   *
   * `applyHeadfulSettings` 会 PUT {headless:false, display:":107"} 进加密 store，
   * 而 `restoreSettings` 只在正常 shutdown 跑（best-effort）。壳被 kill -9、
   * 或者用户直接关终端，store 里就留着一个指向已死 Xvfb 的 display。
   *
   * Go 侧现在会回落 headless（resolveOpenMode），所以这不是致命问题 —— 但
   * 让 store 自己收敛比靠下游兜底干净：默认无头启动时顺手清一次，代价是一次
   * GET +（仅在确实脏时）一次 PUT。
   *
   * 只清"有头残留"，不动用户其它偏好。
   */
  async healStaleHeadful() {
    if (IS_WIN) return { healed: false, reason: 'windows-native-headful' };
    if (!this.apiKey) return { healed: false, reason: 'no api-key' };
    let cur;
    try {
      cur = await this.request('GET', '/settings', null, 15000);
    } catch (e) {
      return { healed: false, reason: e.message };
    }
    const dirty = cur && (cur.headless === false || (cur.display || '') !== '');
    if (!dirty) return { healed: false, reason: 'clean', settings: cur };
    try {
      await this.request('PUT', '/settings', { headless: true, display: '' }, 15000);
      this.log(`env: 清理残留有头设置（headless=${cur.headless}, display=${cur.display || '""'}）`);
      return { healed: true, previous: { headless: cur.headless, display: cur.display } };
    } catch (e) {
      return { healed: false, reason: e.message };
    }
  }

  // ------------------------------------------------------ window probe ----

  /** 按 pid 找那个真正有尺寸的 X 窗口。 */
  async findWindow(pid, { timeout = XWIN_WAIT_MS, display = null } = {}) {
    const deadline = Date.now() + timeout;
    let last = null;
    while (Date.now() < deadline) {
      // eslint-disable-next-line no-await-in-loop
      const r = await this.windowForPid(pid, display);
      if (r) return r;
      last = r;
      // win32: each probe spawns PowerShell (~1-2s), so poll less often.
      // eslint-disable-next-line no-await-in-loop
      await sleep(IS_WIN ? 800 : 200);
    }
    return last;
  }

  /** 单次探测：xdotool 按 pid 列出可见窗口 → xwininfo 读几何 → 取面积最大的。 */
  async windowForPid(pid, display = null) {
    if (!pid) return null;
    // win32: 同一套 Win32 能力（EnumWindows/GetWindowRect），按 pid 找面积最大的
    // 可见顶层窗口。引擎不可用（无桌面会话等）时返回 null，不抛。
    if (IS_WIN) {
      const listed = await win32.list({ timeout: 10000 });
      if (!listed.ok) {
        this.log(`env: win32 window probe failed for pid=${pid}: ${listed.reason}`);
        return null;
      }
      let best = null;
      for (const w of listed.windows) {
        if (Number(w.pid) !== Number(pid)) continue;
        const width = Number(w.width) || 0;
        const height = Number(w.height) || 0;
        if (width < 100 || height < 100) continue;
        const area = width * height;
        if (!best || area > best.area) {
          best = {
            id: w.hex, hex: w.hex, hwnd: w.hwnd, pid: w.pid,
            name: w.title || '', title: w.title || '',
            geometry: { x: w.x, y: w.y, width, height },
            minimized: !!w.minimized,
            area,
            engine: 'win32',
          };
        }
      }
      return best;
    }
    const env = this.childEnv(display ? { display } : null);
    const ids = await exec('xdotool', ['search', '--onlyvisible', '--pid', String(pid)], 6000, env);
    if (!ids.ok || !ids.stdout.trim()) return null;
    let best = null;
    for (const raw of ids.stdout.trim().split('\n')) {
      const wid = Number(raw.trim());
      if (!wid) continue;
      const g = await exec('xdotool', ['getwindowgeometry', '--shell', String(wid)], 4000, env);
      if (!g.ok) continue;
      const vars = {};
      for (const line of g.stdout.split('\n')) {
        const m = /^([A-Z]+)=(-?\d+)$/.exec(line.trim());
        if (m) vars[m[1]] = Number(m[2]);
      }
      const w = vars.WIDTH || 0;
      const h = vars.HEIGHT || 0;
      if (w < 100 || h < 100) continue;      // 1x1 的 clipboard / 隐藏窗口
      const name = await exec('xdotool', ['getwindowname', String(wid)], 3000, env);
      const area = w * h;
      if (!best || area > best.area) {
        best = {
          id: wid,
          hex: `0x${wid.toString(16)}`,
          name: (name.stdout || '').trim(),
          geometry: { x: vars.X || 0, y: vars.Y || 0, width: w, height: h },
          area,
        };
      }
    }
    return best;
  }

  /** 该 pid 是否还有任何可见 X 窗口（关闭验证用，必须在该环境的 display 上找）。 */
  async pidHasWindow(pid, display = null) {
    return !!(await this.windowForPid(pid, display));
  }

  /**
   * 子进程环境。per-session display 优先（每个环境一块自己的 Xvfb）。
   * 不传 rec 时退回 this.display（壳自己的 UI display）。
   */
  childEnv(rec) {
    const env = { ...process.env };
    const d = (rec && rec.display) || this.display;
    if (d) env.DISPLAY = d;
    return env;
  }

  /** 读 runtime.json 拿 CLI 场景下的 pid / port（serve 与 CLI 都会写）。 */
  readRuntime(id) {
    if (!this.home) return null;
    try {
      const raw = fs.readFileSync(path.join(this.home, 'runtime.json'), 'utf8');
      const obj = JSON.parse(raw);
      const rec = obj && obj.sessions && obj.sessions[id];
      return rec || null;
    } catch {
      return null;
    }
  }

  cmdlineOf(pid) {
    if (IS_WIN) {
      const r = win32.procInfoSync(pid, { timeout: 8000 });
      return r.ok ? r.commandLine : '';
    }
    try {
      return fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8').split('\0').filter(Boolean).join(' ');
    } catch {
      return '';
    }
  }

  /**
   * 清掉上一次非正常退出留下的 "Crashed" 标记。
   *
   * 为什么壳要管这件事：被 SIGKILL 杀掉的 profile 会在 Default/Preferences 里
   * 写下 profile.exit_type=Crashed，下次有头启动时浏览器顶部会顶一条
   * 「要恢复页面吗？」——用户看到的第一个东西就是崩溃提示，比没有窗口还糟。
   * SC 这里只在**启动前且进程不在跑**时把它改回 Normal（运行中改会被覆盖）。
   */
  _resetCrashMarker(id) {
    if (!this.home) return { reset: false, reason: 'no home' };
    const dir = path.join(this.home, 'profiles', id);
    const pref = path.join(dir, 'Default', 'Preferences');
    if (!fs.existsSync(pref)) return { reset: false, reason: 'no preferences' };
    try {
      const raw = fs.readFileSync(pref, 'utf8');
      const json = JSON.parse(raw);
      const cur = json.profile && json.profile.exit_type;
      if (!cur || cur === 'Normal') return { reset: false, reason: 'already normal' };
      json.profile.exit_type = 'Normal';
      if ('exited_cleanly' in json.profile) json.profile.exited_cleanly = true;
      // Preferences 是 chromium 原子写的；这里同样先写临时文件再 rename，
      // 免得半截 JSON 让下一次启动直接读不到 profile 设置。
      const tmp = `${pref}.whorl.tmp`;
      fs.writeFileSync(tmp, JSON.stringify(json));
      fs.renameSync(tmp, pref);
      this.log(`env: cleared crash marker for ${id} (was ${cur})`);
      return { reset: true, previous: cur };
    } catch (e) {
      return { reset: false, reason: e.message };
    }
  }

  // -------------------------------------------------------------- open ---

  /**
   * 打开一个环境，返回 {id, pid, port, headful, display, window, evidence}。
   * 默认无头（所有平台）；仅显式 `opts.headful === true` 才走有头启动。
   * 先走 API（POST open）；API 这条路失败时退回 CLI（--headful；Linux 另带 --display）。
   */
  async open(id, opts = {}) {
    const headful = opts.headful === true;
    const startedAt = Date.now();
    const steps = [];

    let info = null;
    // 本次 open 用的 display（有头时 per-window，见 ensureDisplayForScreen）。
    let display = null;
    let screenLeak = null;
    if (headful) {
      // 1) 先问后端"这个环境声明的屏幕是什么"（screen.* 与 CSS 应当一致的值）。
      //    没有这个数就只能瞎猜，猜错的代价是默认路径继续漏真实分辨率。
      let screen = opts.screen || null;
      if (!screen) {
        try {
          const w = await this.request('GET', `/windows/${encodeURIComponent(id)}`, null, 15000);
          screen = w && w.expectedScreen ? w.expectedScreen : null;
        } catch (e) {
          steps.push({ step: 'screen', ok: false, error: e.message });
        }
      }
      // 2) 按这个几何准备 display：有头下 CSS 读的就是它的真实像素尺寸。
      const disp = await this.ensureDisplayForScreen(screen);
      display = disp.display;
      steps.push({ step: 'display', ...disp });
      if (!disp.display && !IS_WIN) {
        // 起不出几何正确的 display —— 宁可报错，也不静默用一块错的。
        const err = new Error(`有头模式需要几何正确的 display（${disp.error || '未知'}）；` +
          '不改用任意 display：那会让 CSS 泄漏真实分辨率');
        err.steps = steps;
        throw err;
      }
      if (!disp.display && IS_WIN) {
        // Windows: 没有虚拟 display 是**正常状态**，不是失败。
      // 窗口直接开在桌面上；display 传空让服务端走"无 display"的语义。
        steps.push({ step: 'windows-native', ok: true, geometryPending: !!disp.geometryPending });
      }
      // 这里**不再** PUT /settings。
      //
      // 旧实现走 applyHeadfulSettings(display)，把 {headless:false, display:":10x"}
      // 写进加密 store；而 open 的请求体本来就带 display（per-window 覆盖），
      // 全局设置对这条路径毫无作用，留下的只是一份指向已死 Xvfb 的残留 ——
      // 用户之后绕开壳直连 POST /open 就 Missing X server（FINAL-CHECK §五 A）。
      // 现在 display 只随本次请求发送，会话结束即失效。
      steps.push({
        step: 'settings',
        ok: true,
        skipped: IS_WIN ? 'Windows 原生窗口：不改持久 settings' : 'per-window display in request body',
      });
      this.display = display;
      // 只在真有 display 时才写进进程环境：Windows 分支下 display 是 null，
      // `process.env.DISPLAY = null` 会写成字符串 "null"，那会污染后续所有
      // 读 DISPLAY 的地方（包括 Go 子进程的 env）。
      if (display) process.env.DISPLAY = display;
      this.displayInfo = IS_WIN
        ? { ...windowsNativeDisplay(), geometry: disp.geometry || null }
        : {
          display, owned: !!disp.owned, number: xdisplayOf(display),
          screen: disp.geometry ? `${disp.geometry.width}x${disp.geometry.height}x24` : null,
          pid: null,
        };
    } else {
      // 显式无头：沿用旧的 display 逻辑只为 xdotool 之类的辅助操作有个落点，不参与启动。
      try { info = await this.ensureDisplay(); } catch (e) { steps.push({ step: 'display', ok: false, error: e.message }); }
    }

    const crashMark = headful ? this._resetCrashMarker(id) : { reset: false, skipped: true };
    steps.push({ step: 'crash-marker', ...crashMark });

    let pid = null;
    let port = null;
    let via = 'api';
    let warning = null;
    try {
      // 有头时把本次的 display 一起送过去：全局 settings 只有一个 display 字段，
      // 多个环境并发打开时必然互相踩（每个环境的期望分辨率不同）。
      //
      // Windows：原生窗口不需要 X display（openmode host_needs_display=false），
      // 但 OpenInput 只认 display，且非空值强制本次有头。这里送的是“原生窗口”
      // 标记而不是 X display；服务端跳过 display 探测，CLI 的 --display 在 Windows
      // 被忽略，whorl-kernel 在 Windows 也不向内核环境写 DISPLAY。
      let body = null;
      if (headful) {
        body = { display: IS_WIN ? WINDOWS_NATIVE_OPEN_MARKER : display };
        if (IS_WIN) {
          steps.push({
            step: 'windows-headful-request',
            ok: true,
            native: true,
            displayMarker: WINDOWS_NATIVE_OPEN_MARKER,
            note: 'POST /open 的非空 display 仅用于强制有头；Windows 原生窗口不探测、不注入 DISPLAY',
          });
        }
      }
      const r = await this.request('POST', `/windows/${encodeURIComponent(id)}/open`, body, 90000);
      pid = r.pid;
      port = r.port;
      steps.push({ step: 'api-open', ok: true, pid, port, elapsedMs: r.elapsedMs });
      if (r.warning) warning = r.warning;
      // 服务端回落：请求了有头却拿到 headless。必须让用户看见，不能静默降级。
      // （典型来源：X11 宿主 store 里残留的 display 已随壳退出被回收，见 openmode.rs）
      if (r.fallbackReason) {
        const why = r.fallbackReason === 'display_unavailable'
          ? `display ${r.requestedDisplay || ''} 不可用（残留设置有头）`
          : r.fallbackReason === 'display_empty'
            ? '有头设置里没有 display'
            : r.fallbackReason;
        steps.push({ step: 'fallback', reason: r.fallbackReason, requestedDisplay: r.requestedDisplay });
        warning = (warning ? `${warning}；` : '') + `已回落无头：${why}`;
        this.log(`env: backend fell back to headless (${r.fallbackReason}) ${r.requestedDisplay || ''}`);
      }
      if (r.screenConsistency) {
        screenLeak = r.screenConsistency;
        steps.push({ step: 'screen-consistency', ...r.screenConsistency });
        if (r.screenConsistency.leaks || !r.screenConsistency.known) {
          warning = (warning ? `${warning}；` : '') + 'CSS 可能泄漏真实分辨率（见 screenConsistency）';
        }
      }
    } catch (e) {
      // 409 already_running：就去 runtime.json 里捞真实 pid/port，不算失败
      if (e.status === 409) {
        const rec = this.readRuntime(id);
        if (rec) {
          pid = rec.pid; port = rec.port; via = 'already-running';
          steps.push({ step: 'api-open', ok: true, note: 'already running', pid, port });
        } else {
          throw e;
        }
      } else {
        steps.push({ step: 'api-open', ok: false, error: e.message });
        const cli = await this._openViaCli(id, headful);
        steps.push(cli.step);
        if (!cli.ok) {
          const err = new Error(`打开失败：API=${e.message}；CLI=${cli.error || 'n/a'}`);
          err.steps = steps;
          throw err;
        }
        pid = cli.pid; port = cli.port; via = 'cli';
      }
    }

    // 真窗口验证：进程 ≠ 窗口。必须在这块 display 上找 —— 每个环境有自己的 Xvfb，
    // 拿壳的 display 去 xdotool 找永远找不到（进程在另一块 X 上）。
    let win = null;
    if (headful) {
      win = await this.findWindow(pid, { timeout: opts.windowTimeout || XWIN_WAIT_MS, display });
      steps.push({ step: 'xwin', ok: !!win, window: win || null });
    }

    const cmd = pid ? this.cmdlineOf(pid) : '';
    // 真起成了 headless 时，本次的 display/headful 不能继续按"有头"记账：
    // 否则上层会去一块根本没有窗口的 display 上找 X window。
    const effectiveHeadless = /--headless=new|--headless\b/.test(cmd);
    const rec = {
      id,
      pid,
      port,
      headful: headful && !effectiveHeadless,
      via,
      display: display || this.display,
      displayOwned: !!(this.perWindowDisplays.get(display || this.display)),
      window: win,
      headlessInCmdline: effectiveHeadless,
      screenLeak,
      startedAt,
      elapsedMs: Date.now() - startedAt,
      warning,
      steps,
    };
    this.sessions.set(id, rec);
    this.log(`env: opened ${id} pid=${pid} port=${port} via=${via} headful=${rec.headful} ` +
      `window=${win ? `${win.hex || win.id} ${win.geometry.width}x${win.geometry.height}` : 'NONE'} ` +
      `display=${display || this.display}` + (screenLeak ? ` cssLeak=${screenLeak.leaks === true ? 'YES' : (screenLeak.known ? 'no' : 'unknown')}` : ''));
    if (screenLeak && (screenLeak.leaks || !screenLeak.known)) {
      // 醒目：只有显式 opt-in 的有头路径才会走到这里；CSS 泄漏真实分辨率是 P0，不能只写 log。
      const msg = screenLeak.leaks
        ? `⚠ 有头模式 CSS 会泄漏真实分辨率：期望 ${screenLeak.expectedWidth}x${screenLeak.expectedHeight}@${screenLeak.devicePixelRatio}，display 实际 ${screenLeak.actualWidth}x${screenLeak.actualHeight}`
        : `⚠ 有头模式屏幕一致性未知（display 几何读不到），按未知风险处理`;
      this.log(msg);
      warning = (warning ? `${warning}；` : '') + msg;
    }
    return rec;
  }

  /** CLI 兜底：`whorl open <id> --headful [--display :N] --detach`。 */
  async _openViaCli(id, headful) {
    if (!this.cliBin || !fs.existsSync(this.cliBin)) {
      return { ok: false, step: { step: 'cli-open', ok: false, error: 'CLI 不存在' } };
    }
    const args = ['open', id, '--detach', '--timeout', '90s'];
    if (headful) {
      args.push('--headful');
      // Windows 原生窗口不传 --display（CLI 的 --display 仅 Linux 有效，传了也会被忽略）。
      if (!IS_WIN) args.push('--display', this.display || ':99');
    }
    const env = { ...this.childEnv(), WHORL_HOME: this.home || process.env.WHORL_HOME || '' };
    const r = await exec(this.cliBin, args, 120000, env);
    const out = `${r.stdout}\n${r.stderr}`;
    const pidM = /pid=(\d+)/.exec(out);
    const portM = /端口=(\d+)|port=(\d+)/.exec(out);
    const pid = pidM ? Number(pidM[1]) : (this.readRuntime(id) || {}).pid;
    const port = portM ? Number(portM[1] || portM[2]) : (this.readRuntime(id) || {}).port;
    const ok = !!pid;
    return {
      ok,
      pid,
      port,
      error: ok ? null : out.trim().slice(-400),
      step: { step: 'cli-open', ok, pid, port, args: args.join(' ') },
    };
  }

  // ------------------------------------------------------------- close ---

  async close(id) {
    const rec = this.sessions.get(id);
    const pid = rec ? rec.pid : null;
    let note = null;
    try {
      await this.request('POST', `/windows/${encodeURIComponent(id)}/close`, null, 30000);
    } catch (e) {
      note = e.message;
      // 404（窗口已被删）之外的错误再走 CLI 兜底
      if (e.status !== 404 && this.cliBin) {
        await exec(this.cliBin, ['close', id], 30000, {
          ...this.childEnv(), WHORL_HOME: this.home || process.env.WHORL_HOME || '',
        });
      }
    }
    // 等窗口真的消失（windowForPid 按平台走 xdotool / win32-window）
    let gone = true;
    if (pid) {
      const deadline = Date.now() + CLOSE_WAIT_MS;
      while (Date.now() < deadline) {
        // eslint-disable-next-line no-await-in-loop
        if (!(await this.pidHasWindow(pid, rec && rec.display))) { gone = true; break; }
        gone = false;
        // eslint-disable-next-line no-await-in-loop
        await sleep(200);
      }
    }
    const procGone = !pid || !this._pidAlive(pid);
    this._dropFacade(rec && rec.port);
    this.sessions.delete(id);
    const out = { id, closed: true, pid, windowGone: gone, processGone: procGone, note };
    this.log(`env: closed ${id} pid=${pid} windowGone=${gone} processGone=${procGone}${note ? ` note=${note}` : ''}`);
    return out;
  }

  _pidAlive(pid) {
    if (!pid) return false;
    try { process.kill(pid, 0); return true; } catch { return false; }
  }

  // ----------------------------------------------------------------- CDP --

  async _facade(port, id = null) {
    if (!port) {
      const rec = id ? this.sessions.get(id) : null;
      if (rec && rec.pid && this._pidAlive(rec.pid)) {
        // 零 CDP 会话没有可拨端口：向 backend 的 verify 守卫查一次，把
        // 409 cdp_unavailable（含 --debug-cdp 提示）原样带给控制面板。
        // 对运行中的零 CDP 会话该守卫只读，不拨端口、不重启内核。
        await this.request('GET', `/windows/${encodeURIComponent(id)}/verify`, null, 15000);
      }
      throw new Error('env-control: 该环境没有 CDP 端口');
    }
    const cached = this.facades.get(port);
    if (cached && !cached.conn.closed) return cached;
    const facade = await connectBrowser(port, { log: this.log, host: this.host });
    this.facades.set(port, facade);
    return facade;
  }

  _dropFacade(port) {
    if (!port) return;
    const f = this.facades.get(port);
    if (f) { try { f.close(); } catch { /* noop */ } }
    this.facades.delete(port);
  }

  /** 拿到（必要时新建）该环境页面目标的 flat session。 */
  /**
   * 拿到该环境的页面 target + flat session。
   *
   * 两个坑：
   *  1. verify（GET /windows/{id}/verify）会在同一个浏览器里开一个临时探针页再关掉。
   *     如果它挑中的正是我们 attach 的那个 target，我们的 session 会随 target 一起消失
   *     （"Session with given id not found"）。所以 verify 之后必须作废缓存。
   *  2. target 被导航/替换（window.open、崩溃重建）后旧 targetId 还在 rec 里，
   *     直接用会报错 —— 每次都要对着现存的 page 列表校验一遍。
   */
  async _pageSession(id, { force = false } = {}) {
    const rec = this.sessions.get(id);
    if (!rec) throw new Error(`环境 ${id} 未在壳里打开（先 env.open）`);
    const facade = await this._facade(rec.port, id);
    let pages = [];
    try { pages = await facade.pages(); } catch { pages = []; }

    const known = pages.some((p) => p.targetId === rec.targetId);
    if (force || !rec.targetId || !known) {
      if (!pages.length) {
        rec.targetId = await facade.newPage('about:blank');
      } else {
        // 优先挑"真实网页"那个：about:blank 的新标签页排最后
        const scored = pages
          .map((p) => ({ p, score: (/^about:/.test(p.url || '') ? 0 : 10) + (/^chrome/.test(p.url || '') ? -5 : 0) }))
          .sort((a, b) => b.score - a.score);
        rec.targetId = scored[0].p.targetId;
      }
      rec.sessionId = null;
    }
    if (force || !rec.sessionId) {
      try { if (rec.sessionId) await facade.detach(rec.sessionId); } catch { /* gone */ }
      rec.sessionId = await facade.attach(rec.targetId);
      try { await facade.conn.send('Page.enable', {}, { sessionId: rec.sessionId }); } catch { /* older kernels */ }
    }
    return { rec, facade, sessionId: rec.sessionId };
  }

  /** 在 flat session 上跑一条命令；session 失效（-32001）时重建一次再试。 */
  async _send(id, method, params, opts = {}) {
    let firstErr = null;
    for (let attempt = 0; attempt < 2; attempt++) {
      // eslint-disable-next-line no-await-in-loop
      const { rec, facade, sessionId } = await this._pageSession(id, { force: attempt > 0 });
      try {
        // eslint-disable-next-line no-await-in-loop
        return { rec, facade, result: await facade.conn.send(method, params, { ...opts, sessionId }) };
      } catch (e) {
        const stale = /Session with given id not found|No target with given id|Target closed|Session closed/i.test(e.message);
        if (!stale || attempt > 0) throw firstErr || e;
        firstErr = e;
        rec.sessionId = null;
        rec.targetId = null;
      }
    }
    throw firstErr;
  }

  /**
   * 截图。format=jpeg + quality 60 是给 1fps 缩略图用的：
   * PNG 一帧 200KB，三路 1fps 就是 600KB/s 塞进 IPC，没必要。
   */
  async screenshot(id, opts = {}) {
    const format = opts.format || 'jpeg';
    const params = { format, captureBeyondViewport: false };
    if (format === 'jpeg') params.quality = opts.quality == null ? 60 : opts.quality;
    const { rec, result } = await this._send(id, 'Page.captureScreenshot', params, { timeout: 15000 });
    rec.lastFrameAt = Date.now();
    return {
      id,
      format,
      data: result.data,
      bytes: Math.ceil((result.data.length * 3) / 4),
      window: rec.window,
      port: rec.port,
      at: rec.lastFrameAt,
    };
  }

  async navigate(id, url) {
    if (!/^(https?:\/\/|about:|data:|chrome:\/\/)/i.test(String(url || ''))) {
      throw new Error(`拒绝导航到不支持的 URL：${url}`);
    }
    await this._send(id, 'Page.navigate', { url }, { timeout: 20000 });
    // 等 readyState 落地（最多 10s），把结果一起返回，调用方不用自己轮询
    const deadline = Date.now() + 10000;
    let state = 'loading';
    while (Date.now() < deadline) {
      // eslint-disable-next-line no-await-in-loop
      const r = await this.evaluate(id, 'document.readyState').catch(() => null);
      state = r && r.value;
      if (state === 'complete' || state === 'interactive') break;
      // eslint-disable-next-line no-await-in-loop
      await sleep(250);
    }
    const title = await this.evaluate(id, 'document.title').catch(() => null);
    return { id, url, readyState: state, title: title && title.value };
  }

  async evaluate(id, expression, opts = {}) {
    const { result } = await this._send(id, 'Runtime.evaluate', {
      expression: String(expression),
      returnByValue: true,
      awaitPromise: true,
      userGesture: true,
    }, { timeout: opts.timeout || 15000 });
    if (result.exceptionDetails) {
      const d = result.exceptionDetails;
      throw new Error(`JS 异常: ${(d.exception && (d.exception.description || d.exception.value)) || d.text}`);
    }
    return { id, value: result.result ? result.result.value : null, type: result.result ? result.result.type : null, at: Date.now() };
  }

  /**
   * 读回指纹：复用 Go 的 verify —— 它跑在**同一个 live session** 上（ephemeral=false），
   * 不重开浏览器，所以读到的是用户眼前这个窗口的真实值。
   *
   * 副作用：verify 会在同一个浏览器里开一个临时探针页再关掉。若它选中了我们
   * attach 的那个 target，我们的 flat session 会随之失效。调用后主动作废缓存，
   * 下一帧截图自己重挂（_send 里也有一次兜底重试）。
   */
  async verify(id) {
    const rec = this.sessions.get(id);
    const startedAt = Date.now();
    let r;
    try {
      r = await this.request('GET', `/windows/${encodeURIComponent(id)}/verify`, null, 150000);
    } finally {
      if (rec) { rec.sessionId = null; rec.targetId = null; }
    }
    // 口径（2026-12-06）：服务端现在同时给两套数 ——
    //   老键 total / fail 仍是"硬指标总数 / 硬指标失败数"（既有契约，不动语义）；
    //   新键 summary{hardPass,hardTotal,fail,rowsTotal,info} 是 Summarize 的口径。
    // 优先读 summary（老实现 `pass = total - fail` 会把软项算成硬失败），
    // 老服务端（无 summary）时原样回落到老算法 —— 双向兼容，不需要版本探测。
    const sum = r.summary || null;
    const pass = sum && typeof sum.hardPass === 'number'
      ? sum.hardPass
      : r.total - r.fail;
    const total = sum && typeof sum.hardTotal === 'number'
      ? sum.hardTotal
      : r.total;
    return {
      id,
      port: r.port,
      pid: r.pid,
      pass,
      total,
      fail: r.fail,
      warnings: Array.isArray(r.warnings) ? r.warnings : [],
      ephemeral: !!r.ephemeral,
      rows: r.rows,
      elapsedMs: Date.now() - startedAt,
      stillRunning: !!(rec && this._pidAlive(rec.pid)),
    };
  }

  /**
   * 把环境窗口摆到指定矩形。
   *
   * 定位/缩放由 whorl-server 的 `POST /windows/{id}/position` 完成：调试 CDP 会话先走
   * Browser.setWindowBounds 并读回，零 CDP 会话回退 OS 顶层窗口。壳里不再自己找窗口、
   * 不再调 PowerShell P/Invoke 或 xdotool；只把后端结果映射回本地会话记录。
   */
  async position(id, rect = {}) {
    const rec = this.sessions.get(id);
    const body = {};
    const left = rect.left != null ? rect.left : rect.x;
    const top = rect.top != null ? rect.top : rect.y;
    if (left != null) body.left = Number(left);
    if (top != null) body.top = Number(top);
    if (rect.width != null) body.width = Number(rect.width);
    if (rect.height != null) body.height = Number(rect.height);
    const r = await this.request('POST', `/windows/${encodeURIComponent(id)}/position`, body, 30000);
    if (rec && Number.isFinite(r.left) && Number.isFinite(r.top)) {
      rec.window = Object.assign({}, rec.window || {}, {
        x: r.left, y: r.top, width: r.width, height: r.height,
      });
    }
    return Object.assign({ id }, r);
  }

  /** 平铺 N 个环境窗口：网格计算与落位全部交给 `POST /windows/arrange`。 */
  async tile(ids, opts = {}) {
    const area = opts.area || { x: 0, y: 0, width: 1920, height: 1080 };
    const payload = {
      columns: opts.columns || 1,
      gap: opts.gap == null ? 8 : opts.gap,
      display: { width: area.width || 1920, height: area.height || 1080 },
      windowIds: Array.isArray(ids) ? ids : [],
    };
    const r = await this.request('POST', '/windows/arrange', payload, 30000);
    const applied = Array.isArray(r.applied) ? r.applied : [];
    for (const a of applied) {
      const rec = this.sessions.get(a.windowId);
      if (rec && Number.isFinite(a.left) && Number.isFinite(a.top)) {
        rec.window = Object.assign({}, rec.window || {}, {
          x: a.left, y: a.top, width: a.width, height: a.height,
        });
      }
    }
    const skipped = Array.isArray(r.skipped) ? r.skipped : [];
    return applied.map((a) => {
      const skip = skipped.find((s) => s.id === a.windowId);
      return {
        id: a.windowId,
        engine: a.engine || 'cdp',
        left: a.left, top: a.top, width: a.width, height: a.height,
        error: a.error || (skip && skip.reason) || undefined,
      };
    });
  }

  /** 面板/报告用：每个环境的运行态摘要（含窗口几何，不含截图数据）。 */
  async list() {
    const out = [];
    for (const [id, rec] of this.sessions) {
      const alivePid = this._pidAlive(rec.pid);
      let win = rec.window;
      // 窗口可能被 WM 重排过，实时读一次；进程没了就当窗口没了
      if (alivePid) {
        const cur = await this.windowForPid(rec.pid).catch(() => null);
        if (cur) win = cur;
        else if (!rec.headful) win = null;
      }
      out.push({
        id,
        pid: rec.pid,
        port: rec.port,
        headful: rec.headful,
        via: rec.via,
        display: rec.display,
        window: win,
        alive: alivePid,
        headlessInCmdline: rec.headlessInCmdline,
        startedAt: rec.startedAt,
        lastFrameAt: rec.lastFrameAt || null,
      });
    }
    return out;
  }

  /**
   * 关闭全部运行中的环境并清本地 Xvfb（退出路径用）。
   *
   * 批量关闭交给 `POST /windows/stop-all`；后端不可达时只做最小本地收尾（对内存里的
   * 会话逐个发 close）。无论哪种路径，最后都关掉本地 facade 与壳自己起的 Xvfb。
   */
  async stopAll() {
    this._closed = true;
    let backend = null;
    try {
      backend = await this.request('POST', '/windows/stop-all', {}, 30000);
    } catch (e) {
      this.log(`env: stop-all 走后端失败，本地收尾: ${e.message}`);
    }
    const closed = [];
    const failed = [];
    if (backend && Array.isArray(backend.closed)) {
      for (const id of backend.closed) {
        this.sessions.delete(id);
        closed.push({ id, closed: true, via: 'backend' });
      }
      for (const f of backend.failed || []) {
        failed.push({ id: f.id, error: f.error || 'close failed' });
      }
    } else {
      for (const id of [...this.sessions.keys()]) {
        try { closed.push(await this.close(id)); } catch (e) { failed.push({ id, error: e.message }); }
      }
    }
    for (const [port, f] of this.facades) {
      try { f.close(); } catch { /* noop */ }
      this.facades.delete(port);
    }
    const disp = this.stopDisplay();
    return { closed, failed, display: disp };
  }
}

module.exports = { EnvControl, exec, httpJson, sleep };

/**
 * bootstrapDisplaySync —— 在 app ready **之前**同步搞定 DISPLAY。
 *
 * 为什么必须同步且必须这么早：Chromium 的 Ozone/X11 初始化发生在进程很早期，
 * 读的就是当时进程环境里的 DISPLAY。等到 app.whenReady 再 spawn Xvfb 再赋值，
 * 壳自己的窗口已经按"没有 display"决定了要失败（实测：窗口能出来，但 EGL 全挂、
 * 后续 xdotool 找窗口要重试很久）。
 *
 * 这个函数只做两件事：没有 DISPLAY 就 spawn 一个 Xvfb 并等 socket 出现；
 * 有 DISPLAY 就原样保留。返回 {display, owned, pid}。
 *
 * 用 spawn + 轮询 /tmp/.X11-unix 而不是 xvfb-run：xvfb-run 会 exec 成子进程，
 * 壳就失去了对 Xvfb 生命周期（退出时清理）的控制权。
 */
function bootstrapDisplaySync(opts = {}) {
  // ## win32：这段整个不适用
  //
  // 它存在的理由是"Chromium 的 Ozone/X11 初始化很早就要读 DISPLAY"。
  // Windows 走的是原生窗口，没有 DISPLAY 这个概念，也就不需要提前起 display。
  // 直接回一个 native 标记，不 spawn、不 spawnSync xdpyinfo、不碰 /tmp。
  //
  // main.js 的 DISPLAY_BOOT 已经有 `process.platform !== 'linux'` 的提前返回；
  // 这里再加一层是因为本函数也导出给外部用，别指望每个调用方都记得先判平台。
  if (IS_WIN) {
    return { display: null, owned: false, pid: null, native: true };
  }
  const { spawnSync } = require('node:child_process');
  const wanted = opts.display;
  const screen = opts.screen || `${DEFAULT_GEOMETRY.width}x${DEFAULT_GEOMETRY.height}x24`;

  const alive = (d) => {
    if (!d) return false;
    const n = xdisplayOf(d);
    if (n == null || !fs.existsSync(`/tmp/.X11-unix/X${n}`)) return false;
    const r = spawnSync('xdpyinfo', ['-display', d], { timeout: 4000, encoding: 'utf8' });
    return r.status === 0 && /dimensions:/i.test(r.stdout || '');
  };

  if (wanted && alive(wanted)) return { display: wanted, owned: false, pid: null };
  if (process.env.DISPLAY && alive(process.env.DISPLAY)) {
    return { display: process.env.DISPLAY, owned: false, pid: null };
  }

  for (let n = 101; n <= 140; n++) {
    if (fs.existsSync(`/tmp/.X11-unix/X${n}`)) continue;
    const display = `:${n}`;
    const child = spawn('Xvfb', [display, '-screen', '0', screen, '-nolisten', 'tcp'], {
      stdio: ['ignore', 'ignore', 'ignore'], detached: false,
    });
    const deadline = Date.now() + XVFB_WAIT_MS;
    while (Date.now() < deadline) {
      spawnSync('sleep', ['0.1']);
      if (fs.existsSync(`/tmp/.X11-unix/X${n}`) && alive(display)) {
        process.env.DISPLAY = display;
        return { display, owned: true, pid: child.pid, child, screen };
      }
      if (child.exitCode != null) break;
    }
    try { child.kill('SIGKILL'); } catch { /* gone */ }
  }
  return { display: null, owned: false, pid: null, error: 'no Xvfb could be started' };
}

module.exports = { EnvControl, bootstrapDisplaySync, exec, httpJson, sleep };
