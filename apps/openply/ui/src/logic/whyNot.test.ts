import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import type { ReviewBundle } from '../data/types';
import {
  applyExplanation,
  chooseCandidate,
  fallbackCandidateExplanation,
  failWhyNot,
  jumpWhyNotState,
  motifLabel,
  resetWhyNot,
  showRefutation,
  startWhyNot,
  stepWhyNotState,
  whyNotArrows,
} from './whyNot';

/** A ply whose stored position has at least two engine lines with replies. */
function plyWithAlternatives(bundle: ReviewBundle): number {
  const pos = bundle.positions.findIndex((p) => p.lines.length >= 2 && p.lines.every((l) => l.pv.length >= 2));
  expect(pos).toBeGreaterThanOrEqual(0);
  return pos + 1;
}

describe('"Ask why not…" state', () => {
  it('starts from the position before the current move and accepts typed SAN or UCI', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const start = startWhyNot(bundle, 0)!;
    expect(start.ply).toBe(1);
    expect(start.fen).toBe(bundle.positions[0]!.fen_before);
    expect(start.phase).toBe('pick');
    expect(start.playedUci).toBe(bundle.game.moves[0]!.uci);
    expect(whyNotArrows(start)[0]?.color).toBe('blue');

    const bySan = chooseCandidate(start, 'Nf3');
    expect(bySan.phase).toBe('loading');
    expect(bySan.candidateUci).toBe('g1f3');
    expect(bySan.fens).toHaveLength(2);
    expect(bySan.idx).toBe(1);

    const byUci = chooseCandidate(start, 'g1f3');
    expect(byUci.candidateSan).toBe('Nf3');
  });

  it('keeps an illegal or empty input in the pick phase', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const start = startWhyNot(bundle, 1)!;
    const bad = chooseCandidate(start, 'Qxf7#');
    expect(bad.phase).toBe('pick');
    expect(bad.candidateUci).toBeNull();
    expect(bad.error).toContain('not a legal move');
    expect(chooseCandidate(start, '   ').phase).toBe('pick');
  });

  it('builds a card from stored lines offline and never guesses for other moves', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const ply = plyWithAlternatives(bundle);
    const pos = bundle.positions[ply - 1]!;
    const second = pos.lines[1]!;

    const report = fallbackCandidateExplanation(bundle, ply, second.uci)!;
    expect(report).not.toBeNull();
    expect(report.source).toBe('cache');
    expect(report.fen).toBe(pos.fen_before);
    expect(report.candidate.uci).toBe(second.uci);
    expect(report.best?.uci).toBe(pos.lines[0]!.uci);
    expect(report.is_best).toBe(false);
    expect(report.ep_loss_vs_best).toBeGreaterThanOrEqual(0);
    expect(report.refutation?.ucis[0]).toBe(second.uci);
    expect(report.note.arrows[0]).toMatchObject({ color: 'orange' });

    const best = fallbackCandidateExplanation(bundle, ply, pos.lines[0]!.uci)!;
    expect(best.is_best).toBe(true);
    expect(best.class).toBe('best');

    // A legal move not among the stored lines: no verdict is invented.
    const legal = ['a2a3', 'h2h3', 'a7a6', 'h7h6', 'a2a4', 'h7h5'];
    const unknown = legal.find((u) => !pos.lines.some((l) => l.uci === u) && fallbackCandidateExplanation(bundle, ply, u) === null);
    expect(unknown).toBeDefined();
    expect(fallbackCandidateExplanation(bundle, ply, 'e1e8')).toBeNull();
  });

  it('replays the candidate and its refutation without touching the game', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const before = JSON.stringify(bundle.game);
    const ply = plyWithAlternatives(bundle);
    const second = bundle.positions[ply - 1]!.lines[1]!;
    const report = fallbackCandidateExplanation(bundle, ply, second.uci)!;

    let state = chooseCandidate(startWhyNot(bundle, ply)!, second.uci);
    state = applyExplanation(state, report);
    expect(state.phase).toBe('ready');
    expect(state.idx).toBe(1);
    expect(state.fens[0]).toBe(report.fen);
    expect(state.ucis[0]).toBe(second.uci);
    expect(whyNotArrows(state)).toEqual(report.note.arrows);

    state = showRefutation(state);
    expect(state.idx).toBe(Math.min(2, state.ucis.length));
    expect(stepWhyNotState(state, 99).idx).toBe(state.ucis.length);
    expect(jumpWhyNotState(state, -5).idx).toBe(0);
    if (state.idx > 1) expect(whyNotArrows(state)).toEqual([]);

    const again = resetWhyNot(state);
    expect(again.phase).toBe('pick');
    expect(again.report).toBeNull();
    expect(again.fens).toEqual([state.fen]);

    expect(failWhyNot(state, 'engine down').phase).toBe('error');
    expect(JSON.stringify(bundle.game)).toBe(before);
  });

  it('labels motifs like the desktop card', () => {
    expect(motifLabel('fork')).toBe('fork');
    expect(motifLabel('hanging_piece')).toBe('loose piece');
    expect(motifLabel('intermezzo')).toBe('in-between move');
    expect(motifLabel('x_ray')).toBe('X-ray');
    expect(motifLabel('something_new')).toBe('something new');
  });
});
