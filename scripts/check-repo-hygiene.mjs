#!/usr/bin/env node
/**
 * Open-source repository hygiene, secret-leak & static contract gate.
 *
 * Modes:
 *   node scripts/check-repo-hygiene.mjs           # Full tracked repo check (CI / manual)
 *   node scripts/check-repo-hygiene.mjs --staged  # Fast pre-commit check on staged files
 *
 * Zero third-party dependencies. Checks:
 *   1. LICENSE and manifest license alignment (AGPL-3.0-only, no UNLICENSED).
 *   2. Forbidden paths, binaries, runtime/store/key files, and oversized blobs (> 2 MiB).
 *   3. Secret/credential/private-key/API-key/personal-path/non-RFC-5737-IP scanning.
 *   4. Static JS/MJS syntax check (`node --check`).
 */

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '..');
const STAGED_ONLY = process.argv.includes('--staged');
const SELF_REL = 'scripts/check-repo-hygiene.mjs';
const MAX_TRACKED_FILE_BYTES = 2 * 1024 * 1024; // 2 MiB

const failures = [];
let passed = 0;

function pass(label) {
  passed += 1;
  console.log(`  ok   ${label}`);
}

function fail(label, detail) {
  failures.push({ label, detail });
  console.error(`  FAIL ${label}: ${detail}`);
}

function readUtf8(rel) {
  return fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');
}

function gitRun(args) {
  return execFileSync('git', args, {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    windowsHide: true,
    maxBuffer: 32 * 1024 * 1024,
  });
}

function listTargetFiles() {
  if (STAGED_ONLY) {
    const out = gitRun(['diff', '--cached', '--name-only', '--diff-filter=ACMR']);
    return out.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  }
  const out = gitRun(['ls-files']);
  return out.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
}

function readTargetBuffer(rel) {
  if (STAGED_ONLY) {
    return execFileSync('git', ['show', `:${rel}`], {
      cwd: REPO_ROOT,
      windowsHide: true,
      maxBuffer: 32 * 1024 * 1024,
    });
  }
  return fs.readFileSync(path.join(REPO_ROOT, rel));
}

// Explicit allowlist for documented localhost TLS test fixtures only.
const ALLOWED_FIXTURE_FILES = new Set([
  'app/core-rs/crates/whorl-mail/tests/fixtures/cert.pem',
  'app/core-rs/crates/whorl-mail/tests/fixtures/key.pem',
  'app/core-rs/crates/whorl-mail/tests/fixtures/cert.der',
  'app/core-rs/crates/whorl-mail/tests/fixtures/key.der',
]);

// 1. License alignment (always verified)
try {
  const lic = readUtf8('LICENSE');
  if (/AGPL-3\.0|GNU AFFERO GENERAL PUBLIC LICENSE/i.test(lic)) {
    pass('LICENSE file present (AGPL-3.0)');
  } else {
    fail('LICENSE file', 'missing AGPL-3.0 identifier/header');
  }
} catch (e) {
  fail('LICENSE file', `cannot read LICENSE: ${e.message}`);
}

try {
  const cargo = readUtf8('app/core-rs/Cargo.toml');
  if (/license\s*=\s*"AGPL-3\.0-only"/.test(cargo) && !/UNLICENSED/.test(cargo)) {
    pass('app/core-rs/Cargo.toml license is AGPL-3.0-only');
  } else {
    fail('app/core-rs/Cargo.toml license', 'expected license = "AGPL-3.0-only"');
  }
} catch (e) {
  fail('app/core-rs/Cargo.toml', e.message);
}

try {
  const cargoTauri = readUtf8('app/desktop-tauri/src-tauri/Cargo.toml');
  if (/license\s*=\s*"AGPL-3\.0-only"/.test(cargoTauri) && !/UNLICENSED/.test(cargoTauri)) {
    pass('app/desktop-tauri/src-tauri/Cargo.toml license is AGPL-3.0-only');
  } else {
    fail('app/desktop-tauri/src-tauri/Cargo.toml license', 'expected license = "AGPL-3.0-only"');
  }
} catch (e) {
  fail('app/desktop-tauri/src-tauri/Cargo.toml', e.message);
}

try {
  const pkg = JSON.parse(readUtf8('app/desktop/package.json'));
  if (pkg.license === 'AGPL-3.0-only') {
    pass('app/desktop/package.json license is AGPL-3.0-only');
  } else {
    fail('app/desktop/package.json license', `got ${JSON.stringify(pkg.license)}`);
  }
} catch (e) {
  fail('app/desktop/package.json', e.message);
}

// 2. Forbidden paths, binaries, sensitive filenames, and oversized files
const targets = listTargetFiles();

const FORBIDDEN_PATH_RES = [
  { name: 'dist-or-vendor-or-logs', re: /^(?:dist|vendor|data|data-[^/]+|profiles|logs|app\/evidence|\.tmp|artifacts)\//i },
  { name: 'build-or-deps', re: /(?:^|\/)(?:node_modules|target)\//i },
  { name: 'binary-artifact', re: /\.(?:exe|dll|so|dylib|pdb|7z|zip|tar|gz|asar)$/i },
  {
    name: 'sensitive-runtime-or-key-file',
    re: /(?:^|\/)(?:main-store\.json.*|main-store\.key.*|runtime\.json.*|apikey[^/]*\.txt|key\.txt|\.env(?:\.[^/]+)?)$/i,
  },
  { name: 'key-or-cert-material', re: /\.(?:dpapi|key|pem|p12|pfx|jks|kdbx)$/i },
];

const forbiddenHits = [];
const oversizedHits = [];
for (const rel of targets) {
  if (ALLOWED_FIXTURE_FILES.has(rel)) continue;
  for (const rule of FORBIDDEN_PATH_RES) {
    if (rule.re.test(rel)) {
      forbiddenHits.push(`${rel} (${rule.name})`);
      break;
    }
  }
  try {
    const buf = readTargetBuffer(rel);
    if (buf.length > MAX_TRACKED_FILE_BYTES) {
      oversizedHits.push(`${rel} (${(buf.length / (1024 * 1024)).toFixed(2)} MiB > 2 MiB)`);
    }
  } catch {
    // deleted or unreadable
  }
}

if (forbiddenHits.length === 0) {
  pass(`no forbidden binaries, runtime stores, or key files (${STAGED_ONLY ? 'staged' : 'tracked'}: ${targets.length})`);
} else {
  fail('forbidden files', forbiddenHits.slice(0, 15).join('; '));
}

if (oversizedHits.length === 0) {
  pass('no oversized files (> 2 MiB)');
} else {
  fail('oversized files', oversizedHits.slice(0, 10).join('; '));
}

// 3. Content scan: universal secrets (all text files) + personal paths/IPs (active code/docs)
const UNIVERSAL_SECRET_PATTERNS = [
  { name: 'private-key-header', re: /-----BEGIN (?:RSA |EC |OPENSSH |DSA |PGP )?PRIVATE KEY-----/ },
  { name: 'github-token', re: /\b(?:ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|gho_[A-Za-z0-9]{20,})\b/ },
  { name: 'aws-access-key', re: /\bAKIA[0-9A-Z]{16}\b/ },
  { name: 'google-api-key', re: /\bAIza[0-9A-Za-z_-]{35}\b/ },
  { name: 'slack-token', re: /\bxox[baprs]-[A-Za-z0-9-]{10,}\b/ },
  { name: 'openai-or-stripe-secret', re: /\b(?:sk-(?:proj-|live-|test-)?[A-Za-z0-9]{20,})\b/ },
  { name: 'whorl-api-key', re: /\b(?:whorl|whorl)_[0-9a-f]{24,}\b/i },
];

// Credentialed proxy URLs pointing at non-local / non-RFC-5737 / non-example hosts
const PROXY_CRED_URL_RE = /\b(?:https?|socks[45]h?):\/\/([^\s:@/'"`]+):([^\s@/'"`]+)@([a-zA-Z0-9.-]+):\d+/g;
const DUMMY_CREDS = new Set([
  'u:p',
  'u:***',
  'user:pass',
  'user:password',
  'username:password',
  'foo:bar',
  'a:b',
]);
const DUMMY_TEST_IPS = new Set(['1.2.3.4', '5.6.7.8', '9.9.9.9']);

function isSafeDocHost(host, user, pass) {
  const h = host.toLowerCase();
  if (/^\*+$/.test(pass) || /^(?:redacted|<[^>]+>)$/i.test(pass)) return true;
  if (!h.includes('.')) return true; // single-label placeholder like "host", "localhost", "proxy"
  if (h === '127.0.0.1' || h === '0.0.0.0') return true;
  if (
    h === 'example.com' ||
    h.endsWith('.example.com') ||
    h.endsWith('.example') ||
    h.endsWith('.local') ||
    h.endsWith('.test') ||
    h.endsWith('.invalid')
  ) {
    return true;
  }
  if (/^(?:192\.0\.2|198\.51\.100|203\.0\.113)\.\d+$/.test(h)) return true; // RFC 5737
  if (/^10\.\d+\.\d+\.\d+$/.test(h)) return true; // RFC 1918
  if (/^192\.168\.\d+\.\d+$/.test(h)) return true; // RFC 1918
  if (/^172\.(?:1[6-9]|2\d|3[01])\.\d+\.\d+$/.test(h)) return true; // RFC 1918
  if (DUMMY_TEST_IPS.has(h) && DUMMY_CREDS.has(`${user.toLowerCase()}:${pass.toLowerCase()}`)) {
    return true;
  }
  return false;
}

const SAFE_PLACEHOLDER_USERS = new Set([
  'u',
  'fixture',
  'user',
  'username',
  'yourname',
  'alice',
  'bob',
  'test',
  'demo',
  'example',
  'runner',
  'public',
  'default',
  'actions',
]);
const USER_HOME_RE = /(?:C:\\Users\\|\/Users\/|\/home\/)([A-Za-z0-9._-]+)(?:\\|\/)/gi;

const ACTIVE_SCAN_PREFIXES = [
  'app/ui/assets/',
  'app/desktop/src/',
  'app/desktop-tauri/src-tauri/src/',
  'app/core-rs/crates/',
  'docs/',
  'native/',
  'scripts/',
];
const ACTIVE_SCAN_FILES = new Set([
  'README.md',
  'START-HERE.md',
  'CONTRIBUTING.md',
  'docs/ROADMAP.md',
  'native/README.md',
  'app/ui/README.md',
  'app/desktop/README.md',
  'app/desktop-tauri/README.md',
]);

const ACTIVE_LEAK_PATTERNS = [
  { name: 'personal-windows-repo-path', re: /F:\\(?:Projects|Reverse)\\/i },
  { name: 'legacy-dev-server-path', re: /\/data\/dsh\//i },
  {
    name: 'legacy-non-rfc5737-proxy-ip',
    re: /\b(?:45\.61\.184\.\d+|88\.198\.34\.117|51\.89\.142\.9|133\.18\.77\.204|128\.199\.188\.43|177\.54\.144\.61)\b/,
  },
];
// Binary golden fixture test (asserts against 443-byte testdata/launcher/cmdline_su_collapsed.bin)
const LEGACY_DEV_PATH_EXEMPT = new Set(['app/core-rs/crates/whorl-launcher/src/cmdline.rs']);

const secretHits = [];
const activeLeakHits = [];

for (const rel of targets) {
  if (rel === SELF_REL || ALLOWED_FIXTURE_FILES.has(rel)) continue;
  if (/\.(?:der|bin|png|jpg|jpeg|webp|ico|icns|svg|woff2?)$/i.test(rel)) continue;
  if (rel.includes('/testdata/')) continue;

  let buf;
  try {
    buf = readTargetBuffer(rel);
  } catch {
    continue;
  }
  // Skip binary buffers (NUL byte in first 8 KiB)
  if (buf.subarray(0, 8192).includes(0)) continue;
  const text = buf.toString('utf8');
  const lines = text.split(/\r?\n/);

  const isActive =
    STAGED_ONLY ||
    ACTIVE_SCAN_FILES.has(rel) ||
    ACTIVE_SCAN_PREFIXES.some((p) => rel.startsWith(p));

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    for (const pat of UNIVERSAL_SECRET_PATTERNS) {
      if (pat.re.test(line)) {
        secretHits.push(`${rel}:${i + 1} (${pat.name})`);
      }
    }
    if (isActive) {
      for (const pat of ACTIVE_LEAK_PATTERNS) {
        if (pat.name === 'legacy-dev-server-path' && LEGACY_DEV_PATH_EXEMPT.has(rel)) continue;
        if (pat.re.test(line)) {
          activeLeakHits.push(`${rel}:${i + 1} (${pat.name})`);
        }
      }
      USER_HOME_RE.lastIndex = 0;
      let uh;
      while ((uh = USER_HOME_RE.exec(line)) !== null) {
        if (!SAFE_PLACEHOLDER_USERS.has(uh[1].toLowerCase())) {
          activeLeakHits.push(`${rel}:${i + 1} (personal-user-home user=${uh[1]})`);
        }
      }
      PROXY_CRED_URL_RE.lastIndex = 0;
      let m;
      while ((m = PROXY_CRED_URL_RE.exec(line)) !== null) {
        if (!isSafeDocHost(m[3], m[1], m[2])) {
          activeLeakHits.push(`${rel}:${i + 1} (credentialed-proxy-url host=${m[3]})`);
        }
      }
    }
  }
}

if (secretHits.length === 0) {
  pass('no secrets, private keys, or real API keys detected');
} else {
  fail('secret leak detected', secretHits.slice(0, 15).join('; '));
}

if (activeLeakHits.length === 0) {
  pass('no leaked personal paths or non-RFC-5737 proxy credentials in active code/docs');
} else {
  fail('leaked paths/IPs', activeLeakHits.slice(0, 15).join('; '));
}

// 4. Static syntax check (`node --check`) on JS/MJS files
const jsTargets = targets.filter((f) => {
  if (!/\.(?:js|mjs|cjs)$/i.test(f)) return false;
  return (
    f.startsWith('app/ui/assets/') ||
    f.startsWith('app/desktop/src/') ||
    f.startsWith('app/desktop-tauri/') ||
    f.startsWith('native/') ||
    f.startsWith('scripts/')
  );
});

const syntaxErrors = [];
for (const rel of jsTargets) {
  try {
    execFileSync(process.execPath, ['--check', path.join(REPO_ROOT, rel)], {
      cwd: REPO_ROOT,
      stdio: 'pipe',
      windowsHide: true,
    });
  } catch (e) {
    const stderr = (e.stderr && e.stderr.toString('utf8').trim()) || e.message;
    syntaxErrors.push(`${rel}: ${stderr.split(/\r?\n/)[0]}`);
  }
}
if (syntaxErrors.length === 0) {
  pass(`JS/MJS syntax check OK (${jsTargets.length} files)`);
} else {
  fail('JS/MJS syntax check', syntaxErrors.join('; '));
}

console.log(`\n${passed} passed, ${failures.length} failed`);
if (failures.length > 0) process.exit(1);
