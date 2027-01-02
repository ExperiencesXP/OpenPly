import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BranchGrade, BranchGradeInput } from '../data/appTypes';
import { PreviewSource } from '../data/previewSource';
import { TauriSource } from '../data/tauriSource';
import { DEFAULT_SETTINGS, type CoachNote, type CoachReply, type PositionEvaluation, type ReviewBundle, type Span } from '../data/types';
import { documentLanguage, setLanguage, t } from '../i18n';
import { makeBranchFeedback, type BranchFeedbackInput } from '../logic/branch';
import { analysisReplies } from '../logic/analysisCoach';
import { emptyCoachChat, retell, tellBuiltIn, type BuiltInReply } from '../logic/coachChat';
import { unanalysedBundle } from '../logic/unanalysed';
import { coachSummaryHtml, spansToPlain } from '../ui/format';
import { Controller } from './actions';
import { LiveModel } from './live';
import { initialState, Store } from './store';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), Channel: class { onmessage: unknown = null; } }));

const text = (value: string): Span => ({ kind: 'text', text: value });
const move: Span = { kind: 'move', san: 'Nf3', uci: 'g1f3' };
const plain = (spans: Span[]) => spansToPlain(spans, 'best', DEFAULT_SETTINGS);
const flush = () => new Promise((r) => setTimeout(r, 30));

/** Stands in for the desktop: every sentence names the language it is written in. */
function spoken(bundle: ReviewBundle, language: string): ReviewBundle {
  const reply = (question: string, next: CoachReply[] = []) => ({ question, answer: [move, text(` ${question} ${language}`)], next }) as unknown as CoachReply;
  return {
    ...bundle,
    language: language as ReviewBundle['language'],
    summaryLine: [text(`summary ${language}`)],
    talk: [reply('lesson')],
    coach: bundle.coach.map((note): CoachNote => ({ ...note, why: [text(`why ${language}`)], replies: [reply('best_reply', [reply('look_for')])] })),
  };
}

beforeEach(() => {
  const values = new Map<string, string>();
  vi.stubGlobal('localStorage', { getItem: (k: string) => values.get(k) ?? null, setItem: (k: string, v: string) => values.set(k, v), removeItem: (k: string) => values.delete(k) });
  vi.stubGlobal('window', { setTimeout: globalThis.setTimeout.bind(globalThis), clearTimeout: globalThis.clearTimeout.bind(globalThis) });
  setLanguage('en');
});
afterEach(() => {
  setLanguage('en');
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockReset();
});

describe('an open game when the language changes', () => {
  it('says the notes, the summary and the conversation again without an engine search', async () => {
    const source = new PreviewSource(4);
    const read = source.getBundle.bind(source);
    source.getBundle = async (id, options) => spoken(await read(id, options), documentLanguage());
    const searches = vi.fn(async () => { throw new Error('searched'); });
    Object.assign(source, { analysePosition: searches, analysePositionExact: searches, reviewThreat: searches, explainCandidateMove: searches });
    const store = new Store(initialState(1280, 800));
    const ctl = new Controller(store, source, new LiveModel(source));
    await ctl.loadGame((await source.listGames())[0]!.id, 3);
    await flush();
    const note = store.state.bundle!.coach[2]!;
    ctl.tellCoach({ ...note.replies![0]! } as BuiltInReply);
    ctl.tellCoach({ ...note.replies![0]!.next![0]! } as BuiltInReply);
    const typed = { role: 'user' as const, text: 'My own words' };
    store.set({ coachChat: { ...store.state.coachChat, messages: [...store.state.coachChat.messages, typed] } });
    expect(store.state.coachChat.messages[1]!.text).toBe('Nf3 best_reply en');

    setLanguage('de');
    await ctl.languageChanged();

    const { bundle, coachChat } = store.state;
    expect(plain(bundle!.coach[2]!.why)).toBe('why de');
    expect(coachSummaryHtml(bundle!, DEFAULT_SETTINGS)).toBe('<p>summary de</p>');
    expect(coachChat.messages.map((m) => m.text)).toEqual([
      t('coachVoice.ask.best_reply'), 'Nf3 best_reply de', t('coachVoice.ask.look_for'), 'Nf3 look_for de', 'My own words',
    ]);
    expect(store.state.ply).toBe(3);
    expect(searches).not.toHaveBeenCalled();
  });

  it('says the opening graded from the Lichess cloud again, from the evaluations it has', async () => {
    const source = new PreviewSource(4);
    const { game } = await source.getBundle((await source.listGames())[0]!.id);
    const ungraded = unanalysedBundle(game);
    const cloud = vi.fn(async (_id: string, ply: number): Promise<PositionEvaluation | null> => {
      if (ply > 2) return null;
      const uci = game.moves[ply]!.uci;
      return { fen: ungraded.positions[ply]!.fen_before, depth: 40, lines: [{ uci, pv: [uci], depth: 40, nodes: null, score: { kind: 'cp', value: ply % 2 ? -30 : 30 } }] };
    });
    // The first move is graded at once; the answer about the second is still on its way.
    let late = () => {};
    const grade = vi.fn(async (input: BranchGradeInput): Promise<BranchGrade> => {
      if (input.ply === 2) await new Promise<void>((resolve) => { late = resolve; });
      const local = makeBranchFeedback({ ...input, ply: input.ply! });
      const language = documentLanguage();
      const words = [text(`why ${language}`)];
      const replies = [{ question: 'why', answer: [text(`answer ${language}`)], next: [] }] as unknown as CoachReply[];
      return { analysis: local.analysis!, note: { ...local.note!, why: words, replies } };
    });
    const search = vi.fn(async () => { throw new Error('searched'); });
    Object.assign(source, { reviewCloudEval: cloud, gradeBranchMove: grade, analysePosition: search });
    const store = new Store(initialState(1280, 800));
    const ctl = new Controller(store, source, new LiveModel(source));
    store.set({ gameId: game.id, bundle: ungraded, ply: 1, screen: 'review', settings: { ...store.state.settings, cloud_evals: true } });
    await vi.waitFor(() => expect(grade).toHaveBeenCalledTimes(2));
    const note = (ply: number) => store.state.cloudGrades[ply]!.note!;
    expect(plain(note(1).why)).toBe('why en');
    ctl.tellCoach(note(1).replies![0]! as BuiltInReply);
    const asked = cloud.mock.calls.length;

    setLanguage('es');
    await ctl.languageChanged();
    expect(plain(note(1).why)).toBe('why es');
    expect(store.state.coachChat.messages.map((m) => m.text)).toEqual([t('coachVoice.ask.why'), 'answer es']);
    // Nothing stands in for the one still to come.
    expect(store.state.cloudGrades[2]).toBeUndefined();
    late();
    await vi.waitFor(() => expect(plain(note(2).why)).toBe('why es'));
    expect(cloud.mock.calls.length).toBeLessThanOrEqual(asked + 1);
    expect(search).not.toHaveBeenCalled();
  });

  it('closes the threat and "why not" panels, which only a search could fill again', async () => {
    const source = new PreviewSource(4);
    const store = new Store(initialState(1280, 800));
    const ctl = new Controller(store, source, new LiveModel(source));
    await ctl.loadGame((await source.listGames())[0]!.id, 3);
    ctl.openWhyNot();
    expect(store.state.whyNot).not.toBeNull();
    setLanguage('es');
    await ctl.languageChanged();
    expect(store.state.whyNot).toBeNull();
    expect(store.state.threat).toBeNull();
  });
});

describe('retell', () => {
  const about = { key: 'ply:3', label: '2. Nf3', ply: 3 };
  const say = (answer: Span[]) => plain(answer);
  const reply = (answer: Span[], over: Partial<BuiltInReply> = {}): BuiltInReply => ({ question: 'look_for', answer, ...over });

  it('picks the answer with the same facts when a question comes up twice', () => {
    const other: Span = { kind: 'move', san: 'Bb5', uci: 'f1b5' };
    const state = tellBuiltIn(emptyCoachChat(), reply([move, text(' in English')]), 'Nf3 in English', 'best', about);
    const told = retell(state, () => [reply([other, text(' falsch')], { next: [reply([text('richtig '), move])] })], say);
    expect(told.messages[1]!.text).toBe('richtig Nf3');
  });

  it('leaves an answer alone that the coach no longer gives', () => {
    const state = tellBuiltIn(emptyCoachChat(), reply([text('kept')], { basis: 'depth 12' }), 'kept', 'best', about);
    expect(retell(state, () => [], say).messages).toEqual(state.messages);
    expect(retell(state, () => [reply([text('neu')], { basis: 'depth 20' })], say).messages).toEqual(state.messages);
  });

  it('puts the questions of the Analysis board in the new language too', () => {
    const talk = (words: string) => [{ question: 'standing' as const, answer: [text(words)], basis: 'b', about: null }];
    const [asked] = analysisReplies(talk('level') as never, emptyCoachChat(), about);
    const state = tellBuiltIn(emptyCoachChat(), asked!, 'level', 'best', about);
    setLanguage('es');
    const told = retell(state, () => analysisReplies(talk('igualdad') as never, emptyCoachChat(), about), say);
    expect(told.messages.map((m) => m.text)).toEqual([t('analysisCoach.ask.standing', { san: '' }), 'igualdad']);
    expect(told.messages[0]!.text).not.toBe(state.messages[0]!.text);
  });
});

describe('the coach the desktop writes', () => {
  const start = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
  const after = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
  const evaluation = (fen: string, uci: string): PositionEvaluation => ({ fen, depth: 12, lines: [{ uci, score: { kind: 'cp', value: 20 }, pv: [uci], depth: 12, nodes: null }] });

  it('is asked for the language of the page in every call', async () => {
    const source = new TauriSource();
    const bundle = await new PreviewSource(1).getBundle((await new PreviewSource(1).listGames())[0]!.id);
    vi.mocked(invoke).mockImplementation(async (command) => (command === 'get_bundle' ? bundle : []));
    setLanguage('es');
    const calls: [string, () => Promise<unknown>][] = [
      ['get_bundle', () => source.getBundle('g')],
      ['position_talk', () => source.positionTalk(evaluation(start, 'e2e4'), null, null)],
      ['blunder_shield', () => source.blunderShield(3)],
      ['practice_coach_move', () => source.practiceCoachMove({ fenBefore: start, uci: 'e2e4', userColor: 'w' })],
      ['review_threat', () => source.reviewThreat({ fenBefore: start, fenAfter: after })],
      ['explain_candidate_move', () => source.explainCandidateMove({ fen: start, candidateUci: 'e2e4' })],
      ['export_annotated_pgn', () => source.exportAnnotatedPgn({} as never)],
      ['export_library_pgn', () => source.exportLibraryPgn({} as never)],
    ];
    for (const [command, run] of calls) {
      await run();
      expect(invoke, command).toHaveBeenLastCalledWith(command, expect.objectContaining({ language: 'es' }));
    }
  });

  it('asks again when the language changes before the answer is here', async () => {
    const source = new TauriSource();
    vi.mocked(invoke).mockImplementationOnce(async () => { setLanguage('de'); return [text('English')]; }).mockResolvedValueOnce([text('Deutsch')]);
    expect(await source.positionTalk(evaluation(start, 'e2e4'), null, null)).toEqual([text('Deutsch')]);
    expect(invoke).toHaveBeenLastCalledWith('position_talk', expect.objectContaining({ language: 'de' }));
  });

  it('keeps its own sentence about a book move, where the page would write English', async () => {
    const source = new TauriSource();
    const bundle = await new PreviewSource(1).getBundle((await new PreviewSource(1).listGames())[0]!.id);
    const first = bundle.analysis.plies[0]!;
    const book: ReviewBundle = {
      ...bundle,
      analysis: { ...bundle.analysis, plies: [{ ...first, class: 'book' }, ...bundle.analysis.plies.slice(1)] },
      coach: [{ ...bundle.coach[0]!, class: 'book', why: [text('sigue en la teoría.')] }, ...bundle.coach.slice(1)],
    };
    vi.mocked(invoke).mockResolvedValue(book);
    setLanguage('es');
    expect(plain((await source.getBundle('g')).coach[0]!.why)).toBe('sigue en la teoría.');
    setLanguage('en');
    expect(plain((await source.getBundle('g')).coach[0]!.why)).not.toBe('sigue en la teoría.');
  });

  it('has the only words on an explored move, so nothing English shows before it answers', async () => {
    const game = (await new PreviewSource(1).getBundle((await new PreviewSource(1).listGames())[0]!.id)).game;
    const input: BranchFeedbackInput = { game, ply: 1, uci: 'g1h3', san: 'Nh3', fenBefore: start, before: evaluation(start, 'e2e4'), after: { ...evaluation(after, 'e7e5'), fen: 'rnbqkbnr/pppppppp/8/8/8/7N/PPPPPPPP/RNBQKB1R b KQkq - 1 1' } };
    const english = makeBranchFeedback(input).note!;
    expect(english.why.length).toBeGreaterThan(0);
    setLanguage('de');
    const german = makeBranchFeedback(input).note!;
    expect([...german.why, ...german.better, ...german.deeper, ...german.buttons, ...german.replies!]).toEqual([]);
    expect(german.arrows).toEqual(english.arrows);
  });

  it('shows an English summary behind a translated result when the text is older', async () => {
    const bundle = await new PreviewSource(1).getBundle((await new PreviewSource(1).listGames())[0]!.id);
    setLanguage('es');
    const html = coachSummaryHtml(bundle, DEFAULT_SETTINGS);
    expect(html).toContain(t('coach.summary.original'));
    expect(html).toContain('<p lang="en">');
  });
});
