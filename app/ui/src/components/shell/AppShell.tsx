import { useEffect, useState, type ReactNode } from 'react';
import { useHashRoute } from '../../lib/router';
import { TooltipProvider } from '../ui/Tooltip';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { Toaster } from '../ui/Toast';
import { Titlebar } from './Titlebar';
import { FloatingDock } from './FloatingDock';
import { CommandPalette } from './CommandPalette';
import { KernelOnboardingModal } from './KernelOnboardingModal';
import { UpdateProgressBridge } from './UpdateProgressBridge';

export function AppShell({ children }: { children: ReactNode }) {
  const route = useHashRoute();
  const [paletteOpen, setPaletteOpen] = useState(false);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const isModK = (e.metaKey || e.ctrlKey) && (e.key === 'k' || e.key === 'K');
      if (isModK) {
        e.preventDefault();
        setPaletteOpen((v) => !v);
        return;
      }
      if (paletteOpen && e.key === 'Escape') {
        e.preventDefault();
        setPaletteOpen(false);
        return;
      }
      if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey) {
        const el = e.target as HTMLElement | null;
        const tag = el?.tagName || '';
        if (/INPUT|TEXTAREA|SELECT/.test(tag) || el?.isContentEditable) return;
        e.preventDefault();
        setPaletteOpen(true);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [paletteOpen]);

  return (
    <TooltipProvider delayDuration={200} skipDelayDuration={300}>
      <ConfirmProvider>
        <div className="flex min-h-dvh flex-col bg-surface text-on-surface">
          <Titlebar onOpenCommandPalette={() => setPaletteOpen(true)} />
          <main className="flex-1 w-full max-w-[1440px] mx-auto px-6 py-6 pb-24">
            {children}
          </main>
          <FloatingDock currentPath={route.path} />
          <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
          <KernelOnboardingModal />
          <UpdateProgressBridge />
          <Toaster />
        </div>
      </ConfirmProvider>
    </TooltipProvider>
  );
}
