#!/usr/bin/env node
/**
 * Whorl 上游基准规则漂移检查（离线规则门禁外的每周情报任务）。
 *
 * 只通过普通 HTTPS GET 读取上游公开的结果 JSON 与方法说明页，提取非版权性的事实摘要
 * （期次、锁定时时间戳、测试项 ID / 分值 / dropped 状态、不可能值条目编号与文本哈希、
 * 关联评分权重与信用参数、官方同系 Chromium 自测分数与踩坑 ID）与仓库内基线比对。
 * 不复制原文长段落、不下载或执行任何上游脚本，对基线任何事实差异返回退出码 2。
 *
 * 用法：
 *   node scripts/verify-benchmark-upstream-drift.mjs
 *   node scripts/verify-benchmark-upstream-drift.mjs --update-baseline
 *   node scripts/verify-benchmark-upstream-drift.mjs --json <bench.json> --html <methodology.html>
 *   node scripts/verify-benchmark-upstream-drift.mjs --report-json <drift-report.json>
 *
 * 退出码：0 = 无漂移；2 = 规则/基线发生漂移；1 = 网络或解析失败。
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const BASELINE_PATH = path.join(REPO_ROOT, 'scripts/benchmark-upstream-baseline.json');
const DEFAULT_BENCH_URL = 'https://aliasmode.com/benchmarks/antidetect-benchmark-2026-12.json';
const METHOD_URL = 'https://aliasmode.com/benchmarks/antidetect-browsers/methodology/';

function resolveLatestBenchUrl(html) {
  const matches = [...html.matchAll(/href="([^"]*antidetect-benchmark-\d{4}-\d{2}\.json)"/g)].map((m) => m[1]);
  const abs = [...new Set(matches.map((u) => new URL(u, METHOD_URL).href))].sort();
  return abs.length ? abs[abs.length - 1] : DEFAULT_BENCH_URL;
}

function sha12(text) {
  return crypto.createHash('sha256').update(String(text), 'utf8').digest('hex').slice(0, 12);
}

async function fetchText(url, timeoutMs = 30000) {
  const ctrl = new AbortController();
  const t = setTimeout(() => ctrl.abort(), timeoutMs);
  try {
    const r = await fetch(url, {
      signal: ctrl.signal,
      headers: { 'User-Agent': 'whorl-benchmark-drift-check/1.0 (+weekly rule change monitor)' },
    });
    if (!r.ok) throw new Error(`${url} -> HTTP ${r.status}`);
    return await r.text();
  } finally {
    clearTimeout(t);
  }
}

function extractImpossibleItems(html) {
  const marker = html.indexOf('Impossible values:');
  if (marker < 0) throw new Error('方法页缺少 Impossible values 段落');
  const rows = [];
  const re = /<th scope="row"[^>]*>([0-9]+[a-z]?)<\/th><td[^>]*>([\s\S]*?)<\/td>/g;
  for (const m of html.slice(marker, marker + 20000).matchAll(re)) {
    const clean = m[2].replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim();
    rows.push({ no: m[1], textHash: sha12(clean) });
  }
  return rows;
}

function extractSectionScores(html) {
  // 抽取正文中出现的分值标题（如 "Linkable profiles: 20 points"），仅存标题哈希。
  const sections = [];
  const re = />([^<>]{2,60}?):\s*(\d+(?:\.\d+)?)\s*points<\/h2>/g;
  for (const m of html.matchAll(re)) {
    sections.push({ points: Number(m[2]), titleHash: sha12(m[1].trim()) });
  }
  return sections;
}

export function extractFacts(bench, methodHtml) {
  const m = bench.meta || {};
  const methodItems = Array.isArray(m.method?.items)
    ? m.method.items.map((it) => ({
        id: it.id,
        section: it.section,
        points: it.points,
        dropped: Boolean(it.dropped),
      }))
    : [];

  const ownRow = (bench.rows || []).find((r) =>
    String(r.engine_tested || '').toLowerCase().startsWith('aliasmode chromium')
  );
  const ownChromium = ownRow
    ? {
        row: ownRow.row,
        engine_tested: ownRow.engine_tested,
        linkability_score: ownRow.scores?.profiles_not_linkable_20 ?? null,
        linkability_possible: ownRow.possible?.profiles_not_linkable_20 ?? null,
        tells_score: ownRow.scores?.no_impossible_values_15 ?? null,
        impossible_value_ids: [...(ownRow.impossible_value_ids || [])].sort(),
        signal_classes: Object.fromEntries(
          Object.entries(ownRow.results?.signal_classes || {}).sort(([a], [b]) => a.localeCompare(b))
        ),
      }
    : null;

  return {
    edition: m.edition || null,
    method_locked: m.method_locked || null,
    stable_majors_at_freeze: m.stable_majors_at_freeze || null,
    tier_limits: m.tier_limits || null,
    linked_profiles_deduction: m.linked_profiles_deduction || null,
    section_max: m.section_max || null,
    dropped_check_ids: Object.keys(m.dropped_checks || {}).sort(),
    method_items: methodItems,
    linkability_weights_text_hash: sha12(JSON.stringify({
      items: methodItems.filter((x) => x.section === 'linkability'),
      section_max: m.section_max?.linkability,
    })),
    impossible_items: extractImpossibleItems(methodHtml),
    score_section_headings: extractSectionScores(methodHtml),
    official_own_chromium: ownChromium,
  };
}

export function diffFacts(baseline, current) {
  const changes = [];
  const keys = new Set([...Object.keys(baseline || {}), ...Object.keys(current || {})]);
  for (const k of keys) {
    const a = JSON.stringify(baseline?.[k] ?? null);
    const b = JSON.stringify(current?.[k] ?? null);
    if (a !== b) changes.push({ field: k, from: baseline?.[k] ?? null, to: current?.[k] ?? null });
  }
  return changes;
}

function formatReport(changes) {
  const lines = [];
  for (const c of changes) {
    if (c.field === 'method_items' || c.field === 'impossible_items') {
      const mapOld = new Map((c.from || []).map((x) => [x.id || x.no, x]));
      const mapNew = new Map((c.to || []).map((x) => [x.id || x.no, x]));
      for (const [id, v] of mapNew) {
        if (!mapOld.has(id)) lines.push(`- ${c.field}: 新增项 \`${id}\`（${JSON.stringify(v)}）`);
        else if (JSON.stringify(mapOld.get(id)) !== JSON.stringify(v)) {
          lines.push(`- ${c.field}: 变更 \`${id}\`（原 ${JSON.stringify(mapOld.get(id))} → 新 ${JSON.stringify(v)}）`);
        }
      }
      for (const id of mapOld.keys()) {
        if (!mapNew.has(id)) lines.push(`- ${c.field}: 移除项 \`${id}\``);
      }
    } else if (c.field === 'score_section_headings') {
      const nOld = new Map((c.from || []).map((x) => [x.titleHash, x]));
      const nNew = new Map((c.to || []).map((x) => [x.titleHash, x]));
      for (const [h, v] of nNew) {
        if (!nOld.has(h)) lines.push(`- score_section_headings: 新增/改写标题（分值 ${v.points}，hash ${h}）`);
      }
      for (const [h, v] of nOld) {
        if (!nNew.has(h)) lines.push(`- score_section_headings: 移除/改写标题（原分值 ${v.points}，hash ${h}）`);
      }
    } else {
      lines.push(`- \`${c.field}\`：原值 ${JSON.stringify(c.from)} → 新值 ${JSON.stringify(c.to)}`);
    }
  }
  return lines.join('\n');
}

function parseArgs(argv) {
  const opts = { jsonFile: '', htmlFile: '', update: false, reportJson: '', baseline: '' };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--json') opts.jsonFile = argv[++i] || '';
    else if (a === '--html') opts.htmlFile = argv[++i] || '';
    else if (a === '--update-baseline') opts.update = true;
    else if (a === '--report-json') opts.reportJson = argv[++i] || '';
    else if (a === '--baseline') opts.baseline = argv[++i] || '';
    else if (a === '--help' || a === '-h') {
      console.log('Usage: node scripts/verify-benchmark-upstream-drift.mjs [--json <bench.json>] [--html <methodology.html>] [--update-baseline] [--baseline <path>] [--report-json <out.json>]');
      process.exit(0);
    } else throw new Error(`未知参数: ${a}`);
  }
  return opts;
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const baselinePath = opts.baseline ? path.resolve(opts.baseline) : BASELINE_PATH;
  let benchRaw;
  let htmlRaw;
  let benchUrl = DEFAULT_BENCH_URL;
  try {
    htmlRaw = opts.htmlFile
      ? fs.readFileSync(path.resolve(opts.htmlFile), 'utf8')
      : await fetchText(METHOD_URL);
    benchUrl = resolveLatestBenchUrl(htmlRaw);
    benchRaw = opts.jsonFile
      ? fs.readFileSync(path.resolve(opts.jsonFile), 'utf8')
      : await fetchText(benchUrl);
  } catch (e) {
    console.error(`[upstream-drift] 拉取失败: ${e.message}`);
    process.exit(1);
  }

  let bench;
  let facts;
  try {
    bench = JSON.parse(benchRaw);
    facts = extractFacts(bench, htmlRaw);
  } catch (e) {
    console.error(`[upstream-drift] 解析失败: ${e.message}`);
    process.exit(1);
  }

  if (opts.update) {
    const doc = {
      sources: { benchmarkJson: benchUrl, methodologyHtml: METHOD_URL },
      facts,
    };
    fs.writeFileSync(baselinePath, JSON.stringify(doc, null, 2) + '\n', 'utf8');
    console.log(`[upstream-drift] 已更新基线: ${path.relative(REPO_ROOT, baselinePath)}（edition=${facts.edition}）`);
    process.exit(0);
  }

  if (!fs.existsSync(baselinePath)) {
    console.error(`[upstream-drift] 缺少基线文件: ${baselinePath}（先运行 --update-baseline）`);
    process.exit(1);
  }
  const baseline = JSON.parse(fs.readFileSync(baselinePath, 'utf8'));
  const changes = diffFacts(baseline.facts, facts);
  if (opts.reportJson) {
    fs.mkdirSync(path.dirname(path.resolve(opts.reportJson)), { recursive: true });
    fs.writeFileSync(path.resolve(opts.reportJson), JSON.stringify({
      edition: facts.edition,
      drift: changes.length > 0,
      changes,
      markdown: formatReport(changes),
      sources: { benchmarkJson: benchUrl, methodologyHtml: METHOD_URL },
    }, null, 2), 'utf8');
  }

  if (changes.length === 0) {
    console.log(`[upstream-drift] 无漂移：edition=${facts.edition} method_locked=${facts.method_locked}`);
    process.exit(0);
  }

  console.log(`[upstream-drift] 检测到 ${changes.length} 组上游变更（edition=${facts.edition}）：`);
  console.log(formatReport(changes));
  process.exit(2);
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  main().catch((e) => { console.error(e); process.exit(1); });
}
