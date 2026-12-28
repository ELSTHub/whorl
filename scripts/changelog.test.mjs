import test from 'node:test';
import assert from 'node:assert/strict';
import { validateCommitMessage } from './changelog-rules.mjs';
import { formatSection, upsertSection } from './changelog.mjs';

test('accepts English conventional subject with Chinese Changelog lines', () => {
  const r = validateCommitMessage(
    'fix(window): bind proxy atomically on window creation\r\n\r\nChangelog: 修复创建窗口失败遗留孤立代理记录的问题\r\n# comment ignored'
  );
  assert.deepEqual(r.errors, []);
  assert.deepEqual(r.entries, [{ type: 'fix', text: '修复创建窗口失败遗留孤立代理记录的问题' }]);
});

test('enforces Chinese Changelog for user-facing types only', () => {
  assert.equal(validateCommitMessage('feat: add new thing').errors.length, 1);
  assert.ok(validateCommitMessage('fix: x\n\nChangelog: fix bug in proxy binding').errors.some((e) => e.includes('中文')));
  assert.equal(validateCommitMessage('fix: x\n\nChangelog: 短').errors.length, 1);
  assert.equal(validateCommitMessage('fix: x\n\nChangelog: 修复窗口代理重复创建的问题。').errors.length, 1);
  assert.deepEqual(validateCommitMessage('chore: bump deps').errors, []);
  assert.equal(validateCommitMessage('Merge branch main').skipped, true);
});

test('formats sections and replaces same version without touching other versions', () => {
  const { text, count } = formatSection('0.1.7-test.1', '2026-12-28', {
    新功能与改进: [{ text: '支持新功能甲', sha: 'abc1234' }],
    问题修复: [{ text: '修复窗口乙问题', sha: 'def5678' }],
  });
  assert.equal(count, 2);
  const old = '# 更新日志\n\n## 0.1.7-test.1\n\n### 旧\n\n- old\n\n## 0.1.6\n\n- keep\n';
  const next = upsertSection(old, '0.1.7-test.1', text);
  assert.ok(next.includes('- 支持新功能甲（`abc1234`）'));
  assert.ok(!next.includes('- old'));
  assert.ok(next.includes('## 0.1.6\n\n- keep'));
});
