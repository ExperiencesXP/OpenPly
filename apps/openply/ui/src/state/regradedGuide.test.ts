import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import { FixtureSource } from '../data/fixtureSource';
import type { MoveClass, ReviewBundle } from '../data/types';
import { gameMoveLabel } from '../logic/guide';
import { markReviewComplete, reviewProgressSummary, type ReviewProgress } from '../logic/reviewProgress';
import { unanalysedBundle } from '../logic/unanalysed';
import { renderGuide } from '../ui/guideBar';
import { keyMomentsBlock } from '../ui/summary';
import { Controller } from './actions';
import { LiveModel } from './live';
import { guideView, reviewTargets } from './selectors';
import { Store, initialState } from './store';

/**
 * openply-grading-17 regrades stored games: a critical reply to check becomes Great and a delivered
 * mate stops being Great. Both change which moves are key moments, for reviews already finished too.
 *
 * The game is the one in the Rust regrade test (`a_stale_archive_gains_the_new_grades...`), here
 * from the position after 1. e4 with Black to move and the counter at 31. So Black has the odd
 * plies and no move number follows from the ply.
 */
const START = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 31';
const MOVES = ['e7e5', 'd2d4', 'b8c6', 'd4d5', 'c6d4', 'c2c3', 'g8f6', 'c3d4', 'f8b4', 'b1c3',
  'h7h6', 'd5d6', 'f6h7', 'd1h5', 'a7a6', 'f1c4', 'a6a5', 'h5f7'];
const BLUNDER = 5;
const REPLY = 10;
const MATE = 18;

const RULES = {
  16: { [BLUNDER]: 'blunder', [MATE]: 'great' },
  17: { [BLUNDER]: 'blunder', [REPLY]: 'great' },
} as const satisfies Record<number, Partial<Record<number, MoveClass>>>;

async function graded(rules: keyof typeof RULES, covered = MOVES.length): Promise<ReviewBundle> {
  const template = await new FixtureSource().getBundle('game-1');
  let fen = START;
  const moves = MOVES.map((uci, i) => {
    const played = playUci(fen, uci)!;
    fen = played.chess.fen();
    return { ply: i + 1, san: played.move.san, uci, fen_after: fen, clock_ms: null, think_ms: null };
  });
  const game = { ...template.game, user_color: 'b' as const, initial_fen: START, moves };
  const classes: Partial<Record<number, MoveClass>> = RULES[rules];
  const plies = moves.slice(0, covered).map((m, i) => ({
    ...template.analysis.plies[0]!,
    ply: m.ply,
    color: i % 2 === 0 ? ('b' as const) : ('w' as const),
    san: m.san,
    uci: m.uci,
    class: classes[m.ply] ?? 'best',
    best_uci: m.ply === BLUNDER ? 'g8f6' : m.uci,
    ep_before: 0.5,
    ep_after: m.ply === BLUNDER ? 0.2 : 0.5,
    ep_loss: m.ply === BLUNDER ? 0.3 : 0,
  }));
  return {
    ...unanalysedBundle(game),
    analysis: {
      ...template.analysis,
      grading: { ...template.analysis.grading, rules_version: `openply-grading-${rules}` },
      status: 'complete',
      plies,
    },
    coach: plies.map((p) => ({ ...template.coach[0]!, ply: p.ply, class: p.class, retry_available: p.ply === BLUNDER })),
  };
}

describe('the key-moments guide after a grading-17 regrade', () => {
  let store: Store;
  let live: LiveModel;
  let ctl: Controller;
  let next: ReviewBundle;
  let stored: ReviewProgress | null;
  const addTrainingPuzzle = vi.fn(async () => ({ status: 'added', solver_moves: 1 }));

  const frame = () => vi.advanceTimersByTimeAsync(17);
  const html = () => renderGuide(store.state);
  const stops = () => guideView(store.state)!.moments.map((m) => m.ply);
  const summary = () => reviewProgressSummary(store.state.bundle!.analysis, store.state.reviewProgress);
  const go = async (ply: number) => {
    ctl.goto(ply);
    await frame();
  };

  beforeEach(async () => {
    vi.useFakeTimers();
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => setTimeout(() => cb(16), 16));
    vi.stubGlobal('cancelAnimationFrame', (id: number) => clearTimeout(id));
    addTrainingPuzzle.mockClear();
    stored = null;
    next = await graded(16);
    const source = {
      onAnalysisProgress: vi.fn(async () => () => undefined),
      requestAnalysis: vi.fn(async () => 'queued'),
      getBundle: vi.fn(async () => structuredClone(next)),
      getReviewProgress: vi.fn(async () => stored),
      addTrainingPuzzle,
    } as unknown as AppSource;
    store = new Store({ ...initialState(1280, 860), gameId: next.game.id, bundle: structuredClone(next), screen: 'summary' });
    live = new LiveModel(source);
    ctl = new Controller(store, source, live);
    vi.spyOn(ctl, 'speakCard').mockImplementation(() => undefined);
  });

  afterEach(() => {
    ctl.dispose();
    live.dispose();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('reopens a review finished under the old rules at the new Great, by its real move number', async () => {
    stored = markReviewComplete(null, next.game.id, next.analysis, 1);
    expect(stored).toMatchObject({ status: 'reviewed', examinedPlies: [BLUNDER, MATE] });
    next = await graded(17);
    await ctl.loadGame(next.game.id);
    expect(summary()).toMatchObject({ status: 'in_review', nextUnexaminedPly: REPLY, totalKeyMoments: 2 });
    const list = keyMomentsBlock(store.state);
    expect(list).toContain('33\u2026 Nd4');
    expect(list).toContain('36. Nc3');
    expect(list).not.toContain('Qxf7#');

    ctl.startTour();
    expect(stops()).toEqual([BLUNDER, REPLY]);
    ctl.nextKey();
    await frame();
    expect(store.state.ply).toBe(REPLY);
    expect(summary().status).toBe('reviewed');
  });

  it('swaps the stops under an open guide without moving the board or losing seen marks', async () => {
    ctl.startTour();
    await go(MATE);
    expect(stops()).toEqual([BLUNDER, MATE]);
    next = await graded(17);
    await ctl.refresh();
    expect(store.state.ply).toBe(MATE);
    expect(guideView(store.state)).toMatchObject({ index: -1, dropped: true, prev: REPLY, next: null, firstUnseen: REPLY });
    expect(html()).toContain('No longer a key moment');
    expect(html()).toContain(`data-ply="${REPLY}" data-gk="unseen"`);
    // The colour comes from the move, not from odd or even plies.
    ctl.setGuideSide('w');
    expect(stops()).toEqual([REPLY]);
    ctl.setGuideSide('b');
    expect(stops()).toEqual([BLUNDER]);
  });

  it('shows part of a game as part, then keeps its place when the rest arrives', async () => {
    store.set({ bundle: await graded(17, 8) });
    ctl.startTour();
    expect(stops()).toEqual([BLUNDER]);
    expect(html()).toContain(`Only 8 of ${MOVES.length} moves are analysed.`);
    next = await graded(17);
    await ctl.refresh();
    expect(store.state.ply).toBe(BLUNDER);
    expect(guideView(store.state)).toMatchObject({ index: 0, next: REPLY, seenCount: 1, firstUnseen: REPLY, notice: null });
  });

  it.each(['spoiler-free replay', 'decision journal'])('gives no new grade away during a %s', async (mode) => {
    ctl.startTour();
    if (mode === 'decision journal') ctl.toggleDecisionJournal();
    else ctl.startSpoilerFree();
    next = await graded(17);
    await ctl.refresh();
    await go(REPLY);
    expect(html()).toBe('');
    expect(reviewTargets(store.state)).toEqual([]);
    expect(store.state.guide?.seen ?? []).not.toContain(REPLY);
    expect(store.state.reviewProgress?.examinedPlies ?? []).not.toContain(REPLY);
  });

  it('hands the mistake, and never the new Great, from the guide to Retry and Train', async () => {
    next = await graded(17);
    await ctl.refresh();
    ctl.startTour();
    await go(REPLY);
    expect(html()).toContain(`data-action="practiceMove" data-ply="${BLUNDER}"`);
    ctl.practiceMove(REPLY);
    expect(store.state.retry).toBeNull();
    ctl.practiceMove(BLUNDER);
    ctl.retryMove('g8f6');
    expect(store.state).toMatchObject({ ply: BLUNDER, retry: { ply: BLUNDER, status: 'solved' }, guide: { side: null } });
    await ctl.addToTraining();
    expect(addTrainingPuzzle).toHaveBeenCalledExactlyOnceWith(next.game.id, BLUNDER);
    ctl.endRetry();
    await go(REPLY);
    expect(html()).toContain('All 2 seen');
    expect(html()).not.toContain('practiceMove');
  });

  it('numbers every move from the custom start', async () => {
    const labels = next.analysis.plies.map((p) => gameMoveLabel(next, p));
    expect(labels.slice(0, 3)).toEqual(['31\u2026 e5', '32. d4', '32\u2026 Nc6']);
    expect(labels.at(-1)).toBe('40. Qxf7#');
  });
});
