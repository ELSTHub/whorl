import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, renderHook } from '@testing-library/react';
import {
  APP_TITLE,
  VIEW_LABELS,
  formatDocumentTitle,
  useDocumentTitle,
  type ViewTitleId
} from '../document-title';

describe('document-title', () => {
  afterEach(() => {
    cleanup();
    document.title = '';
  });

  it('formats known view IDs as "<View Name> — Whorl" and falls back to "Whorl"', () => {
    expect(formatDocumentTitle('windows')).toBe(`${VIEW_LABELS.windows} — ${APP_TITLE}`);
    expect(formatDocumentTitle('extensions')).toBe(`${VIEW_LABELS.extensions} — ${APP_TITLE}`);
    expect(formatDocumentTitle('settings')).toBe(`${VIEW_LABELS.settings} — ${APP_TITLE}`);
    expect(formatDocumentTitle('trash')).toBe(`${VIEW_LABELS.trash} — ${APP_TITLE}`);
    expect(formatDocumentTitle('windows')).toBe('窗口 — Whorl');
    expect(formatDocumentTitle('extensions')).toBe('扩展 — Whorl');
    expect(formatDocumentTitle('settings')).toBe('设置 — Whorl');
    expect(formatDocumentTitle('trash')).toBe('回收站 — Whorl');

    expect(formatDocumentTitle(undefined)).toBe('Whorl');
    expect(formatDocumentTitle(null)).toBe('Whorl');
    expect(formatDocumentTitle('')).toBe('Whorl');
    expect(formatDocumentTitle('unknown-route')).toBe('Whorl');
    expect(formatDocumentTitle('toString')).toBe('Whorl');
  });

  it('syncs document.title on mount and across route and trash transitions', () => {
    const { rerender } = renderHook(({ viewId }: { viewId: ViewTitleId }) => useDocumentTitle(viewId), {
      initialProps: { viewId: 'windows' as ViewTitleId }
    });

    expect(document.title).toBe('窗口 — Whorl');

    rerender({ viewId: 'trash' });
    expect(document.title).toBe('回收站 — Whorl');

    rerender({ viewId: 'extensions' });
    expect(document.title).toBe('扩展 — Whorl');

    rerender({ viewId: 'settings' });
    expect(document.title).toBe('设置 — Whorl');

    rerender({ viewId: 'windows' });
    expect(document.title).toBe('窗口 — Whorl');
  });
});
