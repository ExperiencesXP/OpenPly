/**
 * WCAG 2.2 contrast over the design tokens, in both themes.
 *
 * The axe audit (`npm run a11y`) checks rendered pages, but only the states it happens to reach.
 * This checks the token pairs every component is built from, so a token edit that breaks
 * contrast fails `npm test` without a browser.
 */
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const css = readFileSync(new URL('./tokens.css', import.meta.url), 'utf8');

function block(selector: RegExp): Record<string, string> {
  const match = selector.exec(css);
  if (!match) throw new Error(`no block for ${selector}`);
  const body = css.slice(match.index + match[0].length, css.indexOf('}', match.index));
  const vars: Record<string, string> = {};
  for (const [, name, value] of body.matchAll(/--([\w-]+):\s*([^;]+);/g)) {
    vars[name!] = value!.trim();
  }
  return vars;
}

const base = block(/^:root\s*\{/m);
const themes = {
  dark: { ...base, ...block(/\[data-theme='dark'\]\s*\{/) },
  light: { ...base, ...block(/\[data-theme='light'\]\s*\{/) },
};

function luminance(hex: string): number {
  const m = /^#([0-9a-f]{6})$/i.exec(hex);
  if (!m) throw new Error(`not a #rrggbb colour: ${hex}`);
  const channel = (i: number) => {
    const c = parseInt(m[1]!.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4);
}

export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

const SURFACES = ['bg', 'surface', 'surface-2', 'surface-3', 'surface-hover'];
/** Body text: 4.5:1 on every surface (WCAG 1.4.3). */
const TEXT = [
  'text',
  'text-muted',
  'text-faint',
  'primary-text',
  'book-text',
  'win',
  'loss',
  'draw',
  'warn',
];
/** Text on a filled primary control, in each of its states. */
const FILLS = ['primary', 'primary-hover', 'primary-press'];

describe.each(Object.entries(themes))('%s theme tokens', (_theme, vars) => {
  const value = (name: string) => {
    const v = vars[name];
    if (v === undefined) throw new Error(`missing --${name}`);
    return v;
  };

  it.each(TEXT.flatMap((fg) => SURFACES.map((bg) => [fg, bg] as const)))(
    '--%s on --%s reaches 4.5:1',
    (fg, bg) => {
      expect(contrast(value(fg), value(bg))).toBeGreaterThanOrEqual(4.5);
    },
  );

  it.each(FILLS)('--on-primary on --%s reaches 4.5:1', (fill) => {
    expect(contrast(value('on-primary'), value(fill))).toBeGreaterThanOrEqual(4.5);
  });

  it('--on-loss on --loss reaches 4.5:1', () => {
    expect(contrast(value('on-loss'), value('loss'))).toBeGreaterThanOrEqual(4.5);
  });

  it.each(SURFACES)('the focus ring stands out from --%s (3:1, WCAG 1.4.11)', (bg) => {
    expect(contrast(value('focus'), value(bg))).toBeGreaterThanOrEqual(3);
  });
});

/** The dark theme's secondary labels carry small text, so they hold more than the 4.5:1 minimum. */
describe.each([
  ['text-muted', 7],
  ['text-faint', 6],
] as const)('dark --%s', (fg, ratio) => {
  it.each(SURFACES)(`on --%s reaches ${ratio}:1`, (bg) => {
    expect(contrast(themes.dark[fg]!, themes.dark[bg]!)).toBeGreaterThanOrEqual(ratio);
  });
});

type Rgb = [number, number, number];
const rgb = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
/** `over` at `alpha` on top of `under`, as a #rrggbb colour. */
const blend = (over: Rgb, alpha: number, under: Rgb): string =>
  `#${over.map((c, i) => Math.round(c * alpha + under[i]! * (1 - alpha)).toString(16).padStart(2, '0')).join('')}`;

describe.each(Object.entries(themes))('%s theme move list', (_theme, vars) => {
  const components = readFileSync(new URL('./components.css', import.meta.url), 'utf8');
  /** The token a rule in components.css takes its colour from. */
  const colorOf = (selector: string): string => {
    const at = components.indexOf(`\n${selector} {`);
    const token = /\bcolor: var\(--([\w-]+)\);/.exec(components.slice(at, components.indexOf('}', at)))?.[1];
    if (at < 0 || !token) throw new Error(`${selector} does not take its colour from a token`);
    return vars[token]!;
  };
  // Even rows carry a 45% wash of --surface-3; the current move adds --accent-soft over either.
  const plain = vars['surface']!;
  const striped = blend(rgb(vars['surface-3']!), 0.45, rgb(plain));
  const [r, g, b, a] = vars['accent-soft']!.match(/[\d.]+/g)!.map(Number) as [number, number, number, number];
  const current = [plain, striped].map((row) => blend([r, g, b], a, rgb(row)));

  it.each([
    ['.ml-delta', [plain, striped]],
    ['.ml-delta.is-over', [plain, striped, ...current]],
    ['.ml-think', [plain, striped, ...current]],
    ['.ml-cell.is-current .ml-delta:not(.is-over)', current],
  ])('%s reaches 4.5:1 on every row it appears on', (selector, rows) => {
    for (const row of rows) expect(contrast(colorOf(selector), row), row).toBeGreaterThanOrEqual(4.5);
  });
});

describe('contrast()', () => {
  it('matches the WCAG reference values', () => {
    expect(contrast('#000000', '#ffffff')).toBeCloseTo(21, 5);
    expect(contrast('#777777', '#ffffff')).toBeCloseTo(4.48, 2);
  });
});
