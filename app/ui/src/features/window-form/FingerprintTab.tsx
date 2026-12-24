/* FingerprintTab.tsx — Tab 2：NativePersona 与四线一致性指纹参数。 */

import { languages, timezones } from '../../lib/mock';
import { cn } from '../../components/ui/cn';
import {
  BRANDS, LOCATION_MODES, TOUCH_DEVICE_MODES, EXTRA_LANGUAGES, brandSuffix, detectHostOs,
  localeAllowedForTz, previewBrandUa, touchPointsEnabled, type LocationMode, type WindowFormState
} from './formState';
import { cardCls, cardTitleCls, inputCls, labelCls, monoInputCls } from './BasicProxyTab';

export interface FingerprintTabProps {
  form: WindowFormState;
  update: (patch: Partial<WindowFormState>) => void;
}

const SCREENS: Array<[number, number]> = [
  [1920, 1080], [2560, 1440], [1440, 900], [1366, 768], [1536, 864], [1600, 900], [1680, 1050], [3840, 2160]
];
const CPU_OPTIONS = [4, 6, 8, 12, 16, 32];

export function FingerprintTab({ form, update }: FingerprintTabProps) {
  const hostOs = detectHostOs();
  const screenValue = `${form.screenWidth}x${form.screenHeight}`;
  const screenOpts = SCREENS.some(([w, h]) => `${w}x${h}` === screenValue) ? SCREENS : [[form.screenWidth, form.screenHeight] as [number, number], ...SCREENS];
  const cpuOpts = CPU_OPTIONS.includes(form.deviceCpu) ? CPU_OPTIONS : [form.deviceCpu, ...CPU_OPTIONS];
  const memOpts = [4, 8, 16, 32].includes(Number(form.deviceMemory)) ? [4, 8, 16, 32] : [Number(form.deviceMemory), 4, 8, 16, 32];
  const touchOn = touchPointsEnabled(form.maxTouchPoints);
  const touchMode = TOUCH_DEVICE_MODES.find((m) => m.value === form.touchDeviceType) || TOUCH_DEVICE_MODES[0];
  const locMeta = LOCATION_MODES.find((m) => m.key === form.locationMode) || LOCATION_MODES[2];
  const suffixPreview = brandSuffix(form.brand, form.brandVersion);

  const langBase = [...languages, ...EXTRA_LANGUAGES];
  const langOpts = langBase.some((l) => l.code === form.languageView)
    ? langBase
    : [{ code: form.languageView, label: form.languageView }, ...langBase];
  const tzOpts = timezones.some((t) => t.code === form.timezone)
    ? timezones
    : [{ code: form.timezone, label: form.timezone, offset: '' }, ...timezones];

  const manualZeroGeo = form.locationMode === 'manual' && (Number(form.latitude) || 0) === 0 && (Number(form.longitude) || 0) === 0;
  const localeMismatch = !form.timezoneAuto && Boolean(form.timezone) && !localeAllowedForTz(form.languageView, form.timezone);

  const handleBrandChange = (brand: string) => {
    const meta = BRANDS.find((b) => b.value === brand);
    if (!meta) return;
    const patch: Partial<WindowFormState> = { brand, brandVersion: meta.version };
    if (!form.uaManual) patch.userAgent = previewBrandUa(form.userAgent, form.osType, brand, meta.version);
    update(patch);
  };

  return (
    <>
      {/* 卡片 1：NativePersona 与四线一致性 */}
      <div className={cardCls}>
        <h2 className={cardTitleCls}>NativePersona 与四线一致性</h2>
        <p className="font-body text-body-sm text-on-surface-variant">
          设备、网络、时区与语言四线对齐到宿主机 {hostOs.label} 原生渲染栈（aliasmode-chromium C++ 原生 persona）。
        </p>

        <div className="flex flex-col gap-gutter-md">
          <div className="flex flex-col gap-gutter-xs">
            <label htmlFor="ua-input" className={labelCls}>User-Agent (与内核 159 对齐)</label>
            <input
              id="ua-input"
              type="text"
              value={form.userAgent}
              onChange={(e) => update({ userAgent: e.target.value, uaManual: true })}
              className={monoInputCls}
            />
            <div className="flex flex-wrap items-center justify-between gap-gutter-sm">
              <label htmlFor="brand-select" className="sr-only">浏览器品牌</label>
              <select id="brand-select" aria-label="浏览器品牌" value={form.brand} onChange={(e) => handleBrandChange(e.target.value)} className={cn(inputCls, 'max-w-xs')}>
                <option value="">不指定（按种子随机）</option>
                {BRANDS.map((b) => <option key={b.value} value={b.value}>{b.label}</option>)}
              </select>              <span className="font-mono text-mono-sm text-on-surface-variant">
                后缀预览：<span className="text-primary">{suffixPreview.trim() || 'Chrome 原生无后缀'}</span>
              </span>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-body text-body-sm text-on-surface-variant">
                {form.uaManual ? '当前为手工/Seed 覆盖 UA，保存时按此值下发。' : '保存时由服务端按系统与品牌派生 UA，保持一致。'}
              </span>
              {form.uaManual && (
                <button
                  type="button"
                  onClick={() => update({ userAgent: previewBrandUa('', form.osType, form.brand || 'Chrome', form.brandVersion), uaManual: false })}
                  className="text-label-md text-primary hover:underline"
                >
                  回到品牌派生
                </button>
              )}
            </div>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-gutter-md">
            <label className="flex flex-col gap-gutter-xs" htmlFor="screen-select">
              <span className={labelCls}>屏幕分辨率</span>
              <select id="screen-select" value={screenValue} onChange={(e) => { const [w, h] = e.target.value.split('x').map(Number); update({ screenWidth: w, screenHeight: h }); }} className={monoInputCls}>
                {screenOpts.map(([w, h]) => <option key={`${w}x${h}`} value={`${w}x${h}`}>{w} × {h}</option>)}
              </select>
            </label>
            <label className="flex flex-col gap-gutter-xs" htmlFor="cpu-select">
              <span className={labelCls}>CPU 逻辑核心数</span>
              <select id="cpu-select" value={form.deviceCpu} onChange={(e) => update({ deviceCpu: Number(e.target.value) })} className={monoInputCls}>
                {cpuOpts.map((n) => <option key={n} value={n}>{n} 核</option>)}
              </select>
            </label>
            <label className="flex flex-col gap-gutter-xs" htmlFor="memory-select">
              <span className={labelCls}>设备内存 (RAM)</span>
              <select id="memory-select" value={form.deviceMemory} onChange={(e) => update({ deviceMemory: Number(e.target.value) })} className={monoInputCls}>
                {memOpts.map((n) => <option key={n} value={n}>{n} GB</option>)}
              </select>
            </label>
          </div>
          {form.deviceMemory > 8 && (
            <p className="font-body text-body-sm text-on-surface-variant -mt-2">
              注：物理档位 {form.deviceMemory} GB 时，navigator.deviceMemory 由内核按浏览器规范封顶为 8 GB。
            </p>
          )}

          <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md">
            <label className="flex flex-col gap-gutter-xs" htmlFor="webgl-firm-input">
              <span className={labelCls}>WebGL 厂商</span>
              <input id="webgl-firm-input" type="text" value={form.webGlFirm} onChange={(e) => update({ webGlFirm: e.target.value })} className={monoInputCls} />
            </label>
            <label className="flex flex-col gap-gutter-xs" htmlFor="webgl-ver-input">
              <span className={labelCls}>WebGL 渲染器 (宿主机原生 ANGLE)</span>
              <input id="webgl-ver-input" type="text" value={form.webGlVersion} onChange={(e) => update({ webGlVersion: e.target.value })} className={monoInputCls} />
            </label>
          </div>

          <div className={cn('grid grid-cols-1 gap-gutter-md', touchOn && 'md:grid-cols-2')}>
            <label className="flex flex-col gap-gutter-xs" htmlFor="touch-points-select">
              <span className={labelCls}>触控点数 (maxTouchPoints)</span>
              <select id="touch-points-select" value={form.maxTouchPoints} onChange={(e) => update({ maxTouchPoints: e.target.value })} className={monoInputCls}>
                <option value="maxTouchPointsOff">不支持触控（0 点）</option>
                {[1, 2, 5, 10].map((n) => <option key={n} value={String(n)}>{n} 点</option>)}
              </select>
            </label>
            {touchOn && (
              <div className="flex flex-col gap-gutter-xs">
                <label htmlFor="touch-device-select" className={labelCls}>触控形态 (touchDeviceType)</label>
                <select id="touch-device-select" value={form.touchDeviceType || 'auto'} onChange={(e) => update({ touchDeviceType: e.target.value })} className={inputCls}>
                  {TOUCH_DEVICE_MODES.map((m) => <option key={m.value} value={m.value}>{m.label}</option>)}
                </select>
              </div>
            )}
          </div>
          {touchOn && <p className="font-body text-body-sm text-on-surface-variant -mt-2">{touchMode.desc}</p>}
        </div>
      </div>

      {/* 卡片 2：地理定位、时区与语言一致性 */}
      <div className={cardCls}>
        <h2 className={cardTitleCls}>地理定位、WebRTC 与语言时区</h2>

        <div className="flex flex-col gap-gutter-xs">
          <label htmlFor="location-mode-select" className={labelCls}>地理定位策略</label>
          <select id="location-mode-select" value={form.locationMode} onChange={(e) => update({ locationMode: e.target.value as LocationMode })} className={inputCls}>
            {LOCATION_MODES.map((m) => <option key={m.key} value={m.key}>{m.label}（{m.key}）</option>)}
          </select>
          <div className="rounded bg-surface-container-low border border-outline-variant px-gutter-md py-gutter-sm flex flex-wrap items-center justify-between gap-2">
            <span className="font-body text-body-sm text-on-surface">{locMeta.desc}</span>
            <span className="font-mono text-mono-sm text-on-surface-variant">locationAssable={locMeta.locationAssable} · location={locMeta.location}</span>
          </div>
          {form.locationMode === 'manual' && (
            <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md pt-gutter-xs" data-testid="manual-geo-fields">
              <label className="flex flex-col gap-gutter-xs" htmlFor="latitude-input">
                <span className={labelCls}>纬度 latitude</span>
                <input id="latitude-input" type="number" step="0.000001" min={-90} max={90} value={form.latitude} onChange={(e) => update({ latitude: e.target.value })} className={monoInputCls} placeholder="40.7128" />
              </label>
              <label className="flex flex-col gap-gutter-xs" htmlFor="longitude-input">
                <span className={labelCls}>经度 longitude</span>
                <input id="longitude-input" type="number" step="0.000001" min={-180} max={180} value={form.longitude} onChange={(e) => update({ longitude: e.target.value })} className={monoInputCls} placeholder="-74.0060" />
              </label>
              {manualZeroGeo && <p role="status" className="md:col-span-2 font-body text-body-sm text-warning">经纬度同时为 0 时视为无坐标，页面将收到 POSITION_UNAVAILABLE；请填写真实城市坐标。</p>}
            </div>
          )}
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-gutter-md">
          <label className="flex flex-col gap-gutter-xs" htmlFor="webrtc-select">
            <span className={labelCls}>WebRTC 策略</span>
            <select id="webrtc-select" value={form.webRtc} onChange={(e) => update({ webRtc: e.target.value })} className={inputCls}>
              <option value="webRtcProxy">按代理出口（默认防泄漏）</option>
              <option value="webRtcDisabled">禁用 WebRTC</option>
              <option value="webRtcReal">真实网络（直连时使用）</option>
            </select>
          </label>
          <label className="flex flex-col gap-gutter-xs" htmlFor="language-select">
            <span className={labelCls}>语言设置 (navigator.language)</span>
            <select id="language-select" value={form.languageView} onChange={(e) => update({ languageView: e.target.value })} className={monoInputCls}>
              {langOpts.map((l) => <option key={l.code} value={l.code}>{l.code} · {l.label}</option>)}
            </select>
          </label>
        </div>

        <div className="flex flex-col gap-gutter-sm">
          <span className={labelCls}>时区设置</span>
          <div className="flex flex-wrap items-center gap-gutter-md" role="radiogroup" aria-label="时区来源">
            <label className="inline-flex items-center gap-2 cursor-pointer text-body-md text-on-surface">
              <input type="radio" name="tz-source" checked={form.timezoneAuto} onChange={() => update({ timezoneAuto: true })} className="accent-primary" />
              <span>自动跟随代理出口</span>
            </label>
            <label className="inline-flex items-center gap-2 cursor-pointer text-body-md text-on-surface">
              <input type="radio" name="tz-source" checked={!form.timezoneAuto} onChange={() => update({ timezoneAuto: false })} className="accent-primary" />
              <span>手工指定时区</span>
            </label>
          </div>
          <label htmlFor="timezone-select" className="sr-only">默认时区</label>
          <select
            id="timezone-select"
            aria-label="默认时区"
            disabled={form.timezoneAuto}
            value={form.timezone}
            onChange={(e) => update({ timezone: e.target.value, timezoneAuto: false })}
            className={cn(monoInputCls, form.timezoneAuto && 'bg-surface-container-low')}
          >
            {tzOpts.map((t) => <option key={t.code} value={t.code}>{t.code}{t.offset ? `（${t.offset}）` : ''}</option>)}
          </select>
          {localeMismatch && (
            <p role="status" className="font-body text-body-sm text-warning">
              当前语言 {form.languageView} 与手工时区 {form.timezone} 不在常见真值表组合内，右侧摘要已提示待对齐。
            </p>
          )}
          <p className="font-body text-body-sm text-on-surface-variant">
            {form.timezoneAuto
              ? '自动模式提交空 timezone 与 autoTimezoneFromProxy=true，由后端在保存与启动时按绑定代理出口对齐时区并修复语言。'
              : '手工模式提交 timezoneManual 语义，保存时保留所选时区；若与代理出口不一致，右侧一致性面板将提示冲突。'}
          </p>
        </div>
      </div>
    </>
  );
}
