/* extension-store.ts — 扩展库与开发者模式的真实数据源（接 /extensions 与 /settings）。 */

import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './api';
import type { ExtensionModel } from './types';
import { queryKeys } from '../queries/keys';

export interface WindowExtensionState {
  extensions: ExtensionModel[];
  developerMode: boolean;
}

export interface UseExtensionLibraryOptions {
  enabled?: boolean;
  poll?: boolean;
}

export function useExtensionLibrary(options: boolean | UseExtensionLibraryOptions = true) {
  const enabled = typeof options === 'boolean' ? options : (options.enabled ?? true);
  const poll = typeof options === 'boolean' ? false : (options.poll ?? false);
  const queryClient = useQueryClient();
  const extQuery = useQuery({
    queryKey: queryKeys.extensions.list(),
    enabled,
    refetchInterval: enabled && poll ? 3000 : false,
    refetchOnWindowFocus: true,
    queryFn: async () => {
      const res = await api.extensions.list();
      return (res.items || []) as ExtensionModel[];
    }
  });
  const settingsQuery = useQuery({
    queryKey: queryKeys.settings.detail,
    enabled,
    queryFn: async () => (await api.getSettings()) as Record<string, unknown>
  });

  const invalidate = useCallback(async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: queryKeys.extensions.all }),
      queryClient.invalidateQueries({ queryKey: queryKeys.settings.all }),
      queryClient.invalidateQueries({ queryKey: queryKeys.windows.all })
    ]);
  }, [queryClient]);

  const deleteMutation = useMutation({
    mutationFn: (id: string) => api.extensions.remove(id),
    onSuccess: invalidate
  });

  const devModeMutation = useMutation({
    mutationFn: (on: boolean) => api.saveSettings({ developerMode: on }),
    onSuccess: invalidate
  });

  return {
    extensions: extQuery.data ?? [],
    developerMode: settingsQuery.data?.developerMode === true,
    isLoading: extQuery.isLoading,
    refetch: invalidate,
    removeExtension: (id: string) => deleteMutation.mutateAsync(id),
    setDeveloperMode: (on: boolean) => devModeMutation.mutateAsync(on)
  };
}
