import { readFileSync, readdirSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const SRC = new URL('../', import.meta.url);

function block(css: string, selector: string): string {
  const start = css.indexOf(selector);
  if (start < 0) throw new Error(`Missing CSS rule: ${selector}`);
  const open = css.indexOf('{', start);
  return css.slice(open + 1, css.indexOf('}', open));
}

function stylesheets(dir: URL): URL[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    if (entry.isDirectory()) return stylesheets(new URL(`${entry.name}/`, dir));
    return entry.name.endsWith('.css') ? [new URL(entry.name, dir)] : [];
  });
}

describe('Chessground board centring', () => {
  // Chessground shrinks cg-container to whole device pixels per square and pins it top-left, which
  // left Train boards (practice, Woodpecker, Blunder Shield, calculation, clock) and Analysis off
  // centre in their frames by up to 8 device pixels.
  it('centres the rounded container inside every Chessground wrapper', () => {
    const css = readFileSync(new URL('styles/board.css', SRC), 'utf8');
    const rule = block(css, '.cg-wrap > cg-container');
    expect(rule).toMatch(/inset:\s*0/);
    expect(rule).toMatch(/margin:\s*auto/);
  });

  it('keeps per-screen stylesheets from repositioning the container', () => {
    const offenders = stylesheets(SRC)
      .filter((file) => !file.pathname.endsWith('/styles/board.css'))
      .filter((file) => /cg-container[^{]*\{[^}]*\b(inset|margin|top|left)\s*:/.test(readFileSync(file, 'utf8')))
      .map((file) => file.pathname);
    expect(offenders).toEqual([]);
  });
});
