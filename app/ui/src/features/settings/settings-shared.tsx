import type { ReactNode, Ref } from 'react';
import type { ThemeMode } from '../../lib/types';
import { cn } from '../../components/ui';

export type SectionKey = 'general' | 'storage' | 'api' | 'kernel';

export interface SettingsDraft {
  theme: ThemeMode;
  minimizeToTray: boolean;
  autoStart: boolean;
  headless: boolean;
  shortcut: string;
  cacheDir: string;
  cleanEnabled: boolean;
  cleanCycle: number;
  host: string;
  port: string;
  apiKey: string;
}

export const DEFAULT_HOST = '127.0.0.1';
export const DEFAULT_PORT = '52800';

export function parseServiceUrl(baseUrl: string): { host: string; port: string } {
  try {
    const u = new URL(baseUrl || `http://${DEFAULT_HOST}:${DEFAULT_PORT}`);
    const host = u.hostname.replace(/^\[|\]$/g, '') || DEFAULT_HOST;
    const port = u.port || (u.protocol === 'https:' ? '443' : '80');
    return { host, port };
  } catch {
    return { host: DEFAULT_HOST, port: DEFAULT_PORT };
  }
}

export function composeServiceUrl(baseUrl: string, host: string, port: string): string {
  let protocol = 'http:';
  try {
    protocol = new URL(baseUrl).protocol || 'http:';
  } catch {
    // 保留 http 协议
  }
  const h = host.trim();
  const formattedHost = h.includes(':') && !h.startsWith('[') ? `[${h}]` : h;
  return `${protocol}//${formattedHost}:${Number(port)}`;
}

export function validateHostPort(host: string, port: string): string | null {
  const h = host.trim();
  if (!h) return '监听地址不能为空';
  if (/[\s/@]/.test(h)) return '监听地址不能包含空格、/ 或 @';
  if (!/^\d+$/.test(port.trim())) return '服务端口必须是数字';
  const p = Number(port.trim());
  if (p < 1 || p > 65535) return '服务端口必须在 1 到 65535 之间';
  return null;
}

export function readMinimizeLocal(): boolean {
  try {
    const raw = localStorage.getItem('whorl.minimizeToTray');
    return raw === null ? true : raw === '1';
  } catch {
    return true;
  }
}

export function writeMinimizeLocal(on: boolean): void {
  try {
    localStorage.setItem('whorl.minimizeToTray', on ? '1' : '0');
  } catch {
    // 本地存储不可用时仅保留会话内状态
  }
}

export function SectionCard({
  id, title, right, sectionRef, children
}: {
  id: string;
  title: string;
  right?: ReactNode;
  sectionRef?: Ref<HTMLElement>;
  children: ReactNode;
}) {
  return (
    <section
      id={id}
      data-section={id.replace(/^sec-/, '')}
      ref={sectionRef}
      className="scroll-mt-24 rounded-md border border-outline-variant bg-surface-lowest p-gutter-lg flex flex-col gap-gutter-md"
    >
      <div className="flex items-center justify-between gap-gutter-md border-b border-outline-variant pb-gutter-sm">
        <h2 className="font-headline text-headline-md text-on-surface">{title}</h2>
        {right}
      </div>
      {children}
    </section>
  );
}

export function ToggleSwitch({
  checked, onChange, label, disabled
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        'shrink-0 w-11 h-6 rounded-full p-0.5 flex items-center transition-colors duration-state-change ease-state disabled:opacity-50',
        checked ? 'bg-primary justify-end' : 'bg-surface-variant justify-start'
      )}
    >
      <span className="w-5 h-5 rounded-full bg-on-primary shadow-sm" aria-hidden="true" />
    </button>
  );
}

export function SwitchRow({
  title, desc, checked, onChange, label, disabled
}: {
  title: string;
  desc: string;
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <div className="flex items-center justify-between gap-gutter-md rounded bg-surface-low border border-outline-variant px-gutter-md py-gutter-sm">
      <div className="flex flex-col gap-0.5 min-w-0">
        <span className="font-title text-title-sm text-on-surface">{title}</span>
        <span className="font-body text-body-sm text-on-surface-variant">{desc}</span>
      </div>
      <ToggleSwitch checked={checked} onChange={onChange} label={label} disabled={disabled} />
    </div>
  );
}

export const selectCls =
  'w-full rounded bg-surface-lowest border border-outline-variant px-gutter-md py-gutter-sm font-body text-body-md text-on-surface ' +
  'transition-colors duration-state-change focus:outline-none focus:border-primary focus:ring-1 focus:ring-primary';

export const monoInputCls =
  'w-full rounded bg-surface-lowest border border-outline-variant px-gutter-md py-gutter-sm font-mono text-mono-md text-on-surface ' +
  'transition-colors duration-state-change focus:outline-none focus:border-primary focus:ring-1 focus:ring-primary';

export const pillSecondaryCls =
  'shrink-0 w-max inline-flex items-center gap-gutter-xs rounded-full bg-surface-lowest border border-outline-variant px-gutter-md py-1.5 ' +
  'font-label text-label-md text-on-surface transition-colors duration-state-change hover:bg-surface-low disabled:opacity-50';
