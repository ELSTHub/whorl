#!/usr/bin/env node
// Read-only inventory of fingerprint-related tokens in a Chromium kernel directory.
// Zero dependencies. Run with the bundled Node if system Node is unavailable.
//
//   node scripts/inspect-vendor-fingerprint.mjs <kernel-dir> [--json]
//   node scripts/inspect-vendor-fingerprint.mjs --selftest
//   node scripts/inspect-vendor-fingerprint.mjs --help

import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';

const HELP = `inspect-vendor-fingerprint.mjs - read-only fingerprint token inventory

Usage:
  node scripts/inspect-vendor-fingerprint.mjs <kernel-dir> [--json]
  node scripts/inspect-vendor-fingerprint.mjs --selftest
  node scripts/inspect-vendor-fingerprint.mjs --help

Scans *.dll and *.exe recursively, records printable ASCII token occurrences
(length >= 4, NUL-terminated or bounded by non-printable bytes), and reports:
  - file count / total bytes / top files
  - known fingerprint-ish tokens and their per-file counts
  - all tokens matching /^(fingerprint-|prism-|whorl-|PIX1$|AUD1$)/
Exit codes: 0 ok, 1 runtime error, 2 usage error.
`;

function parseArgs(argv) {
  const out = { json: false, selftest: false, dir: '' };
  for (const a of argv) {
    if (a === '--help' || a === '-h') { process.stdout.write(HELP); process.exit(0); }
    if (a === '--json') out.json = true;
    else if (a === '--selftest') out.selftest = true;
    else if (a.startsWith('-')) { process.stderr.write(`unknown option: ${a}\n`); process.exit(2); }
    else if (!out.dir) out.dir = a;
    else { process.stderr.write('too many positional arguments\n'); process.exit(2); }
  }
  return out;
}

const KNOWN = [
  'fingerprint', 'fingerprint-brand', 'fingerprint-brand-version',
  'fingerprint-platform', 'fingerprint-platform-version',
  'fingerprint-hardware-concurrency', 'fingerprint-memory',
  'fingerprint-screen-width', 'fingerprint-screen-height',
  'fingerprint-device-scale-factor', 'fingerprint-location', 'fingerprint-device',
  'fingerprint-gpu-vendor', 'fingerprint-gpu-renderer', 'fingerprint-timezone',
  'fingerprint-webrtc-ip', 'fingerprint-noise', 'fingerprint-storage-quota',
  'fingerprint-taskbar-height', 'fingerprint-max-touch-points', 'fingerprint-locale',
  'fingerprint-search-engine', 'fingerprint-windows-font-metrics',
  'fingerprint-portable-cookies', 'fingerprint-allow-3p-cookies',
  'disable-spoofing', 'disable-gpu-fingerprint', 'prism', 'prism-', 'whorl-',
  'FingerprintingClientRectsNoise', 'FingerprintingCanvasMeasureTextNoise',
  'FingerprintingCanvasImageDataNoise', 'PIX1', 'AUD1',
  'glPrismReadPixelsRobustANGLE', 'readFromAttachmentForPrism', 'ReadPixelsPrismIfEnabled',
];

function asciiTokens(buf) {
  // Returns Map<token, count> for printable ASCII runs of length >= 4.
  const m = new Map();
  let start = -1;
  for (let i = 0; i <= buf.length; i++) {
    const b = i < buf.length ? buf[i] : 0;
    const printable = b >= 0x20 && b <= 0x7e;
    if (printable) { if (start < 0) start = i; continue; }
    if (start >= 0) {
      if (i - start >= 4) {
        const t = buf.toString('latin1', start, i);
        m.set(t, (m.get(t) || 0) + 1);
      }
      start = -1;
    }
  }
  return m;
}

function scanDir(dir) {
  const files = [];
  const walk = (d) => {
    for (const ent of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, ent.name);
      if (ent.isDirectory()) walk(p);
      else if (ent.isFile() && /\.(dll|exe)$/i.test(ent.name)) {
        const st = fs.statSync(p);
        files.push({ rel: path.relative(dir, p).replaceAll('\\', '/'), bytes: st.size, full: p });
      }
    }
  };
  walk(dir);
  files.sort((a, b) => b.bytes - a.bytes);
  const tokens = {};
  for (const k of KNOWN) tokens[k] = {};
  const discovered = new Map();
  for (const f of files) {
    const buf = fs.readFileSync(f.full);
    const map = asciiTokens(buf);
    for (const [t, n] of map) {
      if (/^(fingerprint-|prism-|whorl-|PIX1$|AUD1$)/.test(t)) discovered.set(t, (discovered.get(t) || 0) + n);
      if (KNOWN.includes(t)) tokens[t][f.rel] = (tokens[t][f.rel] || 0) + n;
      // Prefix matches for tokens such as "prism-" that are stored as longer strings.
      for (const k of KNOWN) {
        if ((k === 'prism-' || k === 'whorl-') && t !== k && t.startsWith(k)) {
          tokens[k][f.rel] = (tokens[k][f.rel] || 0) + n;
        }
      }
    }
  }
  return { dir, files: files.map(({ rel, bytes }) => ({ rel, bytes })), totalBytes: files.reduce((a, f) => a + f.bytes, 0), tokens, discovered: [...discovered.entries()].sort((a, b) => b[1] - a[1]).map(([token, count]) => ({ token, count })) };
}

function printHuman(r) {
  const top = r.files.slice(0, 12);
  process.stdout.write(`dir: ${r.dir}\nPE files: ${r.files.length}\nbytes: ${r.totalBytes} (${(r.totalBytes / 1048576).toFixed(2)} MiB)\n\nTop PE files:\n`);
  for (const f of top) process.stdout.write(`  ${String(f.bytes).padStart(12)}  ${f.rel}\n`);
  process.stdout.write('\nToken presence (files: counts):\n');
  for (const k of KNOWN) {
    const entries = Object.entries(r.tokens[k]);
    if (!entries.length) continue;
    const sum = entries.reduce((a, [, n]) => a + n, 0);
    process.stdout.write(`  ${k.padEnd(38)} occurrences=${String(sum).padEnd(4)} files=${entries.map(([f, n]) => `${path.basename(f)}:${n}`).join(', ')}\n`);
  }
  process.stdout.write('\nDiscovered fingerprint-/prism-/whorl-/PIX1/AUD1 tokens:\n');
  if (!r.discovered.length) process.stdout.write('  (none)\n');
  for (const d of r.discovered) process.stdout.write(`  ${String(d.count).padStart(5)}  ${d.token}\n`);
}

function selftest() {
  const buf = Buffer.from('xx\0fingerprint-brand\0prism-foo-v1\0PIX1\0ab\0fingerprint-brand\0', 'latin1');
  const m = asciiTokens(buf);
  if (m.get('fingerprint-brand') !== 2) throw new Error('token count selftest failed');
  if (m.get('prism-foo-v1') !== 1 || m.get('PIX1') !== 1) throw new Error('token extraction selftest failed');
  if (m.has('ab')) throw new Error('short token selftest failed');
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'whorl-vendor-scan-'));
  try {
    fs.writeFileSync(path.join(tmp, 'a.dll'), buf);
    fs.writeFileSync(path.join(tmp, 'b.txt'), 'fingerprint-brand\0');
    const r = scanDir(tmp);
    if (r.files.length !== 1 || r.files[0].rel !== 'a.dll') throw new Error('extension filter selftest failed');
    if (r.tokens['fingerprint-brand']['a.dll'] !== 2) throw new Error('inventory selftest failed');
    if (!r.discovered.some((d) => d.token === 'prism-foo-v1')) throw new Error('discovery selftest failed');
    process.stdout.write('inspect-vendor-fingerprint selftest: PASS\n');
  } finally { fs.rmSync(tmp, { recursive: true, force: true }); }
}

try {
  const args = parseArgs(process.argv.slice(2));
  if (args.selftest) { selftest(); process.exit(0); }
  if (!args.dir) { process.stderr.write('missing <kernel-dir>\n'); process.exit(2); }
  if (!fs.existsSync(args.dir) || !fs.statSync(args.dir).isDirectory()) { process.stderr.write(`not a directory: ${args.dir}\n`); process.exit(1); }
  const r = scanDir(args.dir);
  if (args.json) process.stdout.write(JSON.stringify(r, null, 2) + '\n');
  else printHuman(r);
} catch (e) {
  process.stderr.write(`inspect-vendor-fingerprint: ${e.message}\n`);
  process.exit(1);
}
