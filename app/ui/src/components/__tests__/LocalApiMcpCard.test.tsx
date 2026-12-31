import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { LocalApiMcpCard } from '../LocalApiMcpCard';
import { api } from '../../lib/api';
import * as host from '../../lib/host';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), {
    success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn(), loading: vi.fn(), dismiss: vi.fn()
  })
}));

vi.mock('../../lib/api', () => ({
  api: {
    getApiKey: vi.fn(),
    resetApiKey: vi.fn()
  },
  state: {
    baseUrl: 'http://127.0.0.1:52800',
    apiKey: 'whorl_runtime_key_abcdef123456',
    mockMode: 'off',
    degraded: false
  },
  subscribeApiState: vi.fn(() => () => {})
}));

vi.mock('../../lib/host', () => ({
  shellKind: vi.fn(() => 'tauri'),
  getUiConfig: vi.fn(),
  setUiConfig: vi.fn(),
  getBackendInfo: vi.fn(),
  restartBackend: vi.fn(),
  refreshBackendApiKey: vi.fn()
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;
const mockedHost = host as unknown as Record<string, ReturnType<typeof vi.fn>>;
const REAL_KEY = 'whorl_runtime_key_abcdef123456';
const MASK = '••••••••••••••••';

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  const spy = vi.spyOn(qc, 'invalidateQueries');
  return { ...render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>), invalidateSpy: spy };
}

let writeTextMock: ReturnType<typeof vi.fn>;

beforeEach(() => {
  cleanup();
  vi.clearAllMocks();
  writeTextMock = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, 'clipboard', {
    value: { writeText: writeTextMock },
    configurable: true
  });

  mockedHost.shellKind.mockReturnValue('tauri');
  mockedHost.getUiConfig.mockResolvedValue({
    shell: 'tauri',
    localApiEnabled: false,
    localApiPort: 52800
  });
  mockedHost.setUiConfig.mockImplementation(async (patch: Record<string, unknown>) => ({
    ok: true,
    ...patch
  }));
  mockedHost.getBackendInfo.mockResolvedValue({
    baseUrl: 'whorl-api://localhost',
    apiKey: REAL_KEY,
    port: 0,
    running: true,
    error: '',
    localApiActive: false,
    localApiAddr: undefined,
    localApiFromEnv: false
  });
  mockedHost.restartBackend.mockResolvedValue({ ok: true, running: true });

  mockedApi.getApiKey.mockResolvedValue({ value: REAL_KEY, createdAt: '2026-12-29T00:00:00Z', lastUsedAt: null });
  mockedApi.resetApiKey.mockResolvedValue({ value: 'whorl_new_reset_key_999', createdAt: '2026-12-29T01:00:00Z', lastUsedAt: null });
});

afterEach(() => {
  cleanup();
});

describe('LocalApiMcpCard 桌面壳模式', () => {
  it('默认关闭监听并提示「未开启」和「启用并重启服务后可用」', async () => {
    wrap(<LocalApiMcpCard />);

    expect(screen.getByRole('heading', { name: 'Local API 与 MCP' })).toBeInTheDocument();
    expect(screen.getByText('供本地 AI Agent 直连 /mcp 或调用 HTTP API（37 个工具含网络抓包）')).toBeInTheDocument();

    const sw = await screen.findByRole('switch', { name: '启用本机回环监听' });
    await waitFor(() => expect(sw).toHaveAttribute('aria-checked', 'false'));
    expect(await screen.findByText('未开启')).toBeInTheDocument();
    expect(screen.getByText('启用并重启服务后可用')).toBeInTheDocument();
    expect(screen.getByText('改动将在重启本机服务后生效；已打开的浏览器窗口会保留并自动接管。')).toBeInTheDocument();
  });

  it('环境变量 WHORL_DESKTOP_HTTP_ADDR 覆盖时提示并禁用开关和端口输入', async () => {
    mockedHost.getUiConfig.mockResolvedValue({ shell: 'tauri', localApiEnabled: false, localApiPort: 52800 });
    mockedHost.getBackendInfo.mockResolvedValue({
      baseUrl: 'whorl-api://localhost',
      apiKey: REAL_KEY,
      port: 0,
      running: true,
      error: '',
      localApiActive: true,
      localApiAddr: '127.0.0.1:52999',
      localApiFromEnv: true
    });

    wrap(<LocalApiMcpCard />);

    await screen.findByText(/当前由环境变量/);
    expect(screen.getByText('WHORL_DESKTOP_HTTP_ADDR')).toBeInTheDocument();
    expect(screen.getByText('实际地址：http://127.0.0.1:52999')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('switch', { name: '启用本机回环监听' })).toBeDisabled());
    expect(screen.getByLabelText('本地监听端口')).toBeDisabled();
    expect(screen.getByText('已监听 127.0.0.1:52999')).toBeInTheDocument();
  });

  it('端口范围校验：非法端口弹出 alert 且不写入配置，边界值 1024 与 65535 通过', async () => {
    wrap(<LocalApiMcpCard />);
    const portInput = await screen.findByLabelText('本地监听端口');
    await waitFor(() => expect(portInput).toHaveValue(52800));

    for (const bad of ['80', '1023', '65536', '0', 'abc']) {
      fireEvent.change(portInput, { target: { value: bad } });
      fireEvent.click(screen.getByRole('button', { name: '保存' }));
      expect(await screen.findByRole('alert')).toHaveTextContent('1024');
    }
    expect(mockedHost.setUiConfig).not.toHaveBeenCalled();

    for (const good of [1024, 65535]) {
      fireEvent.change(portInput, { target: { value: String(good) } });
      fireEvent.click(screen.getByRole('button', { name: '保存' }));
      await waitFor(() => expect(mockedHost.setUiConfig).toHaveBeenLastCalledWith({
        localApiEnabled: false,
        localApiPort: good
      }));
      await waitFor(() => expect(screen.queryByRole('alert')).toBeNull());
    }
  });

  it('开启开关后点击保存写入配置', async () => {
    wrap(<LocalApiMcpCard />);
    const sw = await screen.findByRole('switch', { name: '启用本机回环监听' });
    await waitFor(() => expect(sw).toHaveAttribute('aria-checked', 'false'));

    fireEvent.click(sw);
    expect(sw).toHaveAttribute('aria-checked', 'true');
    fireEvent.click(screen.getByRole('button', { name: '保存' }));

    await waitFor(() => expect(mockedHost.setUiConfig).toHaveBeenCalledWith({
      localApiEnabled: true,
      localApiPort: 52800
    }));
  });

  it('应用并重启服务成功：保存配置、重启后端、刷新状态并使查询失效', async () => {
    mockedHost.getBackendInfo
      .mockResolvedValueOnce({
        baseUrl: 'whorl-api://localhost', apiKey: REAL_KEY, port: 0, running: true, error: '',
        localApiActive: false, localApiAddr: undefined, localApiFromEnv: false
      })
      .mockResolvedValue({
        baseUrl: 'whorl-api://localhost', apiKey: REAL_KEY, port: 0, running: true, error: '',
        localApiActive: true, localApiAddr: '127.0.0.1:52800', localApiFromEnv: false
      });

    const { invalidateSpy } = wrap(<LocalApiMcpCard />);
    const sw = await screen.findByRole('switch', { name: '启用本机回环监听' });
    await waitFor(() => expect(sw).toHaveAttribute('aria-checked', 'false'));

    fireEvent.click(sw);
    fireEvent.click(screen.getByRole('button', { name: '应用并重启服务' }));

    await waitFor(() => expect(mockedHost.restartBackend).toHaveBeenCalledTimes(1));
    expect(mockedHost.setUiConfig).toHaveBeenCalledWith({ localApiEnabled: true, localApiPort: 52800 });
    expect(mockedHost.setUiConfig.mock.invocationCallOrder[0])
      .toBeLessThan(mockedHost.restartBackend.mock.invocationCallOrder[0]);
    expect(invalidateSpy).toHaveBeenCalled();

    await screen.findByText('已监听 127.0.0.1:52800');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('应用并重启服务失败时内联展示错误原因，不假成功', async () => {
    mockedHost.restartBackend.mockResolvedValueOnce({
      running: false,
      error: 'Address already in use (os error 10048)'
    });

    wrap(<LocalApiMcpCard />);
    const btn = await screen.findByRole('button', { name: '应用并重启服务' });
    fireEvent.click(btn);

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Address already in use (os error 10048)');
    expect(screen.queryByText(/已监听/)).toBeNull();
  });

  it('fromEnv 为 true 时点击应用并重启跳过端口校验与 setUiConfig，直接 restartBackend', async () => {
    mockedHost.getUiConfig.mockResolvedValue({ shell: 'tauri', localApiEnabled: true, localApiPort: 53100 });
    mockedHost.getBackendInfo.mockResolvedValue({
      baseUrl: 'whorl-api://localhost',
      apiKey: REAL_KEY,
      port: 0,
      running: true,
      error: '',
      localApiActive: true,
      localApiAddr: '127.0.0.1:52999',
      localApiFromEnv: true
    });

    wrap(<LocalApiMcpCard />);
    await screen.findByText('已监听 127.0.0.1:52999');

    fireEvent.click(screen.getByRole('button', { name: '应用并重启服务' }));
    await waitFor(() => expect(mockedHost.restartBackend).toHaveBeenCalledTimes(1));
    expect(mockedHost.setUiConfig).not.toHaveBeenCalled();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('重启失败分支调用 getBackendInfo 刷新状态胶囊，不残留旧的「已监听」', async () => {
    mockedHost.getUiConfig.mockResolvedValue({ shell: 'tauri', localApiEnabled: true, localApiPort: 52800 });
    mockedHost.getBackendInfo
      .mockResolvedValueOnce({
        baseUrl: 'whorl-api://localhost',
        apiKey: REAL_KEY,
        port: 0,
        running: true,
        error: '',
        localApiActive: true,
        localApiAddr: '127.0.0.1:52800',
        localApiFromEnv: false
      })
      .mockResolvedValueOnce({
        baseUrl: 'whorl-api://localhost',
        apiKey: REAL_KEY,
        port: 0,
        running: false,
        error: 'backend exited',
        localApiActive: false,
        localApiAddr: undefined,
        localApiFromEnv: false
      });
    mockedHost.restartBackend.mockResolvedValueOnce({
      running: false,
      error: 'Address already in use (os error 10048)'
    });

    wrap(<LocalApiMcpCard />);
    await screen.findByText('已监听 127.0.0.1:52800');
    const callsBefore = mockedHost.getBackendInfo.mock.calls.length;

    fireEvent.click(screen.getByRole('button', { name: '应用并重启服务' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Address already in use (os error 10048)');
    expect(mockedHost.getBackendInfo.mock.calls.length).toBeGreaterThan(callsBefore);
    await waitFor(() => expect(screen.queryByText('已监听 127.0.0.1:52800')).toBeNull());
  });

  it('已保存配置与实际监听状态不一致时显示「待重启生效」', async () => {
    mockedHost.getUiConfig.mockResolvedValue({ shell: 'tauri', localApiEnabled: true, localApiPort: 52900 });
    mockedHost.getBackendInfo.mockResolvedValue({
      baseUrl: 'whorl-api://localhost',
      apiKey: REAL_KEY,
      port: 0,
      running: true,
      error: '',
      localApiActive: false,
      localApiAddr: undefined,
      localApiFromEnv: false
    });

    wrap(<LocalApiMcpCard />);
    await screen.findByText('待重启生效');

    cleanup();
    mockedHost.getUiConfig.mockResolvedValue({ shell: 'tauri', localApiEnabled: false, localApiPort: 52800 });
    mockedHost.getBackendInfo.mockResolvedValue({
      baseUrl: 'whorl-api://localhost',
      apiKey: REAL_KEY,
      port: 0,
      running: true,
      error: '',
      localApiActive: true,
      localApiAddr: '127.0.0.1:52800',
      localApiFromEnv: false
    });
    wrap(<LocalApiMcpCard />);
    await screen.findByText('待重启生效');
  });

  it('MCP JSON 预览默认遮蔽密钥，点击复制写入含真实 Key 的完整配置', async () => {
    mockedHost.getUiConfig.mockResolvedValue({ shell: 'tauri', localApiEnabled: true, localApiPort: 52800 });
    mockedHost.getBackendInfo.mockResolvedValue({
      baseUrl: 'whorl-api://localhost',
      apiKey: REAL_KEY,
      port: 0,
      running: true,
      error: '',
      localApiActive: true,
      localApiAddr: '127.0.0.1:52800',
      localApiFromEnv: false
    });

    wrap(<LocalApiMcpCard />);
    await screen.findByText('已监听 127.0.0.1:52800');
    const preview = screen.getByTestId('local-api-mcp-preview');
    expect(preview.textContent).not.toContain(REAL_KEY);
    expect(preview.textContent).toContain(MASK);
    expect(preview.textContent).toContain('http://127.0.0.1:52800/mcp');
    expect(screen.queryByText('启用并重启服务后可用')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '复制 MCP 配置' }));
    await waitFor(() => expect(writeTextMock).toHaveBeenCalledTimes(1));
    const copied = JSON.parse(writeTextMock.mock.calls[0]?.[0] as string);
    expect(copied.mcpServers.whorl.type).toBe('http');
    expect(copied.mcpServers.whorl.url).toBe('http://127.0.0.1:52800/mcp');
    expect(copied.mcpServers.whorl.headers.Authorization).toBe(`Bearer ${REAL_KEY}`);
  });
});

describe('LocalApiMcpCard API Key 与 CLI', () => {
  it('API Key 默认脱敏，支持显示/隐藏与复制', async () => {
    wrap(<LocalApiMcpCard />);

    const keyBox = await screen.findByTestId('local-api-key-value');
    expect(keyBox.textContent).toBe(MASK);
    expect(screen.queryByText(REAL_KEY)).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '显示' }));
    expect(keyBox.textContent).toBe(REAL_KEY);

    fireEvent.click(screen.getByRole('button', { name: '隐藏' }));
    expect(keyBox.textContent).toBe(MASK);

    fireEvent.click(screen.getByRole('button', { name: '复制' }));
    await waitFor(() => expect(writeTextMock).toHaveBeenCalledWith(REAL_KEY));
  });

  it('重置 API Key 先弹二次确认，取消不调用，确认后才调用 resetApiKey', async () => {
    wrap(<LocalApiMcpCard />);
    await screen.findByTestId('local-api-key-value');

    fireEvent.click(screen.getByRole('button', { name: '重置' }));
    const dialog = await screen.findByRole('dialog', { name: '重置 API Key？' });
    expect(dialog).toHaveTextContent('旧 Key 将立即失效');
    expect(dialog).toHaveTextContent('MCP 客户端和脚本需更新配置');
    expect(mockedApi.resetApiKey).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '重置 API Key？' })).toBeNull());
    expect(mockedApi.resetApiKey).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: '重置' }));
    const dialog2 = await screen.findByRole('dialog', { name: '重置 API Key？' });
    fireEvent.click(within(dialog2).getByRole('button', { name: '重置' }));
    await waitFor(() => expect(mockedApi.resetApiKey).toHaveBeenCalledTimes(1));

    fireEvent.click(await screen.findByRole('button', { name: '显示' }));
    expect(screen.getByTestId('local-api-key-value').textContent).toBe('whorl_new_reset_key_999');
  });

  it('clipboard.writeText 拒绝时提示失败且不抛未捕获异常', async () => {
    const { message: toast } = await import('../ui/message');
    writeTextMock.mockRejectedValue(new Error('denied'));
    wrap(<LocalApiMcpCard />);
    await screen.findByTestId('local-api-key-value');

    fireEvent.click(screen.getByRole('button', { name: '复制' }));
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith('复制失败，请手动复制'));
  });

  it('提供 CLI stdio 备用命令片段并支持复制', async () => {
    wrap(<LocalApiMcpCard />);
    expect(screen.getByText('Whorl CLI mcp')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '复制命令' }));
    await waitFor(() => expect(writeTextMock).toHaveBeenCalledWith('Whorl CLI mcp'));
  });
});

describe('LocalApiMcpCard Web 模式回退', () => {
  it('不展示开关和重启按钮，显示当前监听地址与 whorl serve 提示', async () => {
    mockedHost.shellKind.mockReturnValue('web');
    wrap(<LocalApiMcpCard />);

    await screen.findByText('http://127.0.0.1:52800');
    expect(screen.queryByRole('switch')).toBeNull();
    expect(screen.queryByRole('button', { name: /应用并重启服务/ })).toBeNull();
    expect(screen.queryByRole('button', { name: '保存' })).toBeNull();
    expect(screen.getByText(/由 whorl serve 启动参数控制/)).toBeInTheDocument();
    expect(mockedHost.getBackendInfo).not.toHaveBeenCalled();
    expect(mockedHost.getUiConfig).not.toHaveBeenCalled();
  });

  it('卡片 section 通过 aria-labelledby 关联其 h2 标题形成命名地标', () => {
    wrap(<LocalApiMcpCard />);
    const region = screen.getByRole('region', { name: 'Local API 与 MCP' });
    const heading = screen.getByRole('heading', { level: 2, name: 'Local API 与 MCP' });
    expect(region.getAttribute('aria-labelledby')).toBe(heading.getAttribute('id'));
    expect(heading.getAttribute('id')).toBeTruthy();
  });
});
