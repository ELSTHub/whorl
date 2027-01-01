import { useEffect } from 'react';

export type ViewTitleId = 'windows' | 'extensions' | 'settings' | 'trash';

export const APP_TITLE = 'Whorl';

export const VIEW_LABELS: Record<ViewTitleId, string> = {
  windows: '窗口',
  extensions: '扩展',
  settings: '设置',
  trash: '回收站'
};

export function formatDocumentTitle(viewId?: ViewTitleId | string | null): string {
  if (typeof viewId === 'string' && Object.prototype.hasOwnProperty.call(VIEW_LABELS, viewId)) {
    const label = VIEW_LABELS[viewId as ViewTitleId];
    return `${label} — ${APP_TITLE}`;
  }
  return APP_TITLE;
}

export function useDocumentTitle(viewId: ViewTitleId): void {
  useEffect(() => {
    if (typeof document === 'undefined') return;
    document.title = formatDocumentTitle(viewId);
  }, [viewId]);
}
