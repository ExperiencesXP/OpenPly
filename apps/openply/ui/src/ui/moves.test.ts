import { afterEach, describe, expect, it } from 'vitest';
import { catalogs } from '../i18n/messages';
import { setLanguage } from '../i18n';
import type { AppState } from '../state/store';
import type { PlyAnalysis } from '../data/types';
import { markCurrentMove, moveLabel } from './moves';

/** A move button: its class list, attributes and `data-ply`. */
class FakeButton {
  readonly classes = new Set<string>();
  readonly attrs = new Map<string, string>();
  readonly classList = {
    add: (c: string) => void this.classes.add(c),
    remove: (c: string) => void this.classes.delete(c),
  };
  constructor(readonly ply: number) {}
  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }
  removeAttribute(name: string): void {
    this.attrs.delete(name);
  }
}

class FakeList {
  readonly buttons = [1, 2, 3, 4].map((ply) => new FakeButton(ply));
  querySelectorAll(selector: string): FakeButton[] {
    expect(selector).toBe('.is-current, [aria-current]');
    return this.buttons.filter((b) => b.classes.has('is-current') || b.attrs.has('aria-current'));
  }
  querySelector(selector: string): FakeButton | null {
    const ply = Number(/data-ply="(\d+)"/.exec(selector)?.[1]);
    return this.buttons.find((b) => b.ply === ply) ?? null;
  }
}

describe('markCurrentMove', () => {
  it('leaves exactly one move marked current, for sighted and screen-reader users alike', () => {
    const list = new FakeList();
    const root = list as unknown as ParentNode;
    markCurrentMove(root, 1);
    markCurrentMove(root, 2);
    markCurrentMove(root, 4);
    const current = list.buttons.filter((b) => b.attrs.get('aria-current') === 'true');
    expect(current.map((b) => b.ply)).toEqual([4]);
    expect(list.buttons.filter((b) => b.classes.has('is-current')).map((b) => b.ply)).toEqual([4]);
  });

  it('clears the marker when the ply has no button (the start position)', () => {
    const list = new FakeList();
    const root = list as unknown as ParentNode;
    markCurrentMove(root, 3);
    expect(markCurrentMove(root, 0)).toBeNull();
    expect(list.buttons.some((b) => b.attrs.has('aria-current') || b.classes.has('is-current'))).toBe(false);
  });
});

describe('accessible names contain the visible text (WCAG 2.5.3)', () => {
  afterEach(() => setLanguage('auto'));

  const state = (over: object = {}) =>
    ({
      settings: { show_time_per_move: true, class_labels: {} },
      spoilerFree: null,
      bundle: {
        game: { time_control: { initial_ms: 180_000, increment_ms: 0 }, moves: [{ clock_ms: 170_000 }] },
        analysis: { plies: [] },
      },
      ...over,
    }) as unknown as AppState;
  const ply = { ply: 3, color: 'w', san: 'Nf3', class: 'best', best_class: 'great', think_ms: 3200 } as unknown as PlyAnalysis;

  it('names a move with its SAN, think time and pace delta first, then what the badges mean', () => {
    setLanguage('en');
    expect(moveLabel(state(), ply, { graded: true, cloud: false, delta: true })).toMatch(
      /^Nf3 3\.2s [+\u2212\u00b1]\d+\.\d, Best, Great was available$/,
    );
    expect(moveLabel(state(), ply, { graded: true, cloud: true, delta: false })).toBe('Nf3 3.2s, Best, Great was available, Lichess cloud');
    expect(moveLabel(state(), ply, { graded: false, cloud: false, delta: false })).toBe('Nf3 3.2s');
  });

  it('includes the guess shown after a spoiler-free replay, in the interface language', () => {
    const guess = (choice: object) => state({ spoilerFree: { revealed: true, choices: { 3: choice } } });
    setLanguage('de');
    const label = moveLabel(guess({ matchedOriginal: false, chosenSan: 'd4' }), ply, { graded: true, cloud: false, delta: false });
    expect(label).toMatch(/^Nf3 d4 3\.2s, Dein Tipp: d4, /);
  });

  it.each(Object.entries(catalogs))('%s keeps the accuracy and Deepen button text contiguous in their names', (_language, catalog) => {
    const text = catalog as unknown as Record<string, string>;
    expect(text['boardView.reviewApp.accuracyWhiteBlack']).toContain('{value} {value2}');
    expect(text['boardView.reviewApp.deepenTheAnalysisToDepth']).toContain(
      `${text['boardView.reviewApp.deepen']} ${text['boardView.reviewApp.to']}`,
    );
    expect(text['timedAnalysis.deepenTooltipTime']).toContain(
      `${text['boardView.reviewApp.deepen']} ${text['boardView.reviewApp.to']}`,
    );
  });
});
