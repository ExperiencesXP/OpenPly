import { describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { setLanguage } from '../i18n';
import { TauriSource, SAVED_TOKEN, settingsForShell, settingsFromShell } from './tauriSource';
import { DEFAULT_SETTINGS, type Game, type PlyAnalysis, type PositionEvaluation, type ReviewBundle, type ReviewSettings } from './types';
import { spansToPlain } from '../ui/format';

describe('saved tokens between the shell and the page', () => {
  it('turns presence flags into a placeholder the settings screens read as "set"', () => {
    const fromShell = settingsFromShell({
      ...DEFAULT_SETTINGS,
      update_github_token: null,
      lichess_explorer_token: null,
      lichess_sync_token: null,
      has_update_github_token: true,
      has_lichess_explorer_token: false,
      has_lichess_sync_token: true,
    });
    expect(fromShell.update_github_token).toBe(SAVED_TOKEN);
    expect(fromShell.update_github_token?.trim()).toBeTruthy();
    expect(fromShell.lichess_explorer_token).toBeNull();
    expect(fromShell.lichess_sync_token).toBe(SAVED_TOKEN);
    expect('has_update_github_token' in fromShell).toBe(false);
    expect('has_lichess_sync_token' in fromShell).toBe(false);
  });

  it('never sends the placeholder back, so the shell keeps the stored token', () => {
    const page: ReviewSettings = {
      ...DEFAULT_SETTINGS,
      update_github_token: SAVED_TOKEN,
      lichess_explorer_token: 'lip_new',
      lichess_sync_token: SAVED_TOKEN,
    };
    const wire = settingsForShell(page);
    expect(wire.update_github_token).toBeNull();
    expect(wire.lichess_explorer_token).toBe('lip_new');
    expect(wire.lichess_sync_token).toBeNull();
  });

  it('passes an explicit clear through unchanged', () => {
    const wire = settingsForShell({ ...DEFAULT_SETTINGS, update_github_token: '', lichess_sync_token: '' });
    expect(wire.update_github_token).toBe('');
    expect(wire.lichess_sync_token).toBe('');
  });
});

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), Channel: class { onmessage: unknown = null; } }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

it('routes Insights progress to the requesting view only', async () => {
  const source = new TauriSource();
  const update = vi.fn();
  await source.getInsights({}, update);
  const { progress } = vi.mocked(invoke).mock.lastCall?.[1] as { progress: { onmessage: (counts: number[]) => void } };
  progress.onmessage([8, 24]);
  expect(update).toHaveBeenCalledWith(8, 24);
  await source.getInsights({});
  expect(invoke).toHaveBeenLastCalledWith('get_insights', { filter: {}, progress: null });
});

it('names an opening translation by its moves and sends no text', async () => {
  const request = { moves: ['e4', 'c5'], fen: 'f', game_id: null, language: 'de' };
  await new TauriSource().translateOpening(3, request);
  expect(invoke).toHaveBeenLastCalledWith('translate_opening', { id: 3, request });
  await new TauriSource().cachedOpeningTranslation(request);
  expect(invoke).toHaveBeenLastCalledWith('cached_opening_translation', { request });
  await new TauriSource().cancelOpeningTranslation(3);
  expect(invoke).toHaveBeenLastCalledWith('cancel_opening_translation', { id: 3 });
});

it('gives Ask Coach a channel for its progress', async () => {
  vi.mocked(invoke).mockResolvedValueOnce({});
  const report = vi.fn();
  await new TauriSource().coachChat({ scope: 'position', fen: 'f', history: [], question: 'q' }, report);
  expect(invoke).toHaveBeenLastCalledWith('coach_ai_chat', {
    request: { scope: 'position', task: 'ask', game_id: null, ply: null, fen: 'f', insights_filter: null, history: [], local_only: false, exercise: null, language: null, question: 'q', model: null },
    progress: expect.objectContaining({ onmessage: report }),
  });
});

it('tells the desktop backend that a coach question is about a local-only position', async () => {
  vi.mocked(invoke).mockResolvedValueOnce({});
  await new TauriSource().coachChat({ scope: 'position', fen: 'f', history: [], localOnly: true, question: 'q' });
  expect(invoke).toHaveBeenLastCalledWith('coach_ai_chat', expect.objectContaining({
    request: expect.objectContaining({ local_only: true }),
  }));
});

it('tests a Coach AI server under the desktop argument names', async () => {
  vi.mocked(invoke).mockResolvedValueOnce({ model: 'm', elapsed_ms: 5, on_this_computer: true, reasoning_refused: false });
  await new TauriSource().coachTestConnection({ provider: 'ollama', url: 'http://localhost:1' });
  expect(invoke).toHaveBeenLastCalledWith('coach_ai_test_connection', {
    request: { provider: 'ollama', url: 'http://localhost:1', api_key: null, model: null },
  });
});

it('calls each purpose-specific desktop file or folder dialog with no arguments', async () => {
  const source = new TauriSource();
  for (const [call, command] of [
    [() => source.pickEngineFile(), 'pick_engine_file'],
    [() => source.pickCompareEngineFile(), 'pick_compare_engine_file'],
    [() => source.pickWatchedPgnFolder(), 'pick_watched_pgn_folder'],
    [() => source.pickUpdateBuildFolder(), 'pick_update_build_folder'],
    [() => source.pickSyzygyFolder(), 'pick_syzygy_folder'],
  ] as const) {
    vi.mocked(invoke).mockResolvedValueOnce('/chosen/path');
    await expect(call()).resolves.toBe('/chosen/path');
    expect(invoke).toHaveBeenLastCalledWith(command, undefined);
  }
});

it('sends the opponent move and chosen reply to Practice using the desktop argument names', async () => {
  const input = {
    repertoire_id: 'repertoire:pgn:main', deviation_ply: 2,
    fen_before: 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1',
    played_uci: 'c7c5', reply_uci: 'g1f3',
  };
  await new TauriSource().practiceAddRepertoireReply(input);
  expect(invoke).toHaveBeenCalledWith('practice_add_repertoire_reply', input);
});

describe('the Coach AI key between the shell and the page', () => {
  it('shows a saved key only as the placeholder and never sends it back', () => {
    const fromShell = settingsFromShell({
      ...DEFAULT_SETTINGS,
      coach_ai_provider: 'openai',
      coach_ai_api_key: null,
      has_coach_ai_api_key: true,
    });
    expect(fromShell.coach_ai_api_key).toBe(SAVED_TOKEN);
    expect('has_coach_ai_api_key' in fromShell).toBe(false);
    expect(settingsForShell(fromShell).coach_ai_api_key).toBeNull();
    expect(settingsForShell({ ...fromShell, coach_ai_api_key: '' }).coach_ai_api_key).toBe('');
    expect(settingsForShell({ ...fromShell, coach_ai_api_key: 'sk-new' }).coach_ai_api_key).toBe('sk-new');
  });

  it('keeps where secrets are stored for the page but never sends it back', () => {
    const fromShell = settingsFromShell({ ...DEFAULT_SETTINGS, secrets_in_keychain: true });
    expect(fromShell.secrets_in_keychain).toBe(true);
    expect('secrets_in_keychain' in settingsForShell(fromShell)).toBe(false);
  });
});

it('names the source game on every online position lookup, and records handoffs', async () => {
  const source = new TauriSource();
  const sent = async (call: Promise<unknown>) => {
    await call;
    return vi.mocked(invoke).mock.lastCall;
  };
  vi.mocked(invoke).mockResolvedValue(null);
  expect(await sent(source.cloudEvalFen('f', 'g'))).toEqual(['cloud_eval_fen', { fen: 'f', game_id: 'g' }]);
  expect(await sent(source.cloudEvalFen('f'))).toEqual(['cloud_eval_fen', { fen: 'f', game_id: null }]);
  expect(await sent(source.openingExplorer('masters', 'f', 'g'))).toEqual(['opening_explorer', { database: 'masters', fen: 'f', game_id: 'g' }]);
  expect(await sent(source.reviewTablebase('f', 'g'))).toEqual(['review_tablebase', { fen: 'f', game_id: 'g' }]);
  expect(await sent(source.markLocalOnlyPositions(['f']))).toEqual(['mark_local_only_positions', { fens: ['f'] }]);
  expect(await sent(source.gameIsLocalOnly('g'))).toEqual(['game_is_local_only', { game_id: 'g' }]);
  expect(await sent(source.positionIsLocalOnly('f'))).toEqual(['position_is_local_only', { fen: 'f', game_id: null }]);
});

it('sends drill results under the names the shell reads', async () => {
  const source = new TauriSource();
  vi.mocked(invoke).mockResolvedValue(true);
  const result = {
    id: 'r1', section: 'clock' as const, drill_id: 'd', game_id: null, ply: null, solved: null, score: 80,
    elapsed_ms: null, details: { move: 100, time: 60 }, finished_at: 1_000,
  };
  await source.recordTrainingResult(result);
  expect(invoke).toHaveBeenLastCalledWith('record_training_result', { result });
  const baseline = { completed: 3, score_sum: 150, best_score: 70, details: { move: 200, time: 90 } };
  await source.importTrainingBaseline('clock', baseline);
  expect(invoke).toHaveBeenLastCalledWith('import_training_baseline', { section: 'clock', baseline });
  await source.trainingTotals('blunder_shield');
  expect(invoke).toHaveBeenLastCalledWith('training_totals', { section: 'blunder_shield' });
});

describe('gradeBranchMove', () => {
  const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
  const AFTER_E4 = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1';
  const SCANDI_BEFORE = 'rnbqkbnr/ppp1pppp/8/3p4/4P3/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 2';
  const SCANDI_AFTER = 'rnbqkbnr/ppp1pppp/8/3P4/8/8/PPPP1PPP/RNBQKBNR b KQkq - 0 2';

  const makeGame = (moves: Game['moves']): Game => ({
    id: 'g-book',
    platform: 'lichess',
    external_id: null,
    url: null,
    white: { name: 'Alice', rating: 1800, title: null },
    black: { name: 'Bob', rating: 1800, title: null },
    user_color: 'w',
    result: '*',
    termination: null,
    rated: null,
    started_at: null,
    time_control: {
      initial_ms: 300_000,
      increment_ms: 0,
      delay_ms: 0,
      delay_kind: 'none',
      periods: [],
      daily_seconds_per_move: null,
      speed: 'blitz',
      speed_origin: 'platform',
      raw: '300+0',
    },
    opening: null,
    initial_fen: START_FEN,
    moves,
  });

  const makeEval = (fen: string, bestUci = 'e2e4'): PositionEvaluation => ({
    fen,
    depth: 20,
    lines: [{ uci: bestUci, score: { kind: 'cp', value: 25 }, pv: [bestUci], depth: 20, nodes: null }],
  });

  const makePlyAnalysis = (ply: number, san: string, uci: string, cls: PlyAnalysis['class']): PlyAnalysis => ({
    ply,
    color: 'w',
    san,
    uci,
    phase: 'opening',
    score_before: { kind: 'cp', value: 20 },
    score_after: { kind: 'cp', value: 20 },
    ep_before: 0.52,
    ep_after: 0.52,
    ep_loss: 0,
    class: cls,
    overridden_band: null,
    turning_point: false,
    best_uci: uci,
    best_pv: [uci],
    ep_if_best: 0.52,
    think_ms: null,
    pressure: null,
    motifs: [],
    blunder_cause: null,
    sacrificed_material: 0,
    best_class: null,
    move_accuracy: 100,
  });

  it('forwards ply, completes bare Rust Book headlines, and builds position-aware book explanations', async () => {
    const source = new TauriSource();
    const game = makeGame([
      { ply: 1, san: 'e4', uci: 'e2e4', fen_after: AFTER_E4, clock_ms: null, think_ms: null },
    ]);
    const before = makeEval(START_FEN, 'e2e4');
    const after = makeEval(AFTER_E4, 'e7e5');
    vi.mocked(invoke).mockResolvedValueOnce({
      analysis: makePlyAnalysis(1, 'e4', 'e2e4', 'book'),
      note: {
        ply: 1,
        class: 'book',
        headline: [{ kind: 'move', san: 'e4', uci: 'e2e4' }, { kind: 'text', text: ' is ' }],
        why: [{ kind: 'text', text: 'Still in main opening theory.' }],
        better: [],
        time: [],
        deeper: [],
        arrows: [],
        buttons: [],
        retry_available: false,
      },
      opening: { eco: 'B00', name: "King's Pawn Game", book_plies: 1 },
      is_last_book: true,
    });

    const graded = await source.gradeBranchMove({
      game,
      ply: 1,
      uci: 'e2e4',
      san: 'e4',
      fenBefore: START_FEN,
      before,
      after,
    });

    expect(invoke).toHaveBeenLastCalledWith('grade_branch_move', {
      game_id: 'g-book',
      fen_before: START_FEN,
      uci: 'e2e4',
      san: 'e4',
      before,
      after,
      ply: 1,
      language: 'en',
    });
    const headline = spansToPlain(graded.note!.headline, 'book', DEFAULT_SETTINGS);
    expect(headline).toBe('e4 is book');
    expect(headline).not.toBe('e4 is ');
    const why = spansToPlain(graded.note!.why, 'book', DEFAULT_SETTINGS);
    expect(why).toContain('occupies the centre on e4');
    expect(why).toContain("last book move in King's Pawn Game (B00)");
    expect(why).not.toBe('Still in main opening theory.');
  });

  it('matches getBundle coach addressing and completes non-book bare headlines', async () => {
    const source = new TauriSource();
    vi.mocked(invoke).mockResolvedValueOnce({ ...DEFAULT_SETTINGS, coach_addressing: 'names' });
    await source.getSettings();

    const game = makeGame([
      { ply: 1, san: 'e4', uci: 'e2e4', fen_after: AFTER_E4, clock_ms: null, think_ms: null },
      { ply: 2, san: 'd5', uci: 'd7d5', fen_after: SCANDI_BEFORE, clock_ms: null, think_ms: null },
      { ply: 3, san: 'exd5', uci: 'e4d5', fen_after: SCANDI_AFTER, clock_ms: null, think_ms: null },
    ]);
    const rawNote = {
      ply: 3,
      class: 'book' as const,
      headline: [{ kind: 'move' as const, san: 'exd5', uci: 'e4d5' }, { kind: 'text' as const, text: ' is ' }],
      why: [{ kind: 'text' as const, text: 'Book move.' }],
      better: [],
      time: [],
      deeper: [],
      arrows: [],
      buttons: [],
      retry_available: false,
    };

    vi.mocked(invoke).mockResolvedValueOnce({
      analysis: makePlyAnalysis(3, 'exd5', 'e4d5', 'book'),
      note: rawNote,
      opening: { eco: 'B01', name: 'Scandinavian Defense', book_plies: 3 },
      is_last_book: false,
    });
    const branchGraded = await source.gradeBranchMove({
      game,
      ply: 3,
      uci: 'e4d5',
      san: 'exd5',
      fenBefore: SCANDI_BEFORE,
      before: makeEval(SCANDI_BEFORE, 'e4d5'),
      after: makeEval(SCANDI_AFTER, 'd8d5'),
    });

    const bundleStub: ReviewBundle = {
      game,
      analysis: {
        game_id: game.id,
        grading: { white_rating: 1800, black_rating: 1800, rules_version: 'openply-grading-20' },
        status: 'complete',
        depth: 18,
        plies: [makePlyAnalysis(1, 'e4', 'e2e4', 'book'), makePlyAnalysis(2, 'd5', 'd7d5', 'book'), makePlyAnalysis(3, 'exd5', 'e4d5', 'book')],
        accuracy: {
          method: 'lichess',
          white: { overall: 100, opening: 100, middlegame: null, endgame: null },
          black: { overall: 100, opening: 100, middlegame: null, endgame: null },
        },
        alt_accuracy: {
          method: 'chess_com_style',
          white: { overall: 100, opening: 100, middlegame: null, endgame: null },
          black: { overall: 100, opening: 100, middlegame: null, endgame: null },
        },
        ratings: { white: null, black: null, method: 'test' },
        phase_starts: [null, null],
        created_at: 0,
      },
      coach: [
        { ...rawNote, ply: 1, headline: [{ kind: 'move', san: 'e4', uci: 'e2e4' }, { kind: 'text', text: ' is ' }] },
        { ...rawNote, ply: 2, headline: [{ kind: 'move', san: 'd5', uci: 'd7d5' }, { kind: 'text', text: ' is ' }] },
        rawNote,
      ],
      summaryLine: [],
      positions: [
        { ply: 1, fen_before: START_FEN, fen_after: AFTER_E4, lines: [], depth: 18, legal_moves: 20, sacrifice: false },
        { ply: 2, fen_before: AFTER_E4, fen_after: SCANDI_BEFORE, lines: [], depth: 18, legal_moves: 20, sacrifice: false },
        { ply: 3, fen_before: SCANDI_BEFORE, fen_after: SCANDI_AFTER, lines: [], depth: 18, legal_moves: 31, sacrifice: false },
      ],
      principles: { rules_version: 'test', white: [], black: [] },
    };
    vi.mocked(invoke).mockResolvedValueOnce(bundleStub);
    const bundle = await source.getBundle(game.id);

    expect(spansToPlain(branchGraded.note!.why, 'book', DEFAULT_SETTINGS))
      .toBe(spansToPlain(bundle.coach[2]!.why, 'book', DEFAULT_SETTINGS));
    expect(spansToPlain(branchGraded.note!.why, 'book', DEFAULT_SETTINGS)).toContain('for Alice');

    vi.mocked(invoke).mockResolvedValueOnce({
      analysis: makePlyAnalysis(4, 'Qh5', 'd1h5', 'mistake'),
      note: {
        ply: 4,
        class: 'mistake',
        headline: [{ kind: 'move', san: 'Qh5', uci: 'd1h5' }, { kind: 'text', text: ' is ' }],
        why: [{ kind: 'text', text: 'Loses time.' }],
        better: [],
        time: [],
        deeper: [],
        arrows: [],
        buttons: [],
        retry_available: true,
      },
    });
    const nonBook = await source.gradeBranchMove({
      game,
      uci: 'd1h5',
      san: 'Qh5',
      fenBefore: SCANDI_AFTER,
      before: makeEval(SCANDI_AFTER, 'b1c3'),
      after: makeEval(SCANDI_AFTER, 'g7g6'),
    });
    expect(spansToPlain(nonBook.note!.headline, 'mistake', DEFAULT_SETTINGS)).toBe('Qh5 is a mistake');
  });

  it('handles opening: null with is_last_book: true cleanly without crashing', async () => {
    const source = new TauriSource();
    const game = makeGame([
      { ply: 1, san: 'e4', uci: 'e2e4', fen_after: AFTER_E4, clock_ms: null, think_ms: null },
    ]);
    vi.mocked(invoke).mockResolvedValueOnce({
      analysis: makePlyAnalysis(1, 'e4', 'e2e4', 'book'),
      note: {
        ply: 1,
        class: 'book',
        headline: [{ kind: 'move', san: 'e4', uci: 'e2e4' }, { kind: 'text', text: ' is ' }],
        why: [{ kind: 'text', text: 'Book.' }],
        better: [],
        time: [],
        deeper: [],
        arrows: [],
        buttons: [],
        retry_available: false,
      },
      opening: null,
      is_last_book: true,
    });

    const graded = await source.gradeBranchMove({
      game,
      ply: 1,
      uci: 'e2e4',
      san: 'e4',
      fenBefore: START_FEN,
      before: makeEval(START_FEN),
      after: makeEval(AFTER_E4, 'e7e5'),
    });
    const why = spansToPlain(graded.note!.why, 'book', DEFAULT_SETTINGS);
    expect(spansToPlain(graded.note!.headline, 'book', DEFAULT_SETTINGS)).toBe('e4 is book');
    expect(why).toContain('occupies the centre on e4');
    expect(why).not.toContain('last book move');
  });
});

describe('getReviewSeed, prioritiseAnalysis, and onAnalysisPartial', () => {
  const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
  const AFTER_E4 = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1';

  const makePly = (ply: number, san: string, uci: string, cls: PlyAnalysis['class']): PlyAnalysis => ({
    ply,
    color: ply % 2 === 1 ? 'w' : 'b',
    san,
    uci,
    phase: 'opening',
    score_before: { kind: 'cp', value: 20 },
    score_after: { kind: 'cp', value: 20 },
    ep_before: 0.52,
    ep_after: 0.52,
    ep_loss: 0,
    class: cls,
    overridden_band: null,
    turning_point: false,
    best_uci: uci,
    best_pv: [uci],
    ep_if_best: 0.52,
    think_ms: null,
    pressure: null,
    motifs: [],
    blunder_cause: null,
    sacrificed_material: 0,
    best_class: null,
    move_accuracy: 100,
  });

  it('invokes get_review_seed with language and optional owner_override, completes bare headlines, and preserves sources', async () => {
    const source = new TauriSource();
    const eval0: PositionEvaluation = {
      fen: START_FEN,
      depth: 12,
      lines: [{ uci: 'e2e4', score: { kind: 'cp', value: 25 }, pv: ['e2e4'], depth: 12, nodes: null }],
    };
    const eval1: PositionEvaluation = {
      fen: AFTER_E4,
      depth: 22,
      lines: [{ uci: 'e7e5', score: { kind: 'cp', value: 18 }, pv: ['e7e5'], depth: 22, nodes: null }],
    };
    const seedPayload = {
      openings: [null, { eco: 'B00', name: "King's Pawn Game", book_plies: 1 }],
      positions: { 0: eval0, 1: eval1 },
      sources: { 0: 'desktop', 1: 'lichess' },
      grades: {
        1: {
          analysis: makePly(1, 'e4', 'e2e4', 'book'),
          note: {
            ply: 1,
            class: 'book',
            headline: [{ kind: 'move', san: 'e4', uci: 'e2e4' }, { kind: 'text', text: ' is ' }],
            why: [{ kind: 'text', text: 'Still in main opening theory.' }],
            better: [],
            time: [],
            deeper: [],
            arrows: [],
            buttons: [],
            retry_available: false,
          },
          opening: { eco: 'B00', name: "King's Pawn Game", book_plies: 1 },
          is_last_book: true,
        },
        2: {
          analysis: makePly(2, 'Qh4', 'd8h4', 'mistake'),
          note: {
            ply: 2,
            class: 'mistake',
            headline: [{ kind: 'move', san: 'Qh4', uci: 'd8h4' }, { kind: 'text', text: ' is ' }],
            why: [{ kind: 'text', text: 'Develops too early.' }],
            better: [],
            time: [],
            deeper: [],
            arrows: [],
            buttons: [],
            retry_available: true,
          },
        },
        3: {
          analysis: makePly(3, 'Nc3', 'b1c3', 'good'),
          note: null,
        },
      },
      live_count: 1,
      total_positions: 4,
    };

    try {
      vi.mocked(invoke).mockResolvedValueOnce(seedPayload);
      const first = await source.getReviewSeed('g-seed');
      expect(invoke).toHaveBeenLastCalledWith('get_review_seed', { id: 'g-seed', language: 'en' });
      expect(first.sources).toEqual({ 0: 'desktop', 1: 'lichess' });
      expect(first.openings).toEqual(seedPayload.openings);
      expect(first.live_count).toBe(1);
      expect(first.total_positions).toBe(4);
      expect(spansToPlain(first.grades[1]!.note!.headline, 'book', DEFAULT_SETTINGS)).toBe('e4 is book');
      expect(spansToPlain(first.grades[2]!.note!.headline, 'mistake', DEFAULT_SETTINGS)).toBe('Qh4 is a mistake');
      expect(first.grades[3]!.note).toBeNull();

      setLanguage('de');
      vi.mocked(invoke).mockResolvedValueOnce(seedPayload);
      await source.getReviewSeed('g-seed', { ownerOverride: 'black' });
      expect(invoke).toHaveBeenLastCalledWith('get_review_seed', {
        id: 'g-seed',
        owner_override: 'black',
        language: 'de',
      });
    } finally {
      setLanguage('en');
    }
  });

  it('sends asked as 2nd param plus additive focus_ply on prioritiseAnalysis', async () => {
    const source = new TauriSource();
    vi.mocked(invoke).mockResolvedValue(true);

    expect(await source.prioritiseAnalysis('g1', true, 12)).toBe(true);
    expect(invoke).toHaveBeenLastCalledWith('prioritise_analysis', {
      id: 'g1',
      asked: true,
      focus_ply: 12,
    });

    await source.prioritiseAnalysis('g1', false, 0);
    expect(invoke).toHaveBeenLastCalledWith('prioritise_analysis', {
      id: 'g1',
      asked: false,
      focus_ply: 0,
    });

    await source.prioritiseAnalysis('g1');
    expect(invoke).toHaveBeenLastCalledWith('prioritise_analysis', {
      id: 'g1',
      asked: null,
      focus_ply: null,
    });
  });

  it('subscribes to analysis-partial and returns an unsubscribe function', async () => {
    const source = new TauriSource();
    const unlisten = vi.fn();
    let registered: ((event: { payload: { game_id: string; evaluated: number; total: number } }) => void) | undefined;
    vi.mocked(listen).mockImplementationOnce(async (_name, handler) => {
      registered = handler as typeof registered;
      return unlisten;
    });

    const received: unknown[] = [];
    const off = source.onAnalysisPartial((ev) => received.push(ev));
    expect(listen).toHaveBeenLastCalledWith('analysis-partial', expect.any(Function));

    await Promise.resolve();
    registered?.({ payload: { game_id: 'g1', evaluated: 4, total: 20 } });
    expect(received).toEqual([{ game_id: 'g1', evaluated: 4, total: 20 }]);

    off();
    expect(unlisten).toHaveBeenCalledTimes(1);

    // Unsubscribing before listen resolves still cleans up once resolved.
    const lateUnlisten = vi.fn();
    let resolveListen!: (fn: () => void) => void;
    vi.mocked(listen).mockImplementationOnce(
      () => new Promise<() => void>((resolve) => { resolveListen = resolve; }),
    );
    const earlyOff = source.onAnalysisPartial(() => {});
    earlyOff();
    resolveListen(lateUnlisten);
    await Promise.resolve();
    expect(lateUnlisten).toHaveBeenCalledTimes(1);
  });
});

it('reports links the shell could not hand over, and stops listening', async () => {
  const unlisten = vi.fn();
  vi.mocked(listen).mockResolvedValueOnce(unlisten);
  vi.mocked(invoke).mockRejectedValueOnce(new Error('inbox unavailable'));
  await expect(new TauriSource().onDeepLink(vi.fn())).rejects.toThrow('inbox unavailable');
  expect(unlisten).toHaveBeenCalledOnce();
});

describe('Library batch PGN export over Tauri', () => {
  const options = {
    include_grades: true,
    selected_classes: ['blunder'],
    include_evals: true,
    include_clocks: true,
    include_coach_notes: true,
  };

  it('asks for a path first and streams the export with progress and language', async () => {
    setLanguage('es');
    try {
      const report = vi.fn();
      vi.mocked(invoke).mockImplementation(async (command: string) => {
        if (command === 'pick_pgn_export_path') return 'C:/tmp/selected.pgn';
        if (command === 'export_library_pgn') return { exported: 2, plain: 1, failed: [], cancelled: false };
        return null;
      });
      const result = await new TauriSource().exportLibraryPgn(
        { ids: ['a', 'b'], options, filename: 'openply-selected-games.pgn' },
        report,
      );
      expect(result).toEqual({ exported: 2, plain: 1, failed: [], cancelled: false });
      expect(invoke).toHaveBeenNthCalledWith(1, 'pick_pgn_export_path', {
        default_name: 'openply-selected-games.pgn',
        title: 'Exportar partidas seleccionadas como PGN',
      });
      const [, args] = vi.mocked(invoke).mock.calls[1]!;
      expect(args).toEqual(expect.objectContaining({
        ids: ['a', 'b'],
        options,
        path: 'C:/tmp/selected.pgn',
        language: 'es',
        progress: expect.objectContaining({ onmessage: expect.any(Function) }),
      }));
      const channel = (args as { progress: { onmessage: (event: { done: number; total: number }) => void } }).progress;
      channel.onmessage({ done: 1, total: 2 });
      expect(report).toHaveBeenCalledWith(1, 2);
    } finally {
      setLanguage('en');
    }
  });

  it('writes nothing when the save dialog is cancelled', async () => {
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockResolvedValueOnce(null);
    const result = await new TauriSource().exportLibraryPgn(
      { ids: ['a'], options, filename: 'openply-selected-games.pgn' },
    );
    expect(result).toEqual({ exported: 0, plain: 0, failed: [], cancelled: true });
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it('cancels the running backend export when the signal aborts', async () => {
    vi.mocked(invoke).mockReset();
    let finish!: (value: unknown) => void;
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === 'pick_pgn_export_path') return Promise.resolve('C:/tmp/selected.pgn');
      if (command === 'export_library_pgn') return new Promise((resolve) => { finish = resolve; });
      return Promise.resolve();
    });
    const abort = new AbortController();
    const pending = new TauriSource().exportLibraryPgn(
      { ids: ['a'], options, filename: 'openply-selected-games.pgn' },
      undefined,
      abort.signal,
    );
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('export_library_pgn', expect.objectContaining({ id: 1 })));
    abort.abort();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('cancel_library_pgn_export', { id: 1 }));
    finish({ exported: 0, plain: 0, failed: [], cancelled: true });
    await expect(pending).resolves.toEqual({ exported: 0, plain: 0, failed: [], cancelled: true });
  });
});
