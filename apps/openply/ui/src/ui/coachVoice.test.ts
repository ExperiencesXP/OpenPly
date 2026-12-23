import { afterEach, describe, expect, it, vi } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { COACH_PERSONAS, DEFAULT_SETTINGS, type CoachNote, type ReviewBundle } from '../data/types';
import { setLanguage, t } from '../i18n';
import { computeLayout } from '../logic/layout';
import { keyToAction } from '../logic/keyboard';
import type { Controller } from '../state/actions';
import { initialState, type AppState } from '../state/store';
import { renderCoach } from './coach';
import { boardCoachSection, handleSettingsAction } from './settings';

const voice: Partial<CoachNote> = {
  aside: [{ kind: 'text', text: 'This is where the game turned.' }],
  replies: [
    { question: 'why', answer: [{ kind: 'text', text: 'It leaves <e5> loose.' }] },
    { question: 'plan', answer: [{ kind: 'text', text: 'Start with ' }, { kind: 'move', san: 'Nc6', uci: 'b8c6' }] },
  ],
};

async function setup(over: Partial<CoachNote> = voice): Promise<AppState> {
  const base = await new FixtureSource().getBundle('game-1');
  const ply = base.analysis.plies.find((p) => p.class === 'blunder')!.ply;
  const bundle: ReviewBundle = { ...base, coach: base.coach.map((n) => (n.ply === ply ? { ...n, aside: [], replies: [], ...over } : n)) };
  return { ...initialState(1440, 900), bundle, gameId: bundle.game.id, screen: 'review', ply };
}

afterEach(() => setLanguage('en'));

describe('coach card dialogue', () => {
  it('shows the look back at the game and the questions, with every answer closed', async () => {
    const { html } = renderCoach(await setup());
    expect(html).toContain('<p class="aside">This is where the game turned.</p>');
    expect(html).toContain('data-coach-reply="why" aria-expanded="false"');
    expect(html).toContain('data-coach-reply="plan" aria-expanded="false"');
    expect(html).not.toContain('data-coach-reply="look_for"');
    expect(html).not.toContain('coach-answer');
  });

  it('opens one answer at a time, escaped and with live move links', async () => {
    const state = await setup();
    const why = renderCoach(state, true, true, true, 'why').html;
    expect(why).toContain('data-coach-reply="why" aria-expanded="true"');
    expect(why).toContain('It leaves &lt;e5&gt; loose.');
    const plan = renderCoach(state, true, true, true, 'plan').html;
    expect(plan).toContain('data-coach-reply="why" aria-expanded="false"');
    expect(plan).toMatch(/coach-answer">Start with <span class="sp sp-move"[^>]*data-hover-uci="b8c6"/);
  });

  it('asks from the scrolling footer when the card is stacked', async () => {
    const html = renderCoach({ ...(await setup()), layout: computeLayout(390, 844, false) }, true, true, true, 'why').html;
    const [body, footer] = html.split('<footer class="coach-actions">') as [string, string];
    expect(body).toContain('coach-answer');
    expect(body).not.toContain('data-coach-reply');
    expect(footer).toContain('data-coach-reply="why" aria-expanded="true"');
  });

  it('leaves the answers to the conversation and offers its questions in the footer', async () => {
    const html = renderCoach(await setup(), true, true, true, 'why', '<button data-cc-built="0">Q</button>').html;
    expect(html).not.toContain('data-coach-reply');
    expect(html).not.toContain('coach-answer');
    expect(html.split('<footer')[1]).toContain('data-cc-built="0"');
    expect(renderCoach(await setup(), true, true, true, null, '').html).not.toContain('coach-asks');
  });

  it('adds nothing for notes written before the coach could answer', async () => {
    const { html } = renderCoach(await setup({ aside: undefined, replies: undefined }));
    expect(html).not.toContain('coach-replies');
    expect(html).not.toContain('class="aside"');
  });

  it('asks in the chosen language', async () => {
    setLanguage('de');
    expect(renderCoach(await setup()).html).toContain('Zeig mir den Plan');
  });
});

describe('coach settings', () => {
  it('offers every personality with a name, a description and a preview line', () => {
    const html = boardCoachSection({ ...DEFAULT_SETTINGS, coach_persona: 'strategist' });
    for (const id of COACH_PERSONAS) {
      for (const part of ['name', 'description', 'preview'] as const) expect(html).toContain(t(`coachVoice.${id}.${part}`));
    }
    expect(html).toMatch(/data-value="strategist" checked/);
    expect(html.match(/name="coach_persona"[^>]* checked/g)).toHaveLength(1);
  });

  it('starts as Classic at normal length, also with settings saved before this existed', () => {
    const html = boardCoachSection({ ...DEFAULT_SETTINGS, coach_persona: undefined, coach_detail: undefined });
    expect(html).toMatch(/data-value="classic" checked/);
    expect(html).toContain('data-key="coach_detail" data-value="normal" aria-pressed="true"');
  });

  it('saves the picked personality', () => {
    const updateSettings = vi.fn();
    const ctl = { store: { state: { settings: DEFAULT_SETTINGS } }, updateSettings } as unknown as Controller;
    const el = { dataset: { action: 'set', key: 'coach_persona', value: 'mentor' }, matches: () => false } as unknown as HTMLElement;
    expect(handleSettingsAction(ctl, el, {} as ParentNode)).toBe(true);
    expect(updateSettings).toHaveBeenCalledWith({ coach_persona: 'mentor' });
  });

  it('leaves the arrow keys to a focused radio button', () => {
    const target = { tagName: 'INPUT', type: 'radio' };
    expect(keyToAction({ key: 'ArrowDown', target })).toBeNull();
    expect(keyToAction({ key: 'ArrowDown', target: { tagName: 'BUTTON' } })).toBe('nextKey');
  });
});
