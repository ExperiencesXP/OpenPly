// @ts-expect-error Vitest runs in Node; the browser tsconfig intentionally omits Node types.
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

function block(css: string, selector: string): string {
  const start = css.indexOf(selector);
  if (start < 0) throw new Error(`Missing CSS rule: ${selector}`);
  const open = css.indexOf('{', start);
  return css.slice(open + 1, css.indexOf('}', open));
}

describe('promotion piece sizing', () => {
  it('fills puzzle choices instead of using Chessground board-piece sizing', () => {
    const css = readFileSync(new URL('../styles/puzzles.css', import.meta.url), 'utf8');
    const rule = block(css, '.puzzle-promo-card .cg-wrap piece');
    expect(rule).toMatch(/position:\s*static/);
    expect(rule).toMatch(/width:\s*100%/);
    expect(rule).toMatch(/height:\s*100%/);
  });

  it('keeps review and practice choices full size', () => {
    const css = readFileSync(new URL('../styles/components.css', import.meta.url), 'utf8');
    const rule = block(css, '.promo-piece piece');
    expect(rule).toMatch(/position:\s*static/);
    expect(rule).toMatch(/width:\s*100%/);
    expect(rule).toMatch(/height:\s*100%/);
  });
});
