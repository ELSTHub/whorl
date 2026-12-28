export const TYPE_GROUPS = [
  { types: ['feat'], label: '新功能与改进' },
  { types: ['perf'], label: '性能优化' },
  { types: ['fix', 'security'], label: '问题修复' },
];

export const TYPE_LABELS = [...new Set(TYPE_GROUPS.flatMap((g) => g.types))].concat([
  'refactor',
  'docs',
  'chore',
  'ci',
  'test',
  'style',
  'build',
]);

const SUBJECT_RE = new RegExp(`^(${TYPE_LABELS.join('|')})(\\([^)\\r\\n]+\\))?!?:\\s+(\\S.*)$`);
const SKIPPED_SUBJECT_RE = /^(Merge\b|Revert\b)/;
const CJK_RE = /[一-鿿]/;

export function groupLabelForType(type) {
  const hit = TYPE_GROUPS.find((g) => g.types.includes(type));
  return hit ? hit.label : '其他变更';
}

export function validateCommitMessage(rawMessage) {
  const message = String(rawMessage || '')
    .replace(/\r\n/g, '\n')
    .split('\n')
    .filter((line) => !line.startsWith('#'))
    .join('\n')
    .trim();
  const lines = message ? message.split('\n') : [''];
  const subject = lines[0].trim();
  const errors = [];
  const entries = [];

  if (SKIPPED_SUBJECT_RE.test(subject)) {
    return { subject, skipped: true, entries, errors };
  }

  const m = subject.match(SUBJECT_RE);
  if (!m) {
    errors.push(
      `标题不符合 Conventional Commits：「${subject || '(空)'}」` +
        `，应以 feat / fix / perf / security 等类型加 ": " 开头（英文）。`
    );
    return { subject, skipped: false, entries, errors };
  }

  const type = m[1];
  const required = type === 'feat' || type === 'fix' || type === 'perf' || type === 'security';

  for (const line of lines.slice(1)) {
    if (!/^Changelog\s*:/.test(line)) continue;
    const text = line.replace(/^Changelog\s*:/, '').trim();
    if (text.length < 8 || text.length > 80) {
      errors.push(`Changelog 条目长度须为 8～80 字，当前 ${text.length} 字：「${text}」`);
    }
    if (!CJK_RE.test(text)) {
      errors.push(`Changelog 条目须包含中文说明，不能写英文标题：「${text}」`);
    }
    if (/[.。]$/.test(text)) {
      errors.push(`Changelog 条目末尾不要加句号（脚本统一排版）：「${text}」`);
    }
    entries.push({ type, text });
  }

  if (required && entries.length === 0) {
    errors.push(`类型 ${type} 面向用户，必须在正文写一行或多行 "Changelog: 中文说明（8～80字，末尾不加句号）"`);
  }
  if (entries.length > 5) {
    errors.push(`单次提交最多写 5 条 Changelog，当前 ${entries.length} 条`);
  }

  return { subject, type, skipped: false, entries, errors };
}
