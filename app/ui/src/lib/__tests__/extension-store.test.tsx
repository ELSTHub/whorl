import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { useExtensionLibrary } from '../extension-store';
import { api } from '../api';

vi.mock('../api', () => ({
  api: {
    getSettings: vi.fn(async () => ({ developerMode: false })),
    saveSettings: vi.fn(async () => ({ ok: true })),
    extensions: {
      list: vi.fn(async () => ({ items: [] })),
      remove: vi.fn(async () => ({ ok: true }))
    }
  }
}));

const mockedList = api.extensions.list as unknown as ReturnType<typeof vi.fn>;

function createWrapper() {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={qc}>{children}</QueryClientProvider>;
  };
}

describe('useExtensionLibrary 轮询门控', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    vi.useFakeTimers();
    mockedList.mockResolvedValue({ items: [] });
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it('默认 poll=false 时，10 秒空闲窗口内不触发额外 GET /extensions 轮询', async () => {
    renderHook(() => useExtensionLibrary(), { wrapper: createWrapper() });

    await act(async () => {
      await Promise.resolve();
    });
    expect(mockedList).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(mockedList).toHaveBeenCalledTimes(1);
  });

  it('poll=true 时按 3 秒间隔轮询 GET /extensions（10 秒内额外请求 3 次）', async () => {
    renderHook(() => useExtensionLibrary({ poll: true }), { wrapper: createWrapper() });

    await act(async () => {
      await Promise.resolve();
    });
    expect(mockedList).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(mockedList).toHaveBeenCalledTimes(4);
  });

  it('enabled=false 时即使 poll=true 也不请求也不轮询', async () => {
    renderHook(() => useExtensionLibrary({ enabled: false, poll: true }), { wrapper: createWrapper() });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(mockedList).toHaveBeenCalledTimes(0);
  });
});
