import { describe, expect, it } from 'vitest';
import { NEW_WINDOW_DEFAULTS, batchCreateBody, newWindowModel } from '../window-defaults';
import { denormalizeWindow } from '../normalize';

describe('window-defaults.ts 唯一默认值来源', () => {
  it('默认模型字段与后端 parity 契约一致', () => {
    expect(NEW_WINDOW_DEFAULTS.profileMode).toBe('stealth');
    expect(NEW_WINDOW_DEFAULTS.canvasRandomSwitch).toBe(true);
    expect(NEW_WINDOW_DEFAULTS.fingerprintNoise).toBe(true);
    expect(NEW_WINDOW_DEFAULTS.fontRandomSwitch).toBe(false);
    expect(NEW_WINDOW_DEFAULTS.deviceMemory).toBe(16);
    expect(NEW_WINDOW_DEFAULTS.storageQuota).toBe(10240);
    expect(NEW_WINDOW_DEFAULTS.taskbarHeight).toBe(40);
    expect(NEW_WINDOW_DEFAULTS.locationAssable).toBe('ask');
    expect(NEW_WINDOW_DEFAULTS.location).toBe('autoIpMatch');
    expect(NEW_WINDOW_DEFAULTS.portableCookies).toBe(true);
    expect(NEW_WINDOW_DEFAULTS.brand).toBe('');
  });

  it('newWindowModel 每次返回新引用，不共享 pluginId 数组', () => {
    const a = newWindowModel({ name: 'A', groupId: 'g2' });
    const b = newWindowModel();
    a.pluginId.push('ext1');
    expect(b.pluginId).toEqual([]);
    expect(a.name).toBe('A');
    expect(a.groupId).toBe('g2');
    expect(b.name).toBe('');
  });

  it('批量创建默认系统保留完整默认指纹，macOS 覆盖尺寸/GPU/任务栏并清 osVersion', () => {
    const winBatch = batchCreateBody({ count: 3, namePrefix: 'FB', osType: 'windows' });
    expect(winBatch.osVersion).toBe('Windows 11 23H2');
    expect(winBatch.taskbarHeight).toBe(40);
    expect(winBatch.canvasRandomSwitch).toBe(true);
    expect(winBatch.count).toBe(3);

    const macBatch = batchCreateBody({ count: 2, namePrefix: 'Mac', osType: 'macos' }) as Record<string, unknown>;
    expect(macBatch.osType).toBe('macos');
    expect('osVersion' in macBatch).toBe(false);
    expect(macBatch.taskbarHeight).toBe(0);
    expect(macBatch.windowWidth).toBe(1440);
    expect(macBatch.windowHeight).toBe(900);
    expect(macBatch.webGlFirm).toBe('Apple Inc.');
    expect(macBatch.webGlVersion).toBe('Apple M1');

    const linuxBatch = batchCreateBody({ count: 1, namePrefix: 'L', osType: 'linux' }) as Record<string, unknown>;
    expect('osVersion' in linuxBatch).toBe(false);
    expect(linuxBatch.taskbarHeight).toBe(0);
  });

  it('经 denormalizeWindow 清洗后表单模型与批量请求体不产生空品牌键', () => {
    const formClean = denormalizeWindow(Object.assign({ count: 1, name: 'Env' }, newWindowModel()));
    const batchClean = denormalizeWindow(batchCreateBody({ count: 1, namePrefix: 'Env', osType: 'windows' }));
    expect('brand' in formClean).toBe(false);
    expect('brand' in batchClean).toBe(false);
    // deviceMemory 经白名单收敛为后端允许的档位（16 → 8）
    expect(formClean.deviceMemory).toBe(8);
    expect(batchClean.deviceMemory).toBe(8);
  });
});
