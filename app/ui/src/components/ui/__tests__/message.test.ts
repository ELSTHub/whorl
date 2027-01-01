import { beforeEach, describe, expect, it, vi } from 'vitest';

const sonnerMock = vi.hoisted(() => ({
  success: vi.fn(),
  error: vi.fn(),
  info: vi.fn(),
  warning: vi.fn(),
  loading: vi.fn(),
  dismiss: vi.fn()
}));

vi.mock('sonner', () => ({
  toast: sonnerMock
}));

import { message, messageError } from '../message';

describe('公共 message：强制单行短提示', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('传入 description 也会被剥离，绝不产生第二行副标题', () => {
    message.success('商店扩展已安装', { description: '篡改猴 (Tampermonkey) v5.3.3' });
    expect(sonnerMock.success).toHaveBeenCalledWith('商店扩展已安装', {});

    message.error('打开失败', { id: 12, duration: 5000, description: '尚未安装内核' } as Parameters<typeof message.error>[1]);
    expect(sonnerMock.error).toHaveBeenCalledWith('打开失败', { id: 12, duration: 5000 });
  });

  it('文案中的换行与多余空白被压成单行，超长内容截断到 80 字以内', () => {
    message.info('已保存\n\n  「窗口01」   并生效');
    const [arg] = sonnerMock.info.mock.calls[0];
    expect(arg).toBe('已保存 「窗口01」 并生效');
    expect(arg).not.toContain('\n');

    message.error('很长的错误'.repeat(30));
    const [errArg] = sonnerMock.error.mock.calls[0];
    expect(errArg.length).toBeLessThanOrEqual(80);
  });

  it('含 action 的交互提示强制设置 duration: Infinity 与 closeButton: true，普通提示保持原有时长', () => {
    const onUndo = vi.fn();
    message.success('已移入回收站「美西店铺」', {
      action: { label: '撤销', onClick: onUndo }
    });
    expect(sonnerMock.success).toHaveBeenCalledWith('已移入回收站「美西店铺」', {
      action: { label: '撤销', onClick: onUndo },
      duration: Infinity,
      closeButton: true
    });

    const onDownload = vi.fn();
    message.error('打开失败：尚未安装浏览器内核', {
      id: 'open-1',
      duration: 6000,
      closeButton: false,
      action: { label: '去下载', onClick: onDownload }
    });
    expect(sonnerMock.error).toHaveBeenCalledWith('打开失败：尚未安装浏览器内核', {
      id: 'open-1',
      duration: Infinity,
      closeButton: true,
      action: { label: '去下载', onClick: onDownload }
    });

    message.warning('连接超时', { duration: 4000 });
    expect(sonnerMock.warning).toHaveBeenCalledWith('连接超时', { duration: 4000 });
  });

  it('messageError 生成单行「动作：原因」文案', () => {
    expect(messageError('安装失败', new Error('网络超时'))).toBe('安装失败：网络超时');
    expect(messageError('安装失败', '')).toBe('安装失败');
  });
});
