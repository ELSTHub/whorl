import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { QueryClientProvider, useQueryClient } from '@tanstack/react-query';
import { MotionConfig, AnimatePresence, motion } from 'motion/react';
import { Toaster } from 'sonner';
import { message } from './components/ui/message';
import { initHostConnection, state as apiState } from './lib/api';
import { onUpdateAvailable } from './lib/host';
import { getKernelUpdateInfo, isKernelRowInstalled } from './lib/kernel-download';
import { V01_THEMES, getV01Theme, persistV01Theme, type ThemeId } from './lib/v01';
import { useDocumentTitle } from './lib/document-title';
import type { WindowModel, WindowTemplate } from './lib/types';
import { queryClient } from './queries/client';
import { queryKeys } from './queries/keys';
import { useKernels, useSettings, useWindows } from './queries/hooks';
import { AutoHideMagnifyDock, type RouteId } from './components/ModernNavs';
import { V01Titlebar } from './components/Titlebar';
import { WindowsWorkbench } from './components/WindowsWorkbench';
import { ExtensionsView } from './components/ExtensionsView';
import { SettingsView } from './components/SettingsView';
import { KernelUpgradeModal } from './components/KernelUpgradeModal';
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
    route: h.startsWith('/settings') ? 'settings' : h.startsWith('/extensions') ? 'extensions' : 'windows',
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
  const [trashOpen, setTrashOpen] = useState(false);
  useDocumentTitle(route === 'windows' && trashOpen ? 'trash' : route);
  const [themeId, setThemeId] = useState<ThemeId>(() => getV01Theme());
  const [lastLightTheme, setLastLightTheme] = useState<ThemeId>(() => {
    const id = getV01Theme();
    if ((V01_THEMES.find((t) => t.id === id) ?? V01_THEMES[0]).mode === 'light') return id;
    return id === 'high-contrast-dark' ? 'high-contrast-light' : 'light';
  });
  const [lastDarkTheme, setLastDarkTheme] = useState<ThemeId>(() => {
    const id = getV01Theme();
    if ((V01_THEMES.find((t) => t.id === id) ?? V01_THEMES[0]).mode === 'dark') return id;
    return id === 'high-contrast-light' ? 'high-contrast-dark' : 'deep-reef';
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
  const [templatePreset, setTemplatePreset] = useState<WindowTemplate | null>(null);
  const [riskTarget, setRiskTarget] = useState<WindowModel | null>(null);
  const [bundleState, setBundleState] = useState<{ mode: 'import' | 'export' | null; win: WindowModel | null }>({
    mode: null,
    win: null
  });
  const [deleteTarget, setDeleteTarget] = useState<WindowModel | null>(null);
  const [onboardingOpen, setOnboardingOpen] = useState(false);
  const [updateVersion, setUpdateVersion] = useState<string | null>(null);
  const [updateFocusToken, setUpdateFocusToken] = useState(0);
  const [kernelUpgradeOpen, setKernelUpgradeOpen] = useState(false);
  const kernelUpgradeCheckedRef = useRef(false);
  const onboardingCheckedRef = useRef(false);
  const settingsQuery = useSettings();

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
        setTrashOpen(false);
        setEditingWin(null);
        setFormOpen(true);
        window.history.replaceState(null, '', '#/windows');
        return;
      }
      setTrashOpen(false);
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
      const text = detail.desc ? `${detail.title}：${detail.desc}` : detail.title;
      if (detail.type === 'error') message.error(text);
      else if (detail.type === 'ok') message.success(text);
      else if (detail.type === 'warning') message.warning(text);
      else message.info(text);
    };
    window.addEventListener('whorl:toast', handler);
    return () => window.removeEventListener('whorl:toast', handler);
  }, []);

  // 启动检测到旧版内核时提示升级（每会话最多一次；取消后可在设置页手动升级）
  useEffect(() => {
    if (kernelUpgradeCheckedRef.current || sessionDismissed() || apiState.mockMode === 'on' || apiState.degraded) return;
    if (!kernelsQuery.isSuccess || !settingsQuery.isSuccess) return;
    const info = getKernelUpdateInfo(kernelsQuery.data, settingsQuery.data);
    if (!info.available) return;
    kernelUpgradeCheckedRef.current = true;
    setKernelUpgradeOpen(true);
  }, [kernelsQuery.isSuccess, kernelsQuery.data, settingsQuery.isSuccess, settingsQuery.data]);

  // 启动握手完成后刷新查询
  useEffect(() => {
    void initHostConnection().then((ok) => {
      if (ok) {
        void queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
        void queryClient.invalidateQueries({ queryKey: queryKeys.trash.all });
        void queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all });
        void queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
      }
    }).catch(() => {});
  }, []);

  // 仅当本地没有任何可用内核时才弹出首次下载引导（每会话一次）
  useEffect(() => {
    if (onboardingCheckedRef.current || onboardingOpen || kernelUpgradeOpen) return;
    if (sessionDismissed() || apiState.mockMode === 'on' || apiState.degraded) return;
    if (!kernelsQuery.isSuccess || !settingsQuery.isSuccess) return;
    const hasAnyKernel =
      (kernelsQuery.data || []).some((k) => isKernelRowInstalled(k)) ||
      Boolean(settingsQuery.data?.kernelPath && String(settingsQuery.data.kernelPath).trim());
    onboardingCheckedRef.current = true;
    if (!hasAnyKernel) setOnboardingOpen(true);
  }, [kernelsQuery.isSuccess, kernelsQuery.data, settingsQuery.isSuccess, settingsQuery.data, onboardingOpen, kernelUpgradeOpen]);

  useEffect(() => onUpdateAvailable((p) => {
    setUpdateVersion(p.version);
  }), []);

  const navigate = useCallback((next: RouteId) => {
    setTrashOpen(false);
    setRouteState(next);
    const targetHash = next === 'settings' ? '#/settings' : next === 'extensions' ? '#/extensions' : '#/windows';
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
    setTemplatePreset(null);
    setFormOpen(true);
  }, []);

  const handleOpenKernelSetup = useCallback(() => {
    navigate('settings');
  }, [navigate]);

  return (
    <MotionConfig reducedMotion="user">
      <div className="flex h-dvh flex-col overflow-hidden" style={{ background: 'var(--w-bg)', color: 'var(--w-text)' }}>
        <a
          href="#main-content"
          onClick={(e) => {
            e.preventDefault();
            document.getElementById('main-content')?.focus();
          }}
          className="sr-only focus:not-sr-only focus:fixed focus:left-3 focus:top-3 focus:z-[120] focus:rounded-[8px] focus:px-3 focus:py-1.5 focus:text-[13px] focus:font-medium focus:shadow-md focus:outline-none focus:ring-2 focus:ring-[var(--w-brand)]"
          style={{
            background: 'var(--w-surface)',
            color: 'var(--w-text)',
            border: '1px solid var(--w-border-strong)'
          }}
        >
          跳到主要内容
        </a>

        <V01Titlebar
          route={route}
          themeId={themeId}
          resolvedDark={resolvedDark}
          updateVersion={updateVersion}
          onNavigate={navigate}
          onClickUpdatePill={() => {
            setUpdateFocusToken((n) => n + 1);
            navigate('settings');
          }}
          onSelectTheme={selectTheme}
          onToggleLightDark={toggleLightDark}
        />

        <main
          id="main-content"
          tabIndex={-1}
          className={
            route === 'settings'
              ? 'whorl-scroll min-h-0 flex-1 overflow-y-auto overflow-x-hidden pb-24 focus:outline-none'
              : 'flex min-h-0 flex-1 flex-col overflow-hidden pb-20 focus:outline-none'
          }
        >
          <AnimatePresence mode="wait">
            {route === 'windows' ? (
              <motion.div
                key="view-windows"
                initial={{ opacity: 0, y: 5 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
                className="flex min-h-0 flex-1 flex-col"
              >
                <WindowsWorkbench
                  trashOpen={trashOpen}
                  onTrashOpenChange={setTrashOpen}
                  onNewWindow={openNewWindowModal}
                  onApplyTemplate={(tpl) => {
                    setEditingWin(null);
                    setTemplatePreset(tpl);
                    setFormOpen(true);
                  }}
                  onEditWindow={(win) => {
                    setTemplatePreset(null);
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
            ) : route === 'extensions' ? (
              <motion.div
                key="view-extensions"
                initial={{ opacity: 0, y: 5 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
                className="flex min-h-0 flex-1 flex-col"
              >
                <ExtensionsView />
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
                  runningCount={runningCount}
                  updateVersion={updateVersion}
                  focusUpdateToken={updateFocusToken}
                  onUpdateVersionChange={setUpdateVersion}
                  onBack={() => navigate('windows')}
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

        <KernelUpgradeModal
          open={kernelUpgradeOpen}
          targetVersion={getKernelUpdateInfo(kernelsQuery.data, settingsQuery.data).targetVersion}
          onClose={() => {
            rememberKernelDismiss();
            setKernelUpgradeOpen(false);
          }}
        />

        <KernelOnboardingModal
          open={onboardingOpen}
          onComplete={() => {
            setOnboardingOpen(false);
            void queryClient.invalidateQueries({ queryKey: queryKeys.kernels.all });
            void queryClient.invalidateQueries({ queryKey: queryKeys.settings.all });
            void queryClient.invalidateQueries({ queryKey: queryKeys.windows.all });
            message.success('内核已就绪');
          }}
          onClose={() => {
            rememberKernelDismiss();
            setOnboardingOpen(false);
          }}
        />

        <WindowFormModal
          open={formOpen}
          editing={editingWin}
          templatePreset={!editingWin ? templatePreset : null}
          nextAutoNumber={windows.length + 1}
          onClose={() => {
            setFormOpen(false);
            setEditingWin(null);
            setTemplatePreset(null);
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
          closeButton
          containerAriaLabel="通知"
          toastOptions={{ closeButtonAriaLabel: '关闭提示' }}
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
