import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { WindowFormModal } from '../WindowFormModal';
import { message } from '../ui/message';
import { api } from '../../lib/api';
import type { WindowModel } from '../../lib/types';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn(), loading: vi.fn(), dismiss: vi.fn() }),
  messageError: (action: string, reason: unknown) => `${action}：${String(reason)}`
}));

vi.mock('../../lib/api', () => ({
  api: {
    createProxy: vi.fn(),
    updateProxy: vi.fn(),
    deleteProxy: vi.fn(),
    checkProxy: vi.fn(),
    createWindow: vi.fn(),
    updateWindow: vi.fn(),
    createTemplate: vi.fn(),
    listTemplates: vi.fn(),
    getSettings: vi.fn(),
    saveSettings: vi.fn()
  },
  state: { mockMode: 'off', degraded: false },
  initHostConnection: vi.fn().mockResolvedValue(false)
}));

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;

function openKernelOptions() {
  fireEvent.click(screen.getByRole('button', { name: /高级选项/ }));
  fireEvent.click(screen.getByRole('button', { name: '内核能力' }));
}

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
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: false });
  });

  it('关闭弹窗时立即收回高级选项，不依赖下次打开重置', () => {
    const onClose = vi.fn();
    const view = wrap(<WindowFormModal open onClose={onClose} />);
    fireEvent.click(screen.getByRole('button', { name: /高级选项/ }));
    expect(screen.getByRole('button', { name: /高级选项/ }).getAttribute('aria-expanded')).toBe('true');

    fireEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: /高级选项/ }).getAttribute('aria-expanded')).toBe('false');

    view.rerender(
      <QueryClientProvider client={new QueryClient()}>
        <WindowFormModal open={false} onClose={onClose} />
      </QueryClientProvider>
    );
    view.rerender(
      <QueryClientProvider client={new QueryClient()}>
        <WindowFormModal open onClose={onClose} />
      </QueryClientProvider>
    );
    expect(screen.getByRole('button', { name: /高级选项/ }).getAttribute('aria-expanded')).toBe('false');
  });

  it('不渲染任何 Seed 控件，默认折叠高级选项，留空名称自动编号并提交真实字段', async () => {
    const onClose = vi.fn();
    wrap(<WindowFormModal open onClose={onClose} nextAutoNumber={7} />);

    expect(screen.getByRole('radio', { name: '跟随全局网络设置' })).toHaveAttribute('aria-checked', 'true');
    expect(screen.queryByRole('radio', { name: /直连|系统代理/ })).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/seed/i)).toBeNull();
    expect(document.body.textContent?.toLowerCase()).not.toContain('seed');

    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));
    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    const body = mockedApi.createWindow.mock.calls[0][0] as Record<string, unknown>;
    expect(body.name).toBe('窗口 7');
    expect(body.seed).toBeGreaterThanOrEqual(10000);
    expect(body.seed).toBeLessThan(910000);
    expect(body.coreType).toBe('chrome');
    expect(body.hostGpu).toBe(false);
    expect(body.hideMediaDevices).toBe(false);
    expect(body.fingerprintNoise).toBe(true);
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

  it('粘贴无认证的主机端口时清空旧凭据，创建代理不携带旧密码', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);
    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));
    const host = screen.getByLabelText('代理主机');
    fireEvent.change(host, { target: { value: 'a.example:1080:alice:secret' } });
    expect(screen.getByLabelText('代理密码')).toHaveValue('secret');
    fireEvent.change(host, { target: { value: 'b.example:1080' } });
    expect(screen.getByLabelText('代理用户名')).toHaveValue('');
    expect(screen.getByLabelText('代理密码')).toHaveValue('');
    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));
    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    const payload = mockedApi.createWindow.mock.calls[0][0].newProxy;
    expect(payload).toMatchObject({ host: 'b.example', username: '' });
    expect(payload).not.toHaveProperty('password');
  });

  it.each(['窗口无效', '请求超时'])('新建窗口失败（%s）时代理随窗口一起提交，不单独创建或删除', async (reason) => {
    mockedApi.createWindow.mockRejectedValueOnce(new Error(reason));
    const onClose = vi.fn();
    wrap(<WindowFormModal open onClose={onClose} />);
    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));
    fireEvent.change(screen.getByLabelText('代理主机'), { target: { value: 'a.example:1080' } });
    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));
    await waitFor(() => expect(message.error).toHaveBeenCalledWith(expect.stringContaining(reason)));
    const body = mockedApi.createWindow.mock.calls[0][0];
    expect(body.newProxy).toMatchObject({ host: 'a.example', port: 1080 });
    expect(body).not.toHaveProperty('proxyId');
    expect(mockedApi.createProxy).not.toHaveBeenCalled();
    expect(mockedApi.deleteProxy).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('两层折叠默认隐藏内核能力，确认开启后才提交', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);
    expect(screen.queryByRole('button', { name: '内核能力' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /高级选项/ }));
    expect(screen.queryByRole('checkbox', { name: '本机硬件模式' })).not.toBeInTheDocument();
    expect(screen.queryByRole('checkbox', { name: '使用宿主 GPU' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '内核能力' }));

    for (const title of ['使用宿主 GPU', '本机硬件模式']) {
      const checkbox = screen.getByRole('checkbox', { name: title });
      expect(checkbox).not.toBeChecked();
      fireEvent.click(checkbox);
      const cancelDialog = await screen.findByRole('dialog', { name: `确认开启「${title}」？` });
      expect(checkbox).not.toBeChecked();
      fireEvent.click(within(cancelDialog).getByRole('button', { name: '取消' }));
      expect(checkbox).not.toBeChecked();

      fireEvent.click(checkbox);
      const confirmDialog = await screen.findByRole('dialog', { name: `确认开启「${title}」？` });
      fireEvent.click(within(confirmDialog).getByRole('button', { name: '确定' }));
      expect(checkbox).toBeChecked();
    }
    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));

    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledWith(expect.objectContaining({
      hostGpu: true, hideMediaDevices: true, fingerprintNoise: false, screenPreset: null
    })));
  });

  it('编辑时显示现有设置，启用本机硬件模式会清除冲突配置', async () => {
    const editing: WindowModel = {
      id: 'w-edit', name: '已有窗口', status: 'stopped', hostGpu: true,
      fingerprintNoise: true, screenPreset: '1920x1080'
    };
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    openKernelOptions();
    const gpu = screen.getByRole('checkbox', { name: '使用宿主 GPU' });
    const media = screen.getByRole('checkbox', { name: '本机硬件模式' });
    await waitFor(() => expect(gpu).not.toBeDisabled());
    expect(gpu).toBeChecked();
    expect(media).not.toBeChecked();
    fireEvent.click(gpu);
    expect(gpu).not.toBeChecked();
    fireEvent.click(media);
    const dialog = await screen.findByRole('dialog', { name: '确认开启「本机硬件模式」？' });
    expect(dialog).toHaveTextContent('关闭指纹噪声并清除屏幕预设');
    fireEvent.click(within(dialog).getByRole('button', { name: '确定' }));
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));

    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledWith('w-edit', expect.objectContaining({
      hostGpu: false, hideMediaDevices: true, fingerprintNoise: false, screenPreset: null
    })));
  });

  it('配置锁定时两个内核能力开关仍可修改，需二次确认且不带动代理', async () => {
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: true });
    const editing: WindowModel = {
      id: 'w-edit', name: '已有窗口', status: 'stopped', hostGpu: true, hideMediaDevices: true
    };
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    openKernelOptions();
    for (const title of ['使用宿主 GPU', '本机硬件模式']) {
      const control = screen.getByRole('checkbox', { name: title });
      expect(control).not.toBeDisabled();
      expect(control).toBeChecked();
      // 关闭不弹二次确认
      fireEvent.click(control);
      expect(control).not.toBeChecked();
      // 再开启走二次确认
      fireEvent.click(control);
      const dialog = await screen.findByRole('dialog', { name: `确认开启「${title}」？` });
      fireEvent.click(within(dialog).getByRole('button', { name: '取消' }));
      expect(control).not.toBeChecked();
    }
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    expect(mockedApi.updateWindow.mock.calls[0][1]).toMatchObject({ hostGpu: false, hideMediaDevices: false });
    expect(mockedApi.updateWindow.mock.calls[0][1]).not.toHaveProperty('proxyId');
    expect(mockedApi.updateWindow.mock.calls[0][1]).not.toHaveProperty('allowProxyChange');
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
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: false });
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByRole('button', { name: '测试连通' })).not.toBeDisabled());
    expect((screen.getByLabelText('代理密码') as HTMLInputElement).value).toBe('');

    fireEvent.click(screen.getByRole('button', { name: '测试连通' }));
    await waitFor(() => expect(mockedApi.checkProxy).toHaveBeenCalledWith('px-9'));
    expect(mockedApi.createProxy).not.toHaveBeenCalled();
    expect(mockedApi.deleteProxy).not.toHaveBeenCalled();
  });

  it.each(['协议', '密码'])('只改%s也要测试草稿，不能检测已保存的代理', async (field) => {
    const editing: WindowModel = {
      id: 'w1', name: '已有窗口', status: 'stopped', proxyId: 'px-9',
      proxy: { id: 'px-9', protocol: 'socks5', host: '203.0.113.88', port: 1080, username: 'bob' }
    };
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    const testButton = screen.getByRole('button', { name: '测试连通' });
    await waitFor(() => expect(testButton).not.toBeDisabled());
    if (field === '协议') fireEvent.click(screen.getByRole('radio', { name: 'HTTP' }));
    else fireEvent.change(screen.getByLabelText('代理密码'), { target: { value: 'changed' } });
    fireEvent.click(testButton);
    await waitFor(() => expect(mockedApi.deleteProxy).toHaveBeenCalledWith('p-new'));
    expect(mockedApi.createProxy).toHaveBeenCalledWith(expect.objectContaining(
      field === '协议' ? { protocol: 'http' } : { protocol: 'socks5', password: 'changed' }
    ));
    expect(mockedApi.checkProxy).toHaveBeenCalledWith('p-new');
    expect(mockedApi.checkProxy).not.toHaveBeenCalledWith('px-9');
  });

  it('测试期间修改草稿，旧结果不能覆盖当前状态，仍须清理临时代理', async () => {
    let finish!: (result: unknown) => void;
    mockedApi.checkProxy.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
    wrap(<WindowFormModal open onClose={() => {}} />);
    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));
    fireEvent.change(screen.getByLabelText('代理主机'), { target: { value: '203.0.113.50:1080' } });
    fireEvent.click(screen.getByRole('button', { name: '测试连通' }));
    await waitFor(() => expect(mockedApi.checkProxy).toHaveBeenCalled());
    fireEvent.change(screen.getByLabelText('代理端口'), { target: { value: '1081' } });
    await act(async () => { finish({ status: 'ok', city: 'Tokyo' }); });
    expect(mockedApi.deleteProxy).toHaveBeenCalledWith('p-new');
    expect(screen.queryByText(/Tokyo/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '测试连通' })).not.toBeDisabled();
  });

  it('编辑保存完整保留原 seed 与未展示字段，密码留空时不覆盖密码', async () => {
    const editing = {
      id: 'w-edit', name: '原窗口', remark: '旧备注', status: 'stopped', seed: 654321,
      proxyId: 'px-1', osType: 'macos', webGlFirm: 'Apple Inc.', languageView: 'ja-JP',
      timezone: 'Asia/Tokyo', autoTimezoneFromProxy: true,
      proxy: { id: 'px-1', protocol: 'socks5', host: '203.0.113.88', port: 1080, username: 'bob' }
    } as unknown as WindowModel;
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByRole('radio', { name: '跟随全局网络设置' })).not.toBeDisabled());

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

  it('编辑失败时不回收复用的旧代理', async () => {
    mockedApi.updateWindow.mockRejectedValueOnce(Object.assign(new Error('编辑失败'), { status: 400 }));
    const editing = {
      id: 'w-edit', name: '代理窗口', status: 'stopped', seed: 123456, proxyId: 'px-1',
      proxy: { id: 'px-1', protocol: 'http', host: '203.0.113.88', port: 8080 }
    } as unknown as WindowModel;
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByLabelText('代理主机')).not.toBeDisabled());
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(message.error).toHaveBeenCalledWith(expect.stringContaining('编辑失败')));
    expect(mockedApi.updateWindow).toHaveBeenCalledWith('w-edit', expect.objectContaining({ proxyId: 'px-1' }));
    expect(mockedApi.updateWindow.mock.calls[0][1]).not.toHaveProperty('newProxy');
    expect(mockedApi.deleteProxy).not.toHaveBeenCalled();
  });

  it('编辑从代理改为跟随全局网络设置时置 proxyId 为空', async () => {
    const editing = {
      id: 'w-edit', name: '代理窗口', status: 'stopped', seed: 123456, proxyId: 'px-1',
      proxy: { id: 'px-1', protocol: 'http', host: '203.0.113.88', port: 8080 }
    } as unknown as WindowModel;
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByRole('radio', { name: '跟随全局网络设置' })).not.toBeDisabled());
    fireEvent.click(screen.getByRole('radio', { name: '跟随全局网络设置' }));
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalled());
    expect(mockedApi.updateWindow.mock.calls[0][1]).toMatchObject({ proxyId: '', seed: 123456 });
  });
});

describe('WindowFormModal 跟随出口保存', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: false });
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

describe('WindowFormModal 禁止切换代理与指纹', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: true });
    mockedApi.updateWindow.mockResolvedValue({ id: 'w-edit' });
    mockedApi.createProxy.mockResolvedValue({ id: 'p-new', protocol: 'socks5', host: '203.0.113.9', port: 1080 });
  });

  const editingWin = {
    id: 'w-lock', name: '受保护窗口', status: 'stopped', seed: 8888, proxyId: 'px-old',
    webRtc: 'webRtcProxy',
    proxy: { id: 'px-old', protocol: 'socks5', host: '203.0.113.88', port: 1080 }
  } as unknown as WindowModel;

  it('编辑已有窗口时代理模式、主机、端口、凭据与 WebRTC 均禁用', async () => {
    wrap(<WindowFormModal open editing={editingWin} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByRole('radio', { name: '跟随全局网络设置' })).toBeDisabled());
    expect(screen.getByRole('radio', { name: 'SOCKS5' })).toBeDisabled();
    expect(screen.getByLabelText('代理主机')).toBeDisabled();
    expect(screen.getByLabelText('代理端口')).toBeDisabled();
    expect(screen.getByLabelText('代理用户名')).toBeDisabled();
    expect(screen.getByLabelText('代理密码')).toBeDisabled();

    fireEvent.click(screen.getByRole('radio', { name: '跟随全局网络设置' }));
    expect(screen.getByRole('radio', { name: 'SOCKS5' }).getAttribute('aria-checked')).toBe('true');

    openKernelOptions();
    expect(screen.getByLabelText('WebRTC 策略')).toBeDisabled();
    expect(screen.getByRole('checkbox', { name: '使用宿主 GPU' })).not.toBeDisabled();
    expect(screen.getByRole('checkbox', { name: '本机硬件模式' })).not.toBeDisabled();
  });

  it('配置锁下已开启自动跟随时不能关闭，手动窗口仍可开启和撤销', async () => {
    const name = '时区与语言自动跟随出口 IP';
    for (const enabled of [true, false]) {
      const editing = { ...editingWin, autoTimezoneFromProxy: enabled };
      const view = wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
      fireEvent.click(screen.getByRole('button', { name: /高级选项/ }));
      const toggle = screen.getByRole('switch', { name });
      expect(toggle).toHaveAttribute('aria-checked', String(enabled));
      if (enabled) {
        expect(toggle).toBeDisabled();
        expect(screen.getByText(/关闭自动跟随需先解除/)).toBeInTheDocument();
      } else {
        fireEvent.click(toggle);
        expect(toggle).toHaveAttribute('aria-checked', 'true');
        fireEvent.click(toggle);
        expect(toggle).toHaveAttribute('aria-checked', 'false');
      }
      view.unmount();
    }
  });

  it('锁定下编辑保存不调用 createProxy/updateProxy，且不改代理与指纹字段', async () => {
    wrap(<WindowFormModal open editing={editingWin} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByLabelText('代理主机')).toBeDisabled());
    fireEvent.change(screen.getByLabelText('窗口名称'), { target: { value: '只改名字' } });
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const [id, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(id).toBe('w-lock');
    expect(body.name).toBe('只改名字');
    expect(body.proxyId).toBeUndefined();
    expect(body.seed).toBeUndefined();
    expect(body.webRtc).toBeUndefined();
    expect(mockedApi.createProxy).not.toHaveBeenCalled();
    expect(mockedApi.updateProxy).not.toHaveBeenCalled();
  });

  it('新建窗口仍可配置初始代理（创建后再受锁定保护）', async () => {
    mockedApi.createWindow.mockResolvedValue({ id: 'w-new' });
    wrap(<WindowFormModal open onClose={() => {}} />);
    await waitFor(() => expect(mockedApi.getSettings).toHaveBeenCalled());
    expect(screen.getByRole('radio', { name: 'SOCKS5' })).not.toBeDisabled();
  });
});

describe('WindowFormModal 单窗口代理临时解锁', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: true });
    mockedApi.saveSettings.mockResolvedValue({ lockProxyFingerprint: true });
    mockedApi.updateWindow.mockResolvedValue({ id: 'w-lock' });
    mockedApi.createProxy.mockResolvedValue({ id: 'p-new', protocol: 'http', host: '198.51.100.7', port: 8080 });
  });

  const editingWin = {
    id: 'w-lock', name: '受保护窗口', status: 'stopped', seed: 8888, proxyId: '',
    webRtc: 'webRtcProxy',
    proxy: null
  } as unknown as WindowModel;

  it.each([true, false])('全局锁为 %s 时单独修改密码只为本窗口新建绑定', async (locked) => {
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: locked });
    const editing: WindowModel = {
      ...editingWin, proxyId: 'shared',
      proxy: { id: 'shared', protocol: 'http', host: '198.51.100.7', port: 8080, username: 'bob', hasPassword: true }
    };
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    if (locked) {
      fireEvent.click(screen.getByRole('button', { name: '解锁本窗口代理' }));
      fireEvent.click(await screen.findByRole('button', { name: '确定' }));
    }
    const password = screen.getByLabelText('代理密码');
    await waitFor(() => expect(password).not.toBeDisabled());
    expect(password).toHaveAttribute('placeholder', '留空保留原密码');
    fireEvent.change(password, { target: { value: 'changed' } });
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledWith('w-lock', expect.objectContaining({
      newProxy: expect.objectContaining({ username: 'bob', password: 'changed' })
    })));
    expect(mockedApi.updateWindow.mock.calls[0][1]).not.toHaveProperty('proxyId');
    expect(mockedApi.createProxy).not.toHaveBeenCalled();
    expect(mockedApi.updateProxy).not.toHaveBeenCalled();
    if (locked) expect(mockedApi.updateWindow.mock.calls[0][1].allowProxyChange).toBe(true);
  });

  it('更换端口提示不继承密码，留空时不会发送原凭据', async () => {
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: false });
    const editing: WindowModel = {
      ...editingWin, proxyId: 'shared',
      proxy: { id: 'shared', protocol: 'http', host: '198.51.100.7', port: 8080, username: 'bob', hasPassword: true }
    };
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);
    const port = screen.getByLabelText('代理端口');
    await waitFor(() => expect(port).not.toBeDisabled());
    fireEvent.change(port, { target: { value: '8081' } });
    expect(screen.queryByPlaceholderText('留空保留原密码')).not.toBeInTheDocument();
    expect(screen.getByText(/原密码不会沿用/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalled());
    expect(mockedApi.updateWindow.mock.calls[0][1].newProxy).not.toHaveProperty('password');
  });

  it('解锁本窗口代理不改全局锁定、不解锁 WebRTC，保存只放行本窗口代理', async () => {
    wrap(<WindowFormModal open editing={editingWin} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByRole('radio', { name: '跟随全局网络设置' })).toBeDisabled());

    fireEvent.click(screen.getByRole('button', { name: '解锁本窗口代理' }));
    const dialog = await screen.findByRole('dialog', { name: '临时解除当前窗口的代理锁定？' });
    expect(dialog).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '确定' }));

    await waitFor(() => expect(screen.getByRole('radio', { name: 'HTTP' })).not.toBeDisabled());
    expect(mockedApi.saveSettings).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('radio', { name: 'HTTP' }));
    fireEvent.change(screen.getByLabelText('代理主机'), { target: { value: '198.51.100.7' } });
    fireEvent.change(screen.getByLabelText('代理端口'), { target: { value: '8080' } });

    fireEvent.click(screen.getByRole('button', { name: /高级选项/ }));
    expect(screen.getByLabelText('WebRTC 策略')).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const [, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(body.allowProxyChange).toBe(true);
    expect(body).not.toHaveProperty('proxyId');
    expect(body.newProxy).toMatchObject({ protocol: 'http', host: '198.51.100.7', port: 8080 });
    expect(body.webRtc).toBeUndefined();
    expect(body.seed).toBeUndefined();
    expect(body.hostGpu).toBe(false);
    expect(body.hideMediaDevices).toBe(false);
  });
});

describe('WindowFormModal 指纹噪声开关', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: true });
    mockedApi.updateWindow.mockResolvedValue({ id: 'w-edit' });
    mockedApi.createWindow.mockResolvedValue({ id: 'w-new' });
    mockedApi.createProxy.mockResolvedValue({ id: 'p-new' });
    mockedApi.deleteProxy.mockResolvedValue({ ok: true });
  });

  it('锁定模式下老窗口开启指纹噪声需二次确认，提交 fingerprintNoise 与 allowFingerprintNoiseChange 且不动代理与 seed', async () => {
    const legacy: WindowModel = {
      id: 'w-legacy', name: '老窗口', status: 'stopped', seed: 424242, proxyId: 'px-1',
      coreType: 'chrome', fingerprintNoise: false, hideMediaDevices: false,
      proxy: { id: 'px-1', protocol: 'socks5', host: '203.0.113.88', port: 1080 }
    };
    wrap(<WindowFormModal open editing={legacy} onClose={() => {}} />);
    openKernelOptions();
    const checkbox = screen.getByRole('checkbox', { name: '指纹噪声' });
    expect(checkbox).not.toBeDisabled();
    expect(checkbox).not.toBeChecked();

    fireEvent.click(checkbox);
    const firstDialog = await screen.findByRole('dialog', { name: '确认开启「指纹噪声」？' });
    expect(checkbox).not.toBeChecked();
    fireEvent.click(within(firstDialog).getByRole('button', { name: '取消' }));
    expect(checkbox).not.toBeChecked();

    fireEvent.click(checkbox);
    const confirmDialog = await screen.findByRole('dialog', { name: '确认开启「指纹噪声」？' });
    fireEvent.click(within(confirmDialog).getByRole('button', { name: '确定' }));
    expect(checkbox).toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const [id, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(id).toBe('w-legacy');
    expect(body.fingerprintNoise).toBe(true);
    expect(body.allowFingerprintNoiseChange).toBe(true);
    expect(body.seed).toBeUndefined();
    expect(body.proxyId).toBeUndefined();
    expect(body.newProxy).toBeUndefined();
    expect(body.allowProxyChange).toBeUndefined();
    expect(mockedApi.createProxy).not.toHaveBeenCalled();
  });

  it('锁定模式下关闭已开启的指纹噪声需二次确认后提交 false', async () => {
    const win: WindowModel = {
      id: 'w-noise', name: '已开噪声窗口', status: 'stopped', seed: 777, proxyId: 'px-1',
      coreType: 'chrome', fingerprintNoise: true
    };
    wrap(<WindowFormModal open editing={win} onClose={() => {}} />);
    openKernelOptions();
    const checkbox = screen.getByRole('checkbox', { name: '指纹噪声' });
    expect(checkbox).toBeChecked();

    fireEvent.click(checkbox);
    const firstDialog = await screen.findByRole('dialog', { name: '确认关闭「指纹噪声」？' });
    expect(checkbox).toBeChecked();
    fireEvent.click(within(firstDialog).getByRole('button', { name: '取消' }));
    expect(checkbox).toBeChecked();

    fireEvent.click(checkbox);
    const confirmDialog = await screen.findByRole('dialog', { name: '确认关闭「指纹噪声」？' });
    fireEvent.click(within(confirmDialog).getByRole('button', { name: '确定' }));
    expect(checkbox).not.toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const [, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(body.fingerprintNoise).toBe(false);
    expect(body.allowFingerprintNoiseChange).toBe(true);
  });

  it('未修改指纹噪声时保存不附带 fingerprintNoise 或 allowFingerprintNoiseChange', async () => {
    const win: WindowModel = {
      id: 'w-keep', name: '保持原样', status: 'stopped', seed: 888,
      fingerprintNoise: false, hideMediaDevices: false
    };
    wrap(<WindowFormModal open editing={win} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByRole('radio', { name: '跟随全局网络设置' })).toBeDisabled());
    openKernelOptions();
    expect(screen.getByRole('checkbox', { name: '指纹噪声' })).not.toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const [, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(body).not.toHaveProperty('fingerprintNoise');
    expect(body).not.toHaveProperty('allowFingerprintNoiseChange');
  });

  it('非锁定模式下修改指纹噪声同样附带 allowFingerprintNoiseChange', async () => {
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: false });
    const win: WindowModel = {
      id: 'w-unlocked', name: '非锁定窗口', status: 'stopped', seed: 999,
      fingerprintNoise: false, hideMediaDevices: false
    };
    wrap(<WindowFormModal open editing={win} onClose={() => {}} />);
    await waitFor(() => expect(screen.getByRole('radio', { name: '跟随全局网络设置' })).not.toBeDisabled());
    openKernelOptions();
    fireEvent.click(screen.getByRole('checkbox', { name: '指纹噪声' }));
    const dialog = await screen.findByRole('dialog', { name: '确认开启「指纹噪声」？' });
    fireEvent.click(within(dialog).getByRole('button', { name: '确定' }));
    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const [, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(body.fingerprintNoise).toBe(true);
    expect(body.allowFingerprintNoiseChange).toBe(true);
    expect(body.seed).toBe(999);
  });

  it('存在 allowedLocalFonts 或启用本机硬件模式时指纹噪声禁用且未勾选', async () => {
    const winFonts: WindowModel = {
      id: 'w-fonts', name: '字体白名单窗口', status: 'stopped',
      fingerprintNoise: true, allowedLocalFonts: ['Arial']
    };
    const view = wrap(<WindowFormModal open editing={winFonts} onClose={() => {}} />);
    openKernelOptions();
    const fontNoise = screen.getByRole('checkbox', { name: '指纹噪声' });
    expect(fontNoise).toBeDisabled();
    expect(fontNoise).not.toBeChecked();
    expect(screen.getByText('已启用本机硬件模式或本地字体白名单，无法同时开启指纹噪声。')).toBeInTheDocument();

    view.unmount();
    const winMedia: WindowModel = {
      id: 'w-media', name: '普通窗口', status: 'stopped',
      fingerprintNoise: true, hideMediaDevices: false
    };
    wrap(<WindowFormModal open editing={winMedia} onClose={() => {}} />);
    openKernelOptions();
    const noiseBefore = screen.getByRole('checkbox', { name: '指纹噪声' });
    expect(noiseBefore).toBeChecked();
    expect(noiseBefore).not.toBeDisabled();

    fireEvent.click(screen.getByRole('checkbox', { name: '本机硬件模式' }));
    const dialog = await screen.findByRole('dialog', { name: '确认开启「本机硬件模式」？' });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: '确定' }));
    });

    const noiseAfter = screen.getByRole('checkbox', { name: '指纹噪声' });
    expect(noiseAfter).toBeDisabled();
    expect(noiseAfter).not.toBeChecked();
  });

  it('原本已开噪声的窗口误勾再取消本机硬件模式时恢复指纹噪声为 true', async () => {
    const win: WindowModel = {
      id: 'w-restore', name: '原已开噪声', status: 'stopped',
      fingerprintNoise: true, hideMediaDevices: false
    };
    wrap(<WindowFormModal open editing={win} onClose={() => {}} />);
    openKernelOptions();
    expect(screen.getByRole('checkbox', { name: '指纹噪声' })).toBeChecked();

    fireEvent.click(screen.getByRole('checkbox', { name: '本机硬件模式' }));
    const dialog = await screen.findByRole('dialog', { name: '确认开启「本机硬件模式」？' });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: '确定' }));
    });
    expect(screen.getByRole('checkbox', { name: '指纹噪声' })).not.toBeChecked();

    fireEvent.click(screen.getByRole('checkbox', { name: '本机硬件模式' }));
    expect(screen.getByRole('checkbox', { name: '指纹噪声' })).toBeChecked();
  });

  it('原本本机硬件模式且未开噪声的老窗口取消本机硬件模式仍保持噪声关闭', async () => {
    const win: WindowModel = {
      id: 'w-keep-off', name: '原硬件模式', status: 'stopped',
      fingerprintNoise: false, hideMediaDevices: true
    };
    wrap(<WindowFormModal open editing={win} onClose={() => {}} />);
    openKernelOptions();
    expect(screen.getByRole('checkbox', { name: '指纹噪声' })).toBeDisabled();
    expect(screen.getByRole('checkbox', { name: '指纹噪声' })).not.toBeChecked();

    fireEvent.click(screen.getByRole('checkbox', { name: '本机硬件模式' }));
    const noise = screen.getByRole('checkbox', { name: '指纹噪声' });
    expect(noise).not.toBeDisabled();
    expect(noise).not.toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const [, body] = mockedApi.updateWindow.mock.calls[0] as [string, Record<string, unknown>];
    expect(body.fingerprintNoise).not.toBe(true);
    expect(body).not.toHaveProperty('allowFingerprintNoiseChange');
  });

  it('新建窗口默认勾选指纹噪声，取消勾选经确认后创建提交 fingerprintNoise: false', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);
    openKernelOptions();
    const checkbox = screen.getByRole('checkbox', { name: '指纹噪声' });
    expect(checkbox).toBeChecked();
    expect(checkbox).not.toBeDisabled();

    fireEvent.click(checkbox);
    const dialog = await screen.findByRole('dialog', { name: '确认关闭「指纹噪声」？' });
    fireEvent.click(within(dialog).getByRole('button', { name: '确定' }));
    expect(checkbox).not.toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));
    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    const body = mockedApi.createWindow.mock.calls[0][0] as Record<string, unknown>;
    expect(body.fingerprintNoise).toBe(false);
    expect(body.hideMediaDevices).toBe(false);
  });
});

describe('WindowFormModal 模板套用与保存', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: false });
    mockedApi.createWindow.mockResolvedValue({ id: 'w-new' });
    mockedApi.listTemplates.mockResolvedValue({
      items: [
        {
          id: 'tpl_ja', name: '日本高配模板', osType: 'macos', screenPreset: '2560x1440',
          windowWidth: 1440, windowHeight: 900, deviceCpu: 12, deviceMemory: 8,
          webRtc: 'webRtcDisabled', fingerprintNoise: false, startupUrl: 'https://example.com',
          timezone: 'Asia/Tokyo', languageView: 'ja-JP'
        }
      ],
      total: 1
    });
    mockedApi.createTemplate.mockResolvedValue({ id: 'tpl_saved', name: '已存模板' });
  });

  it('新建模式显示「套用模板」下拉，填充环境字段但保留已选代理与全新 Seed', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);
    const select = await screen.findByLabelText('套用模板');
    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));
    fireEvent.change(screen.getByLabelText('代理主机'), { target: { value: '198.51.100.8' } });
    fireEvent.change(screen.getByLabelText('代理端口'), { target: { value: '1080' } });

    fireEvent.change(select, { target: { value: 'tpl_ja' } });
    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));

    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    const body = mockedApi.createWindow.mock.calls[0][0] as Record<string, unknown>;
    expect(body.templateId).toBe('tpl_ja');
    expect(body.deviceCpu).toBe(12);
    expect(body.screenPreset).toBe('2560x1440');
    expect(body.webRtc).toBe('webRtcDisabled');
    expect(body.fingerprintNoise).toBe(false);
    expect(body.windowWidth).toBe(1440);
    expect(body.osType).toBe('macos');
    expect(body.timezone).toBe('Asia/Tokyo');
    expect(body.autoTimezoneFromProxy).toBe(false);
    expect(typeof body.seed).toBe('number');
    expect(body.seed).not.toBe(123);
    expect(body.newProxy).toMatchObject({ host: '198.51.100.8', port: 1080 });
  });

  it('编辑模式「存为模板」调 createTemplate 并 toast 提示', async () => {
    const editing = { id: 'w-edit', name: '我的窗口', status: 'stopped', osType: 'windows' } as WindowModel;
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);

    const saveBtn = await screen.findByRole('button', { name: '存为模板' });
    fireEvent.click(saveBtn);
    fireEvent.change(screen.getByLabelText('新模板名称'), { target: { value: '常用模板' } });
    fireEvent.change(screen.getByLabelText('新模板描述'), { target: { value: '日常通用' } });
    fireEvent.click(screen.getByRole('button', { name: '保存模板' }));

    await waitFor(() => expect(mockedApi.createTemplate).toHaveBeenCalledWith({
      fromWindowId: 'w-edit', name: '常用模板', description: '日常通用'
    }));
    await waitFor(() => expect(message.success).toHaveBeenCalledWith('已保存模板'));
    expect(mockedApi.updateWindow).not.toHaveBeenCalled();
  });
});

describe('WindowFormModal 无障碍表单校验与状态播报', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: false });
    mockedApi.createProxy.mockResolvedValue({ id: 'p-a11y', protocol: 'socks5', host: '203.0.113.9', port: 1080 });
    mockedApi.checkProxy.mockResolvedValue({ id: 'p-a11y', status: 'ok', lastCheckOk: true, latencyMs: 86, city: 'Tokyo' });
    mockedApi.deleteProxy.mockResolvedValue({ ok: true });
    mockedApi.listTemplates.mockResolvedValue({ items: [], total: 0 });
  });

  it('代理主机为空或端口越界时展示明确错误文案、绑定 aria-invalid/aria-describedby 并聚焦首个错误框', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);
    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));

    const hostInput = screen.getByLabelText('代理主机');
    const portInput = screen.getByLabelText('代理端口');

    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));
    const hostAlert = await screen.findByRole('alert');
    expect(hostAlert).toHaveTextContent('请填写代理主机地址');
    expect(hostInput).toHaveAttribute('aria-invalid', 'true');
    expect(portInput).toHaveAttribute('aria-invalid', 'true');
    expect(hostInput).toHaveAttribute('aria-describedby', hostAlert.id);
    expect(portInput).toHaveAttribute('aria-describedby', hostAlert.id);
    expect(document.activeElement).toBe(hostInput);

    fireEvent.change(hostInput, { target: { value: '203.0.113.9' } });
    fireEvent.change(portInput, { target: { value: '70000' } });
    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));

    const portAlert = await screen.findByRole('alert');
    expect(portAlert).toHaveTextContent('代理端口必须为 1–65535 之间的整数');
    expect(portInput).toHaveAttribute('aria-invalid', 'true');
    expect(portInput).toHaveAttribute('aria-describedby', portAlert.id);
    expect(document.activeElement).toBe(portInput);
  });

  it('自定义窗口尺寸越界时为宽高输入框绑定 aria-invalid/aria-describedby，代理连通测试结果通过 LiveStatus 播报', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);
    fireEvent.click(screen.getByRole('button', { name: /自定义宽高/ }));
    const wInput = screen.getByLabelText('自定义宽度');
    const hInput = screen.getByLabelText('自定义高度');
    fireEvent.change(wInput, { target: { value: '500' } });
    fireEvent.click(screen.getByRole('button', { name: '创建窗口' }));

    const sizeAlert = await screen.findByRole('alert');
    expect(sizeAlert).toHaveTextContent('800–3840');
    expect(wInput).toHaveAttribute('aria-invalid', 'true');
    expect(hInput).toHaveAttribute('aria-invalid', 'true');
    expect(wInput).toHaveAttribute('aria-describedby', sizeAlert.id);
    expect(hInput).toHaveAttribute('aria-describedby', sizeAlert.id);
    expect(document.activeElement).toBe(wInput);

    fireEvent.change(wInput, { target: { value: '1280' } });
    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));
    fireEvent.change(screen.getByLabelText('代理主机'), { target: { value: '203.0.113.9' } });
    fireEvent.change(screen.getByLabelText('代理端口'), { target: { value: '1080' } });
    fireEvent.click(screen.getByRole('button', { name: '测试连通' }));

    await waitFor(() => {
      const status = screen.getByRole('status');
      expect(status).toHaveAttribute('aria-live', 'polite');
      expect(status.textContent).toContain('86ms');
    });
  });

  it('代理模式 radiogroup 支持 roving tabIndex 与方向键循环切换，锁定时禁用键盘和点击切换', async () => {
    wrap(<WindowFormModal open onClose={() => {}} />);

    const direct = screen.getByRole('radio', { name: '跟随全局网络设置' });
    const socks5 = screen.getByRole('radio', { name: 'SOCKS5' });
    const http = screen.getByRole('radio', { name: 'HTTP' });
    const https = screen.getByRole('radio', { name: 'HTTPS' });

    expect(direct).toHaveAttribute('aria-checked', 'true');
    expect(direct).toHaveAttribute('tabindex', '0');
    expect(socks5).toHaveAttribute('tabindex', '-1');
    expect(http).toHaveAttribute('tabindex', '-1');
    expect(https).toHaveAttribute('tabindex', '-1');

    direct.focus();
    fireEvent.keyDown(direct, { key: 'ArrowRight' });
    expect(socks5).toHaveAttribute('aria-checked', 'true');
    expect(socks5).toHaveAttribute('tabindex', '0');
    expect(direct).toHaveAttribute('tabindex', '-1');
    expect(document.activeElement).toBe(socks5);

    fireEvent.keyDown(socks5, { key: 'ArrowRight' });
    expect(http).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(http);

    fireEvent.keyDown(http, { key: 'ArrowRight' });
    expect(https).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(https);

    // Wrap-around from HTTPS to 跟随全局网络设置
    fireEvent.keyDown(https, { key: 'ArrowRight' });
    expect(direct).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(direct);

    // Wrap-around backward from 跟随全局网络设置 to HTTPS
    fireEvent.keyDown(direct, { key: 'ArrowLeft' });
    expect(https).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(https);

    // Locked proxy state disables all radio options and blocks arrow/click changes
    cleanup();
    mockedApi.getSettings.mockResolvedValue({ lockProxyFingerprint: true });
    const editing: WindowModel = {
      id: 'w-locked',
      name: '锁定窗口',
      status: 'stopped',
      proxyId: 'p-locked',
      proxy: { id: 'p-locked', protocol: 'socks5', host: '203.0.113.10', port: 1080 }
    };
    wrap(<WindowFormModal open editing={editing} onClose={() => {}} />);

    const lockedSocks5 = screen.getByRole('radio', { name: 'SOCKS5' });
    const lockedHttp = screen.getByRole('radio', { name: 'HTTP' });
    await waitFor(() => expect(lockedSocks5).toBeDisabled());
    expect(lockedHttp).toBeDisabled();
    expect(lockedSocks5).toHaveAttribute('tabindex', '-1');
    expect(lockedHttp).toHaveAttribute('tabindex', '-1');

    fireEvent.keyDown(lockedSocks5, { key: 'ArrowRight' });
    fireEvent.click(lockedHttp);
    expect(lockedSocks5).toHaveAttribute('aria-checked', 'true');
    expect(lockedHttp).toHaveAttribute('aria-checked', 'false');
  });
});
