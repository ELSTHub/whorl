/* types.ts — Whorl 前端冻结业务契约类型（对齐 app/core-rs 模型与 normalize/api 边界）。 */

export type ThemeMode = 'light' | 'dark' | 'system';
export type MockMode = 'on' | 'off' | 'auto';
export type ShellKind = 'electron' | 'tauri' | 'web';
export type ProfileMode = 'stealth' | 'daily';
export type WindowStatus = 'stopped' | 'running' | 'error';
export type NetworkMode = 'direct' | 'system' | 'relay';
export type ProxyStatus = 'ok' | 'error' | 'unknown';
export type KernelStatus = 'installed' | 'available' | 'repair';
export type ToastType = 'info' | 'ok' | 'error' | 'warning';

export interface ProxyModel {
  id: string;
  name?: string;
  protocol: string;
  host: string;
  port: number;
  username?: string;
  password?: string;
  account?: string;
  maskedPassword?: string;
  hasPassword?: boolean;
  remark?: string;
  workspaceId?: string;
  exitIp?: string;
  country?: string;
  region?: string;
  city?: string;
  flag?: string;
  timezone?: string;
  isp?: string;
  lat?: number;
  lon?: number;
  latency?: number;
  latencyMs?: number;
  status?: ProxyStatus | string;
  renewable?: boolean;
  lastCheckAt?: string | number | null;
  lastCheckOk?: boolean;
  lastError?: string;
  createdAt?: string | number | null;
  updatedAt?: string | number | null;
  raw?: string;
  lineNo?: number;
  [key: string]: unknown;
}

export interface GroupModel {
  id: string;
  name: string;
  color?: string | number;
  count?: number;
  workspaceId?: string;
  createdAt?: string | number | null;
  updatedAt?: string | number | null;
  [key: string]: unknown;
}

export interface RiskEvent {
  type?: string;
  from?: string;
  to?: string;
  at?: string | number | null;
  message?: string;
  exitIp?: string;
  country?: string;
  city?: string;
  isp?: string;
  [key: string]: unknown;
}

export interface RiskSummary {
  count: number;
  last?: RiskEvent | null;
}

export interface WindowRiskSummary extends RiskSummary {
  changed?: boolean;
  last?: {
    type?: string;
    from?: string;
    to?: string;
    at?: string | null;
    message?: string;
    exitIp?: string;
    [key: string]: unknown;
  } | null;
}

export interface WindowModel {
  id: string;
  name: string;
  status: WindowStatus;
  seq?: number;
  pinned?: boolean;
  groupId?: string;
  remark?: string;
  teamId?: string;
  ownerUserId?: string;
  workspaceId?: string;
  proxyId?: string;
  platformId?: string;
  pluginId?: string[];
  pluginAll?: boolean;
  headless?: boolean | null;
  screenPreset?: string | null;
  languageView?: string;
  timezone?: string;
  timezoneManual?: boolean;
  languageManual?: boolean;
  autoTimezoneFromProxy?: boolean;
  screenLocation?: string;
  windowWidth?: number;
  windowHeight?: number;
  windowX?: number;
  windowY?: number;
  locationAssable?: string;
  location?: string;
  longitude?: number | string;
  latitude?: number | string;
  audioSwitch?: boolean;
  pictureSwitch?: boolean;
  videoSwitch?: boolean;
  startupUrl?: string;
  linkEngine?: string;
  startupWorkbenchSwitch?: boolean;
  bookSyncSwitch?: boolean;
  historySyncSwitch?: boolean;
  labelSyncSwitch?: boolean;
  cookieSyncSwitch?: boolean;
  passwordSyncSwitch?: boolean;
  dbSyncSwitch?: boolean;
  storageSyncSwitch?: boolean;
  sessionSyncSwitch?: boolean;
  startupCacheCleanSwitch?: boolean;
  startupCookieCleanSwitch?: boolean;
  startupStorageCleanSwitch?: boolean;
  ipLocationPauseSwitch?: boolean;
  ipChangeNoticeSwitch?: boolean;
  osType?: string;
  osVersion?: string;
  coreVersion?: string;
  coreType?: string;
  userAgent?: string;
  userAgentManual?: boolean;
  webRtc?: string;
  deviceCpu?: number;
  deviceMemory?: number;
  maxTouchPoints?: number | string;
  touchDeviceType?: string;
  webGlSwitch?: boolean;
  webGlRandomSwitch?: boolean;
  webGlFirm?: string;
  webGlVersion?: string;
  deviceGpuAccelerateSwitch?: boolean;
  canvasRandomSwitch?: boolean;
  fontRandomSwitch?: boolean;
  fingerprintNoise?: boolean;
  hostGpu?: boolean;
  hideMediaDevices?: boolean;
  allowedLocalFonts?: string[];
  deviceTlsErrorIgnoreSwitch?: boolean;
  seed?: number | string;
  canvasSeed?: number | string;
  cookieSeed?: number | string;
  clientRectsValue?: number;
  storageQuota?: number | string;
  taskbarHeight?: number | string;
  searchEngine?: string;
  portableCookies?: boolean;
  platformVersion?: string;
  brand?: string;
  brandVersion?: string;
  profileMode?: ProfileMode | string;
  /* 运行时与展开派生字段（normalize 后形态） */
  running?: boolean;
  port?: number;
  cdpWindowId?: string;
  injectionLost?: boolean;
  injectionMode?: string;
  risk?: WindowRiskSummary;
  proxy?: ProxyModel | null;
  group?: GroupModel | null;
  createdAt?: string | number | null;
  updatedAt?: string | number | null;
  lastOpenAt?: string | number | null;
  deletedAt?: number;
  profileBytes?: number;
}

export type WindowDraft = Partial<WindowModel> & { name?: string };

export interface WindowFilter {
  q?: string;
  status?: string;
  groupId?: string;
  profileMode?: string;
  proxyId?: string;
  [key: string]: string | number | boolean | undefined;
}

export interface EffectiveNetwork {
  mode?: NetworkMode | string;
  proxyServer?: string;
  noProxyServer?: string;
  source?: string;
  relay?: string | RelayConfig | null;
  relayHost?: string;
  relayPort?: number;
  relayProtocol?: string;
  target?: string;
  envKey?: string;
  warnings?: string[];
  args?: string[];
  [key: string]: unknown;
}

export interface RelayConfig {
  id?: string;
  host?: string;
  port?: number | string;
  protocol?: string;
}

export interface NetworkState {
  mode: NetworkMode;
  relay?: string | RelayConfig;
  relayHost?: string;
  relayPort?: number;
  relayProtocol?: string;
  effective?: EffectiveNetwork;
  [key: string]: unknown;
}

export type * from './types-ext';
import type { ExportTypeDef as BaseExportTypeDef } from './types-ext';

export interface ExportTypeDef extends BaseExportTypeDef {
  portable?: boolean;
  note?: string;
}

export interface ExportBundleOptions {
  passphrase: string;
  types?: string[];
  includeProxy?: boolean;
}

export interface ImportBundleOptions {
  file: File | Blob;
  filename?: string;
  passphrase: string;
  targetWindowId?: string;
  newName?: string;
  includeProxy?: boolean;
  restoreConfig?: boolean;
}

export interface CookieRestoreReport {
  total: number;
  imported: number;
  expired: number;
  failed: number;
  errors?: string[];
}

export interface ImportBundleResult {
  ok: boolean;
  window?: WindowModel;
  windowId: string;
  created: boolean;
  proxyBound?: boolean;
  proxyCreated?: boolean;
  cookies?: CookieRestoreReport;
  types?: Record<string, number>;
  files?: number;
  skipped?: number;
  skippedReasons?: Record<string, string>;
  bytes?: number;
  warnings?: string[];
  mock?: boolean;
  degraded?: string;
}

export interface ExportBundleResult {
  blob: Blob;
  headers: {
    format?: string;
    types?: string;
    skipped?: string;
    cookies?: string;
    hasProxy?: string;
    note?: string;
  };
  filename: string;
  mock?: boolean;
  degraded?: string;
}

export interface BackendInfo {
  baseUrl: string;
  apiKey: string;
  port: number;
  running: boolean;
  error?: string;
  localApiActive?: boolean;
  localApiAddr?: string;
  localApiFromEnv?: boolean;
}

export interface ApiKeyInfo {
  value: string;
  createdAt?: string;
  lastUsedAt?: string | null;
}

export interface SettingsModel {
  lockProxyFingerprint?: boolean;
  theme?: string;
  ipCheckService?: string;
  cacheDir?: string;
  cleanCycle?: number;
  diskLimit?: number;
  memoryLimit?: number;
  autoStart?: boolean;
  language?: string;
  shortcut?: string;
  headless?: boolean;
  startPort?: number;
  defaultOsType?: string;
  defaultCore?: string;
  apiKey?: string;
  apiAddr?: string;
  kernelPath?: string;
  display?: string;
  verifyOnOpen?: boolean;
  apiKeyCreatedAt?: number;
  apiKeyLastUsedAt?: number;
  minimizeToTray?: boolean;
  defaultProxyEnabled?: boolean;
  defaultProxyProtocol?: string;
  defaultProxyHost?: string;
  defaultProxyPort?: number;
  defaultProxyUsername?: string;
  defaultProxyHasPassword?: boolean;
  [key: string]: unknown;
}

export interface HealthInfo { status?: string; version?: string; kernel?: string; uptime?: number; [key: string]: unknown }

export interface WindowTemplate {
  id: string;
  name: string;
  description?: string;
  createdAt?: number;
  updatedAt?: number;
  osType?: string;
  coreType?: string;
  brand?: string;
  screenPreset?: string | null;
  windowWidth?: number;
  windowHeight?: number;
  deviceCpu?: number;
  deviceMemory?: number;
  languageView?: string;
  timezone?: string;
  autoTimezoneFromProxy?: boolean;
  webRtc?: string;
  fingerprintNoise?: boolean;
  location?: string;
  linkEngine?: string;
  startupUrl?: string;
  groupId?: string;
  headless?: boolean | null;
  hostGpu?: boolean;
  hideMediaDevices?: boolean;
  allowedLocalFonts?: string[];
  /** 仅创建请求使用：从已有窗口提取可复用配置。 */
  fromWindowId?: string;
}

export interface SimilarityPair {
  windowA: string;
  windowB: string;
  windowAName?: string;
  windowBName?: string;
  score: number;
  sameSeed: boolean;
  sharedAxes: string[];
}

export interface SimilarityReport {
  totalWindows: number;
  checkedPairs: number;
  threshold: number;
  highRiskPairs: SimilarityPair[];
  maxSimilarity: number;
}


export interface ApiError extends Error {
  status?: number; code?: string; body?: unknown; mock?: boolean; version?: string; jobId?: string;
}
