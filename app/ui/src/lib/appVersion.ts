import type { HostVersions } from './types';

/**
 * 开发模式判定：
 * - 桌面壳优先读 `host_versions.dev`（Tauri 由 `cfg!(feature = "custom-protocol")` 决定，`tauri dev` 为 true，安装包为 false）。
 * - 纯浏览器 Vite dev 为开发模式；Vitest 测试环境默认视为非开发模式，具体分支由测试显式注入 `dev`。
 */
export function isDevMode(versions?: HostVersions | null): boolean {
  if (versions && typeof versions.dev === 'boolean') return versions.dev;
  const env = import.meta.env as Record<string, unknown>;
  return Boolean(env.DEV && !env.VITEST);
}

/** 版本号与 tag 保持一致：补齐 `v` 前缀（如 `0.0.1-20261224.631476d` → `v0.0.1-20261224.631476d`）。 */
export function formatTagVersion(raw: string | undefined): string {
  const v = (raw || '').trim().replace(/^v/, '');
  return v ? `v${v}` : '';
}
