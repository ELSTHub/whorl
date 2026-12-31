import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const here = dirname(fileURLToPath(import.meta.url));
const globalsCss = readFileSync(resolve(here, '../globals.css'), 'utf8');
const demoCss = readFileSync(resolve(here, '../../demo/demo.css'), 'utf8');
const tokensCss = readFileSync(resolve(here, '../tokens.css'), 'utf8');

interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

const THEME_IDS = [
  'light',
  'dark',
  'glacier-slate',
  'birch-paper',
  'deep-reef',
  'midnight-pine',
  'volcanic-basalt',
] as const;

const SURFACE_TOKENS = ['--w-bg', '--w-surface', '--w-surface-subtle'] as const;
const BADGE_SURFACE_TOKENS = ['--w-bg', '--w-surface'] as const;
const TEXT_TOKENS = ['--w-text', '--w-text-secondary', '--w-text-muted', '--w-text-faint'] as const;
const SOFT_BADGE_PAIRS = [
  ['--w-brand', '--w-brand-soft'],
  ['--w-running', '--w-running-soft'],
  ['--w-warning', '--w-warning-soft'],
  ['--w-danger', '--w-danger-soft'],
] as const;

const GATED_THEME_TOKENS = [
  ...SURFACE_TOKENS,
  ...TEXT_TOKENS,
  '--w-border-strong',
  '--w-accent',
  '--w-accent-fg',
  ...SOFT_BADGE_PAIRS.flat(),
] as const;

function stripComments(css: string): string {
  return css.replace(/\/\*[\s\S]*?\*\//g, '');
}

function parseCustomProps(blockBody: string): Record<string, string> {
  const vars: Record<string, string> = {};
  const re = /(--[a-z0-9-]+)\s*:\s*([^;]+);/gi;
  let match: RegExpExecArray | null;
  while ((match = re.exec(blockBody)) !== null) {
    vars[match[1]] = match[2].trim();
  }
  return vars;
}

function extractTopLevelBlocks(css: string): Array<{ selector: string; body: string }> {
  const cleaned = stripComments(css);
  const blocks: Array<{ selector: string; body: string }> = [];
  let i = 0;

  while (i < cleaned.length) {
    const openIdx = cleaned.indexOf('{', i);
    if (openIdx === -1) break;
    const rawHeader = cleaned.slice(i, openIdx);
    const lastSemicolon = rawHeader.lastIndexOf(';');
    const selector = (lastSemicolon === -1 ? rawHeader : rawHeader.slice(lastSemicolon + 1)).trim();
    let depth = 1;
    let j = openIdx + 1;
    while (j < cleaned.length && depth > 0) {
      if (cleaned[j] === '{') depth++;
      else if (cleaned[j] === '}') depth--;
      j++;
    }
    const body = cleaned.slice(openIdx + 1, j - 1);
    if (!selector.startsWith('@')) {
      blocks.push({ selector, body });
    }
    i = j;
  }

  return blocks;
}

function parseThemeBlocks(css: string): Record<string, Record<string, string>> {
  const blocks = extractTopLevelBlocks(css);
  const raw: Record<string, Record<string, string>> = {};

  for (const { selector, body } of blocks) {
    const props = parseCustomProps(body);
    if (Object.keys(props).length === 0) continue;

    if (selector.includes(':root')) {
      raw.light = { ...(raw.light ?? {}), ...props };
    }
    const themeMatches = selector.matchAll(/\[data-v01-theme=['"]([^'"]+)['"]\]/g);
    for (const m of themeMatches) {
      const id = m[1];
      raw[id] = { ...(raw[id] ?? {}), ...props };
    }
  }

  const resolved: Record<string, Record<string, string>> = {};
  const baseLight = raw.light ?? {};
  for (const id of THEME_IDS) {
    resolved[id] = id === 'light' ? { ...baseLight } : { ...baseLight, ...(raw[id] ?? {}) };
  }
  return resolved;
}

function parseTokenModes(css: string): { light: Record<string, string>; dark: Record<string, string> } {
  const blocks = extractTopLevelBlocks(css);
  let light: Record<string, string> = {};
  let dark: Record<string, string> = {};

  for (const { selector, body } of blocks) {
    const props = parseCustomProps(body);
    if (selector === ':root') {
      light = { ...light, ...props };
    } else if (selector === '.dark') {
      dark = { ...dark, ...props };
    }
  }

  return { light, dark: { ...light, ...dark } };
}

function parseColor(value: string): Rgba {
  const trimmed = value.trim();
  const hexMatch = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(trimmed);
  if (hexMatch) {
    const hex = hexMatch[1];
    if (hex.length === 3) {
      return {
        r: parseInt(hex[0] + hex[0], 16),
        g: parseInt(hex[1] + hex[1], 16),
        b: parseInt(hex[2] + hex[2], 16),
        a: 1,
      };
    }
    return {
      r: parseInt(hex.slice(0, 2), 16),
      g: parseInt(hex.slice(2, 4), 16),
      b: parseInt(hex.slice(4, 6), 16),
      a: 1,
    };
  }

  const rgbaMatch =
    /^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)$/i.exec(trimmed);
  if (rgbaMatch) {
    return {
      r: Number(rgbaMatch[1]),
      g: Number(rgbaMatch[2]),
      b: Number(rgbaMatch[3]),
      a: rgbaMatch[4] === undefined ? 1 : Number(rgbaMatch[4]),
    };
  }

  throw new Error(`Unsupported color format: "${value}"`);
}

function compositeOver(fg: Rgba, bg: Rgba): Rgba {
  const a = fg.a;
  return {
    r: fg.r * a + bg.r * (1 - a),
    g: fg.g * a + bg.g * (1 - a),
    b: fg.b * a + bg.b * (1 - a),
    a: 1,
  };
}

function relativeLuminance(color: Rgba): number {
  const toLinear = (channel: number): number => {
    const s = channel / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * toLinear(color.r) + 0.7152 * toLinear(color.g) + 0.0722 * toLinear(color.b);
}

function contrastRatio(fg: Rgba, bg: Rgba): number {
  const effectiveFg = fg.a < 1 ? compositeOver(fg, bg) : fg;
  const l1 = relativeLuminance(effectiveFg);
  const l2 = relativeLuminance(bg);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

describe('WCAG 2.2 AA contrast gate — globals.css seven themes', () => {
  const themes = parseThemeBlocks(globalsCss);

  for (const themeId of THEME_IDS) {
    describe(`theme: ${themeId}`, () => {
      const tokens = themes[themeId];

      it('passes SC 1.4.3 (>= 4.5:1) for all foreground text tokens on all surfaces', () => {
        for (const textToken of TEXT_TOKENS) {
          const fg = parseColor(tokens[textToken]);
          for (const surfaceToken of SURFACE_TOKENS) {
            const bg = parseColor(tokens[surfaceToken]);
            const ratio = contrastRatio(fg, bg);
            expect(
              ratio,
              `${themeId}: ${textToken} (${tokens[textToken]}) on ${surfaceToken} (${tokens[surfaceToken]}) = ${ratio.toFixed(2)}:1`
            ).toBeGreaterThanOrEqual(4.5);
          }
        }
      });

      it('passes SC 1.4.3 (>= 4.5:1) for --w-accent-fg on --w-accent', () => {
        const fg = parseColor(tokens['--w-accent-fg']);
        const bg = parseColor(tokens['--w-accent']);
        const ratio = contrastRatio(fg, bg);
        expect(
          ratio,
          `${themeId}: --w-accent-fg (${tokens['--w-accent-fg']}) on --w-accent (${tokens['--w-accent']}) = ${ratio.toFixed(2)}:1`
        ).toBeGreaterThanOrEqual(4.5);
      });

      it('passes SC 1.4.3 (>= 4.5:1) for semantic status tokens on alpha-composited *-soft badges', () => {
        for (const [fgToken, softBgToken] of SOFT_BADGE_PAIRS) {
          const fg = parseColor(tokens[fgToken]);
          const soft = parseColor(tokens[softBgToken]);
          for (const surfaceToken of BADGE_SURFACE_TOKENS) {
            const surface = parseColor(tokens[surfaceToken]);
            const compositedBg = compositeOver(soft, surface);
            const ratio = contrastRatio(fg, compositedBg);
            expect(
              ratio,
              `${themeId}: ${fgToken} (${tokens[fgToken]}) on ${softBgToken} (${tokens[softBgToken]}) over ${surfaceToken} (${tokens[surfaceToken]}) = ${ratio.toFixed(2)}:1`
            ).toBeGreaterThanOrEqual(4.5);
          }
        }
      });

      it('passes SC 1.4.11 (>= 3.0:1) for --w-border-strong composited over all surfaces', () => {
        const border = parseColor(tokens['--w-border-strong']);
        for (const surfaceToken of SURFACE_TOKENS) {
          const surface = parseColor(tokens[surfaceToken]);
          const ratio = contrastRatio(border, surface);
          expect(
            ratio,
            `${themeId}: --w-border-strong (${tokens['--w-border-strong']}) over ${surfaceToken} (${tokens[surfaceToken]}) = ${ratio.toFixed(2)}:1`
          ).toBeGreaterThanOrEqual(3.0);
        }
      });
    });
  }

  it('keeps demo.css theme palettes synchronized with globals.css', () => {
    const demoThemes = parseThemeBlocks(demoCss);
    for (const themeId of THEME_IDS) {
      for (const token of GATED_THEME_TOKENS) {
        expect(
          demoThemes[themeId][token],
          `demo.css mismatch for ${themeId} ${token}`
        ).toBe(themes[themeId][token]);
      }
    }
  });

  it('includes a @media (forced-colors: active) safeguard in globals.css', () => {
    expect(globalsCss).toMatch(/@media\s*\(\s*forced-colors\s*:\s*active\s*\)/);
    expect(globalsCss).toContain('Highlight');
    expect(globalsCss).toContain('ButtonBorder');
  });
});

describe('WCAG 2.2 AA contrast gate — tokens.css Material-3 modes', () => {
  const modes = parseTokenModes(tokensCss);

  for (const mode of ['light', 'dark'] as const) {
    describe(`mode: ${mode}`, () => {
      const tokens = modes[mode];

      it('passes SC 1.4.11 (>= 3.0:1) for --color-outline-variant on core surfaces', () => {
        const outlineVariant = parseColor(tokens['--color-outline-variant']);
        for (const surfaceToken of ['--color-surface-lowest', '--color-surface', '--color-surface-low'] as const) {
          const surface = parseColor(tokens[surfaceToken]);
          const ratio = contrastRatio(outlineVariant, surface);
          expect(
            ratio,
            `tokens.css (${mode}): --color-outline-variant (${tokens['--color-outline-variant']}) on ${surfaceToken} (${tokens[surfaceToken]}) = ${ratio.toFixed(2)}:1`
          ).toBeGreaterThanOrEqual(3.0);
        }
      });

      it('passes SC 1.4.11 (>= 3.0:1) for --color-primary focus indicator on dropdown/input surfaces', () => {
        const primary = parseColor(tokens['--color-primary']);
        for (const surfaceToken of ['--color-surface-container', '--color-surface-lowest', '--color-surface'] as const) {
          const surface = parseColor(tokens[surfaceToken]);
          const ratio = contrastRatio(primary, surface);
          expect(
            ratio,
            `tokens.css (${mode}): --color-primary (${tokens['--color-primary']}) on ${surfaceToken} (${tokens[surfaceToken]}) = ${ratio.toFixed(2)}:1`
          ).toBeGreaterThanOrEqual(3.0);
        }
      });

      it('passes SC 1.4.3 (>= 4.5:1) for primary text and placeholder tokens on core surfaces', () => {
        for (const textToken of ['--color-on-surface', '--color-on-surface-variant'] as const) {
          const fg = parseColor(tokens[textToken]);
          for (const surfaceToken of ['--color-surface-lowest', '--color-surface', '--color-surface-low', '--color-surface-container'] as const) {
            const bg = parseColor(tokens[surfaceToken]);
            const ratio = contrastRatio(fg, bg);
            expect(
              ratio,
              `tokens.css (${mode}): ${textToken} (${tokens[textToken]}) on ${surfaceToken} (${tokens[surfaceToken]}) = ${ratio.toFixed(2)}:1`
            ).toBeGreaterThanOrEqual(4.5);
          }
        }
      });

      it('passes SC 1.4.3 (>= 4.5:1) for semantic container foreground/background pairs', () => {
        const pairs = [
          ['--color-on-primary', '--color-primary'],
          ['--color-on-error', '--color-error'],
          ['--color-on-error-container', '--color-error-container'],
          ['--color-on-warning-container', '--color-warning-container'],
          ['--color-on-success-container', '--color-success-container'],
        ] as const;

        for (const [fgToken, bgToken] of pairs) {
          const fg = parseColor(tokens[fgToken]);
          const bg = parseColor(tokens[bgToken]);
          const ratio = contrastRatio(fg, bg);
          expect(
            ratio,
            `tokens.css (${mode}): ${fgToken} (${tokens[fgToken]}) on ${bgToken} (${tokens[bgToken]}) = ${ratio.toFixed(2)}:1`
          ).toBeGreaterThanOrEqual(4.5);
        }
      });
    });
  }
});
