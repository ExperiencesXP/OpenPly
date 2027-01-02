import { afterEach, describe, expect, it, vi } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { COACH_PERSONAS, DEFAULT_SETTINGS, type CoachNote, type ReviewBundle } from '../data/types';
import { setLanguage, t } from '../i18n';
import { computeLayout } from '../logic/layout';
import { keyToAction } from '../logic/keyboard';
import { hasEngineAnalysis, unanalysedBundle } from '../logic/unanalysed';
import type { Controller } from '../state/actions';
import { initialState, type AppState } from '../state/store';
import { renderCoach } from './coach';
import { boardCoachSection, handleVolumeChange, handleSettingsAction } from './settings';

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
  it('shows the look back at the game and places stored questions in the Ask menu, with every answer closed', async () => {
    const { html } = renderCoach(await setup());
    const [card, menus] = html.split('</article>') as [string, string];
    expect(card).toContain('<p class="aside">This is where the game turned.</p>');
    expect(card).toContain('data-coach-menu="coachAskMenu"');
    expect(card).not.toContain('coach-answer');
    expect(menus).toContain('id="coachAskMenu"');
    expect(menus).toContain('data-coach-reply="why"');
    expect(menus).toContain('data-coach-reply="plan"');
    expect(menus).not.toContain('data-coach-reply="look_for"');
    expect(menus).not.toContain('aria-current="true"');
  });

  it('opens one answer at a time, escaped and with live move links', async () => {
    const state = await setup();
    const why = renderCoach(state, true, true, true, 'why').html;
    expect(why).toContain('data-coach-reply="why" aria-current="true"');
    expect(why).toContain('It leaves &lt;e5&gt; loose.');
    const plan = renderCoach(state, true, true, true, 'plan').html;
    expect(plan).not.toContain('data-coach-reply="why" aria-current="true"');
    expect(plan).toContain('data-coach-reply="plan" aria-current="true"');
    expect(plan).toMatch(/coach-answer">Start with <span class="sp sp-move"[^>]*data-hover-uci="b8c6"/);
  });

  it('keeps stored questions in the Ask menu and the open answer in the body when stacked', async () => {
    const html = renderCoach({ ...(await setup()), layout: computeLayout(390, 844, false) }, true, true, true, 'why').html;
    const [body, rest] = html.split('<footer class="coach-actions">') as [string, string];
    expect(body).toContain('coach-answer');
    expect(body).not.toContain('data-coach-reply');
    expect(rest).toContain('data-coach-menu="coachAskMenu"');
    expect(rest).toContain('data-coach-reply="why" aria-current="true"');
  });

  it('leaves the answers to the conversation and offers structured questions in the Ask menu', async () => {
    const html = renderCoach(await setup(), true, true, true, 'why', [
      { kind: 'built', index: 0, label: 'Why?' },
      { kind: 'own', label: 'Ask something else…' },
    ]).html;
    expect(html).not.toContain('data-coach-reply');
    expect(html).not.toContain('coach-answer');
    const [, menus] = html.split('</article>') as [string, string];
    expect(menus).toContain('id="coachAskMenu"');
    expect(menus).toContain('data-cc-built="0"');
    expect(menus).toContain('role="separator"');
    expect(menus).toContain('data-cc-own');
    expect(renderCoach(await setup(), true, true, true, null, []).html).not.toContain('id="coachAskMenu"');
  });

  it('passes the questions of the conversation on in every state of the card', async () => {
    const s = await setup();
    const { ply } = s;
    const retry = { ply, attempts: 0, lastWrong: null, hintShown: false } as unknown as NonNullable<AppState['retry']>;
    const states: Record<string, Partial<AppState>> = {
      note: {},
      guess: { guess: { uci: null, after: null } as unknown as AppState['guess'] },
      retry: { retry: { ...retry, status: 'try' } },
      solved: { retry: { ...retry, status: 'solved' } },
      spoiler: { spoilerFree: { active: true, choices: {}, revealed: false } as unknown as AppState['spoilerFree'] },
      start: { ply: 0 },
    };
    for (const [name, patch] of Object.entries(states)) {
      const html = renderCoach({ ...s, ...patch }, true, true, true, null, [{ kind: 'own', label: 'Ask something else…' }]).html;
      expect(html, name).toContain('data-coach-menu="coachAskMenu"');
      expect(html, name).toContain('data-cc-own');
    }
  });

  it('omits the Ask trigger and menu for notes without replies', async () => {
    const { html } = renderCoach(await setup({ aside: undefined, replies: undefined }));
    expect(html).not.toContain('data-coach-menu="coachAskMenu"');
    expect(html).not.toContain('id="coachAskMenu"');
    expect(html).not.toContain('class="aside"');
  });

  it('asks in the chosen language', async () => {
    setLanguage('de');
    const html = renderCoach(await setup()).html;
    expect(html).toContain('Zeig mir den Plan');
    expect(html).toContain('Fragen an den Trainer');
    expect(html).toContain('Nochmal versuchen');
  });

  it('shows a custom class name as text on the Retry card', async () => {
    const s = await setup();
    const html = renderCoach({
      ...s,
      settings: { ...s.settings, class_labels: { blunder: '<img src=x onerror=alert(1)>' } },
      retry: { ply: s.ply, status: 'try', attempts: 0, hintShown: false, lastWrong: null, solvedWith: null },
    }).html;
    expect(html).toContain('&lt;img src=x onerror=alert(1)&gt;');
    expect(html).not.toContain('<img src=x');
  });

  it('prioritises Retry on errors, Best on sound moves with a better move, and Show on best moves', async () => {
    const base = await setup();
    const footerOf = (html: string) => html.split('<footer class="coach-actions">')[1]?.split('</footer>')[0] ?? '';

    const blunderFoot = footerOf(renderCoach(base, true, true, true).html);
    expect(blunderFoot).toContain('class="chip-btn is-primary-step" data-action="retry"');
    expect(blunderFoot).toContain('class="chip-btn ca-secondary" data-action="best"');
    expect(blunderFoot).toContain('class="chip-btn is-icon" data-action="toggleShow"');
    expect(blunderFoot).toContain('data-coach-menu="coachMoreMenu"');

    const goodPly = base.bundle!.analysis.plies.find((p) => p.class === 'good' && p.best_uci && p.best_uci !== p.uci)!.ply;
    const goodFoot = footerOf(renderCoach({ ...base, ply: goodPly }, true, true, true).html);
    expect(goodFoot).toContain('class="chip-btn is-primary-step" data-action="best"');
    expect(goodFoot).not.toContain('data-action="retry"');

    const bestPly = base.bundle!.analysis.plies.find((p) => p.class === 'best')!.ply;
    const bestFoot = footerOf(renderCoach({ ...base, ply: bestPly }, true, true, true).html);
    expect(bestFoot).not.toContain('data-action="retry"');
    expect(bestFoot).not.toContain('data-action="best"');
    expect(bestFoot).toMatch(/class="chip-btn is-primary-step" data-action="(toggleShow|startExplore)"/);
  });

  it('places visual motif buttons, Study lines, Why not and Explore inside the More menu', async () => {
    const state = await setup({
      buttons: [
        { action: 'show_threat', label: 'Show threat', line: ['e2e4'], from_before: false, arrows: [] },
        { action: 'show_idea', label: 'Show idea', line: ['d2d4'], from_before: true, arrows: [] },
      ],
    });
    const { html } = renderCoach(state, true, true, true);
    const [card, menus] = html.split('</article>') as [string, string];
    expect(card).not.toContain('data-action="visual"');
    expect(card).not.toContain('data-action="studyLines"');
    expect(card).not.toContain('data-action="openWhyNot"');
    expect(menus).toContain('id="coachMoreMenu"');
    expect(menus).toContain('On the board');
    expect(menus).toContain('data-action="visual" data-index="0"');
    expect(menus).toContain('data-action="visual" data-index="1"');
    expect(menus).toContain('data-action="studyLines"');
    expect(menus).toContain('data-action="openWhyNot"');
    expect(menus).toContain('data-action="startExplore"');
  });

  it('keeps non-note card states to one row with overflow in the More menu and no duplicate Explore Pin', async () => {
    const base = await setup();
    const fen = base.bundle!.positions[base.ply - 1]!.fen_after;
    const explore = renderCoach({
      ...base,
      explore: {
        from: base.ply,
        fen,
        lastMove: null,
        history: [
          { fen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1', lastMove: null, evaluation: null, feedback: null },
          { fen, lastMove: ['e2', 'e4'], evaluation: null, feedback: null },
        ],
        feedback: null,
        evaluation: null,
      },
    }).html;
    expect(explore).toContain('data-action="exitExplore"');
    expect(explore).toContain('data-action="exploreUndo"');
    expect(explore).toContain('data-action="saveExploreBranch"');
    expect(explore).not.toContain('data-action="pinBoard"');

    const spoiler = renderCoach({
      ...base,
      spoilerFree: { side: 'both', revealed: false, choices: {} },
    }).html;
    const [spoilerCard, spoilerMenus] = spoiler.split('</article>') as [string, string];
    expect(spoilerCard).toContain('data-action="revealSpoilerFree"');
    expect(spoilerCard).not.toContain('data-action="exitSpoilerFree"');
    expect(spoilerMenus).toContain('data-action="exitSpoilerFree"');

    const unanalysed = renderCoach({
      ...base,
      bundle: unanalysedBundle(base.bundle!.game),
      settings: { ...DEFAULT_SETTINGS, cloud_evals: true },
    }, true, true, false).html;
    const [unCard, unMenus] = unanalysed.split('</article>') as [string, string];
    expect(unCard).toContain('data-action="analyseReviewPosition"');
    expect(unMenus).toContain('data-action="guess"');
    expect(unMenus).toContain('data-action="firstUncovered"');
  });
});

describe('coach settings', () => {
  it('offers every personality with a name, a description and a preview line', () => {
    const html = boardCoachSection({ ...DEFAULT_SETTINGS, coach_persona: 'strategist' });
    for (const id of COACH_PERSONAS) {
      for (const part of ['name', 'description', 'preview'] as const) expect(html).toContain(t(`coachVoice.${id}.${part}`));
    }
    expect(html).toMatch(/data-value="strategist" checked/);
    expect(html.match(/name="coach_persona_screen"[^>]* checked/g)).toHaveLength(1);
  });

  it('starts as Classic at normal length, also with settings saved before this existed', () => {
    const html = boardCoachSection({ ...DEFAULT_SETTINGS, coach_persona: undefined, coach_detail: undefined });
    expect(html).toMatch(/data-value="classic" checked/);
    expect(html).toContain('data-key="coach_detail" data-value="normal" aria-pressed="true"');
  });

  it('offers both arrow styles with a preview; an unknown stored value shows as OpenPly', () => {
    const html = boardCoachSection({ ...DEFAULT_SETTINGS, arrow_style: 'curly' as never });
    expect(html).toMatch(/data-value="openply" checked/);
    expect(html.match(/name="arrow_style_screen"/g)).toHaveLength(2);
    expect(html.match(/class="arrow-preview"/g)).toHaveLength(2);
    expect(boardCoachSection({ ...DEFAULT_SETTINGS, arrow_style: 'lichess' })).toMatch(/data-value="lichess" checked/);
  });

  it('keeps the radio groups of the review drawer apart from the Settings screen', () => {
    // Both are in the page at once: one shared name would clear the choice in the other.
    const names = (group: string) => new Set([...boardCoachSection(DEFAULT_SETTINGS, group).matchAll(/type="radio" name="([^"]+)"/g)].map(([, name]) => name));
    expect(names('screen').size).toBe(4);
    expect([...names('screen')].filter((name) => names('drawer').has(name))).toEqual([]);
  });

  it('asks only once whose key moves to highlight', () => {
    expect(boardCoachSection(DEFAULT_SETTINGS).match(/data-key="highlight_key_moves_for" data-value="me"/g)).toHaveLength(1);
  });

  it('offers the board looks and sounds; settings from before them show the defaults', () => {
    const { board_theme: _b, piece_set: _p, move_sounds: _m, sound_volume: _v, ...old } = DEFAULT_SETTINGS;
    const html = boardCoachSection(old);
    expect(html).toMatch(/data-value="green" checked/);
    expect(html).toMatch(/data-value="cburnett" checked/);
    expect(html).toContain('aria-checked="false" aria-label="Move sounds"');
    expect(html).toMatch(/data-sound-volume [^>]*value="50"/);
    expect(html.match(/name="board_theme_screen"/g)).toHaveLength(5);
    expect(html.match(/name="piece_set_screen"/g)).toHaveLength(4);
    expect(boardCoachSection({ ...DEFAULT_SETTINGS, board_theme: 'blue', piece_set: 'celtic' })).toMatch(/data-value="blue" checked[\s\S]*data-value="celtic" checked/);
  });

  it('saves the volume as a number', () => {
    const updateSettings = vi.fn();
    const ctl = { updateSettings } as unknown as Controller;
    const slider = { id: 'soundVolume_screen', value: '35', dataset: { soundVolume: '' } } as unknown as HTMLInputElement;
    expect(handleVolumeChange(ctl, slider, { querySelector: () => null } as unknown as ParentNode)).toBe(true);
    expect(updateSettings).toHaveBeenCalledWith({ sound_volume: 35 });
    expect(handleVolumeChange(ctl, { dataset: {} } as HTMLInputElement, {} as ParentNode)).toBe(false);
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

describe('cloud-graded coach card before local engine analysis', () => {
  async function cloudSetup(): Promise<{ state: AppState; ply: number }> {
    const analysed = await new FixtureSource().getBundle('game-1');
    const target = analysed.analysis.plies.find(
      (p) => p.class === 'blunder' && p.best_uci && p.best_uci !== p.uci,
    )!;
    const ply = target.ply;
    const beforePos = analysed.positions[ply - 1]!;
    const afterPos = analysed.positions[ply]!;
    const baseNote = analysed.coach[ply - 1]!;
    const bundle = unanalysedBundle(analysed.game);
    expect(hasEngineAnalysis(bundle)).toBe(false);

    const beforeLines = beforePos.lines.length >= 2
      ? beforePos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 24, nodes: null }))
      : [
          { uci: target.best_uci!, score: { kind: 'cp' as const, value: 80 }, pv: [target.best_uci!, afterPos.lines[0]?.uci ?? 'e7e5'], depth: 24, nodes: null },
          { uci: target.uci, score: { kind: 'cp' as const, value: -250 }, pv: [target.uci], depth: 24, nodes: null },
        ];
    const afterLines = afterPos.lines.length > 0 && afterPos.lines[0]!.pv.length > 0
      ? afterPos.lines.map((l) => ({ uci: l.uci, score: l.score, pv: l.pv, depth: 24, nodes: null }))
      : [{ uci: 'e7e5', score: { kind: 'cp' as const, value: 250 }, pv: ['e7e5'], depth: 24, nodes: null }];

    const state: AppState = {
      ...initialState(1440, 900),
      bundle,
      gameId: bundle.game.id,
      screen: 'review',
      ply,
      deeperOpen: true,
      gradeExplainOpen: true,
      settings: { ...DEFAULT_SETTINGS, cloud_evals: true },
      cloudGrades: {
        [ply]: {
          analysis: target,
          note: {
            ...baseNote,
            why: baseNote.why.length ? baseNote.why : [{ kind: 'text', text: 'Drops a piece.' }],
            deeper: baseNote.deeper.length ? baseNote.deeper : [[{ kind: 'text', text: 'Material drops.' }]],
            replies: voice.replies,
          },
          confirmed: true,
        },
      },
      cloudPreview: {
        [ply - 1]: { fen: beforePos.fen_before, depth: 24, lines: beforeLines },
        [ply]: { fen: afterPos.fen_before, depth: 24, lines: afterLines },
      },
    };
    return { state, ply };
  }

  it('renders expanded coach controls, difficulty, show, explain, and retry on a cloud-graded move', async () => {
    const { state } = await cloudSetup();
    const { html } = renderCoach({ ...state, layout: { ...state.layout, moves: 0 } }, true, true, true, 'why');

    expect(html).not.toContain('ge-dock');
    expect(html).toContain('class="badge-btn"');
    expect(html).toContain('class="why"');
    expect(html).toContain('data-action="deeper"');
    expect(html).toContain('<ul class="deeper">');
    expect(html).toContain('data-coach-reply="why"');
    expect(html).toContain('class="coach-answer"');
    expect(html).toContain('Why this grade?');
    expect(html).toContain('class="ge-card"');
    expect(html).toContain('class="coach-reply-hint"');
    expect(html).toContain('data-action="studyLines"');
    expect(html).toContain('data-action="toggleShow"');
    expect(html).toContain('class="coach-meta"');
    expect(html).toContain('data-action="retry"');
    expect(html).not.toContain('data-action="addToTraining"');
  });

  it('shows every detail in the wide layout, with the grade explanation docked below the text', async () => {
    const { state } = await cloudSetup();
    const wide = { ...state, deeperOpen: false, layout: { ...state.layout, moves: 300 } };
    const { html } = renderCoach(wide, true, true, true, 'why');

    expect(html).toContain('<ul class="deeper">');
    expect(html).not.toContain('data-action="deeper"');
    expect(html).not.toContain('data-action="deeperPin"');
    expect(html).not.toContain('class="ge-card"');
    expect(html).toContain('class="ge-dock is-open"');
    expect(html.indexOf('class="coach-body"')).toBeLessThan(html.indexOf('class="ge-dock'));
    expect(html.indexOf('class="ge-dock')).toBeLessThan(html.indexOf('class="coach-actions'));

    const folded = renderCoach({ ...wide, gradeExplainOpen: false }).html;
    expect(folded).toContain('data-action="toggleGradeExplain" aria-expanded="false"');
    expect(folded).not.toContain('class="ge-facts"');
  });

  it('enters the Retry card when s.retry is active on a cloud-graded move', async () => {
    const { state, ply } = await cloudSetup();
    const { html } = renderCoach({
      ...state,
      retry: { ply, status: 'try', attempts: 0, hintShown: false, lastWrong: null, solvedWith: null },
    });

    expect(html).toContain('Find a better move');
    expect(html).toContain('data-action="retryHint"');
    expect(html).toContain('data-action="endRetry"');
    expect(html).not.toContain('Why this grade?');
  });
});
