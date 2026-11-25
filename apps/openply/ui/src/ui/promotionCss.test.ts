import { describe, expect, it } from 'vitest';
import componentsCss from '../styles/components.css?raw';
import puzzlesCss from '../styles/puzzles.css?raw';

function block(css: string, selector: string): string {
  const start = css.indexOf(`${selector} {`);
  if (start < 0) throw new Error(`Missing CSS rule: ${selector}`);
  return css.slice(start, css.indexOf('}', start));
}

describe('promotion piece sizing', () => {
  it('fills puzzle choices instead of using Chessground board-piece sizing', () => {
    const css = puzzlesCss;
    const rule = block(css, '.puzzle-promo-card .cg-wrap piece');
    expect(rule).toMatch(/position:\s*static/);
    expect(rule).toMatch(/width:\s*100%/);
    expect(rule).toMatch(/height:\s*100%/);
  });

  it('keeps review and practice choices full size', () => {
    const css = componentsCss;
    const rule = block(css, '.promo-piece piece');
    expect(rule).toMatch(/position:\s*static/);
    expect(rule).toMatch(/width:\s*100%/);
    expect(rule).toMatch(/height:\s*100%/);
  });
});
