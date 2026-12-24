import { Suspense, lazy, useEffect, useMemo } from 'react';
import { QueryClientProvider } from '@tanstack/react-query';
import { queryClient } from './queries/client';
import { matchWindowEditRoute, navigateToHash, useHashRoute, WindowFormDrawerProvider } from './lib/router';
import { AppShell } from './components/shell/AppShell';
import { SkeletonList } from './components/ui';
import { WindowsPage } from './features/windows/WindowsPage';
import { useWindows } from './queries/hooks';
import type { SettingsTab } from './features/settings/SettingsPage';
import type { WindowModel } from './lib/types';

const loadWindowConfigPage = () => import('./features/window-form/WindowConfigPage');
const loadSettingsPage = () => import('./features/settings/SettingsPage');

const WindowConfigPage = lazy(() =>
  loadWindowConfigPage().then((m) => ({ default: m.WindowConfigPage ?? m.default }))
);
const SettingsPage = lazy(() =>
  loadSettingsPage().then((m) => ({ default: m.SettingsPage ?? m.default }))
);

const SETTINGS_TABS: SettingsTab[] = ['general', 'connection', 'storage', 'updates'];

/** 兼容以 id / seq / 名称传入的编辑路径参数，统一解析为真实窗口 id。 */
function WindowConfigRoute({ editId }: { editId: string }) {
  const windowsQ = useWindows();
  const resolvedId = useMemo(() => {
    const list: WindowModel[] = windowsQ.data || [];
    const exact = list.find((w) => w.id === editId);
    if (exact) return exact.id;
    const bySeqOrName = list.find((w) => String(w.seq) === editId || w.name === editId);
    return bySeqOrName ? bySeqOrName.id : editId;
  }, [editId, windowsQ.data]);

  return <WindowConfigPage editId={resolvedId} />;
}

function RouteView() {
  const route = useHashRoute();
  const { path } = route;

  useEffect(() => {
    if (path !== '/windows' && path !== '/settings' && !matchWindowEditRoute(path).isNew && !matchWindowEditRoute(path).editId) {
      navigateToHash('/windows', { replace: true });
    }
  }, [path]);

  if (path === '/windows') return <WindowsPage />;

  const { isNew, editId } = matchWindowEditRoute(path);
  if (isNew) {
    return (
      <Suspense fallback={<SkeletonList rows={5} cols={4} />}>
        <WindowConfigPage editId={null} />
      </Suspense>
    );
  }
  if (editId) {
    return (
      <Suspense fallback={<SkeletonList rows={5} cols={4} />}>
        <WindowConfigRoute key={editId} editId={editId} />
      </Suspense>
    );
  }
  if (path === '/settings') {
    const tab = route.query.get('tab') as SettingsTab | null;
    return (
      <Suspense fallback={<SkeletonList rows={5} cols={4} />}>
        <SettingsPage initialTab={tab && SETTINGS_TABS.includes(tab) ? tab : 'general'} />
      </Suspense>
    );
  }

  // 未开放路径静默回落窗口管理，不展示 404
  return <WindowsPage />;
}

export function App() {
  useEffect(() => {
    const preload = () => {
      void loadWindowConfigPage();
      void loadSettingsPage();
    };
    if (typeof window !== 'undefined' && typeof window.requestIdleCallback === 'function') {
      const id = window.requestIdleCallback(preload);
      return () => {
        if (typeof window.cancelIdleCallback === 'function') window.cancelIdleCallback(id);
      };
    }
    const timer = setTimeout(preload, 250);
    return () => clearTimeout(timer);
  }, []);

  return (
    <QueryClientProvider client={queryClient}>
      <WindowFormDrawerProvider>
        <AppShell>
          <RouteView />
        </AppShell>
      </WindowFormDrawerProvider>
    </QueryClientProvider>
  );
}

export default App;
