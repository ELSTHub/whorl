import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { createElement } from 'react';
import { Button } from '../../components/ui/Button';
import { Toaster, dismissToast, pushToast, toast, upsertToast, type ToastItem } from '../../components/ui/Toast';

const loadApi = async (search = '') => {
  vi.resetModules();
  window.history.replaceState(null, '', `http://localhost:5173/${search}`);
  localStorage.clear();
  window.history.replaceState(null, '', `http://localhost:5173/${search}`);
  return import('../api');
};

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  document.body.innerHTML = '';
});

describe('api.ts mock 模式与数据形态', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('?mock=1 注入离线演示模式，listWindows 返回视图模型，写操作只改内存', async () => {
    const mod = await loadApi('?mock=1');
    expect(mod.state.mockMode).toBe('on');
    expect(mod.isMock()).toBe(true);

    const before = await mod.api.listWindows();
    expect(before.length).toBe(12);
    expect(before[0].proxy).toBeTruthy();

    const created = await mod.api.createWindow({ name: '新增测试环境', groupId: 'g2' });
    expect(created).toBeTruthy();
    expect(created!.id).toBeTruthy();
    const after = await mod.api.listWindows();
    expect(after.length).toBe(13);

    const opened = await mod.api.openWindow(created!.id);
    expect(opened).toHaveProperty('pid');
    const stopped = await mod.api.stopAllWindows([created!.id]);
    expect(stopped.ok).toBe(true);
    expect(stopped.closed).toContain(created!.id);

    await mod.api.deleteWindow(created!.id);
    expect((await mod.api.listWindows()).length).toBe(12);
  });

  it('mock 模式下内核下载明确抛错不演假进度，riskCheck 明确标注 mock 失败', async () => {
    const mod = await loadApi('?mock=1');
    await expect(mod.api.kernelDownload('131.0.6778.86')).rejects.toThrow('mock 模式未联网');
    const rc = await mod.api.riskCheck('w1');
    expect(rc.checked).toBe(false);
    expect(rc.mock).toBe(true);
    const ev = await mod.api.riskEvents('w1');
    expect(ev.count).toBe(0);
  });

  it('EXPORT_TYPES 与 defaultExportTypes 按窗口开关过滤', async () => {
    const mod = await loadApi('?mock=1');
    expect(mod.EXPORT_TYPES).toHaveLength(8);
    expect(mod.api.EXPORT_TYPES).toBe(mod.EXPORT_TYPES);
    const w1 = await mod.api.getWindow('w1');
    const def = mod.api.defaultExportTypes(w1 as unknown as Record<string, unknown>);
    expect(def).not.toContain('history');
    expect(def).not.toContain('tabs');
    expect(def).toContain('cookies');
    const exp = await mod.api.exportWindow('w1', ['cookies', 'history']);
    expect(exp.blob).toBeInstanceOf(Blob);
    // 显式请求了 history 则不跳过它；w1 关闭的是 history/tabs/session 中的 tabs 与 session
    expect(exp.headers.skipped).toBe('tabs,session');
    const expDefault = await mod.api.exportWindow('w1');
    expect(expDefault.headers.skipped).toBe('history,tabs,session');
  });

  it('extOps / api.extensions 列表与写操作闭环', async () => {
    const mod = await loadApi('?mock=1');
    const list = await mod.api.extensions.list({ source: 'webstore' });
    expect(list.items.length).toBeGreaterThan(0);
    expect(list.items.every((x: { source?: string }) => x.source === 'webstore')).toBe(true);

    const file = new File(['zipbytes'], 'demo.zip', { type: 'application/zip' });
    const up = await mod.extOps.upload(file);
    expect(up.ok).toBe(true);
    expect(up.extension.source).toBe('upload');

    await mod.extOps.bind(up.extension.id, 'w3');
    const w3 = await mod.api.getWindow('w3');
    expect(w3?.pluginId).toContain(up.extension.id);
    await mod.extOps.unbind(up.extension.id, 'w3');
    expect((await mod.api.getWindow('w3'))?.pluginId).not.toContain(up.extension.id);
    await mod.extOps.remove(up.extension.id);
  });
});

describe('api.ts 防假成功守卫、超时与 AbortSignal', () => {
  it('后端明确 HTTP 4xx/5xx 在 auto 模式下也直接抛错，绝不回落 mock', async () => {
    const mod = await loadApi('');
    expect(mod.state.mockMode).toBe('auto');
    mod.setBaseUrl('http://127.0.0.1:52800');
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{"error":{"code":"cdp_unavailable","message":"cdp disabled"}}', {
      status: 409, headers: { 'content-type': 'application/json' }
    })));

    await expect(mod.api.openWindow('w1')).rejects.toMatchObject({ status: 409 });
    expect(mod.state.degraded).toBe(false);
  });

  it('后端网络不可达（无 status）在 auto 模式降级 mock，在 off 模式直接抛错', async () => {
    const mod = await loadApi('');
    const fetchMock = vi.fn(async () => { throw new TypeError('Failed to fetch'); });
    vi.stubGlobal('fetch', fetchMock);

    const rows = await mod.api.listWindows();
    expect(rows.length).toBe(12);
    expect(mod.state.degraded).toBe(true);

    mod.setMockMode('off');
    await expect(mod.api.listWindows()).rejects.toThrow('Failed to fetch');
    expect(fetchMock).toHaveBeenCalled();
  });

  it('带 Authorization、Content-Type 与 X-Workspace 头请求，send body 前经 denormalizeWindow 清洗', async () => {
    const mod = await loadApi('?mock=0');
    mod.setBaseUrl('http://127.0.0.1:52800');
    mod.setApiKey('test-api-key-123');
    const fetchMock = vi.fn(async (_url: string, init: RequestInit) => {
      expect(init.method).toBe('POST');
      const headers = init.headers as Record<string, string>;
      expect(headers.Authorization).toBe('Bearer test-api-key-123');
      expect(headers['X-Workspace']).toBe('default');
      const body = JSON.parse(String(init.body)) as Record<string, unknown>;
      expect(body.status).toBeUndefined();
      expect(body.running).toBeUndefined();
      expect(body.deviceMemory).toBe(8);
      expect(body.brand).toBeUndefined();
      return new Response(JSON.stringify({ items: [{ id: 'w-new', name: 'Created', status: 'idle', deviceMemory: body.deviceMemory }] }), {
        status: 200, headers: { 'content-type': 'application/json' }
      });
    });
    vi.stubGlobal('fetch', fetchMock);

    const created = await mod.api.createWindow({ name: 'Created', status: 'stopped', running: true, deviceMemory: 32, brand: '' });
    expect(created?.id).toBe('w-new');
    expect(created?.status).toBe('stopped');
  });

  it('裸导出/导入与内核下载请求超时使用 AbortSignal，调用方 signal 可主动取消', async () => {
    vi.useFakeTimers();
    const mod = await loadApi('?mock=0');
    mod.setBaseUrl('http://127.0.0.1:52800');

    let capturedSignal: AbortSignal | undefined;
    vi.stubGlobal('fetch', vi.fn((_url: string, init: RequestInit) => {
      capturedSignal = init.signal as AbortSignal;
      return new Promise((_resolve, reject) => {
        capturedSignal?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')));
      });
    }));

    const pending = mod.api.kernelDownload('131.0.6778.86', false);
    const assertion = expect(pending).rejects.toThrow();
    await vi.advanceTimersByTimeAsync(8100);
    await assertion;
    expect(capturedSignal?.aborted).toBe(true);
    vi.useRealTimers();

    const outer = new AbortController();
    const p2 = mod.api.kernelIntegrity(outer.signal).catch((e) => e);
    await vi.waitFor(() => { expect(capturedSignal).toBeDefined(); });
    outer.abort();
    const res = await p2;
    expect((res as { name?: string }).name).toBe('AbortError');
  });
});

describe('query 参数注入（?base=&key=&mock=）与宿主连接', () => {
  it('query 参数覆盖 localStorage 并落盘，?mock=0 持久化关闭演示', async () => {
    localStorage.setItem('whorl.baseUrl', 'http://127.0.0.1:1111');
    localStorage.setItem('whorl.apiKey', 'old-key');
    const mod = await loadApi('?base=http%3A%2F%2F127.0.0.1%3A52999%2F&key=new-key-456&mock=0');
    expect(mod.state.baseUrl).toBe('http://127.0.0.1:52999');
    expect(mod.state.apiKey).toBe('new-key-456');
    expect(mod.state.mockMode).toBe('off');
    expect(localStorage.getItem('whorl.baseUrl')).toBe('http://127.0.0.1:52999');
    expect(localStorage.getItem('whorl.apiKey')).toBe('new-key-456');
    expect(localStorage.getItem('whorl.mockPreferred')).toBe('0');

    mod.setMockMode('auto');
    expect(localStorage.getItem('whorl.mockPreferred')).toBeNull();
  });

  it('subscribeApiState 在 setBaseUrl / setMockMode 时通知且取消订阅后不再触发', async () => {
    const mod = await loadApi('?mock=1');
    const spy = vi.fn();
    const unsub = mod.subscribeApiState(spy);
    mod.setBaseUrl('http://127.0.0.1:52801');
    expect(spy).toHaveBeenCalledTimes(1);
    expect(mod.state.baseUrl).toBe('http://127.0.0.1:52801');
    mod.setMockMode('off');
    expect(spy).toHaveBeenCalledTimes(2);
    unsub();
    mod.setBaseUrl('http://127.0.0.1:52802');
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it('Tauri 宿主握手轮询 getBackendInfo 成功后写入 baseUrl 与 apiKey', async () => {
    (window as Window & { __TAURI__?: unknown }).__TAURI__ = {
      core: {
        invoke: vi.fn(async (cmd: string) => {
          if (cmd === 'backend_info') return { baseUrl: 'http://127.0.0.1:53210', apiKey: 'tauri-key', port: 53210, running: true, error: '' };
          return {};
        })
      }
    };
    const mod = await loadApi('?mock=0');
    try {
      const ok = await mod.initHostConnection();
      expect(ok).toBe(true);
      expect(mod.state.baseUrl).toBe('http://127.0.0.1:53210');
      expect(mod.state.apiKey).toBe('tauri-key');
    } finally {
      delete (window as Window & { __TAURI__?: unknown }).__TAURI__;
    }
  });

  it('Tauri 壳 URL 不带 ?key= 时，首个请求等待 backend_info 拿到真实 key 后再发出', async () => {
    localStorage.setItem('whorl.apiKey', 'stale-local-key');
    let releaseInfo: ((value: unknown) => void) | undefined;
    const invoke = vi.fn((cmd: string) => {
      if (cmd === 'backend_info') {
        return new Promise((resolve) => { releaseInfo = resolve; });
      }
      return Promise.resolve({});
    });
    (window as Window & { __TAURI__?: unknown }).__TAURI__ = { core: { invoke } };
    const fetchMock = vi.fn(async (_url: string, init: RequestInit) => {
      const headers = init.headers as Record<string, string>;
      expect(headers.Authorization).toBe('Bearer tauri-real-key');
      return new Response(JSON.stringify({ items: [] }), {
        status: 200, headers: { 'content-type': 'application/json' }
      });
    });
    vi.stubGlobal('fetch', fetchMock);
    const mod = await loadApi('?mock=0&base=http%3A%2F%2F127.0.0.1%3A52800');
    try {
      const pending = mod.api.listWindows();
      await Promise.resolve();
      expect(fetchMock).not.toHaveBeenCalled();
      releaseInfo?.({ baseUrl: 'http://127.0.0.1:53211', apiKey: 'tauri-real-key', port: 53211, running: true, error: '' });
      await pending;
      expect(fetchMock).toHaveBeenCalledTimes(1);
      expect(fetchMock.mock.calls[0]?.[0]).toBe('http://127.0.0.1:53211/windows');
      const infoCalls = invoke.mock.calls.filter((c) => c[0] === 'backend_info');
      expect(infoCalls.length).toBe(1);
      expect(localStorage.getItem('whorl.apiKey')).toBe('tauri-real-key');
    } finally {
      delete (window as Window & { __TAURI__?: unknown }).__TAURI__;
    }
  });
});

describe('Toast 去重与刷屏抑制', () => {
  it('upsertToast 按 dedupeKey 原地替换并重置位置，不增加条数', () => {
    const base: ToastItem[] = [
      { id: 1, title: '第一条', type: 'info', ms: 1000, createdAt: 1, dedupeKey: 'job-1' }
    ];
    const next = upsertToast(base, { id: 2, title: '进度更新', type: 'info', ms: 1000, createdAt: 2, dedupeKey: 'job-1' });
    expect(next).toHaveLength(1);
    expect(next[0].id).toBe(1);
    expect(next[0].title).toBe('进度更新');
  });

  it('未传 dedupeKey 的 error Toast 按标题自动折叠，普通 info 不折叠但受上限约束', () => {
    const errs = [0, 1, 2].reduce<ToastItem[]>((acc, i) => upsertToast(acc, { id: i + 1, title: '连接失败', type: 'error', ms: 0, createdAt: i }), []);
    expect(errs).toHaveLength(1);

    const infos = Array.from({ length: 8 }, (_, i) => ({ id: i + 10, title: `msg-${i}`, type: 'info' as const, ms: 0, createdAt: i }));
    const capped = infos.reduce<ToastItem[]>((acc, it) => upsertToast(acc, it), []);
    expect(capped).toHaveLength(4);
  });

  it('Toaster 组件渲染 dedupe 通知与 API Toast 事件桥接，手动关闭清理定时器', async () => {
    vi.useFakeTimers();
    const mod = await loadApi('?mock=1');
    void mod;
    render(createElement(Toaster));

    act(() => {
      pushToast('同一事件', { dedupeKey: 'same-event', ms: 5000, desc: '首次' });
      pushToast('同一事件', { dedupeKey: 'same-event', ms: 5000, desc: '第二次' });
      toast.error('轮询失败', '超时');
      toast.error('轮询失败', '又超时');
    });

    expect(document.querySelectorAll('[data-toast-id]').length).toBe(2);
    expect(screen.getByText('第二次')).toBeInTheDocument();
    expect(screen.queryByText('首次')).toBeNull();

    act(() => { window.dispatchEvent(new CustomEvent('whorl:toast', { detail: { title: '桥接通知', dedupeKey: 'bridge-1' } })); });
    expect(screen.getByText('桥接通知')).toBeInTheDocument();

    const closeBtns = screen.getAllByLabelText('关闭提示');
    fireEvent.click(closeBtns[0]);
    expect(document.querySelectorAll('[data-toast-id]').length).toBe(2);

    act(() => {
      vi.advanceTimersByTime(6000);
    });
    expect(document.querySelectorAll('[data-toast-id]').length).toBe(0);

    for (const el of document.querySelectorAll('[data-toast-id]')) {
      const id = Number((el as HTMLElement).dataset.toastId);
      dismissToast(id);
    }
    vi.useRealTimers();
  });
});

describe('Button loading 防重复点击', () => {
  it('loading 时 disabled + aria-busy 且不触发 onClick', () => {
    const onClick = vi.fn();
    render(createElement(Button, { loading: true, onClick }, '提交'));
    const btn = screen.getByRole('button', { name: /提交/ });
    expect(btn).toBeDisabled();
    expect(btn).toHaveAttribute('aria-busy', 'true');
    fireEvent.click(btn);
    expect(onClick).not.toHaveBeenCalled();
  });
});
