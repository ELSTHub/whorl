import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const stylesDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const globalsCss = fs.readFileSync(path.join(stylesDir, 'globals.css'), 'utf8');
const demoCss = fs.readFileSync(path.resolve(stylesDir, '../demo/demo.css'), 'utf8');
const tokensCss = fs.readFileSync(path.join(stylesDir, 'tokens.css'), 'utf8');

interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

function parseColor(raw: string): Rgba {
  const value = raw.trim();
  const hexMatch = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(value);
  if (hexMatch) {
    const hex = hexMatch[1];
    if (hex.length === 3) {
      return {
        r: parseInt(hex[0] + hex[0], 16),
        g: parseInt(hex[1] + hex[1], 16),
        b: parseInt(hex[2] + hex[2], 16),
        a: 1
      };
    }
    return {
      r: parseInt(hex.slice(0, 2), 16),
      g: parseInt(hex.slice(2, 4), 16),
      b: parseInt(hex.slice(4, 6), 16),
      a: 1
    };
  }

  const rgbaMatch = /^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)$/i.exec(value);
  if (rgbaMatch) {
    return {
      r: Number(rgbaMatch[1]),
      g: Number(rgbaMatch[2]),
      b: Number(rgbaMatch[3]),
      a: rgbaMatch[4] === undefined ? 1 : Number(rgbaMatch[4])
    };
  }

  throw new Error(`Unsupported color format: ${raw}`);
}

function compositeOver(fg: Rgba, bg: Rgba): Rgba {
  if (fg.a >= 1) return fg;
  const a = fg.a;
  return {
    r: fg.r * a + bg.r * (1 - a),
    g: fg.g * a + bg.g * (1 - a),
    b: fg.b * a + bg.b * (1 - a),
    a: 1
  };
}

function relativeLuminance(color: Rgba): number {
  const toLinear = (channel: number) => {
    const c = channel / 255;
    return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * toLinear(color.r) + 0.7152 * toLinear(color.g) + 0.0722 * toLinear(color.b);
}

function contrastRatio(fgRaw: string, bgRaw: string): number {
  const bg = parseColor(bgRaw);
  const fg = compositeOver(parseColor(fgRaw), bg);
  const l1 = relativeLuminance(fg);
  const l2 = relativeLuminance(bg);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

function compositeCssColor(overlayRaw: string, baseRaw: string): string {
  const c = compositeOver(parseColor(overlayRaw), parseColor(baseRaw));
  return `rgb(${c.r}, ${c.g}, ${c.b})`;
}

function extractCssVars(css: string, selector: string): Record<string, string> {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const blockRegex = new RegExp(`${escaped}\\s*\\{([\\s\\S]*?)\\}`, 'm');
  const match = blockRegex.exec(css);
  if (!match) {
    throw new Error(`Selector block not found: ${selector}`);
  }
  const vars: Record<string, string> = {};
  const propRegex = /(--[a-z0-9-]+)\s*:\s*([^;]+);/gi;
  let propMatch: RegExpExecArray | null;
  while ((propMatch = propRegex.exec(match[1])) !== null) {
    vars[propMatch[1]] = propMatch[2].trim();
  }
  return vars;
}

function assertThemeContrast(
  css: string,
  themeId: string,
  minText: number,
  minBorderControl: number
) {
  const tokens = extractCssVars(css, `[data-v01-theme='${themeId}']`);
  const surfaces = ['--w-bg', '--w-surface', '--w-surface-subtle'] as const;
  const textTokens = ['--w-text', '--w-text-secondary', '--w-text-muted', '--w-text-faint'] as const;

  for (const surfaceKey of surfaces) {
    const surface = tokens[surfaceKey];
    expect(surface, `${themeId} missing ${surfaceKey}`).toBeDefined();

    for (const textKey of textTokens) {
      const ratio = contrastRatio(tokens[textKey], surface);
      expect(
        ratio,
        `${themeId}: ${textKey} (${tokens[textKey]}) on ${surfaceKey} (${surface}) = ${ratio.toFixed(2)}:1 < ${minText}:1`
      ).toBeGreaterThanOrEqual(minText);
    }

    const borderRatio = contrastRatio(tokens['--w-border-control'], surface);
    expect(
      borderRatio,
      `${themeId}: --w-border-control (${tokens['--w-border-control']}) on ${surfaceKey} (${surface}) = ${borderRatio.toFixed(2)}:1 < ${minBorderControl}:1`
    ).toBeGreaterThanOrEqual(minBorderControl);
  }

  const accentRatio = contrastRatio(tokens['--w-accent-fg'], tokens['--w-accent']);
  expect(
    accentRatio,
    `${themeId}: --w-accent-fg on --w-accent = ${accentRatio.toFixed(2)}:1 < ${minText}:1`
  ).toBeGreaterThanOrEqual(minText);

  const semanticPairs = [
    ['--w-brand', '--w-brand-soft'],
    ['--w-running', '--w-running-soft'],
    ['--w-warning', '--w-warning-soft'],
    ['--w-danger', '--w-danger-soft']
  ] as const;

  for (const [fgKey, softBgKey] of semanticPairs) {
    for (const baseKey of ['--w-bg', '--w-surface'] as const) {
      const directRatio = contrastRatio(tokens[fgKey], tokens[baseKey]);
      expect(
        directRatio,
        `${themeId}: ${fgKey} on ${baseKey} = ${directRatio.toFixed(2)}:1 < ${minText}:1`
      ).toBeGreaterThanOrEqual(minText);

      const softComposite = compositeCssColor(tokens[softBgKey], tokens[baseKey]);
      const softRatio = contrastRatio(tokens[fgKey], softComposite);
      expect(
        softRatio,
        `${themeId}: ${fgKey} on ${softBgKey} over ${baseKey} = ${softRatio.toFixed(2)}:1 < ${minText}:1`
      ).toBeGreaterThanOrEqual(minText);
    }
  }
}

describe('WCAG 2.2 theme contrast thresholds', () => {
  it('globals.css default light and dark themes pass WCAG 2.2 AA (>= 4.5:1 text, >= 3.0:1 control borders)', () => {
    assertThemeContrast(globalsCss, 'light', 4.5, 3.0);
    assertThemeContrast(globalsCss, 'dark', 4.5, 3.0);
  });

  it('globals.css high-contrast-light and high-contrast-dark themes pass WCAG 2.2 AAA (>= 7.0:1 text & soft badges, >= 4.5:1 control borders)', () => {
    assertThemeContrast(globalsCss, 'high-contrast-light', 7.0, 4.5);
    assertThemeContrast(globalsCss, 'high-contrast-dark', 7.0, 4.5);
  });

  it('demo.css mirrors AA default themes and AAA high-contrast themes', () => {
    assertThemeContrast(demoCss, 'light', 4.5, 3.0);
    assertThemeContrast(demoCss, 'dark', 4.5, 3.0);
    assertThemeContrast(demoCss, 'high-contrast-light', 7.0, 4.5);
    assertThemeContrast(demoCss, 'high-contrast-dark', 7.0, 4.5);
  });

  it('curated themes define fallback --w-border-control in globals.css and demo.css', () => {
    const curated = ['glacier-slate', 'birch-paper', 'deep-reef', 'midnight-pine', 'volcanic-basalt'];
    for (const themeId of curated) {
      expect(extractCssVars(globalsCss, `[data-v01-theme='${themeId}']`)['--w-border-control']).toBeTruthy();
      expect(extractCssVars(demoCss, `[data-v01-theme='${themeId}']`)['--w-border-control']).toBeTruthy();
    }
  });

  it('tokens.css outline-variant, placeholder text, and focus ring tokens pass WCAG 2.2 AA', () => {
    const lightTokens = extractCssVars(tokensCss, ':root');
    const darkTokens = extractCssVars(tokensCss, '.dark');

    // SC 1.4.11 non-text contrast (>= 3.0:1) for input borders
    expect(contrastRatio(lightTokens['--color-outline-variant'], lightTokens['--color-surface-lowest'])).toBeGreaterThanOrEqual(3.0);
    expect(contrastRatio(lightTokens['--color-outline-variant'], lightTokens['--color-surface'])).toBeGreaterThanOrEqual(3.0);
    expect(contrastRatio(darkTokens['--color-outline-variant'], darkTokens['--color-surface-lowest'])).toBeGreaterThanOrEqual(3.0);
    expect(contrastRatio(darkTokens['--color-outline-variant'], darkTokens['--color-surface'])).toBeGreaterThanOrEqual(3.0);

    // SC 1.4.3 text contrast (>= 4.5:1) for placeholder & secondary labels
    expect(contrastRatio(lightTokens['--color-on-surface-variant'], lightTokens['--color-surface-lowest'])).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(darkTokens['--color-on-surface-variant'], darkTokens['--color-surface-lowest'])).toBeGreaterThanOrEqual(4.5);

    // SC 1.4.11 focus ring contrast (>= 3.0:1) for DropdownMenu inset ring
    expect(contrastRatio(lightTokens['--color-primary'], lightTokens['--color-surface-low'])).toBeGreaterThanOrEqual(3.0);
    expect(contrastRatio(darkTokens['--color-primary'], darkTokens['--color-surface-low'])).toBeGreaterThanOrEqual(3.0);
  });
});
