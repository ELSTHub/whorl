#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { TYPE_GROUPS, groupLabelForType, validateCommitMessage } from './changelog-rules.mjs';

const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')), '..');
const CHANGELOG_PATH = path.join(ROOT, 'CHANGELOG.md');
const LEGACY_PATH = path.join(ROOT, 'scripts', 'changelog-legacy.json');

function git(args) {
  return execFileSync('git', args, { cwd: ROOT, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 });
}

export function formatSection(version, dateText, entriesByLabel) {
  const lines = [`## ${version} (${dateText})`, ''];
  let count = 0;
  for (const group of TYPE_GROUPS) {
    const items = entriesByLabel[group.label] || [];
    if (!items.length) continue;
    lines.push(`### ${group.label}`, '');
    for (const item of items) {
      lines.push(`- ${item.text}${item.sha ? `（\`${item.sha}\`）` : ''}`);
      count += 1;
    }
    lines.push('');
  }
  const others = entriesByLabel['其他变更'] || [];
  if (others.length) {
    lines.push('### 其他变更', '');
    for (const item of others) lines.push(`- ${item.text}${item.sha ? `（\`${item.sha}\`）` : ''}`);
    lines.push('');
  }
  return { text: lines.join('\n').replace(/\n+$/, '\n'), count };
}

export function upsertSection(content, version, sectionText) {
  const normalized = String(content || '').replace(/\r\n/g, '\n');
  const body = normalized.replace(/^\s*#\s*更新日志\s*\n*/, '').replace(/^\n+/, '');
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const sectionRe = new RegExp(`^##\\s+${escaped}(?:\\s|\\(|$)[\\s\\S]*?(?=^##\\s+|(?![\\s\\S]))`, 'm');
  const nextBody = sectionRe.test(body) ? body.replace(sectionRe, sectionText.trim() + '\n\n') : `${sectionText.trim()}\n\n${body}`;
  return `# 更新日志\n\n${nextBody.replace(/\n{3,}/g, '\n\n')}`;
}

export function sectionBody(content, version) {
  const normalized = String(content || '').replace(/\r\n/g, '\n');
  const versionKey = version.split('-')[0];
  const escaped = versionKey.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const m = normalized.match(new RegExp(`^##\\s+${escaped}(?:\\s|$)[^\\n]*\\n([\\s\\S]*?)(?=^##\\s+|(?![\\s\\S]))`, 'm'));
  return m ? m[1].trim() : '';
}

function main() {
  const args = process.argv.slice(2);
  const getOpt = (name) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : undefined;
  };
  const to = getOpt('--to') || 'HEAD';
  const versionArg = getOpt('--version') || '';
  const write = args.includes('--write');
  const check = args.includes('--check');
  const allowIncomplete = args.includes('--allow-incomplete');

  if (check) {
    if (!versionArg) {
      console.error('--check 需要 --version <tag>');
      process.exit(2);
    }
    const version = versionArg.replace(/^v/, '');
    const body = sectionBody(fs.existsSync(CHANGELOG_PATH) ? fs.readFileSync(CHANGELOG_PATH, 'utf8') : '', version);
    if (!body || !/^-\s+\S/m.test(body)) {
      console.error(`[changelog] CHANGELOG.md 缺少 ${version} 的非空条目，请先运行 node scripts/changelog.mjs --version ${versionArg} --write`);
      process.exit(1);
    }
    console.log(`[changelog] CHANGELOG.md 已包含 ${version} 的更新内容。`);
    return;
  }

  let from = getOpt('--from');
  if (!from) {
    const tags = git(['tag', '--merged', to, '--sort=-creatordate']).split('\n').map((s) => s.trim()).filter((t) => /^v\d+\.\d+\.\d+/.test(t));
    from = tags[0] || '';
  }

  const baseTag = versionArg
    ? versionArg.replace(/^v/, '').split('-')[0]
    : (() => {
        const tags = git(['tag', '--sort=-version:refname']).split('\n').map((s) => s.trim()).filter((t) => /^v\d+\.\d+\.\d+$/.test(t));
        const parts = (tags[0] || 'v0.1.0').slice(1).split('.').map(Number);
        parts[2] += 1;
        return parts.join('.');
      })();
  const version = versionArg
    ? versionArg.replace(/^v/, '')
    : `${baseTag}-${new Date().toISOString().slice(0, 10).replace(/-/g, '')}.${git(['rev-parse', '--short=7', to]).trim()}`;
  const ts = Number(git(['log', '-1', '--format=%ct', to]).trim()) * 1000;
  const d = new Date(ts);
  const pad = (n) => String(n).padStart(2, '0');
  const dateText = `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;

  const range = from ? `${from}..${to}` : to;
  const raw = git(['log', '--no-merges', '--reverse', '--format=%H%x00%B%x1e', range]);
  const legacy = fs.existsSync(LEGACY_PATH) ? JSON.parse(fs.readFileSync(LEGACY_PATH, 'utf8')) : {};
  const seen = new Set();
  const entriesByLabel = {};
  let warnings = 0;

  for (const record of raw.split('\x1e')) {
    const rec = record.trim();
    if (!rec) continue;
    const nul = rec.indexOf('\x00');
    const sha = rec.slice(0, nul).trim();
    const body = rec.slice(nul + 1);
    const result = validateCommitMessage(body);
    let entries = result.entries;
    if (entries.length === 0 && legacy[sha]) {
      const mapped = legacy[sha];
      entries = Object.entries(mapped).flatMap(([type, texts]) => texts.map((text) => ({ type, text })));
    }
    for (const entry of entries) {
      const label = groupLabelForType(entry.type);
      if (seen.has(`${label}\0${entry.text}`)) continue;
      seen.add(`${label}\0${entry.text}`);
      (entriesByLabel[label] ||= []).push({ text: entry.text, sha: sha.slice(0, 7) });
    }
    if (entries.length === 0 && !result.skipped && ['feat', 'fix', 'perf', 'security'].includes(result.type)) {
      warnings += 1;
      console.warn(`[changelog] 警告: ${sha.slice(0, 7)} (${result.subject}) 缺少中文 Changelog，未纳入生成内容`);
    }
  }

  const { text, count } = formatSection(version, dateText, entriesByLabel);
  if (count === 0) {
    console.error(`[changelog] 区间 ${range} 没有可写入的中文 Changelog 条目`);
    process.exit(1);
  }

  if (write) {
    const current = fs.existsSync(CHANGELOG_PATH) ? fs.readFileSync(CHANGELOG_PATH, 'utf8') : '';
    fs.writeFileSync(CHANGELOG_PATH, upsertSection(current, version, text), 'utf8');
    console.log(`[changelog] 已写入 CHANGELOG.md：${version}（${count} 条，区间 ${range}）`);
  } else {
    process.stdout.write(text);
  }

  if (warnings > 0 && !allowIncomplete) {
    console.error(`[changelog] 有 ${warnings} 个提交缺少中文 Changelog。补齐提交说明，或在 scripts/changelog-legacy.json 补充映射，或显式加 --allow-incomplete。`);
    process.exit(1);
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1'))) {
  main();
}
