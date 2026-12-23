#!/usr/bin/env node
/* tools/audit-tokens.mjs — 生成 screenshots/tokens.txt 的实测统计。
   纯 Node，无依赖：读 tokens.css 的 :root 变量表，再把组件层的 var() 展开成实际像素值，
   这样 computed 口径的「间距 / 圆角 / 字号 / 时长」才不会被 var() 引用漏统计。 */

import { readFileSync, writeFileSync, readdirSync, statSync } from 'node:fs';
import { join, extname } from 'node:path';

const ROOT = new URL('..', import.meta.url).pathname;
const files = [];
function walk(dir) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    const st = statSync(p);
    if (st.isDirectory()) {
      if (['screenshots', 'node_modules', 'tools'].includes(name)) continue;
      walk(p);
    } else if (['.css', '.js', '.html'].includes(extname(name))) {
      files.push(p);
    }
  }
}
walk(ROOT);

const src = files.map((f) => ({ f, text: readFileSync(f, 'utf8') }));

/* ── 1. 变量表 ── */
const vars = new Map();
for (const { text } of src) {
  for (const m of text.matchAll(/--([a-z0-9-]+)\s*:\s*([^;}]+)[;}]/gi)) {
    if (!vars.has(m[1])) vars.set(m[1], m[2].trim());
  }
}
const expand = (v, depth = 0) => {
  if (depth > 6) return v;
  return v.replace(/var\(--([a-z0-9-]+)\)/g, (_, n) => (vars.has(n) ? expand(vars.get(n), depth + 1) : `var(--${n})`));
};

const push = (bucket, v) => {
  const e = expand(String(v)).trim();
  if (e) bucket.add(e);
};

const fontFamilies = new Set();
const fontSizes = new Set();
const colors = new Set();
const radii = new Set();
const shadows = new Set();
const spacings = new Set();
const durations = new Set();
const iconSizes = new Set();
const strokeWidths = new Set();

const cssOnly = src.filter((s) => s.f.endsWith('.css'));
const inline = src.filter((s) => !s.f.endsWith('.css'));

/* 只取声明态（: 后到 ; 或 } 前），避开 var() 引用本身 */
const DECL = /([a-z-]+)\s*:\s*([^;{}]+)[;}]/gi;

for (const { text } of cssOnly) {
  for (const m of text.matchAll(DECL)) {
    const prop = m[1].toLowerCase();
    const raw = m[2].trim();
    const val = expand(raw);

    if (prop === 'font-family') fontFamilies.add(raw.replace(/\s+/g, ' ').trim());
    if (prop === 'font-size') {
      const px = /([0-9.]+)px/.exec(val);
      if (px) fontSizes.add(Number(px[1]));
    }
    if (/^(margin|padding|gap|row-gap|column-gap)(-[a-z]+)?$/.test(prop)) {
      for (const n of val.matchAll(/(-?[0-9.]+)px/g)) spacings.add(Number(n[1]));
    }
    if (prop === 'border-radius') {
      const parts = val.match(/([0-9.]+)(px|%)/g) || [];
      parts.forEach((p) => radii.add(p.replace('%', '%')));
    }
    if (prop === 'box-shadow') for (const n of val.matchAll(/([0-9.]+)px/g)) shadows.add(Number(n[1]));
    if (prop === 'transition' || prop === 'transition-duration' || prop === 'animation' || prop === 'animation-duration') {
      for (const n of val.matchAll(/([0-9.]+)(ms|s)\b/g)) durations.add(n[1] + n[2]);
    }
  }
}
for (const { text } of src) {
  for (const m of text.matchAll(/#[0-9a-fA-F]{3,8}\b/g)) colors.add(m[0].toLowerCase());
  for (const m of text.matchAll(/stroke-width\s*=\s*"([^"]+)"/g)) strokeWidths.add(m[1]);
  for (const m of text.matchAll(/icon\(\s*'[a-z-]+'\s*,\s*([0-9]+)/g)) iconSizes.add(Number(m[1]));
}

/* HTML/JS 里的 inline style：只取 spacing 与 border-radius，禁止跨引号匹配 */
for (const { text } of inline) {
  for (const m of text.matchAll(/style="([^"]*)"/g)) {
    const decl = m[1];
    for (const d of decl.matchAll(/(^|;)\s*([a-z-]+)\s*:\s*([^;"]+)/g)) {
      const prop = d[2].toLowerCase();
      const val = expand(d[3].trim());
      if (/^(margin|padding|gap|row-gap|column-gap)(-[a-z]+)?$/.test(prop)) {
        for (const n of val.matchAll(/(-?[0-9.]+)px/g)) spacings.add(Number(n[1]));
      }
      if (prop === 'border-radius') {
        for (const r of val.matchAll(/([0-9.]+)(px|%)/g)) radii.add(r[0]);
      }
    }
  }
}

/* 开关类开关量单独统计 */
const css = src.filter((s) => s.f.endsWith('app.css')).map((s) => s.text).join('\n');
const count = (re) => (css.match(re) || []).length;

const lines = [];
const head = (t) => lines.push(`== ${t}`);
const list = (arr) => arr.forEach((v) => lines.push(`  ${v}`));

head('meta');
lines.push('  target: Whorl 0.1.0 环境管理器 · devtool 族');
lines.push('  viewport: 1440x900 / 390x844（整页）');
lines.push(`  generated: ${new Date().toISOString()}`);
lines.push('  method: 读 tokens.css 变量表 + 组件层 var() 展开，按 computed 口径统计');

head('fontFamilies');
list([...fontFamilies].sort());

head('fontSizes');
list([...fontSizes].sort((a, b) => a - b).map((v) => `${v}px`));
const fs2 = [...fontSizes].sort((a, b) => a - b);
const ratios = fs2.slice(1).map((v, i) => +(v / fs2[i]).toFixed(3));
lines.push(`  ratios: ${ratios.join(' / ')}`);
lines.push(`  min-ratio: ${Math.min(...ratios)}`);

head('colors');
list([...colors].sort());
lines.push(`  unique: ${colors.size}`);

head('radii');
list([...radii].sort());
lines.push(`  unique: ${radii.size}`);

head('shadows');
list([...shadows].sort((a, b) => a - b).map((v) => `${v}px`));
lines.push(`  tokens: ${(vars.get('shadow-sm') || '').trim()} | ${(vars.get('shadow-lg') || '').trim()}`);

head('spacing');
list([...spacings].sort((a, b) => a - b).map((v) => `${v}px`));
const offGrid = [...spacings].filter((v) => v % 4 !== 0 && v !== 2);
lines.push(`  off-grid(not %4 and not 2): ${offGrid.length ? offGrid.join(', ') : 'none'}`);

head('durations');
list([...durations].sort());
lines.push(`  unique: ${durations.size}`);

head('icons');
list([...iconSizes].sort((a, b) => a - b).map((v) => `${v}px`));
lines.push(`  stroke-width: ${[...strokeWidths].join(', ')}`);

head('states');
lines.push(`  hover: ${count(/:hover/g)}`);
lines.push(`  focus-visible: ${count(/focus-visible/g)}`);
lines.push(`  active: ${count(/:active/g)}`);
lines.push(`  disabled: ${count(/disabled/g)}`);
lines.push(`  loading: ${count(/sk--|btn__spinner|aria-busy/g)}`);
lines.push(`  empty: ${count(/\.empty/g)}`);
lines.push(`  error: ${count(/errorbox|field__err|input--err/g)}`);
lines.push(`  prefers-reduced-motion: ${count(/prefers-reduced-motion/g)}`);

head('violations');
const bad = [];
for (const { f, text } of src) {
  for (const re of [/lorem/i, /ipsum/i, /bg-clip-text/, /transition:\s*all/, /backdrop-blur/, /invert\(/]) {
    if (re.test(text)) bad.push(`${f.replace(ROOT, '')} :: ${re}`);
  }
}
list(bad.length ? bad : ['none']);

const out = join(ROOT, 'screenshots/tokens.txt');
writeFileSync(out, lines.join('\n') + '\n');
console.log(lines.join('\n'));
console.log('\nwrote', out);
