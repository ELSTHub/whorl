import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MotionConfig } from 'motion/react';
import type { ReactNode } from 'react';
import { WindowsWorkbench } from '../WindowsWorkbench';
import { TrashView } from '../TrashView';
import { api } from '../../lib/api';
import type { WindowModel } from '../../lib/types';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), {
    success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn(), loading: vi.fn(), dismiss: vi.fn()
  }),
  messageError: (action: string, reason: unknown) => `${action}：${String(reason)}`
}));

vi.mock('../../lib/host', () => ({
  restartBackend: vi.fn().mockResolvedValue({ ok: true })
}));

vi.mock('../../lib/api', () => ({
  api: {
    listWindows: vi.fn(),
    listProxies: vi.fn(),
    getSettings: vi.fn(),
    openWindow: vi.fn(),
    closeWindow: vi.fn(),
    deleteWindow: vi.fn(),
    listTrash: vi.fn(),
    restoreTrash: vi.fn(),
    purgeTrash: vi.fn(),
    emptyTrash: vi.fn(),
    updateWindow: vi.fn(),
    riskCheck: vi.fn(),
    getWindowSimilarity: vi.fn(),
    listTemplates: vi.fn(),
    createTemplate: vi.fn(),
    deleteTemplate: vi.fn(),
    regenerateWindow: vi.fn(),
    regenerate: vi.fn()
  },
  initHostConnection: vi.fn().mockResolvedValue(false),
  state: { mockMode: 'off', degraded: false }
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(
    <QueryClientProvider client={qc}>
      <MotionConfig reducedMotion="always" transition={{ duration: 0 }}>{ui}</MotionConfig>
    </QueryClientProvider>
  );
}

function makeWindows(count: number): WindowModel[] {
  return Array.from({ length: count }, (_, i) => ({
    id: `w-${i + 1}`,
    name: `窗口-${i + 1}`,
    remark: `备注-${i + 1}`,
    status: i % 5 === 0 ? 'running' : 'stopped',
    running: i % 5 === 0,
    seq: i + 1,
    pinned: i < 2,
    osType: i % 2 === 0 ? 'windows' : 'macos',
    windowWidth: 1280,
    windowHeight: 800,
    pluginId: ['ext-1', 'ext-2'],
    proxyId: '',
    deletedAt: 1_800_000_000_000 - i * 60_000,
    profileBytes: (i + 1) * 1024 * 1024
  })) as unknown as WindowModel[];
}

function parseTranslateY(el: Element | null): number {
  const style = (el as HTMLElement | null)?.style.transform || '';
  const m = /translateY\(([-\d.]+)px\)/.exec(style);
  return m ? Number(m[1]) : NaN;
}

describe('Virtualized lists & frame-paced drag regression tests', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    if (!window.PointerEvent) {
      (window as unknown as { PointerEvent: typeof MouseEvent }).PointerEvent = window.MouseEvent;
    }
    const list = makeWindows(500);
    mockedApi.listWindows.mockResolvedValue(list);
    mockedApi.listProxies.mockResolvedValue([]);
    mockedApi.getSettings.mockResolvedValue({ headless: false });
    mockedApi.listTrash.mockResolvedValue({
      items: list,
      total: list.length,
      totalBytes: list.reduce((s, w) => s + Number(w.profileBytes || 0), 0)
    });
    mockedApi.updateWindow.mockResolvedValue({ ok: true });
    mockedApi.restoreTrash.mockResolvedValue({
      restored: [],
      restoredIds: [],
      count: 0,
      failed: [{ id: 'w-1', error: '压缩包损坏，无法解压该 Profile 备份文件' }]
    });
  });

  afterEach(() => {
    cleanup();
  });

  it('bounds mounted DOM rows for 500 windows and 500 trash items and runs zero full-DOM rect scans during drag', async () => {
    const t0 = performance.now();
    wrap(<WindowsWorkbench />);
    await screen.findByText('窗口-1');
    const workbenchRenderMs = performance.now() - t0;

    const mountedWindowRows = document.querySelectorAll('[data-window-row]');
    expect(mountedWindowRows.length).toBeGreaterThan(0);
    expect(mountedWindowRows.length).toBeLessThanOrEqual(30);

    let rowRectCalls = 0;
    mountedWindowRows.forEach((el, i) => {
      el.getBoundingClientRect = () => {
        rowRectCalls += 1;
        return {
          top: i * 60, bottom: i * 60 + 58, height: 58,
          left: 0, right: 800, width: 800, x: 0, y: i * 60,
          toJSON: () => ({})
        } as DOMRect;
      };
    });

    const rafCallbacks: FrameRequestCallback[] = [];
    const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });
    const cancelRafSpy = vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});

    const handle = screen.getByRole('button', { name: '拖拽排序 窗口-1' });
    const d0 = performance.now();
    fireEvent.pointerDown(handle, { button: 0, clientX: 10, clientY: 10 });
    // Burst 20 pointermove events before the next animation frame
    for (let step = 1; step <= 20; step += 1) {
      fireEvent.pointerMove(window, { clientX: 10, clientY: 10 + step * 10 });
    }
    // Coalesced into a single animation frame request
    expect(rafSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      const cb = rafCallbacks.shift();
      cb?.(performance.now());
    });

    // Zero per-row getBoundingClientRect() calls during drag move
    expect(rowRectCalls).toBe(0);

    fireEvent.pointerUp(window, { clientX: 10, clientY: 210 });
    const dragMs = performance.now() - d0;

    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalled());
    rafSpy.mockRestore();
    cancelRafSpy.mockRestore();

    cleanup();

    const t1 = performance.now();
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('窗口-1');
    const trashRenderMs = performance.now() - t1;

    const mountedTrashRows = document.querySelectorAll('[data-trash-row]');
    expect(mountedTrashRows.length).toBeGreaterThan(0);
    expect(mountedTrashRows.length).toBeLessThanOrEqual(30);

    // Sanity bounds to catch major performance regressions
    expect(workbenchRenderMs).toBeLessThan(3000);
    expect(trashRenderMs).toBeLessThan(3000);
    expect(dragMs).toBeLessThan(1000);
  });

  it('re-measures dynamic row height for inline remark editing in WindowsWorkbench without neighbor overlap', async () => {
    const observers: Array<{ cb: ResizeObserverCallback; targets: Set<Element> }> = [];
    vi.stubGlobal('ResizeObserver', class MockResizeObserver {
      private entry: { cb: ResizeObserverCallback; targets: Set<Element> };
      constructor(cb: ResizeObserverCallback) {
        this.entry = { cb, targets: new Set() };
        observers.push(this.entry);
      }
      observe(target: Element) { this.entry.targets.add(target); }
      unobserve(target: Element) { this.entry.targets.delete(target); }
      disconnect() { this.entry.targets.clear(); }
    });

    mockedApi.listWindows.mockResolvedValue(makeWindows(20));
    wrap(<WindowsWorkbench />);
    await screen.findByText('窗口-1');

    const row1 = document.querySelector('[data-window-row="w-1"]') as HTMLElement;
    const row2 = document.querySelector('[data-window-row="w-2"]') as HTMLElement;
    expect(parseTranslateY(row2)).toBe(60);

    // Trigger inline remark editing on row 1 and simulate height growth to 96px
    fireEvent.doubleClick(screen.getByText('窗口-1'));
    expect(screen.getByLabelText('编辑备注 窗口-1')).toBeInTheDocument();

    row1.getBoundingClientRect = () =>
      ({ top: 0, bottom: 96, height: 96, left: 0, right: 800, width: 800, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;

    await act(async () => {
      for (const obs of observers) {
        if (obs.targets.has(row1)) {
          obs.cb(
            [{ target: row1, borderBoxSize: [{ blockSize: 96, inlineSize: 800 }] } as unknown as ResizeObserverEntry],
            {} as ResizeObserver
          );
        }
      }
    });

    await waitFor(() => {
      const updatedRow2 = document.querySelector('[data-window-row="w-2"]');
      expect(parseTranslateY(updatedRow2)).toBeGreaterThanOrEqual(96);
    });
  });

  it('re-measures dynamic row height for per-row trash failure messages without neighbor overlap', async () => {
    const observers: Array<{ cb: ResizeObserverCallback; targets: Set<Element> }> = [];
    vi.stubGlobal('ResizeObserver', class MockResizeObserver {
      private entry: { cb: ResizeObserverCallback; targets: Set<Element> };
      constructor(cb: ResizeObserverCallback) {
        this.entry = { cb, targets: new Set() };
        observers.push(this.entry);
      }
      observe(target: Element) { this.entry.targets.add(target); }
      unobserve(target: Element) { this.entry.targets.delete(target); }
      disconnect() { this.entry.targets.clear(); }
    });

    const items = makeWindows(20);
    mockedApi.listTrash.mockResolvedValue({ items, total: items.length, totalBytes: 1024 });
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('窗口-1');

    const row1 = document.querySelector('[data-trash-row="w-1"]') as HTMLElement;
    const row2 = document.querySelector('[data-trash-row="w-2"]') as HTMLElement;
    expect(parseTranslateY(row2)).toBe(60);

    fireEvent.click(screen.getByRole('button', { name: '恢复 窗口-1' }));
    expect(await screen.findByText('压缩包损坏，无法解压该 Profile 备份文件')).toBeInTheDocument();

    row1.getBoundingClientRect = () =>
      ({ top: 0, bottom: 98, height: 98, left: 0, right: 800, width: 800, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;

    await act(async () => {
      for (const obs of observers) {
        if (obs.targets.has(row1)) {
          obs.cb(
            [{ target: row1, borderBoxSize: [{ blockSize: 98, inlineSize: 800 }] } as unknown as ResizeObserverEntry],
            {} as ResizeObserver
          );
        }
      }
    });

    await waitFor(() => {
      const updatedRow2 = document.querySelector('[data-trash-row="w-2"]');
      expect(parseTranslateY(updatedRow2)).toBeGreaterThanOrEqual(98);
    });
  });

  it('auto-scrolls scroll container when dragging near the bottom viewport edge', async () => {
    wrap(<WindowsWorkbench />);
    await screen.findByText('窗口-1');

    const scrollContainer = document.querySelector('.whorl-scroll') as HTMLElement;
    expect(scrollContainer).toBeTruthy();

    scrollContainer.getBoundingClientRect = () =>
      ({ top: 0, bottom: 600, height: 600, left: 0, right: 1000, width: 1000, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
    Object.defineProperty(scrollContainer, 'clientHeight', { value: 600, configurable: true });
    Object.defineProperty(scrollContainer, 'scrollHeight', { value: 30000, configurable: true });
    scrollContainer.scrollTop = 0;

    const rafCallbacks: FrameRequestCallback[] = [];
    const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });

    const handle = screen.getByRole('button', { name: '拖拽排序 窗口-1' });
    fireEvent.pointerDown(handle, { button: 0, clientX: 10, clientY: 10 });
    fireEvent.pointerMove(window, { clientX: 10, clientY: 590 });

    await act(async () => {
      const cb = rafCallbacks.shift();
      cb?.(performance.now());
    });

    expect(scrollContainer.scrollTop).toBeGreaterThan(0);

    fireEvent.pointerUp(window, { clientX: 10, clientY: 590 });
    rafSpy.mockRestore();
  });
});
