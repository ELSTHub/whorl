/* keys.ts — 统一 Query Key 工厂。
   每个 queryKeys.<domain> 本身是可传入 queryKey 的只读元组（如 ['windows']），
   同时附带 .all / .list / .detail 辅助函数，两种用法均类型安全：
     useQuery({ queryKey: queryKeys.windows, ... })
     queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }) */

import type { ExtensionFilter, WindowFilter } from '../lib/types';
function domainKey<T extends string, Extra extends Record<string, unknown>>(root: T, extra: Extra): readonly [T] & { all: readonly [T] } & Extra {
  return Object.assign([root] as const, { all: [root] as const }, extra) as readonly [T] & { all: readonly [T] } & Extra;
}

export const queryKeys = {
  windows: domainKey('windows', {
    list: (filter?: WindowFilter) => ['windows', 'list', filter ?? {}] as const,
    detail: (id: string) => ['windows', 'detail', id] as const
  }),
  trash: domainKey('trash', { list: (q?: string) => ['trash', 'list', q ?? ''] as const }),
  groups: domainKey('groups', { list: ['groups', 'list'] as const }),
  templates: domainKey('templates', { list: ['templates', 'list'] as const }),
  similarity: domainKey('similarity', {
    list: (opts?: { threshold?: number; groupId?: string }) => ['similarity', 'report', opts ?? {}] as const
  }),
  proxies: domainKey('proxies', { list: ['proxies', 'list'] as const }),
  network: domainKey('network', { detail: ['network', 'detail'] as const }),
  extensions: domainKey('extensions', {
    list: (filter?: ExtensionFilter) => ['extensions', 'list', filter ?? {}] as const
  }),
  kernels: domainKey('kernels', {
    list: ['kernels', 'list'] as const,
    integrity: ['kernels', 'integrity'] as const,
    download: (jobId: string) => ['kernels', 'download', jobId] as const
  }),
  updates: domainKey('updates', { list: ['updates', 'list'] as const }),
  settings: domainKey('settings', { detail: ['settings', 'detail'] as const }),
  health: domainKey('health', { detail: ['health', 'detail'] as const })
} as const;

export const windowsKey = queryKeys.windows;
export const trashKey = queryKeys.trash;
export const groupsKey = queryKeys.groups;
export const templatesKey = queryKeys.templates;
export const similarityKey = queryKeys.similarity;
export const proxiesKey = queryKeys.proxies;
export const networkKey = queryKeys.network;
export const extensionsKey = queryKeys.extensions;
export const kernelsKey = queryKeys.kernels;
export const updatesKey = queryKeys.updates;
export const settingsKey = queryKeys.settings;
export const healthKey = queryKeys.health;
