'use strict';
/**
 * Kernel self-check + version table (REPORT §7 #22/#23/#24, ENV §9).
 *
 * Placeholder by design: it reads a local version table from
 * <userData>/kernels.json, falling back to a bundled default. No network.
 */

const fs = require('node:fs');
const path = require('node:path');
const { binName, isExecutableFile, IS_WIN } = require('./platform');

// 供应商内核目录名按平台取：Windows 的上游资产解压目录是
// ungoogled-chromium_150.0.7871.186-1.1_windows_x64，主程序 chrome.exe。
const KERNEL_DIR_NAME = IS_WIN
  ? 'ungoogled-chromium_150.0.7871.186-1.1_windows_x64'
  : 'ungoogled-chromium-150.0.7871.186-1-x86_64_linux';

const DEFAULTS = {
  channel: 'stable',
  // highest kernel a profile may sit on; downgrading below `min` is blocked
  minimum: '150.0.7871.186',
  minimumMajor: 150,
  kernels: [
    {
      id: KERNEL_DIR_NAME,
      version: '150.0.7871.186',
      channel: 'stable',
      arch: 'x86_64',
      source: 'vendor',
      sha256: null,
    },
  ],
  virtualTimeBudgetMs: 5000,
};

function readJsonSafe(p) {
  try {
    return JSON.parse(fs.readFileSync(p, 'utf8'));
  } catch {
    return null;
  }
}

/** Compare dotted versions numerically; returns -1/0/1. */
function cmpVersion(a, b) {
  const pa = String(a || '0').split('.').map((x) => parseInt(x, 10) || 0);
  const pb = String(b || '0').split('.').map((x) => parseInt(x, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const x = pa[i] || 0;
    const y = pb[i] || 0;
    if (x < y) return -1;
    if (x > y) return 1;
  }
  return 0;
}

class KernelCheck {
  constructor(opts = {}) {
    this.log = opts.log || (() => {});
    this.userDataDir = opts.userDataDir;
    this.vendorDir = opts.vendorDir;        // .../vendor/ungoogled-chromium-...
    this.binPath = opts.binPath;            // .../vendor/.../chrome
    this.appVersion = opts.appVersion || '0.0.0';
  }

  versionTablePath() {
    return path.join(this.userDataDir, 'kernels.json');
  }

  table() {
    const local = readJsonSafe(this.versionTablePath());
    if (local && Array.isArray(local.kernels)) return { ...DEFAULTS, ...local };
    return { ...DEFAULTS, source: 'bundled-defaults' };
  }

  /** Static info about the vendor kernel, no execution. */
  info() {
    const bin = this.binPath;
    let exists = false;
    let size = 0;
    try {
      const st = fs.statSync(bin);
      exists = st.isFile();
      size = st.size;
    } catch { /* missing */ }
    const dirExists = (() => { try { return fs.statSync(this.vendorDir).isDirectory(); } catch { return false; } })();
    const t = this.table();
    const found = (t.kernels || []).find((k) => path.basename(this.vendorDir || '') === k.id) || null;
    return {
      path: bin,
      dir: this.vendorDir,
      dirExists,
      exists,
      // win32: fs.statSync().mode has no exec bit (ACL model) -> isExecutableFile()
      // only requires isFile() there. POSIX keeps the `mode & 0o111` test.
      executable: exists && isExecutableFile(bin),
      sizeBytes: size,
      version: found ? found.version : (t.minimum || 'unknown'),
      tableVersion: found ? found.version : null,
      channel: found ? found.channel : t.channel,
      tableSource: t.source || this.versionTablePath(),
      belowMinimum: found ? cmpVersion(found.version, t.minimum) < 0 : null,
      downloadUrl: null,          // placeholder: kernel download is not wired up yet
      verified: null,             // placeholder: sha256 verification not implemented
      note: exists ? null : 'vendor kernel binary not found at the configured path',
    };
  }

  /** Self-check used at startup; never throws. */
  selfCheck() {
    const info = this.info();
    const problems = [];
    if (!info.dirExists) problems.push(`vendor dir missing: ${info.dir}`);
    if (!info.exists) problems.push(`kernel binary missing: ${info.path}`);
    else if (!info.executable) problems.push(`kernel binary not executable: ${info.path}`);
    if (info.belowMinimum) problems.push(`kernel ${info.version} is below the minimum ${this.table().minimum}`);
    const result = {
      ok: problems.length === 0,
      appVersion: this.appVersion,
      problems,
      info,
      kernels: this.table().kernels,
    };
    if (result.ok) this.log(`kernel: ok ${info.version} (${info.sizeBytes} bytes) at ${info.path}`);
    else this.log(`kernel: self-check failed -> ${problems.join('; ')}`);
    return result;
  }

  /** Guard for the UI's kernel-switch flow (REPORT #23: downgrade is blocked). */
  canSwitchTo(targetVersion) {
    const t = this.table();
    const known = (t.kernels || []).find((k) => k.version === targetVersion);
    if (!known) return { allowed: false, reason: `unknown kernel ${targetVersion}` };
    if (cmpVersion(targetVersion, t.minimum) < 0) {
      return { allowed: false, reason: `此窗口已使用 ${t.minimum} 及以上内核，只能使用 ${t.minimum} 及以上内核` };
    }
    return { allowed: true, kernel: known };
  }
}

/** Extract dotted numeric version from a directory name (e.g. `150.0.7871.186`). */
function extractVersion(name) {
  const m = /(\d+(?:\.\d+){1,3})/.exec(String(name || ''));
  return m ? m[1] : '0';
}

/**
 * Dynamically scan `<vendorRoot>` for kernel directories containing `chrome(.exe)`
 * and pick the highest version; falls back to `KERNEL_DIR_NAME` when empty.
 */
function discoverVendorKernel(vendorRoot) {
  const exeName = binName('chrome');
  let best = null;
  try {
    const entries = fs.readdirSync(vendorRoot, { withFileTypes: true });
    for (const ent of entries) {
      if (!ent.isDirectory()) continue;
      const dir = path.join(vendorRoot, ent.name);
      const bin = path.join(dir, exeName);
      try {
        if (!fs.statSync(bin).isFile()) continue;
      } catch {
        continue;
      }
      const ver = extractVersion(ent.name);
      if (!best || cmpVersion(ver, best.version) > 0 || (cmpVersion(ver, best.version) === 0 && ent.name > best.id)) {
        best = { id: ent.name, version: ver, vendorDir: dir, binPath: bin };
      }
    }
  } catch { /* vendorRoot absent */ }
  if (best) return best;
  const fallbackDir = path.join(vendorRoot, KERNEL_DIR_NAME);
  return {
    id: KERNEL_DIR_NAME,
    version: DEFAULTS.minimum,
    vendorDir: fallbackDir,
    binPath: path.join(fallbackDir, exeName),
  };
}

module.exports = { KernelCheck, cmpVersion, DEFAULTS, discoverVendorKernel };

// --- self-test when run directly: node src/updater.js -----------------------
if (require.main === module) {
  // No absolute paths here: derive from env, else from this file's own location
  // (src/updater.js -> app/desktop/src -> <repo root>/vendor/<kernel id>).
  const kernelId = (DEFAULTS.kernels[0] && DEFAULTS.kernels[0].id) || '';
  const vendorRoot =
    process.env.WHORL_UPDATE_VENDOR_DIR ||
    (process.env.WHORL_HOME ? path.join(process.env.WHORL_HOME, 'vendor') : '') ||
    path.resolve(__dirname, '..', '..', '..', 'vendor');
  const vendorDir = kernelId && vendorRoot ? path.join(vendorRoot, kernelId) : '';
  const kc = new KernelCheck({
    userDataDir: process.env.WHORL_USER_DATA || '/tmp/whorl-userdata',
    vendorDir,
    binPath: vendorDir ? path.join(vendorDir, IS_WIN ? 'chrome.exe' : 'chrome') : '',
    appVersion: '0.1.0',
    log: (l) => console.log(l),
  });
  const r = kc.selfCheck();
  console.log(JSON.stringify(r, null, 2));
  console.log('switch to 149.0.1 ->', JSON.stringify(kc.canSwitchTo('149.0.1')));
  console.log('switch to 151.0.0 ->', JSON.stringify(kc.canSwitchTo('151.0.0')));
}
