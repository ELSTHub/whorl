/* hooks.ts — 常用读模型 hooks 与模式切换失效辅助。 */

import { useQuery, type UseQueryResult } from '@tanstack/react-query';
import { api } from '../lib/api';
import { getHostVersions } from '../lib/host';
import type { ExtensionFilter, HostVersions, WindowFilter } from '../lib/types';
import { queryClient } from './client';
import { queryKeys } from './keys';

export const HOST_VERSIONS_QUERY_KEY = ['host', 'versions'] as const;

export function useHostVersions(): UseQueryResult<HostVersions, Error> {
  return useQuery({
    queryKey: HOST_VERSIONS_QUERY_KEY,
    queryFn: getHostVersions,
    staleTime: Infinity,
    retry: 1
  });
}

const WINDOWS_RUNNING_POLL_MS = 2_000;

export function useWindows(filter?: WindowFilter) {
  return useQuery({
    queryKey: queryKeys.windows.list(filter),
    queryFn: () => api.listWindows(filter),
    refetchInterval: (query) => {
      const list = query.state.data;
      return Array.isArray(list) && list.some((w) => w.running === true || w.status === 'running')
        ? WINDOWS_RUNNING_POLL_MS
        : false;
    },
    refetchOnWindowFocus: 'always'
  });
}

export function useWindow(id: string | null | undefined) {
  return useQuery({
    queryKey: queryKeys.windows.detail(id || ''),
    queryFn: () => api.getWindow(id as string),
    enabled: Boolean(id)
  });
}

export function useGroups() {
  return useQuery({ queryKey: queryKeys.groups.list, queryFn: () => api.listGroups() });
}

export function useProxies() {
  return useQuery({ queryKey: queryKeys.proxies.list, queryFn: () => api.listProxies() });
}

export function useNetwork() {
  return useQuery({ queryKey: queryKeys.network.detail, queryFn: () => api.networkState() });
}

export function useExtensions(filter?: ExtensionFilter) {
  return useQuery({
    queryKey: queryKeys.extensions.list(filter),
    queryFn: () => api.extensions.list(filter)
  });
}

export function useKernels() {
  return useQuery({ queryKey: queryKeys.kernels.list, queryFn: () => api.kernelVersions() });
}

export function useUpdates() {
  return useQuery({ queryKey: queryKeys.updates.list, queryFn: () => api.updates() });
}

export function useSettings() {
  return useQuery({ queryKey: queryKeys.settings.detail, queryFn: () => api.getSettings() });
}

export function useHealth(enabled = true): UseQueryResult<Awaited<ReturnType<typeof api.health>>, Error> {
  return useQuery({
    queryKey: queryKeys.health.detail,
    queryFn: () => api.health(),
    enabled,
    refetchInterval: 30_000
  });
}

export async function invalidateAllAfterModeChange(): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.groups.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.proxies.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.network.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.extensions.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.updates.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.settings.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.health.all })
  ]);
}

export async function invalidateWindows(): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: queryKeys.windows.all }),
    queryClient.invalidateQueries({ queryKey: queryKeys.groups.all })
  ]);
}

export { queryClient, queryKeys };
