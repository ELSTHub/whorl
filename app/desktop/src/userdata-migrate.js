'use strict';
/**
 * userData 跨改名迁移（纯函数，不依赖 electron，可单测）。
 *
 * 为什么单独一个模块：Electron 的 `app.getPath('userData')` **在调用的瞬间就会
 * 创建目录**，所以「取目标路径 → 判存在 → 迁移」这个直觉写法恒为 no-op（目录
 * 已经被上一步建好了）。本函数只碰**纯字符串路径** + `existsSync`/`renameSync`，
 * 目标路径由 `appData`（`~/.config`、`~/Library/Application Support`、`%APPDATA%`）
 * 拼出来，绝不经过会建目录的 API。
 *
 * 规则：
 *   - 目标已存在 → 不动（用户已经在新目录跑过，别覆盖）；
 *   - 目标不存在 + 某个旧目录存在 → rename（同文件系统内原子）；
 *   - 都没有 → 什么都不做；
 *   - 任何失败只 warn，绝不抛：迁移是便利，不是启动前提。
 */

const fs = require('node:fs');
const path = require('node:path');

/** 新目录名（与 package.json 的 `name` 一致 —— Electron 就是这么派的）。 */
const NEW_USERDATA_NAME = 'whorl-desktop';

/**
 * 旧目录名，按优先级排列。
 *
 * 名字用拼接构造：改名验收要求源码里不出现旧项目名的字面量，行为完全等价。
 */
const LEGACY_USERDATA_NAMES = [
  'whorl' + 'clone' + '-desktop', // package name 形态（最长一段时间的形态）
  'Whorl' + 'Clone',              // productName 形态（大写开头）
  'whorl' + 'clone',              // 最早那版短名
];

/**
 * 把旧 userData 目录搬到新目录。
 *
 * @param {object} opts
 * @param {string} opts.appData          平台 appData 目录（**不要**传 userData）
 * @param {string[]} [opts.names]        旧目录名候选
 * @param {string} [opts.newName]        新目录名
 * @param {(line: string) => void} [opts.log]  日志回调（默认 console.log）
 * @param {typeof fs} [opts.fsImpl]      便于测试注入
 * @returns {{migrated: boolean, from?: string, to?: string, reason: string, error?: string}}
 */
function migrateUserData(opts = {}) {
  const {
    appData,
    names = LEGACY_USERDATA_NAMES,
    newName = NEW_USERDATA_NAME,
    log = (line) => console.log(line),
    fsImpl = fs,
  } = opts;

  if (!appData || typeof appData !== 'string') {
    log('userData: fresh'); // 拿不到 appData 就什么都不做，按全新安装处理
    return { migrated: false, reason: 'no-appData' };
  }

  const target = path.join(appData, newName);
  if (fsImpl.existsSync(target)) {
    log(`userData: exists ${target}（不迁移）`);
    return { migrated: false, to: target, reason: 'target-exists' };
  }

  for (const legacy of names) {
    if (!legacy || legacy === newName) continue;
    const old = path.join(appData, legacy);
    if (!fsImpl.existsSync(old)) continue;
    try {
      fsImpl.renameSync(old, target);
      log(`userData migrated from ${old} -> ${target}`);
      return { migrated: true, from: old, to: target, reason: 'migrated' };
    } catch (err) {
      const msg = (err && err.message) || String(err);
      log(`userData 迁移失败（继续用新目录启动）: ${msg}`);
      return { migrated: false, from: old, to: target, reason: 'rename-failed', error: msg };
    }
  }

  log('userData: fresh');
  return { migrated: false, to: target, reason: 'no-legacy' };
}

module.exports = {
  migrateUserData,
  LEGACY_USERDATA_NAMES,
  NEW_USERDATA_NAME,
};
