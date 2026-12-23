import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import type { MoveClass, ReviewBundle } from '../data/types';
import { buildGuide, gameMoveLabel, guideNotice, type GuideState } from './guide';
import { navTargets } from './nav';
import { unanalysedBundle } from './unanalysed';

const TYPES = ['brilliant', 'great', 'mistake', 'miss', 'blunder'] as const;
const load = (id = 'game-1'): Promise<ReviewBundle> => new FixtureSource().getBundle(id);

function view(bundle: ReviewBundle, ply: number, extra: Partial<Parameters<typeof buildGuide>[0]> = {}) {
  const guide: GuideState = extra.guide ?? { side: null, seen: [] };
  const types = (extra.types ?? TYPES) as typeof TYPES;
  return buildGuide({
    bundle,
    guide,
    targets: navTargets(bundle.analysis, null, guide.side ? 'me' : 'both', guide.side, types, bundle.positions),
    types,
    examined: [],
    gradeChanges: {},
    liveStatus: null,
    ply,
    ...extra,
  });
}

describe('key-moments guide', () => {
  it('locates the board among the stops, on one, between two and past the last', async () => {
    const b = await load();
    const plies = view(b, 0).moments.map((m) => m.ply);
    expect(plies).toEqual([8, 9, 20, 23, 24, 26, 27, 29]);
    expect(view(b, 0)).toMatchObject({ index: -1, prev: null, next: 8 });
    expect(view(b, 20)).toMatchObject({ index: 2, prev: 9, next: 23 });
    expect(view(b, 21)).toMatchObject({ index: -1, prev: 20, next: 23 });
    expect(view(b, 40)).toMatchObject({ index: -1, prev: 29, next: null });
  });

  it.each(['w', 'b'] as const)('stops only at the moves of %s, whoever owns the game', async (side) => {
    const b = await load();
    for (const owner of ['w', 'b', null] as const) {
      b.game.user_color = owner;
      const v = view(b, 0, { guide: { side, seen: [] } });
      expect(v.moments.length).toBeGreaterThan(0);
      expect(v.moments.every((m) => m.color === side)).toBe(true);
      expect(v.owner).toBe(owner);
    }
  });

  it('reports the stored expected score of the mover, never a derived one', async () => {
    const b = await load();
    for (const m of view(b, 0).moments) {
      const p = b.analysis.plies[m.ply - 1]!;
      expect([m.before, m.after]).toEqual([p.ep_before, p.ep_after]);
    }
  });

  it('marks one largest drop, or every move that shares it', async () => {
    const b = await load();
    const set = (ply: number, before: number, after: number) => Object.assign(b.analysis.plies[ply - 1]!, { ep_before: before, ep_after: after });
    for (const m of view(b, 0).moments) set(m.ply, 0.5, 0.45);
    set(20, 0.8, 0.2);
    expect(view(b, 0).moments.filter((m) => m.drop).map((m) => [m.ply, m.drop])).toEqual([[20, 'largest']]);
    // Equal on screen (60 points) is a tie, whatever the hidden decimals say.
    set(26, 0.7011, 0.1009);
    expect(view(b, 0).moments.filter((m) => m.drop).map((m) => [m.ply, m.drop])).toEqual([[20, 'tied'], [26, 'tied']]);
  });

  it('never marks a good move, or a lone error, as the largest drop', async () => {
    const b = await load();
    Object.assign(b.analysis.plies[23]!, { ep_before: 1, ep_after: 0 }); // ply 24 is Great
    expect(view(b, 0).moments.find((m) => m.ply === 24)!.drop).toBeNull();
    for (const p of b.analysis.plies) if (p.ply !== 8) p.class = 'good';
    expect(view(b, 8).moments).toMatchObject([{ ply: 8, drop: null }]);
  });

  it('merges stored progress with this session and counts the move on the board', async () => {
    const b = await load();
    const v = view(b, 20, { guide: { side: null, seen: [9] }, examined: [8, 5] });
    expect(v.moments.filter((m) => m.seen).map((m) => m.ply)).toEqual([8, 9, 20]);
    expect(v).toMatchObject({ seenCount: 3, firstUnseen: 23 });
  });

  it('says why a move is a stop when its class does not', async () => {
    const b = await load();
    const v = view(b, 0, { types: ['tricky', 'book_end', 'blunder'] });
    expect(new Set(v.moments.map((m) => m.reason))).toEqual(new Set(['tricky', 'book_end', 'class']));
    expect(v.moments.find((m) => m.reason === 'book_end')!.cls).toBe('book');
  });

  it('tells the empty states apart', async () => {
    const b = await load();
    expect(view(b, 0, { types: [] }).empty).toBe('no_types');
    expect(view(unanalysedBundle(b.game), 0).empty).toBe('no_analysis');
    for (const p of b.analysis.plies) p.class = 'good';
    expect(view(b, 0)).toMatchObject({ empty: 'none', next: null, prev: null, firstUnseen: null });
  });

  it('reports regraded stops and a stop that a deeper pass removed', async () => {
    const b = await load();
    const change = (ply: number, fromClass: MoveClass, toClass: MoveClass) =>
      ({ [ply]: { ply, fromClass, toClass, fromDepth: 12, toDepth: 20, fromEpLoss: 0.2, toEpLoss: 0.1 } });
    b.analysis.plies[8]!.class = 'good';
    const seen = { side: null, seen: [9] };
    const v = view(b, 9, { guide: seen, gradeChanges: { ...change(9, 'miss', 'good'), ...change(8, 'mistake', 'blunder') } });
    expect(v).toMatchObject({ index: -1, dropped: true });
    expect(v.moments.find((m) => m.ply === 8)!.regraded).toBe(true);
    // Changed and changed back is not a change, and an ordinary move never was a stop.
    expect(view(b, 8, { gradeChanges: change(8, 'blunder', 'blunder') }).moments[0]!.regraded).toBe(false);
    expect(view(b, 9, { gradeChanges: change(9, 'miss', 'good') }).dropped).toBe(false);
  });
});

describe('incomplete analysis', () => {
  it('names an unfinished, running or partly covered analysis and nothing else', async () => {
    const b = await load();
    expect(guideNotice(b, null)).toBeNull();
    expect(guideNotice(b, 'complete')).toBeNull();
    for (const live of ['queued', 'running', 'partial']) expect(guideNotice(b, live)).toEqual({ kind: 'running' });
    b.analysis.status = 'partial';
    for (const live of [null, 'cancelled', 'failed']) expect(guideNotice(b, live)).toEqual({ kind: 'partial' });
    const total = b.game.moves.length;
    b.analysis.plies = b.analysis.plies.slice(0, 10);
    expect(guideNotice(b, 'running')).toEqual({ kind: 'coverage', covered: 10, total });
    expect(guideNotice(unanalysedBundle(b.game), 'running')).toBeNull();
  });
});

describe('gameMoveLabel', () => {
  const at = (fen: string) => ({ positions: [{ ply: 1, fen_before: fen }] }) as unknown as ReviewBundle;

  it('numbers moves from the position, for games that start mid-way or with Black to move', () => {
    expect(gameMoveLabel(at('4k3/8/8/8/8/8/4P3/4K3 w - - 0 31'), { ply: 1, san: 'e4', color: 'w' })).toBe('31. e4');
    expect(gameMoveLabel(at('4k3/4p3/8/8/8/8/8/4K3 b - - 0 40'), { ply: 1, san: 'e5', color: 'b' })).toBe('40\u2026 e5');
  });

  it('falls back to the ply when the position is missing, misaligned or has no counter', () => {
    expect(gameMoveLabel({ positions: [] }, { ply: 4, san: 'Nf6', color: 'b' })).toBe('2\u2026 Nf6');
    expect(gameMoveLabel(at('4k3/8/8/8/8/8/8/4K3 w - -'), { ply: 1, san: 'Kd2', color: 'w' })).toBe('1. Kd2');
    expect(gameMoveLabel({ positions: [{ ply: 9, fen_before: '4k3/8/8/8/8/8/8/4K3 w - - 0 9' }] as never }, { ply: 1, san: 'Kd2', color: 'w' })).toBe('1. Kd2');
  });
});
