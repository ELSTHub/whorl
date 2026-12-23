#!/usr/bin/env node
'use strict';
/**
 * tools/test-userdata-migrate.js —— userData 迁移的纯 Node 单测（不加载 electron）。
 *
 * 为什么要有它：Electron 的 `app.getPath('userData')` 调用即建目录，真壳里没法
 * 用「先判存在」的方式测迁移是否发生；而且本机没有可交互的 Electron 环境时，
 * 迁移逻辑等于无人验证。这里把逻辑抽成 `src/userdata-migrate.js` 的纯函数，
 * 用 mkdtemp 造出「假 appData」，三条场景全覆盖。
 *
 * Run: node app/desktop/tools/test-userdata-migrate.js
 * 退出码：0 = 全 PASS，1 = 有 FAIL。
 */

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { migrateUserData, LEGACY_USERDATA_NAMES, NEW_USERDATA_NAME } = require('../src/userdata-migrate');

let pass = 0;
let fail = 0;
const lines = [];

function check(name, cond, detail) {
  if (cond) {
    pass += 1;
    lines.push(`PASS  ${name}`);
  } else {
    fail += 1;
    lines.push(`FAIL  ${name}${detail ? `  ← ${detail}` : ''}`);
  }
}

function mkAppData(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `whorl-ud-${tag}-`));
}

function readMarker(dir, rel) {
  try { return fs.readFileSync(path.join(dir, rel), 'utf8'); } catch { return null; }
}

// ---------------------------------------------------------------- ① ------
// legacy 在、新不在 → 整个目录搬过去，日志行是 `userData migrated from X -> Y`
{
  const appData = mkAppData('a');
  const legacyName = LEGACY_USERDATA_NAMES[0];
  const legacyDir = path.join(appData, legacyName);
  fs.mkdirSync(path.join(legacyDir, 'logs'), { recursive: true });
  fs.writeFileSync(path.join(legacyDir, 'logs', 'marker.json'), '{"m":"legacy"}\n');
  fs.writeFileSync(path.join(legacyDir, 'kernels.json'), '{"k":1}\n');

  const logs = [];
  const r = migrateUserData({ appData, log: (l) => logs.push(l) });

  const newDir = path.join(appData, NEW_USERDATA_NAME);
  check('① legacy 在/新不在 → 返回 migrated=true', r.migrated === true, `reason=${r.reason}`);
  check('① 新目录已生成且 marker 内容原样', readMarker(newDir, 'logs/marker.json') === '{"m":"legacy"}\n');
  check('① kernels.json 也一起搬过来了', readMarker(newDir, 'kernels.json') === '{"k":1}\n');
  check('① 旧目录已被移走（不再存在）', !fs.existsSync(legacyDir));
  check(
    '① 日志行 = `userData migrated from <old> -> <new>`',
    logs.some((l) => l === `userData migrated from ${legacyDir} -> ${newDir}`),
    JSON.stringify(logs),
  );

  fs.rmSync(appData, { recursive: true, force: true });
}

// ---------------------------------------------------------------- ② ------
// 新目录已存在 → 一个字节都不动，也不搬旧目录
{
  const appData = mkAppData('b');
  const newDir = path.join(appData, NEW_USERDATA_NAME);
  fs.mkdirSync(path.join(newDir, 'logs'), { recursive: true });
  fs.writeFileSync(path.join(newDir, 'logs', 'marker.json'), '{"m":"new"}\n');

  const legacyDir = path.join(appData, LEGACY_USERDATA_NAMES[0]);
  fs.mkdirSync(path.join(legacyDir, 'logs'), { recursive: true });
  fs.writeFileSync(path.join(legacyDir, 'logs', 'marker.json'), '{"m":"legacy"}\n');

  const logs = [];
  const r = migrateUserData({ appData, log: (l) => logs.push(l) });

  check('② 新已在 → migrated=false 且 reason=target-exists', r.migrated === false && r.reason === 'target-exists', JSON.stringify(r));
  check('② 新目录内容未被覆盖', readMarker(newDir, 'logs/marker.json') === '{"m":"new"}\n');
  check('② 旧目录原地未动', readMarker(legacyDir, 'logs/marker.json') === '{"m":"legacy"}\n');
  check('② 日志不含 migrated 字样', !logs.some((l) => l.startsWith('userData migrated')), JSON.stringify(logs));

  fs.rmSync(appData, { recursive: true, force: true });
}

// ---------------------------------------------------------------- ③ ------
// 两个都没有 → 不报错、不建目录，日志 `userData: fresh`
{
  const appData = mkAppData('c');
  const logs = [];
  let threw = null;
  let r = null;
  try {
    r = migrateUserData({ appData, log: (l) => logs.push(l) });
  } catch (err) { threw = err; }

  check('③ 都没有 → 不抛异常', threw === null, threw && threw.message);
  check('③ 都没有 → migrated=false 且 reason=no-legacy', !!r && r.migrated === false && r.reason === 'no-legacy', JSON.stringify(r));
  check('③ 日志 = `userData: fresh`', logs.includes('userData: fresh'), JSON.stringify(logs));
  check('③ 没有偷偷建出新目录', !fs.existsSync(path.join(appData, NEW_USERDATA_NAME)));

  fs.rmSync(appData, { recursive: true, force: true });
}

// ------------------------------------------------------- 附加：失败不抛 --
// rename 失败（用只读 fs 实现模拟）必须只 warn，不向上抛 —— 迁移不许阻塞启动。
{
  const appData = mkAppData('d');
  const legacyDir = path.join(appData, LEGACY_USERDATA_NAMES[0]);
  fs.mkdirSync(legacyDir, { recursive: true });
  const logs = [];
  let threw = null;
  let r = null;
  try {
    r = migrateUserData({
      appData,
      log: (l) => logs.push(l),
      fsImpl: {
        existsSync: fs.existsSync,
        renameSync: () => { throw new Error('EXDEV: cross-device link'); },
      },
    });
  } catch (err) { threw = err; }
  check('④ rename 失败 → 不抛异常', threw === null, threw && threw.message);
  check('④ rename 失败 → migrated=false 且 reason=rename-failed', !!r && r.reason === 'rename-failed', JSON.stringify(r));
  check('④ 失败日志可读', logs.some((l) => l.includes('迁移失败')), JSON.stringify(logs));
  fs.rmSync(appData, { recursive: true, force: true });
}

// ------------------------------------------------------- 附加：env 固定 --
// 显式 WHORL_USER_DATA 时不进这个函数 —— 由调用方短路，这里只钉住"函数自身
// 不会去猜 appData 为空的路径"这一半。
{
  const logs = [];
  const r = migrateUserData({ appData: '', log: (l) => logs.push(l) });
  check('⑤ appData 为空 → 不抛、不迁移', r.migrated === false && r.reason === 'no-appData', JSON.stringify(r));
}

// ------------------------------------------- ⑥ 复刻 Electron 的建目录语义 --
//
// 这是 P1-1 的根因回归锁。Electron 的 `app.getPath('userData')` **调用即建目录**；
// 旧实现「先用它算目标路径、再 existsSync」因此恒为真。这里用 fake electron
// 精确复刻那条语义，在**两棵互不干扰的临时目录**上分别跑两种写法：
//   - 旧写法（getPath('userData') + existsSync）→ 迁移 0 次，legacy 原地不动
//   - 新写法（只取 appData，纯字符串判断）→ 迁移 1 次，legacy 搬走
// 新写法必须赢，否则这条 bug 没修掉。
{
  // 建一棵「legacy 在 / 新不在」的假 appData，并返回 fake electron
  const makeTree = (tag) => {
    const appData = mkAppData(tag);
    const legacyDir = path.join(appData, LEGACY_USERDATA_NAMES[0]);
    const newDir = path.join(appData, NEW_USERDATA_NAME);
    fs.mkdirSync(path.join(legacyDir, 'logs'), { recursive: true });
    fs.writeFileSync(path.join(legacyDir, 'logs', 'marker.json'), '{"m":"legacy"}\n');
    const fakeApp = {
      getPath(key) {
        if (key === 'appData') return appData;
        // 真实语义：取 userData 顺手建目录
        if (key === 'userData') { fs.mkdirSync(newDir, { recursive: true }); return newDir; }
        throw new Error(`unexpected key ${key}`);
      },
    };
    return { appData, legacyDir, newDir, fakeApp };
  };

  // ---- 旧写法（死代码形态）----
  {
    const t = makeTree('e-old');
    const target = t.fakeApp.getPath('userData');
    const oldWouldMigrate = !fs.existsSync(target);
    check('⑥ 复刻语义：旧写法 getPath 之后目标已存在 → 迁移条件恒假', oldWouldMigrate === false,
      `旧写法判出 migrate=${oldWouldMigrate}`);
    check('⑥ 旧写法下 legacy 原地未动（bug 复现）',
      readMarker(t.legacyDir, 'logs/marker.json') === '{"m":"legacy"}\n');
    fs.rmSync(t.appData, { recursive: true, force: true });
  }

  // ---- 新写法（同样的 fake electron，独立的树）----
  {
    const t = makeTree('e-new');
    const logs = [];
    const r = migrateUserData({ appData: t.fakeApp.getPath('appData'), log: (l) => logs.push(l) });
    check('⑥ 新写法在同样的 fake electron 下真的迁移了', r.migrated === true && r.reason === 'migrated', JSON.stringify(r));
    check('⑥ 新写法下 marker 已到新目录', readMarker(t.newDir, 'logs/marker.json') === '{"m":"legacy"}\n');
    check('⑥ 新写法搬运的是 legacy → new 这一对路径', r.from === t.legacyDir && r.to === t.newDir, `${r.from} -> ${r.to}`);
    check('⑥ 新写法日志符合格式', logs.some((l) => l === `userData migrated from ${t.legacyDir} -> ${t.newDir}`), JSON.stringify(logs));
    fs.rmSync(t.appData, { recursive: true, force: true });
  }
}

console.log(lines.join('\n'));
console.log(`\n${pass} PASS / ${fail} FAIL   （共 ${pass + fail} 项断言）`);
process.exit(fail === 0 ? 0 : 1);
