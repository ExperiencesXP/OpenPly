import { buildPreviewInsights, type PreviewFact } from '../data/previewInsights';
import type { BrilliantMove } from '../data/insightsTypes';
import { START_FEN } from './analysisTree';
import { wireFilter } from './insightsModel';
import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { recapCardModel, shareCardModel } from './shareCard';

describe('share card model', () => {
  it('describes one graded move with resolved class words, the better move and a safe file name', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const p = bundle.analysis.plies.find((x) => x.class === 'blunder' && x.best_uci && x.best_uci !== x.uci)!;
    const card = shareCardModel(bundle, p.ply, { class_labels: {} })!;
    expect(card.cls).toBe('blunder');
    expect(card.headline).not.toMatch(/\{.*\}/);
    expect(card.headline).toContain(p.san);
    expect(card.orientation).toBe(p.color);
    expect(card.fen).toBe(bundle.game.moves[p.ply - 1]!.fen_after);
    expect(card.lastMove).toEqual({ from: p.uci.slice(0, 2), to: p.uci.slice(2, 4) });
    expect(card.bestArrow).toEqual({ from: p.best_uci!.slice(0, 2), to: p.best_uci!.slice(2, 4) });
    expect(card.arrowStyle).toBe('openply');
    expect(shareCardModel(bundle, p.ply, { class_labels: {}, arrow_style: 'lichess' })!.arrowStyle).toBe('lichess');
    expect(card.moveLine.startsWith(`${Math.ceil(p.ply / 2)}${p.color === 'w' ? '.' : '…'} ${p.san}`)).toBe(true);
    expect(card.footer.startsWith('OpenPly')).toBe(true);
    expect(card.fileName).toMatch(/^[a-z0-9-]+\.png$/);
  });

  it('uses a custom class label in the headline', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const p = bundle.analysis.plies.find((x) => x.class === 'blunder')!;
    const card = shareCardModel(bundle, p.ply, { class_labels: { blunder: 'Clown' } })!;
    expect(card.headline).toContain('Clown');
  });

  it('has nothing to share before the first move', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    expect(shareCardModel(bundle, 0, { class_labels: {} })).toBeNull();
  });
});

describe('period recap', () => {
  const fact: PreviewFact = {
    id: 'one', t: new Date(2026, 1, 1).getTime(), color: 'w', speed: 'rapid',
    outcome: 'draw', opening: null, eco: null, platform: 'lichess', analysed: false,
    opponent: 'Private name', opponentRating: 2000, rating: null,
  };

  it('handles an empty archive, missing ratings and no brilliant moves', () => {
    for (const facts of [[], [fact]]) {
      const report = buildPreviewInsights(facts, {}, Date.now(), '', facts.length);
      expect(recapCardModel(report, '30d')).toMatchObject({
        title: 'Last 30 days', games: facts.length, record: [0, facts.length, 0],
        current: null, peak: null, accuracy: null, strongest: null, weakest: null,
        improvement: null, opening: null, brilliants: 0, highlight: null,
      });
    }
  });

  it('uses the full calendar period, even when the rating chart is too sparse', () => {
    const filter = wireFilter({ speed: 'rapid', colour: 'w', period: 'year-2026' }, Date.now(), 0);
    const start = new Date(2026, 0, 1).getTime();
    const end = new Date(2027, 0, 1).getTime();
    const facts = [start - 1, start, end - 1, end].map((t, i) => ({
      ...fact, id: String(i), t, rating: [2000, 1700, 1600, 2200][i], opening: 'Italian Game',
    }));
    const report = buildPreviewInsights(facts, filter, Date.now(), '', facts.length);
    expect(report.trends.rating).toEqual([]);
    const card = recapCardModel(report, 'year-2026');
    expect(card).toMatchObject({
      title: '2026 Year in Chess', scope: 'rapid · As White', games: 2, record: [0, 2, 0],
      peak: 1700, current: 1600, opening: 'Italian Game · 50% as White',
    });
    expect(JSON.stringify(card)).not.toContain('Private name');
    expect(wireFilter({ speed: '', colour: '', period: 'month-2024-2' }, Date.now(), 0))
      .toMatchObject({ since_ms: new Date(2024, 1, 1).getTime(), until_ms: new Date(2024, 2, 1).getTime() - 1 });
  });

  it('chooses a mating brilliant and compares valid phase scores and gains', () => {
    const report = buildPreviewInsights([{ ...fact, analysed: true }], {}, Date.now(), '', 1);
    const move: BrilliantMove = {
      game_id: fact.id, ply: 2, san: 'e5', color: 'b', uci: 'e7e5', class: 'brilliant',
      fen_after: START_FEN, started_at: fact.t,
    };
    report.brilliants = [move, { ...move, ply: 4, uci: 'd8h4', san: 'Qh4#',
      fen_after: 'rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3' }];
    Object.assign(report.summary, { mean_accuracy: 85, previous_accuracy: 76, recent_accuracy: 82 });
    const row = { games: 1, acc_low: null, acc_high: null, ep_loss_per_move: null, errors_per_100: null };
    report.trends.phases = [
      { ...row, phase: 'opening', accuracy: 85 }, { ...row, phase: 'middlegame', accuracy: 75 },
      { ...row, phase: 'endgame', accuracy: null },
    ];
    expect(recapCardModel(report, 'all')).toMatchObject({
      accuracy: 85, strongest: 'Opening · 85.0%', weakest: 'Middlegame · 75.0%',
      improvement: 'Accuracy · +6.0 pts', brilliants: 2,
      highlight: { orientation: 'b', label: '2… Qh4#!!', lastMove: { from: 'd8', to: 'h4' } },
    });
  });
});
