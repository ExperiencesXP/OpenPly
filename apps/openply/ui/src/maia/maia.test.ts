import { describe, expect, it, vi } from 'vitest';
import type { AppSource } from '../data/appTypes';
import { MAIA_CATALOG, DEFAULT_MAIA_MODEL_ID, findMaiaModel } from './catalog';
import {
  ALL_MOVES,
  MAIA_BOARD_SIZE,
  MAIA_NUM_MOVES,
  MOVE_INDEX,
  cleanCastlingFen,
  createMockMaiaPolicy,
  decodeLegalMoves,
  eloCategory,
  encodePosition,
  mirrorUci,
  sampleHumanMove,
} from './codec';
import { MaiaClient } from './client';
import { BrowserMaiaStore, TauriMaiaStore } from './store';

const START = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
const AFTER_E4 = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';

describe('Maia-2 codec and vocabulary', () => {
  it('builds the exact 1,880-move canonical Maia-2 vocabulary', () => {
    expect(ALL_MOVES.length).toBe(MAIA_NUM_MOVES);
    expect(ALL_MOVES[0]).toBe('a1h8');
    expect(ALL_MOVES[1]).toBe('a1a8');
    expect(ALL_MOVES[20]).toBe('a1b1');
    expect(ALL_MOVES[21]).toBe('a1b3');
    expect(ALL_MOVES[22]).toBe('a1c2');
    expect(ALL_MOVES[ALL_MOVES.length - 1]).toBe('h7g8n');
    expect(MOVE_INDEX.size).toBe(MAIA_NUM_MOVES);
    expect(MOVE_INDEX.has('e2e4')).toBe(true);
    expect(MOVE_INDEX.has('e1g1')).toBe(true);
    expect(MOVE_INDEX.has('a7a8q')).toBe(true);
  });

  it('maps 800-2200 Elo ratings into the 11 Maia-2 buckets', () => {
    expect(eloCategory(800)).toBe(0);
    expect(eloCategory(1099)).toBe(0);
    expect(eloCategory(1100)).toBe(1);
    expect(eloCategory(1500)).toBe(5);
    expect(eloCategory(1999)).toBe(9);
    expect(eloCategory(2000)).toBe(10);
    expect(eloCategory(2200)).toBe(10);
  });

  it('encodes White and mirrored Black positions with cleaned castling and en passant', () => {
    const white = encodePosition(START);
    expect(white.planes.length).toBe(MAIA_BOARD_SIZE);
    expect(white.mirrored).toBe(false);
    expect(white.planes[12]).toBe(1); // White pawn on e2

    const black = encodePosition(AFTER_E4);
    expect(black.mirrored).toBe(true);
    expect(black.planes[12]).toBe(1); // Black e7 mirrored to e2 in own-pawn plane
    expect(black.planes[6 * 64 + 36]).toBe(1); // White e4 mirrored to e5 in opp-pawn plane

    expect(mirrorUci('e7e5')).toBe('e2e4');
    expect(mirrorUci('a2a1q')).toBe('a7a8q');
    expect(cleanCastlingFen('4k3/8/8/8/8/8/8/4K3 w KQkq - 0 1')).toBe('4k3/8/8/8/8/8/8/4K3 w - - 0 1');
  });

  it('decodes masked legal moves with deterministic sampling and Elo sensitivity', () => {
    const policy = createMockMaiaPolicy({ e2e4: 6 });
    const encW = encodePosition(START);
    const outW = policy.evaluate(encW, eloCategory(1500), eloCategory(1500));
    const predW = decodeLegalMoves(outW.logits, outW.value, START, 1500, 'mock_policy');
    expect(predW.moves.length).toBe(20);
    expect(predW.moves[0]!.uci).toBe('e2e4');
    expect(predW.moves[0]!.san).toBe('e4');
    const sum = predW.moves.reduce((acc, m) => acc + m.probability, 0);
    expect(sum).toBeCloseTo(1, 9);

    const encB = encodePosition(AFTER_E4);
    const outB = policy.evaluate(encB, eloCategory(1500), eloCategory(1500));
    const predB = decodeLegalMoves(outB.logits, outB.value, AFTER_E4, 1500, 'mock_policy');
    expect(predB.moves[0]!.uci).toBe('e7e5');

    const s1 = sampleHumanMove(predB, 99);
    const s2 = sampleHumanMove(predB, 99);
    expect(s1).toEqual(s2);
    expect(s1?.uci).toBe('e7e5');

    const plainPolicy = createMockMaiaPolicy();
    const low = decodeLegalMoves(plainPolicy.evaluate(encW, 0, 0).logits, 0, START, 800, 'mock_policy');
    const high = decodeLegalMoves(plainPolicy.evaluate(encW, 10, 10).logits, 0, START, 2200, 'mock_policy');
    expect(high.moves[0]!.probability).toBeGreaterThan(low.moves[0]!.probability);
  });
});

describe('Maia catalog, store, and client fallback', () => {
  it('pins SHA-256 and Hugging Face URL for every catalog file', () => {
    expect(MAIA_CATALOG.models.length).toBeGreaterThan(0);
    const def = findMaiaModel(DEFAULT_MAIA_MODEL_ID);
    expect(def).toBeDefined();
    for (const model of MAIA_CATALOG.models) {
      for (const f of model.files) {
        expect(f.sha256).toMatch(/^[0-9a-f]{64}$/);
        expect(f.size).toBeGreaterThan(0);
        expect(f.url.startsWith('https://huggingface.co/')).toBe(true);
      }
    }
  });

  it('wires TauriMaiaStore commands with exact snake_case names', async () => {
    const invoke = vi.fn(async (cmd: string) => {
      if (cmd === 'maia_models_status') return { installed: [], present_files: [], download: { model_id: null, phase: 'idle', downloaded_bytes: 0, total_bytes: 0, file: null, error: null }, disk_bytes: 0, folder: '/maia' };
      if (cmd === 'cancel_maia_download') return false;
      if (cmd === 'delete_maia_model') return 42;
      return { installed: [DEFAULT_MAIA_MODEL_ID], present_files: [], download: { model_id: DEFAULT_MAIA_MODEL_ID, phase: 'complete', downloaded_bytes: 1, total_bytes: 1, file: null, error: null }, disk_bytes: 1, folder: '/maia' };
    });
    const store = new TauriMaiaStore(invoke as never, 'openply-maia://localhost/');
    await store.status();
    await store.download(DEFAULT_MAIA_MODEL_ID);
    await store.cancel();
    await store.delete(DEFAULT_MAIA_MODEL_ID);
    expect(invoke).toHaveBeenCalledWith('maia_models_status');
    expect(invoke).toHaveBeenCalledWith('download_maia_model', { id: DEFAULT_MAIA_MODEL_ID });
    expect(invoke).toHaveBeenCalledWith('cancel_maia_download');
    expect(invoke).toHaveBeenCalledWith('delete_maia_model', { id: DEFAULT_MAIA_MODEL_ID });
  });

  it('MaiaClient uses mock policy offline and falls back to AppSource when uninstalled', async () => {
    const withPolicy = new MaiaClient({ store: null, policy: createMockMaiaPolicy({ d2d4: 7 }) });
    const pred = await withPolicy.predictHumanMoves(START, 1600);
    expect(pred.source).toBe('mock_policy');
    expect(pred.moves[0]!.uci).toBe('d2d4');

    const fallbackSource = {
      practicePredictHumanMoves: vi.fn(async (fen: string, targetElo: number) => ({
        fen,
        target_elo: targetElo,
        moves: [{ uci: 'e2e4', san: 'e4', probability: 1 }],
        win_probability: null,
        source: 'engine_fallback' as const,
      })),
      practiceChooseMove: vi.fn(async () => ({ uci: 'e2e4', probabilities: [1] })),
    } as unknown as AppSource;

    const noWeights = new MaiaClient({ store: new BrowserMaiaStore(), policy: null });
    const fallbackPred = await noWeights.predictHumanMoves(START, 1200, { fallbackSource });
    expect(fallbackPred.source).toBe('engine_fallback');
    expect(fallbackSource.practicePredictHumanMoves).toHaveBeenCalledWith(START, 1200);

    const chosen = await noWeights.chooseMove(START, 1200, 7, { fallbackSource });
    expect(chosen.source).toBe('engine_fallback');
    expect(chosen.uci).toBe('e2e4');
  });
});
