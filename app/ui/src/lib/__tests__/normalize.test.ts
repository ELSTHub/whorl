import { beforeEach, describe, expect, it } from 'vitest';
import {
  denormalizeNetwork, denormalizeProxy, denormalizeWindow,
  index, normalize, statusFromCore, statusToCore, unwrapList
} from '../normalize';

describe('normalize.ts 双向适配契约', () => {
  beforeEach(() => { index.reset(); });

  it('status 双向映射与未知值回退', () => {
    expect(statusFromCore('idle')).toBe('stopped');
    expect(statusFromCore('starting')).toBe('running');
    expect(statusFromCore('running')).toBe('running');
    expect(statusFromCore('error')).toBe('error');
    expect(statusFromCore('')).toBe('stopped');
    expect(statusFromCore('mystery')).toBe('stopped');
    expect(statusToCore('stopped')).toBe('idle');
    expect(statusToCore('running')).toBe('running');
    expect(statusToCore('')).toBeUndefined();
  });

  it('时间字段秒/毫秒/ISO/空值转换', () => {
    const w = normalize('window', { id: 'w1', name: 'A', status: 'idle', createdAt: 1_760_000_000, updatedAt: 0, lastOpenAt: null });
    expect(w.createdAt).toBe(new Date(1_760_000_000_000).toISOString());
    expect(w.updatedAt).toBeNull();
    expect(w.lastOpenAt).toBeNull();
    expect(w.status).toBe('stopped');
    expect(w.profileMode).toBe('stealth');
  });

  it('列表解包兼容裸数组、items 与 versions', () => {
    expect(unwrapList([1, 2])).toEqual([1, 2]);
    expect(unwrapList({ items: [3] })).toEqual([3]);
    expect(unwrapList({ versions: [4] }, 'versions')).toEqual([4]);
    expect(unwrapList(null)).toEqual([]);
    expect(unwrapList('bad')).toEqual([]);
  });

  it('proxyList 补全 account/username、密码遮蔽、latency 与状态并缓存索引', () => {
    const list = normalize('proxyList', {
      items: [
        { id: 'p1', protocol: 'socks5', host: 'proxy.example.com', port: 1080, username: 'alice', latencyMs: 88, lastCheckOk: true, hasPassword: true }
      ]
    });
    expect(list).toHaveLength(1);
    expect(list[0].account).toBe('alice');
    expect(list[0].password).toBe('');
    expect(list[0].maskedPassword).toBe('••••••');
    expect(list[0].latency).toBe(88);
    expect(list[0].status).toBe('ok');
    expect(list[0].renewable).toBe(false);

    const w = normalize('window', { id: 'w1', name: 'W', status: 'running', proxyId: 'p1' });
    expect(w.proxy).toBeTruthy();
    expect(w.proxy.id).toBe('p1');
  });

  it('窗口归一：profileMode、pluginId、running 并集与 risk.at ISO 化', () => {
    const w = normalize('window', {
      id: 'w9', name: 'X', status: 'idle', running: true, profileMode: ' Daily ',
      risk: { count: '2', last: { from: 'US', to: 'DE', at: 1_760_000_000 } }
    });
    expect(w.status).toBe('running');
    expect(w.profileMode).toBe('daily');
    expect(w.pluginId).toEqual([]);
    expect(w.risk.count).toBe(2);
    expect(w.risk.last.at).toBe(new Date(1_760_000_000_000).toISOString());
    expect(w.proxy).toBeNull();
    expect(w.group).toBeNull();
  });

  it('内核与设置默认值补齐', () => {
    const k = normalize('kernelList', { versions: [{ id: 'k1', version: '131.0', type: 'chrome', sizeBytes: 167772160, installed: true, minKernelMajor: 131 }] });
    expect(k[0].size).toBe(160);
    expect(k[0].coreType).toBe('chrome');
    expect(k[0].status).toBe('installed');
    expect(k[0].minMajor).toBe(131);

    const s = normalize('settings', { settings: { autoStart: false, headless: false, cacheDir: '' } });
    expect(s.autoStart).toBe(false);
    expect(s.headless).toBe(false);
    expect(s.cleanCycle).toBe(7);
    expect(s.diskLimit).toBe(40);
  });

  it('network 归一 relay 对象并保留 effective', () => {
    const n = normalize('network', {
      mode: 'invalid',
      relay: { id: 'r1', host: '192.0.2.10', port: 1080, protocol: 'socks5' },
      effective: { mode: 'relay', relay: { id: 'r1', host: '192.0.2.10', port: 1080, protocol: 'socks5' }, warnings: 'w1', args: 'a1' }
    });
    expect(n.mode).toBe('system');
    expect(n.relay).toBe('r1');
    expect(n.relayHost).toBe('192.0.2.10');
    expect(n.effective.warnings).toEqual(['w1']);
    expect(n.effective.args).toEqual(['a1']);
  });

  it('verify 归一扁平 values 为 navigator/webgl/screen/rows 结构', () => {
    const v = normalize('verify', {
      actual: { values: { userAgent: 'UA', platform: 'Win32', hardwareConcurrency: '8', deviceMemory: 8, languages: '["en-US","en"]', timezone: 'UTC', gpuVendor: 'NV', gpuRenderer: 'ANGLE' } },
      rows: [{ field: 'platform', expected: 'Win32', actual: 'Win32', pass: true, hard: true }]
    });
    expect(v.navigator.hardwareConcurrency).toBe(8);
    expect(v.navigator.languages).toEqual(['en-US', 'en']);
    expect(v.webgl.vendor).toBe('NV');
    expect(v.fail).toBe(0);
    expect(v.total).toBe(1);
  });

  it('denormalizeWindow 剥离只读/时间/空品牌并收敛数值与坐标', () => {
    const out = denormalizeWindow({
      name: 'Test', status: 'stopped', running: true, proxy: { id: 'p1' }, risk: { count: 1 },
      userAgentManual: true, createdAt: '2026-01-01T00:00:00.000Z',
      deviceMemory: 16, brand: ' ', brandVersion: '131', storageQuota: -5, taskbarHeight: '50',
      latitude: 95, longitude: -200, maxTouchPoints: 'maxTouchPointsOff'
    });
    expect(out.status).toBeUndefined();
    expect(out.running).toBeUndefined();
    expect(out.proxy).toBeUndefined();
    expect(out.risk).toBeUndefined();
    expect(out.createdAt).toBeUndefined();
    expect(out.brand).toBeUndefined();
    expect(out.brandVersion).toBeUndefined();
    expect(out.deviceMemory).toBe(8);
    expect(out.storageQuota).toBe(0);
    expect(out.taskbarHeight).toBe(50);
    expect(out.latitude).toBe(90);
    expect(out.longitude).toBe(-180);
    expect(out.maxTouchPoints).toBe(0);
  });

  it('denormalizeProxy 与 denormalizeNetwork 严格匹配后端字段白名单', () => {
    const p = denormalizeProxy({ account: 'bob', password: '', host: '198.51.100.2', port: 8080, latency: 40, exitIp: '198.51.100.2', raw: 'x' });
    expect(p).toEqual({ host: '198.51.100.2', port: 8080, username: 'bob' });
    const p2 = denormalizeProxy({ account: 'bob', password: 'newpass' });
    expect(p2).toEqual({ username: 'bob', password: 'newpass' });

    const n = denormalizeNetwork({ mode: 'relay', relay: 'r2', relayHost: '192.0.2.20', relayPort: 7890, relayProtocol: 'socks5', relayPortExtra: 1 });
    expect(n).toEqual({ mode: 'relay', relay: { id: 'r2', host: '192.0.2.20', port: 7890, protocol: 'socks5' } });
    const switched = denormalizeNetwork({ mode: 'relay', relay: 'r3', relayHost: '192.0.2.20' }, { relay: 'r2' });
    expect(switched).toEqual({ mode: 'relay', relay: { id: 'r3' } });
  });
});
