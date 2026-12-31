import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { computeLayout } from '../logic/layout';
import { initialState, type AppState } from '../state/store';
import { renderCoach } from './coach';
import { renderReviewTools, reviewTools } from './reviewTools';

async function baseState(): Promise<AppState> {
  const bundle = await new FixtureSource().getBundle('game-1');
  return {
    ...initialState(1280, 800),
    bundle,
    gameId: bundle.game.id,
    screen: 'review',
    ply: 1,
    layout: computeLayout(1280, 800, false),
  };
}

const rowActions = (html: string) =>
  [...html.split('<details')[0]!.matchAll(/data-action="([^"]+)"/g)].map((m) => m[1]);

describe('review tool row', () => {
  it('shows the primary tools as chips and the rest in the More menu', async () => {
    const s = await baseState();
    const html = renderReviewTools(s);
    expect(rowActions(html)).toEqual(['openCompare', 'openThreat', 'startPlayout']);
    const menu = html.split('<details')[1]!;
    expect(menu).toContain('data-action="toggleTablebase"');
    expect(menu).toContain('data-action="toggleFindInGames"');
  });

  it('does not repeat the top-bar actions (pin, spoiler-free, export)', async () => {
    const html = renderReviewTools(await baseState());
    for (const action of ['pinBoard', 'startSpoilerFree', 'openExportPgn']) expect(html).not.toContain(action);
  });

  it('promotes an open overflow tool to the row so it can be closed', async () => {
    const s = await baseState();
    const open: AppState = { ...s, tablebase: { ...s.tablebase, open: true } };
    expect(rowActions(renderReviewTools(open))).toContain('toggleTablebase');
  });

  it('disables engine tools while the game is spoiler-free', async () => {
    const s = await baseState();
    const hidden: AppState = { ...s, spoilerFree: { side: 'both', revealed: false, choices: {} } };
    const tools = reviewTools(hidden);
    expect(tools.find((t) => t.id === 'compare')!.disabled).toBe(true);
    expect(tools.find((t) => t.id === 'findInGames')!.disabled).toBe(false);
  });

  it('keeps the coach footer to move actions only and places Explore in the coach More menu', async () => {
    const s = await baseState();
    const ply = s.bundle!.analysis.plies.find((p) => p.class === 'blunder' || p.class === 'mistake')!.ply;
    const html = renderCoach({ ...s, ply }).html;
    const [card, menus] = html.split('</article>') as [string, string];
    const footer = card.split('coach-actions')[1] ?? '';
    for (const action of ['openCompare', 'openThreat', 'startPlayout']) {
      expect(footer).not.toContain(action);
      expect(menus).not.toContain(action);
    }
    expect(footer).toContain('data-coach-menu="coachMoreMenu"');
    expect(menus).toContain('data-action="startExplore"');
  });
});

describe('coach card context', () => {
  it('makes the grade badge open "Why this grade?"', async () => {
    const s = await baseState();
    const ply = s.bundle!.analysis.plies.find((p) => p.class === 'blunder')!.ply;
    const badge = (state: typeof s) => /<button class="badge-btn" data-action="toggleGradeExplain" aria-expanded="(\w+)"/.exec(renderCoach({ ...state, ply }).html)?.[1];
    // It starts open beside a move list with its own column, and closed in the classic layout.
    expect(badge(s)).toBe('true');
    expect(badge({ ...s, gradeExplainOpen: false })).toBe('false');
    expect(badge({ ...s, layout: computeLayout(1280, 800, false, false) })).toBe('false');
  });

  it('adds at most one difficulty line, after the coach sentences', async () => {
    const s = await baseState();
    for (const p of s.bundle!.analysis.plies) {
      const html = renderCoach({ ...s, ply: p.ply }).html;
      const lines = html.match(/class="coach-meta"/g) ?? [];
      expect(lines.length).toBeLessThanOrEqual(1);
      if (p.class === 'book' || p.class === 'forced') expect(lines).toHaveLength(0);
    }
  });
});
