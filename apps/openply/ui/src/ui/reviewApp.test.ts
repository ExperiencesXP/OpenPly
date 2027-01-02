import { describe, expect, it, vi } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { DEFAULT_SETTINGS } from '../data/types';
import { hasEngineAnalysis, unanalysedBundle } from '../logic/unanalysed';
import { initialState, Store } from '../state/store';
import { renderCoach } from './coach';

vi.mock('./lineStudy', () => ({
  openLineStudy: vi.fn(),
}));

import { openLineStudy } from './lineStudy';
import { ReviewApp } from './reviewApp';

describe('ReviewApp studyLines on cloud-graded moves', () => {
  it('opens line study when clicking studyLines on a cloud-graded unanalysed move', async () => {
    const analysed = await new FixtureSource().getBundle('game-1');
    const target = analysed.analysis.plies.find(
      (p) => (p.class === 'blunder' || p.class === 'mistake') && p.best_uci && p.best_uci !== p.uci,
    )!;
    const ply = target.ply;
    const beforePos = analysed.positions[ply - 1]!;
    const afterPos = analysed.positions[ply]!;
    const note = analysed.coach[ply - 1]!;

    const beforeLines = beforePos.lines.length >= 2
      ? beforePos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 24, nodes: null }))
      : [
          { uci: target.best_uci!, score: { kind: 'cp' as const, value: 80 }, pv: [target.best_uci!, afterPos.lines[0]?.uci ?? 'e7e5'], depth: 24, nodes: null },
          { uci: target.uci, score: { kind: 'cp' as const, value: -250 }, pv: [target.uci], depth: 24, nodes: null },
        ];
    const afterLines = afterPos.lines.length > 0 && afterPos.lines[0]!.pv.length > 0
      ? afterPos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 24, nodes: null }))
      : [{ uci: 'e7e5', score: { kind: 'cp' as const, value: 250 }, pv: ['e7e5'], depth: 24, nodes: null }];

    const unanalysed = unanalysedBundle(analysed.game);
    expect(hasEngineAnalysis(unanalysed)).toBe(false);

    const store = new Store({
      ...initialState(1280, 800),
      bundle: unanalysed,
      gameId: unanalysed.game.id,
      screen: 'review',
      ply,
      settings: { ...DEFAULT_SETTINGS, cloud_evals: true },
      cloudGrades: {
        [ply]: { analysis: target, note, confirmed: true },
      },
      cloudPreview: {
        [ply - 1]: { fen: beforePos.fen_before, depth: 24, lines: beforeLines },
        [ply]: { fen: afterPos.fen_before, depth: 24, lines: afterLines },
      },
    });

    // Confirm the coach card actually renders the studyLines button for this cloud-graded move.
    const { html } = renderCoach(store.state, true, true, true);
    expect(html).toContain('data-action="studyLines"');

    const ctl = {
      store,
      stopAutoplay: vi.fn(),
      toast: vi.fn(),
    };
    const fakeApp = {
      ctl,
      store,
      host: {} as ParentNode,
    };

    const btn = { dataset: { action: 'studyLines' } } as unknown as HTMLElement;
    (ReviewApp.prototype as unknown as { dispatch(el: HTMLElement): void }).dispatch.call(fakeApp, btn);

    expect(ctl.stopAutoplay).toHaveBeenCalledTimes(1);
    expect(openLineStudy).toHaveBeenCalledTimes(1);
    expect(openLineStudy).toHaveBeenCalledWith(
      expect.objectContaining({
        fen: beforePos.fen_before,
        lines: expect.arrayContaining([
          expect.objectContaining({ name: 'Played' }),
          expect.objectContaining({ name: 'Best' }),
        ]),
      }),
    );
  });

  it('updates the opening header from the explored position instead of the game mainline', async () => {
    const bundle = await new FixtureSource().getBundle('game-3');
    const store = new Store({
      ...initialState(1280, 800),
      bundle,
      gameId: bundle.game.id,
      screen: 'review',
      ply: 0,
    });
    const updates: Array<{ history: readonly (import('../data/types').Opening | null)[] | undefined; ply: number }> = [];
    const lookupOpenings = vi.fn(async (fens: readonly string[]) => {
      const { previewOpeningAt } = await import('../logic/opening');
      return fens.map((fen) => previewOpeningAt(fen));
    });
    const fakeApp = {
      store,
      source: { lookupOpenings },
      exploreOpenings: new Map(),
      exploreOpeningKey: '',
      openingHeader: {
        update(state: { history: readonly (import('../data/types').Opening | null)[] | undefined; ply: number }) {
          updates.push(state);
        },
      },
      syncOpeningHeader: (ReviewApp.prototype as unknown as { syncOpeningHeader(s: unknown, open: boolean): void }).syncOpeningHeader,
    };

    // Explore 1. d4 d5 2. c4 (Queen's Gambit) from ply 0 of a 1. e4 game.
    const { playUci } = await import('../data/chessutil');
    const startFen = bundle.game.initial_fen || 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
    const d4 = playUci(startFen, 'd2d4')!;
    const d5 = playUci(d4.chess.fen(), 'd7d5')!;
    const c4 = playUci(d5.chess.fen(), 'c2c4')!;
    store.set({
      explore: {
        from: 0,
        fen: c4.chess.fen(),
        lastMove: ['c2', 'c4'],
        evaluation: null,
        feedback: null,
        history: [
          { fen: startFen, lastMove: null, evaluation: null, feedback: null },
          { fen: d4.chess.fen(), lastMove: ['d2', 'd4'], evaluation: null, feedback: null },
          { fen: d5.chess.fen(), lastMove: ['d7', 'd5'], evaluation: null, feedback: null },
          { fen: c4.chess.fen(), lastMove: ['c2', 'c4'], evaluation: null, feedback: null },
        ],
      },
    });
    fakeApp.syncOpeningHeader(store.state, false);
    await new Promise((r) => setTimeout(r, 10));
    const latest = updates.at(-1)!;
    expect(latest.history?.[latest.ply]?.name).toBe("Queen's Gambit");

    // Explore an unknown first move (1. g4): must show no opening, never the game's first move opening.
    const g4 = playUci(startFen, 'g2g4')!;
    store.set({
      explore: {
        from: 0,
        fen: g4.chess.fen(),
        lastMove: ['g2', 'g4'],
        evaluation: null,
        feedback: null,
        history: [
          { fen: startFen, lastMove: null, evaluation: null, feedback: null },
          { fen: g4.chess.fen(), lastMove: ['g2', 'g4'], evaluation: null, feedback: null },
        ],
      },
    });
    fakeApp.syncOpeningHeader(store.state, false);
    await new Promise((r) => setTimeout(r, 10));
    const afterUnknown = updates.at(-1)!;
    expect(afterUnknown.history?.[afterUnknown.ply]).toBeNull();
  });
});
