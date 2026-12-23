'use strict';
/**
 * Process bookkeeping helpers for the harness.
 *
 * These tests share the machine with other agents (a vendor Chromium may be
 * running for someone else's experiment), so "is anything left over?" has to be
 * answered by diffing against a baseline snapshot taken before the app starts,
 * not by a bare pgrep.
 *
 * Windows: pgrep/ps do not exist; the same 'pid commandline' lines come from
 * Win32_Process via ./src/win32-window.js (PowerShell Get-CimInstance). Any
 * failure yields an empty list (never a throw), and snapshot() takes ONE
 * process query per call so the baseline/after diff stays consistent.
 */

const { execFileSync } = require('node:child_process');
const { IS_WIN } = require('../src/platform');
const win32 = require('../src/win32-window');

function unixPgrep(pattern) {
  try {
    const out = execFileSync('pgrep', ['-af', pattern], { encoding: 'utf8', timeout: 8000 }).trim();
    return out ? out.split('\n').filter(Boolean) : [];
  } catch {
    return [];
  }
}

function win32Lines() {
  const r = win32.listProcsSync({ timeout: 15000 });
  if (!r.ok) return [];
  return r.procs
    .filter((p) => p.pid > 0)
    .map((p) => `${p.pid} ${p.commandLine || p.name}`.trim());
}

function matchLines(lines, pattern) {
  let re;
  try {
    re = new RegExp(pattern, 'i');
  } catch {
    return [];
  }
  return lines.filter((line) => re.test(line));
}

function pgrep(pattern) {
  if (IS_WIN) {
    const lines = win32Lines();
    return matchLines(lines, pattern);
  }
  return unixPgrep(pattern);
}

const pidOf = (line) => Number((line.match(/^(\d+)/) || [])[1] || 0);

/** Snapshot of processes matching every pattern. */
function snapshot(patterns) {
  const seen = new Map();
  const lines = IS_WIN ? win32Lines() : null;
  for (const p of patterns) {
    const matched = IS_WIN ? matchLines(lines, p) : unixPgrep(p);
    for (const line of matched) {
      const pid = pidOf(line);
      if (pid && !seen.has(pid)) seen.set(pid, line);
    }
  }
  return seen;
}

/** Lines present now but not in the baseline (by pid). */
function addedSince(baseline, patterns) {
  const now = snapshot(patterns);
  const out = [];
  for (const [pid, line] of now) if (!baseline.has(pid)) out.push(line);
  return out;
}

function win32ProcessTable() {
  const r = win32.listProcsSync({ timeout: 15000 });
  return r.ok ? r.procs : [];
}

/** Pids from the current process tree (descendants of rootPid). */
function descendantsOf(rootPid) {
  try {
    let pairs;
    if (IS_WIN) {
      pairs = win32ProcessTable().map((p) => [p.pid, p.parentPid]);
    } else {
      const out = execFileSync('ps', ['-eo', 'pid=,ppid='], { encoding: 'utf8', timeout: 8000 });
      pairs = out.split('\n').map((line) => line.trim().split(/\s+/).map(Number));
    }
    const kids = new Map();
    for (const [pid, ppid] of pairs) {
      if (!pid) continue;
      if (!kids.has(ppid)) kids.set(ppid, []);
      kids.get(ppid).push(pid);
    }
    const acc = [];
    const seen = new Set();
    const walk = (pid) => {
      for (const c of kids.get(pid) || []) {
        if (seen.has(c)) continue;   // Windows PID reuse / self-parent guard
        seen.add(c);
        acc.push(c);
        walk(c);
      }
    };
    walk(rootPid);
    return acc;
  } catch {
    return [];
  }
}

/** 进程命令行（Windows: Win32_Process；Linux: ps）。失败返回 ''。 */
function cmdlineOf(pid) {
  try {
    if (IS_WIN) {
      const r = win32.procInfoSync(pid, { timeout: 8000 });
      return r.ok ? r.commandLine : '';
    }
    return execFileSync('ps', ['-o', 'cmd=', '-p', String(pid)], { encoding: 'utf8', timeout: 8000 }).trim();
  } catch {
    return '';
  }
}

const PATTERNS = IS_WIN
  ? {
    // Win32 lines are "<pid> <commandline or process name>"; match executables.
    whorl: ['whorl\\.exe\\s+serve', 'stub[\\\\/]bin[\\\\/]whorl'],
    chromium: ['[\\\\/]chrome\\.exe(\\s|$)', 'ungoogled-chromium'],
    electron: ['electron\\.exe(\\s|$)', 'electron[\\\\/]dist[\\\\/]electron'],
  }
  : {
  // `pgrep -f whorl` also matches a shell whose command line merely mentions
  // it (a bash -c wrapper), so anchor on the executable itself.
    whorl: ['/bin/whorl serve', 'stub/bin/whorl'],
    chromium: ['ungoogled-chromium-[0-9][^/]*/chrome'],
    electron: ['/electron/dist/electron'],
  };

/** Baseline for all three families, taken before launching the app. */
function baseline() {
  return {
    whorl: snapshot(PATTERNS.whorl),
    chromium: snapshot(PATTERNS.chromium),
    electron: snapshot(PATTERNS.electron),
  };
}

/** Post-run diff: what did THIS run leave behind? */
function leftovers(base) {
  const res = {};
  for (const [k, patterns] of Object.entries(PATTERNS)) {
    res[k] = addedSince(base[k], patterns);
  }
  return res;
}

/**
 * Attribute a new process to this run or someone else's.
 * A process is OURS only if it descends from our root pid. Anything else that
 * merely shares an executable family belongs to the other agents working on this
 * machine (they run the vendor kernel for fingerprint probing).
 */
function attribute(newLines, rootPid) {
  const mine = [];
  const foreign = [];
  const ours = new Set(descendantsOf(rootPid));
  for (const line of newLines) {
    const pid = Number((line.match(/^(\d+)/) || [])[1] || 0);
    if (pid && (ours.has(pid) || pid === rootPid)) mine.push(line);
    else foreign.push(line);
  }
  return { mine, foreign };
}

module.exports = { pgrep, snapshot, addedSince, descendantsOf, baseline, leftovers, attribute, PATTERNS, cmdlineOf };
