import { afterEach, describe, expect, it } from 'vitest';
import { Chess } from 'chess.js';
import { PreviewSource } from '../data/previewSource';
import { type ErrorCause, type MoveClass } from '../data/types';
import { setLanguage } from '../i18n';
import { errorCauseLabel } from '../logic/blunderCauses';
import { errorCauses } from '../logic/insights';
import { initialState } from '../state/store';
import { errorCausesBody } from './summary';

/** A review whose only errors are the given ones, by ply. */
async function review(errors: Record<number, [MoveClass, ErrorCause | null | undefined]>) {
  const bundle = structuredClone(await new PreviewSource(3, 0).getBundle('game-1'));
  for (const ply of bundle.analysis.plies) {
    const error = errors[ply.ply];
    ply.class = error?.[0] ?? 'best';
    ply.error_cause = error?.[1];
    ply.blunder_cause = null;
  }
  return { ...initialState(1280, 800), gameId: 'game-1', bundle };
}

describe('why the mistakes happened', () => {
  afterEach(() => setLanguage('auto'));

  it('lists each error under its cause, as a button with the grade in words', async () => {
    const state = await review({
      3: ['mistake', 'hung_piece'],
      5: ['miss', 'missed_fork'],
      7: ['blunder', 'missed_fork'],
      6: ['mistake', 'other'],
    });
    const html = errorCausesBody(state);
    const san = (ply: number) => state.bundle.analysis.plies[ply - 1]!.san;
    expect(html).toContain(`data-action="goto" data-ply="5" data-review="1">3. ${san(5)}</button> (Miss)`);
    expect(html).toContain(`data-ply="7" data-review="1">4. ${san(7)}</button> (Blunder)`);
    expect(html).toContain(`data-ply="3" data-review="1">2. ${san(3)}</button> (Mistake)`);
    expect(html).toContain(`No single clear cause: <span class="cause-move"><button class="link" data-action="goto" data-ply="6"`);
    expect(html.indexOf('Missed a fork')).toBeLessThan(html.indexOf('Hung a piece'));
    expect(html).not.toContain('No serious errors');
  });

  it('shows the better move where the cause is vague', async () => {
    const state = await review({ 5: ['mistake', 'other'], 7: ['mistake', 'hung_piece'] });
    for (const ply of [5, 7]) {
      const from = new Chess(state.bundle.positions[ply - 1]!.fen_before);
      const best = from.moves({ verbose: true })[0]!;
      state.bundle.analysis.plies[ply - 1]!.best_uci = best.lan;
      const shown = errorCausesBody(state).includes(`(Mistake, better: ${best.san})`);
      expect(shown).toBe(ply === 5);
      state.bundle.analysis.plies[ply - 1]!.best_uci = null;
    }
  });

  it('says there are no serious errors only when there are none', async () => {
    const state = await review({ 3: ['inaccuracy', null], 5: ['miss', undefined] });
    expect(errorCauses(state.bundle.analysis, 'w').map((g) => [g.cause, g.moves.map((p) => p.ply)])).toEqual([['other', [5]]]);
    expect(errorCausesBody(state).match(/No serious errors/g)).toHaveLength(1);
  });

  it('warns that a first pass may miss errors', async () => {
    const state = await review({});
    expect(errorCausesBody(state).match(/<p/g)).toHaveLength(2);
    state.bundle.analysis.status = 'partial';
    expect(errorCausesBody(state).match(/<p/g)).toHaveLength(3);
  });

  it('keeps errors without a cause last, and reads an older payload by its blunder cause', async () => {
    const state = await review({ 1: ['mistake', 'other'], 3: ['mistake', 'other'], 5: ['blunder', undefined] });
    state.bundle.analysis.plies[4]!.blunder_cause = 'mate';
    expect(errorCauses(state.bundle.analysis, 'w').map((g) => g.cause)).toEqual(['mate', 'other']);
  });

  it('names the new causes in every language', () => {
    for (const language of ['en', 'de', 'es'] as const) {
      setLanguage(language);
      expect(errorCauseLabel('missed_mate')).not.toBe('missed_mate');
      expect(errorCauseLabel('hung_piece')).not.toBe('hung_piece');
      expect(errorCauseLabel('zugzwang' as ErrorCause)).toBe(errorCauseLabel('other'));
    }
  });
});
