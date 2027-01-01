import { useEffect, useRef, useState, type MouseEvent } from 'react';
import { ArrowUpRight, Check, Maximize2, Minimize2, Minus, Palette, X } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { AnimatedGearIcon, AnimatedThemeIcon, AnimatedWhorlMark } from './AnimatedIcons';
import { splitVersionTag, V01_THEMES, type ThemeId } from '../lib/v01';
import {
  closeWindow,
  getHostVersions,
  isDesktopShell,
  minimizeWindow,
  shellKind,
  startWindowDragging,
  toggleMaximizeWindow,
  windowIsMaximized
} from '../lib/host';
import { state as apiState, subscribeApiState } from '../lib/api';
import { formatTagVersion, isDevMode } from '../lib/appVersion';
import { VIEW_LABELS } from '../lib/document-title';
import { useHealth } from '../queries/hooks';
import { MODERN_NAV_ITEMS, type RouteId } from './ModernNavs';
import { Popover, PopoverContent, PopoverTrigger } from './ui/Popover';
import { EASE_OUT, SPRING_POP } from './motion';

export interface V01TitlebarProps {
  route: RouteId;
  themeId: ThemeId;
  resolvedDark: boolean;
  updateVersion?: string | null;
  onNavigate: (r: RouteId) => void;
  onClickUpdatePill: () => void;
  onSelectTheme: (id: ThemeId, origin?: { x: number; y: number }) => void;
  onToggleLightDark: (origin?: { x: number; y: number }) => void;
}

function isInteractiveTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return Boolean(target.closest('button, a, input, select, textarea, [role="button"], [data-no-drag]'));
}

export function V01Titlebar({
  route,
  themeId,
  resolvedDark,
  updateVersion,
  onNavigate,
  onClickUpdatePill,
  onSelectTheme,
  onToggleLightDark
}: V01TitlebarProps) {
  const [paletteOpen, setPaletteOpen] = useState(false);
  const paletteRef = useRef<HTMLDivElement>(null);
  const [versionLabel, setVersionLabel] = useState<{ text: string; full: string; dev: boolean; web: boolean }>({
    text: '',
    full: '',
    dev: false,
    web: false
  });
  const [baseUrl, setBaseUrl] = useState(() => apiState.baseUrl);
  const [maximized, setMaximized] = useState(false);
  const desktop = isDesktopShell();
  const [isMac, setIsMac] = useState(
    () => isDesktopShell() && typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform || navigator.userAgent || '')
  );
  const health = useHealth(true);

  useEffect(() => subscribeApiState((s) => setBaseUrl(s.baseUrl)), []);

  useEffect(() => {
    let alive = true;
    void getHostVersions()
      .then((v) => {
        if (!alive) return;
        if (v && v.platform) setIsMac(v.platform === 'macos');
        if (v.shell === 'web' && !desktop) {
          setVersionLabel({ text: 'Web', full: 'Web 浏览器模式', dev: false, web: true });
          return;
        }
        if (isDevMode(v)) {
          setVersionLabel({ text: '开发模式', full: 'tauri dev (local)', dev: true, web: false });
          return;
        }
        const tag = formatTagVersion(v.app) || String(v.app || '').trim() || 'unknown';
        const sp = splitVersionTag(tag);
        setVersionLabel({ text: sp.short, full: sp.full, dev: false, web: false });
      })
      .catch(() => {
        if (alive) {
          setVersionLabel({
            text: desktop ? '' : 'Web',
            full: desktop ? '' : 'Web 浏览器模式',
            dev: false,
            web: !desktop
          });
        }
      });
    return () => { alive = false; };
  }, [desktop]);

  useEffect(() => {
    if (!desktop) return;
    let alive = true;
    const refresh = () => { void windowIsMaximized().then((m) => { if (alive) setMaximized(m); }).catch(() => {}); };
    const onVisibilityChange = () => {
      if (document.visibilityState === 'visible') refresh();
    };
    refresh();
    window.addEventListener('focus', refresh);
    window.addEventListener('resize', refresh);
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      alive = false;
      window.removeEventListener('focus', refresh);
      window.removeEventListener('resize', refresh);
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, [desktop]);

  useEffect(() => {
    if (!paletteOpen) return;
    const onPointerDown = (e: PointerEvent) => {
      if (paletteRef.current && !paletteRef.current.contains(e.target as Node)) {
        setPaletteOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setPaletteOpen(false);
    };
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown, true);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [paletteOpen]);

  const handleToggleClick = (e: MouseEvent<HTMLButtonElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    onToggleLightDark({ x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 });
  };

  const handlePickTheme = (id: ThemeId, e: MouseEvent<HTMLButtonElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    onSelectTheme(id, { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 });
    setPaletteOpen(false);
  };

  const routeMeta =
    MODERN_NAV_ITEMS.find((i) => i.id === route) ||
    (route === 'settings' ? { id: 'settings' as RouteId, label: VIEW_LABELS.settings } : undefined);
  const currentTheme = V01_THEMES.find((t) => t.id === themeId) ?? V01_THEMES[0];
  const hasUpdate = Boolean(updateVersion && updateVersion.trim());
  const inSettings = route === 'settings';

  const backendDown = health.isError;
  const backendOk = !backendDown && Boolean(health.data);
  const pillDotColor = backendDown
    ? 'var(--w-danger)'
    : versionLabel.dev
      ? 'var(--w-warning)'
      : backendOk
        ? 'var(--w-running)'
        : 'var(--w-stopped)';
  const pillDotPulse = !backendDown && !versionLabel.dev && backendOk;
  const serviceBadgeText = backendDown ? '服务未连接' : backendOk ? '服务正常' : '检测中';
  const serviceBadgeBg = backendDown
    ? 'var(--w-danger-soft)'
    : backendOk
      ? 'var(--w-running-soft)'
      : 'var(--w-surface-subtle)';
  const serviceBadgeColor = backendDown
    ? 'var(--w-danger)'
    : backendOk
      ? 'var(--w-running)'
      : 'var(--w-text-muted)';
  const endpointDisplay = baseUrl.replace(/^https?:\/\//, '');

  return (
    <header
      onMouseDown={(e) => {
        if (!desktop || e.button !== 0 || e.detail > 1 || isInteractiveTarget(e.target)) return;
        void startWindowDragging();
      }}
      onDoubleClick={(e) => {
        if (!desktop || isInteractiveTarget(e.target)) return;
        void toggleMaximizeWindow().then(() => windowIsMaximized()).then(setMaximized).catch(() => {});
      }}
      className="v01-glass-bar relative z-40 h-[52px] shrink-0 select-none"
    >
      <div
        data-testid="titlebar-inner"
        className={`flex h-full w-full items-center justify-between gap-1.5 ${desktop && isMac ? 'pl-[84px] pr-4' : 'px-4'}`}
      >
        <div className="flex min-w-0 items-center gap-1.5 sm:gap-2.5">
          <motion.button
            type="button"
            whileTap={{ scale: 0.94 }}
            transition={SPRING_POP}
            onClick={() => onNavigate('windows')}
            className="focus-ring flex shrink-0 items-center gap-2 rounded-[8px] px-1 py-0.5 transition-opacity hover:opacity-90 sm:gap-2.5"
          >
            <AnimatedWhorlMark size={34} />
            <span className="text-title-md font-semibold tracking-tight" style={{ color: 'var(--w-text)' }}>
              Whorl
            </span>
          </motion.button>

          {versionLabel.text && (
            <div data-no-drag="true" className="shrink-0">
              <Popover>
                <PopoverTrigger asChild>
                  <button
                    type="button"
                    data-no-drag="true"
                    aria-label={`版本与服务状态：${versionLabel.text}`}
                    className="t-mono inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-2 py-0.5 text-label-sm font-medium transition-colors hover:brightness-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--w-brand)] sm:px-2.5"
                    style={{
                      background: 'var(--w-surface-subtle)',
                      color: 'var(--w-text-secondary)',
                      border: '1px solid var(--w-border)'
                    }}
                  >
                    <span
                      className={`size-1.5 shrink-0 rounded-full ${pillDotPulse ? 'dot-running' : ''}`}
                      style={{ background: pillDotColor }}
                      aria-hidden="true"
                    />
                    <span>{versionLabel.text}</span>
                  </button>
                </PopoverTrigger>

                <PopoverContent
                  side="bottom"
                  align="start"
                  sideOffset={8}
                  className="w-[264px] max-w-[calc(100vw-24px)] space-y-2 p-3 text-left"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-label-md font-medium" style={{ color: 'var(--w-text)' }}>
                      {versionLabel.dev
                        ? '开发模式 · 热更新生效'
                        : versionLabel.web
                          ? 'Web 模式'
                          : 'Whorl 桌面端'}
                    </span>
                    <span
                      className="inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-label-sm font-medium"
                      style={{ background: serviceBadgeBg, color: serviceBadgeColor }}
                    >
                      <span
                        className="size-1.5 rounded-full"
                        style={{ background: serviceBadgeColor }}
                        aria-hidden="true"
                      />
                      {serviceBadgeText}
                    </span>
                  </div>

                  <div
                    className="t-mono truncate rounded-[8px] px-2.5 py-1.5 text-mono-sm"
                    style={{ background: 'var(--w-surface-subtle)', color: 'var(--w-text)' }}
                  >
                    {versionLabel.full}
                  </div>

                  <div
                    className="t-mono flex items-center justify-between gap-2 text-mono-sm"
                    style={{ color: 'var(--w-text-muted)' }}
                  >
                    <span className="shrink-0">本机接口</span>
                    <span className="truncate">{endpointDisplay}</span>
                  </div>
                </PopoverContent>
              </Popover>
            </div>
          )}

          <AnimatePresence mode="wait">
            {route !== 'windows' && routeMeta && (
              <motion.div
                key={route}
                initial={{ opacity: 0, x: -5 }}
                animate={{ opacity: 1, x: 0 }}
                exit={{ opacity: 0, x: -4 }}
                transition={{ duration: 0.14, ease: EASE_OUT }}
                className="hidden min-w-0 items-center gap-2 text-body-sm sm:flex"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <span style={{ color: 'var(--w-border-strong)' }}>/</span>
                <span className="truncate font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                  {routeMeta.label}
                </span>
              </motion.div>
            )}
          </AnimatePresence>
        </div>

        <div className="flex shrink-0 items-center gap-1 sm:gap-1.5">
          <AnimatePresence>
            {hasUpdate && (
              <motion.button
                type="button"
                initial={{ opacity: 0, scale: 0.92, x: 6 }}
                animate={{ opacity: 1, scale: 1, x: 0 }}
                exit={{ opacity: 0, scale: 0.92, x: 4 }}
                transition={{ duration: 0.18, ease: EASE_OUT }}
                whileHover={{ scale: 1.02 }}
                whileTap={{ scale: 0.96 }}
                onClick={onClickUpdatePill}
                className="mr-1 inline-flex h-7 items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 text-label-md font-medium"
                style={{
                  background: 'var(--w-brand-soft)',
                  color: 'var(--w-brand)'
                }}
              >
                <span className="size-1.5 rounded-full" style={{ background: 'var(--w-brand)' }} />
                <span>有新版本</span>
                <ArrowUpRight className="size-3.5 opacity-80" aria-hidden="true" />
              </motion.button>
            )}
          </AnimatePresence>

          <div ref={paletteRef} className="relative">
            <motion.button
              type="button"
              whileTap={{ scale: 0.92 }}
              onClick={() => setPaletteOpen((v) => !v)}
              title={`切换主题色板（当前：${currentTheme.label}）`}
              aria-label={`${currentTheme.label}，切换主题色板`}
              aria-expanded={paletteOpen}
              className="inline-flex h-8 items-center gap-1.5 rounded-[8px] px-2 text-label-md font-medium transition-colors hover:bg-[var(--w-surface-subtle)] sm:px-2.5"
              style={{
                background: paletteOpen ? 'var(--w-surface-subtle)' : 'transparent',
                color: paletteOpen ? 'var(--w-text)' : 'var(--w-text-muted)'
              }}
            >
              <Palette className="size-3.5" aria-hidden="true" />
              <span className="hidden sm:inline">{currentTheme.label}</span>
            </motion.button>

            <AnimatePresence>
              {paletteOpen && (
                <motion.div
                  role="radiogroup"
                  aria-label="主题色板"
                  initial={{ opacity: 0, scale: 0.95, y: -4 }}
                  animate={{ opacity: 1, scale: 1, y: 0 }}
                  exit={{ opacity: 0, scale: 0.96, y: -4 }}
                  transition={{ duration: 0.14, ease: EASE_OUT }}
                  style={{ transformOrigin: 'top right' }}
                  className="v01-popover absolute right-0 top-10 z-50 w-[236px] max-w-[calc(100vw-24px)] p-1.5"
                >
                  <div className="px-2 py-1 text-label-sm font-semibold uppercase tracking-wider" style={{ color: 'var(--w-text-faint)' }}>
                    浅色主题
                  </div>
                  {V01_THEMES.filter((t) => t.mode === 'light').map((t) => {
                    const active = t.id === themeId;
                    return (
                      <button
                        key={t.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        onClick={(e) => handlePickTheme(t.id, e)}
                        className="flex w-full items-center justify-between rounded-[8px] px-2 py-1.5 text-left text-body-sm transition-colors hover:bg-[var(--w-surface-subtle)]"
                        style={{ background: active ? 'var(--w-surface-subtle)' : undefined }}
                      >
                        <span className="flex items-center gap-2">
                          <span className="flex -space-x-1" aria-hidden="true">
                            {t.swatches.map((hex, i) => (
                              <span key={i} className="size-3.5 rounded-full border border-black/15" style={{ background: hex }} />
                            ))}
                          </span>
                          <span className="font-medium">{t.label}</span>
                        </span>
                        {active && <Check className="size-3.5" style={{ color: 'var(--w-brand)' }} aria-hidden="true" />}
                      </button>
                    );
                  })}

                  <div className="mt-1 px-2 py-1 text-label-sm font-semibold uppercase tracking-wider" style={{ color: 'var(--w-text-faint)' }}>
                    深色主题
                  </div>
                  {V01_THEMES.filter((t) => t.mode === 'dark').map((t) => {
                    const active = t.id === themeId;
                    return (
                      <button
                        key={t.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        onClick={(e) => handlePickTheme(t.id, e)}
                        className="flex w-full items-center justify-between rounded-[8px] px-2 py-1.5 text-left text-body-sm transition-colors hover:bg-[var(--w-surface-subtle)]"
                        style={{ background: active ? 'var(--w-surface-subtle)' : undefined }}
                      >
                        <span className="flex items-center gap-2">
                          <span className="flex -space-x-1" aria-hidden="true">
                            {t.swatches.map((hex, i) => (
                              <span key={i} className="size-3.5 rounded-full border border-white/20" style={{ background: hex }} />
                            ))}
                          </span>
                          <span className="font-medium">{t.label}</span>
                        </span>
                        {active && <Check className="size-3.5" style={{ color: 'var(--w-brand)' }} aria-hidden="true" />}
                      </button>
                    );
                  })}
                </motion.div>
              )}
            </AnimatePresence>
          </div>

          <motion.button
            type="button"
            whileTap={{ scale: 0.9 }}
            onClick={handleToggleClick}
            title={resolvedDark ? '一键切回浅色主题' : '一键切到深色主题'}
            aria-label="切换明暗主题"
            className="inline-flex size-8 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
            style={{ color: 'var(--w-text-muted)' }}
          >
            <AnimatedThemeIcon isDark={resolvedDark} className="size-4" />
          </motion.button>

          <motion.button
            type="button"
            whileTap={{ scale: 0.9 }}
            onClick={() => onNavigate(inSettings ? 'windows' : 'settings')}
            title={inSettings ? '返回窗口列表' : '系统设置'}
            aria-label={inSettings ? '返回窗口列表' : '打开系统设置'}
            aria-pressed={inSettings}
            className="inline-flex size-8 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
            style={{
              background: inSettings ? 'var(--w-surface-subtle)' : 'transparent',
              color: inSettings ? 'var(--w-text)' : 'var(--w-text-muted)'
            }}
          >
            <AnimatedGearIcon active={inSettings} className="size-4" />
          </motion.button>

          {desktop && !isMac && (
            <>
              <span className="mx-1 h-4 w-px" style={{ background: 'var(--w-border-strong)' }} aria-hidden="true" />
              <div className="flex items-center gap-0.5" data-no-drag="true">
                <button
                  type="button"
                  aria-label="最小化窗口"
                  title="最小化"
                  onClick={() => void minimizeWindow()}
                  className="inline-flex size-8 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                  style={{ color: 'var(--w-text-muted)' }}
                >
                  <Minus className="size-4" />
                </button>
                <button
                  type="button"
                  aria-label={maximized ? '还原窗口' : '最大化窗口'}
                  title={maximized ? '还原' : '最大化'}
                  onClick={() => {
                    void toggleMaximizeWindow()
                      .then(() => new Promise((r) => setTimeout(r, 60)))
                      .then(() => windowIsMaximized())
                      .then(setMaximized)
                      .catch(() => {});
                  }}
                  className="inline-flex size-8 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                  style={{ color: 'var(--w-text-muted)' }}
                >
                  {maximized ? <Minimize2 className="size-3.5" /> : <Maximize2 className="size-3.5" />}
                </button>
                <button
                  type="button"
                  aria-label="关闭窗口"
                  title="关闭"
                  onClick={() => void closeWindow()}
                  className="inline-flex size-8 items-center justify-center rounded-[8px] transition-colors hover:bg-[var(--w-danger-soft)] hover:text-[var(--w-danger)]"
                  style={{ color: 'var(--w-text-muted)' }}
                >
                  <X className="size-4" />
                </button>
              </div>
            </>
          )}
          {!desktop && shellKind() === 'web' ? null : null}
        </div>
      </div>
    </header>
  );
}

export { V01Titlebar as Titlebar };
