import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './styles/globals.css';
import App from './App';
import { initHostConnection } from './lib/api';
import { getV01Theme, persistV01Theme } from './lib/v01';
import { queryClient } from './queries/client';
import { initAutoScrollbar } from './lib/auto-scrollbar';

initAutoScrollbar();

declare global {
  interface Window {
    __errs?: string[];
  }
}

window.__errs = window.__errs || [];
window.addEventListener('error', (e) => window.__errs?.push(String(e.message || e.error || 'error')));
window.addEventListener('unhandledrejection', (e) => {
  const r = e.reason;
  window.__errs?.push('reject: ' + String(r && r.message ? r.message : r));
});

persistV01Theme(getV01Theme());

window.addEventListener('contextmenu', (e) => e.preventDefault(), true);
window.addEventListener('keydown', (e) => {
  if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) e.preventDefault();
}, true);

void initHostConnection()
  .then((ok) => { if (ok) return queryClient.invalidateQueries(); })
  .catch(() => {});

const container = document.getElementById('root');
if (container) {
  createRoot(container).render(
    <StrictMode>
      <App />
    </StrictMode>
  );
}
