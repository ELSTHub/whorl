import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './demo.css';
import { DemoApp } from './DemoApp';

const rootEl = document.getElementById('demo-root');
if (rootEl) {
  createRoot(rootEl).render(
    <StrictMode>
      <DemoApp />
    </StrictMode>
  );
}
