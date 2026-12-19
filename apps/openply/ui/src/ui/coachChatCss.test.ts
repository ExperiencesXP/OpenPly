import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

function block(css: string, selector: string): string {
  const start = css.indexOf(selector);
  if (start < 0) throw new Error(`Missing CSS rule: ${selector}`);
  const open = css.indexOf('{', start);
  return css.slice(open + 1, css.indexOf('}', open));
}

describe('Ask Coach drawer CSS', () => {
  it('lets the hidden attribute collapse the flex body', () => {
    const css = readFileSync(new URL('../styles/review-tools.css', import.meta.url), 'utf8');
    expect(block(css, '.cc-body[hidden]')).toMatch(/display:\s*none/);
  });
});
