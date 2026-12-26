import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { QueryClientProvider, useQueryClient } from '@tanstack/react-query';
import { MotionConfig, AnimatePresence, motion } from 'motion/react';
import { Toaster, toast } from 'sonner';
import { initHostConnection, state as apiState } from './lib/api';
import { onUpdateAvailable } from './lib/host';
import { isDefaultKernelReady } from './lib/kernel-download';
import { V01_THEMES, getV01Theme, persistV01Theme, type ThemeId } from './lib/v01';
import type { WindowModel } from './lib/types';
import { queryClient } from './queries/client';
import { queryKeys } from './queries/keys';
import { useKernels, useWindows } from './queries/hooks';
import { AutoHideMagnifyDock, type RouteId } from './components/ModernNavs';
import { V01Titlebar } from './components/Titlebar';
import { WindowsWorkbench } from './components/WindowsWorkbench';
import { SettingsView } from './components/SettingsView';
import { WindowFormModal } from './components/WindowFormModal';
import {
  BundleModal,
  DeleteConfirmModal,
  KernelOnboardingModal,
  RiskCheckModal
} from './components/SecondaryModals';
import { EASE_OUT, transitionPaletteChange } from './components/motion';

const SESSION_KERNEL_DISMISS = 'whorl.v01.kernelOnboardingDismissed';

function routeFromHash(hash: string): { route: RouteId; newWindow: boolean } {
  const h = hash.replace(/^#/, '');
  return {
    route: h.startsWith('/settings') ? 'settings' : 'windows',
    newWindow: h === '/windows/new' || h.startsWith('/windows/new?')
  };
}

function sessionDismissed(): boolean {
  try { return sessionStorage.getItem(SESSION_KERNEL_DISMISS) === '1'; } catch { return false; }
}

function rememberKernelDismiss(): void {
  try { sessionStorage.setItem(SESSION_KERNEL_DISMISS, '1'); } catch { /* ignore */ }
}

function WorkbenchApp() {
  const queryClient = useQueryClient();
  const initialHash = useMemo(
    () => routeFromHash(typeof window !== 'undefined' ? window.location.hash : ''),
    []
  );

  const [route, setRouteState] = useState<RouteId>(initialHash.route);
  const [themeId, setThemeId] = useState<ThemeId>(() => getV01Theme());
  const [lastLightTheme, setLastLightTheme] = useState<ThemeId>(() => {
    const id = getV01Theme();
    return (V01_THEMES.find((t) => t.id === id) ?? V01_THEMES[0]).mode === 'light' ? id : 'light';
  });
  const [lastDarkTheme, setLastDarkTheme] = useState<ThemeId>(() => {
    const id = getV01Theme();
    return (V01_THEMES.find((t) => t.id === id) ?? V01_THEMES[0]).mode === 'dark' ? id : 'deep-reef';
  });

  const currentThemeMeta = V01_THEMES.find((t) => t.id === themeId) ?? V01_THEMES[0];
  const resolvedDark = currentThemeMeta.mode === 'dark';

  const windowsQuery = useWindows();
  const kernelsQuery = useKernels();
  const windows = useMemo(() => windowsQuery.data ?? [], [windowsQuery.data]);
  const runningCount = useMemo(
    () => windows.filter((w) => w.status === 'running' || w.running === true).length,
    [windows]
  );

  const [formOpen, setFormOpen] = useState(() => initialHash.newWindow);
  const [editingWin, setEditingWin] = useState<WindowModel | null>(null);
  const [riskTarget, setRiskTarget] = useState<WindowModel | null>(null);
  const [bundleState, setBundleState] = useState<{ mode: 'import' | 'export' | null; win: WindowModel | null }>({
    mode: null,
    win: null
  });
  const [deleteTarget, setDeleteTarget] = useState<WindowModel | null>(null);
  const [onboardingOpen, setOnboardingOpen] = useState(false);
  const [updateVersion, setUpdateVersion] = useState<string | null>(null);
  const onboardingCheckedRef = useRef(false);

  useEffect(() => {
    persistV01Theme(themeId);
  }, [themeId]);

  useEffect(() => {
    if (initialHash.newWindow) window.history.replaceState(null, '', '#/windows');
  }, [initialHash.newWindow]);

  useEffect(() => {
    const onHashChange = () => {
      const h = window.location.hash.replace(/^#/, '');
      if (h === '/windows/new') {
        setEditingWin(null);
        setFormOpen(true);
        window.history.replaceState(null, '', '#/windows');
        return;
      }
      setRouteState(routeFromHash(window.location.hash).route);
    };
    window.addEventListener('hashchange', onHashChange);
    return () => window.removeEventListener('hashchange', onHashChange);
  }, []);

  // 桥接旧 notifyToast 事件到 sonner
  useEffect(() => {
    const handler = (ev: Event) => {
      const detail = (ev as CustomEvent<{ title?: string; desc?: string; type?: string }>).detail;
      if (!detail?.title) return;
      if (detail.type === 'error') toast.error(detail.title, { description: detail.desc });
      else if (detail.type === 'ok') toast.success(detail.title, { description: detail.desc });
      else if (detail.type === 'warning') toast.warning(detail.title, { description: detail.desc });
      else toast.info(detail.title, { description: detail.desc });
    };
    window.addEventListener('whorl:toast', handler);
    return () => window.removeEventListener('whorl:toast', handler);
  }, []);

  // 启动握手完成后刷新查询
  useEffect(() => {
    void initHostConnection().then((ok) => {
      if (ok) {
        void queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
        void queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all });
        void queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
      }
    }).catch(() => {});
  }, []);

  // 后端连接成功且默认内核未安装时自动弹出首次引导（每会话一次）
  useEffect(() => {
    if (onboardingCheckedRef.current || onboardingOpen) return;
    if (sessionDismissed() || apiState.mockMode === 'on' || apiState.degraded) return;
    if (!kernelsQuery.isSuccess) return;
    if (isDefaultKernelReady(kernelsQuery.data, undefined)) {
      onboardingCheckedRef.current = true;
      return;
    }
    onboardingCheckedRef.current = true;
    setOnboardingOpen(true);
  }, [kernelsQuery.isSuccess, kernelsQuery.data, windowsQuery.isSuccess, onboardingOpen]);

  useEffect(() => onUpdateAvailable((p) => setUpdateVersion(p.version)), []);

  const navigate = useCallback((next: RouteId) => {
    setRouteState(next);
    const targetHash = next === 'settings' ? '#/settings' : '#/windows';
    if (window.location.hash !== targetHash) {
      window.history.replaceState(null, '', targetHash);
    }
  }, []);

  const selectTheme = useCallback((id: ThemeId, origin?: { x: number; y: number }) => {
    const meta = V01_THEMES.find((t) => t.id === id) ?? V01_THEMES[0];
    if (meta.mode === 'light') setLastLightTheme(id);
    else setLastDarkTheme(id);
    transitionPaletteChange(() => {
      persistV01Theme(id);
      setThemeId(id);
    }, origin);
  }, []);

  const toggleLightDark = useCallback((origin?: { x: number; y: number }) => {
    selectTheme(resolvedDark ? lastLightTheme : lastDarkTheme, origin);
  }, [resolvedDark, lastLightTheme, lastDarkTheme, selectTheme]);

  const openNewWindowModal = useCallback(() => {
    setEditingWin(null);
    setFormOpen(true);
  }, []);

  const handleOpenKernelSetup = useCallback(() => {
    navigate('settings');
  }, [navigate]);

  return (
    <MotionConfig reducedMotion="user">
      <div className="flex h-dvh flex-col overflow-hidden" style={{ background: 'var(--w-bg)', color: 'var(--w-text)' }}>
        <V01Titlebar
          route={route}
          themeId={themeId}
          resolvedDark={resolvedDark}
          updateVersion={updateVersion}
          onNavigate={navigate}
          onClickUpdatePill={() => navigate('settings')}
          onSelectTheme={selectTheme}
          onToggleLightDark={toggleLightDark}
        />

        <main className="whorl-scroll flex-1 overflow-y-auto overflow-x-hidden pb-24">
          <AnimatePresence mode="wait">
            {route === 'windows' ? (
              <motion.div
                key="view-windows"
                initial={{ opacity: 0, y: 5 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
              >
                <WindowsWorkbench
                  onNewWindow={openNewWindowModal}
                  onEditWindow={(win) => {
                    setEditingWin(win);
                    setFormOpen(true);
                  }}
                  onRiskCheck={(win) => setRiskTarget(win)}
                  onExportBundle={(win) => setBundleState({ mode: 'export', win })}
                  onImportBundle={() => setBundleState({ mode: 'import', win: null })}
                  onRequestDelete={(win) => setDeleteTarget(win)}
                  onOpenKernelSetup={handleOpenKernelSetup}
                />
              </motion.div>
            ) : (
              <motion.div
                key="view-settings"
                initial={{ opacity: 0, y: 5 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
              >
                <SettingsView
                  themeId={themeId}
                  runningCount={runningCount}
                  updateVersion={updateVersion}
                  onUpdateVersionChange={setUpdateVersion}
                  onBack={() => navigate('windows')}
                  onSelectTheme={selectTheme}
                />
              </motion.div>
            )}
          </AnimatePresence>
        </main>

        <AutoHideMagnifyDock
          route={route}
          onSelect={navigate}
          onNewWindow={openNewWindowModal}
        />

        <KernelOnboardingModal
          open={onboardingOpen}
          onComplete={() => {
            setOnboardingOpen(false);
            void queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all });
            void queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
            void queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
            toast.success('内核已就绪');
          }}
          onClose={() => {
            rememberKernelDismiss();
            setOnboardingOpen(false);
          }}
        />

        <WindowFormModal
          open={formOpen}
          editing={editingWin}
          nextAutoNumber={windows.length + 1}
          onClose={() => {
            setFormOpen(false);
            setEditingWin(null);
          }}
        />

        <RiskCheckModal target={riskTarget} onClose={() => setRiskTarget(null)} />

        <BundleModal
          mode={bundleState.mode}
          targetWindow={bundleState.win}
          targetName={bundleState.win?.name}
          onClose={() => setBundleState({ mode: null, win: null })}
        />

        <DeleteConfirmModal target={deleteTarget} onClose={() => setDeleteTarget(null)} />

        <Toaster
          position="top-center"
          offset={60}
          duration={2400}
          theme={resolvedDark ? 'dark' : 'light'}
        />
      </div>
    </MotionConfig>
  );
}

export default function App() {
  return (
    <QueryClientProvider client={queryClient}>
      <WorkbenchApp />
    </QueryClientProvider>
  );
}
