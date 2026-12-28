#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync, spawnSync } from 'node:child_process';

const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')), '..');
const STATE_PATH = path.join(ROOT, '.git', 'whorl-release.json');

function git(args, options = {}) {
  const out = execFileSync('git', args, { cwd: ROOT, encoding: 'utf8', ...options });
  return out == null ? '' : String(out).trim();
}

function run(cmd, args) {
  const res = spawnSync(cmd, args, { cwd: ROOT, stdio: 'inherit' });
  if (res.status !== 0) {
    throw new Error(`命令失败 (${res.status ?? res.signal})：${cmd} ${args.join(' ')}`);
  }
}

function fail(msg) {
  console.error(`[release] ${msg}`);
  process.exit(1);
}

function commitWithMessage(message) {
  const msgFile = path.join(ROOT, '.git', 'WHORL_RELEASE_COMMIT_MSG');
  fs.writeFileSync(msgFile, message.replace(/\r?\n/g, '\n'), 'utf8');
  try {
    git(['commit', '-F', msgFile]);
  } finally {
    fs.rmSync(msgFile, { force: true });
  }
}

function parseArgs(argv) {
  const opts = {
    version: '',
    message: '',
    branch: 'main',
    prepare: false,
    resume: false,
    dryRun: false,
    watch: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--message' || a === '-m') opts.message = argv[++i] || '';
    else if (a === '--version') opts.version = argv[++i] || '';
    else if (a === '--branch') opts.branch = argv[++i] || 'main';
    else if (a === '--prepare') opts.prepare = true;
    else if (a === '--resume') opts.resume = true;
    else if (a === '--dry-run') opts.dryRun = true;
    else if (a === '--watch') opts.watch = true;
    else if (a === '--help' || a === '-h') opts.help = true;
    else if (!a.startsWith('-') && !opts.version) opts.version = a;
    else fail(`未知参数: ${a}`);
  }
  if (opts.version) {
    opts.version = opts.version.replace(/^v/, '');
    if (!/^\d+\.\d+\.\d+$/.test(opts.version)) fail(`基础版本号格式错误: ${opts.version}（应为 X.Y.Z）`);
  }
  if (opts.prepare && opts.resume) fail('--prepare 与 --resume 不能同时使用');
  return opts;
}

function compareSemver(a, b) {
  const pa = a.split('.').map(Number);
  const pb = b.split('.').map(Number);
  for (let i = 0; i < 3; i++) if (pa[i] !== pb[i]) return pa[i] - pb[i];
  return 0;
}

function nextBaseVersion() {
  const out = git(['ls-remote', '--tags', 'origin', 'refs/tags/v*']);
  const versions = new Set();
  for (const line of out.split('\n')) {
    const tag = (line.split('\t')[1] || '').replace(/^refs\/tags\//, '').replace(/\^\{\}$/, '');
    const m = tag.match(/^v(\d+\.\d+\.\d+)(?:-|$)/);
    if (m) versions.add(m[1]);
  }
  if (versions.size === 0) return '0.1.0';
  const max = [...versions].sort(compareSemver).pop();
  const parts = max.split('.').map(Number);
  parts[2] += 1;
  return parts.join('.');
}

function commitChangelogIfNeeded(base) {
  const dirtyChangelog = git(['status', '--porcelain', '--', 'CHANGELOG.md', 'scripts/changelog-legacy.json']);
  if (dirtyChangelog) {
    const paths = ['CHANGELOG.md', 'scripts/changelog-legacy.json'].filter((p) => fs.existsSync(path.join(ROOT, p)));
  git(['add', '--', ...paths], { stdio: 'inherit' });
    commitWithMessage(`docs: add ${base} changelog entry\n`);
  }
}

function checkChangelogRange(branch) {
  try {
    git(['rev-parse', '--verify', `origin/${branch}`]);
  } catch {
    return;
  }
  run('node', ['scripts/check-changelog.mjs', '--range', `origin/${branch}..HEAD`]);
}

function buildTag(base) {
  const shortSha = git(['rev-parse', '--short=7', 'HEAD']);
  const ct = Number(git(['log', '-1', '--format=%ct', 'HEAD'])) * 1000;
  const date = new Date(ct).toISOString().slice(0, 10).replace(/-/g, '');
  return `v${base}-${date}.${shortSha}`;
}

function pushAndTag(base, branch, watch) {
  run('node', ['scripts/changelog.mjs', '--check', '--version', base]);
  const tag = buildTag(base);
  try {
    git(['rev-parse', '-q', '--verify', `refs/tags/${tag}`]);
    fail(`本地 tag 已存在: ${tag}`);
  } catch (err) {
    if (String(err.message).includes('本地 tag 已存在')) throw err;
  }
  if (git(['ls-remote', '--tags', 'origin', `refs/tags/${tag}`])) {
    fail(`远端 tag 已存在: ${tag}`);
  }
  git(['tag', tag]);
  console.log(`[release] 已创建 tag ${tag}，开始推送分支与 tag（pre-push 门禁仅执行一次）...`);
  try {
    run('git', ['push', 'origin', branch, `refs/tags/${tag}`]);
  } catch (err) {
    console.error(`[release] 推送失败，本地 tag ${tag} 已保留；门禁修复后重跑 git push origin ${branch} refs/tags/${tag}`);
    throw err;
  }
  fs.rmSync(STATE_PATH, { force: true });
  console.log(`[release] 已推送 ${branch} 和 ${tag}。`);
  console.log(`[release] 跟踪构建：gh run list --workflow=Release --branch ${tag} --limit 1`);
  if (watch) {
    const deadline = Date.now() + 120000;
    let runId = '';
    while (Date.now() < deadline && !runId) {
      const out = execFileSync('gh', ['run', 'list', '--workflow=Release', '--branch', tag, '--limit', '1', '--json', 'databaseId'], { cwd: ROOT, encoding: 'utf8' });
      runId = String(JSON.parse(out || '[]')[0]?.databaseId || '');
      if (!runId) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 5000);
    }
    if (!runId) fail('未在 120 秒内找到该 tag 的 Release workflow run，请手动 gh run list --workflow=Release');
    run('gh', ['run', 'watch', runId, '--exit-status']);
  }
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log([
      '用法:',
      '  node scripts/release.mjs [X.Y.Z] [-m "type(scope): subject\\n\\nChangelog: 中文说明"] [--watch]',
      '  node scripts/release.mjs [X.Y.Z] --prepare   # 只生成 CHANGELOG.md，停下供人工/AI 润色',
      '  node scripts/release.mjs --resume            # 润色完成后提交 CHANGELOG、打 tag、推送',
      '  通用选项: --dry-run（只检查与预览，不写文件不推送） --branch <name>（默认 main）',
    ].join('\n'));
    return;
  }

  if (opts.resume) {
    if (!fs.existsSync(STATE_PATH) && !opts.version) fail('未找到 --prepare 状态文件，请显式指定基础版本号 X.Y.Z --resume');
    const state = fs.existsSync(STATE_PATH) ? JSON.parse(fs.readFileSync(STATE_PATH, 'utf8')) : {};
    const base = opts.version || state.base;
    const branch = opts.branch || state.branch || 'main';
    if (git(['rev-parse', '--abbrev-ref', 'HEAD']) !== branch) fail(`当前不在 ${branch} 分支`);
    git(['fetch', 'origin', '--tags']);
    const behind = Number(git(['rev-list', '--count', `HEAD..origin/${branch}`]));
    if (behind > 0) fail(`本地落后 origin/${branch} ${behind} 个提交，请先处理再发版`);
    checkChangelogRange(branch);
    run('node', ['scripts/changelog.mjs', '--check', '--version', base]);
    if (opts.dryRun) {
      console.log(`[release] dry-run 通过，将发布 ${base}，当前提交可生成 tag ${buildTag(base)}（提交日志后 hash 会变）`);
      return;
    }
    commitChangelogIfNeeded(base);
    pushAndTag(base, branch, opts.watch);
    return;
  }

  const branch = git(['rev-parse', '--abbrev-ref', 'HEAD']);
  if (branch !== opts.branch) fail(`当前分支为 ${branch}，发版需在 ${opts.branch}（或用 --branch 指定）`);
  git(['fetch', 'origin', '--tags']);
  const dirty = git(['status', '--porcelain']);
  if (dirty && opts.dryRun) {
    console.log(`[release] dry-run 提示：工作区有未提交改动，真实发版需先提交或加 -m`);
  } else if (dirty) {
    if (!opts.message) {
      fail('工作区有未提交改动。请先自行提交，或用 -m "type(scope): subject\\n\\nChangelog: 中文说明" 指定提交信息');
    }
    git(['add', '-A'], { stdio: 'inherit' });
    commitWithMessage(opts.message);
  }
  const behind = Number(git(['rev-list', '--count', `HEAD..origin/${branch}`]));
  if (behind > 0) fail(`本地落后 origin/${branch} ${behind} 个提交，请先 git pull --rebase 再发版`);
  checkChangelogRange(branch);

  const base = opts.version || nextBaseVersion();
  console.log(`[release] 基础版本: ${base}（未指定时取远端最新 vX.Y.Z 的 patch + 1）`);

  const genArgs = ['scripts/changelog.mjs', '--version', base];
  if (!opts.dryRun) genArgs.push('--write');
  run('node', genArgs);

  if (opts.dryRun) {
    console.log(`[release] dry-run 完成：将生成 ${base} 段落并推送分支 ${branch} 与 tag v${base}-<YYYYMMDD>.<shortsha>`);
    return;
  }

  if (opts.prepare) {
    fs.writeFileSync(STATE_PATH, JSON.stringify({ base, branch }, null, 2), 'utf8');
    console.log(`[release] CHANGELOG.md 已生成（尚未提交）。请通读润色 ## ${base} 段落后执行：node scripts/release.mjs --resume`);
    return;
  }

  commitChangelogIfNeeded(base);
  pushAndTag(base, branch, opts.watch);
}

try {
  main();
} catch (err) {
  fail(err instanceof Error ? err.message : String(err));
}
