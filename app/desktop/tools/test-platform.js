'use strict';
/**
 * platform.js regression checks.
 *
 * Covers the Windows gotchas that used to degrade silently:
 *   - `st.mode & 0o111` is always 0 on Windows (ACL model, not POSIX bits)
 *     -> a real whorl.exe was skipped, falling through to `go run`
 *   - executables need the .exe suffix on Windows (a bare PE spawns ENOENT)
 *   - killProcessTree() must not blow up on an already-dead pid
 *
 * Run: node tools/test-platform.js
 */

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const assert = require('node:assert');
const { spawn } = require('node:child_process');

const {
  IS_WIN, binName, isExecutableFile, killProcessTree, killChildHard,
} = require('../src/platform');
const { grid, WindowArranger } = require('../src/windows');
const win32 = require('../src/win32-window');

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
let pass = 0;
let fail = 0;

function record(name, err, extra) {
  if (err) {
    fail += 1;
    results.push(`  FAIL ${name}\n       ${err.message}`);
  } else {
    pass += 1;
    results.push(`  ok   ${name}${extra ? `\n       ${extra}` : ''}`);
  }
}

/** The old implementation, kept here verbatim so the two can be diffed. */
function legacyIsExecutable(p) {
  try {
    const st = fs.statSync(p);
    return st.isFile() && (st.mode & 0o111) !== 0;
  } catch {
    return false;
  }
}

(async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'whorl-plat-'));

  // ------------------------------------------------------------ binName --
  {
    const got = binName('whorl');
    record('binName maps whorl -> platform executable name', (() => {
      assert.strictEqual(got, IS_WIN ? 'whorl.exe' : 'whorl', `unexpected ${got}`);
      return null;
    })(), `process.platform=${process.platform} binName('whorl')=${got}`);
  }

  // ------------------------------------------- isExecutableFile vs legacy --
  {
    const regular = path.join(tmp, 'whorl.exe');
    fs.writeFileSync(regular, 'not a real binary, only the mode matters here');
    const st = fs.statSync(regular);
    const ours = isExecutableFile(regular);
    const old = legacyIsExecutable(regular);

    record('isExecutableFile() accepts a plain file that the old check rejected', (() => {
      if (IS_WIN) {
        // This is the whole point of the fix: on Windows the POSIX test fails
        // on a perfectly good file.
        assert.strictEqual(old, false, 'expected the legacy `mode & 0o111` test to fail on win32');
        assert.strictEqual(ours, true, 'isExecutableFile() should accept it on win32');
      } else {
        // On POSIX a 0666 file is genuinely not executable -> both should say no.
        assert.strictEqual(ours, false, 'a non-executable POSIX file must still be rejected');
      }
      return null;
    })(), `mode=0o${st.mode.toString(8)} legacy=${old} isExecutableFile=${ours}`);

    // A directory is never an executable file, on any platform.
    record('isExecutableFile() rejects a directory', (() => {
      assert.strictEqual(isExecutableFile(tmp), false, 'a directory must not pass');
      return null;
    })());

    // A missing path is never an executable file.
    record('isExecutableFile() rejects a missing path', (() => {
      assert.strictEqual(isExecutableFile(path.join(tmp, 'nope', 'whorl.exe')), false, 'missing path must not pass');
      return null;
    })());
  }

  // -------------------------------------------------- the real core binary --
  // app/core/bin/whorl.exe is owned by another subagent and may not exist yet;
  // report either way instead of asserting, so this test is not a false gate.
  {
    const coreBin = path.resolve(__dirname, '..', '..', 'core-rs', 'target', 'release', binName('whorl'));
    if (fs.existsSync(coreBin)) {
      const ours = isExecutableFile(coreBin);
      const old = legacyIsExecutable(coreBin);
      record('real Rust binary resolves as executable', (() => {
        assert.strictEqual(ours, true, `${coreBin} should be executable`);
        return null;
      })(), `${coreBin} legacy=${old} isExecutableFile=${ours}`);
    } else {
      results.push(`  skip real Rust binary (absent: ${coreBin})`);
    }
  }

  // ------------------------------------------------------ killProcessTree --
  {
    // A real child we then kill through the platform helper.
    const child = spawn(process.execPath, ['-e', 'setInterval(()=>{}, 1000)'], { stdio: 'ignore' });
    const pid = child.pid;
    await sleep(300);
    record('spawned sleeper is alive before kill', (() => {
      process.kill(pid, 0);
      return null;
    })());

    const r = killProcessTree(pid, { force: true });
    await sleep(800);
    record('killProcessTree() terminates the process', (() => {
      assert.strictEqual(r.ok, true, `kill reported failure: ${JSON.stringify(r)}`);
      let alive = true;
      try { process.kill(pid, 0); } catch { alive = false; }
      assert.strictEqual(alive, false, `pid ${pid} still alive after killProcessTree`);
      return null;
    })(), `how=${r.how}`);
  }

  // Killing an already-dead pid must not throw and must not hang the caller.
  // On Windows this must also report ok:true — "already gone" is the goal state.
  {
    const r = killProcessTree(999999, { force: true });
    record('killProcessTree() treats an already-dead pid as success', (() => {
      if (IS_WIN) {
        // taskkill exits 128 for "no such process". That is the desired end
        // state, so the helper must not surface it as a failure.
        assert.strictEqual(r.ok, true, `already-gone pid should be ok on win32, got ${JSON.stringify(r)}`);
      } else {
        assert.strictEqual(typeof r.ok, 'boolean', 'should return a result object, not throw');
      }
      return null;
    })(), `pid=999999 ok=${r.ok} status=${r.status} how=${r.how}`);
  }

  // killChildHard() on a cleared child should be a no-op, not a crash.
  {
    const r = killChildHard(null);
    record('killChildHard(null) is a safe no-op', (() => {
      assert.strictEqual(r.ok, false, 'null child cannot be killed');
      return null;
    })());
  }

  // ------------------------------------------------------- grid pure math --
  {
    record('grid(0) is empty', (() => {
      const g = grid(0);
      assert.deepStrictEqual([g.columns, g.rows, g.cells.length], [0, 0, 0]);
      return null;
    })());
    record('grid(5, columns=2, gap=10) lays out 2x3 cells', (() => {
      const g = grid(5, { columns: 2, gap: 10, screenW: 1000, screenH: 600 });
      assert.strictEqual(g.columns, 2);
      assert.strictEqual(g.rows, 3);
      assert.strictEqual(g.cells.length, 5);
      assert.strictEqual(g.cellW, Math.floor((1000 - 30) / 2));
      assert.strictEqual(g.cellH, Math.floor((600 - 40) / 3));
      const c3 = g.cells[3];
      assert.deepStrictEqual([c3.row, c3.col, c3.left, c3.top], [1, 1, 10 + (g.cellW + 10), 10 + (g.cellH + 10)]);
      return null;
    })());
  }

  // ------------------------------------------- Win32 window engine contract --
  {
    // Engine unusable -> every entry point resolves {ok:false, reason} and never throws.
    const prevDisable = process.env.WHORL_WIN32_DISABLE;
    const prevPs = process.env.WHORL_WIN32_POWERSHELL;
    try {
      process.env.WHORL_WIN32_DISABLE = '1';
      const r = await win32.list({ timeout: 2000 });
      record('win32.list() disabled -> {ok:false, reason} without throwing', (() => {
        assert.strictEqual(r.ok, false);
        assert.ok(r.reason && /disabled/i.test(r.reason), `reason=${r.reason}`);
        return null;
      })(), `reason=${r.reason}`);
      const mv = await win32.moveOne({ hwnd: 1, x: 0, y: 0, width: 100, height: 100 }, { timeout: 2000 });
      record('win32.moveOne() disabled -> {ok:false, reason} without throwing', (() => {
        assert.strictEqual(mv.ok, false);
        assert.ok(mv.reason);
        return null;
      })());
      delete process.env.WHORL_WIN32_DISABLE;

      if (IS_WIN) {
        // Broken interpreter must surface as {ok:false}, not as "0 windows, ok".
        process.env.WHORL_WIN32_POWERSHELL = 'whorl-nonexistent-powershell.exe';
        const bad = await win32.list({ timeout: 2000 });
        record('win32.list() with missing powershell -> {ok:false, reason}', (() => {
          assert.strictEqual(bad.ok, false);
          assert.ok(bad.reason, 'reason required');
          return null;
        })(), `reason=${bad.reason}`);
        delete process.env.WHORL_WIN32_POWERSHELL;
      } else {
        const nonWin = await win32.list({ timeout: 2000 });
        record('win32.list() on non-Windows -> {ok:false, reason}', (() => {
          assert.strictEqual(nonWin.ok, false);
          assert.ok(/win32 only/.test(nonWin.reason || ''), `reason=${nonWin.reason}`);
          return null;
        })());
      }
    } finally {
      if (prevDisable === undefined) delete process.env.WHORL_WIN32_DISABLE; else process.env.WHORL_WIN32_DISABLE = prevDisable;
      if (prevPs === undefined) delete process.env.WHORL_WIN32_POWERSHELL; else process.env.WHORL_WIN32_POWERSHELL = prevPs;
    }
  }

  if (IS_WIN) {
    // Real engine on a real desktop: list must parse JSON and report screen size.
    const listed = await win32.list({ timeout: 15000 });
    if (listed.ok) {
      record('win32.list() returns window rows + screen geometry', (() => {
        assert.ok(Array.isArray(listed.windows));
        assert.ok(listed.windows.every((w) => typeof w.hwnd === 'number' && typeof w.pid === 'number'));
        assert.ok(listed.screen && listed.screen.width > 0 && listed.screen.height > 0, `screen=${JSON.stringify(listed.screen)}`);
        return null;
      })(), `windows=${listed.windows.length} screen=${listed.screen.width}x${listed.screen.height}`);
    } else {
      // No desktop session (service/SSH without an interactive desktop): acceptable
      // degradation, but it has to be a real reason, not a silent success.
      record('win32.list() without desktop -> degraded with reason', (() => {
        assert.ok(listed.reason && listed.reason.length > 0, 'reason required');
        return null;
      })(), `degraded: ${listed.reason}`);
    }

    const arr = new WindowArranger({ log: () => {} });
    // pid = this node process (no GUI window): must degrade with a reason and
    // must NOT touch any other window on the desktop (dryRun anyway).
    const res = await arr.arrange({ source: 'win32', columns: 2, pid: process.pid, dryRun: true, screenW: 1200, screenH: 800 });
    record('arrange(source=win32) returns an object (never throws)', (() => {
      assert.strictEqual(typeof res.ok, 'boolean');
      if (!res.ok) assert.ok(res.reason, 'failure must carry a reason');
      return null;
    })(), `ok=${res.ok} count=${res.count} reason=${res.reason || '-'}`);
  } else {
    results.push('  skip win32 engine live check (non-Windows)');
  }

  try { fs.rmSync(tmp, { recursive: true, force: true }); } catch { /* noop */ }
  console.log(results.join('\n'));
  console.log(`\n${pass} passed, ${fail} failed, ${results.filter((l) => l.startsWith('  skip')).length} skipped`);
  process.exit(fail === 0 ? 0 : 1);
})().catch((e) => {
  console.error('[test-platform] fatal', e);
  process.exit(1);
});
