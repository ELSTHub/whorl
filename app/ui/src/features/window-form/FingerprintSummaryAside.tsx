/* FingerprintSummaryAside.tsx — 右 4 列粘性实时一致性与特征摘要面板。 */

import { AlertTriangle } from 'lucide-react';
import { computeSummary, type WindowFormState } from './formState';
import type { ProxyModel } from '../../lib/types';

export interface FingerprintSummaryAsideProps {
  form: WindowFormState;
  proxies?: ProxyModel[];
  exitTimezone?: string;
  exitIp?: string;
}

export function FingerprintSummaryAside({ form, proxies = [], exitTimezone, exitIp }: FingerprintSummaryAsideProps) {
  const summary = computeSummary({ form, proxies, exitTimezone, exitIp });
  return (
    <aside className="lg:col-span-4 flex flex-col gap-gutter-md lg:sticky lg:top-20">
      <div className="rounded-md bg-surface-container-lowest border border-outline-variant p-gutter-lg flex flex-col gap-gutter-md">
        <div className="flex items-center justify-between gap-gutter-sm">
          <span className="font-label text-label-md text-on-surface-variant">实时一致性与特征摘要</span>
          <span
            data-testid="consistency-badge"
            className={
              summary.consistent
                ? 'shrink-0 rounded-full bg-tertiary-container text-on-tertiary-container px-gutter-sm py-0.5 font-label text-label-sm'
                : 'shrink-0 rounded-full bg-warning-container text-on-warning-container px-gutter-sm py-0.5 font-label text-label-sm'
            }
          >
            {summary.badgeText}
          </span>
        </div>

        <div className="flex items-center gap-gutter-sm">
          <span id="uniqueness-score" data-testid="consistency-score" className="font-headline text-display-lg text-tertiary tabular-nums">
            {summary.scoreText}
          </span>
          <span className="font-body text-body-sm text-on-surface-variant">NativePersona 真实度</span>
        </div>

        <div className="w-full h-2 rounded-full bg-surface-variant overflow-hidden" role="progressbar" aria-valuenow={summary.scoreValue} aria-valuemin={0} aria-valuemax={100} aria-label="一致性完整度">
          <div
            data-testid="consistency-bar"
            className="h-full rounded-full bg-tertiary transition-all duration-surface-enter"
            style={{ width: `${summary.scoreValue}%` }}
          />
        </div>

        {summary.warnings.length > 0 && (
          <ul className="flex flex-col gap-1 rounded bg-warning-container/50 border border-warning/30 px-gutter-sm py-gutter-sm" aria-label="一致性提示">
            {summary.warnings.map((w) => (
              <li key={w} className="flex items-start gap-1.5 font-body text-body-sm text-on-warning-container">
                <AlertTriangle className="size-3.5 mt-0.5 shrink-0" aria-hidden="true" />
                <span>{w}</span>
              </li>
            ))}
          </ul>
        )}

        <div className="rounded bg-surface-container-low border border-outline-variant p-gutter-md flex flex-col gap-gutter-sm">
          <div className="flex items-center justify-between gap-gutter-sm">
            <span className="font-label text-label-md text-on-surface">whorl-fpgen 摘要</span>
            <span id="seed-tag" data-testid="seed-tag" className="shrink-0 w-max font-mono text-mono-sm text-primary tabular-nums">
              splitmix64 #{form.seed}
            </span>
          </div>
          <dl className="flex flex-col gap-gutter-xs font-mono text-mono-sm">
            <div className="flex items-center justify-between gap-gutter-sm">
              <dt className="text-on-surface-variant shrink-0">运行档位</dt>
              <dd className="text-on-surface text-right">Stealth 防关联</dd>
            </div>
            <div className="flex items-center justify-between gap-gutter-sm">
              <dt className="text-on-surface-variant shrink-0">内核 / OS</dt>
              <dd className="text-on-surface text-right break-all">{summary.kernelShort}</dd>
            </div>
            <div className="flex items-center justify-between gap-gutter-sm">
              <dt className="text-on-surface-variant shrink-0">CDP 状态</dt>
              <dd className="text-on-surface text-right">零 CDP (extctl)</dd>
            </div>
            <div className="flex items-center justify-between gap-gutter-sm">
              <dt className="text-on-surface-variant shrink-0">噪声开关</dt>
              <dd className="text-on-surface text-right">{form.fingerprintNoise ? '开启 (--fingerprint-noise)' : '关闭 (原生)'}</dd>
            </div>
            <div className="flex items-center justify-between gap-gutter-sm">
              <dt className="text-on-surface-variant shrink-0">硬件规格</dt>
              <dd className="text-on-surface text-right">{form.deviceCpu}C / {form.deviceMemory}GB</dd>
            </div>
            <div className="flex items-center justify-between gap-gutter-sm">
              <dt className="text-on-surface-variant shrink-0">时区 / 语言</dt>
              <dd data-testid="summary-tz-lang" className="text-on-surface text-right break-all">{summary.tzLangText}</dd>
            </div>
          </dl>
        </div>

        <p className="font-body text-body-sm text-on-surface-variant">
          自动校验设备、网络、时区与语言四线一致，确保各维度指纹参数相互匹配。
        </p>
      </div>
    </aside>
  );
}
