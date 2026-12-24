/* window-defaults.ts — 新建环境的唯一默认值来源（100% 无损迁移自 window-defaults.js）。
   修改此处必须同步 internal/model/model.go 的 DefaultWindowFingerprint（q1q2 parity 契约）。 */

export const NEW_WINDOW_DEFAULTS = {
  remark: '', proxyId: '',
  /* 运行档位：stealth = aliasmode-chromium 原生指纹；daily = 系统 Chrome/Edge 零注入。 */
  profileMode: 'stealth',
  /* 批量创建默认语言跟随出口（languageManual=false + 空 languageView）。 */
  languageManual: false,
  platformId: '', pluginId: [] as string[], languageView: '', timezone: 'America/Los_Angeles',
  screenLocation: 'TOP_LEFT', windowWidth: 1280, windowHeight: 800, windowX: 40, windowY: 40,
  startupUrl: 'https://www.google.com', linkEngine: 'linkEngineGoogle', startupWorkbenchSwitch: true,
  bookSyncSwitch: true, historySyncSwitch: true, labelSyncSwitch: true, cookieSyncSwitch: true,
  passwordSyncSwitch: true, dbSyncSwitch: true, storageSyncSwitch: true, sessionSyncSwitch: true,
  startupCacheCleanSwitch: false, startupCookieCleanSwitch: false, startupStorageCleanSwitch: false,
  ipLocationPauseSwitch: true, ipChangeNoticeSwitch: true,
  audioSwitch: true, pictureSwitch: true, videoSwitch: true,
  osType: 'windows', osVersion: 'Windows 11 23H2', coreVersion: '131.0.6778.86', coreType: 'chrome',
  userAgent: '',
  /* 空串 = 不指定品牌，由 fpgen.Apply 按 seed 抽一档。 */
  brand: '', brandVersion: '',
  /* 存储配额（MB），后端 int。 */
  storageQuota: 10240,
  /* 任务栏高度（px，仅 windows 档；mac/linux 由 batchCreateBody 置 0）。 */
  taskbarHeight: 40,
  locationAssable: 'ask', location: 'autoIpMatch', latitude: 0, longitude: 0,
  portableCookies: true,
  fontRandomSwitch: false,
  webRtc: 'webRtcProxy', deviceCpu: 8, deviceMemory: 16, maxTouchPoints: 'maxTouchPointsOff',
  touchDeviceType: 'auto',
  webGlSwitch: true, webGlRandomSwitch: false,
  webGlFirm: 'Google Inc. (NVIDIA)',
  webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
  deviceGpuAccelerateSwitch: true, canvasRandomSwitch: true, fingerprintNoise: true,
  deviceTlsErrorIgnoreSwitch: false
} as const;

export type NewWindowDefaults = typeof NEW_WINDOW_DEFAULTS;

export function newWindowModel({ name = '', groupId = '' }: { name?: string; groupId?: string } = {}) {
  return Object.assign({}, NEW_WINDOW_DEFAULTS, {
    name,
    groupId,
    pluginId: [] as string[]
  });
}

export function batchCreateBody({ count, namePrefix, osType }: { count: number; namePrefix: string; osType?: string }): Record<string, unknown> {
  const base = newWindowModel();
  const out: Record<string, unknown> = Object.assign({}, base, { count, namePrefix });
  if (osType && osType !== base.osType) {
    out.osType = osType;
    delete out.osVersion;
    out.taskbarHeight = 0;
    if (osType === 'macos') {
      out.windowWidth = 1440;
      out.windowHeight = 900;
      out.webGlFirm = 'Apple Inc.';
      out.webGlVersion = 'Apple M1';
      out.maxTouchPoints = 'maxTouchPointsOff';
    }
  }
  return out;
}
