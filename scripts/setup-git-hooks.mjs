#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import path from 'node:path';

try {
  const root = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
  execFileSync('git', ['config', '--local', 'core.hooksPath', '.githooks'], { cwd: root, stdio: 'inherit' });
  execFileSync('git', ['config', '--local', 'commit.template', path.join('.gitmessage.txt')], { cwd: root, stdio: 'inherit' });
  console.log('[hooks] 已为本仓库启用 .githooks（含 commit-msg 中文 Changelog 校验）与提交模板 .gitmessage.txt');
} catch (err) {
  console.warn(`[hooks] 跳过 Git 钩子配置（不在 Git 仓库或 Git 不可用）：${err instanceof Error ? err.message : String(err)}`);
}
