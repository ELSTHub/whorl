import { beforeEach, afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { ConfirmProvider, Toaster } from '../../../components/ui';
import { WindowFormDrawerProvider, useWindowFormDrawer } from '../../../lib/router';
import type { GroupModel, WindowModel } from '../../../lib/types';
import { WindowsPage } from '../WindowsPage';

const apiMocks = vi.hoisted(() => ({
  listWindows: vi.fn(),
  listGroups: vi.fn(),
  listProxies: vi.fn(),
  openWindow: vi.fn(),
  closeWindow: vi.fn(),
  stopAllWindows: vi.fn(),
  createWindow: vi.fn(),
  updateWindow: vi.fn(),
  deleteWindow: vi.fn(),
  regenerate: vi.fn(),
  batchCreate: vi.fn(),
  windowArgs: vi.fn(),
  verify: vi.fn(),
  riskCheck: vi.fn(),
  riskEvents: vi.fn(),
  exportWindowBundle: vi.fn(),
  importWindowBundle: vi.fn(),
  createGroup: vi.fn(),
  updateGroup: vi.fn(),
  deleteGroup: vi.fn(),
  defaultExportTypes: vi.fn(() => ['cookies']),
  EXPORT_TYPES: [
    { name: 'bookmarks', key: 'bookSyncSwitch', label: '书签', portable: true },
    { name: 'history', key: 'historySyncSwitch', label: '历史记录', portable: true },
    { name: 'tabs', key: 'labelSyncSwitch', label: '活动标签', portable: true },
    { name: 'cookies', key: 'cookieSyncSwitch', label: 'Cookie', portable: true },
    { name: 'passwords', key: 'passwordSyncSwitch', label: '密码/表单', portable: false, note: '受系统加密保护，暂不支持跨机明文导出' },
    { name: 'indexeddb', key: 'dbSyncSwitch', label: 'IndexedDB', portable: true },
    { name: 'storage', key: 'storageSyncSwitch', label: 'Local Storage', portable: true },
    { name: 'session', key: 'sessionSyncSwitch', label: 'Session', portable: true }
  ]
}));

const toastMock = vi.hoisted(() => vi.fn());

vi.mock('../../../lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../lib/api')>();
  return {
    ...actual,
    api: { ...actual.api, ...apiMocks }
  };
});

vi.mock('../../../components/ui', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../components/ui')>();
  return {
    ...actual,
    toast: Object.assign(toastMock, actual.toast)
  };
});

const GROUPS: GroupModel[] = [
  { id: 'g1', name: '电商广告', count: 2 },
  { id: 'g2', name: '社媒矩阵', count: 2 }
];

function makeWindow(i: number, overrides: Partial<WindowModel> = {}): WindowModel {
  return {
    id: `w${i}`,
    seq: i,
    name: `Env-${String(i).padStart(3, '0')}`,
    remark: `备注-${i}`,
    status: i % 3 === 0 ? 'running' : 'stopped',
    groupId: i % 4 === 0 ? '' : (i % 2 === 0 ? 'g1' : 'g2'),
    osType: 'windows',
    osVersion: 'Windows 11 23H2',
    coreVersion: '159.0.6778.86',
    deviceCpu: 8,
    deviceMemory: 8,
    ipChangeNoticeSwitch: true,
    proxy: { id: `p${i}`, protocol: 'socks5', host: 'proxy.example.com', port: 1080, exitIp: `198.51.100.${(i % 200) + 1}`, latency: 42, status: 'ok' },
    ...overrides
  };
}

function DrawerProbe() {
  const ctrl = useWindowFormDrawer();
  return (
    <div
      data-testid="drawer-probe"
      data-open={String(ctrl.open)}
      data-edit-id={ctrl.editId || ''}
    />
  );
}

let queryClient: QueryClient;

function renderPage(initialProps: { initialQuery?: string } = {}) {
  queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: 0, gcTime: 10_000 }, mutations: { retry: 0 } }
  });
  const ui = (props: { initialQuery?: string }) => (
    <QueryClientProvider client={queryClient}>
      <ConfirmProvider>
        <WindowFormDrawerProvider>
          <WindowsPage {...props} />
          <DrawerProbe />
          <Toaster />
        </WindowFormDrawerProvider>
      </ConfirmProvider>
    </QueryClientProvider>
  );
  const utils = render(ui(initialProps) as ReactNode);
  return {
    ...utils,
    rerenderWith: (props: { initialQuery?: string }) => utils.rerender(ui(props) as ReactNode)
  };
}

async function renderLoaded(props: { initialQuery?: string } = {}, rows?: WindowModel[]) {
  if (rows) apiMocks.listWindows.mockResolvedValue(rows);
  const utils = renderPage(props);
  await waitFor(() => {
    expect(
      screen.queryByRole('region', { name: '空状态引导' }) || screen.queryByRole('region', { name: '全部账号环境目录' })
    ).not.toBeNull();
  });
  return utils;
}

beforeEach(() => {
  vi.clearAllMocks();
  sessionStorage.clear();
  localStorage.clear();
  window.history.replaceState(null, '', 'http://localhost:5173/#/windows');
  window.scrollTo = vi.fn();
  window.innerWidth = 1440;
  window.innerHeight = 900;

  apiMocks.listWindows.mockResolvedValue([]);
  apiMocks.listGroups.mockResolvedValue(GROUPS.map((g) => ({ ...g })));
  apiMocks.listProxies.mockResolvedValue([]);
  apiMocks.openWindow.mockImplementation(async (id: string) => ({ pid: 1234, port: 0, id }));
  apiMocks.closeWindow.mockImplementation(async () => ({ ok: true }));
  apiMocks.stopAllWindows.mockResolvedValue({ ok: true, closed: ['w3'], failed: [], total: 1 });
  apiMocks.exportWindowBundle.mockResolvedValue({
    blob: new Blob(['WHORLBDL'], { type: 'application/octet-stream' }),
    headers: { format: 'whorl-bundle', types: 'cookies', skipped: 'passwords', cookies: '12', hasProxy: 'true' },
    filename: 'w1-20261225-120000.whorl',
    mock: true
  });
  apiMocks.importWindowBundle.mockImplementation(async (opts: { targetWindowId?: string; newName?: string }) => ({
    ok: true,
    window: { ...makeWindow(9), id: opts.targetWindowId || 'w-imported', name: opts.newName || '包内原环境名' },
    windowId: opts.targetWindowId || 'w-imported',
    created: !opts.targetWindowId,
    proxyBound: true,
    proxyCreated: false,
    cookies: { total: 14, imported: 12, expired: 1, failed: 1 },
    files: 9,
    skipped: 1,
    warnings: ['部分站点 Cookie 受设备绑定限制'],
    mock: true
  }));
});

afterEach(() => {
  cleanup();
  queryClient?.clear();
});

describe('WindowsPage', () => {
  it('空状态渲染 whorl_d 卡片与双入口，不渲染废弃的日常隔离档位', async () => {
    apiMocks.listWindows.mockResolvedValue([]);
    renderPage();

    expect(await screen.findByRole('region', { name: '空状态引导' })).toBeInTheDocument();
    expect(screen.getByText('还没有隔离窗口')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /新建第一个窗口/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /导入已有配置/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /快速新建隐私环境/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /批量创建多个环境/ })).toBeInTheDocument();
    expect(screen.queryByText(/日常隔离|Daily/)).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /新建第一个窗口/ }));
    expect(screen.getByTestId('drawer-probe').dataset.open).toBe('true');
    expect(screen.getByTestId('drawer-probe').dataset.editId).toBe('');

    fireEvent.click(screen.getByRole('button', { name: /快速新建隐私环境/ }));
    expect(screen.getByTestId('drawer-probe').dataset.open).toBe('true');

    fireEvent.click(screen.getByRole('button', { name: /导入已有配置/ }));
    expect(await screen.findByRole('dialog')).toHaveTextContent('导入环境数据');
    fireEvent.keyDown(document.activeElement || document.body, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: /批量创建多个环境/ }));
    expect(await screen.findByRole('dialog')).toHaveTextContent('批量创建窗口');
  });

  it('ImportModal：默认 create 模式、口令校验、恢复代理默认勾选，导入后展示 Cookie/文件/代理统计', async () => {
    const rows = [makeWindow(1), makeWindow(3, { status: 'running' })];
    await renderLoaded({}, rows);
    fireEvent.click(screen.getByRole('button', { name: '导入配置' }));
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('导入环境数据');

    const createRadio = screen.getByRole('radio', { name: '新建环境并恢复指纹配置与代理' });
    expect(createRadio).toBeChecked();
    expect(screen.getByLabelText('新环境名称')).toHaveAttribute('placeholder', '默认使用加密包内原环境名称');
    const proxyCheck = screen.getByRole('checkbox', { name: '恢复代理配置' });
    expect(proxyCheck).toBeChecked();
    expect(dialog).toHaveTextContent('.whorl');
    expect(dialog).toHaveTextContent('静默启动无头浏览器会话');

    fireEvent.change(screen.getByLabelText(/选择 \.whorl 加密包/), {
      target: { files: [new File(['bundle'], 'acct.whorl')] }
    });
    fireEvent.click(screen.getByRole('button', { name: '开始导入' }));
    expect(await screen.findByText('请输入加密口令')).toBeInTheDocument();
    expect(apiMocks.importWindowBundle).not.toHaveBeenCalled();

    const passInput = screen.getByLabelText(/加密口令/);
    expect(passInput).toHaveAttribute('autocomplete', 'current-password');
    fireEvent.change(passInput, { target: { value: '1234567' } });
    fireEvent.click(screen.getByRole('button', { name: '开始导入' }));
    expect(await screen.findByText('加密口令至少 8 个字符')).toBeInTheDocument();
    expect(apiMocks.importWindowBundle).not.toHaveBeenCalled();

    fireEvent.change(passInput, { target: { value: 'strong-pass-123' } });
    fireEvent.click(screen.getByRole('button', { name: '开始导入' }));
    await waitFor(() => expect(apiMocks.importWindowBundle).toHaveBeenCalledTimes(1));
    const call = apiMocks.importWindowBundle.mock.calls[0][0];
    expect(call.passphrase).toBe('strong-pass-123');
    expect(call.targetWindowId).toBeUndefined();
    expect(call.includeProxy).toBe(true);
    expect(toastMock).toHaveBeenCalledWith('导入完成', expect.objectContaining({
      desc: expect.stringMatching(/包内原环境名.*Cookie 导入 12 · 过期 1 · 失败 1.*离线文件 9.*代理已复用绑定.*部分站点 Cookie 受设备绑定限制/)
    }));
  });

  it('ImportModal：切换 existing 模式显示目标下拉与默认不勾选的覆盖指纹配置', async () => {
    const rows = [makeWindow(1), makeWindow(3, { status: 'running' })];
    await renderLoaded({}, rows);
    fireEvent.click(screen.getByRole('button', { name: '导入配置' }));
    await screen.findByRole('dialog');

    fireEvent.click(screen.getByRole('radio', { name: '导入到已有环境' }));
    expect(screen.getByLabelText('目标环境')).toBeInTheDocument();
    const restoreCfg = screen.getByRole('checkbox', { name: '覆盖原环境指纹配置' });
    expect(restoreCfg).not.toBeChecked();

    const targetSelect = screen.getByLabelText('目标环境') as HTMLSelectElement;
    fireEvent.change(targetSelect, { target: { value: 'w3' } });
    expect(await screen.findByText(/正在运行，导入会被拒绝/)).toBeInTheDocument();

    fireEvent.change(targetSelect, { target: { value: 'w1' } });
    fireEvent.change(screen.getByLabelText(/加密口令/), { target: { value: 'strong-pass-123' } });
    fireEvent.change(screen.getByLabelText(/选择 \.whorl 加密包/), {
      target: { files: [new File(['bundle'], 'acct.whorl')] }
    });
    fireEvent.click(restoreCfg);
    fireEvent.click(screen.getByRole('button', { name: '开始导入' }));
    await waitFor(() => expect(apiMocks.importWindowBundle).toHaveBeenCalledTimes(1));
    expect(apiMocks.importWindowBundle.mock.calls[0][0]).toMatchObject({
      targetWindowId: 'w1', restoreConfig: true, includeProxy: true
    });
  });

  it('ExportModal：passwords 禁用且提示不可跨机，口令不一致/过短报错，批量复用同一口令且不残留', async () => {
    const rows = [makeWindow(1, { bookSyncSwitch: true, cookieSyncSwitch: true }), makeWindow(2, { cookieSyncSwitch: true })];
    apiMocks.defaultExportTypes.mockImplementation((w?: Record<string, unknown>) => {
      const out = ['bookmarks', 'history', 'tabs', 'cookies', 'indexeddb', 'storage', 'session'];
      if (w && w.bookSyncSwitch === false) return out.filter((t) => t !== 'bookmarks');
      return ['cookies'];
    });
    await renderLoaded({}, rows);
    fireEvent.click(screen.getByLabelText('导出环境'));
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('导出 2 个环境');

    const pwdBox = screen.getByRole('checkbox', { name: /密码\/表单/ });
    expect(pwdBox).toBeDisabled();
    expect(pwdBox).not.toBeChecked();
    expect(dialog).toHaveTextContent('受系统加密保护，不可跨机导出');
    expect(screen.getByRole('checkbox', { name: /包含代理配置与凭据/ })).toBeChecked();
    expect(dialog).toHaveTextContent('Argon2id + AES-256-GCM');
    expect(dialog).toHaveTextContent('临时静默启动无头内核读取明文 Cookie 后自动关闭');

    const passInput = screen.getByLabelText(/^加密口令/);
    const confirmInput = screen.getByLabelText(/^确认加密口令/);
    expect(passInput).toHaveAttribute('type', 'password');
    expect(passInput).toHaveAttribute('autocomplete', 'new-password');
    expect(confirmInput).toHaveAttribute('autocomplete', 'new-password');

    fireEvent.change(passInput, { target: { value: '1234567' } });
    fireEvent.change(confirmInput, { target: { value: '1234567' } });
    fireEvent.click(screen.getByRole('button', { name: '加密导出' }));
    expect(await screen.findByText('加密口令至少 8 个字符')).toBeInTheDocument();
    expect(apiMocks.exportWindowBundle).not.toHaveBeenCalled();

    fireEvent.change(passInput, { target: { value: 'strong-pass-123' } });
    fireEvent.change(confirmInput, { target: { value: 'strong-pass-456' } });
    fireEvent.click(screen.getByRole('button', { name: '加密导出' }));
    expect(await screen.findByText('两次输入的加密口令不一致')).toBeInTheDocument();
    expect(apiMocks.exportWindowBundle).not.toHaveBeenCalled();

    fireEvent.change(confirmInput, { target: { value: 'strong-pass-123' } });
    fireEvent.click(screen.getByRole('button', { name: '加密导出' }));
    await waitFor(() => expect(apiMocks.exportWindowBundle).toHaveBeenCalledTimes(2));
    expect(apiMocks.exportWindowBundle.mock.calls.map((c) => c[0])).toEqual(['w1', 'w2']);
    for (const call of apiMocks.exportWindowBundle.mock.calls) {
      expect(call[1]).toEqual(expect.objectContaining({ passphrase: 'strong-pass-123', includeProxy: true }));
    }
    await waitFor(() => expect(toastMock).toHaveBeenCalledWith('已导出 2 个 .whorl 加密包', expect.objectContaining({
      desc: expect.stringMatching(/Cookie 24 条.*包含代理 2\/2/)
    })), { timeout: 3000 });

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    fireEvent.click(screen.getByLabelText('导出环境'));
    await screen.findByRole('dialog');
    expect(screen.getByLabelText(/^加密口令/)).toHaveValue('');
    expect(screen.getByLabelText(/^确认加密口令/)).toHaveValue('');
  });

  it('200 条环境：分组下拉首屏非空、即时筛选 < 16ms、DOM 节点 < 600，且无幽灵过滤', async () => {
    const rows = Array.from({ length: 200 }, (_, i) =>
      makeWindow(i + 1, i === 77 ? { name: 'OnlyUnique77', groupId: 'g1', remark: '特殊备注' } : {})
    );
    await renderLoaded({}, rows);

    expect(screen.getByTestId('windows-summary')).toHaveTextContent('共 200 个隔离环境');

    const groupSelect = screen.getByLabelText('按分组筛选') as HTMLSelectElement;
    await waitFor(() => {
      expect(groupSelect.querySelectorAll('option').length).toBe(4);
    });
    expect(groupSelect.querySelectorAll('option')[0]).toHaveTextContent('全部分组');
    expect(groupSelect.textContent).toContain('电商广告');

    // 仅渲染虚拟窗口内的行，DOM 节点远低于 600
    const domCount = document.querySelectorAll('body *').length;
    expect(domCount).toBeLessThan(600);

    // 运行中置顶排序
    const firstRow = document.querySelector('[data-window-id]');
    expect(firstRow?.getAttribute('data-running')).toBe('true');

    const input = screen.getByLabelText('搜索环境');
    const durations: number[] = [];
    for (const text of ['OnlyUnique77', 'Env-010', 'Env']) {
      const t0 = performance.now();
      act(() => {
        fireEvent.change(input, { target: { value: text } });
      });
      durations.push(performance.now() - t0);
    }
    // 连续输入后按最终文本 Env 全量匹配
    expect(input).toHaveValue('Env');
    const bestMs = Math.min(...durations);
    expect(bestMs).toBeLessThan(16);

    // 精确筛选 OnlyUnique77 时行立即同步收敛（零防抖）
    act(() => {
      fireEvent.change(input, { target: { value: 'OnlyUnique77' } });
    });
    expect(document.querySelectorAll('[data-window-id]').length).toBe(1);
    expect(screen.getByText('OnlyUnique77')).toBeInTheDocument();

    // 切换到风险预警视图不残留旧输入以外的隐藏 DOM，清空后还原
    fireEvent.mouseDown(screen.getByRole('tab', { name: /风险预警/ }), { button: 0 });
    expect(document.querySelectorAll('[data-window-id]').length).toBe(0);
    fireEvent.click(screen.getByRole('button', { name: '清空搜索' }));
    fireEvent.mouseDown(screen.getByRole('tab', { name: /全部环境/ }), { button: 0 });
    expect(document.querySelectorAll('[data-window-id]').length).toBeGreaterThan(10);

    // initialQuery 兼容 + 卸载重挂无跨会话幽灵过滤
    cleanup();
    queryClient.clear();
    const second = await renderLoaded({ initialQuery: 'OnlyUnique77' }, rows);
    expect(document.querySelectorAll('[data-window-id]').length).toBe(1);
    second.rerenderWith({ initialQuery: '' });
    await waitFor(() => {
      expect(document.querySelectorAll('[data-window-id]').length).toBeGreaterThan(10);
    });
  });

  it('风险预警筛选包含注入已断 / 出口变化 / 代理异常，全部停止调用 api.stopAllWindows 并刷新', async () => {
    const rows = [
      makeWindow(1, { status: 'running', name: 'NormalRun' }),
      makeWindow(2, { name: 'InjLost', injectionLost: true, status: 'running' }),
      makeWindow(3, { status: 'stopped', name: 'RiskCount', risk: { count: 2, last: { from: 'US', to: 'DE' } } }),
      makeWindow(4, { name: 'ProxyErr', proxy: { id: 'p4', protocol: 'http', host: 'h', port: 80, status: 'error' } })
    ];
    const stoppedRows = rows.map((r) => ({ ...r, status: 'stopped' as const }));
    apiMocks.listWindows.mockReset();
    apiMocks.listWindows.mockResolvedValueOnce(rows).mockResolvedValue(stoppedRows);
    await renderLoaded();
    await screen.findByText('NormalRun');

    expect(screen.getByTestId('windows-summary')).toHaveTextContent('2 个运行中');
    const riskTab = screen.getByRole('tab', { name: '风险预警 (3)' });
    fireEvent.mouseDown(riskTab, { button: 0 });
    fireEvent.click(riskTab);

    await waitFor(() => {
      const ids = Array.from(document.querySelectorAll('[data-window-id]')).map((el) => el.getAttribute('data-window-id'));
      expect(ids.sort()).toEqual(['w2', 'w3', 'w4']);
    });
    expect(screen.getByText('注入已断')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '出口变化 2' })).toBeInTheDocument();

    const stopAllBtn = screen.getByRole('button', { name: '全部停止' });
    expect(stopAllBtn).toBeEnabled();
    fireEvent.click(stopAllBtn);
    await waitFor(() => expect(apiMocks.stopAllWindows).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByTestId('windows-summary')).toHaveTextContent('0 个运行中'));
  });

  it('勾选批量操作浮条：仅在勾选时出现，支持批量打开/关闭/取消选择', async () => {
    const rows = [makeWindow(1), makeWindow(2), makeWindow(3)];
    await renderLoaded({}, rows);

    expect(screen.queryByRole('region', { name: '批量操作' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('checkbox', { name: '选择 Env-001' }));
    fireEvent.click(screen.getByRole('checkbox', { name: '选择 Env-002' }));

    const bar = await screen.findByRole('region', { name: '批量操作' });
    expect(bar).toHaveTextContent('已选 2 个');
    expect(screen.getByTestId('selected-count')).toHaveTextContent('2');

    fireEvent.click(screen.getByRole('button', { name: '重置指纹' }));
    expect(await screen.findByRole('dialog')).toHaveTextContent('重置指纹');
    expect(screen.getByRole('dialog')).toHaveTextContent('2 个窗口');
    fireEvent.keyDown(document.activeElement || document.body, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: '关闭' }));
    await waitFor(() => {
      expect(apiMocks.closeWindow).toHaveBeenCalledTimes(2);
    });
    expect(apiMocks.closeWindow).toHaveBeenCalledWith('w1');
    expect(apiMocks.closeWindow).toHaveBeenCalledWith('w2');
    await waitFor(() => {
      expect(screen.queryByRole('region', { name: '批量操作' })).not.toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole('checkbox', { name: '选择 Env-003' }));
    expect(await screen.findByRole('region', { name: '批量操作' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '取消选择' }));
    expect(screen.queryByRole('region', { name: '批量操作' })).not.toBeInTheDocument();
  });

  it('IP 归属地变化通知使用 risk-<id>-<at> 去重键，同一会话同一事件只弹一次', async () => {
    const at = '2026-12-05T18:20:00.000Z';
    const makeRiskRows = (lastAt = at) => [
      makeWindow(1, { name: 'RiskA', risk: { count: 1, last: { from: 'US', to: 'JP', at: lastAt } } }),
      makeWindow(2, { name: 'RiskB', risk: { count: 1, last: { from: 'US', to: 'DE', at: lastAt } } }),
      makeWindow(3, { name: 'NoNotify', ipChangeNoticeSwitch: false, risk: { count: 1, last: { from: 'US', to: 'FR', at: lastAt } } })
    ];

    apiMocks.listWindows.mockResolvedValue(makeRiskRows());
    await renderLoaded({}, makeRiskRows());
    await screen.findByText('RiskA');

    const riskCalls1 = toastMock.mock.calls.filter((c) => c[0] === 'IP 归属地变化');
    expect(riskCalls1).toHaveLength(2);
    expect(riskCalls1[0][1].dedupeKey).toBe(`risk-w1-${at}`);
    expect(riskCalls1[1][1].dedupeKey).toBe(`risk-w2-${at}`);

    // 模拟刷新 / 缓存失效重新拉取：同一 last.at 不再重复弹
    await act(async () => {
      await queryClient.invalidateQueries({ queryKey: ['windows'] });
    });
    await waitFor(() => expect(apiMocks.listWindows.mock.calls.length).toBeGreaterThanOrEqual(2));
    expect(toastMock.mock.calls.filter((c) => c[0] === 'IP 归属地变化')).toHaveLength(2);

    // 新的变化时间产生新 dedupeKey，允许再次提醒
    apiMocks.listWindows.mockResolvedValue(makeRiskRows('2026-12-06T01:00:00.000Z'));
    await act(async () => {
      await queryClient.invalidateQueries({ queryKey: ['windows'] });
    });
    await waitFor(() => {
      expect(toastMock.mock.calls.filter((c) => c[0] === 'IP 归属地变化')).toHaveLength(4);
    });
  });
});
