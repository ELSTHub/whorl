import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MotionConfig } from 'motion/react';
import type { ReactNode } from 'react';
import { TrashView, formatDeletedRelativeTime } from '../TrashView';
import { api } from '../../lib/api';
import { queryKeys } from '../../queries/keys';
import { message } from '../ui/message';
import type { WindowModel } from '../../lib/types';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), {
    success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn(), loading: vi.fn(), dismiss: vi.fn()
  }),
  messageError: (action: string, reason: unknown) => `${action}：${String(reason)}`
}));

vi.mock('../../lib/api', () => ({
  api: {
    listTrash: vi.fn(),
    listProxies: vi.fn(),
    restoreTrash: vi.fn(),
    purgeTrash: vi.fn(),
    emptyTrash: vi.fn()
  }
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;

const NOW = 1_800_000_000_000;

function fixtureTrash(): WindowModel[] {
  return [
    {
      id: 't1', name: '日本养号环境', remark: '乐天店铺主力', status: 'stopped',
      deletedAt: NOW - 25 * 60_000, profileBytes: 128 * 1024 * 1024,
      proxyId: 'px1',
      proxy: { id: 'px1', protocol: 'socks5', host: '203.0.113.88', port: 10808 }
    },
    {
      id: 't2', name: '美国广告号', remark: 'Meta 投放备用', status: 'stopped',
      deletedAt: NOW - 5 * 3600_000, profileBytes: 64 * 1024 * 1024,
      proxyId: 'px2',
      proxy: { id: 'px2', protocol: 'http', host: '198.51.100.7', port: 8000 }
    },
    {
      id: 't3', name: '直连测试窗口', remark: '', status: 'stopped',
      deletedAt: NOW - 2 * 86400_000, profileBytes: 32 * 1024 * 1024,
      proxyId: ''
    }
  ];
}

let trashItems: WindowModel[] = [];

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  render(
    <QueryClientProvider client={qc}>
      <MotionConfig reducedMotion="always" transition={{ duration: 0 }}>{ui}</MotionConfig>
    </QueryClientProvider>
  );
  return qc;
}

beforeEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.spyOn(Date, 'now').mockReturnValue(NOW);
  trashItems = fixtureTrash();
  mockedApi.listTrash.mockImplementation(() => Promise.resolve({
    items: trashItems.map((w) => ({ ...w })),
    total: trashItems.length,
    totalBytes: trashItems.reduce((s, w) => s + Number(w.profileBytes || 0), 0)
  }));
  mockedApi.listProxies.mockResolvedValue([]);
  mockedApi.restoreTrash.mockImplementation((ids: string[]) => {
    const restored = trashItems.filter((w) => ids.includes(w.id)).map((w) => ({ ...w, deletedAt: 0 }));
    trashItems = trashItems.filter((w) => !ids.includes(w.id));
    return Promise.resolve({ restored, restoredIds: restored.map((w) => w.id), failed: [], count: restored.length });
  });
  mockedApi.purgeTrash.mockImplementation((ids: string[]) => {
    const victims = trashItems.filter((w) => ids.includes(w.id));
    trashItems = trashItems.filter((w) => !ids.includes(w.id));
    return Promise.resolve({
      purgedIds: victims.map((w) => w.id),
      freedBytes: victims.reduce((s, w) => s + Number(w.profileBytes || 0), 0),
      failed: [],
      count: victims.length
    });
  });
  mockedApi.emptyTrash.mockImplementation(() => {
    const victims = trashItems;
    trashItems = [];
    return Promise.resolve({
      purgedIds: victims.map((w) => w.id),
      freedBytes: victims.reduce((s, w) => s + Number(w.profileBytes || 0), 0),
      failed: [],
      count: victims.length
    });
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('TrashView 独立回收站页面', () => {
  it('空态展示「回收站为空」与说明、返回按钮，且「清空回收站」禁用', async () => {
    trashItems = [];
    const onBack = vi.fn();
    wrap(<TrashView onBack={onBack} />);

    expect(await screen.findByText('回收站为空')).toBeInTheDocument();
    expect(screen.getByText('删除的窗口会压缩暂存在这里，保留 Cookie 与指纹，随时可以恢复。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '清空回收站' })).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: '返回窗口列表' }));
    expect(onBack).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: '← 返回窗口列表' }));
    expect(onBack).toHaveBeenCalledTimes(2);
  });

  it('列表展示原备注、完整代理、相对删除时间与体积，且无保留策略下拉', async () => {
    wrap(<TrashView onBack={vi.fn()} />);

    expect(await screen.findByText('日本养号环境')).toBeInTheDocument();
    expect(screen.getByText('乐天店铺主力')).toBeInTheDocument();
    expect(screen.getByText('SOCKS5 · 203.0.113.88:10808')).toBeInTheDocument();
    expect(screen.getByText('HTTP · 198.51.100.7:8000')).toBeInTheDocument();
    expect(screen.getByText('跟随全局网络设置')).toBeInTheDocument();
    expect(screen.getByText('25 分钟前')).toBeInTheDocument();
    expect(screen.getByText('5 小时前')).toBeInTheDocument();
    expect(screen.getByText('2 天前')).toBeInTheDocument();
    expect(screen.getByText('128.0 MB')).toBeInTheDocument();
    expect(screen.getByText('总占用 224.0 MB')).toBeInTheDocument();
    const overview = screen.getByLabelText('回收站概览');
    expect(overview.textContent).toContain('已暂存');
    expect(within(overview).getByText(/个窗口（压缩存储）/)).toBeInTheDocument();

    expect(screen.queryByText(/保留策略/)).toBeNull();
    expect(screen.queryByText(/天后提示|自动清理|临期|即将到期/)).toBeNull();
    expect(screen.queryByRole('combobox')).toBeNull();
  });

  it('搜索框按名称、备注、代理实时前端过滤', async () => {
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');

    const input = screen.getByPlaceholderText('搜索回收站窗口…');
    fireEvent.change(input, { target: { value: 'Meta' } });
    expect(screen.getByText('美国广告号')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText('日本养号环境')).not.toBeInTheDocument());

    fireEvent.change(input, { target: { value: '198.51.100.7' } });
    expect(screen.getByText('美国广告号')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText('直连测试窗口')).not.toBeInTheDocument());

    fireEvent.change(input, { target: { value: '不存在的词' } });
    expect(await screen.findByText('没有符合搜索条件的已删窗口')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '清除搜索条件' }));
    expect(await screen.findByText('日本养号环境')).toBeInTheDocument();
    expect(screen.getByText('美国广告号')).toBeInTheDocument();
  });

  it('单条恢复调用 restoreTrash 并刷新列表', async () => {
    const { message: toast } = await import('../ui/message');
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');

    fireEvent.click(screen.getByRole('button', { name: '恢复 日本养号环境' }));
    await waitFor(() => expect(mockedApi.restoreTrash).toHaveBeenCalledWith(['t1']));
    await waitFor(() => expect(screen.queryByText('日本养号环境')).not.toBeInTheDocument());
    expect(screen.getByText('美国广告号')).toBeInTheDocument();
    expect(toast.success).toHaveBeenCalledWith(expect.stringContaining('已恢复'));
  });

  it('恢复失败显示后端原因，不显示成功', async () => {
    mockedApi.restoreTrash.mockResolvedValueOnce({
      restored: [], restoredIds: [], count: 0, failed: [{ id: 't1', error: '压缩包损坏' }]
    });
    wrap(<TrashView onBack={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: '恢复 日本养号环境' }));
    expect(await screen.findByText('压缩包损坏')).toBeInTheDocument();
    expect(message.error).toHaveBeenCalledWith(expect.stringContaining('压缩包损坏'));
    expect(message.success).not.toHaveBeenCalled();
  });

  it('恢复命中零项时提示窗口已不在回收站', async () => {
    mockedApi.restoreTrash.mockResolvedValueOnce({ restored: [], restoredIds: [], count: 0, failed: [] });
    wrap(<TrashView onBack={vi.fn()} />);
    fireEvent.click(await screen.findByRole('button', { name: '恢复 日本养号环境' }));
    await waitFor(() => expect(message.warning).toHaveBeenCalledWith(expect.stringContaining('已不在回收站')));
    expect(message.success).not.toHaveBeenCalled();
  });

  it('批量恢复部分失败时保留失败项选中状态并逐项显示原因', async () => {
    mockedApi.restoreTrash.mockImplementationOnce(async () => ({
      restored: trashItems.splice(0, 1), restoredIds: ['t1'], count: 1,
      failed: [{ id: 't2', error: '压缩包损坏' }, { id: 't3', error: '目标目录已存在' }]
    }));
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');
    fireEvent.click(screen.getByLabelText('全选回收站窗口'));
    fireEvent.click(screen.getByRole('button', { name: '恢复选中' }));
    expect(await screen.findByText('压缩包损坏')).toBeInTheDocument();
    expect(screen.getByText('目标目录已存在')).toBeInTheDocument();
    expect(screen.getByLabelText('选择 美国广告号')).toBeChecked();
    expect(message.warning).toHaveBeenCalledWith(expect.stringContaining('已恢复 1 个窗口，2 个失败：压缩包损坏'));
    expect(message.success).not.toHaveBeenCalled();
  });

  it('勾选与全选后出现已选汇总栏，支持批量恢复选中', async () => {
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');

    fireEvent.click(screen.getByLabelText('选择 日本养号环境'));
    fireEvent.click(screen.getByLabelText('选择 美国广告号'));
    expect(screen.getByText(/已选/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '恢复选中' }));
    await waitFor(() => expect(mockedApi.restoreTrash).toHaveBeenCalledWith(['t1', 't2']));
    await waitFor(() => expect(screen.queryByText('日本养号环境')).not.toBeInTheDocument());
    expect(screen.getByText('直连测试窗口')).toBeInTheDocument();
  });

  it('单条彻底删除需二次确认，展示预计释放空间与不可恢复提示，取消不执行', async () => {
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');

    fireEvent.click(screen.getByRole('button', { name: '彻底删除 日本养号环境' }));
    const dialog = await screen.findByRole('dialog', { name: '彻底删除「日本养号环境」？' });
    expect(dialog).toHaveTextContent('预计释放空间');
    expect(dialog).toHaveTextContent('128.0 MB');
    expect(dialog).toHaveTextContent('永久删除本地 Profile 目录，不可恢复');

    fireEvent.click(within(dialog).getByRole('button', { name: '取消' }));
    expect(mockedApi.purgeTrash).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: '彻底删除 日本养号环境' }));
    const dialog2 = await screen.findByRole('dialog', { name: '彻底删除「日本养号环境」？' });
    fireEvent.click(within(dialog2).getByRole('button', { name: '彻底删除' }));

    await waitFor(() => expect(mockedApi.purgeTrash).toHaveBeenCalledWith(['t1']));
    expect(mockedApi.emptyTrash).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByText('日本养号环境')).not.toBeInTheDocument());
  });

  it('批量彻底删除弹确认框并调用 purgeTrash 选中的 ids', async () => {
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');

    fireEvent.click(screen.getByLabelText('全选回收站窗口'));
    fireEvent.click(screen.getByRole('button', { name: '彻底删除' }));

    const dialog = await screen.findByRole('dialog', { name: '彻底删除选中的 3 个窗口？' });
    expect(dialog).toHaveTextContent('224.0 MB');
    fireEvent.click(within(dialog).getByRole('button', { name: '彻底删除 3 项' }));

    await waitFor(() => expect(mockedApi.purgeTrash).toHaveBeenCalledWith(['t1', 't2', 't3']));
    expect(mockedApi.emptyTrash).not.toHaveBeenCalled();
    expect(await screen.findByText('回收站为空')).toBeInTheDocument();
  });

  it('清空只删除弹窗打开时的快照，刷新后新增的窗口不会被删除', async () => {
    const { message: toast } = await import('../ui/message');
    const qc = wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');

    fireEvent.click(screen.getByRole('button', { name: '清空回收站' }));
    const dialog = await screen.findByRole('dialog', { name: '清空回收站？' });
    trashItems.push({ ...trashItems[0], id: 't4', name: '刚移入的窗口' });
    await act(async () => { await qc.invalidateQueries({ queryKey: queryKeys.trash.all }); });
    expect(await screen.findByLabelText('选择 刚移入的窗口')).toBeInTheDocument();
    expect(dialog).not.toHaveTextContent('刚移入的窗口');
    expect(dialog).toHaveTextContent('下列 3 个窗口');
    expect(dialog).toHaveTextContent('预计释放空间');
    expect(dialog).toHaveTextContent('224.0 MB');

    fireEvent.click(within(dialog).getByRole('button', { name: '确认清空' }));
    await waitFor(() => expect(mockedApi.purgeTrash).toHaveBeenCalledWith(['t1', 't2', 't3']));
    expect(mockedApi.emptyTrash).not.toHaveBeenCalled();
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith(expect.stringContaining('224.0 MB')));
    expect(trashItems.map((w) => w.id)).toEqual(['t4']);
    expect(toast.success).not.toHaveBeenCalledWith(expect.stringContaining('已清空回收站'));
  });

  it('清理部分失败时显示对应窗口的失败原因', async () => {
    mockedApi.purgeTrash.mockResolvedValueOnce({
      purgedIds: ['t1', 't3'], count: 2, freedBytes: 10, failed: [{ id: 't2', error: '文件被占用' }]
    });
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');
    fireEvent.click(screen.getByRole('button', { name: '清空回收站' }));
    fireEvent.click(await screen.findByRole('button', { name: '确认清空' }));
    expect(await screen.findByText('文件被占用')).toBeInTheDocument();
    const alert = screen.getByRole('alert');
    expect(alert).toHaveAttribute('aria-live', 'assertive');
    expect(alert).toHaveTextContent('文件被占用');
    expect(message.warning).toHaveBeenCalledWith(expect.stringContaining('1 个失败：文件被占用'));
    expect(message.success).not.toHaveBeenCalled();
  });

  it('回收站搜索无匹配时通过 polite LiveStatus 区域播报', async () => {
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');
    fireEvent.change(screen.getByPlaceholderText(/搜索/), { target: { value: '无匹配项xyz' } });
    await waitFor(() => {
      const status = screen.getByRole('status');
      expect(status).toHaveAttribute('aria-live', 'polite');
      expect(status).toHaveTextContent('没有符合搜索条件的已删窗口');
    });
  });

  it('formatDeletedRelativeTime 覆盖刚刚 / 分钟 / 小时 / 天边界', () => {
    expect(formatDeletedRelativeTime(undefined, NOW)).toBe('刚刚');
    expect(formatDeletedRelativeTime(NOW - 30_000, NOW)).toBe('刚刚');
    expect(formatDeletedRelativeTime(NOW - 3 * 60_000, NOW)).toBe('3 分钟前');
    expect(formatDeletedRelativeTime(NOW - 2 * 3600_000, NOW)).toBe('2 小时前');
    expect(formatDeletedRelativeTime(NOW - 3 * 86400_000, NOW)).toBe('3 天前');
  });

  it('无障碍结构：暴露 h1 与 5 列 ARIA 表格语义', async () => {
    wrap(<TrashView onBack={vi.fn()} />);
    await screen.findByText('日本养号环境');

    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
    const table = screen.getByRole('table', { name: '回收站窗口列表' });
    expect(table).toHaveAttribute('aria-colcount', '5');
    expect(table).toHaveAttribute('aria-rowcount', '4');

    const rowgroups = table.querySelectorAll(':scope > [role="rowgroup"]');
    expect(rowgroups).toHaveLength(2);

    const headers = screen.getAllByRole('columnheader');
    expect(headers).toHaveLength(5);

    const rows = screen.getAllByRole('row');
    expect(rows).toHaveLength(4);
    expect(rows[0]).toHaveAttribute('aria-rowindex', '1');
    expect(rows[1]).toHaveAttribute('aria-rowindex', '2');
    expect(rows[2]).toHaveAttribute('aria-rowindex', '3');
    expect(rows[3]).toHaveAttribute('aria-rowindex', '4');

    for (const row of rows.slice(1)) {
      expect(row.querySelectorAll(':scope > [role="cell"]')).toHaveLength(5);
    }
  });
});
