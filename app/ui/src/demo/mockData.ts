export const DEMO_CURRENT_VERSION = 'v0.1.0-20261225.58719c8';
export const DEMO_NEXT_VERSION = 'v0.1.1-20261226.9a4e21c';

/** Splits long Whorl release tags like `v0.1.0-20261225.58719c8` into clean display parts */
export function splitVersionTag(raw: string): { short: string; build: string | null; full: string } {
  const full = raw.trim();
  const idx = full.indexOf('-');
  if (idx === -1) return { short: full, build: null, full };
  return {
    short: full.slice(0, idx),
    build: full.slice(idx + 1) || null,
    full
  };
}

export type ThemeId =
  | 'light'
  | 'high-contrast-light'
  | 'glacier-slate'
  | 'birch-paper'
  | 'dark'
  | 'high-contrast-dark'
  | 'deep-reef'
  | 'midnight-pine'
  | 'volcanic-basalt';

export interface ThemeMeta {
  id: ThemeId;
  label: string;
  mode: 'light' | 'dark';
  contrast: string;
  desc: string;
  swatches: [string, string, string];
}

export const V01_THEMES: ThemeMeta[] = [
  {
    id: 'light',
    label: '经典极简',
    mode: 'light',
    contrast: 'AAA 16.4:1',
    desc: '中性冷灰白底 + 纯黑主按钮',
    swatches: ['#F7F8FA', '#FFFFFF', '#18181B']
  },
  {
    id: 'high-contrast-light',
    label: '高对比浅色',
    mode: 'light',
    contrast: 'AAA 21.0:1',
    desc: '纯白高对比底色，满足 WCAG AAA 7:1 增强阅读标准',
    swatches: ['#FFFFFF', '#F2F4F7', '#004099']
  },
  {
    id: 'glacier-slate',
    label: '冰川板岩',
    mode: 'light',
    contrast: 'AAA 13.7:1',
    desc: '清爽冰蓝灰 + 冷静青蓝强调',
    swatches: ['#F2F6F9', '#E1EAF0', '#1F6F8B']
  },
  {
    id: 'birch-paper',
    label: '白桦暖纸',
    mode: 'light',
    contrast: 'AAA 15.2:1',
    desc: '柔和纸质米白，长时专注护眼',
    swatches: ['#FAF8F2', '#EFEADC', '#7A5D0F']
  },
  {
    id: 'dark',
    label: '经典暗夜',
    mode: 'dark',
    contrast: 'AAA 15.6:1',
    desc: '纯净深炭灰 + 高对比素白强调',
    swatches: ['#111318', '#181B22', '#F1F5F9']
  },
  {
    id: 'high-contrast-dark',
    label: '高对比深色',
    mode: 'dark',
    contrast: 'AAA 21.0:1',
    desc: '纯黑高对比底色，满足 WCAG AAA 7:1 增强阅读标准',
    swatches: ['#000000', '#0A0D12', '#67E8F9']
  },
  {
    id: 'deep-reef',
    label: '深海暗礁',
    mode: 'dark',
    contrast: 'AAA 15.1:1',
    desc: '深海蓝底 + 冰青色 AI 工具感',
    swatches: ['#0C1620', '#13222F', '#3FD0C9']
  },
  {
    id: 'midnight-pine',
    label: '午夜松林',
    mode: 'dark',
    contrast: 'AAA 15.3:1',
    desc: '极客松针深绿 + 翡翠青绿点缀',
    swatches: ['#0E1714', '#172420', '#5FC79A']
  },
  {
    id: 'volcanic-basalt',
    label: '火山玄武岩',
    mode: 'dark',
    contrast: 'AAA 14.9:1',
    desc: '沉稳深灰玄武岩 + 暖橙强调',
    swatches: ['#15171A', '#1F2328', '#F0915A']
  }
];

export type ProxyMode = 'direct' | 'socks5' | 'http' | 'https' | 'system';
export type WebRtcPolicy = 'webRtcProxy' | 'webRtcDisabled' | 'webRtcReal';
export type WindowSizePresetId = 'compact' | 'regular' | 'wide' | 'custom';

export interface WindowSizePreset {
  id: Exclude<WindowSizePresetId, 'custom'>;
  label: string;
  desc: string;
  width: number;
  height: number;
}

/** §3.2 Block 3: Window size presets (guaranteed 1:1 in 1080p / 2K / 4K tiers) */
export const WINDOW_SIZE_PRESETS: WindowSizePreset[] = [
  { id: 'compact', label: '1280 × 800', desc: '默认 · 紧凑', width: 1280, height: 800 },
  { id: 'regular', label: '1440 × 900', desc: '常规', width: 1440, height: 900 },
  { id: 'wide', label: '1600 × 960', desc: '宽屏', width: 1600, height: 960 }
];

/** §4.2 New Desktop Resolution Truth Table (No 900p, 1080p strictly dpr=1.0, HiDPI only on 2K/4K) */
export interface ScreenTierSummary {
  osLabel: 'Windows' | 'macOS' | 'Linux';
  displayLabel: string; // e.g. "1920×1080" | "2K 125%" | "4K 150%"
  logicalW: number;
  logicalH: number;
  dpr: number;
}

export const DESKTOP_SCREEN_TIERS: ScreenTierSummary[] = [
  { osLabel: 'Windows', displayLabel: '1920×1080', logicalW: 1920, logicalH: 1080, dpr: 1.0 },
  { osLabel: 'Windows', displayLabel: '2560×1440', logicalW: 2560, logicalH: 1440, dpr: 1.0 },
  { osLabel: 'Windows', displayLabel: '2K 125%', logicalW: 2048, logicalH: 1152, dpr: 1.25 },
  { osLabel: 'Windows', displayLabel: '4K 150%', logicalW: 2560, logicalH: 1440, dpr: 1.5 },
  { osLabel: 'Windows', displayLabel: '4K 200%', logicalW: 1920, logicalH: 1080, dpr: 2.0 }
];

export interface V01WindowProfile {
  id: string;
  name: string;
  remark: string;
  status: 'running' | 'stopped';
  proxyMode: ProxyMode;
  proxyHost: string;
  proxyPort: string;
  proxyUser: string;
  proxyPass: string;
  exitIp: string;
  exitCity: string;
  exitIsp: string;
  exitTimezone: string;
  exitLocale: string;
  declaredTimezone: string;
  declaredLocale: string;
  autoFollowExit: boolean;
  riskChanged: boolean;
  riskPrevious?: string;
  screen: ScreenTierSummary;
  windowWidth: number;
  windowHeight: number;
  webrtc: WebRtcPolicy;
  startUrl: string;
  deletedAt?: number;
  profileSizeBytes?: number;
  /** Internal only — strictly never shown or editable in UI per §1 & §3.2 */
  _internalSeed: number;
}

/** Lightweight byte formatter (B / KB / MB / GB) for demo disk usage labels */
export function fmtDemoBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB'] as const;
  let value = bytes;
  let unitIdx = 0;
  while (value >= 1024 && unitIdx < units.length - 1) {
    value /= 1024;
    unitIdx += 1;
  }
  if (unitIdx === 0) return `${Math.round(value)} B`;
  const rounded = Math.round(value * 10) / 10;
  return `${rounded} ${units[unitIdx]}`;
}

/** Strictly uses RFC 5737 TEST-NET IPs (192.0.2.x, 198.51.100.x, 203.0.113.x) */
export const INITIAL_V01_WINDOWS: V01WindowProfile[] = [
  {
    id: 'w-1',
    name: '主号 · 东京日常',
    remark: '独立住宅出口，自动对齐日语环境',
    status: 'running',
    proxyMode: 'socks5',
    proxyHost: '203.0.113.41',
    proxyPort: '10808',
    proxyUser: 'tokyo_node',
    proxyPass: 'demo-pass',
    exitIp: '203.0.113.41',
    exitCity: 'Tokyo',
    exitIsp: 'NTT Communications (Mock)',
    exitTimezone: 'Asia/Tokyo',
    exitLocale: 'ja-JP',
    declaredTimezone: 'Asia/Tokyo',
    declaredLocale: 'ja-JP',
    autoFollowExit: true,
    riskChanged: false,
    screen: DESKTOP_SCREEN_TIERS[0],
    windowWidth: 1280,
    windowHeight: 800,
    webrtc: 'webRtcProxy',
    startUrl: '',
    profileSizeBytes: 486 * 1024 * 1024,
    _internalSeed: 3910482
  },
  {
    id: 'w-2',
    name: '跨境店铺 A · 美西',
    remark: '固定洛杉矶节点，宽屏运营后台',
    status: 'running',
    proxyMode: 'socks5',
    proxyHost: '198.51.100.24',
    proxyPort: '10809',
    proxyUser: 'us_west_01',
    proxyPass: 'demo-pass',
    exitIp: '198.51.100.24',
    exitCity: 'Los Angeles',
    exitIsp: 'AT&T Residential (Mock)',
    exitTimezone: 'America/Los_Angeles',
    exitLocale: 'en-US',
    declaredTimezone: 'America/Los_Angeles',
    declaredLocale: 'en-US',
    autoFollowExit: true,
    riskChanged: false,
    screen: DESKTOP_SCREEN_TIERS[2],
    windowWidth: 1440,
    windowHeight: 900,
    webrtc: 'webRtcProxy',
    startUrl: 'https://example.com',
    profileSizeBytes: 328 * 1024 * 1024,
    _internalSeed: 8429103
  },
  {
    id: 'w-3',
    name: '欧洲社媒 · 法兰克福',
    remark: '检测到出口地区偏移，建议先核验对齐',
    status: 'stopped',
    proxyMode: 'http',
    proxyHost: '192.0.2.88',
    proxyPort: '8080',
    proxyUser: '',
    proxyPass: '',
    exitIp: '192.0.2.88',
    exitCity: 'Frankfurt',
    exitIsp: 'Deutsche Telekom (Mock)',
    exitTimezone: 'Europe/Berlin',
    exitLocale: 'de-DE',
    declaredTimezone: 'Europe/Amsterdam',
    declaredLocale: 'nl-NL',
    autoFollowExit: false,
    riskChanged: true,
    riskPrevious: 'Amsterdam (Europe/Amsterdam)',
    screen: DESKTOP_SCREEN_TIERS[0],
    windowWidth: 1280,
    windowHeight: 800,
    webrtc: 'webRtcDisabled',
    startUrl: '',
    profileSizeBytes: 214 * 1024 * 1024,
    _internalSeed: 6048219
  },
  {
    id: 'w-4',
    name: 'GitHub 独立开发',
    remark: '个人隐私隔离，直连本机网络',
    status: 'stopped',
    proxyMode: 'direct',
    proxyHost: '',
    proxyPort: '',
    proxyUser: '',
    proxyPass: '',
    exitIp: '本机直连',
    exitCity: 'Local',
    exitIsp: 'Direct Connection',
    exitTimezone: 'Asia/Shanghai',
    exitLocale: 'zh-CN',
    declaredTimezone: 'Asia/Shanghai',
    declaredLocale: 'zh-CN',
    autoFollowExit: true,
    riskChanged: false,
    screen: DESKTOP_SCREEN_TIERS[3],
    windowWidth: 1600,
    windowHeight: 960,
    webrtc: 'webRtcReal',
    startUrl: '',
    profileSizeBytes: 98 * 1024 * 1024,
    _internalSeed: 5192044
  },
  {
    id: 'w-5',
    name: '新加坡支付测试',
    remark: 'WebRTC 强制禁候选',
    status: 'stopped',
    proxyMode: 'https',
    proxyHost: '198.51.100.109',
    proxyPort: '8443',
    proxyUser: 'sg_pay',
    proxyPass: 'demo-pass',
    exitIp: '198.51.100.109',
    exitCity: 'Singapore',
    exitIsp: 'Singtel Fibre (Mock)',
    exitTimezone: 'Asia/Singapore',
    exitLocale: 'en-SG',
    declaredTimezone: 'Asia/Singapore',
    declaredLocale: 'en-SG',
    autoFollowExit: true,
    riskChanged: false,
    screen: DESKTOP_SCREEN_TIERS[1],
    windowWidth: 1440,
    windowHeight: 900,
    webrtc: 'webRtcDisabled',
    startUrl: '',
    profileSizeBytes: 642 * 1024 * 1024,
    _internalSeed: 1739205
  }
];

const DEMO_TRASH_BASE_TIME = Date.now();

/** Pre-seeded trash items (RFC 5737 TEST-NET IPs only) */
export const INITIAL_V01_TRASH_WINDOWS: V01WindowProfile[] = [
  {
    id: 'tw-1',
    name: '旧站群 · 香港备用',
    remark: '临时测试号，环境已停用',
    status: 'stopped',
    proxyMode: 'socks5',
    proxyHost: '192.0.2.114',
    proxyPort: '1080',
    proxyUser: 'hk_backup',
    proxyPass: 'demo-pass',
    exitIp: '192.0.2.114',
    exitCity: 'Hong Kong',
    exitIsp: 'HKT Residential (Mock)',
    exitTimezone: 'Asia/Hong_Kong',
    exitLocale: 'zh-HK',
    declaredTimezone: 'Asia/Hong_Kong',
    declaredLocale: 'zh-HK',
    autoFollowExit: true,
    riskChanged: false,
    screen: DESKTOP_SCREEN_TIERS[0],
    windowWidth: 1280,
    windowHeight: 800,
    webrtc: 'webRtcProxy',
    startUrl: '',
    deletedAt: DEMO_TRASH_BASE_TIME - 5 * 3600 * 1000,
    profileSizeBytes: 710 * 1024 * 1024,
    _internalSeed: 7731024
  },
  {
    id: 'tw-2',
    name: '广告户 · 新加坡旧环境',
    remark: '政策审核驳回，保留登录态备查',
    status: 'stopped',
    proxyMode: 'http',
    proxyHost: '198.51.100.77',
    proxyPort: '8080',
    proxyUser: '',
    proxyPass: '',
    exitIp: '198.51.100.77',
    exitCity: 'Singapore',
    exitIsp: 'Singtel Fibre (Mock)',
    exitTimezone: 'Asia/Singapore',
    exitLocale: 'en-SG',
    declaredTimezone: 'Asia/Singapore',
    declaredLocale: 'en-SG',
    autoFollowExit: true,
    riskChanged: false,
    screen: DESKTOP_SCREEN_TIERS[1],
    windowWidth: 1440,
    windowHeight: 900,
    webrtc: 'webRtcDisabled',
    startUrl: '',
    deletedAt: DEMO_TRASH_BASE_TIME - 6 * 24 * 3600 * 1000,
    profileSizeBytes: 318 * 1024 * 1024,
    _internalSeed: 5520193
  },
  {
    id: 'tw-3',
    name: '美区调研 · 芝加哥节点',
    remark: '项目已结束，节点已释放',
    status: 'stopped',
    proxyMode: 'socks5',
    proxyHost: '203.0.113.209',
    proxyPort: '10809',
    proxyUser: 'chi_research',
    proxyPass: 'demo-pass',
    exitIp: '203.0.113.209',
    exitCity: 'Chicago',
    exitIsp: 'Comcast Cable (Mock)',
    exitTimezone: 'America/Chicago',
    exitLocale: 'en-US',
    declaredTimezone: 'America/Chicago',
    declaredLocale: 'en-US',
    autoFollowExit: false,
    riskChanged: false,
    screen: DESKTOP_SCREEN_TIERS[2],
    windowWidth: 1600,
    windowHeight: 960,
    webrtc: 'webRtcProxy',
    startUrl: '',
    deletedAt: DEMO_TRASH_BASE_TIME - 26 * 24 * 3600 * 1000,
    profileSizeBytes: 512 * 1024 * 1024,
    _internalSeed: 9182374
  }
];

export const COMMON_TIMEZONES = [
  'Asia/Shanghai',
  'Asia/Tokyo',
  'Asia/Singapore',
  'America/Los_Angeles',
  'America/New_York',
  'Europe/London',
  'Europe/Berlin',
  'Europe/Amsterdam'
];

export function pickWeightedDesktopScreen(): ScreenTierSummary {
  const r = Math.random() * 100;
  if (r < 60) return DESKTOP_SCREEN_TIERS[0]; // 60% 1080p 1.0
  if (r < 75) return DESKTOP_SCREEN_TIERS[1]; // 15% 2K 1.0
  if (r < 90) return DESKTOP_SCREEN_TIERS[2]; // 15% 2K 1.25
  if (r < 96) return DESKTOP_SCREEN_TIERS[3]; // 6%  4K 1.5
  return DESKTOP_SCREEN_TIERS[4];             // 4%  4K 2.0
}

/** Lightweight client-side parser mirroring app/ui/src/lib/parse-proxy.ts */
export function parseProxyString(raw: string): {
  mode?: Exclude<ProxyMode, 'direct' | 'system'>;
  host: string;
  port: string;
  user?: string;
  pass?: string;
} | null {
  const text = raw.trim();
  if (!text) return null;

  // protocol://user:pass@host:port
  const urlMatch = text.match(/^(socks5|https?|socks5h):\/\/(?:([^:@\s]+)(?::([^@\s]*))?@)?([^:\s/]+):(\d{1,5})/i);
  if (urlMatch) {
    const rawProto = urlMatch[1].toLowerCase();
    const mode = rawProto.startsWith('socks5') ? 'socks5' : rawProto === 'https' ? 'https' : 'http';
    return {
      mode,
      user: urlMatch[2] || '',
      pass: urlMatch[3] || '',
      host: urlMatch[4],
      port: urlMatch[5]
    };
  }

  // host:port:user:pass or host:port
  const parts = text.split(':');
  if (parts.length === 2 && /^\d{1,5}$/.test(parts[1])) {
    return { host: parts[0], port: parts[1] };
  }
  if (parts.length === 4 && /^\d{1,5}$/.test(parts[1])) {
    return { host: parts[0], port: parts[1], user: parts[2], pass: parts[3] };
  }
  return null;
}
