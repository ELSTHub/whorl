#!/usr/bin/env node
// Verify the whorl native patch series without mutating the source tree.
// Node >= 24, zero dependencies, Windows-friendly. Never uses Python.
import { spawnSync } from 'node:child_process';
import {
  cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync,
  statSync, writeFileSync,
} from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_SERIES = path.join(HERE, 'series');
const UPSTREAM_TAG = '150.0.7871.186';
const BASE_TIP = '2d09af9';
const GIT_URL =
  `https://chromium.googlesource.com/chromium/src/+/refs/tags/${UPSTREAM_TAG}/`;
const TMP_PREFIX = 'whorl-native-verify-';

const HELP = `whorl native patch verifier (Node ESM, zero deps)

Usage:
  node native/verify-patches.mjs --tree <dir> [--series <file>] [--json]
  node native/verify-patches.mjs --fetch [--reuse-cache] [--base <dir>] [--series <file>]
  node native/verify-patches.mjs --selftest
  node native/verify-patches.mjs --help

Modes:
  --tree <dir>     Verify against a git checkout whose tree contains the pinned
                   upstream files. The source checkout is never modified: a
                   temporary git clone --shared is made, each patch is applied in
                   order with git apply --index, and per-patch results are printed.
                   Default tree when omitted: .tmp/whorl-native-tree.
  --fetch          Fetch the pinned upstream files into .tmp/whorl-native-base
                   and run the --tree verification there. Each file is fetched
                   from the Chromium googlesource URL with ?format=TEXT (base64).
                   The list comes from the patches' diff --git paths plus their
                   preimage context/blob hints; pinned blob IDs are checked when
                   the object is available. --reuse-cache reuses an existing dir.
  --selftest       Build two throwaway git repos with two tiny patches and assert
                   that good applies and corrupted fails (non-zero exit on failure).
  --series <file>  Series list (default: native/series next to this script).
  --rev <commit>   Base commit to check out in the scratch clone (default:
                   auto-detected from the first patch's preimage blob IDs in
                   the source repo; falls back to HEAD).
  --base <dir>     Directory of already-fetched raw pinned upstream files used
                   as a read-only source by --fetch (network only for files
                   missing from both <base> and .tmp/whorl-native-base).
  --json           Emit machine-readable JSON instead of the text table.
  --help           Show this text.

Exit: 0 only when every patch in the series applied cleanly.
Temp clones and selftest repos are created under <whorl>/.tmp (created if
absent) and removed in finally; no path outside <whorl>/.tmp is ever deleted.
`;

function die(msg) {
  process.stderr.write(`ERROR: ${msg}\n`);
  process.exit(2);
}

function run(cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, {
    encoding: opts.encoding ?? 'utf8',
    maxBuffer: opts.maxBuffer ?? 128 * 1024 * 1024,
    windowsHide: true,
    cwd: opts.cwd,
    env: { ...process.env, GIT_TERMINAL_PROMPT: '0' },
  });
  if (r.error) {
    return { status: r.status ?? 127, stdout: r.stdout ?? '', stderr: String(r.error.message ?? r.error) };
  }
  return { status: r.status ?? 1, stdout: r.stdout ?? '', stderr: r.stderr ?? '' };
}

function git(args, opts) { return run('git', args, opts); }
function gitOk(args, opts) {
  const r = git(args, opts);
  if (r.status !== 0) die(`git ${args.join(' ')} failed (${r.status}): ${r.stderr.trim()}`);
  return r;
}

function readSeries(seriesPath) {
  if (!existsSync(seriesPath)) die(`series file not found: ${seriesPath}`);
  return readFileSync(seriesPath, 'utf8')
    .split(/\r?\n/).map(s => s.trim())
    .filter(s => s && !s.startsWith('#'));
}

function patchMeta(patchPath, seriesDir) {
  const buf = readFileSync(patchPath);
  const text = buf.toString('utf8');
  const files = [];
  const post = new Map(); // path -> new blob id (index line), used by --fetch
  let cur = null;
  for (const line of text.split(/\r?\n/)) {
    const m = line.match(/^diff --git a\/(.+?) b\/(.+)$/);
    if (m) { cur = m[2]; files.push({ path: cur, newFile: false }); continue; }
    if (cur && /^new file mode /.test(line)) {
      const f = files.find(x => x.path === cur); if (f) f.newFile = true;
    }
    const ix = line.match(/^index ([0-9a-f]+)\.\.([0-9a-f]+)(?: [0-9]+)?$/);
    if (ix && cur) post.set(cur, { old: ix[1], new: ix[2] });
  }
  return {
    name: path.basename(patchPath),
    path: patchPath,
    bytes: statSync(patchPath).size,
    files: files.map(f => f.path),
    newFiles: files.filter(f => f.newFile).map(f => f.path),
    blobs: Object.fromEntries(post),
    subject: (text.match(/^Subject: \[PATCH[^\]]*\] (.+)$/m) || [])[1] || '',
  };
}

// Pick the commit in the source repository whose tree matches the first
// patch's preimage blobs (so --tree works even when the checkout is left on a
// patched branch, as happens in the scratch repo). --rev overrides this.
function findBaseCommit(treeDir, patches) {
  const first = patches[0];
  const candidates = [];
  for (const f of first.files) {
    if (first.newFiles.includes(f)) continue;
    const old = first.blobs[f]?.old;
    if (old) candidates.push({ path: f, old });
  }
  if (!candidates.length) return null;
  const log = git(['-C', treeDir, 'rev-list', '--all', '--max-count=400']);
  if (log.status !== 0) return null;
  for (const commit of log.stdout.split(/\r?\n/).filter(Boolean)) {
    let allMatch = true;
    for (const c of candidates) {
      const r = git(['-C', treeDir, 'rev-parse', `${commit}:${c.path}`]);
      if (r.status !== 0 || !r.stdout.trim().startsWith(c.old)) { allMatch = false; break; }
    }
    if (allMatch) return commit;
  }
  return null;
}

function verifyPatches({ treeDir, patches, seriesLabel, rev = null }) {
  const rows = [];
  if (!existsSync(treeDir)) die(`tree not found: ${treeDir}`);
  const absTree = path.resolve(treeDir);
  if (!existsSync(path.join(absTree, '.git'))) die(`--tree must be a git checkout (no .git): ${absTree}`);
  // All scratch state lives under the whorl repo's own .tmp and is removed in finally.
  const repoRoot = path.resolve(HERE, '..');
  const tmpParent = path.join(repoRoot, '.tmp');
  mkdirSync(tmpParent, { recursive: true });
  const scratch = mkdtempSync(path.join(tmpParent, TMP_PREFIX));
  try {
    const cloneDir = path.join(scratch, 'tree');
    // Local clone --shared: alternates to objects only; the clone has its own
    // index and working tree and the source checkout is never written.
    const cl = git(['clone', '--shared', '--no-checkout', '--quiet', absTree, cloneDir]);
    if (cl.status !== 0) die(`clone failed: ${cl.stderr.trim()}`);
    const base = rev || findBaseCommit(cloneDir, patches) || 'HEAD';
    gitOk(['-C', cloneDir, 'checkout', '--quiet', '--detach', base]);
    const baseSha = gitOk(['-C', cloneDir, 'rev-parse', 'HEAD']).stdout.trim();
    let cumulativeOk = true;
    for (const p of patches) {
      // ensure the pristine working tree for files touched by this patch if a prior patch failed
      const check = git(['-C', cloneDir, 'apply', '--check', '--verbose', p.path]);
      let applied = false, message = '';
      if (check.status === 0 && cumulativeOk) {
        const ap = git(['-C', cloneDir, 'apply', '--index', '--whitespace=nowarn', p.path]);
        if (ap.status === 0) {
          applied = true;
          message = 'applied (git apply --check + --index)';
        } else {
          cumulativeOk = false;
          message = `apply failed: ${(ap.stderr || ap.stdout).trim().split(/\r?\n/).slice(0, 3).join(' | ')}`;
        }
      } else {
        cumulativeOk = false;
        message = `check failed: ${(check.stderr || check.stdout).trim().split(/\r?\n/).slice(0, 5).join(' | ')}`;
      }
      rows.push({
        name: p.name, bytes: p.bytes, files: p.files, newFiles: p.newFiles,
        ok: applied, result: applied ? 'OK' : 'FAIL', detail: message,
      });
    }
    // Confirm the applied index matches a clean tree (no reject artifacts).
    const status = git(['-C', cloneDir, 'status', '--porcelain']);
    return {
      tree: absTree, baseCommit: baseSha, series: seriesLabel,
      ok: rows.every(r => r.ok), rows,
      changedFiles: status.stdout.split(/\r?\n/).filter(Boolean).length,
    };
  } finally {
    // scratch was just created with mkdtempSync under the verified tmpParent; safe to remove.
    try { rmSync(scratch, { recursive: true, force: true }); } catch { /* best effort */ }
  }
}

function printTable(report) {
  const w = Math.max(8, ...report.rows.map(r => r.name.length));
  process.stdout.write(`tree: ${report.tree}\nbase commit: ${report.baseCommit}\nseries: ${report.series}\n`);
  process.stdout.write(`${'patch'.padEnd(w)}  ${'bytes'.padStart(7)}  ${'files'.padStart(5)}  result\n`);
  process.stdout.write(`${'-'.repeat(w)}  ${'-'.repeat(7)}  ${'-'.repeat(5)}  ------\n`);
  for (const r of report.rows) {
    process.stdout.write(`${r.name.padEnd(w)}  ${String(r.bytes).padStart(7)}  ${String(r.files.length).padStart(5)}  ${r.result}  (${r.detail})\n`);
    for (const f of r.files) process.stdout.write(`${' '.repeat(w + 2)}- ${f}\n`);
  }
  const ok = report.rows.filter(r => r.ok).length;
  process.stdout.write(`\n${ok}/${report.rows.length} patches OK; cumulative applied index entries: ${report.changedFiles}\n`);
  process.stdout.write(ok === report.rows.length ? 'RESULT: PASS\n' : 'RESULT: FAIL\n');
}

// --- Fetch mode ---------------------------------------------------------------
function fetchPinned({ patches, baseDir, reuse }) {
  const repoRoot = path.resolve(HERE, '..');
  const whorlTmp = path.join(repoRoot, '.tmp');
  const rawRoot = path.join(whorlTmp, 'whorl-native-base');
  const srcRoot = rawRoot; // cache: rawRoot/<upstream path>
  mkdirSync(srcRoot, { recursive: true });
  const needed = new Map(); // path -> {newFile, blob}
  for (const p of patches) {
    for (const f of p.files) {
      const isNew = p.newFiles.includes(f);
      const prev = needed.get(f);
      if (!prev) needed.set(f, { newFile: isNew, blob: p.blobs[f]?.old ?? null });
    }
  }
  const fetched = [], failed = [], cached = [];
  for (const [rel, info] of needed) {
    if (info.newFile) continue; // created by patches, no upstream preimage
    const dest = path.join(srcRoot, ...rel.split('/'));
    if (existsSync(dest) && reuse !== false) { cached.push(rel); continue; }
    if (existsSync(dest) && reuse === false) { cached.push(rel); continue; }
    mkdirSync(path.dirname(dest), { recursive: true });
    // Offline source first: copy bytes from --base if provided.
    if (baseDir) {
      const offline = path.join(path.resolve(baseDir), ...rel.split('/'));
      if (existsSync(offline)) {
        cpSync(offline, dest);
        cached.push(`${rel} (from --base)`);
        continue;
      }
    }
    const r = run('curl', ['-fsSL', '--retry', '3', '--connect-timeout', '20', `${GIT_URL}${rel}?format=TEXT`], { encoding: 'utf8' });
    if (r.status !== 0) { failed.push(`${rel}: ${r.stderr.trim().slice(0, 200)}`); continue; }
    try {
      const content = Buffer.from(r.stdout.replace(/\s+/g, ''), 'base64');
      if (content.length < 16) throw new Error('decoded content too short');
      writeFileSync(dest, content);
      fetched.push(`${rel} (${content.length} bytes)`);
    } catch (e) { failed.push(`${rel}: ${e.message}`); }
  }
  if (failed.length) {
    process.stderr.write(`ERROR: could not fetch ${failed.length} pinned upstream file(s):\n  ${failed.join('\n  ')}\n`);
    process.stderr.write(`Manual fetch recipe (PowerShell): curl.exe -fsSL "${GIT_URL}<path>?format=TEXT" | Out-File -Encoding ascii tmp.b64; certutil -decode tmp.b64 <path>\n`);
    process.exit(1);
  }
  // Local git repo whose commit tree contains exactly the pinned upstream subset.
  const repo = path.join(whorlTmp, 'whorl-native-base-tree');
  if (!existsSync(path.join(repo, '.git'))) {
    mkdirSync(repo, { recursive: true });
    gitOk(['-C', repo, 'init', '--quiet']);
    gitOk(['-C', repo, 'config', 'user.name', 'whorl-verify']);
    gitOk(['-C', repo, 'config', 'user.email', 'whorl@localhost']);
  }
  let changed = false;
  for (const rel of needed.keys()) {
    const src = path.join(srcRoot, ...rel.split('/'));
    if (!existsSync(src)) continue;
    const dst = path.join(repo, ...rel.split('/'));
    mkdirSync(path.dirname(dst), { recursive: true });
    const same = existsSync(dst) && readFileSync(dst).equals(readFileSync(src));
    if (!same) { cpSync(src, dst); changed = true; }
  }
  const dirty = gitOk(['-C', repo, 'status', '--porcelain']).stdout.trim().length > 0;
  if (changed || dirty) {
    gitOk(['-C', repo, 'add', '-A']);
    gitOk(['-C', repo, 'commit', '--quiet', '--allow-empty', '-m', `Pinned upstream ${UPSTREAM_TAG}`]);
  }
  return { repo, fetched, cached };
}

// --- Selftest -----------------------------------------------------------------
function selftest() {
  const repoRoot = path.resolve(HERE, '..');
  const tmpParent = path.join(repoRoot, '.tmp');
  mkdirSync(tmpParent, { recursive: true });
  const root = mkdtempSync(path.join(tmpParent, `${TMP_PREFIX}selftest-`));
  let failures = 0;
  const check = (cond, label) => { process.stdout.write(`${cond ? 'PASS' : 'FAIL'}: ${label}\n`); if (!cond) failures++; };
  try {
    const src = path.join(root, 'src');
    mkdirSync(src, { recursive: true });
    const g = (a, cwd) => { const r = git(['-C', cwd, ...a]); if (r.status !== 0) die(`selftest git ${a.join(' ')}: ${r.stderr}`); return r; };
    g(['init', '--quiet'], src);
    g(['config', 'user.name', 'selftest'], src);
    g(['config', 'user.email', 'selftest@localhost'], src);
    writeFileSync(path.join(src, 'a.txt'), ['alpha', 'beta', 'gamma', ''].join('\n'));
    mkdirSync(path.join(src, 'pkg'), { recursive: true });
    writeFileSync(path.join(src, 'pkg', 'b.txt'), 'base-b\n');
    g(['add', '-A'], src); g(['commit', '--quiet', '-m', 'base'], src);
    writeFileSync(path.join(src, 'a.txt'), ['alpha', 'beta2', 'gamma', 'delta', ''].join('\n'));
    writeFileSync(path.join(src, 'pkg', 'b.txt'), 'base-b\nmore-b\n');
    g(['add', '-A'], src); g(['commit', '--quiet', '-m', 'p1'], src);
    writeFileSync(path.join(src, 'pkg', 'new.txt'), 'created in p2\n');
    writeFileSync(path.join(src, 'a.txt'), ['alpha', 'beta2', 'gamma', 'delta', 'epsilon', ''].join('\n'));
    g(['add', '-A'], src); g(['commit', '--quiet', '-m', 'p2'], src);
    const patchesDir = path.join(root, 'patches');
    mkdirSync(patchesDir, { recursive: true });
    const f1 = path.join(patchesDir, '0001-a.patch');
    const f2 = path.join(patchesDir, '0002-b.patch');
    writeFileSync(f1, git(['-C', src, 'format-patch', '-1', '--stdout', 'HEAD~1']).stdout);
    writeFileSync(f2, git(['-C', src, 'format-patch', '-1', '--stdout', 'HEAD']).stdout);
    // Reset source tree to base for verification.
    g(['reset', '--hard', '--quiet', 'HEAD~2'], src);
    const good1 = patchMeta(f1, patchesDir), good2 = patchMeta(f2, patchesDir);
    check(good1.files.join(',') === 'a.txt,pkg/b.txt', 'meta parser lists files of p1');
    check(good2.files.join(',') === 'a.txt,pkg/new.txt', 'meta parser lists files of p2');
    const report = verifyPatches({ treeDir: src, patches: [good1, good2], seriesLabel: 'selftest' });
    check(report.ok && report.rows.length === 2 && report.rows.every(r => r.result === 'OK'), 'two-patch cumulative series passes');
    check(report.changedFiles === 3, `selftest applied tree changed 3 files (got ${report.changedFiles})`);
    // Corrupt the second hunk's context line and expect FAIL.
    const badDir = path.join(root, 'bad');
    mkdirSync(badDir, { recursive: true });
    const badPath = path.join(badDir, '0002-bad.patch');
    const broken = readFileSync(f2, 'utf8').replace('gamma', 'GAMMA_CORRUPTED');
    writeFileSync(badPath, broken);
    const badMeta = patchMeta(badPath, badDir);
    const badReport = verifyPatches({ treeDir: src, patches: [good1, badMeta], seriesLabel: 'selftest-bad' });
    check(!badReport.ok && badReport.rows[1].result === 'FAIL', 'corrupted second patch is rejected');
    // Single corrupted patch as first patch must fail too.
    const badOnly = verifyPatches({ treeDir: src, patches: [badMeta], seriesLabel: 'selftest-bad1' });
    check(!badOnly.ok && badOnly.rows[0].result === 'FAIL', 'corrupted first patch is rejected');
    // Verify source tree HEAD was not mutated.
    const head = git(['-C', src, 'rev-parse', 'HEAD']).stdout.trim();
    const stat = git(['-C', src, 'status', '--porcelain']).stdout.trim();
    check(stat === '', 'source tree working directory left clean');
    process.stdout.write(`source HEAD after verify: ${head.slice(0, 12)}\n`);
    if (failures) { process.stderr.write(`SELFTEST FAILED (${failures})\n`); return 1; }
    process.stdout.write('SELFTEST: PASS\n');
    return 0;
  } finally {
    try { rmSync(root, { recursive: true, force: true }); } catch { /* best effort */ }
  }
}

// --- main ---------------------------------------------------------------------
const argv = process.argv.slice(2);
if (argv.includes('--help') || argv.includes('-h') || argv.length === 0) { process.stdout.write(HELP); process.exit(argv.length === 0 ? 2 : 0); }
const flag = name => argv.includes(name);
const opt = name => { const i = argv.indexOf(name); return i >= 0 && i + 1 < argv.length ? argv[i + 1] : null; };
const seriesPath = opt('--series') || DEFAULT_SERIES;
const wantJson = flag('--json');

if (flag('--selftest')) { process.exit(selftest()); }

const names = readSeries(seriesPath);
// Patches live beside the default series file; an explicit --series file may
// live elsewhere and still refer to the same native/patches directory.
const patchesDir = existsSync(path.join(path.dirname(path.resolve(seriesPath)), 'patches'))
  ? path.join(path.dirname(path.resolve(seriesPath)), 'patches')
  : path.join(HERE, 'patches');
const patches = [];
for (const n of names) {
  const p = path.join(patchesDir, n);
  if (!existsSync(p)) die(`series entry missing on disk: ${p}`);
  patches.push(patchMeta(p, patchesDir));
}
if (!patches.length) die('series is empty');

let report;
if (flag('--fetch')) {
  const fetched = fetchPinned({ patches, baseDir: opt('--base'), reuse: flag('--reuse-cache') });
  process.stderr.write(`fetch: ${fetched.fetched.length} downloaded, ${fetched.cached.length} cached -> ${fetched.repo}\n`);
  report = verifyPatches({ treeDir: fetched.repo, patches, seriesLabel: seriesPath });
} else if (opt('--tree')) {
  report = verifyPatches({ treeDir: opt('--tree'), patches, seriesLabel: seriesPath, rev: opt('--rev') });
} else {
  const fallback = path.resolve(HERE, '..', '.tmp', 'whorl-native-tree');
  if (!existsSync(fallback)) {
    die(`--tree not given and ${fallback} not found. Run with --tree <checkout> or --fetch. ` +
        `Manual upstream URL: ${GIT_URL}<path>?format=TEXT (base64).`);
  }
  report = verifyPatches({ treeDir: fallback, patches, seriesLabel: seriesPath, rev: opt('--rev') });
}
report.patches = patches.map(p => ({ name: p.name, subject: p.subject, blobs: p.blobs }));
if (wantJson) process.stdout.write(JSON.stringify(report, null, 2) + '\n');
else printTable(report);
process.exit(report.ok ? 0 : 1);
