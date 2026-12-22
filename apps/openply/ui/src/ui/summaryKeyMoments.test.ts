import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import type { ReviewBundle } from '../data/types';
import { setLanguage } from '../i18n';
import { initialState, type AppState } from '../state/store';
import { renderGuide } from './guideBar';
import { keyMomentsBlock } from './summary';

describe('key moments in the summary', () => {
  let bundle: ReviewBundle;
  const state = (extra: Partial<AppState> = {}): AppState => ({
    ...initialState(1280, 860), gameId: 'game-1', bundle, screen: 'summary', ...extra,
  });
  const only = (side: 'both' | 'me' | 'opponent') =>
    ({ settings: { ...state().settings, highlight_key_moves_for: side } });

  beforeEach(async () => { bundle = await new FixtureSource().getBundle('game-1'); });
  afterEach(() => setLanguage('auto'));

  it.each(['w', 'b'] as const)('offers the moves of an owner playing %s beside the whole tour', (owner) => {
    bundle.game.user_color = owner;
    const html = keyMomentsBlock(state(only('both')));
    expect(html).toContain(`data-action="tour" data-side="${owner}" data-primary`);
    expect(html).toContain('Take the tour · 8');
  });

  it('keeps one tour when there is no owner, or the settings already pick a side', () => {
    bundle.game.user_color = null;
    const count = (html: string) => html.match(/data-action="tour"/g)!.length;
    expect(count(keyMomentsBlock(state(only('both'))))).toBe(1);
    bundle.game.user_color = 'b';
    expect(count(keyMomentsBlock(state(only('me'))))).toBe(1);
  });

  it('warns about unfinished analysis, above the list and in place of "no key moves"', () => {
    expect(keyMomentsBlock(state())).not.toContain('km-note');
    bundle.analysis.status = 'partial';
    const html = keyMomentsBlock(state());
    expect(html.indexOf('km-note')).toBeGreaterThan(-1);
    expect(html.indexOf('km-note')).toBeLessThan(html.indexOf('<ol'));
    for (const p of bundle.analysis.plies) p.class = 'good';
    expect(keyMomentsBlock(state())).toContain('No key moments found so far.');
  });

  it('numbers the moves of a game from a custom position as that position does', () => {
    bundle.positions[7]!.fen_before = bundle.positions[7]!.fen_before.replace(/\d+$/, '34');
    expect(keyMomentsBlock(state())).toContain('34\u2026 Bg4');
  });

  it.each([['es', 'Tú', 'Rival'], ['de', 'Du', 'Gegner']])('is translated to %s, guide included', (language, you, opponent) => {
    setLanguage(language as 'es' | 'de');
    bundle.analysis.status = 'partial';
    bundle.game.user_color = 'b';
    const guide = renderGuide(state({ screen: 'review', ply: 8, guide: { side: null, seen: [] } }));
    expect(guide).toContain(`>${you}<`);
    expect(guide).toContain(`>${opponent}<`);
    expect(guide + keyMomentsBlock(state())).not.toMatch(/Key moment|Expected score|unfinished|My moves|Next key|Close|moments/);
  });
});
