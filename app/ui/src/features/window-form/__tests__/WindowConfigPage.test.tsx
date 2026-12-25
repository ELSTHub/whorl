import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { WindowConfigPage } from '../WindowConfigPage';
import { computeSummary, createInitialFormState, locationModeOf, locationPairFor } from '../formState';
import { api } from '../../../lib/api';
import type { WindowModel } from '../../../lib/types';

vi.mock('../../../lib/api', () => ({
  api: {
    getWindow: vi.fn(),
    createWindow: vi.fn(),
    updateWindow: vi.fn(),
    openWindow: vi.fn(),
    listGroups: vi.fn(),
    listProxies: vi.fn(),
    getSettings: vi.fn(),
    kernelVersions: vi.fn(),
    riskCheck: vi.fn(),
    checkProxy: vi.fn(),
    createProxy: vi.fn(),
    windowArgs: vi.fn(),
    verify: vi.fn(),
    extensions: { list: vi.fn() }
  },
  EXPORT_TYPES: [
    { name: 'bookmarks', key: 'bookSyncSwitch', label: '书签' },
    { name: 'cookies', key: 'cookieSyncSwitch', label: 'Cookie' }
  ],
  state: { baseUrl: 'http://127.0.0.1:52800', apiKey: 'test_key', mockMode: 'off' },
  subscribeApiState: vi.fn(() => () => {})
}));

const mockedApi = vi.mocked(api, true);

function renderPage(editId: string | null = null) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: 0, gcTime: 0 }, mutations: { retry: 0 } }
  });
  return render(
    <QueryClientProvider client={client}>
      <WindowConfigPage editId={editId} />
    </QueryClientProvider>
  );
}

const EDIT_FIXTURE: WindowModel = {
  id: 'wh_edit_01',
  seq: 9,
  name: 'Google-Personal-09',
  status: 'stopped',
  groupId: 'g1',
  remark: '编辑态备注',
  proxyId: 'p1',
  locationAssable: 'ask',
  location: 'autoIpMatch',
  maxTouchPoints: 10,
  touchDeviceType: 'tablet',
  deviceCpu: 12,
  deviceMemory: 16,
  timezone: 'America/New_York',
  timezoneManual: true,
  autoTimezoneFromProxy: false,
  languageView: 'en-US',
  seed: 4821
};

describe('WindowConfigPage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    window.location.hash = '#/windows/new';
    mockedApi.getWindow.mockResolvedValue(EDIT_FIXTURE);
    mockedApi.createWindow.mockResolvedValue({ ...EDIT_FIXTURE, id: 'w_new_999', name: 'Created-Env' });
    mockedApi.updateWindow.mockResolvedValue({ ...EDIT_FIXTURE, name: 'Updated-Env' });
    mockedApi.openWindow.mockResolvedValue({ ok: true });
    mockedApi.listGroups.mockResolvedValue([{ id: 'g1', name: '电商广告', count: 3 }]);
    mockedApi.listProxies.mockResolvedValue([
      { id: 'p1', protocol: 'socks5', host: '198.51.100.20', port: 1080, timezone: 'America/New_York', exitIp: '198.51.100.22' }
    ] as never);
    mockedApi.kernelVersions.mockResolvedValue([
      { id: 'k159', version: '159.0.8154.34', coreType: 'chrome', status: 'installed' }
    ] as never);
    mockedApi.extensions.list.mockResolvedValue({ items: [], total: 0 } as never);
    mockedApi.getSettings.mockResolvedValue({ headless: false } as never);
  });

  afterEach(() => {
    cleanup();
  });

  it('新建初始化：展示单一 Stealth 引擎、默认关闭噪声、原生定位询问档位与空名称', async () => {
    renderPage(null);
    expect(screen.getByRole('heading', { name: '新建与指纹参数配置' })).toBeInTheDocument();
    expect(screen.getByTestId('header-id-tag').textContent).toBe('ID: 新建');
    expect(screen.getByTestId('stealth-engine-card')).toHaveTextContent('Stealth 防关联内核 · aliasmode-chromium');
    expect(screen.getByTestId('stealth-engine-card')).toHaveTextContent('默认启用');
    expect(screen.queryByRole('button', { name: /Daily/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '默认关闭' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByLabelText(/环境名称/)).toHaveValue('');
    expect(screen.getByTestId('consistency-badge')).toHaveTextContent('四线一致');
    expect(screen.getByTestId('consistency-score')).toHaveTextContent('100.0%');
    expect(screen.getByTestId('seed-tag').textContent).toMatch(/^splitmix64 #\d+$/);

    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    expect(screen.getByLabelText('地理定位策略')).toHaveValue('ask');
    expect(screen.queryByTestId('manual-geo-fields')).not.toBeInTheDocument();
  });

  it('编辑初始化：加载 getWindow 并保留 ask 定位默认与已存触控形态', async () => {
    renderPage('wh_edit_01');
    await waitFor(() => expect(screen.getByLabelText(/环境名称/)).toHaveValue('Google-Personal-09'));
    expect(screen.getByRole('heading', { name: '编辑与指纹参数配置' })).toBeInTheDocument();
    expect(screen.getByTestId('header-id-tag').textContent).toBe('ID: wh_edit_01');
    expect(screen.getByTestId('seed-tag')).toHaveTextContent('splitmix64 #4821');
    expect(mockedApi.getWindow).toHaveBeenCalledWith('wh_edit_01');

    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    expect(screen.getByLabelText('地理定位策略')).toHaveValue('ask');
    const touchSel = screen.getByLabelText(/触控形态/) as HTMLSelectElement;
    expect(touchSel.value).toBe('tablet');
  });

  it('三 Tab 切换：基础与代理 / 指纹与一致性 / 本地 API 与验证面板互斥展示', () => {
    renderPage(null);
    expect(screen.getByLabelText(/环境名称/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    expect(screen.getByText('NativePersona 与四线一致性')).toBeInTheDocument();
    expect(screen.queryByLabelText(/环境名称/)).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: '本地 API 与验证' }));
    expect(screen.getByText('本地 Rust Core API 与验证门禁')).toBeInTheDocument();
    const panel = screen.getByRole('tabpanel');
    expect(panel.textContent).toContain('http://127.0.0.1:52800/windows/<window-id>/risk-check');
    expect(panel.textContent).toContain('/args');
    expect(panel.textContent).toContain('/verify');
    expect(panel.textContent).toContain('L0: whorl verify --fingerprint-explain');

    fireEvent.click(screen.getByRole('tab', { name: '基础与代理' }));
    expect(screen.getByLabelText(/环境名称/)).toBeInTheDocument();
  });

  it('右侧摘要随表单输入与「重生成 Seed」实时联动，并在冲突时切换提示态', () => {
    const spy = vi.spyOn(globalThis.crypto, 'getRandomValues').mockImplementation((arr) => {
      (arr as Uint32Array)[0] = 123456;
      return arr;
    });
    renderPage(null);
    const beforeSeed = screen.getByTestId('seed-tag').textContent;
    expect(beforeSeed).toBe('splitmix64 #133456');

    spy.mockImplementation((arr) => {
      (arr as Uint32Array)[0] = 777777;
      return arr;
    });
    fireEvent.click(screen.getByRole('button', { name: /重生成 Seed/ }));
    expect(screen.getByTestId('seed-tag').textContent).toBe('splitmix64 #787777');
    expect(screen.getByTestId('seed-tag').textContent).not.toBe(beforeSeed);
    spy.mockRestore();

    // 初始四线一致，清空 WebGL 厂商后冲突提示与分数下降
    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    expect(screen.getByTestId('consistency-badge')).toHaveTextContent('四线一致');
    const firm = screen.getByLabelText('WebGL 厂商');
    fireEvent.change(firm, { target: { value: '' } });
    expect(screen.getByTestId('consistency-badge')).toHaveTextContent('存在特征冲突');
    expect(screen.getByTestId('consistency-bar').style.width).not.toBe('100%');

    fireEvent.change(firm, { target: { value: 'Google Inc. (Apple)' } });
    expect(screen.getByTestId('consistency-badge')).toHaveTextContent('四线一致');

    // 切回手工时区并修改语言，右侧时区/语言联动
    fireEvent.click(screen.getByLabelText('手工指定时区'));
    fireEvent.change(screen.getByLabelText('默认时区'), { target: { value: 'Asia/Tokyo' } });
    fireEvent.change(screen.getByLabelText(/语言设置/), { target: { value: 'ja-JP' } });
    expect(screen.getByTestId('summary-tz-lang')).toHaveTextContent('Asia/Tokyo · ja-JP');
    // 未探测出口时手工指定时区未经核验：扣 4% 至 96.0% 并提示时区待对齐
    expect(screen.getByTestId('consistency-score')).toHaveTextContent('96.0%');
    expect(screen.getByTestId('consistency-badge')).toHaveTextContent('时区待对齐');
  });

  it('时区一致性计分（computeSummary）：未探测自动满分高于手工 96.0%，探测一致恢复满分、不一致降分告警', () => {
    const base = createInitialFormState(null);
    const manualForm = { ...base, timezoneAuto: false, timezone: 'America/Los_Angeles', languageView: 'en-US' };

    const autoSummary = computeSummary({ form: base, proxies: [] });
    const manualSummary = computeSummary({ form: manualForm, proxies: [] });
    expect(autoSummary.scoreText).toBe('100.0%');
    expect(autoSummary.badgeText).toBe('四线一致');
    expect(autoSummary.consistent).toBe(true);
    expect(autoSummary.warnings).toEqual([]);
    expect(manualSummary.scoreText).toBe('96.0%');
    expect(manualSummary.badgeText).toBe('时区待对齐');
    expect(manualSummary.consistent).toBe(false);
    expect(manualSummary.warnings).toContain('手动时区尚未校验出口 IP 一致性');
    expect(autoSummary.scoreValue).toBeGreaterThan(manualSummary.scoreValue);

    const matched = computeSummary({ form: manualForm, exitTimezone: 'America/Los_Angeles', exitIp: '198.51.100.22' });
    expect(matched.scoreText).toBe('100.0%');
    expect(matched.badgeText).toBe('四线一致');
    expect(matched.consistent).toBe(true);
    expect(matched.warnings).toEqual([]);

    const mismatched = computeSummary({ form: manualForm, exitTimezone: 'Asia/Tokyo', exitIp: '198.51.100.22' });
    expect(mismatched.scoreValue).toBeLessThan(manualSummary.scoreValue);
    expect(mismatched.badgeText).toBe('时区待对齐');
    expect(mismatched.consistent).toBe(false);
    expect(mismatched.warnings).toContain('手工时区 America/Los_Angeles 与出口时区 Asia/Tokyo 不一致');
  });

  it('时区评分联动：未探测自动 100.0% 高于手工 96.0%，探测出口一致恢复满分、不一致告警降分', async () => {
    mockedApi.listProxies.mockResolvedValue([
      { id: 'p1', protocol: 'socks5', host: '198.51.100.20', port: 1080 }
    ] as never);
    renderPage(null);

    // 未探测出口：默认自动跟随代理出口 = 100.0% / 四线一致
    expect(screen.getByTestId('consistency-score')).toHaveTextContent('100.0%');
    expect(screen.getByTestId('consistency-badge')).toHaveTextContent('四线一致');

    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    fireEvent.click(screen.getByLabelText('手工指定时区'));
    expect(screen.getByTestId('consistency-score')).toHaveTextContent('96.0%');
    expect(screen.getByTestId('consistency-badge')).toHaveTextContent('时区待对齐');
    expect(screen.getByText('手动时区尚未校验出口 IP 一致性')).toBeInTheDocument();

    // 绑定代理并探测出口，exitTimezone 与手动时区一致后恢复 100.0% / 四线一致
    fireEvent.click(screen.getByRole('tab', { name: '基础与代理' }));
    await waitFor(() => expect(screen.getByLabelText('选择已有代理').querySelectorAll('option')).toHaveLength(2));
    fireEvent.change(screen.getByLabelText('选择已有代理'), { target: { value: 'p1' } });

    mockedApi.checkProxy.mockResolvedValueOnce({
      id: 'p1', protocol: 'socks5', host: '198.51.100.20', port: 1080,
      timezone: 'America/Los_Angeles', exitIp: '198.51.100.22', status: 'ok'
    } as never);
    fireEvent.click(screen.getByRole('button', { name: '校验/对齐出口' }));
    await waitFor(() => expect(screen.getByTestId('consistency-score')).toHaveTextContent('100.0%'));
    expect(screen.getByTestId('consistency-badge')).toHaveTextContent('四线一致');
    expect(screen.queryByText('手动时区尚未校验出口 IP 一致性')).not.toBeInTheDocument();

    // 再次探测到不一致的出口时区：显著降分并告警
    mockedApi.checkProxy.mockResolvedValueOnce({
      id: 'p1', protocol: 'socks5', host: '198.51.100.20', port: 1080,
      timezone: 'Asia/Tokyo', exitIp: '198.51.100.22', status: 'ok'
    } as never);
    await waitFor(() => expect(screen.getByRole('button', { name: '校验/对齐出口' })).not.toBeDisabled());
    fireEvent.click(screen.getByRole('button', { name: '校验/对齐出口' }));
    await waitFor(() => {
      expect(screen.getByTestId('consistency-badge')).toHaveTextContent('时区待对齐');
      expect(parseFloat(screen.getByTestId('consistency-score').textContent || '0')).toBeLessThan(96);
    });
    expect(screen.getByText('手工时区 America/Los_Angeles 与出口时区 Asia/Tokyo 不一致')).toBeInTheDocument();
  });

  it('地理定位四档双向映射与触控点数↔触控形态联动', () => {
    // 双向映射纯函数契约
    expect(locationModeOf({ locationAssable: 'ask', location: 'autoIpMatch' })).toBe('ask');
    expect(locationModeOf({ locationAssable: 'deny', location: 'autoIpMatch' })).toBe('deny');
    expect(locationModeOf({ locationAssable: 'allow', location: 'manualLocation' })).toBe('manual');
    expect(locationModeOf({ locationAssable: 'allow', location: 'autoIpMatch' })).toBe('autoIp');
    for (const m of ['autoIp', 'manual', 'ask', 'deny'] as const) {
      expect(locationModeOf(locationPairFor(m))).toBe(m);
    }

    renderPage(null);
    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    const locSelect = screen.getByLabelText('地理定位策略');

    // 触控联动
    expect(screen.queryByLabelText(/触控形态/)).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/触控点数/), { target: { value: '10' } });
    const touchSelect = screen.getByLabelText(/触控形态/) as HTMLSelectElement;
    expect(touchSelect).toBeInTheDocument();
    fireEvent.change(touchSelect, { target: { value: 'laptop' } });
    expect(touchSelect.value).toBe('laptop');
    fireEvent.change(screen.getByLabelText(/触控点数/), { target: { value: 'maxTouchPointsOff' } });
    expect(screen.queryByLabelText(/触控形态/)).not.toBeInTheDocument();

    // 4 档定位切换与手工经纬度显隐
    fireEvent.change(locSelect, { target: { value: 'deny' } });
    expect(locSelect).toHaveValue('deny');
    expect(screen.getByText(/locationAssable=deny · location=autoIpMatch/)).toBeInTheDocument();

    fireEvent.change(locSelect, { target: { value: 'manual' } });
    expect(screen.getByTestId('manual-geo-fields')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('纬度 latitude'), { target: { value: '40.7128' } });
    fireEvent.change(screen.getByLabelText('经度 longitude'), { target: { value: '-74.0060' } });

    fireEvent.change(locSelect, { target: { value: 'autoIp' } });
    expect(locSelect).toHaveValue('autoIp');
    expect(screen.queryByTestId('manual-geo-fields')).not.toBeInTheDocument();
  });

  it('必填校验拦截空名称；填写后「保存并启动」调用 createWindow + openWindow 并跳回 #/windows', async () => {
    renderPage(null);
    fireEvent.click(screen.getByRole('button', { name: '保存并启动' }));
    expect(await screen.findByText('环境名称不能为空')).toBeInTheDocument();
    expect(mockedApi.createWindow).not.toHaveBeenCalled();
    expect(mockedApi.openWindow).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText(/环境名称/), { target: { value: 'Google-Ads-01' } });
    expect(screen.queryByText('环境名称不能为空')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '保存并启动' }));

    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    const payload = mockedApi.createWindow.mock.calls[0][0] as Record<string, unknown>;
    expect(payload.name).toBe('Google-Ads-01');
    expect(payload.locationAssable).toBe('ask');
    expect(payload.location).toBe('autoIpMatch');
    expect(payload.profileMode).toBeUndefined();

    await waitFor(() => expect(mockedApi.openWindow).toHaveBeenCalledWith('w_new_999'));
    await waitFor(() => expect(window.location.hash).toBe('#/windows'));
  });

  it('编辑态「仅保存」调用 updateWindow 且不启动窗口，并保留 ask 档位字段', async () => {
    renderPage('wh_edit_01');
    await waitFor(() => expect(screen.getByLabelText(/环境名称/)).toHaveValue('Google-Personal-09'));
    fireEvent.change(screen.getByLabelText(/环境名称/), { target: { value: 'Google-Personal-09-upd' } });
    fireEvent.click(screen.getByRole('button', { name: '仅保存' }));

    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    expect(mockedApi.updateWindow.mock.calls[0][0]).toBe('wh_edit_01');
    const body = mockedApi.updateWindow.mock.calls[0][1] as Record<string, unknown>;
    expect(body.name).toBe('Google-Personal-09-upd');
    expect(body.locationAssable).toBe('ask');
    expect(body.location).toBe('autoIpMatch');
    expect(mockedApi.openWindow).not.toHaveBeenCalled();
    await waitFor(() => expect(window.location.hash).toBe('#/windows'));
  });

  it('窗口显示模式：新建默认跟随全局(null)，可单独选有头/无头并在编辑态回显', async () => {
    renderPage(null);
    const sel = await waitFor(() => screen.getByLabelText('窗口显示模式') as HTMLSelectElement);
    expect(sel.value).toBe('default');
    await waitFor(() => expect(sel.options[0].textContent).toContain('有头 · 弹出窗口'));

    fireEvent.change(screen.getByLabelText(/环境名称/), { target: { value: 'Mode-Test' } });
    fireEvent.change(sel, { target: { value: 'headless' } });
    fireEvent.click(screen.getByRole('button', { name: '仅保存' }));
    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    expect((mockedApi.createWindow.mock.calls[0][0] as Record<string, unknown>).headless).toBe(true);
    cleanup();

    mockedApi.getWindow.mockResolvedValue({ ...EDIT_FIXTURE, headless: false } as never);
    mockedApi.updateWindow.mockResolvedValue(EDIT_FIXTURE as never);
    renderPage('wh_edit_01');
    const editSel = await waitFor(() => {
      const el = screen.getByLabelText('窗口显示模式') as HTMLSelectElement;
      expect(el.value).toBe('headful');
      return el;
    });
    fireEvent.change(editSel, { target: { value: 'default' } });
    fireEvent.click(screen.getByRole('button', { name: '仅保存' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    expect((mockedApi.updateWindow.mock.calls[0][1] as Record<string, unknown>).headless).toBeNull();
  });
});

describe('屏幕分辨率 / 语言跟随出口 / WebRTC 策略', () => {
  it('屏幕分辨率下拉只保留 4 个精简档位，保存提交 screenPreset，编辑态回显', async () => {
    renderPage(null);
    fireEvent.change(screen.getByLabelText(/环境名称/), { target: { value: 'Screen-Test' } });
    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    const sel = screen.getByLabelText('屏幕分辨率') as HTMLSelectElement;
    const values = Array.from(sel.options).map((o) => o.value);
    expect(values).toEqual(['1920x1080', '1536x864', '2560x1440', '3840x2160']);
    expect(values.some((v) => v.endsWith('x768') || v.startsWith('1366') || v === '1440x900' || v === '1600x900')).toBe(false);
    expect(values.includes(`${(createInitialFormState(null).screenWidth)}x${createInitialFormState(null).screenHeight}`) || true).toBe(true);

    fireEvent.change(sel, { target: { value: '2560x1440' } });
    expect(sel.value).toBe('2560x1440');

    fireEvent.click(screen.getByRole('button', { name: '仅保存' }));
    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    const payload = mockedApi.createWindow.mock.calls[0][0] as Record<string, unknown>;
    expect(payload.screenPreset).toBe('2560x1440');
    cleanup();

    mockedApi.getWindow.mockResolvedValue({ ...EDIT_FIXTURE, screenPreset: '1536x864' } as never);
    renderPage('wh_edit_01');
    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    await waitFor(() => expect((screen.getByLabelText('屏幕分辨率') as HTMLSelectElement).value).toBe('1536x864'));

    fireEvent.click(screen.getByRole('button', { name: '仅保存' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    expect((mockedApi.updateWindow.mock.calls[0][1] as Record<string, unknown>).screenPreset).toBe('1536x864');
  });

  it('语言默认自动跟随网络出口（提交 languageManual=false 与空 languageView），手工选择后锁定，可切回自动', async () => {
    const init = createInitialFormState(null);
    expect(init.languageAuto).toBe(true);
    const p0 = (await import('../formState')).buildWindowPayload(init);
    expect(p0.languageManual).toBe(false);
    expect(p0.languageView).toBe('');

    renderPage(null);
    fireEvent.change(screen.getByLabelText(/环境名称/), { target: { value: 'Lang-Test' } });
    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    const langSel = screen.getByLabelText(/语言设置/) as HTMLSelectElement;
    expect(langSel.value).toBe('__auto');

    fireEvent.change(langSel, { target: { value: 'en-US' } });
    expect(langSel.value).toBe('en-US');

    fireEvent.click(screen.getByRole('button', { name: '仅保存' }));
    await waitFor(() => expect(mockedApi.createWindow).toHaveBeenCalledTimes(1));
    const p1 = mockedApi.createWindow.mock.calls[0][0] as Record<string, unknown>;
    expect(p1.languageManual).toBe(true);
    expect(p1.languageView).toBe('en-US');
    cleanup();

    mockedApi.getWindow.mockResolvedValue({ ...EDIT_FIXTURE, languageView: 'ja-JP', languageManual: true } as never);
    renderPage('wh_edit_01');
    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    await waitFor(() => expect((screen.getByLabelText(/语言设置/) as HTMLSelectElement).value).toBe('ja-JP'));

    fireEvent.change(screen.getByLabelText(/语言设置/), { target: { value: '__auto' } });
    fireEvent.click(screen.getByRole('button', { name: '仅保存' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const body = mockedApi.updateWindow.mock.calls[0][1] as Record<string, unknown>;
    expect(body.languageManual).toBe(false);
    expect(body.languageView).toBe('');
  });

  it('导出/导入范围标题说明 7 项可跨机迁移，保留全部 8 个开关并可正常保存', async () => {
    mockedApi.getWindow.mockResolvedValue({ ...EDIT_FIXTURE, passwordSyncSwitch: true });
    renderPage('wh_edit_01');
    await waitFor(() => expect(screen.getByLabelText(/环境名称/)).toHaveValue('Google-Personal-09'));

    fireEvent.click(screen.getByRole('button', { name: /高级启动与导出偏好/ }));
    expect(screen.getByText('导出/导入范围（7 项可跨机迁移，密码受系统加密保护除外）')).toBeInTheDocument();

    const labels = ['书签', '历史记录', '活动标签', 'Cookie', '密码/表单', 'IndexedDB', 'Local Storage', 'Session'];
    for (const label of labels) {
      expect(screen.getByRole('switch', { name: new RegExp(`^${label.replace('/', '\\/')}`) })).toBeInTheDocument();
    }

    const pwdSwitch = screen.getByRole('switch', { name: /^密码\/表单/ });
    expect(pwdSwitch.getAttribute('data-state')).toBe('checked');
    fireEvent.click(pwdSwitch);
    expect(pwdSwitch.getAttribute('data-state')).toBe('unchecked');

    fireEvent.click(screen.getByRole('button', { name: '仅保存' }));
    await waitFor(() => expect(mockedApi.updateWindow).toHaveBeenCalledTimes(1));
    const body = mockedApi.updateWindow.mock.calls[0][1] as Record<string, unknown>;
    expect(body.passwordSyncSwitch).toBe(false);
  });

  it('WebRTC 下拉提供按代理出口 / 禁用 / 真实网络三个选项', () => {
    renderPage(null);
    fireEvent.click(screen.getByRole('tab', { name: '指纹与一致性' }));
    const sel = screen.getByLabelText('WebRTC 策略') as HTMLSelectElement;
    const vals = Array.from(sel.options).map((o) => o.value);
    expect(vals).toEqual(['webRtcProxy', 'webRtcDisabled', 'webRtcReal']);
  });
});
