import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const css = readFileSync(new URL('./layout.css', import.meta.url), 'utf8');
const gameBlock = /\.tb-game\s*\{[^}]*\}/.exec(css)?.[0] ?? '';

describe('review title and time control spacing', () => {
  it('keeps a visible gap between the matchup and the time-control subtitle', () => {
    expect(gameBlock).toContain('display: flex');
    expect(gameBlock).toContain('gap: var(--sp-2)');
  });
});
