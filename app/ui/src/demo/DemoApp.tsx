import { useCallback, useEffect, useMemo, useState } from 'react';
import { AnimatePresence, MotionConfig, motion } from 'motion/react';
import { Toaster, toast } from 'sonner';
import { AutomationPreviewView, ProxiesPreviewView } from './ExtraDemoViews';
import {
  DEMO_CURRENT_VERSION,
  DEMO_NEXT_VERSION,
  INITIAL_V01_WINDOWS,
  V01_THEMES,
  pickWeightedDesktopScreen,
  type ThemeId,
  type V01WindowProfile
} from './mockData';
import { AutoHideMagnifyDock, type DemoRouteId } from './ModernNavs';
import { EASE_OUT, transitionPaletteChange } from './motion';
import {
  BundleModal,
  DeleteConfirmModal,
  KernelOnboardingModal,
  RiskCheckModal,
  UpdateGuardModal
} from './SecondaryModals';
import { SettingsView } from './SettingsView';
import { V01Titlebar } from './Titlebar';
import { WindowFormModal, type WindowFormDraft } from './WindowFormModal';
import { WindowsWorkbench } from './WindowsWorkbench';

export function DemoApp() {
  const [route, setRoute] = useState<DemoRouteId>('windows');
  const [themeId, setThemeId] = useState<ThemeId>('light');
  const [lastLightTheme, setLastLightTheme] = useState<ThemeId>('light');
  const [lastDarkTheme, setLastDarkTheme] = useState<ThemeId>('deep-reef');

  const currentThemeMeta = V01_THEMES.find((t) => t.id === themeId) ?? V01_THEMES[0];
  const resolvedDark = currentThemeMeta.mode === 'dark';

  const [windows, setWindows] = useState<V01WindowProfile[]>(INITIAL_V01_WINDOWS);
  const [backupWindows, setBackupWindows] = useState<V01WindowProfile[] | null>(null);
  const [pendingIds, setPendingIds] = useState<Set<string>>(() => new Set());
  const [pulseId, setPulseId] = useState<string | null>(null);

  // 4 light modals + delete/update confirmation guards
  const [onboardingOpen, setOnboardingOpen] = useState(false);
  const [formOpen, setFormOpen] = useState(false);
  const [editingWin, setEditingWin] = useState<V01WindowProfile | null>(null);
  const [riskTarget, setRiskTarget] = useState<V01WindowProfile | null>(null);
  const [bundleState, setBundleState] = useState<{ mode: 'import' | 'export' | null; targetName?: string }>({
    mode: null
  });
  const [deleteTarget, setDeleteTarget] = useState<V01WindowProfile | null>(null);

  // Backend & Updater state
  const [backendDown, setBackendDown] = useState(false);
  const [restartingBackend, setRestartingBackend] = useState(false);
  const [updateVersion, setUpdateVersion] = useState<string | null>(DEMO_NEXT_VERSION);
  const [updateGuardOpen, setUpdateGuardOpen] = useState(false);
  const [updateInstalling, setUpdateInstalling] = useState(false);
  const [updateProgress, setUpdateProgress] = useState(0);

  const selectTheme = useCallback((id: ThemeId, origin?: { x: number; y: number }) => {
    if (id === themeId) return;
    const meta = V01_THEMES.find((t) => t.id === id) ?? V01_THEMES[0];
    if (meta.mode === 'light') setLastLightTheme(id);
    else setLastDarkTheme(id);

    transitionPaletteChange(() => {
      document.documentElement.setAttribute('data-v01-theme', id);
      setThemeId(id);
    }, origin);
  }, [themeId]);

  const toggleLightDark = useCallback((origin?: { x: number; y: number }) => {
    selectTheme(resolvedDark ? lastLightTheme : lastDarkTheme, origin);
  }, [resolvedDark, lastLightTheme, lastDarkTheme, selectTheme]);

  useEffect(() => {
    document.documentElement.setAttribute('data-v01-theme', themeId);
  }, [themeId]);

  useEffect(() => {
    if (!updateInstalling) return;
    const t = window.setInterval(() => {
      setUpdateProgress((p) => {
        const next = Math.min(100, p + Math.floor(12 + Math.random() * 14));
        if (next >= 100) {
          setUpdateInstalling(false);
          setUpdateVersion(null);
          toast.success('更新下载并校验完成（Mock）');
        }
        return next;
      });
    }, 220);
    return () => window.clearInterval(t);
  }, [updateInstalling]);

  const runningCount = useMemo(
    () => windows.filter((w) => w.status === 'running').length,
    [windows]
  );

  const handleToggleRun = useCallback((win: V01WindowProfile) => {
    if (pendingIds.has(win.id)) return;
    setPendingIds((prev) => new Set(prev).add(win.id));
    const wasRunning = win.status === 'running';
    const toastId = toast.loading(wasRunning ? `正在关闭「${win.name}」…` : `正在打开「${win.name}」…`);

    window.setTimeout(() => {
      setWindows((prev) =>
        prev.map((item) =>
          item.id === win.id
            ? { ...item, status: wasRunning ? 'stopped' : 'running' }
            : item
        )
      );
      setPendingIds((prev) => {
        const next = new Set(prev);
        next.delete(win.id);
        return next;
      });

      if (!wasRunning) {
        setPulseId(win.id);
        window.setTimeout(() => setPulseId((cur) => (cur === win.id ? null : cur)), 700);
      }

      toast.success(
        wasRunning
          ? `已关闭「${win.name}」`
          : `已打开「${win.name}」 · ${win.windowWidth}×${win.windowHeight}`,
        { id: toastId }
      );
    }, 480);
  }, [pendingIds]);

  const handleSubmitForm = useCallback((draft: WindowFormDraft, editingId?: string) => {
    if (editingId) {
      setWindows((prev) =>
        prev.map((w) => {
          if (w.id !== editingId) return w;
          const isDirect = draft.proxyMode === 'direct' || draft.proxyMode === 'system';
          return {
            ...w,
            name: draft.name,
            remark: draft.remark,
            proxyMode: draft.proxyMode,
            proxyHost: draft.proxyHost,
            proxyPort: draft.proxyPort,
            proxyUser: draft.proxyUser,
            proxyPass: draft.proxyPass,
            exitIp: isDirect ? '本机直连' : draft.proxyHost,
            windowWidth: draft.windowWidth,
            windowHeight: draft.windowHeight,
            autoFollowExit: draft.autoFollowExit,
            declaredTimezone: draft.declaredTimezone,
            declaredLocale: draft.declaredLocale,
            webrtc: draft.webrtc,
            startUrl: draft.startUrl
          };
        })
      );
      toast.success(`已保存「${draft.name}」`);
    } else {
      const isDirect = draft.proxyMode === 'direct' || draft.proxyMode === 'system';
      const created: V01WindowProfile = {
        id: `w-${Date.now()}`,
        name: draft.name,
        remark: draft.remark,
        status: 'stopped',
        proxyMode: draft.proxyMode,
        proxyHost: draft.proxyHost,
        proxyPort: draft.proxyPort,
        proxyUser: draft.proxyUser,
        proxyPass: draft.proxyPass,
        exitIp: isDirect ? '本机直连' : draft.proxyHost,
        exitCity: isDirect ? 'Local' : 'Tokyo',
        exitIsp: isDirect ? 'Direct Connection' : 'Residential Relay (Mock)',
        exitTimezone: isDirect ? 'Asia/Shanghai' : 'Asia/Tokyo',
        exitLocale: isDirect ? 'zh-CN' : 'ja-JP',
        declaredTimezone: draft.autoFollowExit ? (isDirect ? 'Asia/Shanghai' : 'Asia/Tokyo') : draft.declaredTimezone,
        declaredLocale: draft.autoFollowExit ? (isDirect ? 'zh-CN' : 'ja-JP') : draft.declaredLocale,
        autoFollowExit: draft.autoFollowExit,
        riskChanged: false,
        screen: pickWeightedDesktopScreen(),
        windowWidth: draft.windowWidth,
        windowHeight: draft.windowHeight,
        webrtc: draft.webrtc,
        startUrl: draft.startUrl,
        _internalSeed: Math.floor(1000000 + Math.random() * 8999999)
      };
      setWindows((prev) => [created, ...prev]);
      toast.success(`已创建「${created.name}」 · ${created.screen.displayLabel}`);
    }
    setFormOpen(false);
    setEditingWin(null);
  }, []);

  const handleAlignRisk = useCallback((id: string) => {
    setWindows((prev) =>
      prev.map((w) =>
        w.id === id
          ? {
              ...w,
              declaredTimezone: w.exitTimezone,
              declaredLocale: w.exitLocale,
              riskChanged: false,
              riskPrevious: undefined
            }
          : w
      )
    );
    setRiskTarget(null);
    toast.success('已按出口 IP 对齐时区与语言');
  }, []);

  const handleConfirmDelete = useCallback((id: string) => {
    const target = windows.find((w) => w.id === id);
    setWindows((prev) => prev.filter((w) => w.id !== id));
    setDeleteTarget(null);
    toast.success(target ? `已删除「${target.name}」` : '已删除窗口');
  }, [windows]);

  const handleRestartBackend = () => {
    setRestartingBackend(true);
    window.setTimeout(() => {
      setRestartingBackend(false);
      setBackendDown(false);
      toast.success('本地服务已恢复连接');
    }, 600);
  };

  const beginUpdateInstall = () => {
    if (runningCount > 0) {
      setWindows((prev) => prev.map((w) => (w.status === 'running' ? { ...w, status: 'stopped' } : w)));
    }
    setUpdateGuardOpen(false);
    setUpdateProgress(0);
    setUpdateInstalling(true);
  };

  const openNewWindowModal = () => {
    setEditingWin(null);
    setFormOpen(true);
  };

  return (
    <MotionConfig reducedMotion="user">
      <div className="flex h-dvh flex-col overflow-hidden" style={{ background: 'var(--w-bg)', color: 'var(--w-text)' }}>
        <V01Titlebar
          route={route}
          themeId={themeId}
          resolvedDark={resolvedDark}
          currentVersion={DEMO_CURRENT_VERSION}
          updateVersion={updateVersion}
          onNavigate={setRoute}
          onClickUpdatePill={() => setRoute('settings')}
          onSelectTheme={selectTheme}
          onToggleLightDark={toggleLightDark}
        />

        <main className="whorl-scroll flex-1 overflow-y-auto overflow-x-hidden pb-24">
          <AnimatePresence mode="wait">
            {route === 'windows' && (
              <motion.div
                key="view-windows"
                initial={{ opacity: 0, y: 5 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
              >
                <WindowsWorkbench
                  windows={windows}
                  pendingIds={pendingIds}
                  pulseId={pulseId}
                  backendDown={backendDown}
                  restartingBackend={restartingBackend}
                  onRestartBackend={handleRestartBackend}
                  onToggleRun={handleToggleRun}
                  onNewWindow={openNewWindowModal}
                  onEditWindow={(win) => {
                    setEditingWin(win);
                    setFormOpen(true);
                  }}
                  onRiskCheck={(win) => setRiskTarget(win)}
                  onExportBundle={(win) => setBundleState({ mode: 'export', targetName: win.name })}
                  onImportBundle={() => setBundleState({ mode: 'import' })}
                  onRequestDelete={(win) => setDeleteTarget(win)}
                />
              </motion.div>
            )}

            {route === 'proxies' && (
              <motion.div
                key="view-proxies"
                initial={{ opacity: 0, y: 5 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
              >
                <ProxiesPreviewView />
              </motion.div>
            )}

            {route === 'automation' && (
              <motion.div
                key="view-automation"
                initial={{ opacity: 0, y: 5 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
              >
                <AutomationPreviewView />
              </motion.div>
            )}

            {route === 'settings' && (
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
                  currentVersion={DEMO_CURRENT_VERSION}
                  updateVersion={updateVersion}
                  onBack={() => setRoute('windows')}
                  onSelectTheme={selectTheme}
                  onRequestInstallUpdate={() => {
                    if (runningCount > 0) setUpdateGuardOpen(true);
                    else beginUpdateInstall();
                  }}
                  updateInstalling={updateInstalling}
                  updateProgress={updateProgress}
                  onPreviewOnboarding={() => setOnboardingOpen(true)}
                  onToggleBackendDown={() => {
                    setBackendDown((v) => !v);
                    setRoute('windows');
                  }}
                  backendDown={backendDown}
                  onToggleEmptyDemo={() => {
                    if (backupWindows) {
                      setWindows(backupWindows);
                      setBackupWindows(null);
                    } else {
                      setBackupWindows(windows);
                      setWindows([]);
                    }
                    setRoute('windows');
                  }}
                  isEmptyDemo={backupWindows !== null}
                  onRequestRemoveKernel={() => {
                    setWindows((prev) => prev.map((w) => (w.status === 'running' ? { ...w, status: 'stopped' } : w)));
                  }}
                />
              </motion.div>
            )}
          </AnimatePresence>
        </main>

        {/* Chosen Navigation: Raised Auto-Hide Magnify Dock (0.3s hover trigger, crisp 160ms spring) */}
        <AutoHideMagnifyDock
          route={route}
          onSelect={setRoute}
          onNewWindow={openNewWindowModal}
        />

        {/* 4 Light Modals + Confirmation Guards */}
        <KernelOnboardingModal
          open={onboardingOpen}
          onComplete={() => {
            setOnboardingOpen(false);
            toast.success('内核已就绪');
          }}
          onClose={() => setOnboardingOpen(false)}
        />

        <WindowFormModal
          open={formOpen}
          editing={editingWin}
          nextAutoNumber={windows.length + 1}
          onClose={() => {
            setFormOpen(false);
            setEditingWin(null);
          }}
          onSubmit={handleSubmitForm}
        />

        <RiskCheckModal
          target={riskTarget}
          onClose={() => setRiskTarget(null)}
          onAlign={handleAlignRisk}
        />

        <BundleModal
          mode={bundleState.mode}
          targetName={bundleState.targetName}
          onClose={() => setBundleState({ mode: null })}
          onSuccess={(mode) => {
            setBundleState({ mode: null });
            toast.success(mode === 'import' ? '已导入加密备份（Mock）' : '已生成 .whorl 加密归档（Mock）');
          }}
        />

        <DeleteConfirmModal
          target={deleteTarget}
          onClose={() => setDeleteTarget(null)}
          onConfirm={handleConfirmDelete}
        />

        <UpdateGuardModal
          open={updateGuardOpen}
          runningCount={runningCount}
          targetVersion={updateVersion || DEMO_NEXT_VERSION}
          onClose={() => setUpdateGuardOpen(false)}
          onConfirm={beginUpdateInstall}
        />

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
