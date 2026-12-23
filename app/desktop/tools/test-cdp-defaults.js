'use strict';
/**
 * Audit R6/R7 regression checks (pure Node, no Electron, no third-party deps).
 *
 * Covers:
 *   R6: Backend._debugCdpEnabled() /._serveArgs() default to zero-CDP on every
 *       platform; --debug-cdp appears only with WHORL_DESKTOP_DEBUG_CDP=1 and
 *       WHORL_DESKTOP_ZERO_CDP=1 always wins (force off).
 *   R7: EnvControl.open() defaults to headless (only explicit headful:true is
 *       headful); Windows still sends the win32-native display marker when
 *       headful is requested; _openViaCli only passes --headful when asked;
 *       start.ps1 / main.js no longer force WHORL_WINDOWS_HEADFUL=1.
 *
 * Run: node app/desktop/tools/test-cdp-defaults.js
 */

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const assert = require('node:assert');

const ROOT = path.resolve(__dirname, '..');
const REPO = path.resolve(ROOT, '..', '..');
const SRC = path.join(ROOT, 'src');
const platform = require(path.join(SRC, 'platform'));
const ENV_KEYS = ['WHORL_DESKTOP_DEBUG_CDP', 'WHORL_DESKTOP_ZERO_CDP', 'WHORL_WINDOWS_HEADFUL'];
const savedEnv = Object.fromEntries(ENV_KEYS.map((k) => [k, process.env[k]]));

let pass = 0;
let fail = 0;
const lines = [];
function record(name, err, detail) {
  if (err) {
    fail += 1;
    lines.push(`  FAIL ${name}\n       ${err.message}`);
  } else {
    pass += 1;
    lines.push(`  ok   ${name}${detail ? `\n       ${detail}` : ''}`);
  }
}
function resetEnv(vals) {
  for (const k of ENV_KEYS) {
    if (vals[k] === undefined) delete process.env[k]; else process.env[k] = vals[k];
  }
}

/**
 * platform.js computes IS_WIN from process.platform at require time. To test
 * win32 semantics from any host, temporarily swap the cached export, load
 * fresh copies of backend.js/env-control.js (they capture IS_WIN at load),
 * run the case, then drop the fresh modules again. No Electron, no file writes.
 */
async function withPlatform(isWin, fn) {
  const orig = platform.IS_WIN;
  const mods = ['backend.js', 'env-control.js'].map((m) => require.resolve(path.join(SRC, m)));
  platform.IS_WIN = isWin;
  for (const p of mods) delete require.cache[p];
  try {
    const Backend = require(path.join(SRC, 'backend')).Backend;
    const EnvControl = require(path.join(SRC, 'env-control')).EnvControl;
    return await fn({ Backend, EnvControl });
  } finally {
    platform.IS_WIN = orig;
    for (const p of mods) delete require.cache[p];
  }
}

(async () => {
  // ------------------------------------------------------------ R6: CDP --
  for (const isWin of [true, false]) {
    const tag = isWin ? 'win32' : 'posix';
    await withPlatform(isWin, async ({ Backend }) => {
      const be = new Backend({ host: '127.0.0.1', port: 52800, coreDir: path.join(ROOT, '..', 'core-rs'), userDataDir: os.tmpdir(), home: os.tmpdir() });

      resetEnv({});
      record(`R6 ${tag}: default has no --debug-cdp`, (() => {
        assert.strictEqual(be._debugCdpEnabled(), false);
        assert.ok(!be._serveArgs().includes('--debug-cdp'), `args=${be._serveArgs().join(' ')}`);
        assert.ok(/zero-cdp/.test(be._cdpModeLog()), be._cdpModeLog());
        return null;
      })(), `mode=${be._cdpModeLog()} args=${be._serveArgs().join(' ')}`);

      resetEnv({ WHORL_DESKTOP_DEBUG_CDP: '1' });
      record(`R6 ${tag}: WHORL_DESKTOP_DEBUG_CDP=1 adds --debug-cdp`, (() => {
        assert.strictEqual(be._debugCdpEnabled(), true);
        const args = be._serveArgs();
        assert.ok(args.includes('--debug-cdp'), `args=${args.join(' ')}`);
        assert.ok(/debug-cdp/.test(be._cdpModeLog()), be._cdpModeLog());
        return null;
      })(), `mode=${be._cdpModeLog()} args=${be._serveArgs().join(' ')}`);

      resetEnv({ WHORL_DESKTOP_DEBUG_CDP: '1', WHORL_DESKTOP_ZERO_CDP: '1' });
      record(`R6 ${tag}: WHORL_DESKTOP_ZERO_CDP=1 wins over DEBUG_CDP`, (() => {
        assert.strictEqual(be._debugCdpEnabled(), false);
        assert.ok(!be._serveArgs().includes('--debug-cdp'));
        assert.ok(/zero-cdp/.test(be._cdpModeLog()), be._cdpModeLog());
        return null;
      })(), `mode=${be._cdpModeLog()}`);

      resetEnv({ WHORL_DESKTOP_DEBUG_CDP: '0' });
      record(`R6 ${tag}: DEBUG_CDP=0 stays zero-cdp`, (() => {
        assert.strictEqual(be._debugCdpEnabled(), false);
        assert.ok(!be._serveArgs().includes('--debug-cdp'));
        return null;
      })());
    });
  }
  resetEnv({});

  // -------------------------------------------------------- R7: EnvControl --
  // Stub only the I/O boundaries (HTTP, window probe, cmdline); exercise the
  // real open() decision logic. Nothing is launched.
  function stubEnvControl(EnvControl, isWin, calls) {
    const ec = new EnvControl({
      host: '127.0.0.1',
      port: 52800,
      home: fs.mkdtempSync(path.join(os.tmpdir(), 'whorl-cdp-test-')),
      log: () => {},
    });
    ec.request = async (method, p, body) => {
      calls.push({ method, p, body });
      return { pid: 4242, port: 9400 };
    };
    ec.findWindow = async () => null;
    ec.cmdlineOf = () => 'chrome.exe --headless=new --remote-debugging-port=0';
    ec.ensureDisplay = async () => {
      if (isWin) return { display: null, owned: false, native: true };
      throw new Error('no X in this unit test');
    };
    ec.ensureDisplayForScreen = async () => (isWin
      ? { display: null, owned: false, geometryPending: true }
      : { display: ':101', owned: true, geometry: { width: 1920, height: 1080 }, leak: false });
    ec._resetCrashMarker = () => ({ reset: false, skipped: true });
    return ec;
  }

  for (const isWin of [true, false]) {
    const tag = isWin ? 'win32' : 'posix';
    await withPlatform(isWin, async ({ EnvControl }) => {
      let calls = [];
      let ec = stubEnvControl(EnvControl, isWin, calls);
      try {
        await ec.open('env-1');
        record(`R7 ${tag}: open(id) defaults to headless`, (() => {
          const post = calls.find((c) => c.method === 'POST');
          assert.ok(post, 'no POST /open issued');
          assert.strictEqual(post.body, null, `body=${JSON.stringify(post.body)}`);
          return null;
        })(), `POST /windows/env-1/open body=${JSON.stringify(calls.find((c) => c.method === 'POST').body)}`);
      } catch (e) { record(`R7 ${tag}: open(id) defaults to headless`, e); }

      calls = [];
      ec = stubEnvControl(EnvControl, isWin, calls);
      try {
        const r = await ec.open('env-2', { headful: true });
        record(`R7 ${tag}: explicit headful:true sends ${isWin ? 'win32-native' : ':101'}`, (() => {
          const post = calls.find((c) => c.method === 'POST');
          assert.deepStrictEqual(post.body, { display: isWin ? 'win32-native' : ':101' });
          assert.strictEqual(r.steps.some((s) => s.step === 'windows-headful-request'), isWin);
          return null;
        })(), `POST body=${JSON.stringify(calls.find((c) => c.method === 'POST').body)}`);
      } catch (e) { record(`R7 ${tag}: explicit headful:true`, e); }

      // Real _openViaCli against process.execPath (exists, exits immediately):
      // only inspect the argv it built in step.args.
      ec = stubEnvControl(EnvControl, isWin, calls);
      ec.cliBin = process.execPath;
      try {
        const r0 = await ec._openViaCli('env-3', false);
        const r1 = await ec._openViaCli('env-4', true);
        record(`R7 ${tag}: _openViaCli passes --headful only when requested`, (() => {
          assert.ok(!/\s--headful\b/.test(r0.step.args), `headless args=${r0.step.args}`);
          assert.ok(/\s--headful\b/.test(r1.step.args), `headful args=${r1.step.args}`);
          if (isWin) assert.ok(!/--display/.test(r1.step.args), `win must not send --display: ${r1.step.args}`);
          return null;
        })(), `false -> ${r0.step.args} | true -> ${r1.step.args}`);
      } catch (e) { record(`R7 ${tag}: _openViaCli args`, e); }
    });
  }
  resetEnv({});

  // ------------------------------------------- R7: static file invariants --
  {
    const ps1 = fs.readFileSync(path.join(REPO, 'start.ps1'), 'utf8');
    record('R7 start.ps1 does not default WHORL_WINDOWS_HEADFUL to 1', (() => {
      const code = ps1.split(/\r?\n/).filter((l) => !/^\s*#/.test(l)).join('\n');
      assert.ok(!/\$env:WHORL_WINDOWS_HEADFUL\s*=\s*["']1["']/.test(code), 'start.ps1 still assigns WHORL_WINDOWS_HEADFUL=1');
      return null;
    })());
    const main = fs.readFileSync(path.join(SRC, 'main.js'), 'utf8');
    record('R7 main.js no longer force-seeds HEADFUL=1 unless explicitly opted in', (() => {
      assert.ok(!/IS_WIN\s*&&\s*process\.env\.WHORL_WINDOWS_HEADFUL\s*!==\s*'0'/.test(main));
      assert.ok(main.includes("argvHas('--headful-windows')"), 'opt-in argv flag missing');
      assert.ok(main.includes('Windows 默认无头'), 'accurate default log missing');
      assert.ok(/WHORL_WINDOWS_HEADFUL === '0'/.test(main), 'explicit headless (0) branch missing');
      return null;
    })());
  }

  console.log(lines.join('\n'));
  console.log(`\n${pass} passed, ${fail} failed`);
  process.exit(fail === 0 ? 0 : 1);
})().catch((e) => {
  for (const k of ENV_KEYS) {
    if (savedEnv[k] === undefined) delete process.env[k]; else process.env[k] = savedEnv[k];
  }
  console.error('[test-cdp-defaults] fatal', (e && e.stack) || e);
  process.exit(1);
});
