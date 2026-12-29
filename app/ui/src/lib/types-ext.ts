/* types-ext.ts — 内核、更新、扩展、风控、验证与导入导出接口类型（由 types.ts 统一再导出）。 */

import type { ShellKind, WindowModel } from './types';

export interface ExtensionModel {
  id: string;
  name: string;
  version?: string;
  description?: string;
  manifestVersion?: number;
  path?: string;
  source?: string;
  sourceUrl?: string;
  enabled?: boolean;
  sizeBytes?: number;
  size?: string;
  iconUrl?: string;
  createdAt?: number | string;
  [key: string]: unknown;
}

export interface ExtensionFilter {
  q?: string;
  source?: string;
  [key: string]: string | undefined;
}

export interface KernelVersion {
  id: string;
  version: string;
  type?: string;
  coreType: string;
  size?: number;
  sizeBytes?: number;
  installed?: boolean;
  available?: boolean;
  downloadReady?: boolean;
  status: string;
  publishedAt?: string;
  minMajor?: number;
  minKernelMajor?: number;
  path?: string;
  downloadUrl?: string;
  sha256?: string;
  [key: string]: unknown;
}

export interface KernelJobStage { name: string; state: string; [key: string]: unknown }

export interface KernelDownloadJob {
  jobId: string;
  version?: string;
  url?: string;
  sha256?: string;
  sizeBytes?: number;
  downloadedBytes?: number;
  totalBytes?: number;
  percent?: number;
  state: string;
  error?: string;
  computedSha256?: string;
  installedPath?: string;
  stages?: KernelJobStage[];
  [key: string]: unknown;
}

export interface KernelIntegrityResult {
  ok: boolean;
  version?: string;
  path?: string;
  digest?: string;
  expectedDigest?: string;
  chromeSha256?: string;
  files?: number;
  sizeBytes?: number;
  checkedAt?: string;
  elapsedMs?: number;
  error?: string;
  mock?: boolean;
  [key: string]: unknown;
}

export interface UpdateItem {
  component: string;
  current?: string;
  available?: string;
  channel?: string;
  downloaded?: boolean;
  updateReady?: boolean;
  source?: string;
  checkedAt?: number | string;
  notes?: string;
  [key: string]: unknown;
}

export interface UpdatesState {
  items: UpdateItem[];
  total?: number;
  updatable?: number;
  channel?: string;
  source?: string;
  checkedAt?: number | string;
  note?: string;
  mock?: boolean;
  [key: string]: unknown;
}

export interface RiskCheckResult {
  checked: boolean;
  exitIp?: string;
  warning?: unknown;
  baseline?: boolean;
  from?: string;
  to?: string;
  country?: string;
  city?: string;
  isp?: string;
  exitTimezone?: string;
  declaredTimezone?: string;
  timezoneMatch?: boolean;
  declaredLocale?: string;
  localeMatch?: boolean;
  timezoneManual?: boolean;
  languageManual?: boolean;
  autoTimezoneFromProxy?: boolean;
  aligned?: boolean;
  localeRepaired?: boolean;
  restartRequired?: boolean;
  alignNote?: string;
  mock?: boolean;
  error?: string | null;
  [key: string]: unknown;
}

export interface RiskEventsResult {
  windowId: string;
  count: number;
  events: Array<Record<string, unknown>>;
  lastCountry?: string;
  lastExitIp?: string;
  mock?: boolean;
  [key: string]: unknown;
}

export interface VerifyRow { field: string; expected: string; actual: string; pass: boolean; hard: boolean; note?: string }

export interface VerifyResult {
  windowId?: string;
  navigator?: {
    userAgent?: string; platform?: string; hardwareConcurrency?: number; deviceMemory?: number;
    maxTouchPoints?: number; languages?: string[]; webdriver?: unknown;
  };
  webgl?: { vendor?: string; renderer?: string };
  timezone?: string;
  locale?: string;
  webrtc?: string;
  screen?: { width?: number; height?: number; availHeight?: number; devicePixelRatio?: number };
  checkedAt?: string;
  rows?: VerifyRow[];
  fail?: number;
  total?: number;
  [key: string]: unknown;
}

export interface WindowArgsResult { core?: string[]; compat?: string[]; explain?: string[]; [key: string]: unknown }

export interface ExportTypeDef { name: string; key: keyof WindowModel & string; label: string }

export interface HostUiConfig {
  minimizeToTray?: boolean;
  autoUpdate?: boolean;
  updaterProxy?: string | null;
  shell?: ShellKind | string;
  port?: number;
  localApiEnabled?: boolean;
  localApiPort?: number;
  error?: string;
  [key: string]: unknown;
}

export interface HostVersions {
  app?: string;
  shell?: ShellKind | string;
  tauri?: string;
  electron?: string;
  chrome?: string;
  platform?: string;
  arch?: string;
  dev?: boolean;
  [key: string]: unknown;
}

export interface PositionRect { left?: number; top?: number; width?: number; height?: number; x?: number; y?: number }

export interface PositionResult {
  ok: boolean;
  windowId: string;
  engine?: string;
  left?: number;
  top?: number;
  width?: number;
  height?: number;
  readBack?: { left: number; top: number; width: number; height: number; windowState?: string };
  [key: string]: unknown;
}

export interface StopAllResult {
  ok: boolean;
  closed: string[];
  failed: Array<{ id: string; error: string }>;
  total: number;
  [key: string]: unknown;
}

export interface ExportWindowResult {
  blob: Blob;
  headers: { types: string; skipped: string; note: string };
  filename: string;
  mock?: boolean;
  degraded?: string;
}

export interface ImportWindowResult {
  ok: boolean;
  types?: Record<string, number>;
  files?: number;
  skipped?: number;
  skippedTypes?: string[];
  mock?: boolean;
  degraded?: string;
  [key: string]: unknown;
}

export interface DeleteWindowResult {
  deleted: string;
  trashed?: boolean;
  deletedAt?: number;
  archived?: string;
  archiveError?: string;
  profileRemoved?: boolean;
  profileError?: string;
  profileBytes?: number;
}

export interface TrashListResponse {
  items: WindowModel[];
  total: number;
  totalBytes: number;
}

export interface TrashRestoreResult {
  restored: WindowModel[];
  restoredIds: string[];
  failed: Array<{ id: string; error: string }>;
  count: number;
}

export interface TrashPurgeResult {
  purgedIds: string[];
  freedBytes: number;
  failed: Array<{ id: string; error: string }>;
  count: number;
}
