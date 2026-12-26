import { useEffect, useRef, useState, type MouseEvent } from 'react';
import { ArrowUpRight, Check, Maximize2, Minus, Palette, X } from 'lucide-react';
import { AnimatePresence, motion } from 'motion/react';
import { AnimatedGearIcon, AnimatedThemeIcon, AnimatedWhorlMark } from './AnimatedIcons';
import { splitVersionTag, V01_THEMES, type ThemeId } from './mockData';
import { MODERN_NAV_ITEMS, type DemoRouteId } from './ModernNavs';
import { EASE_OUT } from './motion';

export interface V01TitlebarProps {
  route: DemoRouteId;
  themeId: ThemeId;
  resolvedDark: boolean;
  currentVersion: string;
  updateVersion: string | null;
  onNavigate: (r: DemoRouteId) => void;
  onClickUpdatePill: () => void;
  onSelectTheme: (id: ThemeId, origin?: { x: number; y: number }) => void;
  onToggleLightDark: (origin?: { x: number; y: number }) => void;
}

/**
 * Airy 52px frameless desktop titlebar:
 * - Left: Whorl brand + ultra-clean short version tag (full build hash on hover) + breadcrumb
 * - Right: Compact "有新版本" update pill (never stretches with long tags) + Palette + Theme Wipe + Settings + Window Chrome
 */
export function V01Titlebar({
  route,
  themeId,
  resolvedDark,
  currentVersion,
  updateVersion,
  onNavigate,
  onClickUpdatePill,
  onSelectTheme,
  onToggleLightDark
}: V01TitlebarProps) {
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [updateHover, setUpdateHover] = useState(false);
  const [isMac] = useState(() => typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform || navigator.userAgent || ''));
  const paletteRef = useRef<HTMLDivElement>(null);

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

  const routeMeta = MODERN_NAV_ITEMS.find((i) => i.id === route);
  const currentTheme = V01_THEMES.find((t) => t.id === themeId) ?? V01_THEMES[0];
  const curVer = splitVersionTag(currentVersion);
  const nextVer = updateVersion ? splitVersionTag(updateVersion) : null;
  const inSettings = route === 'settings';

  return (
    <header className="v01-glass-bar relative z-40 h-[52px] shrink-0 select-none">
      <div className={`flex h-full w-full items-center justify-between ${isMac ? 'pl-[84px] pr-4' : 'px-4'}`}>
        {/* Left: Brand + compact SemVer tag (full long build on hover) + Breadcrumb */}
        <div className="flex items-center gap-2.5">
          <button
            type="button"
            onClick={() => onNavigate('windows')}
            className="flex items-center gap-2.5 rounded-[8px] px-1 py-1 transition-opacity hover:opacity-85 focus-visible:outline-none"
          >
            <AnimatedWhorlMark size={26} />
            <span className="text-[14.5px] font-semibold tracking-tight" style={{ color: 'var(--w-text)' }}>
              Whorl
            </span>
          </button>

          <span
            title={`当前版本：${curVer.full}`}
            className="t-mono hidden rounded-md px-1.5 py-0.5 text-[11px] font-medium sm:inline-block"
            style={{
              background: 'var(--w-surface-subtle)',
              color: 'var(--w-text-muted)'
            }}
          >
            {curVer.short}
          </span>

          <AnimatePresence mode="wait">
            {route !== 'windows' && routeMeta && (
              <motion.div
                key={route}
                initial={{ opacity: 0, x: -5 }}
                animate={{ opacity: 1, x: 0 }}
                exit={{ opacity: 0, x: -4 }}
                transition={{ duration: 0.14, ease: EASE_OUT }}
                className="flex items-center gap-2 text-[13px]"
                style={{ color: 'var(--w-text-muted)' }}
              >
                <span style={{ color: 'var(--w-border-strong)' }}>/</span>
                <span className="font-medium" style={{ color: 'var(--w-text-secondary)' }}>
                  {routeMeta.label}
                </span>
              </motion.div>
            )}
          </AnimatePresence>
        </div>

        {/* Right: Compact Update Pill + Palette + Theme Wipe + Settings Gear + Native Window Chrome */}
        <div className="flex items-center gap-1.5">
          <AnimatePresence>
            {nextVer && (
              <div
                className="relative mr-1"
                onMouseEnter={() => setUpdateHover(true)}
                onMouseLeave={() => setUpdateHover(false)}
              >
                <motion.button
                  type="button"
                  initial={{ opacity: 0, scale: 0.92, x: 6 }}
                  animate={{ opacity: 1, scale: 1, x: 0 }}
                  exit={{ opacity: 0, scale: 0.92, x: 4 }}
                  transition={{ duration: 0.18, ease: EASE_OUT }}
                  whileHover={{ scale: 1.02 }}
                  whileTap={{ scale: 0.96 }}
                  onClick={onClickUpdatePill}
                  className="inline-flex h-7 items-center gap-1.5 rounded-full px-2.5 text-[12px] font-medium"
                  style={{
                    background: 'var(--w-brand-soft)',
                    color: 'var(--w-brand)'
                  }}
                >
                  <span className="size-1.5 rounded-full" style={{ background: 'var(--w-brand)' }} />
                  <span>有新版本</span>
                  <ArrowUpRight className="size-3.5 opacity-80" aria-hidden="true" />
                </motion.button>

                {/* Hover card showing full long tag cleanly without cluttering titlebar */}
                <AnimatePresence>
                  {updateHover && (
                    <motion.div
                      initial={{ opacity: 0, y: -4, scale: 0.96 }}
                      animate={{ opacity: 1, y: 0, scale: 1 }}
                      exit={{ opacity: 0, y: -3, scale: 0.96 }}
                      transition={{ duration: 0.13, ease: EASE_OUT }}
                      className="v01-popover pointer-events-none absolute right-0 top-9 z-50 w-max max-w-[280px] px-3 py-2 text-left"
                    >
                      <p className="text-[11px] font-medium" style={{ color: 'var(--w-text-muted)' }}>
                        可更新至新构建
                      </p>
                      <p className="t-mono mt-0.5 text-[12px] font-semibold" style={{ color: 'var(--w-text)' }}>
                        {nextVer.full}
                      </p>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            )}
          </AnimatePresence>

          {/* Theme Palette Dropdown */}
          <div ref={paletteRef} className="relative">
            <motion.button
              type="button"
              whileTap={{ scale: 0.92 }}
              onClick={() => setPaletteOpen((v) => !v)}
              title={`切换主题色板（当前：${currentTheme.label}）`}
              aria-label="切换主题色板"
              aria-expanded={paletteOpen}
              className="inline-flex h-8 items-center gap-1.5 rounded-[8px] px-2.5 text-[12px] font-medium transition-colors hover:bg-[var(--w-surface-subtle)]"
              style={{
                background: paletteOpen ? 'var(--w-surface-subtle)' : 'transparent',
                color: paletteOpen ? 'var(--w-text)' : 'var(--w-text-muted)'
              }}
            >
              <Palette className="size-3.5" />
              <span className="hidden sm:inline">{currentTheme.label}</span>
            </motion.button>

            <AnimatePresence>
              {paletteOpen && (
                <motion.div
                  initial={{ opacity: 0, scale: 0.95, y: -4 }}
                  animate={{ opacity: 1, scale: 1, y: 0 }}
                  exit={{ opacity: 0, scale: 0.96, y: -4 }}
                  transition={{ duration: 0.14, ease: EASE_OUT }}
                  style={{ transformOrigin: 'top right' }}
                  className="v01-popover absolute right-0 top-10 z-50 w-[236px] p-1.5"
                >
                    <div className="px-2 py-1 text-[10.5px] font-semibold uppercase tracking-wider" style={{ color: 'var(--w-text-faint)' }}>
                      浅色主题
                    </div>
                    {V01_THEMES.filter((t) => t.mode === 'light').map((t) => {
                      const active = t.id === themeId;
                      return (
                        <button
                          key={t.id}
                          type="button"
                          onClick={(e) => handlePickTheme(t.id, e)}
                          className="flex w-full items-center justify-between rounded-[8px] px-2 py-1.5 text-left text-[12.5px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                          style={{ background: active ? 'var(--w-surface-subtle)' : undefined }}
                        >
                          <span className="flex items-center gap-2">
                            <span className="flex -space-x-1">
                              {t.swatches.map((hex, i) => (
                                <span
                                  key={i}
                                  className="size-3.5 rounded-full border border-black/15"
                                  style={{ background: hex }}
                                />
                              ))}
                            </span>
                            <span className="font-medium">{t.label}</span>
                          </span>
                          {active && <Check className="size-3.5" style={{ color: 'var(--w-brand)' }} />}
                        </button>
                      );
                    })}

                    <div className="mt-1 px-2 py-1 text-[10.5px] font-semibold uppercase tracking-wider" style={{ color: 'var(--w-text-faint)' }}>
                      深色主题
                    </div>
                    {V01_THEMES.filter((t) => t.mode === 'dark').map((t) => {
                      const active = t.id === themeId;
                      return (
                        <button
                          key={t.id}
                          type="button"
                          onClick={(e) => handlePickTheme(t.id, e)}
                          className="flex w-full items-center justify-between rounded-[8px] px-2 py-1.5 text-left text-[12.5px] transition-colors hover:bg-[var(--w-surface-subtle)]"
                          style={{ background: active ? 'var(--w-surface-subtle)' : undefined }}
                        >
                          <span className="flex items-center gap-2">
                            <span className="flex -space-x-1">
                              {t.swatches.map((hex, i) => (
                                <span
                                  key={i}
                                  className="size-3.5 rounded-full border border-white/20"
                                  style={{ background: hex }}
                                />
                              ))}
                            </span>
                            <span className="font-medium">{t.label}</span>
                          </span>
                          {active && <Check className="size-3.5" style={{ color: 'var(--w-brand)' }} />}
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

          {!isMac && (
            <>
              <span className="mx-1 h-4 w-px" style={{ background: 'var(--w-border-strong)' }} aria-hidden="true" />
              <div className="flex items-center gap-0.5" aria-hidden="true">
                <span className="inline-flex size-8 items-center justify-center rounded-[8px] text-[var(--w-text-muted)] opacity-75">
                  <Minus className="size-4" />
                </span>
                <span className="inline-flex size-8 items-center justify-center rounded-[8px] text-[var(--w-text-muted)] opacity-75">
                  <Maximize2 className="size-3.5" />
                </span>
                <span className="inline-flex size-8 items-center justify-center rounded-[8px] text-[var(--w-text-muted)] opacity-75">
                  <X className="size-4" />
                </span>
              </div>
            </>
          )}
        </div>
      </div>
    </header>
  );
}
