import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './styles/globals.css';
import App from './App';
import { initTheme } from './lib/theme';
import { initHostConnection } from './lib/api';
import { invalidateAllAfterModeChange } from './queries/hooks';

declare global {
  interface Window {
    __errs?: string[];
  }
}

/* 与原 app.js 对齐的错误采集数组（冒烟脚本通过 window.__errs 断言零未捕获异常）。 */
window.__errs = window.__errs || [];
window.addEventListener('error', (e) => window.__errs?.push(String(e.message || e.error || 'error')));
window.addEventListener('unhandledrejection', (e) => {
  const r = e.reason;
  window.__errs?.push('reject: ' + String(r && r.message ? r.message : r));
});

initTheme();

void initHostConnection()
  .then((ok) => { if (ok) return invalidateAllAfterModeChange(); })
  .catch(() => {});

const container = document.getElementById('root');
if (container) {
  createRoot(container).render(
    <StrictMode>
      <App />
    </StrictMode>
  );
}
