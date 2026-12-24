import { useEffect, useState, type MouseEvent as ReactMouseEvent } from 'react';
import { Copy, Maximize2, Minus, Monitor, Moon, Search, Settings, Sun, X } from 'lucide-react';
import { getHostVersions, shellKind, windowClose, windowIsMaximized, windowMinimize, windowStartDragging, windowToggleMaximize } from '../../lib/host';
import { getTheme, setTheme, subscribeTheme } from '../../lib/theme';
import { isMock, state, subscribeApiState } from '../../lib/api';
import { navigateToHash, useHashRoute } from '../../lib/router';
import { useHealth } from '../../queries/hooks';
import type { ThemeMode } from '../../lib/types';
import { cn } from '../ui/cn';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '../ui/DropdownMenu';
import { SimpleTooltip } from '../ui/Tooltip';

export interface TitlebarProps {
  onOpenCommandPalette?: () => void;
  className?: string;
}

export function WhorlLogo({ size = 28 }: { size?: number }) {
  return (
    <div
      className="flex shrink-0 items-center justify-center rounded bg-primary text-on-primary"
      style={{ width: size, height: size }}
      aria-hidden="true"
    >
      <svg
        width={Math.round(size * 0.6)}
        height={Math.round(size * 0.6)}
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.2"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        <path d="M12 12c0-1.66 1.34-3 3-3s3 1.34 3 3c0 3.31-2.69 6-6 6s-6-2.69-6-6c0-4.97 4.03-9 9-9" />
        <circle cx="12" cy="12" r="1" fill="currentColor" />
      </svg>
    </div>
  );
}

export function Titlebar({ onOpenCommandPalette, className }: TitlebarProps) {
  const [theme, setThemeState] = useState<ThemeMode>(() => getTheme());
  const [version, setVersion] = useState('0.1.0');
  const [maximized, setMaximized] = useState(false);
  const [modeLabel, setModeLabel] = useState(() => (isMock() ? '离线演示' : '本机服务'));
  const kind = shellKind();
  const isTauri = kind === 'tauri';
  const route = useHashRoute();
  const currentPath = route.path;
  const settingsActive = currentPath === '/settings';
  const health = useHealth(true);

  useEffect(() => subscribeTheme((mode) => setThemeState(mode)), []);
  useEffect(() => subscribeApiState(() => setModeLabel(isMock() ? '离线演示' : '本机服务')), []);
  useEffect(() => {
    let alive = true;
    getHostVersions().then((v) => {
      if (!alive || !v) return;
      const app = typeof v.app === 'string' && v.app && v.app !== 'web' && v.app !== 'unknown' ? v.app.replace(/^v/, '') : '';
      if (app) setVersion(app);
    }).catch(() => {});
    return () => { alive = false; };
  }, []);

  useEffect(() => {
    if (!isTauri) return;
    let alive = true;
    windowIsMaximized().then((m) => { if (alive) setMaximized(m); });
    const onResize = () => { windowIsMaximized().then((m) => { if (alive) setMaximized(m); }); };
    window.addEventListener('resize', onResize);
    return () => { alive = false; window.removeEventListener('resize', onResize); };
  }, [isTauri]);

  const themeIcon = theme === 'light' ? <Sun className="size-4" /> : theme === 'dark' ? <Moon className="size-4" /> : <Monitor className="size-4" />;
  const themeText = theme === 'light' ? '浅色' : theme === 'dark' ? '深色' : '跟随系统';

  const serviceSummary = `${modeLabel} · ${health.data ? (health.data.status === 'ok' ? '服务正常' : String(health.data.status || '运行中')) : health.isFetching ? '检测中' : '后端未连接'}${health.data?.version ? ` · v${health.data.version}` : ''} · ${state.baseUrl}`;

  const handleHeaderMouseDown = (e: ReactMouseEvent<HTMLElement>) => {
    if (!isTauri || e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, a, input, kbd, [role="menu"], [data-no-drag]')) return;
    void windowStartDragging();
  };

  const handleDoubleClick = (e: ReactMouseEvent<HTMLElement>) => {
    if (!isTauri) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, a, input, kbd')) return;
    void windowToggleMaximize().then(() => windowIsMaximized().then(setMaximized));
  };

  const toggleMaximize = async () => {
    await windowToggleMaximize();
    setMaximized(await windowIsMaximized());
  };

  return (
    <header
      data-tauri-drag-region={isTauri || undefined}
      onMouseDown={handleHeaderMouseDown}
      onDoubleClick={handleDoubleClick}
      className={cn(
        'sticky top-0 z-30 select-none bg-surface-lowest border-b border-outline-variant',
        className
      )}
    >
      <div className="w-full px-page-margin h-14 flex items-center justify-between gap-gutter-md">
        {/* 品牌与版本胶囊 */}
        <div className="flex items-center gap-gutter-sm shrink-0">
          <WhorlLogo size={28} />
          <a
            href="#/windows"
            className="font-headline text-title-sm text-on-surface hover:text-primary transition-colors duration-state-change"
          >
            Whorl
          </a>
          <SimpleTooltip content={serviceSummary} side="bottom">
            <button
              type="button"
              aria-label={`服务状态：${modeLabel}，版本 ${version}`}
              className="rounded-full bg-surface-low border border-outline-variant px-2 py-0.5 font-mono text-mono-sm text-on-surface-variant tabular-nums cursor-default transition-colors duration-state-change hover:border-primary/50"
            >
              {version}
            </button>
          </SimpleTooltip>
        </div>

        {/* 居中命令搜索按钮框 */}
        <div className="hidden md:flex items-center flex-1 max-w-md justify-center">
          <button
            type="button"
            onClick={onOpenCommandPalette}
            aria-label="打开全局搜索与命令面板"
            className="group relative flex items-center w-full sm:w-96 rounded-full bg-surface-low border border-outline-variant pl-9 pr-12 py-1.5 text-left transition-colors duration-state-change ease-state hover:border-primary/60 hover:bg-surface-container-low focus-visible:outline-none focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20"
          >
            <Search className="size-4 absolute left-3 text-on-surface-variant group-hover:text-primary transition-colors duration-state-change" aria-hidden="true" />
            <span className="truncate text-body-sm text-on-surface-variant">
              {settingsActive ? '搜索设置项、存储路径或本地接口...' : '搜索账号环境、代理节点或端口号...'}
            </span>
            <kbd className="absolute right-3 rounded bg-surface-lowest border border-outline-variant px-1.5 py-0.5 font-mono text-mono-sm text-on-surface-variant">⌘K</kbd>
          </button>
        </div>

        {/* 右侧主题、设置与桌面窗口控制 */}
        <div className="flex items-center gap-gutter-sm shrink-0">
          <DropdownMenu>
            <SimpleTooltip content={`当前主题：${themeText}（点击切换浅色 / 深色 / 跟随系统）`} side="bottom">
              <DropdownMenuTrigger
                aria-label={`切换主题，当前为${themeText}`}
                className="w-7 h-7 rounded-full inline-flex items-center justify-center text-on-surface-variant transition-colors duration-state-change ease-state hover:bg-surface-container hover:text-on-surface focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary"
              >
                {themeIcon}
              </DropdownMenuTrigger>
            </SimpleTooltip>
            <DropdownMenuContent align="end" className="min-w-[144px]">
              <DropdownMenuRadioGroup value={theme} onValueChange={(v) => setTheme(v as ThemeMode)}>
                <DropdownMenuRadioItem value="light"><Sun className="size-3.5 mr-2 text-on-surface-variant" />浅色</DropdownMenuRadioItem>
                <DropdownMenuRadioItem value="dark"><Moon className="size-3.5 mr-2 text-on-surface-variant" />深色</DropdownMenuRadioItem>
                <DropdownMenuRadioItem value="system"><Monitor className="size-3.5 mr-2 text-on-surface-variant" />跟随系统</DropdownMenuRadioItem>
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>

          <SimpleTooltip content="系统设置" side="bottom">
            <button
              type="button"
              aria-label="系统设置"
              aria-current={settingsActive ? 'page' : undefined}
              onClick={() => navigateToHash('/settings')}
              className={cn(
                'w-7 h-7 rounded-full inline-flex items-center justify-center transition-colors duration-state-change ease-state focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary',
                settingsActive
                  ? 'bg-surface-container text-primary'
                  : 'text-on-surface-variant hover:bg-surface-container hover:text-on-surface'
              )}
            >
              <Settings className="size-[18px]" aria-hidden="true" />
            </button>
          </SimpleTooltip>

          {isTauri && (
            <>
              <span className="h-4 w-px bg-outline-variant" aria-hidden="true" />
              <div role="group" aria-label="窗口控制" className="flex items-center gap-gutter-xs">
                <button
                  type="button"
                  aria-label="最小化窗口"
                  onClick={() => { void windowMinimize(); }}
                  className="w-7 h-7 rounded-full inline-flex items-center justify-center text-on-surface-variant transition-colors duration-state-change ease-state hover:bg-surface-container hover:text-on-surface focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary"
                >
                  <Minus className="size-4" aria-hidden="true" />
                </button>
                <button
                  type="button"
                  aria-label={maximized ? '还原窗口' : '最大化窗口'}
                  onClick={() => { void toggleMaximize(); }}
                  className="w-7 h-7 rounded-full inline-flex items-center justify-center text-on-surface-variant transition-colors duration-state-change ease-state hover:bg-surface-container hover:text-on-surface focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary"
                >
                  {maximized ? <Copy className="size-3.5" aria-hidden="true" /> : <Maximize2 className="size-3.5" aria-hidden="true" />}
                </button>
                <button
                  type="button"
                  aria-label="关闭窗口"
                  onClick={() => { void windowClose(); }}
                  className="w-7 h-7 rounded-full inline-flex items-center justify-center text-on-surface-variant transition-colors duration-state-change ease-state hover:bg-error-container hover:text-on-error-container focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-error"
                >
                  <X className="size-4" aria-hidden="true" />
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </header>
  );
}
