/* host.js — 极简宿主桥接契约（零构建原生 ESM）。
 *
 * 三种入口统一到同一组方法：
 *   - Electron 壳：经 preload 注入的桥接对象
 *   - Tauri v2 壳（预留）：经注入的 core invoke
 *   - 纯 Web（whorl serve --ui）：没有桌面能力，返回稳定降级值
 *
 * 约定：app/ui 其余代码只 import 本文件，直接访问宿主注入对象的代码只留在这一个模块里。
 */

function globalWindow() {
  return typeof window !== 'undefined' ? window : null;
}

function readWhorl() {
  const w = globalWindow();
  const whorl = w && w.whorl;
  return whorl && typeof whorl === 'object' ? whorl : null;
}

function readTauriInvoke() {
  const w = globalWindow();
  const t = w && w.__TAURI__;
  if (!t) return null;
  if (t.core && typeof t.core.invoke === 'function') return t.core.invoke.bind(t.core);
  if (typeof t.invoke === 'function') return t.invoke.bind(t);
  return null;
}

/** 当前是否运行在桌面壳里（Electron 或 Tauri）。 */
export function isDesktopShell() {
  return shellKind() !== 'web';
}

/** 宿主类型：'electron' | 'tauri' | 'web'。 */
export function shellKind() {
  if (readWhorl()) return 'electron';
  if (readTauriInvoke()) return 'tauri';
  return 'web';
}

/** 读宿主 UI 配置。
 *  Electron：window.whorl.ui.config() → { minimizeToTray, ... }
 *  Tauri：invoke('ui_config')（预留给 app/desktop-tauri）
 *  Web：{ minimizeToTray: false, shell: 'web' }（不猜桌面取值）
 */
export async function getUiConfig() {
  const whorl = readWhorl();
  if (whorl && whorl.ui && typeof whorl.ui.config === 'function') {
    try {
      const cfg = await whorl.ui.config();
      return Object.assign({ shell: 'electron' }, cfg || {});
    } catch (e) {
      return { minimizeToTray: false, shell: 'electron', error: String(e && e.message ? e.message : e) };
    }
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      const cfg = await invoke('ui_config');
      return Object.assign({ shell: 'tauri' }, cfg || {});
    } catch (e) {
      return { minimizeToTray: false, shell: 'tauri', error: String(e && e.message ? e.message : e) };
    }
  }
  return { minimizeToTray: false, shell: 'web' };
}

/** 在系统文件管理器里打开数据目录；Web 模式返回 false。 */
export async function openDataDir() {
  const whorl = readWhorl();
  if (whorl && typeof whorl.openDataDir === 'function') {
    try {
      await whorl.openDataDir();
      return true;
    } catch (e) {
      return false;
    }
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      await invoke('open_data_dir');
      return true;
    } catch (e) {
      return false;
    }
  }
  return false;
}

/** 读宿主版本信息。
 *  Electron：window.whorl.version（主进程启动时随 additionalArguments 传入）
 *  Tauri：invoke('host_versions')
 *  Web：{ app: 'web', shell: 'web' }
 */
export async function getHostVersions() {
  const whorl = readWhorl();
  if (whorl) {
    try {
      if (whorl.version && typeof whorl.version === 'object') {
        return Object.assign({ shell: 'electron' }, whorl.version);
      }
      if (typeof whorl.versions === 'function') {
        const v = await whorl.versions();
        return Object.assign({ shell: 'electron' }, v || {});
      }
    } catch (e) {
      return { app: 'unknown', shell: 'electron' };
    }
    return { app: 'unknown', shell: 'electron' };
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      const v = await invoke('host_versions');
      return Object.assign({ shell: 'tauri' }, v || {});
    } catch (e) {
      return { app: 'unknown', shell: 'tauri' };
    }
  }
  return { app: 'web', shell: 'web' };
}
