import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { TemplatesModal } from '../TemplatesModal';
import { message } from '../ui/message';
import { api } from '../../lib/api';
import type { WindowModel, WindowTemplate } from '../../lib/types';

vi.mock('../ui/message', () => ({
  message: Object.assign(vi.fn(), {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
    loading: vi.fn(),
    dismiss: vi.fn()
  })
}));

vi.mock('../../lib/api', () => ({
  api: {
    listTemplates: vi.fn(),
    createTemplate: vi.fn(),
    updateTemplate: vi.fn(),
    deleteTemplate: vi.fn(),
    listWindows: vi.fn()
  },
  state: { mockMode: 'off', degraded: false },
  initHostConnection: vi.fn().mockResolvedValue(false)
}));

const mockedApi = api as unknown as Record<string, ReturnType<typeof vi.fn>>;

const seedTemplates: WindowTemplate[] = [
  {
    id: 'tpl_1',
    name: '日本店铺模板',
    description: '养号环境',
    osType: 'macos',
    screenPreset: '2560x1440',
    deviceCpu: 12,
    deviceMemory: 8,
    webRtc: 'webRtcDisabled',
    fingerprintNoise: true
  }
];

const seedWindows: WindowModel[] = [
  { id: 'w1', name: '东京主号', status: 'stopped' },
  { id: 'w2', name: '美西副号', status: 'stopped' }
];

function wrap(ui: ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

describe('TemplatesModal', () => {
  let items: WindowTemplate[];

  beforeEach(() => {
    cleanup();
    vi.clearAllMocks();
    items = seedTemplates.map((t) => ({ ...t }));
    mockedApi.listTemplates.mockImplementation(async () => ({ items: [...items], total: items.length }));
    mockedApi.listWindows.mockImplementation(async () => seedWindows);
    mockedApi.createTemplate.mockImplementation(async (body: Partial<WindowTemplate>) => {
      const created: WindowTemplate = {
        ...body,
        id: 'tpl_new_' + items.length,
        name: body.name || '新模板',
        description: body.description || ''
      };
      items = [...items, created];
      return created;
    });
    mockedApi.deleteTemplate.mockImplementation(async (id: string) => {
      items = items.filter((t) => t.id !== id);
      return { deleted: id };
    });
  });

  it('展示已存模板摘要，支持从已有窗口创建模板', async () => {
    wrap(<TemplatesModal open onClose={() => {}} onUseTemplate={() => {}} />);

    expect(await screen.findByText('日本店铺模板')).toBeInTheDocument();
    expect(screen.getByText(/macOS · 2560x1440 · 12核 · 8GB · WebRTC 禁用 · 噪声开/)).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('来源窗口'), { target: { value: 'w2' } });
    expect((screen.getByLabelText('模板名称') as HTMLInputElement).value).toBe('美西副号 模板');
    fireEvent.change(screen.getByLabelText('模板名称'), { target: { value: '  美西标准模板  ' } });
    fireEvent.change(screen.getByLabelText('模板描述'), { target: { value: '12核高配置' } });

    fireEvent.click(screen.getByRole('button', { name: /创建模板/ }));
    await waitFor(() => {
      expect(mockedApi.createTemplate).toHaveBeenCalledWith({
        fromWindowId: 'w2',
        name: '美西标准模板',
        description: '12核高配置'
      });
    });
    expect(message.success).toHaveBeenCalledWith('已保存模板');
    expect(await screen.findByText('美西标准模板')).toBeInTheDocument();
  });

  it('删除模板走独立 ConfirmModal 二次确认', async () => {
    wrap(<TemplatesModal open onClose={() => {}} onUseTemplate={() => {}} />);
    await screen.findByText('日本店铺模板');

    fireEvent.click(screen.getByRole('button', { name: '删除模板 日本店铺模板' }));
    const confirmDialog = await screen.findByRole('dialog', { name: '删除模板' });
    expect(within(confirmDialog).getByText(/确定删除模板「日本店铺模板」/)).toBeInTheDocument();
    expect(mockedApi.deleteTemplate).not.toHaveBeenCalled();

    fireEvent.click(within(confirmDialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '删除模板' })).toBeNull());
    expect(mockedApi.deleteTemplate).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: '删除模板 日本店铺模板' }));
    const confirmDialog2 = await screen.findByRole('dialog', { name: '删除模板' });
    fireEvent.click(within(confirmDialog2).getByRole('button', { name: '删除' }));
    await waitFor(() => expect(mockedApi.deleteTemplate).toHaveBeenCalledWith('tpl_1'));
    await waitFor(() => expect(screen.queryByText('日本店铺模板')).toBeNull());
  });

  it('点击「用此模板新建」触发 onUseTemplate 并关闭弹窗', async () => {
    const onClose = vi.fn();
    const onUseTemplate = vi.fn();
    wrap(<TemplatesModal open onClose={onClose} onUseTemplate={onUseTemplate} />);
    await screen.findByText('日本店铺模板');

    fireEvent.click(screen.getByRole('button', { name: '用此模板新建' }));
    expect(onUseTemplate).toHaveBeenCalledWith(expect.objectContaining({ id: 'tpl_1' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
