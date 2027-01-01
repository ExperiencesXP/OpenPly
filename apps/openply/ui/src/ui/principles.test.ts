import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import {
  PRINCIPLE_IDS,
  type GamePrinciples,
  type PrincipleResult,
  type PrincipleViolation,
  type ReviewBundle,
} from '../data/types';
import { initialState } from '../state/store';
import { renderCoach } from './coach';
import { allViolations, renderPrincipleCard, renderPrinciplesPanel, scoreText, violationsAt } from './principles';

const NAMES = { w: 'Thibault', b: '<b>example_player</b>' };

function violation(over: Partial<PrincipleViolation> = {}): PrincipleViolation {
  return {
    principle: 'develop',
    ply: 3,
    color: 'w',
    san: 'Qh5',
    severity: 'lesson',
    title: 'Queen out before the minor pieces',
    explanation: '3. Qh5 brings the queen from d1 to h5 while 4 of 4 minor pieces still stand at home.',
    advice: 'Develop the knight on b1 first.',
    ep_loss: 0.06,
    ...over,
  };
}

function result(id: PrincipleResult['id'], over: Partial<PrincipleResult> = {}): PrincipleResult {
  const opening = id === 'develop' || id === 'centre' || id === 'castle';
  return {
    id,
    label: id,
    phase: opening ? 'opening' : 'middlegame',
    rule: `Rule of ${id}.`,
    status: 'not_applicable',
    score: null,
    observations: 0,
    kept: 0,
    violations: [],
    ...over,
  };
}

function principles(white: Partial<Record<PrincipleResult['id'], Partial<PrincipleResult>>>, black = {}): GamePrinciples {
  const side = (o: Partial<Record<PrincipleResult['id'], Partial<PrincipleResult>>>) => PRINCIPLE_IDS.map((id) => result(id, o[id] ?? {}));
  return { rules_version: 'test', white: side(white), black: side(black) };
}

const BROKEN = principles({
  develop: { status: 'broken', score: -100, observations: 2, kept: 1, violations: [violation({ severity: 'serious' })] },
});

describe('the summary panel', () => {
  it('has the two phase groups and every principle for both players', () => {
    const html = renderPrinciplesPanel(BROKEN, NAMES, {});
    expect(html).toContain('data-phase="opening"');
    expect(html).toContain('data-phase="middlegame"');
    for (const id of PRINCIPLE_IDS) expect(html).toContain(`data-principle="${id}"`);
    expect(html.match(/class="pr-row/g)).toHaveLength(8);
  });

  it('shows status and score per player, escaping names', () => {
    const html = renderPrinciplesPanel(BROKEN, NAMES, {});
    expect(html).toContain('data-status="broken"');
    expect(html).toContain('\u2212100');
    expect(html).toContain('data-status="not_applicable"');
    expect(html).toContain('&lt;b&gt;example_player&lt;/b&gt;');
    expect(html).not.toContain('<b>example_player</b>');
  });

  it('keeps violations folded until the principle is expanded', () => {
    const closed = renderPrinciplesPanel(BROKEN, NAMES, {});
    expect(closed).toContain('aria-expanded="false"');
    expect(closed).not.toContain('class="pr-viol"');
    const open = renderPrinciplesPanel(BROKEN, NAMES, { 'pr:develop': true });
    expect(open).toContain('aria-expanded="true"');
    expect(open).toContain('Queen out before the minor pieces');
  });

  it('every violation is a button that jumps to its ply in the review', () => {
    const html = renderPrinciplesPanel(BROKEN, NAMES, { 'pr:develop': true });
    expect(html).toMatch(/<button class="pr-viol" data-action="goto" data-ply="3" data-review="1"/);
    expect(html).toContain('3. Qh5');
    expect(html).toContain('Develop the knight on b1 first.');
    expect(html).toContain('title="Classification expected points the move gave up"');
  });

  it('makes empty and N/A states look intentional', () => {
    const none = renderPrinciplesPanel(principles({}), NAMES, { 'pr:rooks': true });
    expect(none).toContain('No move was relevant to this rule.');
    expect(none).toContain('No move in this part of the game was relevant to these rules.');
    const clean = renderPrinciplesPanel(
      principles({ develop: { status: 'kept', score: 100, observations: 3, kept: 3 } }),
      NAMES,
      { 'pr:develop': true },
    );
    expect(clean).toContain('3 of 3 checked moves followed it');
    expect(clean).toContain('No move broke this rule.');
    expect(clean).toContain('No rule was broken.');
  });

  it('explains itself when a game has no principle data', () => {
    expect(renderPrinciplesPanel(undefined, NAMES, {})).toContain('not available');
  });

  it('formats the score with a real minus sign', () => {
    expect(scoreText(null)).toBe('\u2013');
    expect(scoreText(0)).toBe('0');
    expect(scoreText(33)).toBe('+33');
    expect(scoreText(-40)).toBe('\u221240');
  });
});

describe('the step-through card', () => {
  it('finds the violations on a ply, serious first', () => {
    const p = principles({
      develop: { violations: [violation()] },
      centre: { violations: [violation({ principle: 'centre', severity: 'serious', title: 'Flank move' })] },
    });
    expect(violationsAt(p, 3).map((v) => v.principle)).toEqual(['centre', 'develop']);
    expect(violationsAt(p, 4)).toEqual([]);
    expect(violationsAt(undefined, 3)).toEqual([]);
    expect(allViolations(p).map((v) => v.ply)).toEqual([3, 3]);
  });

  it('is compact: the principle label, the explanation and the advice', () => {
    const html = renderPrincipleCard([violation()], false);
    expect(html).toContain('Principle:');
    expect(html).toContain('Develop pieces');
    expect(html).toContain('brings the queen from d1 to h5');
    expect(html).toContain('Develop the knight on b1 first.');
    expect(html).toContain('data-key="principleCard"');
    expect(renderPrincipleCard([], false)).toBe('');
  });

  it('shows the card at the top of the coach, before its body, only on a ply that has a violation', async () => {
    const bundle = await new FixtureSource().getBundle('game-3');
    const found = allViolations(bundle.principles)[0] as PrincipleViolation;
    expect(found, 'game-3 has a real violation from the Rust engine').toBeTruthy();
    const base = initialState(1440, 900);
    const at = (ply: number, moves = 0) => renderCoach({ ...base, layout: { ...base.layout, moves }, bundle, screen: 'review', ply }).html;
    const html = at(found.ply);
    // The wide layout scrolls it with the text, after the coach's main sentences.
    const wide = at(found.ply, 300);
    expect(wide.indexOf('class="better"')).toBeGreaterThan(wide.indexOf('class="coach-body"'));
    expect(wide.indexOf('class="pr-card')).toBeGreaterThan(wide.indexOf('class="better"'));
    expect(wide.indexOf('class="pr-card')).toBeLessThan(wide.indexOf('class="deeper"'));
    expect(html).toContain('class="pr-card');
    expect(html.indexOf('class="pr-card')).toBeLessThan(html.indexOf('class="coach-body"'));
    expect(html.indexOf('class="coach-head"')).toBeLessThan(html.indexOf('class="pr-card'));
    expect(html).toContain(found.title);
    const quiet = bundle.analysis.plies.find((p) => !violationsAt(bundle.principles, p.ply).length)!;
    expect(at(quiet.ply)).not.toContain('class="pr-card');
  });

  it('never replaces the coach feedback', async () => {
    const bundle = await new FixtureSource().getBundle('game-3');
    const found = allViolations(bundle.principles)[0] as PrincipleViolation;
    const html = renderCoach({ ...initialState(1440, 900), bundle, screen: 'review', ply: found.ply }).html;
    expect(html).toContain('class="coach-body"');
    expect(html).toContain('class="coach-actions"');
  });
});

describe('the fixture bundles', () => {
  it('carry the Rust engine results: eight principles per side, ids in display order', async () => {
    const src = new FixtureSource();
    for (const id of ['game-1', 'game-2', 'game-3']) {
      const b: ReviewBundle = await src.getBundle(id);
      for (const side of [b.principles.white, b.principles.black]) {
        expect(side.map((r) => r.id)).toEqual([...PRINCIPLE_IDS]);
        for (const r of side) {
          expect(r.observations).toBe(r.kept + r.violations.length);
          if (r.score != null) expect(Math.abs(r.score)).toBeLessThanOrEqual(100);
          for (const v of r.violations) {
            expect(b.game.moves[v.ply - 1]?.san).toBe(v.san);
            expect(v.explanation).not.toContain('control the centre squares');
          }
        }
      }
    }
  });
});
