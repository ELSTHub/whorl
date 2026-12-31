import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { SettingsView, GITHUB_RELEASES_URL } from '../SettingsView';
import { api } from '../../lib/api';
import * as host from '../../lib/host';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn(), loading: vi.fn(), dismiss: vi.fn() }),
  messageError: (action: string, reason: unknown) => `${action}：${String(reason)}`
}));

vi.mock('../../lib/api', () => ({
  api: {
    listWindows: vi.fn(),
    kernelVersions: vi.fn(),
    getSettings: vi.fn(),
    saveSettings: vi.fn(),
    kernelDownload: vi.fn(),
    kernelDownloadStatus: vi.fn(),
    kernelDownloadCancel: vi.fn(),
    kernelIntegrity: vi.fn(),
    removeKernel: vi.fn(),
    stopAllWindows: vi.fn(),
    getApiKey: vi.fn(),
    resetApiKey: vi.fn()
  },
  initHostConnection: vi.fn().mockResolvedValue(false),
  subscribeApiState: vi.fn(() => () => {}),
  state: { mockMode: 'off', degraded: false, apiKey: 'test-api-key' }
}));

vi.mock('../../lib/host', () => ({
  getHostVersions: vi.fn(),
  getUiConfig: vi.fn(),
  setUiConfig: vi.fn(),
  getBackendInfo: vi.fn(),
  restartBackend: vi.fn(),
  refreshBackendApiKey: vi.fn(),
  shellKind: vi.fn(() => 'tauri'),
  checkUpdate: vi.fn(),
  installUpdate: vi.fn(),
  onUpdateAvailable: vi.fn(() => () => {}),
  onUpdateProgress: vi.fn(() => () => {}),
  openDataDir: vi.fn().mockResolvedValue(true),
  openExternalUrl: vi.fn().mockResolvedValue(true)
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;
const mockedHost = host as unknown as Record<string, ReturnType<typeof vi.fn>>;

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

describe('SettingsView 真实接线', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.listWindows.mockResolvedValue([]);
    mockedApi.kernelVersions.mockResolvedValue([
      { id: 'k159', version: '159.0.8154.113', coreType: 'chrome', status: 'installed', installed: true, path: '/opt/whorl/chrome', sizeBytes: 180000000 }
    ]);
    mockedApi.getSettings.mockResolvedValue({ headless: false });
    mockedApi.saveSettings.mockResolvedValue({ headless: true });
    mockedApi.stopAllWindows.mockResolvedValue({ ok: true });
    mockedHost.getUiConfig.mockResolvedValue({ minimizeToTray: true, autoUpdate: true, updaterProxy: null, localApiEnabled: false, localApiPort: 52800 });
    mockedHost.setUiConfig.mockResolvedValue({ ok: true });
    mockedHost.getBackendInfo.mockResolvedValue({
      baseUrl: 'whorl-api://localhost', apiKey: 'test-api-key', port: 0, running: true, error: '',
      localApiActive: false, localApiAddr: undefined, localApiFromEnv: false
    });
    mockedApi.getApiKey.mockResolvedValue({ value: 'test-api-key', createdAt: '', lastUsedAt: null });
    mockedHost.openExternalUrl.mockResolvedValue(true);
  });

  it('按内核、常规偏好、Local API 与 MCP、软件更新、关于顺序渲染 5 张卡片且不包含任何 Demo 调试按钮', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261225.abc1234', dev: false, shell: 'tauri' });
    const { container } = wrap(<SettingsView onBack={() => {}} />);
    await screen.findByText('v0.1.0');
    const cards = container.querySelectorAll('section.v01-card');
    expect(cards.length).toBe(5);
    const headings = Array.from(cards).map((c) => c.querySelector('h2')?.textContent);
    expect(headings).toEqual(['浏览器内核', '常规偏好', 'Local API 与 MCP', '软件更新', '关于 Whorl']);
    expect(screen.getByRole('heading', { name: '关于 Whorl' })).toBeInTheDocument();
    expect(screen.getByText(/本地优先的个人指纹浏览器工作台/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '软件更新' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: /在线更新/ })).toBeNull();
    expect(screen.queryByText('模拟失败')).toBeNull();
    expect(screen.queryByText(/Demo 边界场景/)).toBeNull();
    expect(screen.queryByText('模拟后端未响应横幅')).toBeNull();
  });

  it('开发模式隐匿版本号并显示「开发模式」', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: '0.1.0', dev: true, shell: 'tauri' });
    wrap(<SettingsView />);
    expect(await screen.findByText('开发模式')).toBeInTheDocument();
    expect(screen.queryByText('0.1.0')).toBeNull();
  });

  it('运行中窗口拦截下载更新：先弹 UpdateGuardModal，确认后 stopAllWindows 再 installUpdate', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({ available: true, version: 'v0.2.0-20261226.bbbb222', body: 'release notes' });
    mockedHost.installUpdate.mockResolvedValue({ available: true, version: 'v0.2.0-20261226.bbbb222' });
    mockedApi.listWindows.mockResolvedValue([
      { id: 'w1', name: '运行中窗口', status: 'running', running: true }
    ]);

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));
    await screen.findByText('下载并更新');

    fireEvent.click(screen.getByRole('button', { name: '下载并更新' }));
    expect(mockedHost.installUpdate).not.toHaveBeenCalled();
    expect(await screen.findByRole('dialog', { name: '有 1 个浏览器窗口正在运行' })).toHaveTextContent('安装更新会先关闭所有运行中的指纹窗口');

    fireEvent.click(screen.getByRole('button', { name: '确定' }));
    await waitFor(() => expect(mockedHost.installUpdate).toHaveBeenCalledTimes(1));
    expect(mockedApi.stopAllWindows).toHaveBeenCalledTimes(1);
    expect(mockedApi.stopAllWindows.mock.invocationCallOrder[0]).toBeLessThan(mockedHost.installUpdate.mock.invocationCallOrder[0]);
  });

  it('检查更新失败时显示错误并可通过 openExternalUrl 打开 GitHub Releases 手动下载', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({ available: false, error: '连接 GitHub Releases 超时' });

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));

    const manualBtn = await screen.findByRole('button', { name: /前往 GitHub Releases 手动下载/ });
    expect(screen.getByText(/检查更新失败：连接超时/)).toBeInTheDocument();
    expect(screen.queryByText('当前已是最新版本')).toBeNull();
    fireEvent.click(manualBtn);
    expect(mockedHost.openExternalUrl).toHaveBeenCalledWith(GITHUB_RELEASES_URL);
  });

  it('checkUpdate 返回 { available: false, reason: "check_failed: timeout" } 时显示「连接超时」与手动下载按钮', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({ available: false, dev: false, reason: 'check_failed: timeout' });

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));

    const manualBtn = await screen.findByRole('button', { name: /前往 GitHub Releases 手动下载/ });
    const errNode = screen.getByText('检查更新失败：连接超时');
    expect(errNode.textContent).not.toContain('当前已是最新版本');
    expect(errNode.textContent).not.toContain('check_failed');
    expect(screen.queryByText('当前已是最新版本')).toBeNull();
    fireEvent.click(manualBtn);
    expect(mockedHost.openExternalUrl).toHaveBeenCalledWith(GITHUB_RELEASES_URL);
  });

  it('checkUpdate 返回完整 reqwest URL 报错时只展示简洁中文原因，不糊原始 URL', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({
      available: false,
      reason: 'check_failed: error sending request for url (https://github.com/ELSTHub/whorl/releases/latest/download/latest.json): operation timed out'
    });

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));

    expect(await screen.findByText('检查更新失败：连接超时')).toBeInTheDocument();
    expect(screen.queryByText(/latest\.json/)).toBeNull();
    expect(screen.queryByText(/error sending request/)).toBeNull();
    expect(screen.getByRole('button', { name: /前往 GitHub Releases 手动下载/ })).toBeInTheDocument();
  });

  it('自动更新副标题与更新代理 placeholder 精简为系统代理文案', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    wrap(<SettingsView />);
    expect(await screen.findByText('发现新版本时在顶部提示，不自动重启')).toBeInTheDocument();
    expect(screen.getByPlaceholderText('例如 http://127.0.0.1:7890（留空跟随系统代理）')).toBeInTheDocument();
  });

  it('完整性校验缺内核时显示「尚未安装浏览器内核」，不显示 [object Object] 或 cargo 帮助', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    mockedApi.kernelVersions.mockResolvedValue([]);
    const err = Object.assign(new Error('未配置内核路径（KernelPath 为空）'), {
      status: 400,
      code: 'invalid',
      body: { error: { code: 'invalid', message: '未配置内核路径（KernelPath 为空）' } }
    });
    mockedApi.kernelIntegrity.mockRejectedValue(err);

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '校验完整性' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('尚未安装浏览器内核，请先点击「下载内核」');
    expect(alert).not.toHaveTextContent('[object Object]');
    expect(alert).not.toHaveTextContent('cargo');
    expect(screen.getByRole('button', { name: '重新校验完整性' })).toBeInTheDocument();
  });

  it('完整性校验返回 ok:false 且 error 为对象时不渲染 [object Object]', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    mockedApi.kernelIntegrity.mockResolvedValue({
      ok: false,
      error: { code: 'invalid', message: '内核文件 SHA256 不匹配' }
    });

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '校验完整性' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('内核文件 SHA256 不匹配');
    expect(alert).not.toHaveTextContent('[object Object]');
  });

  it('下载内核走升级弹框：下载阶段不改 kernelPath，下载完成后切换并提示成功', async () => {
    const { message: toast } = await import('../ui/message');
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    mockedApi.listWindows.mockResolvedValue([]);
    mockedApi.getSettings.mockResolvedValue({ headless: false, kernelPath: '' });
    mockedApi.kernelDownload.mockResolvedValue({ jobId: 'j1', state: 'running' });
    mockedApi.kernelDownloadStatus.mockResolvedValue({ state: 'done', percent: 100, chromePath: '/opt/whorl/new/chrome' });
    mockedApi.kernelVersions.mockReset();
    mockedApi.kernelVersions
      .mockResolvedValueOnce([] as never)
      .mockResolvedValueOnce([] as never)
      .mockResolvedValue([
        { version: '159.0.8154.113', installed: true, status: 'installed', path: '/opt/whorl/new/chrome', sizeBytes: 100 }
      ] as never);

    wrap(<SettingsView />);
    await waitFor(() => expect(mockedApi.getSettings).toHaveBeenCalledTimes(1));

    fireEvent.click(await screen.findByRole('button', { name: '下载内核' }));
    fireEvent.click(await screen.findByRole('button', { name: '开始下载' }));

    await waitFor(() => expect(mockedApi.kernelDownload).toHaveBeenCalledWith('159.0.8154.113', true, null, false));
    await waitFor(() => expect(mockedApi.saveSettings).toHaveBeenCalledWith({ kernelPath: '/opt/whorl/new/chrome' }));
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith('内核升级完成'));
  });

  it('内核未安装时不显示「移除内核」按钮', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    mockedApi.kernelVersions.mockResolvedValue([]);
    mockedApi.getSettings.mockResolvedValue({ headless: false, kernelPath: '' });

    wrap(<SettingsView />);
    await screen.findByText('未安装');
    expect(screen.queryByRole('button', { name: '移除内核' })).toBeNull();
  });

  it('内核已就绪且无运行中窗口时：确认弹窗显示「确认移除」，调用 removeKernel 并提示释放空间', async () => {
    const { message: toast } = await import('../ui/message');
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    mockedApi.listWindows.mockResolvedValue([]);
    mockedApi.removeKernel.mockImplementation(async () => {
      mockedApi.kernelVersions.mockResolvedValue([]);
      mockedApi.getSettings.mockResolvedValue({ headless: false, kernelPath: '' });
      return { ok: true, removed: ['aliasmode-chromium-159.0.8154.34'], freedBytes: 180_000_000 };
    });

    const { qcSpy } = (() => {
      const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
      const spy = vi.spyOn(qc, 'invalidateQueries');
      render(<QueryClientProvider client={qc}><SettingsView /></QueryClientProvider>);
      return { qcSpy: spy };
    })();

    const removeBtn = await screen.findByRole('button', { name: '移除内核' });
    fireEvent.click(removeBtn);

    const dialog = await screen.findByRole('dialog', { name: '移除浏览器内核？' });
    expect(dialog).toHaveTextContent('移除浏览器内核？');
    expect(dialog).toHaveTextContent('将删除本地已下载的浏览器内核文件，之后需重新下载才能打开窗口。');
    expect(mockedApi.removeKernel).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: '确定' }));

    await waitFor(() => expect(mockedApi.removeKernel).toHaveBeenCalledTimes(1));
    expect(mockedApi.stopAllWindows).not.toHaveBeenCalled();
    await waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith(expect.stringContaining('已释放'))
    );
    await waitFor(() => {
      const keys = qcSpy.mock.calls.map((c) => JSON.stringify(c[0]?.queryKey));
      expect(keys.some((k) => k.includes('kernels'))).toBe(true);
      expect(keys.some((k) => k.includes('settings'))).toBe(true);
      expect(keys.some((k) => k.includes('windows'))).toBe(true);
    });
    await screen.findByText('未安装');
    expect(screen.queryByRole('button', { name: '移除内核' })).toBeNull();
  });

  it('有运行中窗口时先调 stopAllWindows 再调 removeKernel，弹窗按钮为「关闭窗口并移除」', async () => {
    const { message: toast } = await import('../ui/message');
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    mockedApi.listWindows.mockResolvedValue([
      { id: 'w1', name: '运行窗口', status: 'running', running: true }
    ]);
    mockedApi.stopAllWindows.mockImplementation(async () => {
      mockedApi.listWindows.mockResolvedValue([]);
      return { ok: true };
    });
    mockedApi.removeKernel.mockResolvedValue({ ok: true, removed: [], freedBytes: 0 });

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '移除内核' }));

    const dialog = await screen.findByRole('dialog', { name: '移除浏览器内核？' });
    expect(dialog).toHaveTextContent('当前有 1 个窗口正在运行，移除内核将先关闭这些窗口并删除本地内核文件，之后需重新下载才能打开窗口。');
    fireEvent.click(screen.getByRole('button', { name: '确定' }));

    await waitFor(() => expect(mockedApi.removeKernel).toHaveBeenCalledTimes(1));
    expect(mockedApi.stopAllWindows).toHaveBeenCalledTimes(1);
    expect(mockedApi.stopAllWindows.mock.invocationCallOrder[0]).toBeLessThan(mockedApi.removeKernel.mock.invocationCallOrder[0]);
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith('已移除浏览器内核'));
  });

  it('移除内核失败时显示后端干净错误文案且不显示 [object Object]', async () => {
    const { message: toast } = await import('../ui/message');
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    mockedApi.removeKernel.mockRejectedValue(
      Object.assign(new Error('存在正在运行的内核进程'), { status: 409, code: 'conflict', body: { error: { code: 'conflict', message: '存在正在运行的内核进程' } } })
    );

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '移除内核' }));
    await screen.findByRole('dialog', { name: '移除浏览器内核？' });
    fireEvent.click(screen.getByRole('button', { name: '确定' }));

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith('移除内核失败：存在正在运行的内核进程'));
    const alerts = await screen.findAllByRole('alert');
    expect(alerts.some((a) => a.textContent === '存在正在运行的内核进程')).toBe(true);
    expect(screen.queryByText(/\[object Object\]/)).toBeNull();
  });

  it('installUpdate 返回下载失败 reason 时显示错误，返回 restarting 时不报错', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValue({ available: true, version: 'v0.2.0-20261226.bbbb222' });
    mockedApi.listWindows.mockResolvedValue([]);

    mockedHost.installUpdate.mockResolvedValueOnce({ available: true, reason: '下载更新包失败: timeout', body: '下载更新包失败: timeout' });
    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));
    fireEvent.click(await screen.findByRole('button', { name: '下载并更新' }));

    await screen.findByText('下载更新包失败: timeout');
    expect(screen.getByRole('button', { name: /前往 GitHub Releases 手动下载/ })).toBeInTheDocument();

    cleanup();
    mockedHost.installUpdate.mockReset();
    mockedHost.installUpdate.mockResolvedValueOnce({ available: false, reason: 'restarting' });
    const { message: toast } = await import('../ui/message');
    (toast.success as ReturnType<typeof vi.fn>).mockClear();

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));
    fireEvent.click(await screen.findByRole('button', { name: '下载并更新' }));

    await waitFor(() => expect(mockedHost.installUpdate).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith('正在下载并安装更新'));
    expect(screen.queryByRole('button', { name: /前往 GitHub Releases 手动下载/ })).toBeNull();
    expect(screen.queryByText('下载更新包失败: timeout')).toBeNull();
  });
});

describe('SettingsView 禁止切换代理与指纹', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.listWindows.mockResolvedValue([]);
    mockedApi.kernelVersions.mockResolvedValue([
      { id: 'k159', version: '159.0.8154.113', coreType: 'chrome', status: 'installed', installed: true, path: '/opt/whorl/chrome', sizeBytes: 180000000 }
    ]);
    mockedApi.getSettings.mockResolvedValue({ headless: false });
    mockedApi.saveSettings.mockImplementation(async (patch: Record<string, unknown>) => ({ headless: false, ...patch }));
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: true, shell: 'web' });
    mockedHost.getUiConfig.mockResolvedValue({ minimizeToTray: true, autoUpdate: true, updaterProxy: '' });
    mockedHost.setUiConfig.mockResolvedValue({ ok: true });
    mockedHost.getBackendInfo.mockResolvedValue({
      baseUrl: 'whorl-api://localhost', apiKey: 'test-api-key', port: 0, running: true, error: '',
      localApiActive: false, localApiAddr: undefined, localApiFromEnv: false
    });
    mockedApi.getApiKey.mockResolvedValue({ value: 'test-api-key', createdAt: '', lastUsedAt: null });
  });

  it('后端未返回该字段时默认开启，更新代理输入框锁定', async () => {
    wrap(<SettingsView />);
    const sw = await screen.findByRole('switch', { name: '禁止切换代理与指纹' });
    expect(sw.getAttribute('aria-checked')).toBe('true');
    expect(screen.getByLabelText(/更新代理地址/)).toBeDisabled();
  });

  it('关闭开关先弹二次确认，取消保持开启，确认后才写入 false', async () => {
    wrap(<SettingsView />);
    const sw = await screen.findByRole('switch', { name: '禁止切换代理与指纹' });
    fireEvent.click(sw);
    expect(mockedApi.saveSettings).not.toHaveBeenCalled();

    const dialog = await screen.findByRole('dialog', { name: '确认关闭「禁止切换代理与指纹」？' });
    expect(dialog).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '确认关闭「禁止切换代理与指纹」？' })).toBeNull());
    expect(mockedApi.saveSettings).not.toHaveBeenCalled();

    fireEvent.click(sw);
    fireEvent.click(await screen.findByRole('button', { name: '确定' }));
    await waitFor(() => expect(mockedApi.saveSettings).toHaveBeenCalledWith({ lockProxyFingerprint: false }));
  });

  it('当前为关闭状态时开启无需二次确认', async () => {
    mockedApi.getSettings.mockResolvedValue({ headless: false, lockProxyFingerprint: false });
    wrap(<SettingsView />);
    const sw = await screen.findByRole('switch', { name: '禁止切换代理与指纹' });
    await waitFor(() => expect(sw.getAttribute('aria-checked')).toBe('false'));
    fireEvent.click(sw);
    expect(screen.queryByRole('dialog', { name: '确认关闭「禁止切换代理与指纹」？' })).toBeNull();
    await waitFor(() => expect(mockedApi.saveSettings).toHaveBeenCalledWith({ lockProxyFingerprint: true }));
  });
});

describe('SettingsView 默认代理（独立于窗口代理，供商店临时浏览器使用）', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.listWindows.mockResolvedValue([]);
    mockedApi.kernelVersions.mockResolvedValue([]);
    let stored: Record<string, unknown> = { headless: false, defaultProxyEnabled: false };
    mockedApi.getSettings.mockImplementation(async () => ({ ...stored }));
    mockedApi.saveSettings.mockImplementation(async (p: Record<string, unknown>) => {
      stored = { ...stored, ...p };
      return { settings: { ...stored } };
    });
    (mockedApi as unknown as { __setStored: (v: Record<string, unknown>) => void }).__setStored = (v) => {
      stored = { ...stored, ...v };
      mockedApi.getSettings.mockImplementation(async () => ({ ...stored }));
    };
    mockedApi.stopAllWindows.mockResolvedValue({ ok: true });
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0', dev: false, shell: 'tauri' });
    mockedHost.getUiConfig.mockResolvedValue({ minimizeToTray: true, autoUpdate: true, updaterProxy: null });
    mockedHost.setUiConfig.mockResolvedValue({ ok: true });
    mockedHost.getBackendInfo.mockResolvedValue({
      baseUrl: 'whorl-api://localhost', apiKey: 'test-api-key', port: 0, running: true, error: '',
      localApiActive: false, localApiAddr: undefined, localApiFromEnv: false
    });
    mockedApi.getApiKey.mockResolvedValue({ value: 'test-api-key', createdAt: '', lastUsedAt: null });
  });

  it('更换默认代理地址时清除已输入的密码并提示重新输入', async () => {
    (mockedApi as unknown as { __setStored: (v: Record<string, unknown>) => void }).__setStored({
      defaultProxyEnabled: true, defaultProxyProtocol: 'http', defaultProxyHost: 'localhost',
      defaultProxyPort: 7890, defaultProxyUsername: 'alice', defaultProxyHasPassword: true
    });
    wrap(<SettingsView />);
    const password = await screen.findByPlaceholderText('密码（留空保持不变）');
    fireEvent.change(password, { target: { value: 'old-pass' } });
    fireEvent.change(screen.getByLabelText('默认代理地址'), { target: { value: '127.0.0.1' } });
    expect(password).toHaveValue('');
    expect(password).toHaveAttribute('placeholder', '连接已变更，请重新输入密码');
    fireEvent.click(screen.getByRole('button', { name: '保存默认代理' }));
    await waitFor(() => expect(mockedApi.saveSettings).toHaveBeenCalledWith(
      expect.objectContaining({ defaultProxyHost: '127.0.0.1' })
    ));
    expect(mockedApi.saveSettings.mock.calls.at(-1)?.[0]).not.toHaveProperty('defaultProxyPassword');
  });

  it('默认关闭不渲染配置项；开启后可切换代理方式并保存', async () => {
    (mockedApi as unknown as { __setStored: (v: Record<string, unknown>) => void }).__setStored({
      headless: false,
      defaultProxyEnabled: false,
      defaultProxyProtocol: 'http',
      defaultProxyHost: '127.0.0.1',
      defaultProxyPort: 7890
    });
    wrap(<SettingsView />);

    await waitFor(() => expect(mockedApi.getSettings).toHaveReturnedTimes(1));
    const toggle = await screen.findByRole('switch', { name: '默认代理' });
    expect(toggle).toHaveAttribute('aria-checked', 'false');
    expect(screen.queryByLabelText('默认代理地址')).toBeNull();

    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByLabelText('默认代理地址')).toHaveValue('127.0.0.1');
    expect(screen.getByLabelText('默认代理端口')).toHaveValue(7890);
    await waitFor(() => expect(mockedApi.saveSettings).toHaveBeenCalledWith(expect.objectContaining({
      defaultProxyEnabled: true,
      defaultProxyProtocol: 'http',
      defaultProxyHost: '127.0.0.1',
      defaultProxyPort: 7890
    })));

    fireEvent.click(screen.getByRole('radio', { name: 'SOCKS5' }));
    await waitFor(() => expect(mockedApi.saveSettings).toHaveBeenCalledWith(expect.objectContaining({
      defaultProxyProtocol: 'socks5',
      defaultProxyHost: '127.0.0.1'
    })));

    fireEvent.change(screen.getByLabelText('默认代理端口'), { target: { value: '1080' } });
    fireEvent.change(screen.getByLabelText('默认代理用户名'), { target: { value: 'alice' } });
    fireEvent.change(screen.getByLabelText('默认代理密码'), { target: { value: 'pw123' } });
    fireEvent.click(screen.getByRole('button', { name: '保存默认代理' }));
    await waitFor(() => expect(mockedApi.saveSettings).toHaveBeenCalledWith(expect.objectContaining({
      defaultProxyEnabled: true,
      defaultProxyProtocol: 'socks5',
      defaultProxyHost: '127.0.0.1',
      defaultProxyPort: 1080,
      defaultProxyUsername: 'alice',
      defaultProxyPassword: 'pw123'
    })));

    fireEvent.click(screen.getByRole('radio', { name: '系统代理' }));
    expect(screen.queryByLabelText('默认代理地址')).toBeNull();
    await waitFor(() => expect(mockedApi.saveSettings).toHaveBeenCalledWith(expect.objectContaining({
      defaultProxyProtocol: 'system'
    })));
  });

  it('开关开启但配置为空时仍可展开表单，保存时提示补全地址端口', async () => {
    wrap(<SettingsView />);
    await waitFor(() => expect(mockedApi.getSettings).toHaveReturnedTimes(1));
    const toggle = await screen.findByRole('switch', { name: '默认代理' });
    fireEvent.click(toggle);
    await waitFor(() => expect(toggle).toHaveAttribute('aria-checked', 'true'));
    expect(screen.getByLabelText('默认代理地址')).toHaveValue('');
    expect(mockedApi.saveSettings).not.toHaveBeenCalledWith(expect.objectContaining({ defaultProxyEnabled: true }));

    fireEvent.click(screen.getByRole('button', { name: '保存默认代理' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('请填写有效的代理地址');
  });

  it('无障碍结构：暴露唯一 h1，5 张设置卡片全部通过 aria-labelledby 绑定 h2 形成命名 region 地标', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261225.abc1234', dev: false, shell: 'tauri' });
    const { container } = wrap(<SettingsView onBack={() => {}} />);
    await screen.findByText('v0.1.0');

    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    const expectedRegions = ['浏览器内核', '常规偏好', 'Local API 与 MCP', '软件更新', '关于 Whorl'];
    for (const name of expectedRegions) {
      const region = screen.getByRole('region', { name });
      const labelledBy = region.getAttribute('aria-labelledby');
      expect(labelledBy).toBeTruthy();
      const heading = container.querySelector(`#${CSS.escape(labelledBy!)}`);
      expect(heading?.tagName).toBe('H2');
      expect(heading?.textContent).toBe(name);
    }
  });

  it('常规偏好分段控件暴露 radiogroup 与 radio aria-checked 状态并支持方向键切换', async () => {
    wrap(<SettingsView />);
    await waitFor(() => expect(mockedApi.getSettings).toHaveReturnedTimes(1));

    const closeGroup = screen.getByRole('radiogroup', { name: '关闭主窗口时' });
    expect(closeGroup).toBeInTheDocument();
    const trayRadio = screen.getByRole('radio', { name: '最小化到托盘' });
    const exitRadio = screen.getByRole('radio', { name: '直接退出' });
    expect(trayRadio).toHaveAttribute('aria-checked', 'true');
    expect(exitRadio).toHaveAttribute('aria-checked', 'false');

    trayRadio.focus();
    fireEvent.keyDown(trayRadio, { key: 'ArrowRight' });
    await waitFor(() => expect(exitRadio).toHaveAttribute('aria-checked', 'true'));
    expect(mockedHost.setUiConfig).toHaveBeenCalledWith({ minimizeToTray: false });

    const displayGroup = screen.getByRole('radiogroup', { name: '默认显示模式' });
    expect(displayGroup).toBeInTheDocument();
    const headfulRadio = screen.getByRole('radio', { name: '有头窗口' });
    const headlessRadio = screen.getByRole('radio', { name: '无头模式' });
    expect(headfulRadio).toHaveAttribute('aria-checked', 'true');
    expect(headlessRadio).toHaveAttribute('aria-checked', 'false');
  });

  it('软件更新下载时暴露 role="progressbar"，检查更新失败时通过 role="alert" 播报', async () => {
    mockedHost.getHostVersions.mockResolvedValue({ app: 'v0.1.0-20261201.aaaa111', dev: false, shell: 'tauri' });
    mockedHost.checkUpdate.mockResolvedValueOnce({ available: false, error: '连接 GitHub Releases 超时' });

    wrap(<SettingsView />);
    fireEvent.click(await screen.findByRole('button', { name: '检查更新' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveAttribute('aria-live', 'assertive');
    expect(alert).toHaveTextContent('检查更新失败：连接超时');

    let resolveInstall!: (v: unknown) => void;
    mockedHost.checkUpdate.mockResolvedValueOnce({ available: true, version: 'v0.2.0-20261226.bbbb222', body: '' });
    mockedHost.installUpdate.mockImplementationOnce(() => new Promise((r) => { resolveInstall = r; }));

    fireEvent.click(screen.getByRole('button', { name: '检查更新' }));
    fireEvent.click(await screen.findByRole('button', { name: '下载并更新' }));

    const bar = await screen.findByRole('progressbar', { name: '软件更新下载进度' });
    expect(bar).toHaveAttribute('aria-valuemin', '0');
    expect(bar).toHaveAttribute('aria-valuemax', '100');
    expect(bar).toHaveAttribute('aria-valuenow');
    resolveInstall({ restarting: true });
  });
});
