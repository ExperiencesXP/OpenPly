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

describe('the pinned board', () => {
  it('has a style for every class it uses', () => {
    const tools = readFileSync(new URL('./review-tools.css', import.meta.url), 'utf8');
    const view = readFileSync(new URL('../ui/pinnedBoard.ts', import.meta.url), 'utf8');
    const classes = [...new Set([...view.matchAll(/class="(pinned-[\w-]+)"/g)].map(([, name]) => name!))];
    expect(classes).toContain('pinned-board');
    // The badge is a plain line of text.
    expect(classes.filter((name) => name !== 'pinned-badge' && !tools.includes(`.${name} {`))).toEqual([]);
  });
});

describe('the order of the narrow layout', () => {
  const files = import.meta.glob<string>('./*.css', { query: '?raw', import: 'default', eager: true });
  const numbered = (source: string) =>
    [...source.matchAll(/((?:\.app\[data-layout='stack'\] [.#][\w-]+,?\s*)+)\{[^}]*?\border: (\d+)/g)]
      .flatMap(([, selectors, order]) => [...selectors!.matchAll(/ ([.#][\w-]+)/g)].map(([, name]) => [name!, Number(order)] as const));

  it('is numbered in layout.css alone, once per part', () => {
    // .gd-side is inside the guide, not a part of the column.
    const elsewhere = Object.entries(files).filter(([name]) => name !== './layout.css').flatMap(([, source]) => numbered(source));
    expect(elsewhere.filter(([name]) => name !== '.gd-side')).toEqual([]);
    const parts = numbered(css);
    const order = Object.fromEntries(parts);
    expect(Object.keys(order)).toHaveLength(parts.length);
    expect(order['.pinned-col']).toBe(order['.boardwrap']);
    const column = ['#pbarTop', '#openingHeader', '.coach', '.boardwrap', '#pbarBottom', '#openingExplorer', '.review-tools-bar', '.under', '.coach-chat-host', '.mstrip', '.controls'];
    expect(column.map((name) => order[name]!)).toEqual(column.map((name) => order[name]!).sort((a, b) => a - b));
    expect(new Set(column.map((name) => order[name])).size).toBe(column.length);
  });
});

describe('coach card height stability', () => {
  it('never grows the rail coach card when a move has a principle lesson', () => {
    expect(css).not.toContain('--pr-extra');
    expect(css).not.toContain('.coach:has(.pr-card)');
  });
});
