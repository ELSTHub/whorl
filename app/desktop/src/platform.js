'use strict';
/**
 * platform.js —— 平台差异的唯一落点。
 *
 * ## 为什么需要这个文件
 *
 * 旧代码在四处用 `st.isFile() && (st.mode & 0o111)` 判定"这是个能跑的可执行文件"。
 * 这个判定在 POSIX 上是对的，在 Windows 上恒为假：
 *
 *   NTFS 是 ACL 权限模型，没有 POSIX 的 x 位；Node 对 Windows 上的普通文件
 *   统一返回 `mode = 0o100666`（实测：`whorl.exe` → `0o100666`，
 *   `(mode & 0o111) === 0`）。
 *
 * 后果不是"报错"，而是**静默降级**：真二进制 `whorl.exe` 明明躺在磁盘上却被判
 * 不可执行 → 退到 `stub/bin/whorl` → 再退到 `go run ./cmd/whorl`，每次启动
 * 现场编译一遍 Go 服务，用户完全看不出来。所以判定必须按平台分开。
 *
 * ## 二进制名
 *
 * Windows 上 CreateProcess 只认带后缀的可执行文件；**裸名 PE 文件 spawn 直接
 * ENOENT**（实测：`go build -o hello` 产出的 `hello` → `ENOENT`，同目录
 * `hello2.exe` → 正常执行）。注意 `go build -o bin/whorl` 在 Windows 上**不会**
 * 自动补 `.exe`，所以构建脚本必须写 `-o bin/whorl.exe`（见 package.json 的
 * `build:backend:win` / `build:stub:win`）。
 */

const fs = require('node:fs');
const { spawnSync } = require('node:child_process');

const IS_WIN = process.platform === 'win32';

/** `whorl` -> `whorl.exe`（win32）/ `whorl`（其它平台）。 */
function binName(base) {
  return IS_WIN ? `${base}.exe` : base;
}

/**
 * 这个路径是不是一个"能直接 spawn 的可执行文件"。
 *
 *  - POSIX：沿用 `mode & 0o111`（x 位是唯一可信来源）。
 *  - Windows：mode 不承载执行权限，只看 `isFile()`。
 *
 * 关于 Windows 上为什么不额外校验后缀：后端解析路径全部由 `binName()` 构造出
 * `.exe`，裸名不会进入正常解析链；唯一能塞进裸名的是 `WHORL_BACKEND_BIN`
 * 环境变量。那种情况下让它"判为可执行 → spawn 时报 ENOENT"比"判为不可执行
 * → 静默降级到 `go run`"要好：错误浮到台面上，而不是偷偷现场编译。
 */
function isExecutableFile(p) {
  let st;
  try {
    st = fs.statSync(p);
  } catch {
    return false; // 不存在 / 无权限
  }
  if (!st.isFile()) return false;
  if (IS_WIN) return true; // Windows: isFile() 即是全部能判的东西
  return (st.mode & 0o111) !== 0;
}

/**
 * 硬杀一个进程（Windows 上连它的子孙一起）。
 *
 * ## Windows 没有信号语义
 *
 * CreateProcess 不接受信号：Node 的 `child.kill('SIGTERM')` 和
 * `child.kill('SIGKILL')` 在 Windows 上**都退化为 TerminateProcess**——都是硬杀，
 * 不存在"先礼后兵"的优雅退出。这是 OS 层面的事实，代码里不假装有。
 *
 * 所以 Windows 上直接用 `taskkill /PID <pid> /T /F`：力道与 TerminateProcess
 * 相同（硬杀），但 `/T` 会把整棵进程树带走，比裸 kill 少留 chrome 之类的孙进程。
 *
 * @param {number} pid
 * @param {{force?: boolean, timeoutMs?: number}} [opts]
 * @returns {{ok: boolean, how: string, reason?: string}}
 */
function killProcessTree(pid, opts = {}) {
  const force = opts.force !== false;
  const timeoutMs = opts.timeoutMs || 10000;
  if (!pid) return { ok: false, how: 'none', reason: 'no pid' };

  if (IS_WIN) {
    const args = ['/PID', String(pid), '/T'];
    if (force) args.push('/F');
    const r = spawnSync('taskkill', args, { encoding: 'utf8', timeout: timeoutMs });
    const how = `taskkill ${args.join(' ')}`;
    if (r.error) return { ok: false, how, reason: r.error.message };
    // status 128 = "没有找到该进程"（进程已经不在了）。目标达成的终态是"进程不存在"，
    // 所以这算成功，不算失败 —— 否则每次正常退出后的收尾都会报一条假错误。
    //
    // 按数字判而不按文案判：taskkill 的 stderr 是控制台代码页（中文 Windows 上是
    // GBK），拿 utf8 读回来是乱码，匹配 "not found"/"没有找到" 都不可靠。
    const ok = r.status === 0 || r.status === 128;
    return { ok, how, status: r.status, reason: ok ? undefined : `exit=${r.status} ${(r.stderr || r.stdout || '').trim().slice(0, 200)}` };
  }

  try {
    process.kill(pid, force ? 'SIGKILL' : 'SIGTERM');
    return { ok: true, how: `process.kill ${pid} ${force ? 'SIGKILL' : 'SIGTERM'}` };
  } catch (e) {
    return { ok: false, how: `process.kill ${pid}`, reason: e.message };
  }
}

/** 杀掉一个 ChildProcess（含子树）。儿童进程可能已退出，失败不抛。 */
function killChildHard(child) {
  if (!child) return { ok: false, how: 'none', reason: 'no child' };
  if (IS_WIN) return killProcessTree(child.pid, { force: true });
  try {
    child.kill('SIGKILL');
    return { ok: true, how: 'SIGKILL' };
  } catch (e) {
    return { ok: false, how: 'SIGKILL', reason: e.message };
  }
}

module.exports = {
  IS_WIN,
  binName,
  isExecutableFile,
  killProcessTree,
  killChildHard,
};
