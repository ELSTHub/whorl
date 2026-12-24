/* client.ts — TanStack Query 全局客户端（后端快速报错原则：不自动重试、不抢焦点重拉）。 */

import { QueryClient } from '@tanstack/react-query';

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 15_000,
      gcTime: 5 * 60_000,
      retry: 0,
      refetchOnWindowFocus: false,
      refetchOnReconnect: false
    },
    mutations: {
      retry: 0
    }
  }
});

export function createQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: { staleTime: 15_000, gcTime: 5 * 60_000, retry: 0, refetchOnWindowFocus: false },
      mutations: { retry: 0 }
    }
  });
}
