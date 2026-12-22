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

describe('an open Ask Coach in the review rail', () => {
  const open = `.app[data-layout='rail'] .rail:has(.coach-chat:not([hidden]) .cc-toggle[aria-expanded='true'])`;
  const rule = (selector: string) => css.slice(css.indexOf(`${selector} {`)).split('}')[0]!;

  it('lets the rail scroll to the end of a long answer and keeps the controls in reach', () => {
    expect(css).toContain(`${open} {`);
    expect(rule(open)).toContain('overflow-y: auto');
    expect(rule(`${open} > .controls`)).toContain('position: sticky');
  });
});
