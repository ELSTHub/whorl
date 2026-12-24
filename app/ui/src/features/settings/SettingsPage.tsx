import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowDownToLine, Check, FolderOpen, RotateCcw, SlidersHorizontal, Terminal } from 'lucide-react';
import { api, setApiKey, setBaseUrl, state as apiState, subscribeApiState } from '../../lib/api';
import * as host from '../../lib/host';
import { getTheme, setTheme, subscribeTheme } from '../../lib/theme';
import type { ShellKind, ThemeMode } from '../../lib/types';
import { invalidateAllAfterModeChange, useHealth, useSettings } from '../../queries/hooks';
import { queryClient } from '../../queries/client';
import { queryKeys } from '../../queries/keys';
import { cn, toast } from '../../components/ui';
import { GeneralSection } from './GeneralSection';
import { StorageSection } from './StorageSection';
import { ApiSection } from './ApiSection';
import { KernelUpdateSection } from './KernelUpdateSection';
import {
  composeServiceUrl, parseServiceUrl, readMinimizeLocal,
  validateHostPort, writeMinimizeLocal, type SectionKey, type SettingsDraft
} from './settings-shared';

export type SettingsTab = 'general' | 'connection' | 'storage' | 'updates';

export interface SettingsPageProps {
  initialTab?: SettingsTab;
}

const TAB_TO_SECTION: Record<SettingsTab, SectionKey> = {
  general: 'general',
  connection: 'api',
  storage: 'storage',
  updates: 'kernel'
};

const NAV_ITEMS: Array<{ key: SectionKey; label: string; Icon: typeof SlidersHorizontal }> = [
  { key: 'general', label: '常规与窗口', Icon: SlidersHorizontal },
  { key: 'storage', label: '数据与存储', Icon: FolderOpen },
  { key: 'api', label: '本地接口与端口', Icon: Terminal },
  { key: 'kernel', label: '内核与更新', Icon: ArrowDownToLine }
];

function baseDraftFromApi(minimizeToTray = readMinimizeLocal()): SettingsDraft {
  const { host, port } = parseServiceUrl(apiState.baseUrl);
  return {
    theme: getTheme(),
    minimizeToTray,
    autoStart: false,
    headless: true,
    shortcut: 'Ctrl+Shift+O',
    cacheDir: '',
    cleanEnabled: false,
    cleanCycle: 0,
    host,
    port,
    apiKey: apiState.apiKey
  };
}

export function SettingsPage({ initialTab = 'general' }: SettingsPageProps) {
  const settingsQuery = useSettings();
  const healthQuery = useHealth();

  const [shell, setShell] = useState<ShellKind>(() => host.shellKind());
  const [draft, setDraft] = useState<SettingsDraft>(() => baseDraftFromApi());
  const [activeSection, setActiveSection] = useState<SectionKey>(() => TAB_TO_SECTION[initialTab] || 'general');
  const [saving, setSaving] = useState(false);
  const [apiTick, setApiTick] = useState(0);

  const hydratedRef = useRef(false);
  const touchedConnRef = useRef(false);
  const touchedTrayRef = useRef(false);

  const patch = useCallback((p: Partial<SettingsDraft>) => {
    if (p.host !== undefined || p.port !== undefined || p.apiKey !== undefined) touchedConnRef.current = true;
    if (p.minimizeToTray !== undefined) touchedTrayRef.current = true;
    setDraft((prev) => ({ ...prev, ...p }));
  }, []);

  useEffect(() => {
    let alive = true;
    void host.getUiConfig().then((cfg) => {
      if (!alive) return;
      if (cfg?.shell && cfg.shell !== 'web') {
        setShell(cfg.shell === 'tauri' ? 'tauri' : cfg.shell === 'electron' ? 'electron' : host.shellKind());
        if (!touchedTrayRef.current && typeof cfg.minimizeToTray === 'boolean') {
          setDraft((prev) => ({ ...prev, minimizeToTray: Boolean(cfg.minimizeToTray) }));
        }
      }
    }).catch(() => {});
    return () => { alive = false; };
  }, []);

  useEffect(() => {
    const unsubApi = subscribeApiState((s) => {
      setApiTick((n) => n + 1);
      if (!touchedConnRef.current) {
        const { host, port } = parseServiceUrl(s.baseUrl);
        setDraft((prev) => ({ ...prev, host, port, apiKey: s.apiKey }));
      }
    });
    const unsubTheme = subscribeTheme((mode: ThemeMode) => {
      setDraft((prev) => (prev.theme === mode ? prev : { ...prev, theme: mode }));
    });
    return () => {
      unsubApi();
      unsubTheme();
    };
  }, []);

  useEffect(() => {
    const data = settingsQuery.data;
    if (!data || hydratedRef.current) return;
    hydratedRef.current = true;
    const cleanCycle = Number(data.cleanCycle ?? 7);
    setDraft((prev) => ({
      ...prev,
      autoStart: Boolean(data.autoStart),
      headless: typeof data.headless === 'boolean' ? data.headless : prev.headless,
      shortcut: typeof data.shortcut === 'string' && data.shortcut ? data.shortcut : 'Ctrl+Shift+O',
      cacheDir: typeof data.cacheDir === 'string' ? data.cacheDir : '',
      cleanEnabled: Number.isFinite(cleanCycle) && cleanCycle > 0,
      cleanCycle: Number.isFinite(cleanCycle) && cleanCycle > 0 ? cleanCycle : 0
    }));
  }, [settingsQuery.data]);

  useEffect(() => {
    if (typeof IntersectionObserver === 'undefined') return;
    const els = NAV_ITEMS
      .map((item) => document.getElementById(`sec-${item.key}`))
      .filter((el): el is HTMLElement => Boolean(el));
    if (!els.length) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const visible = entries
          .filter((e) => e.isIntersecting)
          .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top);
        const key = visible[0] && (visible[0].target as HTMLElement).dataset.section;
        if (key === 'general' || key === 'storage' || key === 'api' || key === 'kernel') {
          setActiveSection(key);
        }
      },
      { rootMargin: '-80px 0px -55% 0px', threshold: [0, 0.1, 0.5] }
    );
    els.forEach((el) => observer.observe(el));
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const key = TAB_TO_SECTION[initialTab] || 'general';
    setActiveSection(key);
    if (initialTab !== 'general') {
      document.getElementById(`sec-${key}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }
  }, [initialTab]);

  const scrollToSection = (key: SectionKey) => {
    setActiveSection(key);
    document.getElementById(`sec-${key}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  };

  const onReset = () => {
    touchedConnRef.current = false;
    touchedTrayRef.current = false;
    setDraft({
      ...baseDraftFromApi(true),
      theme: 'light',
      shortcut: 'Ctrl+Shift+O',
      cleanCycle: 0
    });
    setTheme('light');
    toast('已恢复默认设置', { desc: '未保存项已重置为默认值，点击「保存设置」后写入后端', type: 'info' });
  };

  const onSave = async () => {
    if (saving) return;
    const connErr = validateHostPort(draft.host, draft.port);
    if (connErr) {
      toast('保存失败', { desc: connErr, type: 'error' });
      return;
    }
    setSaving(true);
    try {
      const currentParsed = parseServiceUrl(apiState.baseUrl);
      const unchangedEndpoint = currentParsed.host === draft.host.trim() && currentParsed.port === draft.port.trim();
      const nextBaseUrl = unchangedEndpoint
        ? apiState.baseUrl
        : composeServiceUrl(apiState.baseUrl, draft.host, draft.port);

      setBaseUrl(nextBaseUrl);
      setApiKey(draft.apiKey.trim());
      writeMinimizeLocal(draft.minimizeToTray);

      const uiRes = await host.setUiConfig({ minimizeToTray: draft.minimizeToTray });
      if (shell === 'tauri' && uiRes && uiRes.ok === false) {
        throw new Error(String(uiRes.error || '桌面壳托盘配置同步失败'));
      }

      const st = settingsQuery.data || {};
      const saved = await api.saveSettings({
        theme: draft.theme,
        ipCheckService: String(st.ipCheckService || 'https://ip-api.com/json'),
        cacheDir: draft.cacheDir.trim(),
        cleanCycle: draft.cleanEnabled ? (draft.cleanCycle > 0 ? draft.cleanCycle : 7) : 0,
        diskLimit: Number(st.diskLimit || 40),
        memoryLimit: Number(st.memoryLimit || 3072),
        autoStart: Boolean(draft.autoStart),
        headless: Boolean(draft.headless),
        language: String(st.language || 'zh-CN'),
        shortcut: draft.shortcut.trim()
      });

      if (apiState.mockMode !== 'on' && (apiState.degraded || (saved as { degraded?: unknown } | null)?.degraded)) {
        throw new Error('本机后端不可达（已回落演示数据），偏好未写入真实服务');
      }

      touchedConnRef.current = false;
      void queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
      void queryClient.invalidateQueries({ queryKey: queryKeys.health.all });
      await invalidateAllAfterModeChange();

      toast('设置已保存', {
        desc: apiState.mockMode === 'on'
          ? '当前为离线演示模式，设置已写入内存模拟数据'
          : '偏好已写入本机配置；带「仅保存」标注的项不影响内核运行行为',
        type: 'ok'
      });
    } catch (err) {
      toast('设置保存失败', { desc: String(err instanceof Error ? err.message : err), type: 'error' });
    } finally {
      setSaving(false);
    }
  };

  const home = typeof settingsQuery.data?.home === 'string' ? String(settingsQuery.data.home) : '';
  const healthOk = Boolean(healthQuery.data) && !healthQuery.isError && !apiState.degraded;
  void apiTick;

  return (
    <section aria-label="系统设置" className="flex flex-col gap-gutter-lg">
      <div className="flex flex-wrap items-center justify-between gap-gutter-md">
        <div className="flex flex-wrap items-baseline gap-gutter-md">
          <h1 className="font-headline text-headline-lg text-on-surface">系统设置</h1>
          <p className="font-body text-body-sm text-on-surface-variant">全局运行偏好、数据目录与本地服务接口</p>
        </div>

        <div className="flex items-center gap-gutter-sm">
          <button
            type="button"
            onClick={onReset}
            className="shrink-0 w-max inline-flex items-center gap-gutter-xs rounded-full bg-surface-lowest border border-outline-variant px-gutter-md py-1.5 font-label text-label-md text-on-surface transition-colors duration-state-change hover:bg-surface-low"
          >
            <RotateCcw className="size-4 text-on-surface-variant" aria-hidden="true" />
            <span>恢复默认</span>
          </button>
          <button
            type="button"
            onClick={onSave}
            disabled={saving}
            aria-busy={saving}
            className="shrink-0 w-max inline-flex items-center gap-gutter-xs rounded-full bg-primary text-on-primary px-gutter-md py-1.5 font-label text-label-md transition-colors duration-state-change hover:bg-primary-container disabled:opacity-60"
          >
            <Check className="size-4" aria-hidden="true" />
            <span>{saving ? '保存中…' : '保存设置'}</span>
          </button>
        </div>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-12 gap-gutter-lg items-start">
        <aside
          aria-label="设置分类"
          className="lg:col-span-3 lg:sticky lg:top-20 rounded-md bg-surface-lowest border border-outline-variant p-gutter-sm flex flex-row lg:flex-col gap-gutter-xs overflow-x-auto"
        >
          {NAV_ITEMS.map(({ key, label, Icon }) => {
            const active = activeSection === key;
            return (
              <button
                key={key}
                type="button"
                data-section={key}
                aria-current={active ? 'location' : undefined}
                onClick={() => scrollToSection(key)}
                className={cn(
                  'settings-nav-btn shrink-0 w-max lg:w-full flex items-center gap-gutter-sm rounded-full px-gutter-md py-2 font-label text-label-md text-left transition-colors duration-state-change',
                  active
                    ? 'bg-surface-low border border-outline-variant text-primary'
                    : 'border border-transparent text-on-surface-variant hover:text-on-surface hover:bg-surface-low'
                )}
              >
                <Icon className="size-[18px] shrink-0" aria-hidden="true" />
                <span>{label}</span>
              </button>
            );
          })}
        </aside>

        <div className="lg:col-span-9 flex flex-col gap-gutter-md">
          <GeneralSection draft={draft} patch={patch} shell={shell} />
          <StorageSection draft={draft} patch={patch} home={home} shell={shell} />
          <ApiSection draft={draft} patch={patch} shell={shell} healthOk={healthOk} />
          <KernelUpdateSection shell={shell} />
        </div>
      </div>
    </section>
  );
}

export default SettingsPage;
