import { describe, expect, it } from 'vitest';
import { formatApiError, formatUpdateError, isKernelMissingError } from '../format';

describe('isKernelMissingError 与 formatApiError', () => {
  const longCliHelp =
    '未找到指纹内核（chrome.exe）。请按以下任一方式提供：\n' +
    '  1) 运行 whorl kernel install 下载内核\n' +
    '  2) 设置环境变量 WHORL_KERNEL=/绝对路径/chrome.exe\n' +
    '  3) 运行 cargo run --manifest-path app/core-rs/Cargo.toml -- kernel install（详见 SETUP.md）';

  it('识别 kernel_not_found code、未找到指纹内核与 KernelPath 为空', () => {
    expect(isKernelMissingError({ code: 'kernel_not_found', message: 'no kernel' })).toBe(true);
    expect(isKernelMissingError({ body: { error: { code: 'kernel_not_found', message: 'x' } } })).toBe(true);
    expect(isKernelMissingError(new Error(longCliHelp))).toBe(true);
    expect(isKernelMissingError(new Error('未配置内核路径（KernelPath 为空）'))).toBe(true);
    expect(isKernelMissingError(new Error('代理连接超时'))).toBe(false);
    expect(isKernelMissingError(null)).toBe(false);
  });

  it('缺内核错误格式化为简洁桌面端提示，不泄露 cargo / WHORL_KERNEL / SETUP.md', () => {
    const err = Object.assign(new Error(longCliHelp), { code: 'kernel_not_found', status: 500 });
    const msg = formatApiError(err);
    expect(msg).toBe('未安装浏览器内核，请前往「设置 → 浏览器内核」下载');
    expect(msg).not.toContain('cargo');
    expect(msg).not.toContain('WHORL_KERNEL');
    expect(msg).not.toContain('SETUP.md');
  });

  it('普通错误仍原样返回 message', () => {
    expect(formatApiError(new Error('网络连接中断'))).toBe('网络连接中断');
  });
});

describe('formatUpdateError', () => {
  it('识别超时、拒绝连接、DNS、TLS 证书与代理失败', () => {
    expect(formatUpdateError('check_failed: timeout')).toBe('检查更新失败：连接超时');
    expect(
      formatUpdateError('check_failed: error sending request for url (https://github.com/ELSTHub/whorl/releases/latest/download/latest.json): operation timed out')
    ).toBe('检查更新失败：连接超时');
    expect(
      formatUpdateError('check_failed: error sending request for url (https://github.com/a/b): tcp connect error: Connection refused (os error 10061)')
    ).toBe('检查更新失败：连接被拒绝');
    expect(
      formatUpdateError('check_failed: error sending request for url (https://github.com/a/b): dns error: failed to lookup address information')
    ).toBe('检查更新失败：域名解析失败');
    expect(
      formatUpdateError('check_failed: error sending request for url (https://github.com/a/b): invalid peer certificate: UnknownIssuer (tls)')
    ).toBe('检查更新失败：TLS 证书校验失败');
    expect(
      formatUpdateError('check_failed: error sending request for url (https://github.com/a/b): proxy handshake failed')
    ).toBe('检查更新失败：代理连接失败');
  });

  it('未知原因剥离 URL 与 check_failed 前缀后给出简短摘要', () => {
    const out = formatUpdateError('check_failed: error sending request for url (https://github.com/ELSTHub/whorl/releases/latest/download/latest.json): HTTP status code 403');
    expect(out).toContain('检查更新失败');
    expect(out).toContain('403');
    expect(out).not.toContain('check_failed');
    expect(out).not.toContain('https://');
    expect(out).not.toContain('latest.json');
    expect(formatUpdateError('check_failed: ')).toContain('检查更新失败');
  });

  it('仅有 error sending request for url (...) 无更细 source 时回退为纯中文提示', () => {
    const out = formatUpdateError('check_failed: error sending request for url (https://github.com/ELSTHub/whorl/releases/latest/download/latest.json)');
    expect(out).toBe('检查更新失败，请检查网络或更新代理后重试');
    expect(out).not.toContain('error sending request');
    expect(out).not.toContain('http');

    const out2 = formatUpdateError('check_failed: error sending request');
    expect(out2).toBe('检查更新失败，请检查网络或更新代理后重试');
    expect(out2).not.toContain('error sending request');
  });
});
