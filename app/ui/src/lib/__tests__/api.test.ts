import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { createElement } from 'react';
import { Button } from '../../components/ui/Button';
import { Toaster, dismissToast, pushToast, toast, upsertToast, type ToastItem } from '../../components/ui/Toast';

const loadApi = async (search = '', seedStorage?: () => void) => {
  vi.resetModules();
  window.history.replaceState(null, '', `http://localhost:5173/${search}`);
  localStorage.clear();
  seedStorage?.();
  window.history.replaceState(null, '', `http://localhost:5173/${search}`);
  return import('../api');
};

it('discards a legacy remote key when falling back to loopback', async () => {
  await loadApi('', () => {
    localStorage.setItem('whorl.baseUrl', 'https://example.org');
    localStorage.setItem('whorl.apiKey', 'legacy');
  });
  expect(localStorage.getItem('whorl.apiKey')).toBeNull();
  expect((await import('../api-core')).state.apiKey).toBe('');
});

function stubTauriInvoke(impl: (cmd: string, args?: Record<string, unknown>) => unknown) {
  const invoke = vi.fn(async (cmd: string, args?: Record<string, unknown>) => impl(cmd, args));
  (window as Window & { __TAURI__?: unknown }).__TAURI__ = { core: { invoke } };
  return invoke;
}

function indexOfBytes(haystack: Uint8Array, needle: Uint8Array, from = 0): number {
  outer: for (let i = from; i <= haystack.length - needle.length; i += 1) {
    for (let j = 0; j < needle.length; j += 1) {
      if (haystack[i + j] !== needle[j]) continue outer;
    }
    return i;
  }
  return -1;
}

function parseMultipartBytes(body: Uint8Array, contentType: string) {
  const boundary = /boundary=([^;]+)/i.exec(contentType)?.[1] || '';
  const encoder = new TextEncoder();
  const delim = encoder.encode(`--${boundary}`);
  const closing = `--${boundary}--\r\n`;
  const closingBytes = encoder.encode(closing);
  const separator = encoder.encode('\r\n\r\n');
  const parts: Array<{ headers: string; data: Uint8Array }> = [];
  let sawClosing = false;
  let pos = indexOfBytes(body, delim);
  while (pos !== -1) {
    const after = pos + delim.length;
    if (body[after] === 0x2d && body[after + 1] === 0x2d) {
      sawClosing = true;
      break;
    }
    if (body[after] !== 0x0d || body[after + 1] !== 0x0a) break;
    const chunkStart = after + 2;
    const next = indexOfBytes(body, delim, chunkStart);
    if (next === -1) break;
    let chunkEnd = next;
    if (chunkEnd >= chunkStart + 2 && body[chunkEnd - 2] === 0x0d && body[chunkEnd - 1] === 0x0a) {
      chunkEnd -= 2;
    }
    const chunk = body.subarray(chunkStart, chunkEnd);
    const hdrEnd = indexOfBytes(chunk, separator);
    if (hdrEnd !== -1) {
      parts.push({
        headers: new TextDecoder().decode(chunk.subarray(0, hdrEnd)),
        data: chunk.subarray(hdrEnd + separator.length)
      });
    }
    pos = next;
  }
  const tail = new TextDecoder().decode(body.subarray(body.length - closingBytes.length));
  expect(sawClosing).toBe(true);
  expect(tail).toBe(closing);
  return { boundary, parts, tail };
}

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

  it('EXPORT_TYPES 标记 passwords 不可跨机迁移，defaultExportTypes 排除它', async () => {
    const mod = await loadApi('?mock=1');
    expect(mod.EXPORT_TYPES).toHaveLength(8);
    expect(mod.api.EXPORT_TYPES).toBe(mod.EXPORT_TYPES);
    const pwd = mod.EXPORT_TYPES.find((t: { name: string }) => t.name === 'passwords');
    expect(pwd?.portable).toBe(false);
    expect(pwd?.note).toBe('受系统加密保护，暂不支持跨机明文导出');
    const others = mod.EXPORT_TYPES.filter((t: { name: string }) => t.name !== 'passwords');
    expect(others).toHaveLength(7);
    expect(others.every((t: { portable?: boolean }) => t.portable === true)).toBe(true);

    const w1 = await mod.api.getWindow('w1');
    const def = mod.api.defaultExportTypes(w1 as unknown as Record<string, unknown>);
    expect(def).not.toContain('passwords');
    expect(def).not.toContain('history');
    expect(def).not.toContain('tabs');
    expect(def).toContain('cookies');
    const allDef = mod.api.defaultExportTypes(null);
    expect(allDef).toHaveLength(7);
    expect(allDef).not.toContain('passwords');
    const mixed = mod.api.defaultExportTypes({ passwordSyncSwitch: true, bookSyncSwitch: false, cookieSyncSwitch: true });
    expect(mixed).not.toContain('passwords');
    expect(mixed).not.toContain('bookmarks');
    expect(mixed).toContain('cookies');
  });

  it('mock 模式 exportWindowBundle / importWindowBundle 校验口令并返回 .whorl 结构', async () => {
    const mod = await loadApi('?mock=1');
    await expect(mod.api.exportWindowBundle('w1', { passphrase: 'short' })).rejects.toThrow(/8/);
    const exp = await mod.api.exportWindowBundle('w1', { passphrase: 'correct-horse-1', includeProxy: false });
    expect(exp.blob).toBeInstanceOf(Blob);
    expect(exp.filename.endsWith('.whorl')).toBe(true);
    expect(exp.headers.format).toBe('whorl-bundle');
    expect(exp.headers.hasProxy).toBe('false');
    expect(exp.headers.types?.split(',')).not.toContain('passwords');

    const blob = new Blob(['dummy-bundle-bytes']);
    await expect(mod.api.importWindowBundle({ file: blob, passphrase: '123' })).rejects.toThrow(/8/);
    const imp = await mod.api.importWindowBundle({ file: blob, newName: '跨机恢复环境', passphrase: 'correct-horse-1' });
    expect(imp.ok).toBe(true);
    expect(imp.created).toBe(true);
    expect(imp.windowId).toBeTruthy();
    expect(imp.cookies?.imported).toBeGreaterThan(0);
    expect(imp.mock).toBe(true);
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
  it('创建和改绑代理只调用原子接口，旧后端拒绝时不回退为直连窗口', async () => {
    const mod = await loadApi('');
    const base = 'http://127.0.0.1:52800';
    mod.setBaseUrl(base);
    const requests: string[] = [];
    const bodies: unknown[] = [];
    vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
      requests.push(init.method + ' ' + url);
      bodies.push(JSON.parse(String(init.body)));
      return new Response('{}', { status: 404, headers: { 'content-type': 'application/json' } });
    }));
    const newProxy = { host: 'proxy.example', port: 8080, account: 'alice', password: 'secret' };
    await expect(mod.api.createWindow({ name: 'a', newProxy })).rejects.toMatchObject({ status: 404 });
    await expect(mod.api.updateWindow('w1', { newProxy })).rejects.toMatchObject({ status: 404 });
    expect(requests).toEqual(['POST ' + base + '/windows/with-proxy', 'PUT ' + base + '/windows/w1/with-proxy']);
    for (const body of bodies) {
      expect(body).toMatchObject({ newProxy: { username: 'alice', password: 'secret' } });
      expect(body).not.toHaveProperty('proxyId');
    }
  });

  it('真实备份导入和导出在后端不可达时返回错误', async () => {
    const mod = await loadApi('');
    expect(mod.state.mockMode).toBe('auto');
    mod.setBaseUrl('http://127.0.0.1:52800');
    vi.stubGlobal('fetch', vi.fn(async () => { throw new TypeError('Failed to fetch'); }));

    await expect(mod.api.exportWindowBundle('w1', { passphrase: 'correct-horse-1' })).rejects.toThrow();
    await expect(mod.api.importWindowBundle({
      file: new File(['bundle'], 'test.whorl'), passphrase: 'correct-horse-1'
    })).rejects.toThrow();
  });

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

  it('auto 模式断网时所有写入路径均拒绝，模拟数据保持不变', async () => {
    const mod = await loadApi('');
    vi.stubGlobal('fetch', vi.fn(async () => { throw new TypeError('offline'); }));
    await expect(mod.api.createWindow({ name: 'offline' })).rejects.toThrow('offline');
    await expect(mod.api.updateWindow('w1', { name: 'offline' })).rejects.toThrow('offline');
    await expect(mod.api.deleteWindow('w2')).rejects.toThrow('offline');
    await expect(mod.api.updatesCheck()).rejects.toThrow('offline');
    await expect(mod.api.stopAllWindows()).rejects.toThrow('offline');
    await expect(mod.extOps.remove('ext1')).rejects.toThrow('offline');
    mod.setMockMode('on');
    const rows = await mod.api.listWindows();
    expect(rows).toHaveLength(12);
    expect(rows).not.toContainEqual(expect.objectContaining({ name: 'offline' }));
  });

  it('auto 模式写请求超时后不返回演示结果，也不重复提交', async () => {
    const mod = await loadApi('');
    vi.useFakeTimers();
    const fetchMock = vi.fn((_url: string, init: RequestInit) =>
      new Promise((_resolve, reject) => {
        init.signal?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')));
      }));
    vi.stubGlobal('fetch', fetchMock);
    const result = expect(mod.api.createWindow({ name: 'timeout' })).rejects.toThrow(/超时/);
    await vi.advanceTimersByTimeAsync(8100);
    await result;
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it('deleteWindow / restoreTrash / purgeTrash / emptyTrash 使用长超时，不在默认 8s 误超时', async () => {
    const mod = await loadApi('?mock=0');
    mod.setMockMode('off');
    vi.useFakeTimers();

    const signals: AbortSignal[] = [];
    vi.stubGlobal('fetch', vi.fn((_url: string, init: RequestInit) => {
      const sig = init.signal as AbortSignal;
      signals.push(sig);
      return new Promise((_resolve, reject) => {
        sig.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')));
      });
    }));

    const checkTimeout = async (start: () => Promise<unknown>, aliveAfterMs: number, timeoutMs: number) => {
      const idx = signals.length;
      const pending = start();
      const assertion = expect(pending).rejects.toThrow(/超时/);
      await vi.advanceTimersByTimeAsync(8_100);
      expect(signals[idx]?.aborted).toBe(false);
      await vi.advanceTimersByTimeAsync(aliveAfterMs - 8_100);
      expect(signals[idx]?.aborted).toBe(false);
      await vi.advanceTimersByTimeAsync(timeoutMs - aliveAfterMs + 100);
      expect(signals[idx]?.aborted).toBe(true);
      await assertion;
    };

    await checkTimeout(() => mod.api.deleteWindow('w1'), 119_000, 120_000);
    await checkTimeout(() => mod.api.deleteWindow('w1', { permanent: true }), 119_000, 120_000);
    await checkTimeout(() => mod.api.restoreTrash(['w1', 'w2', 'w3']), 120_000, 360_000);
    await checkTimeout(() => mod.api.restoreTrash(Array.from({ length: 10 }, (_, i) => `w${i}`)), 120_000, 600_000);
    await checkTimeout(() => mod.api.purgeTrash(['w1', 'w2']), 120_000, 240_000);
    await checkTimeout(() => mod.api.emptyTrash(), 120_000, 600_000);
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

  it('内核下载请求超时使用 AbortSignal，调用方 signal 可主动取消', async () => {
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

  it('kernelOps.integrity 遇到 400 {error:{code,message}} 抛出干净 message，绝不出现 [object Object]', async () => {
    const mod = await loadApi('?mock=0');
    mod.setMockMode('off');
    mod.setBaseUrl('http://127.0.0.1:52800');
    vi.stubGlobal('fetch', vi.fn(async () => new Response(
      JSON.stringify({ error: { code: 'invalid', message: '未配置内核路径（KernelPath 为空）' } }),
      { status: 400, headers: { 'content-type': 'application/json' } }
    )));

    const err = await mod.kernelOps.integrity().catch((e: unknown) => e) as {
      message: string; status?: number; code?: string; body?: unknown;
    };
    expect(err).toBeInstanceOf(Error);
    expect(err.message).toBe('未配置内核路径（KernelPath 为空）');
    expect(err.status).toBe(400);
    expect(err.code).toBe('invalid');
    expect(err.body).toEqual({ error: { code: 'invalid', message: '未配置内核路径（KernelPath 为空）' } });
    expect(err.message).not.toContain('[object Object]');
    expect(String(err.message)).not.toContain('HTTP 400');

    const { formatApiError, isKernelMissingError } = await import('../format');
    expect(isKernelMissingError(err)).toBe(true);
    expect(formatApiError(err)).not.toContain('[object Object]');
  });

  it('kernelOps.download / status 对字符串或对象 error 均提取可读文本', async () => {
    const mod = await loadApi('?mock=0');
    mod.setMockMode('off');
    mod.setBaseUrl('http://127.0.0.1:52800');

    vi.stubGlobal('fetch', vi.fn(async (url: string) => {
      const body = String(url).includes('/kernel/download/job-1')
        ? { error: '任务不存在' }
        : { message: '清单版本不存在' };
      return new Response(JSON.stringify(body), { status: 404, headers: { 'content-type': 'application/json' } });
    }));

    const dlErr = await mod.kernelOps.download('159.0.8154.34').catch((e: unknown) => e) as { message: string; status?: number };
    expect(dlErr.message).toBe('清单版本不存在');
    expect(dlErr.status).toBe(404);

    const stErr = await mod.kernelOps.status('job-1').catch((e: unknown) => e) as { message: string; status?: number };
    expect(stErr.message).toBe('任务不存在');
    expect(stErr.status).toBe(404);

    vi.stubGlobal('fetch', vi.fn(async () => new Response('plain failure', { status: 502 })));
    const nonJsonErr = await mod.kernelOps.integrity().catch((e: unknown) => e) as { message: string; status?: number };
    expect(nonJsonErr.status).toBe(502);
    expect(nonJsonErr.message).not.toContain('[object Object]');
    expect(nonJsonErr.message.length).toBeGreaterThan(0);
  });

  it('api.removeKernel 发送 DELETE /kernel 并解析成功结果与 409 错误对象', async () => {
    const mod = await loadApi('?mock=0');
    mod.setMockMode('off');
    mod.setBaseUrl('http://127.0.0.1:52800');
    mod.setApiKey('remove-key');

    let seenUrl = '';
    let seenInit: RequestInit | undefined;
    const fetchMock = vi.fn(async (url: string, init: RequestInit) => {
      seenUrl = String(url);
      seenInit = init;
      return new Response(JSON.stringify({
        ok: true, removed: ['aliasmode-chromium-159.0.8154.34'], freedBytes: 180_000_000
      }), { status: 200, headers: { 'content-type': 'application/json' } });
    });
    vi.stubGlobal('fetch', fetchMock);

    const res = await mod.api.removeKernel();
    expect(seenUrl).toBe('http://127.0.0.1:52800/kernel');
    expect(seenInit?.method).toBe('DELETE');
    expect(new Headers(seenInit?.headers).get('authorization')).toBe('Bearer remove-key');
    expect(res).toEqual({ ok: true, removed: ['aliasmode-chromium-159.0.8154.34'], freedBytes: 180_000_000 });

    vi.stubGlobal('fetch', vi.fn(async () => new Response(
      JSON.stringify({ error: { code: 'kernel_in_use', message: '内核仍被运行中的窗口占用' } }),
      { status: 409, headers: { 'content-type': 'application/json' } }
    )));
    const err = await mod.api.removeKernel().catch((e: unknown) => e) as {
      message: string; status?: number; code?: string; body?: unknown;
    };
    expect(err).toBeInstanceOf(Error);
    expect(err.status).toBe(409);
    expect(err.code).toBe('kernel_in_use');
    expect(err.message).toBe('内核仍被运行中的窗口占用');
    expect(err.message).not.toContain('[object Object]');
    expect(err.body).toEqual({ error: { code: 'kernel_in_use', message: '内核仍被运行中的窗口占用' } });
  });

  it('mock 模式下 api.removeKernel 调用 mock.kernelRemove 返回已释放字节', async () => {
    const mod = await loadApi('?mock=1');
    const res = await mod.api.removeKernel();
    expect(res.ok).toBe(true);
    expect(res.removed).toEqual(['aliasmode-chromium-159.0.8154.34']);
    expect(res.freedBytes).toBe(180_000_000);
  });
});

describe('bundle HTTP 契约（.whorl 导出 / 导入）', () => {
  it('exportWindowBundle 发送 POST /windows/{id}/bundle/export JSON 并解析 .whorl 文件名与 x-whorl-* 头', async () => {
    const mod = await loadApi('?mock=0');
    mod.setBaseUrl('http://127.0.0.1:52800');
    mod.setApiKey('bundle-key');
    let seenUrl = '';
    let seenInit: RequestInit | undefined;
    const fetchMock = vi.fn(async (url: string, init: RequestInit) => {
      seenUrl = String(url);
      seenInit = init;
      return new Response(new Uint8Array([0x57, 0x48, 0x4f, 0x52, 0x4c]), {
        status: 200,
        headers: {
          'content-type': 'application/octet-stream',
          'content-disposition': 'attachment; filename="w1-20261225-120000.whorl"',
          'x-whorl-format': 'whorl-bundle',
          'x-whorl-types': 'cookies,bookmarks',
          'x-whorl-skipped': 'passwords',
          'x-whorl-cookies': '42',
          'x-whorl-has-proxy': 'true',
          'x-whorl-note': 'ok'
        }
      });
    });
    vi.stubGlobal('fetch', fetchMock);

    const r = await mod.api.exportWindowBundle('w/1', { passphrase: 'passphrase-8+', types: ['cookies', 'bookmarks'], includeProxy: false });
    expect(seenUrl).toBe('http://127.0.0.1:52800/windows/w%2F1/bundle/export');
    expect(seenInit?.method).toBe('POST');
    const headers = new Headers(seenInit?.headers);
    expect(headers.get('authorization')).toBe('Bearer bundle-key');
    expect(headers.get('content-type')).toBe('application/json');
    expect(headers.get('accept')).toBe('application/octet-stream');
    expect(JSON.parse(String(seenInit?.body))).toEqual({
      passphrase: 'passphrase-8+',
      types: ['cookies', 'bookmarks'],
      includeProxy: false
    });
    expect(r.filename).toBe('w1-20261225-120000.whorl');
    expect(r.headers).toEqual({
      format: 'whorl-bundle',
      types: 'cookies,bookmarks',
      skipped: 'passwords',
      cookies: '42',
      hasProxy: 'true',
      note: 'ok'
    });
    expect(r.blob.size).toBe(5);
  });

  it('exportWindowBundle 默认 includeProxy=true、省略空 types，缺 Content-Disposition 时回退 .whorl 文件名', async () => {
    const mod = await loadApi('?mock=0');
    let body: Record<string, unknown> = {};
    vi.stubGlobal('fetch', vi.fn(async (_url: string, init: RequestInit) => {
      body = JSON.parse(String(init.body));
      return new Response('bytes', {
        status: 200,
        headers: { 'content-disposition': "attachment; filename*=UTF-8''env-%E4%B8%AD.whorl" }
      });
    }));
    const r1 = await mod.api.exportWindowBundle('w1', { passphrase: 'passphrase-8+' });
    expect(body).toEqual({ passphrase: 'passphrase-8+', includeProxy: true });
    expect(body).not.toHaveProperty('types');
    expect(r1.filename).toBe('env-中.whorl');
    expect(r1.headers.format).toBeUndefined();

    vi.stubGlobal('fetch', vi.fn(async () => new Response('bytes', { status: 200 })));
    const r2 = await mod.api.exportWindowBundle('w1', { passphrase: 'passphrase-8+' });
    expect(r2.filename).toMatch(/^w1-\d{8}-\d{6}\.whorl$/);
  });

  it('exportWindowBundle 超时为 120s，4xx 与 off 模式错误不回落 mock', async () => {
    const mod = await loadApi('?mock=0');
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{"error":{"code":"invalid","message":"口令至少 8 位"}}', {
      status: 400, headers: { 'content-type': 'application/json' }
    })));
    await expect(mod.api.exportWindowBundle('w1', { passphrase: '123' })).rejects.toMatchObject({ status: 400 });

    mod.setMockMode('auto');
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{"error":{"code":"already_running","message":"运行中"}}', {
      status: 409, headers: { 'content-type': 'application/json' }
    })));
    await expect(mod.api.exportWindowBundle('w1', { passphrase: 'passphrase-8+' })).rejects.toMatchObject({ status: 409 });
    expect(mod.state.degraded).toBe(false);

    mod.setMockMode('off');
    vi.useFakeTimers();
    let capturedSignal: AbortSignal | undefined;
    vi.stubGlobal('fetch', vi.fn((_url: string, init: RequestInit) => {
      capturedSignal = init.signal as AbortSignal;
      return new Promise((_resolve, reject) => {
        capturedSignal?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')));
      });
    }));
    const pending = mod.api.exportWindowBundle('w1', { passphrase: 'passphrase-8+' });
    const assertion = expect(pending).rejects.toThrow(/超时/);
    await vi.advanceTimersByTimeAsync(119_000);
    expect(capturedSignal?.aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(1_200);
    await assertion;
    expect(capturedSignal?.aborted).toBe(true);
  });

  it('importWindowBundle 发送 multipart FormData 到 POST /windows/bundle/import 且不手设 Content-Type', async () => {
    const mod = await loadApi('?mock=0');
    let seenUrl = '';
    let seenInit: RequestInit | undefined;
    vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
      seenUrl = String(url);
      seenInit = init;
      return new Response(JSON.stringify({
        ok: true, windowId: 'w-new', created: true,
        proxyBound: true, proxyCreated: false,
        cookies: { total: 10, imported: 9, expired: 1, failed: 0 },
        files: 7, skipped: 1, warnings: ['warn-1']
      }), { status: 200, headers: { 'content-type': 'application/json' } });
    }));

    const blob = new Blob(['bundle-bytes'], { type: 'application/octet-stream' });
    const r = await mod.api.importWindowBundle({
      file: blob,
      passphrase: 'passphrase-8+',
      targetWindowId: 'w-exist',
      newName: '新名字',
      includeProxy: false,
      restoreConfig: true
    });
    expect(seenUrl).toBe('http://127.0.0.1:52800/windows/bundle/import');
    expect(seenInit?.method).toBe('POST');
    const headers = new Headers(seenInit?.headers);
    expect(headers.get('authorization')).toBeTruthy();
    expect(headers.get('content-type')).toBeNull();
    expect(seenInit?.body).toBeInstanceOf(FormData);
    const fd = seenInit?.body as FormData;
    const filePart = fd.get('file') as File;
    expect(filePart).toBeTruthy();
    expect(filePart.name).toBe('bundle.whorl');
    expect(fd.get('passphrase')).toBe('passphrase-8+');
    expect(fd.get('targetWindowId')).toBe('w-exist');
    expect(fd.get('newName')).toBe('新名字');
    expect(fd.get('includeProxy')).toBe('false');
    expect(fd.get('restoreConfig')).toBe('true');
    expect(r.windowId).toBe('w-new');
    expect(r.cookies?.imported).toBe(9);
  });

  it('importWindowBundle 缺省可选字段只传必要项、includeProxy 默认 true，off 模式错误直接抛', async () => {
    const mod = await loadApi('?mock=0');
    let fd: FormData | null = null;
    vi.stubGlobal('fetch', vi.fn(async (_url: string, init: RequestInit) => {
      fd = init.body as FormData;
      return new Response('bad passphrase', { status: 400 });
    }));
    const file = new File(['x'], 'orig.whorl');
    await expect(mod.api.importWindowBundle({ file, passphrase: 'passphrase-8+' })).rejects.toMatchObject({ status: 400 });
    const form = fd as unknown as FormData;
    expect(form.get('passphrase')).toBe('passphrase-8+');
    expect(form.get('includeProxy')).toBe('true');
    expect(form.get('targetWindowId')).toBeNull();
    expect(form.get('newName')).toBeNull();
    expect(form.get('restoreConfig')).toBeNull();
    expect((form.get('file') as File).name).toBe('orig.whorl');

    mod.setMockMode('off');
    vi.stubGlobal('fetch', vi.fn(async () => { throw new TypeError('network down'); }));
    await expect(mod.api.importWindowBundle({ file, passphrase: 'passphrase-8+' })).rejects.toThrow('network down');

    vi.useFakeTimers();
    let sig: AbortSignal | undefined;
    vi.stubGlobal('fetch', vi.fn((_url: string, init: RequestInit) => {
      sig = init.signal as AbortSignal;
      return new Promise((_resolve, reject) => {
        sig?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')));
      });
    }));
    const p = mod.api.importWindowBundle({ file, passphrase: 'passphrase-8+' });
    const assertion = expect(p).rejects.toThrow(/超时/);
    await vi.advanceTimersByTimeAsync(179_000);
    expect(sig?.aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(1_200);
    await assertion;
    expect(sig?.aborted).toBe(true);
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

  it('拒绝非回环与未携带 key 的跨源 ?base=，并从地址栏清除 base/key 参数', async () => {
    vi.resetModules();
    localStorage.clear();
    localStorage.setItem('whorl.baseUrl', 'http://127.0.0.1:52800');
    localStorage.setItem('whorl.apiKey', 'whorl_canary_secret_key');
    window.history.replaceState(null, '', 'http://localhost:5173/?base=https%3A%2F%2Funtrusted.example&key=evil-key&mock=0');

    const mod = await import('../api');
    expect(mod.state.baseUrl).toBe('http://127.0.0.1:52800');
    expect(mod.state.apiKey).toBe('whorl_canary_secret_key');
    expect(localStorage.getItem('whorl.baseUrl')).toBe('http://127.0.0.1:52800');
    expect(localStorage.getItem('whorl.apiKey')).toBe('whorl_canary_secret_key');
    expect(window.location.search).toBe('?mock=0');

    // 跨源回环但未提供 ?key=：拒绝覆盖，避免把既有密钥发往其它端口/主机
    const core = await import('../api-core');
    window.history.replaceState(null, '', 'http://localhost:5173/?base=http%3A%2F%2F127.0.0.1%3A59999&mock=0');
    core.applyQueryParams();
    expect(mod.state.baseUrl).toBe('http://127.0.0.1:52800');
    expect(mod.state.apiKey).toBe('whorl_canary_secret_key');
    expect(localStorage.getItem('whorl.baseUrl')).toBe('http://127.0.0.1:52800');
    expect(window.location.search).toBe('?mock=0');

    // 同源 ?base= 允许生效，且跨源切换到同源且无 ?key= 时清空旧 apiKey
    window.history.replaceState(null, '', 'http://localhost:5173/?base=http%3A%2F%2Flocalhost%3A5173%2F&mock=0');
    core.applyQueryParams();
    expect(mod.state.baseUrl).toBe('http://localhost:5173');
    expect(localStorage.getItem('whorl.baseUrl')).toBe('http://localhost:5173');
    expect(mod.state.apiKey).toBe('');
    expect(localStorage.getItem('whorl.apiKey')).toBeNull();
    expect(window.location.search).toBe('?mock=0');
  });

  it('setBaseUrl 拒绝非回环或非法协议，切换回环源时清空已存储的 apiKey', async () => {
    const mod = await loadApi('?mock=0', () => {
      localStorage.setItem('whorl.baseUrl', 'http://127.0.0.1:52800');
      localStorage.setItem('whorl.apiKey', 'stored-secret-key');
    });
    expect(mod.state.baseUrl).toBe('http://127.0.0.1:52800');
    expect(mod.state.apiKey).toBe('stored-secret-key');

    for (const bad of ['https://untrusted.example', 'http://192.168.1.10:52800', 'javascript:alert(1)', 'file:///etc/passwd', 'not-a-url']) {
      mod.setBaseUrl(bad);
      expect(mod.state.baseUrl).toBe('http://127.0.0.1:52800');
      expect(mod.state.apiKey).toBe('stored-secret-key');
      expect(localStorage.getItem('whorl.baseUrl')).toBe('http://127.0.0.1:52800');
      expect(localStorage.getItem('whorl.apiKey')).toBe('stored-secret-key');
    }

    // 同源带尾部斜杠不清空 apiKey
    mod.setBaseUrl('http://127.0.0.1:52800/');
    expect(mod.state.baseUrl).toBe('http://127.0.0.1:52800');
    expect(mod.state.apiKey).toBe('stored-secret-key');

    // 切换到不同回环源清空 apiKey 与 localStorage['whorl.apiKey']
    mod.setBaseUrl('http://[::1]:52801');
    expect(mod.state.baseUrl).toBe('http://[::1]:52801');
    expect(localStorage.getItem('whorl.baseUrl')).toBe('http://[::1]:52801');
    expect(mod.state.apiKey).toBe('');
    expect(localStorage.getItem('whorl.apiKey')).toBeNull();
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
          if (cmd === 'backend_info') return { baseUrl: 'whorl-api://localhost', apiKey: 'tauri-key', port: 0, running: true, error: '' };
          return {};
        })
      }
    };
    const mod = await loadApi('?mock=0');
    try {
      const ok = await mod.initHostConnection();
      expect(ok).toBe(true);
      expect(mod.state.baseUrl).toBe('whorl-api://localhost');
      expect(mod.state.apiKey).toBe('tauri-key');
    } finally {
      delete (window as Window & { __TAURI__?: unknown }).__TAURI__;
    }
  });

  it('Tauri 忽略旧回环配置，等待本地 IPC 握手且仅在内存保留地址和密钥', async () => {
    let releaseInfo: ((value: unknown) => void) | undefined;
    const invoke = vi.fn((cmd: string) => {
      if (cmd === 'backend_info') {
        return new Promise((resolve) => { releaseInfo = resolve; });
      }
      return Promise.resolve({});
    });
    (window as Window & { __TAURI__?: unknown }).__TAURI__ = { core: { invoke } };
    const fetchMock = vi.fn(async (_url: string, init: RequestInit) => {
      expect(new Headers(init.headers).get('Authorization')).toBe('Bearer tauri-real-key');
      return new Response(JSON.stringify({ items: [] }), {
        status: 200, headers: { 'content-type': 'application/json' }
      });
    });
    vi.stubGlobal('fetch', fetchMock);
    const mod = await loadApi('?mock=0&base=http%3A%2F%2F127.0.0.1%3A52800&key=stale-query-key', () => {
      localStorage.setItem('whorl.baseUrl', 'http://127.0.0.1:53211');
      localStorage.setItem('whorl.apiKey', 'stale-local-key');
    });
    try {
      expect(mod.state.baseUrl).toBe('');
      expect(mod.state.apiKey).toBe('');
      const core = await import('../api-core');
      const pending = core.bareFetch('/windows', { headers: core.authHeaders() });
      await Promise.resolve();
      expect(fetchMock).not.toHaveBeenCalled();
      releaseInfo?.({ baseUrl: 'http://whorl-api.localhost', apiKey: 'tauri-real-key', port: 0, running: true, error: '' });
      await pending;
      expect(fetchMock).toHaveBeenCalledTimes(1);
      expect(fetchMock.mock.calls[0]?.[0]).toBe('http://whorl-api.localhost/windows');
      const infoCalls = invoke.mock.calls.filter((c) => c[0] === 'backend_info');
      expect(infoCalls.length).toBe(1);
      expect(localStorage.getItem('whorl.baseUrl')).toBeNull();
      expect(localStorage.getItem('whorl.apiKey')).toBeNull();
    } finally {
      delete (window as Window & { __TAURI__?: unknown }).__TAURI__;
    }
  });

  it('Tauri 模式下 setApiKey 只更新内存且不写入 localStorage', async () => {
    stubTauriInvoke((cmd) => {
      if (cmd === 'backend_info') {
        return { baseUrl: 'http://whorl-api.localhost', apiKey: 'initial-tauri-key', port: 0, running: true, error: '' };
      }
      return {};
    });
    const mod = await loadApi('?mock=0');
    try {
      mod.setApiKey('new-in-memory-tauri-key');
      expect(mod.state.apiKey).toBe('new-in-memory-tauri-key');
      expect(localStorage.getItem('whorl.apiKey')).toBeNull();
    } finally {
      delete (window as Window & { __TAURI__?: unknown }).__TAURI__;
    }
  });

  it('getApiKey 请求 GET /apiKey，resetApiKey 请求 POST /apiKey/reset 并同步内存 Key', async () => {
    const fetchMock = vi.fn(async (url: string, init: RequestInit) => {
      if (url.endsWith('/apiKey') && (init.method || 'GET') === 'GET') {
        return new Response(JSON.stringify({ value: 'whorl_fetched_key', createdAt: '2026-12-29T00:00:00Z', lastUsedAt: null }), {
          status: 200, headers: { 'content-type': 'application/json' }
        });
      }
      if (url.endsWith('/apiKey/reset') && init.method === 'POST') {
        expect(new Headers(init.headers).get('Authorization')).toBe('Bearer demo_local_api_key_0000000000000000');
        return new Response(JSON.stringify({ value: 'whorl_reset_key', createdAt: '2026-12-29T00:01:00Z', lastUsedAt: null }), {
          status: 200, headers: { 'content-type': 'application/json' }
        });
      }
      return new Response('{}', { status: 404, headers: { 'content-type': 'application/json' } });
    });
    vi.stubGlobal('fetch', fetchMock);
    const mod = await loadApi('?mock=0');
    try {
      const info = await mod.api.getApiKey();
      expect(info.value).toBe('whorl_fetched_key');
      const next = await mod.api.resetApiKey();
      expect(next.value).toBe('whorl_reset_key');
      expect(mod.state.apiKey).toBe('whorl_reset_key');
      expect(localStorage.getItem('whorl.apiKey')).toBe('whorl_reset_key');
    } finally {
      vi.unstubAllGlobals();
    }
  });
});

describe('Tauri 自定义协议 multipart 预序列化与目录选择兜底', () => {
  afterEach(() => {
    delete (window as Window & { __TAURI__?: unknown }).__TAURI__;
  });

  it('Tauri 宿主下 extOps.upload 将 ZIP 二进制序列化为完整 Uint8Array multipart 并设置 30s 超时', async () => {
    stubTauriInvoke((cmd) => {
      if (cmd === 'backend_info') {
        return { baseUrl: 'http://whorl-api.localhost', apiKey: 'tauri-upload-key', port: 0, running: true, error: '' };
      }
      return {};
    });
    const mod = await loadApi('?mock=0');
    expect(mod.state.mockMode).toBe('off');
    mod.setMockMode('off');

    let seenUrl = '';
    let seenInit: RequestInit | undefined;
    vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
      seenUrl = String(url);
      seenInit = init;
      return new Response(JSON.stringify({ ok: true, extension: { id: 'ext-up', name: 'Google QR' } }), {
        status: 200, headers: { 'content-type': 'application/json' }
      });
    }));

    const zipBytes = new Uint8Array([0x50, 0x4b, 0x03, 0x04, 0x00, 0xff, 0x0d, 0x0a, 0x2d, 0x2d, 0x80]);
    const filename = 'google-qr-sms-helper-v1.1.0.zip';
    const file = new File([zipBytes], filename, { type: 'application/zip' });
    const res = await mod.extOps.upload(file);
    expect(res.ok).toBe(true);
    expect(seenUrl).toBe('http://whorl-api.localhost/extensions/upload');
    expect(seenInit?.method).toBe('POST');

    const headers = new Headers(seenInit?.headers);
    expect(headers.get('authorization')).toBe('Bearer tauri-upload-key');
    const contentType = headers.get('content-type') || '';
    expect(contentType).toMatch(/^multipart\/form-data; boundary=----WhorlFormBoundary[0-9a-f]{24}$/);

    const body: unknown = seenInit?.body;
    expect(body).toBeInstanceOf(Uint8Array);
    expect(body).not.toBeInstanceOf(FormData);
    const parsed = parseMultipartBytes(body as Uint8Array, contentType);
    expect(parsed.parts).toHaveLength(1);
    expect(parsed.tail).toBe(`--${parsed.boundary}--\r\n`);
    expect(parsed.parts[0].headers).toContain('Content-Disposition: form-data; name="file";');
    expect(parsed.parts[0].headers).toContain(`filename="${filename}"`);
    expect(parsed.parts[0].headers).toContain('Content-Type: application/zip');
    expect(Array.from(parsed.parts[0].data)).toEqual(Array.from(zipBytes));
  });

  it('extOps.upload 超时为 30s，8s 默认超时点不中断，30s 才中止请求', async () => {
    vi.useFakeTimers();
    const mod = await loadApi('?mock=0');
    mod.setMockMode('off');
    mod.setBaseUrl('http://whorl-api.localhost');

    let capturedSignal: AbortSignal | undefined;
    const fetchMock = vi.fn((_url: string, init: RequestInit) => {
      capturedSignal = init.signal as AbortSignal;
      return new Promise((_resolve, reject) => {
        capturedSignal?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')));
      });
    });
    vi.stubGlobal('fetch', fetchMock);

    const pending = mod.extOps.upload(new File([new Uint8Array([0x50, 0x4b])], 'slow.zip'));
    const assertion = expect(pending).rejects.toThrow(/30s/);
    await vi.advanceTimersByTimeAsync(8_100);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(capturedSignal?.aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(21_000);
    expect(capturedSignal?.aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(capturedSignal?.aborted).toBe(true);
    await assertion;
  });

  it('非 Tauri 但 baseUrl 为自定义协议时同样预序列化 FormData；普通 Web 回环地址保留原生 FormData', async () => {
    const mod = await loadApi('?mock=0');
    mod.setMockMode('off');
    const seen: RequestInit[] = [];
    vi.stubGlobal('fetch', vi.fn(async (_url: string, init: RequestInit) => {
      seen.push(init);
      return new Response(JSON.stringify({ ok: true, extension: { id: 'ext-web', name: 'Demo' } }), {
        status: 200, headers: { 'content-type': 'application/json' }
      });
    }));

    mod.setBaseUrl('whorl-api://localhost');
    await mod.extOps.upload(new File([new Uint8Array([1, 2, 255])], 'a.zip', { type: 'application/zip' }));
    expect(seen[0].body).toBeInstanceOf(Uint8Array);
    expect(new Headers(seen[0].headers).get('content-type')).toMatch(/^multipart\/form-data; boundary=/);

    mod.setBaseUrl('http://127.0.0.1:52800');
    await mod.extOps.upload(new File(['plain'], 'b.zip', { type: 'application/zip' }));
    expect(seen[1].body).toBeInstanceOf(FormData);
    expect(new Headers(seen[1].headers).get('content-type')).toBeNull();
  });

  it('Tauri 宿主下 api.importWindowBundle 序列化文件二进制与全部表单字段', async () => {
    stubTauriInvoke((cmd) => {
      if (cmd === 'backend_info') {
        return { baseUrl: 'whorl-api://localhost', apiKey: 'tauri-bundle-key', port: 0, running: true, error: '' };
      }
      return {};
    });
    const mod = await loadApi('?mock=0');
    mod.setMockMode('off');

    let seenUrl = '';
    let seenInit: RequestInit | undefined;
    vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit) => {
      seenUrl = String(url);
      seenInit = init;
      return new Response(JSON.stringify({ ok: true, windowId: 'w-imported', created: true }), {
        status: 200, headers: { 'content-type': 'application/json' }
      });
    }));

    const bundleBytes = new Uint8Array([0x57, 0x48, 0x4f, 0x52, 0x4c, 0x00, 0xff, 0x0d, 0x0a, 0x01]);
    const file = new File([bundleBytes], 'profile.whorl', { type: 'application/octet-stream' });
    const r = await mod.api.importWindowBundle({
      file,
      passphrase: 'passphrase-8+',
      targetWindowId: 'w-target-01',
      newName: '跨机恢复环境',
      includeProxy: false,
      restoreConfig: true
    });
    expect(r.windowId).toBe('w-imported');
    expect(seenUrl).toBe('whorl-api://localhost/windows/bundle/import');

    const contentType = new Headers(seenInit?.headers).get('content-type') || '';
    expect(contentType).toMatch(/^multipart\/form-data; boundary=/);
    const body: unknown = seenInit?.body;
    expect(body).toBeInstanceOf(Uint8Array);
    expect(body).not.toBeInstanceOf(FormData);

    const { parts, tail, boundary } = parseMultipartBytes(body as Uint8Array, contentType);
    expect(tail).toBe(`--${boundary}--\r\n`);
    const decoder = new TextDecoder();
    const byName: Record<string, { headers: string; text: string; bytes: Uint8Array }> = {};
    for (const p of parts) {
      const m = /name="([^"]+)"/.exec(p.headers);
      if (m) byName[m[1]] = { headers: p.headers, text: decoder.decode(p.data), bytes: p.data };
    }
    expect(byName.file?.headers).toContain('filename="profile.whorl"');
    expect(Array.from(byName.file?.bytes || [])).toEqual(Array.from(bundleBytes));
    expect(byName.passphrase?.text).toBe('passphrase-8+');
    expect(byName.targetWindowId?.text).toBe('w-target-01');
    expect(byName.newName?.text).toBe('跨机恢复环境');
    expect(byName.includeProxy?.text).toBe('false');
    expect(byName.restoreConfig?.text).toBe('true');
  });

  it('Tauri 自定义协议下已中止的外部 signal 在序列化前直接抛错且不发起 fetch', async () => {
    stubTauriInvoke((cmd) => (cmd === 'backend_info'
      ? { baseUrl: 'http://whorl-api.localhost', apiKey: 'k', port: 0, running: true, error: '' }
      : {}));
    const mod = await loadApi('?mock=0');
    mod.setMockMode('off');
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const ctrl = new AbortController();
    const reason = new DOMException('Aborted', 'AbortError');
    ctrl.abort(reason);
    await expect(mod.api.importWindowBundle(
      { file: new File(['x'], 'x.whorl'), passphrase: 'passphrase-8+' },
      ctrl.signal
    )).rejects.toBe(reason);
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('pickFolder 在 pick_folder_unsupported 时返回 undefined，null 返回 null，其他错误继续抛出', async () => {
    let mode: 'unsupported' | 'cancel' | 'empty' | 'denied' | 'picked' = 'unsupported';
    stubTauriInvoke((cmd) => {
      if (cmd !== 'pick_folder') return {};
      if (mode === 'unsupported') throw new Error('command pick_folder error: pick_folder_unsupported');
      if (mode === 'denied') throw new Error('permission denied');
      if (mode === 'cancel') return null;
      if (mode === 'empty') return '';
      return 'D:\\Extensions\\demo';
    });
    const { pickFolder } = await import('../host');
    expect(await pickFolder()).toBeUndefined();
    mode = 'cancel';
    expect(await pickFolder()).toBeNull();
    mode = 'empty';
    expect(await pickFolder()).toBeNull();
    mode = 'picked';
    expect(await pickFolder()).toBe('D:\\Extensions\\demo');
    mode = 'denied';
    await expect(pickFolder()).rejects.toThrow('permission denied');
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
