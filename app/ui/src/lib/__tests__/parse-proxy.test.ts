import { describe, expect, it } from 'vitest';
import { parseProxyLine, parseProxyText } from '../parse-proxy';

describe('parse-proxy.ts 代理批量导入解析', () => {
  it('解析完整认证 + 备注 + 协议归一（socks5h → socks5，socks4a → socks4）', () => {
    const r = parseProxyLine('socks5h://user%40name:pa%3Ass@192.0.2.22:1080 美国西岸 住宅节点', 3);
    expect(r.ok).toBe(true);
    if (!r.ok) return;
    expect(r.lineNo).toBe(3);
    expect(r.value.protocol).toBe('socks5');
    expect(r.value.account).toBe('user@name');
    expect(r.value.password).toBe('pa:ss');
    expect(r.value.host).toBe('192.0.2.22');
    expect(r.value.port).toBe(1080);
    expect(r.value.remark).toBe('美国西岸 住宅节点');
    expect(r.value.raw).toBe('socks5://user@name:pa:ss@192.0.2.22:1080 美国西岸 住宅节点');

    const s4 = parseProxyLine('socks4a://198.51.100.5:1080');
    expect(s4.ok && s4.value.protocol).toBe('socks4');
    const https = parseProxyLine('HTTPS://203.0.113.7:3128');
    expect(https.ok && https.value.protocol).toBe('https');
  });

  it('跳过空行、# 与 // 注释行，记录失败行号与原因并统计 total', () => {
    const text = [
      '# 注释行',
      '',
      'http://user:pass@192.0.2.1:8000 节点A',
      'socks5://198.51.100.9:1080 节点B',
      'no-scheme-host:1234',
      '   // 另一种注释',
      'https://:8000'
    ].join('\r\n');
    const res = parseProxyText(text);
    // 原版契约：total 统计全部非空行（含 # 与 // 注释行），注释不进 failed
    expect(res.total).toBe(6);
    expect(res.ok).toHaveLength(2);
    expect(res.failed).toHaveLength(2);
    expect(res.failed[0].lineNo).toBe(5);
    expect(res.failed[1].lineNo).toBe(7);
  });

  it('拒绝缺少协议、端口越界、非数字端口、空账号、非法主机与坏格式', () => {
    const cases = [
      ['127.0.0.1:8080', '缺少协议前缀'],
      ['http://192.0.2.1:0', '超出 1–65535'],
      ['http://192.0.2.1:70000', '超出 1–65535'],
      ['http://:pass@192.0.2.1:8080', '账号为空'],
      ['http://192.0.2.1', '格式不正确'],
      ['http://bad host:8080', '格式不正确']
    ] as const;
    for (const [line, part] of cases) {
      const r = parseProxyLine(line);
      expect(r.ok).toBe(false);
      if (!r.ok) expect(r.reason).toContain(part);
    }
  });

  it('支持 IPv6 方括号主机与仅账号无密码形态', () => {
    const v6 = parseProxyLine('socks5://[2001:db8::1]:1080 内网测试');
    expect(v6.ok).toBe(true);
    if (v6.ok) {
      expect(v6.value.host).toBe('2001:db8::1');
      expect(v6.value.port).toBe(1080);
    }
    const noPass = parseProxyLine('http://onlyuser@203.0.113.99:3128');
    expect(noPass.ok).toBe(true);
    if (noPass.ok) {
      expect(noPass.value.account).toBe('onlyuser');
      expect(noPass.value.password).toBe('');
      expect(noPass.value.raw).toBe('http://onlyuser@203.0.113.99:3128');
    }
  });
});
