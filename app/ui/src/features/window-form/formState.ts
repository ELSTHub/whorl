/* formState.ts — WindowConfigPage 表单状态、默认值、字段映射与四线一致性纯函数。 */

import { NEW_WINDOW_DEFAULTS } from '../../lib/window-defaults';
import type { ProxyModel, WindowModel } from '../../lib/types';

export type LocationMode = 'autoIp' | 'manual' | 'ask' | 'deny';
export type ProxyModeChoice = 'existing' | 'direct' | 'system' | 'socks5' | 'http' | 'https';
export type HeadlessChoice = 'default' | 'headful' | 'headless';

export interface WindowFormState {
  name: string; groupId: string; remark: string; platformId: string;
  headlessMode: HeadlessChoice;
  coreVersion: string; coreType: string; osType: string; osVersion: string;
  proxyMode: ProxyModeChoice; proxyId: string; proxyHost: string; proxyPort: string;
  proxyUsername: string; proxyPassword: string;
  seed: number; brand: string; brandVersion: string; userAgent: string; uaManual: boolean;
  deviceCpu: number; deviceMemory: number; screenWidth: number; screenHeight: number;
  webGlFirm: string; webGlVersion: string; maxTouchPoints: string; touchDeviceType: string;
  locationMode: LocationMode; latitude: string; longitude: string;
  webRtc: string; timezoneAuto: boolean; timezone: string; languageView: string; languageAuto: boolean;
  fingerprintNoise: boolean; canvasRandomSwitch: boolean; fontRandomSwitch: boolean;
  windowWidth: number; windowHeight: number; screenLocation: string; windowX: number; windowY: number;
  startupUrl: string; linkEngine: string; startupWorkbenchSwitch: boolean;
  bookSyncSwitch: boolean; historySyncSwitch: boolean; labelSyncSwitch: boolean; cookieSyncSwitch: boolean;
  passwordSyncSwitch: boolean; dbSyncSwitch: boolean; storageSyncSwitch: boolean; sessionSyncSwitch: boolean;
  startupCacheCleanSwitch: boolean; startupCookieCleanSwitch: boolean; startupStorageCleanSwitch: boolean;
  audioSwitch: boolean; pictureSwitch: boolean; videoSwitch: boolean;
  ipLocationPauseSwitch: boolean; ipChangeNoticeSwitch: boolean; portableCookies: boolean;
  deviceTlsErrorIgnoreSwitch: boolean; pluginId: string[];
}

export const DEFAULT_CORE_VERSION = '159.0.8154.34';
export const DEFAULT_CORE_LABEL = 'aliasmode-chromium 159.0.8154.34 (Stealth)';

export interface BrandMeta { value: string; label: string; version: string; suffixLabel: string }
export const BRANDS: BrandMeta[] = [
  { value: 'Chrome', label: 'Chrome（无后缀）', version: '159.0.0.0', suffixLabel: '无后缀' },
  { value: 'Edge', label: 'Edge（Edg/ 后缀）', version: '159.0.0.0', suffixLabel: 'Edg/' },
  { value: 'Opera', label: 'Opera（OPR/ 后缀）', version: '118.0.0.0', suffixLabel: 'OPR/' },
  { value: 'Vivaldi', label: 'Vivaldi（Vivaldi/ 后缀）', version: '6.9.3447.41', suffixLabel: 'Vivaldi/' }
];

export interface LocationModeMeta { key: LocationMode; label: string; locationAssable: string; location: string; desc: string }
export const LOCATION_MODES: LocationModeMeta[] = [
  { key: 'autoIp', label: '跟随代理出口', locationAssable: 'allow', location: 'autoIpMatch', desc: 'permissions 报 granted，坐标取代理出口城市级经纬度；代理无坐标时不编造。' },
  { key: 'manual', label: '手动坐标', locationAssable: 'allow', location: 'manualLocation', desc: 'permissions 报 granted，坐标固定使用下方经纬度，代理换城市也不变。' },
  { key: 'ask', label: '原生询问（默认）', locationAssable: 'ask', location: 'autoIpMatch', desc: 'permissions 报 prompt，getCurrentPosition 走浏览器原生询问弹框。' },
  { key: 'deny', label: '拒绝定位', locationAssable: 'deny', location: 'autoIpMatch', desc: 'permissions 报 denied，定位请求返回 PERMISSION_DENIED (code=1)。' }
];

export function locationModeOf(m: { locationAssable?: string; location?: string }): LocationMode {
  if (m.locationAssable === 'deny') return 'deny';
  if (m.location === 'manualLocation') return 'manual';
  if (m.locationAssable === 'ask') return 'ask';
  return 'autoIp';
}

export function locationPairFor(mode: LocationMode): { locationAssable: string; location: string } {
  const hit = LOCATION_MODES.find((x) => x.key === mode) || LOCATION_MODES[2];
  return { locationAssable: hit.locationAssable, location: hit.location };
}

export const TOUCH_DEVICE_MODES = [
  { value: 'auto', label: '自动判断（默认）', desc: '按屏幕档位 / 缩放 / 核数推形态：1920 起判触屏笔记本，小低分屏 + 低核数判平板。' },
  { value: 'laptop', label: '触屏笔记本 / 二合一', desc: '主指针报 fine（鼠标），pointer:fine=true、any-pointer 两者皆 true。' },
  { value: 'tablet', label: '触屏平板（无鼠标）', desc: '主指针报 coarse，pointer:coarse=true、hover:none、pointer:fine=false。' }
];

export function touchPointsEnabled(v: string | number | undefined): boolean {
  if (v === 'maxTouchPointsOff' || v === '' || v === undefined || v === null) return false;
  return Number(v) > 0;
}

export function stripBrandSuffix(ua: string): string {
  return String(ua || '')
    .replace(/\s+Edg\/[0-9.]+$/i, '').replace(/\s+OPR\/[0-9.]+$/i, '').replace(/\s+Vivaldi\/[0-9.]+$/i, '');
}

export function brandSuffix(brand: string, brandVersion: string): string {
  const meta = BRANDS.find((b) => b.value === brand);
  if (!meta || meta.value === 'Chrome') return '';
  const ver = brandVersion.trim() || meta.version;
  const tag = meta.value === 'Edge' ? 'Edg' : meta.value === 'Opera' ? 'OPR' : 'Vivaldi';
  return ` ${tag}/${ver}`;
}

export function deriveUa(osType: string, brand = 'Chrome', brandVersion = ''): string {
  const head = osType === 'macos' ? 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)'
    : osType === 'linux' ? 'Mozilla/5.0 (X11; Linux x86_64)' : 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)';
  return `${head} AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36${brandSuffix(brand, brandVersion)}`;
}

export function previewBrandUa(ua: string, osType: string, brand: string, brandVersion: string): string {
  const base = stripBrandSuffix(ua).trim() || deriveUa(osType, 'Chrome');
  return `${base}${brandSuffix(brand, brandVersion)}`;
}

export function detectHostOs(): { osType: string; label: string } {
  const ua = typeof navigator !== 'undefined' ? `${navigator.userAgent || ''} ${navigator.platform || ''}` : '';
  if (/Mac OS X|Macintosh|MacIntel/i.test(ua)) return { osType: 'macos', label: 'macOS' };
  if (/Linux/i.test(ua) && !/Windows/i.test(ua)) return { osType: 'linux', label: 'Linux' };
  return { osType: 'windows', label: 'Windows' };
}

const MASK64 = (1n << 64n) - 1n;
function splitmixStep(state: bigint): [bigint, bigint] {
  const s = (state + 0x9E3779B97F4A7C15n) & MASK64;
  let z = s;
  z = ((z ^ (z >> 30n)) * 0xBF58476D1CE4E5B9n) & MASK64;
  z = ((z ^ (z >> 27n)) * 0x94D049BB133111EBn) & MASK64;
  return [s, z ^ (z >> 31n)];
}
function nextInt(state: bigint, n: number): [bigint, number] {
  const [s, z] = splitmixStep(state);
  return [s, Number(z % BigInt(n))];
}

export const GPU_TABLE: Record<string, Array<[string, string]>> = {
  windows: [
    ['Google Inc. (NVIDIA)', 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)'],
    ['Google Inc. (NVIDIA)', 'ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 (0x00002882) Direct3D11 vs_5_0 ps_5_0, D3D11)'],
    ['Google Inc. (NVIDIA)', 'ANGLE (NVIDIA, NVIDIA GeForce RTX 4060 Laptop GPU (0x000028E0) Direct3D11 vs_5_0 ps_5_0, D3D11)'],
    ['Google Inc. (Intel)', 'ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)'],
    ['Google Inc. (AMD)', 'ANGLE (AMD, AMD Radeon 780M Graphics (0x00001900) Direct3D11 vs_5_0 ps_5_0, D3D11)']
  ],
  macos: [
    ['Google Inc. (Apple)', 'ANGLE (Apple, ANGLE Metal Renderer: Apple M4, Unspecified Version)'],
    ['Google Inc. (Apple)', 'ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)'],
    ['Google Inc. (Apple)', 'ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)'],
    ['Google Inc. (Apple)', 'ANGLE (Apple, ANGLE Metal Renderer: Apple M4 Pro, Unspecified Version)']
  ],
  linux: [
    ['Google Inc. (Intel)', 'ANGLE (Intel, Mesa Intel(R) UHD Graphics, OpenGL 4.6)'],
    ['Google Inc. (NVIDIA)', 'ANGLE (NVIDIA, NVIDIA GeForce RTX 3060, OpenGL 4.5)']
  ]
};

export const SCREEN_OPTIONS: ReadonlyArray<{ value: string; width: number; height: number; dpr: number; label: string }> = [
  { value: '1920x1080', width: 1920, height: 1080, dpr: 1, label: '1920 × 1080（标准 1080p · 100% 缩放）' },
  { value: '1536x864', width: 1536, height: 864, dpr: 1.25, label: '1536 × 864（1080p 物理屏 · 125% 缩放）' },
  { value: '2560x1440', width: 2560, height: 1440, dpr: 1, label: '2560 × 1440（2K / QHD）' },
  { value: '3840x2160', width: 3840, height: 2160, dpr: 1, label: '3840 × 2160（4K UHD）' }
];

const SCREEN_PRESETS: ReadonlyArray<readonly [number, number]> = [
  [1920, 1080], [1920, 1080], [1536, 864], [2560, 1440], [1920, 1080], [1536, 864], [2560, 1440]
];
const CPU_RAM_PAIRS = [[4, 8], [8, 16], [12, 16], [16, 32], [16, 16], [8, 32]] as const;

export function randomSeed(): number {
  if (typeof crypto !== 'undefined' && crypto.getRandomValues) {
    const buf = new Uint32Array(1);
    crypto.getRandomValues(buf);
    return 10000 + (buf[0] % 900000);
  }
  return 10000 + Math.floor(Math.random() * 900000);
}

/** 本地按 seed 确定性重算预览：seed / UA / CPU / 内存 / WebGL / 分辨率。 */
export function applySeedPreview(prev: WindowFormState, seed: number): WindowFormState {
  const cleanSeed = Math.max(10000, Math.floor(Number(seed) || randomSeed()));
  let st = (BigInt(cleanSeed) * 0x9E3779B97F4A7C15n) ^ (0xA1n * 0xC2B2AE3D27D4EB4Fn);
  const step = (n: number) => { const r = nextInt(st, n); st = r[0]; return r[1]; };
  const [cpu, mem] = CPU_RAM_PAIRS[step(CPU_RAM_PAIRS.length)];
  const [sw, sh] = SCREEN_PRESETS[step(SCREEN_PRESETS.length)];
  const gpuPool = GPU_TABLE[prev.osType] || GPU_TABLE.windows;
  const [vendor, renderer] = gpuPool[step(gpuPool.length)];
  return {
    ...prev, seed: cleanSeed, brand: 'Chrome', brandVersion: '159.0.0.0', uaManual: true,
    userAgent: deriveUa(prev.osType, 'Chrome', '159.0.0.0'),
    deviceCpu: cpu, deviceMemory: mem, screenWidth: sw, screenHeight: sh,
    webGlFirm: vendor, webGlVersion: renderer
  };
}

export function createInitialFormState(win?: WindowModel | null): WindowFormState {
  const host = detectHostOs();
  const d = NEW_WINDOW_DEFAULTS;
  const isEdit = Boolean(win);
  const seedRaw = Number(win?.seed);
  const seed = Number.isFinite(seedRaw) && seedRaw > 0 ? seedRaw : randomSeed();
  const osType = win?.osType && ['windows', 'macos', 'linux'].includes(win.osType) ? win.osType : host.osType;
  const brand = isEdit ? String(win?.brand || 'Chrome') : 'Chrome';
  const brandVersion = win?.brandVersion || (BRANDS.find((b) => b.value === brand)?.version ?? '159.0.0.0');
  const derivedUa = deriveUa(osType, brand, brandVersion);
  const timezoneAuto = isEdit
    ? win?.autoTimezoneFromProxy !== undefined ? Boolean(win?.autoTimezoneFromProxy) && !win?.timezoneManual : !win?.timezoneManual
    : true;
  const gpuPool = GPU_TABLE[osType] || GPU_TABLE.windows;
  const base: WindowFormState = {
    name: win?.name || '', groupId: win?.groupId || '', remark: win?.remark || d.remark, platformId: win?.platformId || '',
    headlessMode: win?.headless === true ? 'headless' : win?.headless === false ? 'headful' : 'default',
    coreVersion: win?.coreVersion || DEFAULT_CORE_VERSION, coreType: win?.coreType || 'chrome', osType,
    osVersion: win?.osVersion || (osType === 'macos' ? 'macOS 15.1 Sequoia' : osType === 'linux' ? 'Ubuntu 24.04' : 'Windows 11 23H2'),
    proxyMode: win?.proxyId ? 'existing' : 'direct', proxyId: win?.proxyId || '',
    proxyHost: win?.proxy?.host || '', proxyPort: win?.proxy?.port ? String(win.proxy.port) : '', proxyUsername: '', proxyPassword: '',
    seed, brand, brandVersion, userAgent: win?.userAgent || derivedUa, uaManual: Boolean(win?.userAgentManual),
    deviceCpu: Number(win?.deviceCpu) || 8, deviceMemory: Number(win?.deviceMemory) || d.deviceMemory, screenWidth: 1920, screenHeight: 1080,
    webGlFirm: win?.webGlFirm || gpuPool[0][0], webGlVersion: win?.webGlVersion || gpuPool[0][1],
    maxTouchPoints: win == null || win.maxTouchPoints === undefined || win.maxTouchPoints === 0 || win.maxTouchPoints === 'maxTouchPointsOff' ? 'maxTouchPointsOff' : String(win.maxTouchPoints),
    touchDeviceType: win?.touchDeviceType || 'auto',
    locationMode: locationModeOf({ locationAssable: win?.locationAssable || d.locationAssable, location: win?.location || d.location }),
    latitude: win?.latitude !== undefined ? String(win.latitude) : '0',
    longitude: win?.longitude !== undefined ? String(win.longitude) : '0',
    webRtc: win?.webRtc || d.webRtc, timezoneAuto,
    timezone: win?.timezone || d.timezone, languageView: win?.languageView || 'en-US',
    languageAuto: isEdit ? !(win?.languageManual ?? false) : true,
    fingerprintNoise: isEdit ? Boolean(win?.fingerprintNoise) : false,
    canvasRandomSwitch: win?.canvasRandomSwitch ?? d.canvasRandomSwitch, fontRandomSwitch: win?.fontRandomSwitch ?? d.fontRandomSwitch,
    windowWidth: win?.windowWidth || d.windowWidth, windowHeight: win?.windowHeight || d.windowHeight,
    screenLocation: win?.screenLocation || d.screenLocation, windowX: win?.windowX ?? d.windowX, windowY: win?.windowY ?? d.windowY,
    startupUrl: win?.startupUrl || d.startupUrl, linkEngine: win?.linkEngine || d.linkEngine,
    startupWorkbenchSwitch: win?.startupWorkbenchSwitch ?? d.startupWorkbenchSwitch,
    bookSyncSwitch: win?.bookSyncSwitch ?? d.bookSyncSwitch, historySyncSwitch: win?.historySyncSwitch ?? d.historySyncSwitch,
    labelSyncSwitch: win?.labelSyncSwitch ?? d.labelSyncSwitch, cookieSyncSwitch: win?.cookieSyncSwitch ?? d.cookieSyncSwitch,
    passwordSyncSwitch: win?.passwordSyncSwitch ?? d.passwordSyncSwitch, dbSyncSwitch: win?.dbSyncSwitch ?? d.dbSyncSwitch,
    storageSyncSwitch: win?.storageSyncSwitch ?? d.storageSyncSwitch, sessionSyncSwitch: win?.sessionSyncSwitch ?? d.sessionSyncSwitch,
    startupCacheCleanSwitch: win?.startupCacheCleanSwitch ?? d.startupCacheCleanSwitch,
    startupCookieCleanSwitch: win?.startupCookieCleanSwitch ?? d.startupCookieCleanSwitch,
    startupStorageCleanSwitch: win?.startupStorageCleanSwitch ?? d.startupStorageCleanSwitch,
    audioSwitch: win?.audioSwitch ?? d.audioSwitch, pictureSwitch: win?.pictureSwitch ?? d.pictureSwitch, videoSwitch: win?.videoSwitch ?? d.videoSwitch,
    ipLocationPauseSwitch: win?.ipLocationPauseSwitch ?? d.ipLocationPauseSwitch, ipChangeNoticeSwitch: win?.ipChangeNoticeSwitch ?? d.ipChangeNoticeSwitch,
    portableCookies: win?.portableCookies ?? d.portableCookies, deviceTlsErrorIgnoreSwitch: win?.deviceTlsErrorIgnoreSwitch ?? d.deviceTlsErrorIgnoreSwitch,
    pluginId: Array.isArray(win?.pluginId) ? [...(win?.pluginId || [])] : []
  };
  if (win?.screenPreset) {
    const [pw, ph] = String(win.screenPreset).split('x').map(Number);
    if (pw > 0 && ph > 0) {
      base.screenWidth = pw;
      base.screenHeight = ph;
      return base;
    }
  }
  const expectedScreen = (win as (WindowModel & { expectedScreen?: { width?: number; height?: number } }) | null)?.expectedScreen;
  if (expectedScreen?.width && expectedScreen?.height
    && SCREEN_OPTIONS.some((o) => o.width === expectedScreen.width && o.height === expectedScreen.height)) {
    base.screenWidth = expectedScreen.width;
    base.screenHeight = expectedScreen.height;
    return base;
  }
  if (isEdit) {
    base.screenWidth = 1920;
    base.screenHeight = 1080;
    return base;
  }
  return applySeedPreview(base, base.seed);
}

export const TZ_LOCALE_MAP: Record<string, string[]> = {
  'America/New_York': ['en-US', 'es-US'], 'America/Chicago': ['en-US', 'es-US'], 'America/Denver': ['en-US', 'es-US'],
  'America/Los_Angeles': ['en-US', 'es-US', 'zh-CN'], 'America/Toronto': ['en-CA', 'en-US', 'fr-CA'], 'America/Sao_Paulo': ['pt-BR'],
  'Europe/London': ['en-GB'], 'Europe/Paris': ['fr-FR'], 'Europe/Berlin': ['de-DE'], 'Europe/Amsterdam': ['nl-NL', 'en-US'],
  'Europe/Moscow': ['ru-RU'], 'Europe/Istanbul': ['tr-TR'], 'Europe/Lisbon': ['pt-PT'], 'Europe/Athens': ['el-GR'], 'Asia/Shanghai': ['zh-CN'], 'Asia/Tokyo': ['ja-JP'], 'Asia/Seoul': ['ko-KR'],
  'Asia/Singapore': ['en-SG', 'zh-CN', 'en-GB', 'en-US'], 'Asia/Bangkok': ['th-TH', 'en-US'], 'Asia/Ho_Chi_Minh': ['vi-VN', 'en-US'],
  'Asia/Jakarta': ['id-ID', 'en-US'], 'Asia/Kolkata': ['en-IN', 'hi-IN', 'en-GB'], 'Asia/Dubai': ['en-AE', 'en-GB', 'ar-AE'],
  'Asia/Riyadh': ['ar-SA', 'en-US'], 'Australia/Sydney': ['en-AU']
};

export function localeAllowedForTz(locale: string, tz: string): boolean {
  const allowed = TZ_LOCALE_MAP[tz];
  return !allowed || allowed.includes(locale);
}

export interface SummaryInput {
  form: WindowFormState; proxies?: ProxyModel[]; exitTimezone?: string; exitIp?: string; boundProxyOverride?: ProxyModel | null;
}
export interface ConsistencySummary {
  scoreValue: number; scoreText: string; consistent: boolean; badgeText: string; warnings: string[];
  kernelShort: string; osLabel: string; tzShort: string; tzLangText: string; proxyTimezone: string;
}

function shortTz(tz: string): string {
  const known: Record<string, string> = {
    'America/New_York': 'America/NY', 'America/Los_Angeles': 'America/LA', 'America/Chicago': 'America/CHI', 'America/Toronto': 'America/TOR'
  };
  return known[tz] || tz || '自动';
}

export function computeSummary({ form, proxies = [], exitTimezone, exitIp, boundProxyOverride }: SummaryInput): ConsistencySummary {
  const warnings: string[] = [];
  const boundProxy = boundProxyOverride !== undefined ? boundProxyOverride : (proxies || []).find((p) => p.id === form.proxyId) || null;
  const proxyTz = (exitTimezone || boundProxy?.timezone || '').trim();
  const proxyIp = (exitIp || boundProxy?.exitIp || '').trim();
  const ua = form.userAgent.trim() || deriveUa(form.osType, form.brand, form.brandVersion);
  const osTokenOk = form.osType === 'macos' ? /Macintosh|Mac OS X/i.test(ua) : form.osType === 'linux' ? /Linux/i.test(ua) : /Windows NT/i.test(ua);
  const deviceChecks = [Boolean(ua) && osTokenOk, form.deviceCpu >= 2, form.deviceMemory >= 2, Boolean(form.webGlFirm.trim()), Boolean(form.webGlVersion.trim())];
  const deviceScore = (deviceChecks.filter(Boolean).length / deviceChecks.length) * 100;
  if (!osTokenOk) warnings.push('UA 平台标识与宿主 OS 不一致');
  else if (deviceScore < 100) warnings.push('设备指纹参数（CPU / 内存 / WebGL）存在空缺');

  const isRelayCustom = ['socks5', 'http', 'https'].includes(form.proxyMode);
  const portNum = Number(form.proxyPort);
  const customValid = Boolean(form.proxyHost.trim()) && portNum >= 1 && portNum <= 65535;
  const hasRoute = form.proxyMode !== 'existing' || Boolean(form.proxyId);
  const netNodeOk = form.proxyMode === 'existing' ? Boolean(boundProxy || form.proxyId) : (isRelayCustom ? customValid : true);
  let netScore = (hasRoute ? 45 : 0) + (netNodeOk ? 35 : 0) + (proxyIp || form.proxyMode === 'direct' || form.proxyMode === 'system' ? 20 : 0);
  if (isRelayCustom && !customValid) { netScore = 45; warnings.push('独立代理主机或端口未填写完整'); }

  const effectiveTz = form.timezoneAuto && proxyTz ? proxyTz : form.timezone;
  let tzAlign = 40;
  if (proxyTz) {
    if (effectiveTz !== proxyTz) { tzAlign = 0; warnings.push(`手工时区 ${effectiveTz || '(空)'} 与出口时区 ${proxyTz} 不一致`); }
  } else if (form.timezoneAuto) {
    tzAlign = 40;
  } else {
    tzAlign = 24;
    warnings.push('手动时区尚未校验出口 IP 一致性');
  }
  const tzScore = (Boolean(form.timezone) || form.timezoneAuto ? 60 : 0) + tzAlign;

  const langAutoPreview = form.languageAuto ? (proxyTz ? (TZ_LOCALE_MAP[proxyTz]?.[0] || form.languageView) : '') : form.languageView;
  const langNonEmpty = Boolean(form.languageAuto || langAutoPreview.trim());
  const localeOk = langNonEmpty && (form.languageAuto ? true : (Boolean(effectiveTz) && localeAllowedForTz(form.languageView, effectiveTz)));
  if (!form.languageAuto && langAutoPreview.trim() && !localeOk) warnings.push(`语言 ${form.languageView} 与时区 ${effectiveTz} 组合罕见`);
  const langScore = (langNonEmpty ? 50 : 0) + (localeOk ? 50 : 0);

  const scoreValue = Math.max(0, Math.min(100, deviceScore * 0.3 + netScore * 0.25 + tzScore * 0.25 + langScore * 0.2));
  const major = String(form.coreVersion).match(/\d+/)?.[0] || '159';
  return {
    scoreValue: Math.round(scoreValue * 10) / 10, scoreText: `${(Math.round(scoreValue * 10) / 10).toFixed(1)}%`,
    consistent: warnings.length === 0,
    badgeText: warnings.length === 0 ? '四线一致' : (warnings.some((w) => w.includes('时区')) ? '时区待对齐' : '存在特征冲突'),
    warnings, kernelShort: `Cr${major} · 宿主机锁定`,
    osLabel: form.osType === 'macos' ? 'macOS' : form.osType === 'linux' ? 'Linux' : 'Windows',
    tzShort: shortTz(effectiveTz), tzLangText: `${shortTz(effectiveTz)} · ${langAutoPreview || (form.languageAuto ? '自动' : form.languageView)}`, proxyTimezone: proxyTz
  };
}

export interface BuildPayloadOptions { proxyIdOverride?: string }

export function buildWindowPayload(form: WindowFormState, opts: BuildPayloadOptions = {}): Record<string, unknown> {
  const loc = locationPairFor(form.locationMode);
  const proxyId = opts.proxyIdOverride !== undefined ? opts.proxyIdOverride : (form.proxyMode === 'existing' ? form.proxyId : '');
  const payload: Record<string, unknown> = {
    name: form.name.trim(), groupId: form.groupId, remark: form.remark, platformId: form.platformId, proxyId,
    headless: form.headlessMode === 'headless' ? true : form.headlessMode === 'headful' ? false : null,
    osType: form.osType, osVersion: form.osVersion, coreVersion: form.coreVersion, coreType: form.coreType || 'chrome',
    brand: form.brand, brandVersion: form.brand ? form.brandVersion : '',
    deviceCpu: Number(form.deviceCpu) || 8, deviceMemory: Number(form.deviceMemory) || 8,
    webGlSwitch: true, webGlRandomSwitch: false, webGlFirm: form.webGlFirm, webGlVersion: form.webGlVersion,
    maxTouchPoints: touchPointsEnabled(form.maxTouchPoints) ? Number(form.maxTouchPoints) : 0,
    touchDeviceType: touchPointsEnabled(form.maxTouchPoints) ? form.touchDeviceType || 'auto' : 'auto',
    locationAssable: loc.locationAssable, location: loc.location,
    latitude: Number(form.latitude) || 0, longitude: Number(form.longitude) || 0, webRtc: form.webRtc,
    timezone: form.timezoneAuto ? '' : form.timezone, autoTimezoneFromProxy: form.timezoneAuto,
    languageView: form.languageAuto ? '' : (form.languageView || 'en-US'),
    languageManual: !form.languageAuto,
    seed: form.seed,
    fingerprintNoise: form.fingerprintNoise, canvasRandomSwitch: form.canvasRandomSwitch, fontRandomSwitch: form.fontRandomSwitch,
    screenLocation: form.screenLocation, windowWidth: Number(form.windowWidth) || 1280, windowHeight: Number(form.windowHeight) || 800,
    windowX: Number(form.windowX) || 0, windowY: Number(form.windowY) || 0,
    startupUrl: form.startupUrl || 'https://www.google.com', linkEngine: form.linkEngine || 'linkEngineGoogle',
    startupWorkbenchSwitch: form.startupWorkbenchSwitch,
    bookSyncSwitch: form.bookSyncSwitch, historySyncSwitch: form.historySyncSwitch, labelSyncSwitch: form.labelSyncSwitch,
    cookieSyncSwitch: form.cookieSyncSwitch, passwordSyncSwitch: form.passwordSyncSwitch, dbSyncSwitch: form.dbSyncSwitch,
    storageSyncSwitch: form.storageSyncSwitch, sessionSyncSwitch: form.sessionSyncSwitch,
    startupCacheCleanSwitch: form.startupCacheCleanSwitch, startupCookieCleanSwitch: form.startupCookieCleanSwitch,
    startupStorageCleanSwitch: form.startupStorageCleanSwitch,
    audioSwitch: form.audioSwitch, pictureSwitch: form.pictureSwitch, videoSwitch: form.videoSwitch,
    ipLocationPauseSwitch: form.ipLocationPauseSwitch, ipChangeNoticeSwitch: form.ipChangeNoticeSwitch,
    portableCookies: form.portableCookies, deviceTlsErrorIgnoreSwitch: form.deviceTlsErrorIgnoreSwitch, pluginId: [...form.pluginId]
  };
  // UA 仅在用户显式手工修改或「重生成 Seed」覆盖时下发，避免冻结服务端派生 UA。
  if (form.uaManual) payload.userAgent = form.userAgent.trim();
  const presetKey = `${form.screenWidth}x${form.screenHeight}`;
  payload.screenPreset = SCREEN_OPTIONS.some((o) => o.value === presetKey) ? presetKey : '1920x1080';
  return payload;
}

export const SYNC_SWITCHES: Array<{ key: keyof WindowFormState; label: string; desc: string }> = [
  { key: 'bookSyncSwitch', label: '书签', desc: '导出/导入包含收藏夹' }, { key: 'historySyncSwitch', label: '历史记录', desc: '导出/导入包含浏览历史' },
  { key: 'labelSyncSwitch', label: '活动标签', desc: '导出/导入包含打开的标签页' }, { key: 'cookieSyncSwitch', label: 'Cookie', desc: '导出/导入包含 Cookie' },
  { key: 'passwordSyncSwitch', label: '密码/表单', desc: '导出/导入包含账号与表单' }, { key: 'dbSyncSwitch', label: 'IndexedDB', desc: '导出/导入包含 IndexedDB' },
  { key: 'storageSyncSwitch', label: 'Local Storage', desc: '导出/导入包含 localStorage' }, { key: 'sessionSyncSwitch', label: 'Session', desc: '导出/导入包含 sessionStorage' }
];

export const CLEAN_SWITCHES: Array<{ key: keyof WindowFormState; label: string }> = [
  { key: 'startupCacheCleanSwitch', label: '启动清理缓存' }, { key: 'startupCookieCleanSwitch', label: '启动清理 Cookie' },
  { key: 'startupStorageCleanSwitch', label: '启动清理本地存储' }
];

export const ANCHORS: Array<{ value: string; label: string }> = [
  { value: 'TOP_LEFT', label: '左上' }, { value: 'TOP_RIGHT', label: '右上' }, { value: 'CUSTOM', label: '自定义' },
  { value: 'LEFT', label: '左' }, { value: 'RIGHT', label: '右' }, { value: 'BOTTOM_LEFT', label: '左下' }, { value: 'BOTTOM_RIGHT', label: '右下' }
];

export const EXTRA_LANGUAGES = [
  { code: 'en-SG', label: 'English (Singapore)' }, { code: 'es-MX', label: 'Español (México)' },
  { code: 'es-AR', label: 'Español (Argentina)' }, { code: 'fr-CA', label: 'Français (Canada)' },
  { code: 'zh-HK', label: '中文 (香港)' }, { code: 'ar-AE', label: 'العربية (UAE)' }
];
