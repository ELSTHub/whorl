import { useState, type ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { AnimatePresence } from 'motion/react';
import { ConfirmModal } from '../ConfirmModal';
import { WindowFormModal } from '../WindowFormModal';
import { TemplatesModal } from '../TemplatesModal';
import { SimilarityModal } from '../SimilarityModal';
import { KernelUpgradeModal } from '../KernelUpgradeModal';
import { WindowExtensionsModal } from '../WindowExtensionsModal';
import { BundleModal, KernelOnboardingModal, RiskCheckModal } from '../SecondaryModals';
import { ExtensionsView } from '../ExtensionsView';
import { TrashView } from '../TrashView';
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '../ui/Dialog';
import { api } from '../../lib/api';
import type { WindowModel } from '../../lib/types';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
    loading: vi.fn(() => 1),
    dismiss: vi.fn()
  })
}));

vi.mock('../../lib/api', () => ({
  api: {
    listWindows: vi.fn(),
    listTemplates: vi.fn(),
    listProxies: vi.fn(),
    listTrash: vi.fn(),
    getSettings: vi.fn(),
    getWindowSimilarity: vi.fn(),
    riskCheck: vi.fn(),
    getWindow: vi.fn(),
    kernelVersions: vi.fn(),
    kernelDownload: vi.fn(),
    kernelDownloadStatus: vi.fn(),
    kernelDownloadCancel: vi.fn(),
    exportWindowBundle: vi.fn(),
    extensions: {
      list: vi.fn(),
      getSettings: vi.fn(),
      openStoreBrowser: vi.fn()
    }
  },
  state: { mockMode: 'off', degraded: false },
  initHostConnection: vi.fn().mockResolvedValue(false)
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>> & {
  extensions: Record<string, ReturnType<typeof vi.fn>>;
};

const sampleWindow: WindowModel = {
  id: 'w-a11y-1',
  name: '无障碍测试窗口',
  status: 'stopped',
  osType: 'windows',
  timezone: 'Asia/Tokyo',
  languageView: 'ja-JP',
  deletedAt: Date.now() - 60_000,
  profileBytes: 64 * 1024 * 1024
};

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return <QueryClientProvider client={qc}>{ui}</QueryClientProvider>;
}

function assertAccessibleDialog(dialog: HTMLElement, expectedTitle: string, expectDescription: boolean) {
  expect(dialog).toHaveAttribute('role', 'dialog');
  expect(dialog).toHaveAttribute('aria-modal', 'true');
  expect(dialog).not.toHaveAttribute('aria-label');

  const labelledBy = dialog.getAttribute('aria-labelledby');
  expect(labelledBy).toBeTruthy();
  const titleEl = document.getElementById(labelledBy!);
  expect(titleEl).toBeTruthy();
  expect(titleEl?.textContent).toContain(expectedTitle);

  const describedBy = dialog.getAttribute('aria-describedby');
  if (expectDescription) {
    expect(describedBy).toBeTruthy();
    const descEl = document.getElementById(describedBy!);
    expect(descEl).toBeTruthy();
    expect(descEl?.textContent?.trim().length).toBeGreaterThan(0);
  } else {
    expect(describedBy).toBeNull();
  }
}

describe('11 个弹窗 Radix Dialog 无障碍与键盘交互', () => {
  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    mockedApi.listWindows.mockResolvedValue([sampleWindow]);
    mockedApi.listTemplates.mockResolvedValue({ items: [], total: 0 });
    mockedApi.listProxies.mockResolvedValue([]);
    mockedApi.listTrash.mockResolvedValue({ items: [sampleWindow], total: 1, totalBytes: sampleWindow.profileBytes });
    mockedApi.getSettings.mockResolvedValue({ headless: false, lockProxyFingerprint: false });
    mockedApi.getWindowSimilarity.mockResolvedValue({
      totalWindows: 1,
      checkedPairs: 0,
      threshold: 0.85,
      maxSimilarity: 0,
      highRiskPairs: []
    });
    mockedApi.riskCheck.mockResolvedValue({ checked: true, exitIp: '1.2.3.4', timezoneMatch: true, localeMatch: true });
    mockedApi.getWindow.mockResolvedValue(sampleWindow);
    mockedApi.kernelVersions.mockResolvedValue([]);
    mockedApi.extensions.list.mockResolvedValue([]);
    mockedApi.extensions.getSettings.mockResolvedValue({ developerMode: false });
  });

  afterEach(() => {
    cleanup();
  });

  it('ConfirmModal 绑定 aria-labelledby / aria-describedby，支持 Escape 关闭，busy 时阻止 Escape', async () => {
    let resolveConfirm!: () => void;
    const onClose = vi.fn();
    const onConfirm = vi.fn(() => new Promise<void>((r) => { resolveConfirm = r; }));

    render(
      <ConfirmModal
        open
        title="确认执行操作"
        description="执行后将应用变更"
        onClose={onClose}
        onConfirm={onConfirm}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '确认执行操作' });
    assertAccessibleDialog(dialog, '确认执行操作', true);
    expect(dialog.contains(document.activeElement)).toBe(true);

    // 触发 busy 状态后 Escape 不应关闭
    fireEvent.click(screen.getByRole('button', { name: '确定' }));
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(onClose).not.toHaveBeenCalled();

    resolveConfirm();
    await waitFor(() => expect(screen.getByRole('button', { name: '取消' })).toBeEnabled());

    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('ConfirmModal 无 description 时省略 aria-describedby', () => {
    render(<ConfirmModal open title="无描述确认" onClose={() => {}} onConfirm={() => {}} />);
    const dialog = screen.getByRole('dialog', { name: '无描述确认' });
    assertAccessibleDialog(dialog, '无描述确认', false);
  });

  it('WindowFormModal 聚焦弹窗内元素，且嵌套 ConfirmModal 按 Escape 仅关闭子弹窗', async () => {
    const onClose = vi.fn();
    render(wrap(<WindowFormModal open onClose={onClose} />));

    const parentDialog = screen.getByRole('dialog', { name: '新建窗口' });
    assertAccessibleDialog(parentDialog, '新建窗口', true);
    expect(parentDialog.contains(document.activeElement)).toBe(true);

    // 打开高级选项 -> 内核能力 -> 触发嵌套 ConfirmModal
    fireEvent.click(screen.getByRole('button', { name: /高级选项/ }));
    fireEvent.click(screen.getByRole('button', { name: '内核能力' }));
    fireEvent.click(screen.getByRole('checkbox', { name: '使用宿主 GPU' }));

    const childDialog = await screen.findByRole('dialog', { name: '确认开启「使用宿主 GPU」？' });
    assertAccessibleDialog(childDialog, '确认开启「使用宿主 GPU」？', true);
    expect(childDialog.contains(document.activeElement)).toBe(true);

    // 按 Escape 只关闭子弹窗，父弹窗保持打开
    fireEvent.keyDown(childDialog, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '确认开启「使用宿主 GPU」？' })).toBeNull());
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog', { name: '新建窗口' })).toBeInTheDocument();

    // 再按 Escape 关闭父弹窗
    fireEvent.keyDown(screen.getByRole('dialog', { name: '新建窗口' }), { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('5 个原不支持 Escape 的弹窗现均支持 Escape 关闭与完整 ARIA 关联', async () => {
    // 1. TemplatesModal
    const onCloseTemplates = vi.fn();
    const r1 = render(wrap(<TemplatesModal open onClose={onCloseTemplates} onUseTemplate={() => {}} />));
    const d1 = screen.getByRole('dialog', { name: '窗口模板' });
    assertAccessibleDialog(d1, '窗口模板', true);
    expect(d1.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(d1, { key: 'Escape' });
    expect(onCloseTemplates).toHaveBeenCalledTimes(1);
    r1.unmount();

    // 2. SimilarityModal
    const onCloseSim = vi.fn();
    const r2 = render(wrap(<SimilarityModal open onClose={onCloseSim} />));
    const d2 = screen.getByRole('dialog', { name: '相似度检查' });
    assertAccessibleDialog(d2, '相似度检查', true);
    expect(d2.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(d2, { key: 'Escape' });
    expect(onCloseSim).toHaveBeenCalledTimes(1);
    r2.unmount();

    // 3. KernelOnboardingModal
    const onCloseOnboard = vi.fn();
    const r3 = render(wrap(<KernelOnboardingModal open onClose={onCloseOnboard} />));
    const d3 = screen.getByRole('dialog', { name: '安装浏览器内核' });
    assertAccessibleDialog(d3, '安装浏览器内核', true);
    expect(d3.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(d3, { key: 'Escape' });
    expect(onCloseOnboard).toHaveBeenCalledTimes(1);
    r3.unmount();

    // 4. RiskCheckModal
    const onCloseRisk = vi.fn();
    const r4 = render(wrap(<RiskCheckModal target={sampleWindow} onClose={onCloseRisk} />));
    const d4 = screen.getByRole('dialog', { name: '出口 IP 与时区核验' });
    assertAccessibleDialog(d4, '出口 IP 与时区核验', true);
    expect(d4.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(d4, { key: 'Escape' });
    expect(onCloseRisk).toHaveBeenCalledTimes(1);
    r4.unmount();

    // 5. BundleModal
    const onCloseBundle = vi.fn();
    const r5 = render(wrap(<BundleModal mode="export" targetWindow={sampleWindow} onClose={onCloseBundle} />));
    const d5 = screen.getByRole('dialog', { name: '导出加密备份 (.whorl)' });
    assertAccessibleDialog(d5, '导出加密备份 (.whorl)', true);
    expect(d5.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(d5, { key: 'Escape' });
    expect(onCloseBundle).toHaveBeenCalledTimes(1);
    r5.unmount();
  });

  it('KernelUpgradeModal 与 WindowExtensionsModal 支持 ARIA 关联、聚焦与 Escape 关闭', () => {
    const onCloseUpgrade = vi.fn();
    const r1 = render(wrap(<KernelUpgradeModal open targetVersion="159.0.8154.113" onClose={onCloseUpgrade} />));
    const d1 = screen.getByRole('dialog', { name: '升级浏览器内核' });
    assertAccessibleDialog(d1, '升级浏览器内核', true);
    expect(d1.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(d1, { key: 'Escape' });
    expect(onCloseUpgrade).toHaveBeenCalledTimes(1);
    r1.unmount();

    const onCloseExt = vi.fn();
    const r2 = render(wrap(<WindowExtensionsModal window={sampleWindow} onClose={onCloseExt} />));
    const d2 = screen.getByRole('dialog', { name: '扩展管理' });
    assertAccessibleDialog(d2, '扩展管理', true);
    expect(d2.contains(document.activeElement)).toBe(true);
    fireEvent.keyDown(d2, { key: 'Escape' });
    expect(onCloseExt).toHaveBeenCalledTimes(1);
    r2.unmount();
  });

  it('内联弹窗 ImportExtensionModal（ExtensionsView）支持聚焦、Escape 关闭并恢复触发按钮焦点', async () => {
    render(wrap(<ExtensionsView />));
    const trigger = await screen.findByRole('button', { name: '导入扩展' });
    trigger.focus();
    fireEvent.click(trigger);

    const dialog = await screen.findByRole('dialog', { name: '导入扩展' });
    assertAccessibleDialog(dialog, '导入扩展', false);
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(dialog, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '导入扩展' })).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });

  it('内联弹窗 PermanentDeleteModal（TrashView）支持聚焦、Escape 关闭并恢复触发按钮焦点', async () => {
    render(wrap(<TrashView onBack={() => {}} />));
    const trigger = await screen.findByRole('button', { name: `彻底删除 ${sampleWindow.name}` });
    trigger.focus();
    fireEvent.click(trigger);

    const dialog = await screen.findByRole('dialog', { name: `彻底删除「${sampleWindow.name}」？` });
    assertAccessibleDialog(dialog, `彻底删除「${sampleWindow.name}」？`, true);
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(dialog, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog', { name: `彻底删除「${sampleWindow.name}」？` })).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });

  it('关闭任意弹窗后焦点自动返回触发按钮，且支持 forceMount + AnimatePresence 与 preventClose', async () => {
    function Harness() {
      const [open, setOpen] = useState(false);
      return (
        <div>
          <button type="button" onClick={() => setOpen(true)}>打开测试弹窗</button>
          <Dialog open={open} onOpenChange={setOpen}>
            <AnimatePresence>
              {open && (
                <DialogContent forceMount variant="v01" size="420">
                  <DialogTitle>动画测试弹窗</DialogTitle>
                  <DialogDescription>验证 forceMount 与焦点恢复</DialogDescription>
                </DialogContent>
              )}
            </AnimatePresence>
          </Dialog>
        </div>
      );
    }

    render(<Harness />);
    const trigger = screen.getByRole('button', { name: '打开测试弹窗' });
    trigger.focus();
    fireEvent.click(trigger);

    const dialog = await screen.findByRole('dialog', { name: '动画测试弹窗' });
    assertAccessibleDialog(dialog, '动画测试弹窗', true);
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(dialog, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '动画测试弹窗' })).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });
});
