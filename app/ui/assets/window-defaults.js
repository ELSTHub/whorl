/* window-defaults.js — 新建环境的**唯一**默认值来源（FINAL-SIGNOFF Q1）。
 *
 * 背景：产品有两条建环境的路 ——
 *   1. 表格页主按钮「批量创建」→ POST /windows/batch-create（只送 count/namePrefix/osType）
 *   2. 抽屉「新建窗口」→ POST /windows（送整份 model）
 * 以前第 2 条在 window-form.js 里自带一份默认值（canvasRandomSwitch/fingerprintNoise
 * 等 = true），第 1 条什么都不送、落到后端的 DefaultWindowFingerprint（false/false），
 * 于是同一个产品两条入口产出的环境不一样。
 *
 * 现在两条路都从这里取同一个对象：表单用它填初值，批量弹窗把它整份并进请求体。
 * 后端 internal/model.DefaultWindowFingerprint 的那几个开关也改成同一个值
 * （true/true），由 app/core/internal/server/q1q2_test.go 的
 * TestBatchCreateMatchesSingleCreate / TestUIFormDefaultsMatchBackend 双侧锁住。
 *
 * 改这里的任何一个值，必须同时改 internal/model/model.go 的 DefaultWindowFingerprint，
 * 否则 TestUIFormDefaultsMatchBackend 会红。
 */

/* 新建环境的默认模型（UI 形态，字段名与 core 的 model.Window 对齐）。
 * groupId 由调用方按当前分组填，其余一律走这里。 */
export const NEW_WINDOW_DEFAULTS = {
  remark: '', proxyId: '',
  /* 运行档位：stealth = aliasmode-chromium 原生指纹；daily = 系统 Chrome/Edge 零注入。 */
  profileMode: 'stealth',
  platformId: '', pluginId: [], languageView: 'en-US', timezone: 'America/Los_Angeles',
  screenLocation: 'TOP_LEFT', windowWidth: 1280, windowHeight: 800, windowX: 40, windowY: 40,
  startupUrl: 'https://www.google.com', linkEngine: 'linkEngineGoogle', startupWorkbenchSwitch: true,
  bookSyncSwitch: true, historySyncSwitch: true, labelSyncSwitch: true, cookieSyncSwitch: true,
  passwordSyncSwitch: true, dbSyncSwitch: true, storageSyncSwitch: true, sessionSyncSwitch: true,
  startupCacheCleanSwitch: false, startupCookieCleanSwitch: false, startupStorageCleanSwitch: false,
  ipLocationPauseSwitch: true, ipChangeNoticeSwitch: true,
  audioSwitch: true, pictureSwitch: true, videoSwitch: true,
  osType: 'windows', osVersion: 'Windows 11 23H2', coreVersion: '131.0.6778.86', coreType: 'chrome',
  userAgent: '',
  /* 品牌：值的拼写必须与 internal/fpgen 的 brandTiers 一致（Chrome/Edge/Opera/Vivaldi），
   * 后端按它拼 UA 尾部后缀（Edg/ OPR/ Vivaldi/）。
   *
   * 空串 = **不指定品牌**：新建时 fpgen.Apply 会按 seed 抽一档（权重 70/18/6/6），
   * 保持"每个环境品牌不同"的随机性。这是改动前的既有行为，UI 不替用户拍板。
   * 空串在 normalize.js 的 denormalizeWindow 里会被整键去掉 —— 直接把 "" 发给
   * applyPatch 会把 Brand 清空，而 UA 重算会落到 Chrome 档，派生值与 store 分叉
   * （就是 P2-1 那类问题）。 */
  brand: '', brandVersion: '',
  /* 存储配额：后端 int，单位 MB（kernel/args.go → --fingerprint-storage-quota）。 */
  storageQuota: 10240,
  /* 任务栏高度：单位 px，**仅 windows 档**。0 = 不下发 --fingerprint-taskbar-height，
   * 由 fpgen.TaskbarFallbackFor 按 OS 兜底（macos 25 / linux 27）。
   *
   * 这里写 40 而不是 0，是为了跟 model.DefaultWindowFingerprint(windows) 同值 ——
   * 那条 parity 测试逐值比对。而 macos/linux 分支在 batchCreateBody 里显式置 0：
   * 后端 model.DefaultWindowFingerprint 对 mac/linux 也置 0（fixA 的修复），
   * 若前端仍发 40，会造出「menu bar 按 25 报、可用区按 40 算」的自相矛盾。 */
  taskbarHeight: 40,
  /* 定位：location 决定坐标来源（autoIpMatch=跟代理出口 / manualLocation=手填经纬度），
   * locationAssable 决定 permissions 三档（deny/ask/allow）。默认与
   * model.DefaultWindowFingerprint 的 LocationAsk / LocationAutoIP 同值，
   * TestUIFormDefaultsMatchBackend 会逐值比对。 */
  locationAssable: 'ask', location: 'autoIpMatch', latitude: 0, longitude: 0,
  /* 跨内核版本迁移 Cookie：与 model.DefaultWindowFingerprint 同值（true）。 */
  portableCookies: true,
  /* 字体随机：后端 DefaultWindowFingerprint **没有**给它赋值（恒 false），
   * 这里跟 false。UI 声明了这个键，q1q2_test 就会拿它跟后端比，写错立刻红。 */
  fontRandomSwitch: false,
  webRtc: 'webRtcProxy', deviceCpu: 8, deviceMemory: 16, maxTouchPoints: 'maxTouchPointsOff',
  /* 触控形态（后端 model.TouchDeviceType，仅 maxTouchPoints>0 时有意义）。
   * 默认 auto = 由 fpgen.TouchDeviceOf 按屏幕/DPR/核数推形态。
   * 必须与 model.DefaultWindowFingerprint 同值（TestUIFormDefaultsMatchBackend 逐值比对）。 */
  touchDeviceType: 'auto',
  webGlSwitch: true, webGlRandomSwitch: false,
  webGlFirm: 'Google Inc. (NVIDIA)',
  webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
  deviceGpuAccelerateSwitch: true, canvasRandomSwitch: true, fingerprintNoise: true,
  deviceTlsErrorIgnoreSwitch: false
};

/* newWindowModel 返回一份带名字/分组的默认模型（每次新对象，避免两条路共享引用）。 */
export function newWindowModel({ name = '', groupId = '' } = {}) {
  return Object.assign({}, NEW_WINDOW_DEFAULTS, {
    name,
    groupId,
    pluginId: []
  });
}

/* batchCreateBody 是「批量创建」的请求体：默认值与新建表单**逐字段相同**，
 * 只覆盖 count / namePrefix / osType 这三样用户真正选的东西。
 *
 * 为什么整份发过去而不是只发三个键：后端会把请求体走 applyPatch 覆盖到
 * DefaultWindowFingerprint 之上，发了什么就是什么 —— 只发三个键的话，
 * 批量产物等于"后端默认值"，与表单产物是两套默认值（就是 Q1 那个漂移）。
 * 整份发过去以后，"两条入口一致"由**同一份 JS 常量**保证，不靠两边手抄。 */
export function batchCreateBody({ count, namePrefix, osType }) {
  const base = newWindowModel();
  const out = Object.assign({}, base, { count, namePrefix });
  // osType 是用户在本弹窗里选的，必须覆盖默认值；同时清掉与之矛盾的 osVersion
  // （UI 只给了三个系统选项，没有版本下拉 —— 留个 Windows 的版本号给 macOS
  //  会派生出一个对不上的 platformVersion）。
  if (osType && osType !== base.osType) {
    out.osType = osType;
    delete out.osVersion;
    // 任务栏高度跟着 OS 走：40 只是 windows 档。mac/linux 置 0 让后端
    // fpgen.TaskbarFallbackFor 兜底（25 / 27），与 model.DefaultWindowFingerprint
    // 的 mac/linux 分支同值。发 40 会让「availHeight 按 25 算、窗口锚点按 40 算」
    // 自相矛盾 —— 那正是审计问题 1 修掉的东西。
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
