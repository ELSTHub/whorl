import type { Config } from 'tailwindcss';

const token = (name: string) =>
  `color-mix(in srgb, var(--color-${name}) calc(<alpha-value> * 100%), transparent)`;

const palette = [
  'primary', 'on-primary', 'primary-container', 'on-primary-container',
  'secondary', 'on-secondary', 'secondary-container', 'on-secondary-container',
  'tertiary', 'on-tertiary', 'tertiary-container', 'on-tertiary-container',
  'error', 'on-error', 'error-container', 'on-error-container',
  'warning', 'on-warning', 'warning-container', 'on-warning-container',
  'background', 'on-background', 'surface', 'on-surface',
  'surface-dim', 'surface-bright', 'surface-lowest', 'surface-low',
  'surface-container', 'surface-high', 'surface-highest', 'surface-variant',
  'on-surface-variant', 'outline', 'outline-variant', 'surface-container-lowest',
  'surface-container-low', 'surface-container-high', 'surface-container-highest',
  'inverse-surface', 'inverse-on-surface', 'inverse-primary',
  'success', 'on-success', 'success-container', 'on-success-container',
  'running', 'on-running'
] as const;

const colors = Object.fromEntries(palette.map((name) => [name, token(name)]));

const fontSize: Config['theme'] extends infer T ? T extends { extend?: { fontSize?: infer F } } ? F : never : never = {
  'display-lg': ['2.25rem', { lineHeight: '1.22', letterSpacing: '-0.02em', fontWeight: '600' }],
  'headline-lg': ['1.5rem', { lineHeight: '1.33', letterSpacing: '-0.017em', fontWeight: '600' }],
  'headline-md': ['1.25rem', { lineHeight: '1.4', letterSpacing: '-0.0125em', fontWeight: '600' }],
  'title-md': ['1rem', { lineHeight: '1.5', letterSpacing: '-0.006em', fontWeight: '600' }],
  'title-sm': ['0.875rem', { lineHeight: '1.43', letterSpacing: '0', fontWeight: '600' }],
  'body-md': ['0.875rem', { lineHeight: '1.43', letterSpacing: '0', fontWeight: '400' }],
  'body-sm': ['0.8125rem', { lineHeight: '1.385', letterSpacing: '0', fontWeight: '400' }],
  'label-lg': ['0.875rem', { lineHeight: '1.43', letterSpacing: '0', fontWeight: '500' }],
  'label-md': ['0.75rem', { lineHeight: '1.33', letterSpacing: '0.008em', fontWeight: '500' }],
  'label-sm': ['0.75rem', { lineHeight: '1.17', letterSpacing: '0.016em', fontWeight: '500' }],
  'mono-md': ['0.8125rem', { lineHeight: '1.385', letterSpacing: '0', fontWeight: '400' }],
  'mono-sm': ['0.75rem', { lineHeight: '1.33', letterSpacing: '0', fontWeight: '400' }]
};

export default {
  darkMode: 'class',
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      colors,
      fontFamily: {
        sans: ['Inter', 'Geist', 'Segoe UI', 'PingFang SC', 'Microsoft YaHei', 'system-ui', 'sans-serif'],
        body: ['Inter', 'Geist', 'Segoe UI', 'PingFang SC', 'Microsoft YaHei', 'system-ui', 'sans-serif'],
        headline: ['Inter', 'Geist', 'Segoe UI', 'PingFang SC', 'Microsoft YaHei', 'system-ui', 'sans-serif'],
        title: ['Inter', 'Geist', 'Segoe UI', 'PingFang SC', 'Microsoft YaHei', 'system-ui', 'sans-serif'],
        label: ['Inter', 'Geist', 'Segoe UI', 'PingFang SC', 'Microsoft YaHei', 'system-ui', 'sans-serif'],
        mono: ['JetBrains Mono', 'Geist Mono', 'Cascadia Mono', 'Consolas', 'monospace']
      },
      fontSize,
      borderRadius: {
        sm: '6px',
        DEFAULT: '8px',
        md: '12px',
        lg: '16px',
        xl: '20px',
        full: '9999px'
      },
      spacing: {
        'gutter-xs': '4px',
        'gutter-sm': '8px',
        'gutter-md': '16px',
        'gutter-lg': '24px',
        'gutter-xl': '32px',
        section: '40px',
        'page-margin': '24px'
      },
      transitionDuration: {
        'state-change': '120ms',
        'surface-enter': '220ms',
        'surface-exit': '150ms'
      },
      transitionTimingFunction: {
        state: 'cubic-bezier(0.2, 0, 0, 1)',
        'surface-enter': 'cubic-bezier(0.2, 0, 0, 1)',
        'surface-exit': 'cubic-bezier(0.3, 0, 1, 1)'
      },
      boxShadow: {
        dock: '0 8px 28px -12px rgba(11, 28, 48, 0.18), 0 2px 6px -2px rgba(11, 28, 48, 0.08)',
        pop: '0 12px 32px -12px rgba(11, 28, 48, 0.2), 0 2px 8px -2px rgba(11, 28, 48, 0.08)'
      },
      keyframes: {
        'overlay-in': { from: { opacity: '0' }, to: { opacity: '1' } },
        'dialog-in': {
          from: { opacity: '0', transform: 'translate(-50%, -48%) scale(0.98)' },
          to: { opacity: '1', transform: 'translate(-50%, -50%) scale(1)' }
        },
        'drawer-in': { from: { transform: 'translateX(100%)' }, to: { transform: 'translateX(0)' } },
        'toast-in': {
          from: { opacity: '0', transform: 'translateY(-8px) scale(0.98)' },
          to: { opacity: '1', transform: 'translateY(0) scale(1)' }
        }
      },
      animation: {
        'overlay-in': 'overlay-in 220ms cubic-bezier(0.2, 0, 0, 1)',
        'dialog-in': 'dialog-in 220ms cubic-bezier(0.2, 0, 0, 1)',
        'drawer-in': 'drawer-in 220ms cubic-bezier(0.2, 0, 0, 1)',
        'toast-in': 'toast-in 220ms cubic-bezier(0.2, 0, 0, 1)'
      }
    }
  },
  plugins: []
} satisfies Config;
