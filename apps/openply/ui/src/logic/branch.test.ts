import { afterEach, describe, expect, it } from 'vitest';
import { playUci } from '../data/chessutil';
import { FixtureSource } from '../data/fixtureSource';
import { loadAllLanguages, setLanguage } from '../i18n';
import { makeBranchFeedback, positionEvaluationAfterLine, positionEvaluationAt, terminalScore } from './branch';
import { START_FEN } from '../state/selectors';

afterEach(() => setLanguage('auto'));

describe('branch feedback from cached engine lines', () => {
  it('classifies a tried move immediately without changing the mainline', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    bundle.positions[0]!.depth = 17;
    bundle.analysis.depth = 24;
    const before = positionEvaluationAt(bundle, START_FEN)!;
    const line = before.lines[0]!;
    const played = playUci(START_FEN, line.uci)!;
    const after = positionEvaluationAfterLine(played.chess.fen(), line, before.depth);
    expect(before.depth).toBe(17);
    expect(line.depth).toBe(17);
    expect(after.depth).toBe(0);
    const feedback = makeBranchFeedback({
      game: bundle.game,
      ply: 1,
      uci: line.uci,
      san: played.move.san,
      fenBefore: START_FEN,
      before,
      after,
    });

    expect(feedback.status).toBe('ready');
    expect(feedback.analysis?.class).toBe('best');
    expect(feedback.analysis?.ep_loss).toBe(0);
    expect(feedback.analysis?.best_uci).toBe(line.uci);
    expect(feedback.analysis?.san).toBe(played.move.san);
    expect(feedback.note?.why.length).toBeGreaterThan(0);
    expect(bundle.game.moves[0]?.uci).toBe('e2e4');
  });

  it('localizes the missing-side message in en, de and es', async () => {
    await loadAllLanguages();
    const bundle = await new FixtureSource().getBundle('game-1');
    const afterFen = playUci(START_FEN, 'e2e4')!.chess.fen();
    const after = { fen: afterFen, depth: 12, lines: [{ uci: 'e7e5', score: { kind: 'cp' as const, value: 0 }, pv: ['e7e5'], depth: 12, nodes: null }] };
    const messages = (['en', 'de', 'es'] as const).map((lang) => {
      setLanguage(lang);
      return makeBranchFeedback({ game: bundle.game, ply: 1, uci: 'e2e4', san: 'e4', fenBefore: START_FEN, before: null, after }).message;
    });
    expect(messages.every((m) => typeof m === 'string' && m.length > 0)).toBe(true);
    expect(new Set(messages).size).toBe(3);
    expect(messages[1]).not.toContain('cannot be classified');
    expect(messages[2]).not.toContain('cannot be classified');
  });

  it('grades checkmate, stalemate and dead draws when the terminal position has no engine lines', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');

    // Checkmate (4. Qxf7#)
    const mateBefore = 'r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4';
    const mateAfter = playUci(mateBefore, 'h5f7')!.chess.fen();
    expect(terminalScore(mateAfter)).toEqual({ kind: 'mate', value: -1 });
    const mate = makeBranchFeedback({
      game: bundle.game,
      ply: 7,
      uci: 'h5f7',
      san: 'Qxf7#',
      fenBefore: mateBefore,
      before: { fen: mateBefore, depth: 18, lines: [{ uci: 'h5f7', score: { kind: 'mate', value: 1 }, pv: ['h5f7'], depth: 18, nodes: null }] },
      after: { fen: mateAfter, depth: 0, lines: [] },
    });
    expect(mate.analysis?.class).toBe('best');
    expect(mate.analysis?.score_after).toEqual({ kind: 'mate', value: 1 });
    expect(mate.note?.why.some((s) => s.kind === 'text' && /checkmate/i.test(s.text))).toBe(true);

    // Stalemate from a winning position (Qg6)
    const staleBefore = '7k/5Q2/8/6K1/8/8/8/8 w - - 0 1';
    const staleAfter = playUci(staleBefore, 'f7g6')!.chess.fen();
    expect(terminalScore(staleAfter)).toEqual({ kind: 'cp', value: 0 });
    const stale = makeBranchFeedback({
      game: bundle.game,
      ply: 1,
      uci: 'f7g6',
      san: 'Qg6',
      fenBefore: staleBefore,
      before: { fen: staleBefore, depth: 18, lines: [{ uci: 'f7f8', score: { kind: 'mate', value: 2 }, pv: ['f7f8'], depth: 18, nodes: null }] },
      after: { fen: staleAfter, depth: 0, lines: [] },
    });
    expect(stale.analysis?.class).toBe('blunder');
    expect(stale.analysis?.score_after).toEqual({ kind: 'cp', value: 0 });
    expect(stale.note?.why.some((s) => s.kind === 'text' && /stalemate/i.test(s.text))).toBe(true);

    // Dead draw by insufficient material (K vs K after Kxe5)
    const drawBefore = '4k3/8/8/4n3/4K3/8/8/8 w - - 0 1';
    const drawAfter = playUci(drawBefore, 'e4e5')!.chess.fen();
    expect(terminalScore(drawAfter)).toEqual({ kind: 'cp', value: 0 });
    const draw = makeBranchFeedback({
      game: bundle.game,
      ply: 1,
      uci: 'e4e5',
      san: 'Kxe5',
      fenBefore: drawBefore,
      before: { fen: drawBefore, depth: 18, lines: [{ uci: 'e4e5', score: { kind: 'cp', value: 0 }, pv: ['e4e5'], depth: 18, nodes: null }] },
      after: { fen: drawAfter, depth: 0, lines: [] },
    });
    expect(draw.analysis?.class).toBe('best');
    expect(draw.analysis?.score_after).toEqual({ kind: 'cp', value: 0 });
    expect(draw.note?.why.some((s) => s.kind === 'text' && /insufficient material/i.test(s.text))).toBe(true);
  });
});
