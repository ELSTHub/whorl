#!/usr/bin/env node
import fs from 'node:fs';
import { execFileSync } from 'node:child_process';
import { validateCommitMessage } from './changelog-rules.mjs';

const EXAMPLE = [
  '',
  '正确示例：',
  '  fix: bind proxy atomically on window creation',
  '',
  '  Changelog: 修复创建窗口失败时遗留孤立代理记录的问题',
].join('\n');

function git(args) {
  return execFileSync('git', args, { encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 });
}

function reportFailure(label, errors) {
  console.error(`[changelog] ${label} 校验未通过：`);
  for (const err of errors) console.error(`  - ${err}`);
}

function checkRange(range) {
  const raw = git(['log', '--no-merges', '--format=%H%x00%B%x00', range]);
  const parts = raw.split('\0');
  let failed = 0;
  let checked = 0;
  for (let i = 0; i + 1 < parts.length; i += 2) {
    const sha = parts[i].trim();
    const body = parts[i + 1];
    if (!sha || !body.trim()) continue;
    const result = validateCommitMessage(body);
    if (result.skipped) continue;
    checked += 1;
    if (result.errors.length) {
      failed += 1;
      reportFailure(`${sha.slice(0, 7)} ${result.subject}`, result.errors);
    }
  }
  return { checked, failed };
}

const args = process.argv.slice(2);

try {
  if (args[0] === '--file') {
    const file = args[1];
    if (!file) throw new Error('--file 需要文件路径');
    const message = fs.readFileSync(file, 'utf8');
    const result = validateCommitMessage(message);
    if (result.errors.length) {
      reportFailure(result.subject, result.errors);
      console.error(EXAMPLE);
      process.exit(1);
    }
    console.log('[changelog] 提交信息与中文 Changelog 校验通过。');
  } else if (args[0] === '--range') {
    const range = args[1];
    if (!range) throw new Error('--range 需要 <base>..<head>');
    const { checked, failed } = checkRange(range);
    if (failed > 0) {
      console.error(EXAMPLE);
      process.exit(1);
    }
    console.log(`[changelog] 区间 ${range} 共 ${checked} 个提交校验通过。`);
  } else if (args[0] === '--pr') {
    const baseSha = process.env.PR_BASE_SHA;
    const headSha = process.env.PR_HEAD_SHA;
    const prText = `${process.env.PR_TITLE || ''}\n\n${process.env.PR_BODY || ''}`;
    if (!baseSha || !headSha) throw new Error('--pr 需要 PR_BASE_SHA 与 PR_HEAD_SHA 环境变量');
    const { failed } = checkRange(`${baseSha}..${headSha}`);
    if (failed > 0) {
      const prResult = validateCommitMessage(prText);
      if (prResult.errors.length === 0 && (prResult.skipped || prResult.entries.length > 0)) {
        console.log('[changelog] 单个提交未带完整条目，但 PR 标题/正文包含合法 Changelog，可通过（squash 合并时请保留 PR 正文）。');
      } else {
        console.error(EXAMPLE);
        process.exit(1);
      }
    }
  } else {
    console.error('用法: node scripts/check-changelog.mjs --file <msgfile> | --range <base>..<head> | --pr');
    process.exit(2);
  }
} catch (err) {
  console.error(`[changelog] 执行失败: ${err instanceof Error ? err.message : String(err)}`);
  process.exit(1);
}
