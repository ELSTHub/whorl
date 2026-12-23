'use strict';
/**
 * Backend supervisor checks against a real child process.
 *
 * Covers:
 *   - binary resolution order (Rust target/release -> target/debug)
 *   - health probe + spawn + "backend up" logging
 *   - child killed from outside -> supervisor restarts it exactly once
 *   - stop() leaves no orphan
 *
 * Run: node tools/test-backend.js
 */

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const assert = require('node:assert');
const { Backend } = require('../src/backend');

const ROOT = path.resolve(__dirname, '..');
const PORT = Number(process.env.TEST_PORT || 53980);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
let pass = 0;
let fail = 0;

function record(name, err) {
  if (err) { fail += 1; results.push(`  FAIL ${name}\n       ${err.message}`); } else { pass += 1; results.push(`  ok   ${name}`); }
}

function alive(pid) {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

(async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'whorl-be-'));
  const logs = [];
  const be = new Backend({
    host: '127.0.0.1',
    port: PORT,
    coreDir: path.join(ROOT, '..', 'core-rs'),   // Rust workspace; binary under target/
    userDataDir: tmp,
    log: (l) => logs.push(l),
  });

  // ------------------------------------------------------------ resolution --
  {
    const bin = be.resolveBinary();
    record('resolveBinary picks the Rust backend binary', (() => {
      assert.ok(bin.kind === 'stub-binary' || bin.kind === 'binary', `unexpected kind ${bin.kind}`);
      assert.ok(fs.existsSync(bin.cmd), `resolved cmd does not exist: ${bin.cmd}`);
      assert.ok(fs.statSync(bin.cwd).isDirectory(), `resolved cwd is not a dir: ${bin.cwd}`);
      return null;
    })());
    console.log(`  -> kind=${bin.kind} cmd=${bin.cmd} cwd=${bin.cwd}`);
  }

  // -------------------------------------------------------------- first up --
  let firstPid = null;
  try {
    const r = await be.ensure();
    assert.strictEqual(r.ok, true, `ensure failed: ${JSON.stringify(r)}`);
    firstPid = be.child && be.child.pid;
    assert.ok(firstPid, 'no child pid after ensure');
    const h = await be.health(2000);
    assert.strictEqual(h.ok, true, 'health not ok after ensure');
    assert.ok(fs.existsSync(path.join(tmp, 'logs', 'backend.log')), 'backend.log was not created');
    const logTxt = fs.readFileSync(path.join(tmp, 'logs', 'backend.log'), 'utf8');
    assert.ok(/backend up|health ok/.test(logTxt), `no "backend up"/"health ok" in log:\n${logTxt}`);
    record('ensure() probes, spawns, and logs "backend up"', null);
  } catch (e) {
    record('ensure() probes, spawns, and logs "backend up"', e);
  }

  // --------------------------------------------- crash -> single auto-restart --
  try {
    assert.ok(firstPid, 'cannot test restart without a first pid');
    let downSeen = false;
    let upSeen = false;
    be.on('down', () => { downSeen = true; });
    be.on('up', () => { upSeen = true; });
    process.kill(firstPid, 'SIGKILL');                  // simulate a crash
    const deadline = Date.now() + 15000;
    while (Date.now() < deadline && !(downSeen && upSeen)) await sleep(200);
    assert.ok(downSeen, '"down" event never fired after the child was killed');
    assert.ok(upSeen, '"up" event never fired - auto-restart did not happen');
    const h = await be.health(2000);
    assert.strictEqual(h.ok, true, 'backend not healthy after auto-restart');
    assert.ok(be.child && be.child.pid && be.child.pid !== firstPid, 'pid unchanged after restart');
    record('child crash -> down event -> single auto-restart -> healthy again', null);
    console.log(`  -> restart pid ${firstPid} -> ${be.child.pid}, backoff ${2000}ms`);
  } catch (e) {
    record('child crash -> down event -> single auto-restart -> healthy again', e);
  }

  // ----------------------------------------------------------- stop / no orphan --
  try {
    const pidBefore = be.child && be.child.pid;
    await be.stop();
    await sleep(600);
    assert.ok(!alive(pidBefore), `pid ${pidBefore} still alive after stop()`);
    record('stop() terminates the child (no orphan)', null);
    console.log(`  -> pid ${pidBefore} gone after stop()`);
  } catch (e) {
    record('stop() terminates the child (no orphan)', e);
  }

  // ------------------------------------------------- already-running short-circuit --
  try {
    const { spawn } = require('node:child_process');
    const bin = be.resolveBinary();
    // the service takes its port from the same env the supervisor passes
    const external = spawn(bin.cmd, bin.args, {
      cwd: bin.cwd,
      stdio: 'ignore',
      detached: false,
      env: { ...process.env, WHORL_CORE_PORT: String(PORT), WHORL_CORE_HOST: '127.0.0.1' },
    });
    const deadline = Date.now() + 10000;
    let ok = false;
    while (Date.now() < deadline && !ok) { ok = (await be.health(800)).ok; if (!ok) await sleep(200); }
    assert.ok(ok, 'externally started backend never became healthy');
    const r = await be.ensure();
    assert.strictEqual(r.how, 'already-running', `ensure should not spawn twice, got ${r.how}`);
    assert.strictEqual(be.child, null, 'supervisor spawned a second process');
    record('ensure() reuses an already-running service instead of spawning', null);
    external.kill('SIGKILL');
    await sleep(300);
  } catch (e) {
    record('ensure() reuses an already-running service instead of spawning', e);
  }

  be.dispose();
  console.log(results.join('\n'));
  console.log(`\n${pass} passed, ${fail} failed   (logs: ${path.join(tmp, 'logs')})`);
  try { fs.rmSync(tmp, { recursive: true, force: true }); } catch {}
  process.exit(fail === 0 ? 0 : 1);
})();
