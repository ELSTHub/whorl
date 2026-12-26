import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { WindowFormModal } from '../WindowFormModal';
import { api } from '../../lib/api';
import type { WindowModel } from '../../lib/types';

vi.mock('sonner', () => ({
  toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn(), info: vi.fn(), loading: vi.fn() }),
  Toaster: () => null
}));

vi.mock('../../lib/api', () => ({
  api: {
    createProxy: vi.fn(),
    updateProxy: vi.fn(),
    deleteProxy: vi.fn(),
    checkProxy: vi.fn(),
    createWindow: vi.fn(),
    updateWindow: vi.fn()
  },
  state: { mockMode: 'off', degraded: false },
  initHostConnection: vi.fn().mockResolvedValue(false)
}));

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;

describe('WindowFormModal 极简表单', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.createProxy.mockResolvedValue({ id: 'p-new', protocol: 'socks5', host: '203.0.113.9', port: 1080 });
    mockedApi.deleteProxy.mockResolvedValue({ ok: true });
    mockedApi.checkProxy.mockResolvedValue({ id: 'p-new', status: 'ok', lastCheckOk: true, latencyMs: 86, city: 'Tokyo' });
    mockedApi.createWindow.mockResolvedValue({ id: 'w-new' });
    mockedApi.updateWindow.mockResolvedValue({ id: 'w-edit' });
    mockedApi.updateProxy.mockResolvedValue({ ok: true });
  });

  it('不渲染任何 Seed 控件，默认折叠高级选项，留空名称自动编号并提交真实字段', async () => {
    const onClose = vi.fn();
    wrap(<WindowFormModal open onClose={onClose} nextAutoNumber={7} />);

    expect(screen.queryByLabelText(/seed/i)).toBeNull();
    expect(document.body.textContent?.toLowerCase()).not.toContain('seed');

    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));
    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    const body = mockedApi.createWindow.mock.calls[0][0] as Record<string, unknown>;
    expect(body.name).toBe('窗口 7');
    expect(body.seed).toBeGreaterThanOrEqual(10000);
    expect(body.seed).toBeLessThan(910000);
    expect(body.coreType).toBe('chrome');
    expect(body.fingerprintNoise).toBe(false);
    expect(body.screenPreset).toBeNull();
    expect(body.windowWidth).toBe(1280);
    expect(body.windowHeight).toBe(800);
    expect(body.autoTimezoneFromProxy).toBe(true);
    expect(body.timezoneManual).toBe(false);
    expect(body.languageManual).toBe(false);
    expect(body.proxyId).toBe('');
    expect(onClose).toHaveBeenCalled();
  });

  it('粘贴代理自动拆填协议、主机、端口、账号密码', () => {
    wrap(<WindowFormModal open onClose={() => {}} />);
    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));
    const hostInput = screen.getByLabelText('代理主机');
    fireEvent.change(hostInput, { target: { value: 'socks5://alice:s3cret@203.0.113.41:10808' } });

    expect((screen.getByLabelText('代理主机') as HTMLInputElement).value).toBe('203.0.113.41');
    expect((screen.getByLabelText('代理端口') as HTMLInputElement).value).toBe('10808');
    expect((screen.getByLabelText('代理用户名') as HTMLInputElement).value).toBe('alice');
    expect((screen.getByLabelText('代理密码') as HTMLInputElement).value).toBe('s3cret');
    expect(screen.getByRole('radio', { name: 'SOCKS5' }).getAttribute('aria-checked')).toBe('true');

    fireEvent.change(screen.getByLabelText('代理主机'), { target: { value: 'https://u2:p2@198.51.100.20:8443' } });
    expect(screen.getByRole('radio', { name: 'HTTPS' }).getAttribute('aria-checked')).toBe('true');
    expect((screen.getByLabelText('代理端口') as HTMLInputElement).value).toBe('8443');
  });

  it('自定义窗口尺寸校验范围，合法预设可直接保存', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);

    fireEvent.click(screen.getByRole('button', { name: /自定义宽高/ }));
    fireEvent.change(screen.getByLabelText('自定义宽度'), { target: { value: '500' } });
    fireEvent.change(screen.getByLabelText('自定义高度'), { target: { value: '900' } });
    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('800–3840');
    expect(mockedApi.createWindow).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText('自定义宽度'), { target: { value: '1728' } });
    fireEvent.change(screen.getByLabelText('自定义高度'), { target: { value: '1117' } });
    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));
    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    expect(mockedApi.createWindow.mock.calls[0][0]).toMatchObject({ windowWidth: 1728, windowHeight: 1117 });

    fireEvent.click(screen.getByRole('button', { name: /1440 × 900/ }));
  });

  it('测试连通：新建走临时代理并在 finally 删除，显示真实延迟与城市', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);
    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));
    fireEvent.change(screen.getByLabelText('代理主机'), { target: { value: '203.0.113.50' } });
    fireEvent.change(screen.getByLabelText('代理端口'), { target: { value: '1080' } });

    fireEvent.click(screen.getByRole('button', { name: '测试连通' }));
    await waitFor(() => expect(mockedApi.deleteProxy).toHaveBeenCalledWith('p-new'));
    expect(mockedApi.createProxy).toHaveBeenCalledTimes(1);
    expect(mockedApi.checkProxy).toHaveBeenCalledWith('p-new');
    expect(screen.getByText(/86ms · Tokyo/)).toBeInTheDocument();
  });

  it('测试连通：编辑态代理未改且已有 proxyId 时直接检测已有代理', async () => {
    const editing: WindowModel = {
      id: 'w1', name: '已有窗口', status: 'stopped', proxyId: 'px-9',
      proxy: { id: 'px-9', protocol: 'socks5', host: '203.0.113.88', port: 1080, username: 'bob' }
    };
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    expect((screen.getByLabelText('代理密码') as HTMLInputElement).value).toBe('');

    fireEvent.click(screen.getByRole('button', { name: '测试连通' }));
    await waitFor(() => expect(mockedApi.checkProxy).toHaveBeenCalledWith('px-9'));
    expect(mockedApi.createProxy).not.toHaveBeenCalled();
    expect(mockedApi.deleteProxy).not.toHaveBeenCalled();
  });

  it('编辑保存完整保留原 seed 与未展示字段，密码留空时不覆盖密码', async () => {
    const editing = {
      id: 'w-edit', name: '原窗口', remark: '旧备注', status: 'stopped', seed: 654321,
      proxyId: 'px-1', osType: 'macos', webGlFirm: 'Apple Inc.', languageView: 'ja-JP',
      timezone: 'Asia/Tokyo', autoTimezoneFromProxy: true,
      proxy: { id: 'px-1', protocol: 'socks5', host: '203.0.113.88', port: 1080, username: 'bob' }
    } as unknown as WindowModel;
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);

    fireEvent.change(screen.getByLabelText('窗口名称'), { target: { value: '改名后' } });
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));

    const [id, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(id).toBe('w-edit');
    expect(body.seed).toBe(654321);
    expect(body.name).toBe('改名后');
    expect(body.osType).toBe('macos');
    expect(body.webGlFirm).toBe('Apple Inc.');
    expect(body.proxyId).toBe('px-1');
    expect(mockedApi.createProxy).not.toHaveBeenCalled();
    expect(mockedApi.updateProxy).not.toHaveBeenCalled();
  });

  it('编辑从代理改为直连时置 proxyId 为空', async () => {
    const editing = {
      id: 'w-edit', name: '代理窗口', status: 'stopped', seed: 123456, proxyId: 'px-1',
      proxy: { id: 'px-1', protocol: 'http', host: '203.0.113.88', port: 8080 }
    } as unknown as WindowModel;
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    fireEvent.click(screen.getByRole('radio', { name: '直连' }));
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalled());
    expect(mockedApi.updateWindow.mock.calls[0][1]).toMatchObject({ proxyId: '', seed: 123456 });
  });
});

describe('WindowFormModal 跟随出口保存', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.createProxy.mockResolvedValue({ id: 'p-new' });
    mockedApi.updateWindow.mockResolvedValue({ id: 'w-edit' });
  });

  it('开启跟随出口时提交空 timezone/languageView 与 manual=false，解锁旧手工锁', async () => {
    const editing = {
      id: 'w-edit', name: '原窗口', status: 'stopped', seed: 123,
      proxyId: 'px-1', timezone: 'Asia/Seoul', timezoneManual: true, languageView: 'ko-KR', languageManual: true,
      autoTimezoneFromProxy: true,
      proxy: { id: 'px-1', protocol: 'socks5', host: '127.0.0.1', port: 7897 }
    } as unknown as WindowModel;
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);

    fireEvent.click(screen.getByRole('button', { name: /高级选项/ }));
    fireEvent.click(screen.getByRole('switch', { name: '时区与语言自动跟随出口 IP' }));
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const [, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(body.timezone).toBe('');
    expect(body.languageView).toBe('');
    expect(body.timezoneManual).toBe(false);
    expect(body.languageManual).toBe(false);
    expect(body.autoTimezoneFromProxy).toBe(true);
  });
});
