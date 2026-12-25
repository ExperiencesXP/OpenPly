import { describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { TauriSource, SAVED_TOKEN, settingsForShell, settingsFromShell } from './tauriSource';
import { DEFAULT_SETTINGS, type ReviewSettings } from './types';

describe('saved tokens between the shell and the page', () => {
  it('turns presence flags into a placeholder the settings screens read as "set"', () => {
    const fromShell = settingsFromShell({
      ...DEFAULT_SETTINGS,
      update_github_token: null,
      lichess_explorer_token: null,
      has_update_github_token: true,
      has_lichess_explorer_token: false,
    });
    expect(fromShell.update_github_token).toBe(SAVED_TOKEN);
    expect(fromShell.update_github_token?.trim()).toBeTruthy();
    expect(fromShell.lichess_explorer_token).toBeNull();
    expect('has_update_github_token' in fromShell).toBe(false);
  });

  it('never sends the placeholder back, so the shell keeps the stored token', () => {
    const page: ReviewSettings = {
      ...DEFAULT_SETTINGS,
      update_github_token: SAVED_TOKEN,
      lichess_explorer_token: 'lip_new',
    };
    const wire = settingsForShell(page);
    expect(wire.update_github_token).toBeNull();
    expect(wire.lichess_explorer_token).toBe('lip_new');
  });

  it('passes an explicit clear through unchanged', () => {
    const wire = settingsForShell({ ...DEFAULT_SETTINGS, update_github_token: '' });
    expect(wire.update_github_token).toBe('');
  });
});

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), Channel: class { onmessage: unknown = null; } }));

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
  vi.mocked(invoke).mockResolvedValueOnce({ model: 'm', elapsed_ms: 5, on_this_computer: true });
  await new TauriSource().coachTestConnection({ provider: 'ollama', url: 'http://localhost:1' });
  expect(invoke).toHaveBeenLastCalledWith('coach_ai_test_connection', {
    request: { provider: 'ollama', url: 'http://localhost:1', api_key: null, model: null },
  });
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
