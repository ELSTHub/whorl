/* mock.js — 离线演示数据。字段名严格对齐 artifacts/REPORT.md §5.2 的字段表。
   数据自洽：Windows 环境配 Win32 UA + NVIDIA/ANGLE GPU；macOS 配 MacIntel + Apple GPU。 */

const UA = {
  win: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36',
  mac: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36'
};

export const groups = [
  { id: 'g1', name: '电商广告', color: 1, count: 5 },
  { id: 'g2', name: '社媒矩阵', color: 2, count: 4 },
  { id: 'g3', name: '内容测试', color: 3, count: 2 },
  { id: 'g4', name: '高价值号', color: 4, count: 1 }
];

export const proxies = [
  {
    id: 'p1', protocol: 'socks5', host: 'us.proxy.example.com', port: 7000,
    account: 'us_sf_01', password: 'demo_password_1', remark: '示例-美国西岸',
    raw: 'socks5://us_sf_01:demo_password_1@us.proxy.example.com:7000 示例-美国西岸',
    exitIp: '198.51.100.22', country: '美国', region: 'California', city: 'San Francisco',
    flag: 'US', timezone: 'America/Los_Angeles', latency: 328, status: 'ok',
    renewable: false, lastCheckAt: '2026-12-04T20:41:00+08:00'
  },
  {
    id: 'p2', protocol: 'http', host: 'de.proxy.example.com', port: 8000,
    account: 'de_ber_02', password: 'demo_password_2', remark: '示例-德国机房',
    raw: 'http://de_ber_02:demo_password_2@de.proxy.example.com:8000 示例-德国机房',
    exitIp: '198.51.100.117', country: '德国', region: 'Berlin', city: 'Berlin',
    flag: 'DE', timezone: 'Europe/Berlin', latency: 412, status: 'ok',
    renewable: true, lastCheckAt: '2026-12-04T20:41:00+08:00'
  },
  {
    id: 'p3', protocol: 'socks5', host: 'uk.proxy.example.com', port: 1080,
    account: 'uk_ldn_03', password: 'demo_password_3', remark: '示例-英国伦敦',
    raw: 'socks5://uk_ldn_03:demo_password_3@uk.proxy.example.com:1080 示例-英国伦敦',
    exitIp: '203.0.113.9', country: '英国', region: 'England', city: 'London',
    flag: 'GB', timezone: 'Europe/London', latency: 276, status: 'ok',
    renewable: false, lastCheckAt: '2026-12-04T20:42:00+08:00'
  },
  {
    id: 'p4', protocol: 'socks5', host: 'jp.proxy.example.com', port: 9000,
    account: 'jp_tyo_01', password: 'demo_password_4', remark: '示例-日本东京',
    raw: 'socks5://jp_tyo_01:demo_password_4@jp.proxy.example.com:9000 示例-日本东京',
    exitIp: '192.0.2.204', country: '日本', region: 'Tokyo', city: 'Tokyo',
    flag: 'JP', timezone: 'Asia/Tokyo', latency: 198, status: 'ok',
    renewable: true, lastCheckAt: '2026-12-04T20:42:00+08:00'
  },
  {
    id: 'p5', protocol: 'http', host: 'sg.proxy.example.com', port: 3128,
    account: 'sg_sin_04', password: 'demo_password_5', remark: '示例-新加坡',
    raw: 'http://sg_sin_04:demo_password_5@sg.proxy.example.com:3128 示例-新加坡',
    exitIp: '203.0.113.43', country: '新加坡', region: 'Central', city: 'Singapore',
    flag: 'SG', timezone: 'Asia/Singapore', latency: 156, status: 'ok',
    renewable: false, lastCheckAt: '2026-12-04T20:43:00+08:00'
  },
  {
    id: 'p6', protocol: 'socks5', host: 'br.proxy.example.com', port: 1080,
    account: 'br_sao_02', password: 'demo_password_6', remark: '示例-巴西圣保罗',
    raw: 'socks5://br_sao_02:demo_password_6@br.proxy.example.com:1080 示例-巴西圣保罗',
    exitIp: '192.0.2.61', country: '巴西', region: 'São Paulo', city: 'São Paulo',
    flag: 'BR', timezone: 'America/Sao_Paulo', latency: 0, status: 'error',
    renewable: true, lastCheckAt: '2026-12-04T19:12:00+08:00'
  }
];

export const kernels = [
  { id: 'k1', version: '131.0.6778.86', coreType: 'chrome', size: 168.4, status: 'installed', publishedAt: '2026-11-18', minMajor: 131 },
  { id: 'k2', version: '130.0.6723.69', coreType: 'chrome', size: 164.2, status: 'installed', publishedAt: '2026-10-22', minMajor: 130 },
  { id: 'k3', version: '129.0.6668.58', coreType: 'forward', size: 159.8, status: 'available', publishedAt: '2026-09-30', minMajor: 129 },
  { id: 'k4', version: '128.0.6613.84', coreType: 'chrome', size: 157.1, status: 'repair', publishedAt: '2026-09-04', minMajor: 128 },
  { id: 'k5', version: '127.0.6533.72', coreType: 'forward', size: 152.6, status: 'installed', publishedAt: '2026-08-12', minMajor: 127 }
];

const syncAll = (v) => ({
  bookSyncSwitch: v, historySyncSwitch: v, labelSyncSwitch: v, cookieSyncSwitch: v,
  passwordSyncSwitch: v, dbSyncSwitch: v, storageSyncSwitch: v, sessionSyncSwitch: v
});

function win(o) {
  return Object.assign({
    remark: '', groupId: 'g1', platformId: '', pluginId: [],
    languageView: 'en-US', timezone: 'America/Los_Angeles',
    screenLocation: 'TOP_LEFT', windowWidth: 1280, windowHeight: 800, windowX: 40, windowY: 40,
    audioSwitch: true, pictureSwitch: true, videoSwitch: true,
    startupUrl: 'https://www.google.com', linkEngine: 'linkEngineGoogle',
    startupWorkbenchSwitch: true,
    startupCacheCleanSwitch: false, startupCookieCleanSwitch: false, startupStorageCleanSwitch: false,
    ipLocationPauseSwitch: true, ipChangeNoticeSwitch: true,
    maxTouchPoints: 'maxTouchPointsOff',
    /* 触控形态（后端 touchDeviceType）：mock 里跟新建默认值同档 == auto。
     * 真实视图只在 maxTouchPoints>0 时显示这个下拉，所以 mock 数据上它不透出。 */
    touchDeviceType: 'auto',
    webGlSwitch: true, webGlRandomSwitch: false, deviceGpuAccelerateSwitch: true,
    canvasRandomSwitch: true, fingerprintNoise: true, deviceTlsErrorIgnoreSwitch: false,
    coreType: 'chrome', osVersion: 'Windows 11 23H2', deviceCpu: 12, deviceMemory: 16,
    webRtc: 'webRtcProxy'
  }, syncAll(true), o);
}

export const windows = [
  win({
    id: 'w1', seq: 1, name: 'FB-美国-01', remark: 'Facebook 主号 · 投放组', groupId: 'g1',
    proxyId: 'p1', osType: 'windows', coreVersion: '131.0.6778.86', status: 'running',
    lastOpenAt: '2026-12-04T20:38:12+08:00', languageView: 'en-US', timezone: 'America/Los_Angeles',
    userAgent: UA.win, webGlFirm: 'Google Inc. (NVIDIA)',
    webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
    platformId: 'fb_8812', pluginId: ['ext_ua'], deviceCpu: 12, deviceMemory: 16, webRtc: 'webRtcProxy',
    // 演示导出过滤：这个环境不带历史/标签/Session，导出时会被跳过并写进 X-Whorl-Skipped
    historySyncSwitch: false, labelSyncSwitch: false, sessionSyncSwitch: false
  }),
  win({
    id: 'w2', seq: 2, name: 'TikTok-UK-03', remark: '英国区内容号 · 日更', groupId: 'g2',
    proxyId: 'p3', osType: 'macos', osVersion: 'macOS 14.5 Sonoma', coreVersion: '131.0.6778.86',
    status: 'running', lastOpenAt: '2026-12-04T20:41:55+08:00', languageView: 'en-GB',
    timezone: 'Europe/London', userAgent: UA.mac, webGlFirm: 'Apple Inc.', webGlVersion: 'Apple M2',
    deviceCpu: 8, deviceMemory: 8, maxTouchPoints: 'maxTouchPointsOff', platformId: 'tt_4410',
    pluginId: ['ext_ua', 'ext_rpa']
  }),
  win({
    id: 'w3', seq: 3, name: 'Amazon-DE-02', remark: '德国站卖家后台', groupId: 'g1',
    proxyId: 'p2', osType: 'windows', coreVersion: '130.0.6723.69', status: 'stopped',
    lastOpenAt: '2026-12-04T18:02:31+08:00', languageView: 'de-DE', timezone: 'Europe/Berlin',
    userAgent: UA.win, webGlFirm: 'Google Inc. (NVIDIA)',
    webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce GTX 1660 SUPER Direct3D11 vs_5_0 ps_5_0, D3D11)',
    platformId: 'amz_de_2231', deviceCpu: 8, deviceMemory: 16, startupUrl: 'https://sellercentral.amazon.de',
    /* 出口国家变化记录：/windows 里无风险时该字段缺省，视图据此判断 */
    risk: {
      count: 1,
      last: {
        type: 'ip_country_changed', from: 'US', to: 'DE',
        at: '2026-12-05T18:20:00+08:00',
        message: '出口国家变化：US → DE', exitIp: '203.0.113.9'
      }
    }
  }),
  win({
    id: 'w4', seq: 4, name: 'Shopee-SG-04', remark: '新加坡店铺 · 客服共用', groupId: 'g1',
    proxyId: 'p5', osType: 'windows', coreVersion: '131.0.6778.86', status: 'stopped',
    lastOpenAt: '2026-12-03T22:15:09+08:00', languageView: 'zh-SG', timezone: 'Asia/Singapore',
    userAgent: UA.win, webGlFirm: 'Google Inc. (NVIDIA)',
    webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
    platformId: 'shp_sg_7788', deviceCpu: 16, deviceMemory: 32, startupUrl: 'https://seller.shopee.sg'
  }),
  win({
    id: 'w5', seq: 5, name: 'Twitter-US-05', remark: 'X 蓝 V 矩阵 #1', groupId: 'g2',
    proxyId: 'p1', osType: 'macos', osVersion: 'macOS 14.2 Sonoma', coreVersion: '130.0.6723.69',
    status: 'running', lastOpenAt: '2026-12-04T20:44:02+08:00', languageView: 'en-US',
    timezone: 'America/New_York', userAgent: UA.mac, webGlFirm: 'Apple Inc.',
    webGlVersion: 'Apple M1 Pro', deviceCpu: 10, deviceMemory: 16, platformId: 'x_5512',
    startupUrl: 'https://x.com/home'
  }),
  win({
    id: 'w6', seq: 6, name: 'YouTube-JP-06', remark: '日本区频道养号', groupId: 'g3',
    proxyId: 'p4', osType: 'windows', coreVersion: '131.0.6778.86', status: 'stopped',
    lastOpenAt: '2026-12-04T09:31:44+08:00', languageView: 'ja-JP', timezone: 'Asia/Tokyo',
    userAgent: UA.win, webGlFirm: 'Google Inc. (NVIDIA)',
    webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3050 Direct3D11 vs_5_0 ps_5_0, D3D11)',
    deviceCpu: 8, deviceMemory: 16, startupUrl: 'https://www.youtube.com'
  }),
  win({
    id: 'w7', seq: 7, name: 'Instagram-FR-07', remark: '法国区素材测试', groupId: 'g3',
    proxyId: 'p2', osType: 'macos', osVersion: 'macOS 14.5 Sonoma', coreVersion: '129.0.6668.58',
    coreType: 'forward', status: 'stopped', lastOpenAt: '2026-12-02T16:20:18+08:00',
    languageView: 'fr-FR', timezone: 'Europe/Paris', userAgent: UA.mac, webGlFirm: 'Apple Inc.',
    webGlVersion: 'Apple M3', deviceCpu: 8, deviceMemory: 8, maxTouchPoints: 5,
    platformId: 'ig_9901', startupUrl: 'https://www.instagram.com'
  }),
  win({
    id: 'w8', seq: 8, name: 'eBay-AU-08', remark: '澳洲站 · 关联号', groupId: 'g1',
    proxyId: 'p5', osType: 'windows', coreVersion: '130.0.6723.69', status: 'stopped',
    lastOpenAt: '2026-12-01T11:08:52+08:00', languageView: 'en-AU', timezone: 'Australia/Sydney',
    userAgent: UA.win, webGlFirm: 'Google Inc. (NVIDIA)',
    webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
    deviceCpu: 12, deviceMemory: 16, startupUrl: 'https://www.ebay.com.au'
  }),
  win({
    id: 'w9', seq: 9, name: 'Reddit-CA-09', remark: '冷启动 · 每天 3 帖', groupId: 'g2',
    proxyId: 'p1', osType: 'windows', coreVersion: '131.0.6778.86', status: 'stopped',
    lastOpenAt: '2026-12-04T07:12:00+08:00', languageView: 'en-CA', timezone: 'America/Toronto',
    userAgent: UA.win, webGlFirm: 'Google Inc. (NVIDIA)',
    webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 2060 Direct3D11 vs_5_0 ps_5_0, D3D11)',
    deviceCpu: 6, deviceMemory: 8, startupUrl: 'https://www.reddit.com',
    canvasRandomSwitch: false, fingerprintNoise: false
  }),
  win({
    id: 'w10', seq: 10, name: 'Pinterest-NL-10', remark: '荷兰区导流', groupId: 'g2',
    proxyId: 'p2', osType: 'macos', osVersion: 'macOS 13.6 Ventura', coreVersion: '129.0.6668.58',
    coreType: 'forward', status: 'running', lastOpenAt: '2026-12-04T20:12:37+08:00',
    languageView: 'nl-NL', timezone: 'Europe/Amsterdam', userAgent: UA.mac, webGlFirm: 'Apple Inc.',
    webGlVersion: 'Apple M1', deviceCpu: 8, deviceMemory: 8, startupUrl: 'https://nl.pinterest.com'
  }),
  win({
    id: 'w11', seq: 11, name: 'LinkedIn-SG-11', remark: 'B2B 线索号', groupId: 'g4',
    proxyId: 'p5', osType: 'windows', coreVersion: '131.0.6778.86', status: 'stopped',
    lastOpenAt: '2026-11-30T20:45:11+08:00', languageView: 'en-US', timezone: 'Asia/Singapore',
    userAgent: UA.win, webGlFirm: 'Google Inc. (NVIDIA)',
    webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0, D3D11)',
    deviceCpu: 16, deviceMemory: 32, startupUrl: 'https://www.linkedin.com/feed',
    ipLocationPauseSwitch: false, canvasRandomSwitch: true
  }),
  win({
    id: 'w12', seq: 12, name: 'Kwai-BR-12', remark: '巴西拉美区测试', groupId: 'g3',
    proxyId: 'p6', osType: 'windows', coreVersion: '128.0.6613.84', status: 'stopped',
    lastOpenAt: '2026-11-28T14:03:29+08:00', languageView: 'pt-BR', timezone: 'America/Sao_Paulo',
    userAgent: UA.win, webGlFirm: 'Google Inc. (NVIDIA)',
    webGlVersion: 'ANGLE (NVIDIA, NVIDIA GeForce GTX 1050 Ti Direct3D11 vs_5_0 ps_5_0, D3D11)',
    deviceCpu: 4, deviceMemory: 8, startupUrl: 'https://www.kwai.com',
    webGlRandomSwitch: true, webGlFirm: '', webGlVersion: ''
  })
];

export const openApiEndpoints = [
  { method: 'GET', path: '/health', desc: '本机服务存活与版本' },
  { method: 'GET', path: '/windows', desc: '列出全部环境，支持 groupId / status 过滤' },
  { method: 'POST', path: '/windows', desc: '创建环境，缺省字段走默认指纹模板' },
  { method: 'PUT', path: '/windows/{id}', desc: '更新环境，只提交需要变更的字段' },
  { method: 'DELETE', path: '/windows/{id}', desc: '删除环境并清理其 user-data-dir' },
  { method: 'POST', path: '/windows/{id}/open', desc: '启动内核，返回 pid / 调试端口 / CDP 地址' },
  { method: 'POST', path: '/windows/{id}/close', desc: '关闭环境进程' },
  { method: 'POST', path: '/windows/{id}/regenerate', desc: '重新生成全部指纹字段' },
  { method: 'POST', path: '/windows/batch-create', desc: '批量创建 {count,namePrefix,osType}' },
  { method: 'GET', path: '/windows/{id}/args', desc: '读取实际启动参数' },
  { method: 'GET', path: '/windows/{id}/verify', desc: '读回运行中的真实指纹，用于一致性核对' },
  { method: 'GET', path: '/proxies', desc: '代理列表' },
  { method: 'POST', path: '/proxies/import', desc: '按行导入 http/https/socks5 代理' },
  { method: 'POST', path: '/proxies/{id}/check', desc: '检测出口 IP、归属地、时区与延迟' },
  { method: 'GET', path: '/groups', desc: '分组列表' },
  { method: 'GET', path: '/kernel/versions', desc: '内核版本与安装状态' },
  { method: 'GET', path: '/settings', desc: '读取本机设置' },
  { method: 'GET', path: '/windows/{id}/export', desc: '按开关过滤类型，打一个未加密 tar.gz（?types=…）' },
  { method: 'POST', path: '/windows/{id}/import', desc: '上传 tar.gz 原始字节，按包内类型写回该环境' },
  { method: 'GET', path: '/export', desc: '导出环境与代理为 JSON 全量归档（整库，非窗口级）' },
  { method: 'POST', path: '/import', desc: '导入整库归档，冲突时按 id 覆盖' }
];

export const languages = [
  { code: 'en-US', label: 'English (United States)' },
  { code: 'en-GB', label: 'English (United Kingdom)' },
  { code: 'en-AU', label: 'English (Australia)' },
  { code: 'en-CA', label: 'English (Canada)' },
  { code: 'zh-CN', label: '中文 (简体)' },
  { code: 'zh-TW', label: '中文 (繁體)' },
  { code: 'ja-JP', label: '日本語' },
  { code: 'de-DE', label: 'Deutsch' },
  { code: 'fr-FR', label: 'Français' },
  { code: 'nl-NL', label: 'Nederlands' },
  { code: 'pt-BR', label: 'Português (Brasil)' },
  { code: 'es-ES', label: 'Español' },
  { code: 'it-IT', label: 'Italiano' },
  { code: 'ru-RU', label: 'Русский' },
  { code: 'ko-KR', label: '한국어' },
  { code: 'th-TH', label: 'ไทย' },
  { code: 'vi-VN', label: 'Tiếng Việt' },
  { code: 'id-ID', label: 'Bahasa Indonesia' },
  { code: 'tr-TR', label: 'Türkçe' },
  { code: 'ar-SA', label: 'العربية' }
];

export const timezones = [
  { code: 'America/Los_Angeles', label: 'America/Los_Angeles', offset: 'UTC−08:00' },
  { code: 'America/Denver', label: 'America/Denver', offset: 'UTC−07:00' },
  { code: 'America/Chicago', label: 'America/Chicago', offset: 'UTC−06:00' },
  { code: 'America/New_York', label: 'America/New_York', offset: 'UTC−05:00' },
  { code: 'America/Toronto', label: 'America/Toronto', offset: 'UTC−05:00' },
  { code: 'America/Sao_Paulo', label: 'America/Sao_Paulo', offset: 'UTC−03:00' },
  { code: 'Europe/London', label: 'Europe/London', offset: 'UTC+00:00' },
  { code: 'Europe/Paris', label: 'Europe/Paris', offset: 'UTC+01:00' },
  { code: 'Europe/Berlin', label: 'Europe/Berlin', offset: 'UTC+01:00' },
  { code: 'Europe/Amsterdam', label: 'Europe/Amsterdam', offset: 'UTC+01:00' },
  { code: 'Europe/Moscow', label: 'Europe/Moscow', offset: 'UTC+03:00' },
  { code: 'Asia/Dubai', label: 'Asia/Dubai', offset: 'UTC+04:00' },
  { code: 'Asia/Karachi', label: 'Asia/Karachi', offset: 'UTC+05:00' },
  { code: 'Asia/Kolkata', label: 'Asia/Kolkata', offset: 'UTC+05:30' },
  { code: 'Asia/Bangkok', label: 'Asia/Bangkok', offset: 'UTC+07:00' },
  { code: 'Asia/Singapore', label: 'Asia/Singapore', offset: 'UTC+08:00' },
  { code: 'Asia/Shanghai', label: 'Asia/Shanghai', offset: 'UTC+08:00' },
  { code: 'Asia/Tokyo', label: 'Asia/Tokyo', offset: 'UTC+09:00' },
  { code: 'Asia/Seoul', label: 'Asia/Seoul', offset: 'UTC+09:00' },
  { code: 'Australia/Sydney', label: 'Australia/Sydney', offset: 'UTC+11:00' }
];

export const extensions = [
  { id: 'ext_ua', name: 'User-Agent Switcher', source: '团队自定义', size: '412 KB' },
  { id: 'ext_rpa', name: 'RPA 录制助手', source: 'Chrome Web Store', size: '1.8 MB' },
  { id: 'ext_cookie', name: 'Cookie 导出器', source: '团队自定义', size: '286 KB' },
  { id: 'ext_wa', name: 'WhatsApp 快捷入口', source: 'Chrome Web Store', size: '934 KB' },
  { id: 'ext_tz', name: '时区对齐检查', source: '团队自定义', size: '128 KB' }
];

export const settings = {
  theme: 'dark',
  ipCheckService: 'https://ip-api.com/json',
  cacheDir: '/Volumes/Data/Whorl/browser-cache',
  cleanCycle: 7,
  diskLimit: 40,
  memoryLimit: 3072,
  autoStart: true,
  language: 'zh-CN',
  shortcut: 'Ctrl+Shift+O'
};

export const apiKey = {
  value: 'nb_live_7f3c9a21d84b4e60a5c2f1093b7e4d85',
  createdAt: '2026-11-02T10:14:00+08:00',
  lastUsedAt: '2026-12-04T20:44:00+08:00'
};

export const syncState = {
  masterId: 'w1',
  slaveIds: ['w2', 'w5', 'w10'],
  running: true,
  columns: 4,
  gap: 8
};

/* effective 是后端 GET /network 新增的"真实生效参数"，mock 给一份形态相同的数据，
   让 network 视图的「当前生效」区块在离线演示里也有内容可读。 */
export const networkState = {
  mode: 'system',
  relay: { id: '', host: '', port: 0, protocol: 'socks5' },
  effective: {
    mode: 'system',
    proxyServer: 'socks5://127.0.0.1:7890',
    noProxyServer: '',
    source: 'env:ALL_PROXY',
    relay: '',
    relayProtocol: 'socks5',
    target: '',
    envKey: 'ALL_PROXY',
    warnings: [],
    args: ['--proxy-server=socks5://127.0.0.1:7890']
  }
};

/* ══════════════════════ 扩展市场 / 账号池 / RPA ══════════════════════
 * 字段严格照 app/core 的新契约：时间一律毫秒整数（和窗口的 lastOpenAt 不同，
 * 那几个是 ISO 字符串，视图各自格式化），iconUrl 是 data URI 或空串。
 *
 * 注意：上面第 271 行那个 `extensions` 导出是窗口表单「插件」一栏在用的旧结构
 * （{id,name,source,size} 三列展示），这里**不能**复用它的名字，否则 window-form.js
 * 会读到新结构然后渲染出一堆字段名。新增这份叫 `extensionsList`。 */

/* 图标底色/字色取的是 tokens.css 里已有的 --hair / --ink，不是新色。 */
function extIcon(letter, bg, fg) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">`
    + `<rect width="32" height="32" rx="6" fill="${bg}"/>`
    + `<text x="16" y="22" font-family="system-ui,sans-serif" font-size="15" font-weight="600"`
    + ` fill="${fg}" text-anchor="middle">${letter}</text></svg>`;
  return 'data:image/svg+xml,' + encodeURIComponent(svg);
}

const TS = (iso) => Date.parse(iso);

export const extensionsList = [
  {
    id: 'cjpalhdlnbpafiamejdnhcphjbkeiagm', name: 'uBlock Origin', version: '1.61.2',
    description: '宽频内容拦截器：拦截广告、跟踪器与恶意域名，内存占用低，适合长期挂机环境。',
    manifestVersion: 3, path: '/data/profiles/extensions/cjpalhdlnbpafiamejdnhcphjbkeiagm/1.61.2',
    source: 'webstore', sourceUrl: 'https://chromewebstore.google.com/detail/cjpalhdlnbpafiamejdnhcphjbkeiagm',
    enabled: true, sizeBytes: 2874368, iconUrl: extIcon('U', '#1d1d1d', '#f9f8f9'),
    createdAt: TS('2026-11-24T10:12:00+08:00')
  },
  {
    id: 'nkbihfbeogaeaoehlefnkodbefgpgknn', name: 'MetaMask', version: '12.9.3',
    description: '钱包插件。仅用于需要链上交互的投放环境，默认关闭，避免误弹窗污染会话。',
    manifestVersion: 3, path: '/data/profiles/extensions/nkbihfbeogaeaoehlefnkodbefgpgknn/12.9.3',
    source: 'webstore', sourceUrl: 'https://chromewebstore.google.com/detail/nkbihfbeogaeaoehlefnkodbefgpgknn',
    enabled: false, sizeBytes: 14518272, iconUrl: '', createdAt: TS('2026-11-26T09:31:00+08:00')
  },
  {
    id: 'nb_ua_override', name: 'UA 覆盖器（团队版）', version: '2.4.0',
    description: '按 --fingerprint-platform 同步 navigator.userAgent 与 client hints，注入失败的兜底层。',
    manifestVersion: 3, path: '/data/profiles/extensions/nb_ua_override/2.4.0',
    source: 'upload', sourceUrl: '', enabled: true, sizeBytes: 421888,
    iconUrl: extIcon('A', '#1d1d1d', '#a3cfff'), createdAt: TS('2026-11-18T15:02:00+08:00')
  },
  {
    id: 'nb_cookie_export', name: 'Cookie 导出器', version: '1.9.1',
    description: '把当前环境的 cookie 导出为 Netscape 格式，用于跨机迁移登录态；不含密码。',
    manifestVersion: 2, path: '/data/profiles/extensions/nb_cookie_export/1.9.1',
    source: 'crx', sourceUrl: '', enabled: true, sizeBytes: 293888, iconUrl: '',
    createdAt: TS('2026-11-12T11:48:00+08:00')
  },
  {
    id: 'gighmmpiobklfepjocnamgkkbiglidom', name: 'AdBlock — 最佳广告拦截器', version: '6.13.1',
    description: '与 uBlock 功能重叠，只在个别环境单独启用；同时开两个会抢 WebRequest 权限。',
    manifestVersion: 3, path: '/data/profiles/extensions/gighmmpiobklfepjocnamgkkbiglidom/6.13.1',
    source: 'webstore', sourceUrl: 'https://chromewebstore.google.com/detail/gighmmpiobklfepjocnamgkkbiglidom',
    enabled: false, sizeBytes: 9125888, iconUrl: '', createdAt: TS('2026-11-08T19:20:00+08:00')
  },
  {
    id: 'nb_fingerprint_probe', name: '指纹自检探针', version: '1.2.0',
    description: '内核自带：读取 canvas / WebGL / 时区 / 字体并回报给环境管理器，用于一致性核对。',
    manifestVersion: 3, path: '/data/profiles/extensions/nb_fingerprint_probe/1.2.0',
    source: 'builtin', sourceUrl: '', enabled: true, sizeBytes: 137216, iconUrl: '',
    createdAt: TS('2026-10-30T08:00:00+08:00')
  }
];

export const accountsList = [
  {
    id: 'acc_1001', platform: 'facebook', username: 'marla.whitfield', email: 'marla.whitfield@outlook.com',
    phone: '+1 415 555 0142', note: 'FB 主号 · 投放组 A', groupId: 'g1', status: 'active',
    createdAt: TS('2026-11-02T09:12:00+08:00'), updatedAt: TS('2026-12-04T20:38:00+08:00'),
    lastUsedAt: TS('2026-12-04T20:38:00+08:00'), hasPassword: true, boundWindowIds: ['w1']
  },
  {
    id: 'acc_1002', platform: 'tiktok', username: 'uk_lily.makes', email: 'lily.makes@gmail.com',
    phone: '+44 7700 900312', note: '英国区内容号 · 日更', groupId: 'g2', status: 'active',
    createdAt: TS('2026-11-05T13:40:00+08:00'), updatedAt: TS('2026-12-04T19:02:00+08:00'),
    lastUsedAt: TS('2026-12-04T19:02:00+08:00'), hasPassword: true, boundWindowIds: ['w2']
  },
  {
    id: 'acc_1003', platform: 'twitter', username: 'bluev_x01', email: 'bluev.x01@proton.me',
    phone: '', note: 'X 蓝 V 矩阵 #1', groupId: 'g2', status: 'active',
    createdAt: TS('2026-11-07T10:05:00+08:00'), updatedAt: TS('2026-12-04T20:44:00+08:00'),
    lastUsedAt: TS('2026-12-04T20:44:00+08:00'), hasPassword: true, boundWindowIds: ['w5']
  },
  {
    id: 'acc_1004', platform: 'facebook', username: 'de.seller.hoffmann', email: 'hoffmann.seller@web.de',
    phone: '+49 30 5550 118', note: '德国站卖家后台 · 双因素在手机上', groupId: 'g1', status: 'unverified',
    createdAt: TS('2026-11-11T16:22:00+08:00'), updatedAt: TS('2026-12-03T18:02:00+08:00'),
    lastUsedAt: TS('2026-12-03T18:02:00+08:00'), hasPassword: false, boundWindowIds: []
  },
  {
    id: 'acc_1005', platform: 'tiktok', username: 'sg.shop.customer', email: 'cs.shopee.sg@qq.com',
    phone: '+65 8123 4477', note: '新加坡店铺客服共用号', groupId: 'g1', status: 'active',
    createdAt: TS('2026-11-14T11:11:00+08:00'), updatedAt: TS('2026-12-04T12:20:00+08:00'),
    lastUsedAt: TS('2026-12-04T12:20:00+08:00'), hasPassword: true, boundWindowIds: ['w4']
  },
  {
    id: 'acc_1006', platform: 'twitter', username: 'jp_yt_archive', email: 'archive.jp@yahoo.co.jp',
    phone: '', note: '日本区养号，已限制发帖', groupId: 'g3', status: 'banned',
    createdAt: TS('2026-11-16T08:47:00+08:00'), updatedAt: TS('2026-11-30T21:10:00+08:00'),
    lastUsedAt: TS('2026-11-30T21:10:00+08:00'), hasPassword: true, boundWindowIds: []
  },
  {
    id: 'acc_1007', platform: 'custom', username: 'au_ebay_reseller', email: 'reseller.au@gmail.com',
    phone: '+61 400 555 019', note: 'eBay 澳洲站 · 关联号，勿与主号同 IP', groupId: 'g1', status: 'active',
    createdAt: TS('2026-11-20T15:30:00+08:00'), updatedAt: TS('2026-12-01T11:08:00+08:00'),
    lastUsedAt: TS('2026-12-01T11:08:00+08:00'), hasPassword: true, boundWindowIds: ['w8']
  },
  {
    id: 'acc_1008', platform: 'custom', username: 'br_kwai_test', email: 'kwai.br.test@outlook.com',
    phone: '+55 11 95555 2210', note: '巴西拉美区测试号，尚未验证手机', groupId: 'g3', status: 'unverified',
    createdAt: TS('2026-11-25T17:55:00+08:00'), updatedAt: TS('2026-11-28T14:03:00+08:00'),
    lastUsedAt: null, hasPassword: true, boundWindowIds: []
  }
];

export const scriptsList = [
  {
    id: 'scr_daily_checkin', name: 'TikTok 每日签到 + 点赞', onError: 'continue',
    description: '打开推荐页，等加载完，给前 3 条视频点赞并截图存档；某一步失败继续跑下一步。',
    steps: [
      { action: 'navigate', selector: '', value: '', url: 'https://www.tiktok.com/foryou', timeout: 30000 },
      { action: 'wait', selector: '[data-e2e="recommend-list-item-container"]', value: '12000', url: '', timeout: 15000 },
      { action: 'click', selector: '[data-e2e="like-icon"]', value: '', url: '', timeout: 5000 },
      { action: 'screenshot', selector: '', value: 'tiktok-checkin', url: '', timeout: 5000 }
    ],
    createdAt: TS('2026-11-21T10:00:00+08:00'), updatedAt: TS('2026-12-04T09:15:00+08:00')
  },
  {
    id: 'scr_fb_login_fill', name: 'Facebook 登录页填表', onError: 'stop',
    description: '打开登录页，填入账号池里的用户名与密码，不点提交（提交由人工确认）。',
    steps: [
      { action: 'navigate', selector: '', value: '', url: 'https://www.facebook.com/login', timeout: 30000 },
      { action: 'type', selector: '#email', value: '{{account.username}}', url: '', timeout: 8000 },
      { action: 'type', selector: '#pass', value: '{{account.password}}', url: '', timeout: 8000 },
      { action: 'assert', selector: '#email', value: 'marla.whitfield', url: '', timeout: 4000 }
    ],
    createdAt: TS('2026-11-27T14:20:00+08:00'), updatedAt: TS('2026-12-03T22:41:00+08:00')
  },
  {
    id: 'scr_fp_report', name: '指纹一致性自检', onError: 'stop',
    description: '读 navigator / WebGL / 时区，与配置逐项比对，不一致就截图并中止。',
    steps: [
      { action: 'navigate', selector: '', value: '', url: 'https://browserleaks.com/javascript', timeout: 30000 },
      { action: 'eval', selector: '', value: 'navigator.userAgent', url: '', timeout: 5000 },
      { action: 'assert', selector: '', value: 'Windows NT 10.0', url: '', timeout: 5000 },
      { action: 'screenshot', selector: '', value: 'fp-report', url: '', timeout: 5000 }
    ],
    createdAt: TS('2026-11-29T09:00:00+08:00'), updatedAt: TS('2026-12-02T16:30:00+08:00')
  }
];

/* 历史运行：logs 只给前若干条（真实接口的列表也只给最后 20 条），
   视图点开详情才去 /runs/{id} 拉全量。 */
export const runsList = [
  {
    id: 'run_20261204_0931', scriptId: 'scr_daily_checkin', windowId: 'w2', status: 'success',
    startedAt: TS('2026-12-04T09:31:00+08:00'), endedAt: TS('2026-12-04T09:31:42+08:00'), error: '',
    logs: [
      { seq: 1, at: TS('2026-12-04T09:31:00+08:00'), stepIndex: 0, action: 'navigate', ok: true, message: '已打开 https://www.tiktok.com/foryou', value: 'HTTP 200' },
      { seq: 2, at: TS('2026-12-04T09:31:09+08:00'), stepIndex: 1, action: 'wait', ok: true, message: '选择器已出现', value: '9021ms' },
      { seq: 3, at: TS('2026-12-04T09:31:12+08:00'), stepIndex: 2, action: 'click', ok: true, message: '已点击点赞按钮', value: '' },
      { seq: 4, at: TS('2026-12-04T09:31:41+08:00'), stepIndex: 3, action: 'screenshot', ok: true, message: '截图已保存', value: 'tiktok-checkin.png · 412 KB' }
    ]
  },
  {
    id: 'run_20261204_2044', scriptId: 'scr_fb_login_fill', windowId: 'w5', status: 'failed',
    startedAt: TS('2026-12-04T20:44:00+08:00'), endedAt: TS('2026-12-04T20:44:18+08:00'),
    error: 'step 3: 断言失败，期望值未出现在 #email 中',
    logs: [
      { seq: 1, at: TS('2026-12-04T20:44:00+08:00'), stepIndex: 0, action: 'navigate', ok: true, message: '已打开 https://www.facebook.com/login', value: 'HTTP 200' },
      { seq: 2, at: TS('2026-12-04T20:44:06+08:00'), stepIndex: 1, action: 'type', ok: true, message: '已填入 #email', value: 'marla.whitfield' },
      { seq: 3, at: TS('2026-12-04T20:44:11+08:00'), stepIndex: 2, action: 'type', ok: false, message: '选择器 #pass 未找到', value: '' },
      { seq: 4, at: TS('2026-12-04T20:44:18+08:00'), stepIndex: 3, action: 'assert', ok: false, message: '断言失败，onError=stop，已中止', value: '期望 marla.whitfield' }
    ]
  },
  {
    id: 'run_20261205_1010', scriptId: 'scr_fp_report', windowId: 'w1', status: 'cancelled',
    startedAt: TS('2026-12-05T10:10:00+08:00'), endedAt: TS('2026-12-05T10:10:07+08:00'), error: '用户取消',
    logs: [
      { seq: 1, at: TS('2026-12-05T10:10:00+08:00'), stepIndex: 0, action: 'navigate', ok: true, message: '已打开 https://browserleaks.com/javascript', value: 'HTTP 200' },
      { seq: 2, at: TS('2026-12-05T10:10:05+08:00'), stepIndex: 1, action: 'eval', ok: true, message: 'navigator.userAgent 已读取', value: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)…' },
      { seq: 3, at: TS('2026-12-05T10:10:07+08:00'), stepIndex: -1, action: 'cancel', ok: false, message: '运行被取消', value: '' }
    ]
  }
];
