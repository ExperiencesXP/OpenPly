/** Text in the app never renders under 12px at 100% scale. */
import { readdirSync, readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const FLOOR = 12;
/** Board edge coordinates share a square with a piece; they stay at 10px on boards under 320px. */
const EXCEPTIONS = ['font-size: clamp(10px, calc(var(--board) / 8 * 0.3), 13px)'];
const dirs = [new URL('./', import.meta.url), new URL('../ui/', import.meta.url)];
const sheets = dirs.flatMap((dir) =>
  readdirSync(dir).filter((name) => name.endsWith('.css')).map((name) => [name, readFileSync(new URL(name, dir), 'utf8')] as const),
);
const tokens = new Map(
  [...readFileSync(new URL('./tokens.css', import.meta.url), 'utf8').matchAll(/(--fs-[\w-]+):\s*([\d.]+)px/g)]
    .map(([, name, px]) => [name!, Number(px)] as const),
);

describe('type scale', () => {
  it.each([...tokens])('%s is at least 12px', (_name, px) => {
    expect(px).toBeGreaterThanOrEqual(FLOOR);
  });

  it.each(sheets)('%s sets no size under 12px', (_file, css) => {
    const small: string[] = [];
    for (const [declaration, value] of css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/(?<![\w-])font(?:-size)?:\s*([^;}]+)/g)) {
      // In `font:` the size is what precedes the optional line height; `clamp()` is judged by its minimum.
      const size = value!.split('/')[0]!.replace(/clamp\(\s*([^,]+),.*/, '$1');
      if (/max\(var\(--fs-/.test(size)) continue;
      for (const [, px] of size.matchAll(/(?<![\w.-])([\d.]+)px/g)) {
        if (Number(px) > 0 && Number(px) < FLOOR) small.push(declaration.trim());
      }
    }
    expect(small.filter((declaration) => !EXCEPTIONS.includes(declaration))).toEqual([]);
  });
});
