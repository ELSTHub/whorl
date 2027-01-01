import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MotionConfig } from 'motion/react';
import type { ReactNode } from 'react';
import { WindowsWorkbench } from '../WindowsWorkbench';
import { api } from '../../lib/api';
import { message } from '../ui/message';
import type { WindowModel } from '../../lib/types';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn(), loading: vi.fn(), dismiss: vi.fn() }),
  messageError: (action: string, reason: unknown) => `${action}：${String(reason)}`
}));

const hostMocks = vi.hoisted(() => ({
  restartBackend: vi.fn().mockResolvedValue({ ok: true })
}));

vi.mock('../../lib/host', () => ({
  restartBackend: hostMocks.restartBackend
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

let currentWindows: WindowModel[] = [];

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(
    <QueryClientProvider client={qc}>
      <MotionConfig reducedMotion="always" transition={{ duration: 0 }}>{ui}</MotionConfig>
    </QueryClientProvider>
  );
}

function openRowMenu(trigger: HTMLElement) {
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
}

function fixtureWindows(): WindowModel[] {
  return [
    {
      id: 'w1', name: '东京主号', remark: '住宅 IP 日常养号', status: 'running', running: true,
      seed: 998877, osType: 'windows', windowWidth: 1440, windowHeight: 900,
      proxyId: 'p1',
      proxy: { id: 'p1', protocol: 'socks5', host: '203.0.113.41', port: 10808, city: 'Tokyo', timezone: 'Asia/Tokyo' },
      expectedScreen: { width: 2048, height: 1152, devicePixelRatio: 1.25, physicalWidth: 2560, physicalHeight: 1440 }
    } as unknown as WindowModel,
    {
      id: 'w2', name: '美西店铺', remark: '跨境运营', status: 'stopped',
      seed: 112233, osType: 'macos', windowWidth: 1280, windowHeight: 800,
      proxyId: '', risk: { count: 2 },
      expectedScreen: { width: 1920, height: 1080, devicePixelRatio: 2, physicalWidth: 3840, physicalHeight: 2160 }
    } as unknown as WindowModel
  ];
}

describe('WindowsWorkbench 真实数据接线', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    currentWindows = fixtureWindows();
    mockedApi.listWindows.mockImplementation(() => Promise.resolve(currentWindows.map((w) => ({ ...w }))));
    mockedApi.listProxies.mockResolvedValue([]);
    mockedApi.getSettings.mockResolvedValue({ headless: false });
    mockedApi.listTrash.mockResolvedValue({ items: [], total: 0, totalBytes: 0 });
    mockedApi.restoreTrash.mockImplementation((ids: string[]) => Promise.resolve({
      restored: [], restoredIds: ids, failed: [], count: ids.length
    }));
    mockedApi.purgeTrash.mockResolvedValue({ purgedIds: [], freedBytes: 0, failed: [], count: 0 });
    mockedApi.emptyTrash.mockResolvedValue({ purgedIds: [], freedBytes: 0, failed: [], count: 0 });
    mockedApi.listTemplates.mockResolvedValue({ items: [], total: 0 });
    mockedApi.getWindowSimilarity.mockResolvedValue({
      totalWindows: 2, checkedPairs: 1, threshold: 0.85, highRiskPairs: [], maxSimilarity: 0
    });
    mockedApi.openWindow.mockImplementation((id: string) => {
      currentWindows = currentWindows.map((w) => (w.id === id ? { ...w, status: 'running' } : w));
      return Promise.resolve({ ok: true });
    });
    mockedApi.closeWindow.mockImplementation((id: string) => {
      currentWindows = currentWindows.map((w) => (w.id === id ? { ...w, status: 'stopped' } : w));
      return Promise.resolve({ ok: true });
    });
    mockedApi.deleteWindow.mockImplementation((id: string) => {
      currentWindows = currentWindows.filter((w) => w.id !== id);
      return Promise.resolve({ ok: true });
    });
  });

  it('展示代理、2K/4K 屏幕摘要与窗口尺寸，绝不展示 Seed，并在风险时显示出口变化芯片', async () => {
    const { container } = wrap(<WindowsWorkbench />);
    expect(await screen.findByText('东京主号')).toBeInTheDocument();
    expect(screen.getByText('SOCKS5 · 203.0.113.41:10808')).toBeInTheDocument();
    expect(screen.getByText('Windows · 2K 125%')).toBeInTheDocument();
    expect(screen.getByText('macOS · 4K 200%')).toBeInTheDocument();
    expect(screen.getByText('窗 1440×900')).toBeInTheDocument();
    expect(screen.getByText('跟随全局网络设置')).toBeInTheDocument();
    expect(screen.queryByText(/^直连/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '出口变化' })).toBeInTheDocument();
    expect(container.textContent).not.toContain('998877');
    expect(container.textContent?.toLowerCase()).not.toContain('seed');
  });

  it('支持搜索过滤与运行中筛选', async () => {
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    fireEvent.change(screen.getByLabelText('搜索窗口'), { target: { value: '美西' } });
    await waitFor(() => {
      expect(screen.queryByText('东京主号')).toBeNull();
      expect(screen.getByText('美西店铺')).toBeInTheDocument();
    });

    fireEvent.change(screen.getByLabelText('搜索窗口'), { target: { value: '' } });
    fireEvent.click(screen.getByRole('tab', { name: /运行中/ }));
    await waitFor(() => {
      expect(screen.getByText('东京主号')).toBeInTheDocument();
      expect(screen.queryByText('美西店铺')).toBeNull();
    });
  });

  it('行内编辑只提交备注，避免覆盖其他配置', async () => {
    mockedApi.updateWindow.mockResolvedValueOnce({ id: 'w1' });
    wrap(<WindowsWorkbench />);
    fireEvent.doubleClick(await screen.findByText('东京主号'));
    const input = screen.getByLabelText('编辑备注 东京主号');
    fireEvent.change(input, { target: { value: '  新备注  ' } });
    fireEvent.blur(input);
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledWith('w1', { remark: '新备注' }));
  });

  it('置顶按钮调用 updateWindow 并把置顶窗口排到最前', async () => {
    currentWindows = currentWindows.map((w, i) => ({ ...w, seq: i + 1 }));
    mockedApi.updateWindow.mockImplementation((id: string, patch: Record<string, unknown>) => {
      currentWindows = currentWindows.map((w) => (w.id === id ? { ...w, ...patch } : w));
      return Promise.resolve(currentWindows.find((w) => w.id === id));
    });
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    fireEvent.click(screen.getByRole('button', { name: '置顶 美西店铺' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledWith('w2', { pinned: true }));
    await waitFor(() => {
      const rows = screen.getAllByRole('button', { name: /拖拽排序/ });
      expect(rows.map((b) => b.getAttribute('aria-label'))).toEqual(['拖拽排序 美西店铺', '拖拽排序 东京主号']);
    });
  });

  it('拖拽手柄通过 Pointer 事件实时换位并提交 orderedIds', async () => {
    if (!window.PointerEvent) {
      (window as unknown as { PointerEvent: typeof MouseEvent }).PointerEvent = window.MouseEvent;
    }
    currentWindows = [
      { ...fixtureWindows()[1], id: 'w1', name: '窗口A', seq: 1 },
      { ...fixtureWindows()[1], id: 'w2', name: '窗口B', seq: 2 },
      { ...fixtureWindows()[1], id: 'w3', name: '窗口C', seq: 3 }
    ];
    mockedApi.updateWindow.mockImplementation((_id: string, patch: Record<string, unknown>) => {
      const ids = patch.orderedIds as string[];
      currentWindows = ids.map((id, i) => {
        const found = currentWindows.find((w) => w.id === id)!;
        return { ...found, seq: i + 1 };
      });
      return Promise.resolve(currentWindows[0]);
    });
    wrap(<WindowsWorkbench />);
    await screen.findByText('窗口A');

    ['w1', 'w2', 'w3'].forEach((id, i) => {
      document.querySelector(`[data-window-row="${id}"]`)!.getBoundingClientRect = () =>
        ({ top: i * 60, bottom: i * 60 + 58, height: 58, left: 0, right: 800, width: 800, x: 0, y: i * 60, toJSON: () => ({}) }) as DOMRect;
    });
    const rowA = document.querySelector('[data-window-row="w1"]')!;
    const rowC = document.querySelector('[data-window-row="w3"]')!;
    const handleA = screen.getByRole('button', { name: '拖拽排序 窗口A' });
    expect(handleA).not.toHaveAttribute('draggable');

    fireEvent.pointerDown(handleA, { button: 0, clientX: 10, clientY: 10 });
    fireEvent.pointerMove(window, { clientX: 10, clientY: 120 });
    await waitFor(() => {
      const ids = Array.from(document.querySelectorAll('[data-window-row]')).map((el) => el.getAttribute('data-window-row'));
      expect(ids).toEqual(['w2', 'w3', 'w1']);
    });
    fireEvent.pointerUp(window, { clientX: 10, clientY: 120 });

    await waitFor(() =>
      expect(mockedApi.updateWindow).toHaveBeenCalledWith('w1', { orderedIds: ['w2', 'w3', 'w1'] })
    );
    expect(rowA).toBeTruthy();
    expect(rowC).toBeTruthy();
  });

  it('排序保存中拒绝重入，失败时不播报成功', async () => {
    let rejectSave!: (reason: Error) => void;
    mockedApi.updateWindow.mockImplementationOnce(() => new Promise((_, reject) => { rejectSave = reject; }));
    wrap(<WindowsWorkbench />);
    const handle = await screen.findByRole('button', { name: '拖拽排序 东京主号' });
    fireEvent.keyDown(handle, { key: 'ArrowDown', altKey: true });
    fireEvent.keyDown(handle, { key: 'ArrowDown', altKey: true });
    expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('status')).not.toHaveTextContent('已将');
    rejectSave(new Error('保存失败'));
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('排序失败'));
    expect(message.error).toHaveBeenCalled();
  });

  it('空列表时展示创建引导空态', async () => {
    currentWindows = [];
    wrap(<WindowsWorkbench />);
    expect(await screen.findByText('还没有隔离浏览器窗口')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /创建第一个窗口/ })).toBeInTheDocument();
  });

  it('打开 / 关闭按钮调用 api.openWindow / api.closeWindow 并刷新列表', async () => {
    wrap(<WindowsWorkbench />);
    await screen.findByText('美西店铺');

    const findRowBtn = (rowName: string, btnText: string) =>
      screen.getAllByRole('button').find(
        (b) => b.textContent === btnText && b.closest('.grid')?.textContent?.includes(rowName)
      );

    fireEvent.click(findRowBtn('美西店铺', '打开')!);
    await waitFor(() => expect(mockedApi.openWindow).toHaveBeenCalledWith('w2'));
    await waitFor(() => expect(findRowBtn('美西店铺', '关闭')).toBeTruthy());

    fireEvent.click(findRowBtn('东京主号', '关闭')!);
    await waitFor(() => expect(mockedApi.closeWindow).toHaveBeenCalledWith('w1'));
  });

  it('出口时区旁刷新图标触发按出口对齐并提示结果', async () => {
    const { message: toast } = await import('../ui/message');
    mockedApi.riskCheck.mockResolvedValueOnce({
      checked: true, error: '', aligned: true, localeRepaired: false, restartRequired: false,
      declaredTimezone: 'America/Perth', declaredLocale: 'en-AU', exitTimezone: 'America/Perth', country: 'AU'
    } as never);
    wrap(<WindowsWorkbench />);
    await screen.findByText('美西店铺');
    fireEvent.click(screen.getByRole('button', { name: '按出口对齐时区与语言 美西店铺' }));
    await waitFor(() => expect(mockedApi.riskCheck).toHaveBeenCalledWith('w2', {
      force: true, align: true, overrideManual: true
    }));
    await waitFor(() => expect(toast.success).toHaveBeenCalledWith(
      expect.stringContaining('已按出口 IP 对齐'), expect.any(Object)
    ));
  });

  it('开启禁止切换代理与指纹时按出口对齐仍然可用', async () => {
    mockedApi.getSettings.mockResolvedValue({ headless: false, lockProxyFingerprint: true });
    mockedApi.riskCheck.mockResolvedValueOnce({
      checked: true, error: '', aligned: true, localeRepaired: false, restartRequired: false,
      declaredTimezone: 'Asia/Tokyo', declaredLocale: 'ja-JP', exitTimezone: 'Asia/Tokyo'
    } as never);
    wrap(<WindowsWorkbench />);
    const btn = await screen.findByRole('button', { name: '按出口对齐时区与语言 美西店铺' });
    expect(btn).not.toBeDisabled();
    fireEvent.click(btn);
    await waitFor(() => expect(mockedApi.riskCheck).toHaveBeenCalledWith('w2', {
      force: true, align: true, overrideManual: true
    }));
  });

  it('openWindow 超时但窗口实际已运行时按已打开收尾，不再报错', async () => {
    const { message: toast } = await import('../ui/message');
    mockedApi.openWindow.mockImplementationOnce((id: string) => {
      currentWindows = currentWindows.map((w) => (w.id === id ? { ...w, status: 'running' } : w));
      const err = Object.assign(new Error('请求超时（50s），请稍后重试或检查代理连通性'), { name: 'AbortError' });
      return Promise.reject(err);
    });
    wrap(<WindowsWorkbench />);
    await screen.findByText('美西店铺');
    const btn = screen.getAllByRole('button').find(
      (b) => b.textContent === '打开' && b.closest('.grid')?.textContent?.includes('美西店铺')
    );
    fireEvent.click(btn!);
    await waitFor(() => expect(toast.info).toHaveBeenCalledWith(
      expect.stringContaining('已在运行'),
      expect.any(Object)
    ), { timeout: 5000 });
    expect(toast.error).not.toHaveBeenCalled();
  });

  it('默认软删除移入回收站并弹出带「撤销」的提示', async () => {
    const { message: toast } = await import('../ui/message');
    mockedApi.deleteWindow.mockResolvedValueOnce({ deleted: 'w2', trashed: true, deletedAt: Date.now() });
    wrap(<WindowsWorkbench />);
    await screen.findByText('美西店铺');

    openRowMenu(screen.getByLabelText('更多操作 美西店铺'));
    fireEvent.click(await screen.findByRole('menuitem', { name: '删除窗口' }));

    const dialog = await screen.findByRole('dialog', { name: '移入回收站「美西店铺」？' });
    expect(dialog).toHaveTextContent('移入回收站「美西店铺」？');
    expect(dialog).toHaveTextContent('本地 Profile 将压缩暂存到回收站（保留 Cookie、登录态与指纹，跳过纯缓存以节省空间），随时可以恢复。');
    expect(dialog).not.toHaveTextContent('归档');
    expect(dialog).toHaveTextContent('跳过回收站，立即彻底删除（不可恢复）');
    expect(screen.getByLabelText('跳过回收站，立即彻底删除（不可恢复）')).not.toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: '移入回收站' }));

    await waitFor(() => expect(mockedApi.deleteWindow).toHaveBeenCalledWith('w2'));
    expect(mockedApi.closeWindow).not.toHaveBeenCalled();
    expect(toast.success).toHaveBeenCalledWith(
      expect.stringContaining('已移入回收站'),
      expect.objectContaining({ action: expect.objectContaining({ label: '撤销' }) })
    );
    const successCall = (toast.success as ReturnType<typeof vi.fn>).mock.calls.find(
      (c) => String(c[0]).includes('已移入回收站')
    )!;
    const opts = successCall[1] as { duration?: number; action: { onClick: () => void } };
    expect(opts.duration).toBeUndefined();
    opts.action.onClick();
    await waitFor(() => expect(mockedApi.restoreTrash).toHaveBeenCalledWith(['w2']));
  });

  it.each([
    { failed: [{ id: 'w2', error: '压缩包损坏' }], level: 'error', reason: '压缩包损坏' },
    { failed: [], level: 'warning', reason: '已不在回收站中' }
  ] as const)('撤销未恢复窗口时正确提示 $reason', async ({ failed, level, reason }) => {
    mockedApi.deleteWindow.mockResolvedValueOnce({ deleted: 'w2', trashed: true, deletedAt: Date.now() });
    mockedApi.restoreTrash.mockResolvedValueOnce({ restored: [], restoredIds: [], count: 0, failed });
    wrap(<WindowsWorkbench />);
    openRowMenu(await screen.findByLabelText('更多操作 美西店铺'));
    fireEvent.click(await screen.findByRole('menuitem', { name: '删除窗口' }));
    fireEvent.click(await screen.findByRole('button', { name: '移入回收站' }));
    await waitFor(() => expect(message.success).toHaveBeenCalledWith(
      expect.stringContaining('已移入回收站'), expect.any(Object)
    ));
    const opts = vi.mocked(message.success).mock.calls.find(([title]) => String(title).includes('已移入回收站'))![1];
    const action = opts?.action;
    if (!action || typeof action !== 'object' || !('onClick' in action)) throw new Error('缺少撤销操作');
    render(<button onClick={action.onClick}>撤销删除</button>);
    fireEvent.click(screen.getByRole('button', { name: '撤销删除' }));
    await waitFor(() => expect(message[level]).toHaveBeenCalledWith(expect.stringContaining(reason)));
    expect(message.success).not.toHaveBeenCalledWith(expect.stringContaining('已恢复'));
  });

  it('勾选跳过回收站后切为彻底删除，运行中窗口先停止再永久删除并提示单行结果', async () => {
    mockedApi.deleteWindow.mockResolvedValueOnce({ deleted: 'w1', profileRemoved: true, profileBytes: 0 });
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    openRowMenu(screen.getByLabelText('更多操作 东京主号'));
    fireEvent.click(await screen.findByRole('menuitem', { name: '删除窗口' }));

    const dialog = await screen.findByRole('dialog', { name: '移入回收站「东京主号」？' });
    expect(dialog).toHaveTextContent('将先停止浏览器进程');
    fireEvent.click(screen.getByLabelText('跳过回收站，立即彻底删除（不可恢复）'));
    expect(await screen.findByText('彻底删除「东京主号」？')).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: '彻底删除「东京主号」？' })).toHaveTextContent(
      '将永久删除窗口记录与本地 Profile 数据，不保留任何归档或备份，操作不可恢复。'
    );
    fireEvent.click(screen.getByRole('button', { name: '停止并彻底删除' }));

    await waitFor(() => expect(mockedApi.deleteWindow).toHaveBeenCalledWith('w1', { permanent: true }));
    expect(mockedApi.closeWindow).toHaveBeenCalledWith('w1');
    expect(mockedApi.closeWindow.mock.invocationCallOrder[0]).toBeLessThan(mockedApi.deleteWindow.mock.invocationCallOrder[0]);
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '彻底删除「东京主号」？' })).not.toBeInTheDocument());
    expect(screen.queryByRole('dialog', { name: /已删除窗口记录/ })).not.toBeInTheDocument();
    expect(message.success).toHaveBeenCalledWith('已彻底删除「东京主号」');
    expect(message.warning).not.toHaveBeenCalled();
  });

  it.each([
    [{ archiveError: '磁盘已满', profileRemoved: true }, 'warning', '归档失败：磁盘已满'],
    [{ archived: '/archives/w2.tar.gz', profileRemoved: false, profileError: '目录被占用' }, 'warning', '目录清理失败：目录被占用'],
    [{ archived: '', profileRemoved: false }, 'success', '已彻底删除「美西店铺」'],
    [{ archivePath: '/archives/w2.tar.gz', profileRemoved: true }, 'success', '已彻底删除「美西店铺」']
  ] as const)('彻底删除后不弹旧结果框，改用单行消息反馈 %o', async (result, level, expectedText) => {
    mockedApi.deleteWindow.mockResolvedValueOnce({ deleted: 'w2', ...result });
    wrap(<WindowsWorkbench />);
    openRowMenu(await screen.findByLabelText('更多操作 美西店铺'));
    fireEvent.click(await screen.findByRole('menuitem', { name: '删除窗口' }));
    fireEvent.click(screen.getByLabelText('跳过回收站，立即彻底删除（不可恢复）'));
    fireEvent.click(screen.getByRole('button', { name: '彻底删除' }));
    await waitFor(() => expect(message[level]).toHaveBeenCalledWith(expect.stringContaining(expectedText)));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '彻底删除「美西店铺」？' })).not.toBeInTheDocument());
    expect(screen.queryByRole('dialog', { name: /已删除窗口记录/ })).not.toBeInTheDocument();
    expect(mockedApi.closeWindow).not.toHaveBeenCalled();
    if (!('archiveError' in result)) {
      expect(message.warning).not.toHaveBeenCalledWith(expect.stringContaining('归档失败'));
    }
  });

  it('工具栏「回收站」按钮位于导入备份与新建窗口之间，点击后整区切换为独立回收站视图', async () => {
    mockedApi.listTrash.mockResolvedValue({ items: [], total: 0, totalBytes: 0 });
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    expect(screen.getByRole('button', { name: '导入备份' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新建窗口' })).toBeInTheDocument();
    const trashBtn = screen.getByRole('button', { name: /回收站/ });
    fireEvent.click(trashBtn);

    expect(await screen.findByText('回收站为空')).toBeInTheDocument();
    expect(screen.queryByText('东京主号')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '新建窗口' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '导入备份' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '← 返回窗口列表' }));
    expect(await screen.findByText('东京主号')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新建窗口' })).toBeInTheDocument();
  });

  it('无内核打开窗口时弹出简洁提示与「去下载」跳转动作，不暴露 CLI 长文', async () => {
    const { message: toast } = await import('../ui/message');
    const onOpenKernelSetup = vi.fn();
    const cliHelp =
      '未找到指纹内核（chrome.exe）。请按以下任一方式提供：\n' +
      '1) whorl kernel install\n2) 设置 WHORL_KERNEL\n3) cargo run --manifest-path app/core-rs/Cargo.toml -- kernel install（见 SETUP.md）';
    mockedApi.openWindow.mockRejectedValueOnce(Object.assign(new Error(cliHelp), { code: 'kernel_not_found', status: 500 }));

    wrap(<WindowsWorkbench onOpenKernelSetup={onOpenKernelSetup} />);
    await screen.findByText('美西店铺');

    const openBtn = screen.getAllByRole('button').find(
      (b) => b.textContent === '打开' && b.closest('.grid')?.textContent?.includes('美西店铺')
    )!;
    fireEvent.click(openBtn);

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(
      '打开「美西店铺」失败：尚未安装浏览器内核',
      expect.objectContaining({
        action: expect.objectContaining({ label: '去下载' })
      })
    ));

    const calls = (toast.error as ReturnType<typeof vi.fn>).mock.calls;
    const lastOpts = calls[calls.length - 1]?.[1] as { duration?: number; action?: { label: string; onClick: () => void } };
    expect(lastOpts.duration).toBeUndefined();
    expect(lastOpts.action?.label).toBe('去下载');
    lastOpts.action?.onClick();
    expect(onOpenKernelSetup).toHaveBeenCalledTimes(1);
    expect(JSON.stringify(calls)).not.toContain('cargo run');
    expect(JSON.stringify(calls)).not.toContain('SETUP.md');
  });

  it('未传 onOpenKernelSetup 时缺内核提示仍可正常展示且不附带 action', async () => {
    const { message: toast } = await import('../ui/message');
    mockedApi.openWindow.mockRejectedValueOnce(new Error('未配置内核路径（KernelPath 为空）'));

    wrap(<WindowsWorkbench />);
    await screen.findByText('美西店铺');

    const openBtn = screen.getAllByRole('button').find(
      (b) => b.textContent === '打开' && b.closest('.grid')?.textContent?.includes('美西店铺')
    )!;
    fireEvent.click(openBtn);

    await waitFor(() => expect(toast.error).toHaveBeenCalled());
    const calls = (toast.error as ReturnType<typeof vi.fn>).mock.calls;
    const lastOpts = calls[calls.length - 1]?.[1] as Record<string, unknown>;
    expect(calls[calls.length - 1]?.[0]).toContain('尚未安装浏览器内核');
    expect('action' in lastOpts).toBe(false);
    expect(lastOpts.duration).toBe(6000);
  });

  it('普通打开失败错误走 formatApiError 并展示具体原因', async () => {
    const { message: toast } = await import('../ui/message');
    mockedApi.openWindow.mockRejectedValueOnce(new Error('代理握手失败'));

    wrap(<WindowsWorkbench />);
    await screen.findByText('美西店铺');

    const openBtn = screen.getAllByRole('button').find(
      (b) => b.textContent === '打开' && b.closest('.grid')?.textContent?.includes('美西店铺')
    )!;
    fireEvent.click(openBtn);

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(
      '打开「美西店铺」失败：代理握手失败',
      expect.objectContaining({ duration: 5000 })
    ));
  });

  it('出口与上次不一致返回 409 时弹出二次确认，确认后带 confirmExitChange 重新打开', async () => {
    currentWindows = currentWindows.map((w) => (w.id === 'w2' ? { ...w, proxyId: 'px1' } : w));
    mockedApi.openWindow
      .mockRejectedValueOnce(Object.assign(new Error('出口 IP 发生变化'), {
        status: 409,
        code: 'exit_change_confirm',
        body: { exitChange: { fromIp: '203.0.113.1', exitIp: '198.51.100.2', country: 'JP', type: 'ip_exit_changed' } }
      }))
      .mockImplementationOnce((id: string) => {
        currentWindows = currentWindows.map((w) => (w.id === id ? { ...w, status: 'running' } : w));
        return Promise.resolve({ ok: true });
      });

    wrap(<WindowsWorkbench />);
    await screen.findByText('美西店铺');
    const findRowBtn = (rowName: string, btnText: string) =>
      screen.getAllByRole('button').find(
        (b) => b.textContent === btnText && b.closest('.grid')?.textContent?.includes(rowName)
      );
    fireEvent.click(findRowBtn('美西店铺', '打开')!);

    expect(await screen.findByText('网络出口与上次使用不一致')).toBeTruthy();
    expect(screen.getByText(/203\.0\.113\.1/)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '对齐并打开' }));

    await waitFor(() => expect(mockedApi.openWindow).toHaveBeenLastCalledWith('w2', { confirmExitChange: true }));
    await waitFor(() => expect(findRowBtn('美西店铺', '关闭')).toBeTruthy());
  });

  it('老窗口未开噪声时展示「未开噪声」胶囊并在点击时打开该窗口编辑', async () => {
    currentWindows = [
      { ...fixtureWindows()[0], id: 'w-legacy', name: '老窗口', fingerprintNoise: false },
      { ...fixtureWindows()[1], id: 'w-new', name: '新窗口', fingerprintNoise: true }
    ];
    const onEditWindow = vi.fn();
    wrap(<WindowsWorkbench onEditWindow={onEditWindow} />);
    await screen.findByText('老窗口');

    const pill = screen.getByRole('button', { name: '未开噪声' });
    expect(pill).toHaveAttribute(
      'title',
      '旧版创建的窗口未开启指纹噪声，多窗并发易关联；已登录重要账号建议保持原样，其他窗口可在「编辑窗口 → 高级选项 → 内核能力」中手动开启'
    );
    expect(pill.closest('[role="cell"]')?.textContent).toContain('窗 1440×900');

    fireEvent.click(pill);
    expect(onEditWindow).toHaveBeenCalledTimes(1);
    expect(onEditWindow.mock.calls[0][0]).toMatchObject({ id: 'w-legacy', fingerprintNoise: false });
  });

  it('未传 onEditWindow 时点击「未开噪声」直接打开本地编辑弹窗', async () => {
    currentWindows = [{ ...fixtureWindows()[0], id: 'w-legacy', fingerprintNoise: false }];
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');
    fireEvent.click(screen.getByRole('button', { name: '未开噪声' }));
    const dialog = await screen.findByRole('dialog', { name: '编辑窗口' });
    expect(dialog).toBeInTheDocument();
  });

  it('已开噪声、本机硬件模式、本地字体白名单、miniblink 或未填 fingerprintNoise 时不展示「未开噪声」', async () => {
    const base = fixtureWindows()[0];
    currentWindows = [
      { ...base, id: 'w1', name: '已开噪声', fingerprintNoise: true },
      { ...base, id: 'w2', name: '本机硬件', fingerprintNoise: false, hideMediaDevices: true },
      { ...base, id: 'w3', name: '字体白名单', fingerprintNoise: false, allowedLocalFonts: ['Arial'] },
      { ...base, id: 'w4', name: 'MiniBlink', fingerprintNoise: false, coreType: 'miniblink' },
      { ...base, id: 'w5', name: '未填字段', fingerprintNoise: undefined }
    ];
    wrap(<WindowsWorkbench />);
    await screen.findByText('MiniBlink');
    expect(screen.getByText('已开噪声')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '未开噪声' })).not.toBeInTheDocument();
  });

  it('工具栏「相似度检查」与「模板」按钮打开对应弹窗', async () => {
    mockedApi.listTemplates.mockResolvedValue({
      items: [{ id: 'tpl_1', name: '预置模板', osType: 'windows' }],
      total: 1
    });
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    fireEvent.click(screen.getByRole('button', { name: '相似度检查' }));
    expect(await screen.findByRole('dialog', { name: '相似度检查' })).toBeInTheDocument();
    await waitFor(() => expect(mockedApi.getWindowSimilarity).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('button', { name: '关闭相似度检查' }));

    fireEvent.click(screen.getByRole('button', { name: '模板' }));
    expect(await screen.findByRole('dialog', { name: '窗口模板' })).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: '用此模板新建' }));
    const formDialog = await screen.findByRole('dialog', { name: '新建窗口' });
    expect(formDialog).toBeInTheDocument();
  });

  it('行操作菜单支持键盘打开、方向键导航与 Escape 恢复焦点至触发按钮', async () => {
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    const trigger = screen.getByRole('button', { name: '更多操作 东京主号' });
    trigger.focus();
    expect(trigger).toHaveFocus();

    fireEvent.keyDown(trigger, { key: 'Enter' });
    const menu = await screen.findByRole('menu');
    expect(menu).toBeInTheDocument();

    const firstItem = screen.getByRole('menuitem', { name: '编辑窗口' });
    const secondItem = screen.getByRole('menuitem', { name: '编辑备注' });
    await waitFor(() => expect(menu.contains(document.activeElement)).toBe(true));

    fireEvent.keyDown(document.activeElement || menu, { key: 'ArrowDown' });
    await waitFor(() => expect([firstItem, secondItem]).toContain(document.activeElement));

    fireEvent.keyDown(document.activeElement || menu, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it('行菜单「上移 / 下移」在首尾正确禁用，并支持单点排序与置顶边界切换', async () => {
    currentWindows = [
      { ...fixtureWindows()[1], id: 'w1', name: '窗口A', seq: 1, pinned: true },
      { ...fixtureWindows()[1], id: 'w2', name: '窗口B', seq: 2, pinned: false },
      { ...fixtureWindows()[1], id: 'w3', name: '窗口C', seq: 3, pinned: false }
    ];
    mockedApi.updateWindow.mockImplementation((id: string, patch: Record<string, unknown>) => {
      if (Array.isArray(patch.orderedIds)) {
        const ids = patch.orderedIds as string[];
        currentWindows = ids.map((itemId, i) => {
          const found = currentWindows.find((w) => w.id === itemId)!;
          return { ...found, seq: i + 1, ...(itemId === id && typeof patch.pinned === 'boolean' ? { pinned: patch.pinned } : {}) };
        });
      } else {
        currentWindows = currentWindows.map((w) => (w.id === id ? { ...w, ...patch } : w));
      }
      return Promise.resolve(currentWindows.find((w) => w.id === id));
    });

    wrap(<WindowsWorkbench />);
    await screen.findByText('窗口A');

    // 首行禁用「上移」，启用「下移」
    openRowMenu(screen.getByRole('button', { name: '更多操作 窗口A' }));
    const moveUpFirst = await screen.findByRole('menuitem', { name: '上移' });
    const moveDownFirst = screen.getByRole('menuitem', { name: '下移' });
    expect(moveUpFirst).toHaveAttribute('aria-disabled', 'true');
    expect(moveDownFirst).not.toHaveAttribute('aria-disabled', 'true');

    // 置顶的窗口A下移跨过未置顶的窗口B时同步取消置顶并更新顺序
    fireEvent.click(moveDownFirst);
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledWith('w1', { pinned: false, orderedIds: ['w2', 'w1', 'w3'] }));
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('已将「窗口A」移至第 2 位（共 3 项）'));

    // 末行禁用「下移」，启用「上移」
    openRowMenu(screen.getByRole('button', { name: '更多操作 窗口C' }));
    const moveUpLast = await screen.findByRole('menuitem', { name: '上移' });
    const moveDownLast = screen.getByRole('menuitem', { name: '下移' });
    expect(moveDownLast).toHaveAttribute('aria-disabled', 'true');
    expect(moveUpLast).not.toHaveAttribute('aria-disabled', 'true');

    fireEvent.click(moveUpLast);
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledWith('w3', { orderedIds: ['w2', 'w3', 'w1'] }));
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('已将「窗口C」移至第 2 位（共 3 项）'));
  });

  it('拖拽手柄支持键盘抓取模式与 Alt+方向键排序，并保持焦点与状态播报', async () => {
    currentWindows = [
      { ...fixtureWindows()[1], id: 'w1', name: '窗口A', seq: 1 },
      { ...fixtureWindows()[1], id: 'w2', name: '窗口B', seq: 2 },
      { ...fixtureWindows()[1], id: 'w3', name: '窗口C', seq: 3 }
    ];
    mockedApi.updateWindow.mockImplementation((_id: string, patch: Record<string, unknown>) => {
      if (Array.isArray(patch.orderedIds)) {
        const ids = patch.orderedIds as string[];
        currentWindows = ids.map((itemId, i) => {
          const found = currentWindows.find((w) => w.id === itemId)!;
          return { ...found, seq: i + 1 };
        });
      }
      return Promise.resolve(currentWindows[0]);
    });

    wrap(<WindowsWorkbench />);
    await screen.findByText('窗口A');

    const handleA = screen.getByRole('button', { name: '拖拽排序 窗口A' });
    handleA.focus();
    expect(handleA).toHaveAttribute('aria-pressed', 'false');

    // Space 进入抓取模式
    fireEvent.keyDown(handleA, { key: ' ' });
    expect(handleA).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('status')).toHaveTextContent('已抓取「窗口A」');

    // ArrowDown 下移一位并保持焦点在窗口A的手柄上
    fireEvent.keyDown(handleA, { key: 'ArrowDown' });
    await waitFor(() =>
      expect(mockedApi.updateWindow).toHaveBeenCalledWith('w1', { orderedIds: ['w2', 'w1', 'w3'] })
    );
    await waitFor(() => {
      const ids = Array.from(document.querySelectorAll('[data-window-row]')).map((el) =>
        el.getAttribute('data-window-row')
      );
      expect(ids).toEqual(['w2', 'w1', 'w3']);
    });
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('已将「窗口A」移至第 2 位（共 3 项）'));
    await waitFor(() => expect(screen.getByRole('button', { name: '拖拽排序 窗口A' })).toHaveFocus());

    // Escape 退出抓取模式
    fireEvent.keyDown(screen.getByRole('button', { name: '拖拽排序 窗口A' }), { key: 'Escape' });
    expect(screen.getByRole('button', { name: '拖拽排序 窗口A' })).toHaveAttribute('aria-pressed', 'false');

    // Alt+ArrowUp 直接上移回第 1 位
    fireEvent.keyDown(screen.getByRole('button', { name: '拖拽排序 窗口A' }), { key: 'ArrowUp', altKey: true });
    await waitFor(() =>
      expect(mockedApi.updateWindow).toHaveBeenCalledWith('w1', { orderedIds: ['w1', 'w2', 'w3'] })
    );
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('已将「窗口A」移至第 1 位（共 3 项）'));
    await waitFor(() => expect(screen.getByRole('button', { name: '拖拽排序 窗口A' })).toHaveFocus());
  });

  it('行菜单「编辑备注」聚焦输入框，Enter 提交与 Escape 取消后恢复焦点到菜单触发按钮', async () => {
    mockedApi.updateWindow.mockResolvedValue({ id: 'w1' });
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    const trigger = screen.getByRole('button', { name: '更多操作 东京主号' });
    openRowMenu(trigger);
    fireEvent.click(await screen.findByRole('menuitem', { name: '编辑备注' }));

    const input = await screen.findByLabelText('编辑备注 东京主号');
    await waitFor(() => expect(input).toHaveFocus());

    // Escape 取消编辑不提交并恢复焦点到触发按钮
    fireEvent.keyDown(input, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByLabelText('编辑备注 东京主号')).not.toBeInTheDocument());
    expect(mockedApi.updateWindow).not.toHaveBeenCalled();
    await waitFor(() => expect(trigger).toHaveFocus());

    // 再次通过菜单进入编辑并按 Enter 提交
    openRowMenu(trigger);
    fireEvent.click(await screen.findByRole('menuitem', { name: '编辑备注' }));
    const input2 = await screen.findByLabelText('编辑备注 东京主号');
    await waitFor(() => expect(input2).toHaveFocus());

    fireEvent.change(input2, { target: { value: '键盘更新备注' } });
    fireEvent.keyDown(input2, { key: 'Enter' });
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledWith('w1', { remark: '键盘更新备注' }));
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it('无障碍结构：暴露唯一 h1、命名列表区域与完整 ARIA 表格语义', async () => {
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    const h1s = screen.getAllByRole('heading', { level: 1 });
    expect(h1s).toHaveLength(1);
    expect(screen.getByRole('region', { name: '浏览器窗口列表' })).toBeInTheDocument();

    const table = screen.getByRole('table', { name: '浏览器窗口列表' });
    expect(table).toHaveAttribute('aria-colcount', '4');
    expect(table).toHaveAttribute('aria-rowcount', '3');

    const rowgroups = table.querySelectorAll(':scope > [role="rowgroup"]');
    expect(rowgroups).toHaveLength(2);

    const headers = screen.getAllByRole('columnheader');
    expect(headers.map((h) => h.textContent)).toEqual(['状态与名称', '网络与出口', '环境摘要', '操作']);

    const rows = screen.getAllByRole('row');
    expect(rows).toHaveLength(3);
    expect(rows[0]).toHaveAttribute('aria-rowindex', '1');
    expect(rows[1]).toHaveAttribute('aria-rowindex', '2');
    expect(rows[2]).toHaveAttribute('aria-rowindex', '3');

    // Every data row has 4 direct role="cell" children
    expect(rows[1].querySelectorAll(':scope > [role="cell"]')).toHaveLength(4);
    expect(rows[2].querySelectorAll(':scope > [role="cell"]')).toHaveLength(4);
  });

  it('状态指示器暴露 img 角色与非颜色形状差异，扩展按钮 aria-label 以可见文本开头', async () => {
    currentWindows = [
      { ...fixtureWindows()[0], id: 'w1', name: '东京主号', status: 'running', running: true, pluginAll: true },
      { ...fixtureWindows()[1], id: 'w2', name: '美西店铺', status: 'stopped', running: false, pluginAll: false, pluginId: [] }
    ];
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    const runningDot = screen.getByRole('img', { name: '运行中' });
    const stoppedDot = screen.getByRole('img', { name: '已停止' });
    expect(runningDot.style.background).toContain('var(--w-running)');
    expect(stoppedDot.style.background).toBe('transparent');
    expect(stoppedDot.style.border).toContain('var(--w-stopped)');

    expect(screen.getByRole('button', { name: '扩展 全部，管理 东京主号' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '扩展 0，管理 美西店铺' })).toBeInTheDocument();
  });

  it('无匹配筛选结果时通过 polite LiveStatus 区域播报空态', async () => {
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    const search = screen.getByPlaceholderText(/搜索/);
    fireEvent.change(search, { target: { value: '不存在的关键词xyz' } });

    await waitFor(() => {
      const statuses = screen.getAllByRole('status');
      expect(statuses.some((el) => el.getAttribute('aria-live') === 'polite' && el.textContent?.includes('没有符合筛选条件的窗口'))).toBe(true);
    });
  });

  it('受控 trashOpen 与 onTrashOpenChange 由父组件托管回收站切换', async () => {
    mockedApi.listTrash.mockResolvedValue({ items: [], total: 0, totalBytes: 0 });
    const onTrashOpenChange = vi.fn();

    const { rerender } = wrap(<WindowsWorkbench trashOpen={false} onTrashOpenChange={onTrashOpenChange} />);
    await screen.findByText('东京主号');

    fireEvent.click(screen.getByRole('button', { name: /回收站/ }));
    expect(onTrashOpenChange).toHaveBeenCalledWith(true);
    // 受控模式下未更新 prop 时仍留在窗口列表
    expect(screen.getByText('东京主号')).toBeInTheDocument();

    const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
    rerender(
      <QueryClientProvider client={qc}>
        <MotionConfig reducedMotion="always" transition={{ duration: 0 }}>
          <WindowsWorkbench trashOpen={true} onTrashOpenChange={onTrashOpenChange} />
        </MotionConfig>
      </QueryClientProvider>
    );

    expect(await screen.findByText('回收站为空')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '← 返回窗口列表' }));
    expect(onTrashOpenChange).toHaveBeenCalledWith(false);
  });

  it('状态筛选 tablist 支持 roving tabIndex、方向键切换并与 tabpanel 建立 aria-controls 关联', async () => {
    wrap(<WindowsWorkbench />);
    await screen.findByText('东京主号');

    const tablist = screen.getByRole('tablist', { name: '窗口状态筛选' });
    expect(tablist).toBeInTheDocument();

    const allTab = screen.getByRole('tab', { name: /全部/ });
    const runningTab = screen.getByRole('tab', { name: /运行中/ });
    const panel = screen.getByRole('tabpanel');

    expect(allTab).toHaveAttribute('aria-selected', 'true');
    expect(runningTab).toHaveAttribute('aria-selected', 'false');
    expect(allTab).toHaveAttribute('aria-controls', panel.id);
    expect(panel).toHaveAttribute('aria-labelledby', allTab.id);

    // Entering the tablist via Tab focuses the active tab and establishes roving tabIndex
    fireEvent.focus(allTab);
    await waitFor(() => {
      expect(allTab).toHaveAttribute('tabindex', '0');
      expect(runningTab).toHaveAttribute('tabindex', '-1');
    });

    fireEvent.keyDown(allTab, { key: 'ArrowRight' });

    await waitFor(() => {
      expect(runningTab).toHaveAttribute('aria-selected', 'true');
      expect(runningTab).toHaveAttribute('tabindex', '0');
      expect(allTab).toHaveAttribute('tabindex', '-1');
      expect(screen.getByText('东京主号')).toBeInTheDocument();
      expect(screen.queryByText('美西店铺')).toBeNull();
    });

    const runningPanel = screen.getByRole('tabpanel');
    expect(runningTab).toHaveAttribute('aria-controls', runningPanel.id);
    expect(runningPanel).toHaveAttribute('aria-labelledby', runningTab.id);

    fireEvent.keyDown(runningTab, { key: 'ArrowLeft' });

    await waitFor(() => {
      expect(allTab).toHaveAttribute('aria-selected', 'true');
      expect(allTab).toHaveAttribute('tabindex', '0');
      expect(runningTab).toHaveAttribute('tabindex', '-1');
      expect(screen.getByText('美西店铺')).toBeInTheDocument();
    });
  });
});
