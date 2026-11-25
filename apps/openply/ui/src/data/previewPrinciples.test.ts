import { describe, expect, it } from 'vitest';
import { aggregatePreviewPrinciples, type PrincipleGameFact } from './previewPrinciples';
import { FixtureSource } from './fixtureSource';
import { PRINCIPLE_IDS, type PrincipleId, type PrincipleResult, type PrincipleViolation } from './types';

const DAY = 86_400_000;
const T0 = 1_800_000_000_000;

function violation(ply: number, severity: 'lesson' | 'serious' = 'lesson', ep = 0.06): PrincipleViolation {
  return { principle: 'develop', ply, color: 'w', san: 'Qh5', severity, title: 't', explanation: 'e', advice: 'a', ep_loss: ep };
}

function game(id: string, day: number, principle: PrincipleId, observations: number, violations: PrincipleViolation[]): PrincipleGameFact {
  const results: PrincipleResult[] = PRINCIPLE_IDS.map((pid) => ({
    id: pid,
    label: pid,
    phase: 'opening',
    rule: 'r',
    status: 'kept',
    score: 100,
    observations: pid === principle ? observations : 0,
    kept: pid === principle ? observations - violations.length : 0,
    violations: pid === principle ? violations : [],
  }));
  return { id, t: T0 - day * DAY, principles: results };
}

const row = (rows: ReturnType<typeof aggregatePreviewPrinciples>, id: PrincipleId) => rows.find((r) => r.id === id)!;

describe('the preview principle aggregation (same cut-offs as the Rust engine)', () => {
  it('is empty without games and has eight rows otherwise', () => {
    expect(aggregatePreviewPrinciples([], T0)).toEqual([]);
    expect(aggregatePreviewPrinciples([game('a', 0, 'develop', 2, [])], T0).map((r) => r.id)).toEqual([...PRINCIPLE_IDS]);
  });

  it('below 20 observations is emerging and an observation', () => {
    const rows = aggregatePreviewPrinciples([game('a', 0, 'develop', 10, [violation(3), violation(5)]), game('b', 1, 'develop', 9, [violation(3)])], T0);
    const r = row(rows, 'develop');
    expect([r.observations, r.violations]).toEqual([19, 3]);
    expect([r.status, r.kind]).toEqual(['emerging', 'observation']);
  });

  it('20 observations at a high rate is an established weakness, at a low rate a strength', () => {
    const weak = Array.from({ length: 5 }, (_, i) => game(`w${i}`, i, 'pawns', 4, [violation(20)]));
    expect([row(aggregatePreviewPrinciples(weak, T0), 'pawns').kind, row(aggregatePreviewPrinciples(weak, T0), 'pawns').status]).toEqual(['weakness', 'established']);
    const strong = Array.from({ length: 5 }, (_, i) => game(`s${i}`, i, 'castle', 4, []));
    expect(row(aggregatePreviewPrinciples(strong, T0), 'castle').kind).toBe('strength');
  });

  it('compares the newer half with the older half and needs 10 moves in each for a trend', () => {
    const games = [
      ...Array.from({ length: 5 }, (_, i) => game(`n${i}`, i, 'trades', 4, [])),
      ...Array.from({ length: 5 }, (_, i) => game(`o${i}`, 10 + i, 'trades', 4, [violation(20), violation(22)])),
    ];
    const r = row(aggregatePreviewPrinciples(games, T0), 'trades');
    expect([r.recent_rate, r.previous_rate, r.trend]).toEqual([0, 0.5, 'improving']);
    const few = aggregatePreviewPrinciples([game('a', 0, 'trades', 4, []), game('b', 5, 'trades', 4, [violation(20)])], T0);
    expect(row(few, 'trades').trend).toBeNull();
  });

  it('marks a closed weakness resolved and an old one stale', () => {
    const games = [
      ...Array.from({ length: 5 }, (_, i) => game(`n${i}`, i, 'activity', 4, [])),
      ...Array.from({ length: 5 }, (_, i) => game(`o${i}`, 10 + i, 'activity', 4, [violation(20), violation(22)])),
    ];
    expect(row(aggregatePreviewPrinciples(games, T0), 'activity').status).toBe('resolved');
    const old = aggregatePreviewPrinciples([game('a', 0, 'develop', 25, [violation(3)])], T0 + 200 * DAY);
    expect(row(old, 'develop').status).toBe('stale');
  });

  it('keeps at most three examples, one per game, serious first', () => {
    const games = Array.from({ length: 6 }, (_, i) =>
      game(`g${i}`, i, 'rooks', 4, i === 2 ? [violation(5), violation(9, 'serious', 0.3)] : [violation(5)]),
    );
    const r = row(aggregatePreviewPrinciples(games, T0), 'rooks');
    expect(r.examples).toHaveLength(3);
    expect(r.examples[0]).toMatchObject({ game_id: 'g2', ply: 9 });
    expect(new Set(r.examples.map((e) => e.game_id)).size).toBe(3);
  });

  it('works on the real fixture results', async () => {
    const b = await new FixtureSource().getBundle('game-3');
    const rows = aggregatePreviewPrinciples([{ id: 'game-3', t: T0, principles: b.principles.black }], T0);
    expect(rows).toHaveLength(8);
    expect(rows.reduce((n, r) => n + r.violations, 0)).toBe(b.principles.black.reduce((n, r) => n + r.violations.length, 0));
  });
});
