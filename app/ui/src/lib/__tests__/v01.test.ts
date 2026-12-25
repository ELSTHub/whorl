import { describe, expect, it } from 'vitest';
import { parseProxyLine, parseProxyText } from '../parse-proxy';
import { formatScreenLabel, parseProxyPaste, splitVersionTag } from '../v01';

describe('parse-proxy 与代理粘贴解析', () => {
  it('parseProxyLine / parseProxyText 解析协议、鉴权与备注，拒绝非法端口', () => {
    const ok = parseProxyLine('socks5h://user:pa%40ss@203.0.113.10:10808 东京节点', 2);
    expect(ok.ok).toBe(true);
    if (ok.ok) {
      expect(ok.value.protocol).toBe('socks5');
      expect(ok.value.host).toBe('203.0.113.10');
      expect(ok.value.port).toBe(10808);
      expect(ok.value.account).toBe('user');
      expect(ok.value.password).toBe('pa@ss');
      expect(ok.value.remark).toBe('东京节点');
    }

    const text = parseProxyText('http://192.0.2.5:8080\nsocks5://1.2.3.4:99999\n\n# comment');
    expect(text.ok).toHaveLength(1);
    expect(text.failed).toHaveLength(1);
    expect(text.failed[0].reason).toContain('65535');
  });

  it('parseProxyPaste 支持 URL、host:port 与 host:port:user:pass 拆填', () => {
    expect(parseProxyPaste('https://u:p@example.com:8443')).toEqual({
      mode: 'https', host: 'example.com', port: '8443', user: 'u', pass: 'p'
    });
    expect(parseProxyPaste('socks5://tokyo:secret@203.0.113.41:10808')).toEqual({
      mode: 'socks5', host: '203.0.113.41', port: '10808', user: 'tokyo', pass: 'secret'
    });
    expect(parseProxyPaste('198.51.100.24:10809')).toEqual({
      host: '198.51.100.24', port: '10809'
    });
    expect(parseProxyPaste('198.51.100.24:10809:alice:pw')).toEqual({
      host: '198.51.100.24', port: '10809', user: 'alice', pass: 'pw'
    });
    expect(parseProxyPaste('not-a-proxy')).toBeNull();
  });
});

describe('splitVersionTag 与屏幕摘要格式化', () => {
  it('长 SemVer tag 拆成 short 与 build，纯版本号 build 为 null', () => {
    expect(splitVersionTag('v0.1.0-20261225.58719c8')).toEqual({
      short: 'v0.1.0', build: '20261225.58719c8', full: 'v0.1.0-20261225.58719c8'
    });
    expect(splitVersionTag('v0.2.0')).toEqual({ short: 'v0.2.0', build: null, full: 'v0.2.0' });
    expect(splitVersionTag('  v1.0.0-  ')).toEqual({ short: 'v1.0.0', build: null, full: 'v1.0.0-' });
  });

  it('expectedScreen 优先使用 physicalWidth/Height 按物理分辨率格式化，缺失时按 DIP × DPR 计算', () => {
    // 1080p 100%：逻辑 1920×1080，dpr 1
    expect(formatScreenLabel({ width: 1920, height: 1080, devicePixelRatio: 1, physicalWidth: 1920, physicalHeight: 1080 })).toBe('1920×1080');
    // 2K 100%：逻辑 2560×1440，dpr 1
    expect(formatScreenLabel({ width: 2560, height: 1440, devicePixelRatio: 1, physicalWidth: 2560, physicalHeight: 1440 })).toBe('2560×1440');
    // 2K 125%：逻辑 2048×1152，dpr 1.25，物理 2560×1440
    expect(formatScreenLabel({ width: 2048, height: 1152, devicePixelRatio: 1.25, physicalWidth: 2560, physicalHeight: 1440 })).toBe('2K 125%');
    // 4K 150%：逻辑 2560×1440，dpr 1.5，物理 3840×2160（不能误判为 2K 150%）
    expect(formatScreenLabel({ width: 2560, height: 1440, devicePixelRatio: 1.5, physicalWidth: 3840, physicalHeight: 2160 })).toBe('4K 150%');
    // 4K 200%：逻辑 1920×1080，dpr 2，物理 3840×2160
    expect(formatScreenLabel({ width: 1920, height: 1080, devicePixelRatio: 2, physicalWidth: 3840, physicalHeight: 2160 })).toBe('4K 200%');
    // macOS Retina：逻辑 1512×982，dpr 2，物理 3024×1964
    expect(formatScreenLabel({ width: 1512, height: 982, devicePixelRatio: 2, physicalWidth: 3024, physicalHeight: 1964 })).toBe('1512×982 200%');

    // 缺失 physicalWidth/Height 时回退 Math.round(width * dpr) / Math.round(height * dpr)
    expect(formatScreenLabel({ width: 2048, height: 1152, devicePixelRatio: 1.25 })).toBe('2K 125%');
    expect(formatScreenLabel({ width: 2560, height: 1440, devicePixelRatio: 1.5 })).toBe('4K 150%');
    expect(formatScreenLabel({ width: 1920, height: 1080, devicePixelRatio: 2 })).toBe('4K 200%');
    expect(formatScreenLabel({ width: 1512, height: 982, devicePixelRatio: 2 })).toBe('1512×982 200%');

    expect(formatScreenLabel({ width: 0, height: 1080 })).toBeNull();
    expect(formatScreenLabel(undefined)).toBeNull();
  });
});
