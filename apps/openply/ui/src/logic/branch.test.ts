import { describe, expect, it } from 'vitest';
import { playUci } from '../data/chessutil';
import { FixtureSource } from '../data/fixtureSource';
import { makeBranchFeedback, positionEvaluationAfterLine, positionEvaluationAt } from './branch';
import { START_FEN } from '../state/selectors';

describe('branch feedback from cached engine lines', () => {
  it('classifies a tried move immediately without changing the mainline', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const before = positionEvaluationAt(bundle, START_FEN)!;
    const line = before.lines[0]!;
    const played = playUci(START_FEN, line.uci)!;
    const after = positionEvaluationAfterLine(played.chess.fen(), line, before.depth);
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
});
