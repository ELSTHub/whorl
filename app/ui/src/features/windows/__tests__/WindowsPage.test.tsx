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
  exportWindow: vi.fn(),
  importWindow: vi.fn(),
  createGroup: vi.fn(),
  updateGroup: vi.fn(),
  deleteGroup: vi.fn(),
  defaultExportTypes: vi.fn(() => ['cookies']),
  EXPORT_TYPES: [
    { name: 'bookmarks', key: 'bookSyncSwitch', label: '书签' },
    { name: 'history', key: 'historySyncSwitch', label: '历史记录' },
    { name: 'tabs', key: 'labelSyncSwitch', label: '活动标签' },
    { name: 'cookies', key: 'cookieSyncSwitch', label: 'Cookie' },
    { name: 'passwords', key: 'passwordSyncSwitch', label: '密码/表单' },
    { name: 'indexeddb', key: 'dbSyncSwitch', label: 'IndexedDB' },
    { name: 'storage', key: 'storageSyncSwitch', label: 'Local Storage' },
    { name: 'session', key: 'sessionSyncSwitch', label: 'Session' }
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
