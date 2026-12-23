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

/** 读 Sidecar 后端连接信息。
 *  Tauri：invoke('backend_info') → { baseUrl, apiKey, port, running, error }
 *  Electron / Web：null（Electron 的地址与 key 由壳经 query 注入，见 api.js 顶部）
 */
export async function getBackendInfo() {
  const invoke = readTauriInvoke();
  if (!invoke) return null;
  try {
    const info = await invoke('backend_info');
    if (!info || typeof info !== 'object') return null;
    return {
      baseUrl: info.baseUrl || '',
      apiKey: info.apiKey || '',
      port: info.port || 0,
      running: Boolean(info.running),
      error: info.error || ''
    };
  } catch (e) {
    return { baseUrl: '', apiKey: '', port: 0, running: false, error: String(e && e.message ? e.message : e) };
  }
}

/** 写宿主 UI 配置（Tauri：invoke('set_ui_config', { patch })）。其他壳返回 { ok: false }。 */
export async function setUiConfig(patch) {
  const invoke = readTauriInvoke();
  if (!invoke) return { ok: false };
  try {
    const r = await invoke('set_ui_config', { patch: patch || {} });
    return r && typeof r === 'object' ? r : { ok: true };
  } catch (e) {
    return { ok: false, error: String(e && e.message ? e.message : e) };
  }
}

/** 重启 Sidecar 后端。
 *  Tauri：invoke('backend_restart')；Electron：window.whorl.backend.restart()；Web：{ ok: false }。
 */
export async function restartBackend() {
  const whorl = readWhorl();
  if (whorl && whorl.backend && typeof whorl.backend.restart === 'function') {
    try {
      const r = await whorl.backend.restart();
      return r && typeof r === 'object' ? r : { ok: Boolean(r) };
    } catch (e) {
      return { ok: false, error: String(e && e.message ? e.message : e) };
    }
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      const r = await invoke('backend_restart');
      return r && typeof r === 'object' ? r : { ok: Boolean(r) };
    } catch (e) {
      return { ok: false, error: String(e && e.message ? e.message : e) };
    }
  }
  return { ok: false };
}

/** 打开次级控制窗。
 *  Tauri：invoke('open_aux_window', { route })；Electron：window.whorl.newAuxWindow({ route })；Web：false。
 */
export async function openAuxWindow(route) {
  const whorl = readWhorl();
  if (whorl && typeof whorl.newAuxWindow === 'function') {
    try {
      await whorl.newAuxWindow({ route: route || '' });
      return true;
    } catch (e) {
      return false;
    }
  }
  const invoke = readTauriInvoke();
  if (invoke) {
    try {
      await invoke('open_aux_window', { route: route || '' });
      return true;
    } catch (e) {
      return false;
    }
  }
  return false;
}

/** 检查更新（仅 Tauri 壳接入 Updater）。其他壳返回 { available: false }。 */
export async function checkUpdate() {
  const invoke = readTauriInvoke();
  if (!invoke) return { available: false };
  try {
    const r = await invoke('check_update');
    if (!r || typeof r !== 'object') return { available: false };
    return r;
  } catch (e) {
    return { available: false, error: String(e && e.message ? e.message : e) };
  }
}
