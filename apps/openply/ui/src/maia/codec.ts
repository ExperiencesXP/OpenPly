/**
 * Pure TypeScript Maia-2 board encoder, canonical 1,880-move vocabulary, masked softmax decoder,
 * deterministic move sampler, and offline mock policy fixture.
 *
 * Matches `crates/openply-practice/src/maia.rs` and the Maia-2 ONNX specification bit-for-bit.
 */
import { Chess } from 'chess.js';
import type { HumanMovePrediction, HumanMoveProb, HumanPolicySource, PracticeMoveChoice } from '../data/appTypes';

export const MAIA_NUM_CHANNELS = 18;
export const MAIA_BOARD_SIZE = MAIA_NUM_CHANNELS * 64;
export const MAIA_NUM_MOVES = 1880;
export const MAIA_NUM_ELO_CATEGORIES = 11;
export const DEFAULT_MIN_P = 0.01;

const FILES = 'abcdefgh';
const PIECE_CHANNEL: Record<string, number> = { p: 0, n: 1, b: 2, r: 3, q: 4, k: 5 };

function squareName(sq: number): string {
  return `${FILES[sq % 8]}${Math.floor(sq / 8) + 1}`;
}

function buildVocab(): readonly string[] {
  const moves: string[] = [];
  for (let sq = 0; sq < 64; sq++) {
    const r = Math.floor(sq / 8);
    const f = sq % 8;
    const from = squareName(sq);
    for (let target = 63; target >= 0; target--) {
      if (target === sq) continue;
      const tr = Math.floor(target / 8);
      const tf = target % 8;
      const dr = Math.abs(tr - r);
      const df = Math.abs(tf - f);
      if (dr === 0 || df === 0 || dr === df) {
        moves.push(`${from}${squareName(target)}`);
      }
    }
    for (let target = 63; target >= 0; target--) {
      const tr = Math.floor(target / 8);
      const tf = target % 8;
      const dr = Math.abs(tr - r);
      const df = Math.abs(tf - f);
      if ((dr === 1 && df === 2) || (dr === 2 && df === 1)) {
        moves.push(`${from}${squareName(target)}`);
      }
    }
  }
  const promos = ['q', 'r', 'b', 'n'] as const;
  for (let f = 0; f < 8; f++) {
    const src = `${FILES[f]}7`;
    for (const df of [0, -1, 1]) {
      const tf = f + df;
      if (tf >= 0 && tf < 8) {
        const dst = `${FILES[tf]}8`;
        for (const p of promos) moves.push(`${src}${dst}${p}`);
      }
    }
  }
  return moves;
}

export const ALL_MOVES: readonly string[] = buildVocab();
export const MOVE_INDEX: ReadonlyMap<string, number> = new Map(ALL_MOVES.map((uci, idx) => [uci, idx]));

/** Map rating (800..2200+) into Maia-2's 11 Elo buckets (0..10). */
export function eloCategory(elo: number): number {
  if (!Number.isFinite(elo)) throw new RangeError(`Invalid Elo: ${elo}`);
  if (elo < 1100) return 0;
  if (elo >= 2000) return 10;
  return Math.floor((elo - 1100) / 100) + 1;
}

/** Mirror a UCI move vertically (`a2a4 <-> a7a5`), preserving any promotion suffix. */
export function mirrorUci(uci: string): string {
  if (uci.length < 4) return uci;
  const mirrorRank = (ch: string) => String(9 - Number(ch));
  return `${uci[0]}${mirrorRank(uci[1]!)}${uci[2]}${mirrorRank(uci[3]!)}${uci.slice(4)}`;
}

/** Strip castling flags whose king or rook is not on its original square. */
export function cleanCastlingFen(fen: string): string {
  const fields = fen.trim().split(/\s+/);
  const placement = fields[0] ?? '';
  const castling = fields[2];
  if (!castling || castling === '-' || !/^[KQkq]+$/.test(castling)) return fields.join(' ');
  const rows = placement.split('/');
  const at = (rank: number, file: number): string | null => {
    const row = rows[7 - rank];
    if (!row) return null;
    let f = 0;
    for (const ch of row) {
      if (ch >= '1' && ch <= '8') f += Number(ch);
      else {
        if (f === file) return ch;
        f += 1;
      }
      if (f > file) return null;
    }
    return null;
  };
  const keep = [...castling].filter((flag) => {
    const white = flag === flag.toUpperCase();
    const rank = white ? 0 : 7;
    const rookFile = flag.toLowerCase() === 'k' ? 7 : flag.toLowerCase() === 'q' ? 0 : -1;
    return rookFile >= 0 && at(rank, 4) === (white ? 'K' : 'k') && at(rank, rookFile) === (white ? 'R' : 'r');
  });
  fields[2] = keep.length ? keep.join('') : '-';
  return fields.join(' ');
}

function squareIndex(name: string): number {
  const file = name.charCodeAt(0) - 97;
  const rank = name.charCodeAt(1) - 49;
  if (name.length !== 2 || file < 0 || file > 7 || rank < 0 || rank > 7) {
    throw new Error(`Invalid square: ${name}`);
  }
  return rank * 8 + file;
}

export interface EncodedPosition {
  planes: Float32Array;
  mirrored: boolean;
}

/** Encode a FEN into Maia-2's `[18, 8, 8]` float32 input planes. */
export function encodePosition(fen: string): EncodedPosition {
  const fields = fen.trim().split(/\s+/);
  const [placement, turn, castling = '-', ep = '-'] = fields;
  if (!placement || (turn !== 'w' && turn !== 'b')) throw new Error(`Invalid FEN: ${fen}`);
  if (castling !== '-' && !/^[KQkq]+$/.test(castling)) throw new Error(`Invalid FEN castling: ${fen}`);
  const mirrored = turn === 'b';

  const board: (string | null)[] = new Array(64).fill(null);
  const rows = placement.split('/');
  if (rows.length !== 8) throw new Error(`Invalid FEN placement: ${fen}`);
  rows.forEach((row, i) => {
    const rank = 7 - i;
    let file = 0;
    for (const ch of row) {
      if (ch >= '1' && ch <= '8') file += Number(ch);
      else {
        if (!(ch.toLowerCase() in PIECE_CHANNEL) || file > 7) throw new Error(`Invalid FEN placement: ${fen}`);
        board[rank * 8 + file] = ch;
        file += 1;
      }
    }
    if (file !== 8) throw new Error(`Invalid FEN placement: ${fen}`);
  });

  const right = (flag: string): boolean => {
    if (!castling.includes(flag)) return false;
    const white = flag === flag.toUpperCase();
    const king = white ? 'K' : 'k';
    const rook = white ? 'R' : 'r';
    const back = white ? 0 : 56;
    const rookSq = back + (flag.toLowerCase() === 'k' ? 7 : 0);
    return board[back + 4] === king && board[rookSq] === rook;
  };
  const rights = mirrored
    ? [right('k'), right('q'), right('K'), right('Q')]
    : [right('K'), right('Q'), right('k'), right('q')];

  const planes = new Float32Array(MAIA_BOARD_SIZE);
  for (let sq = 0; sq < 64; sq++) {
    const piece = board[sq];
    if (!piece) continue;
    const isWhite = piece === piece.toUpperCase();
    const own = mirrored ? !isWhite : isWhite;
    const target = mirrored ? sq ^ 56 : sq;
    const channel = PIECE_CHANNEL[piece.toLowerCase()]! + (own ? 0 : 6);
    planes[channel * 64 + target] = 1;
  }
  planes.fill(1, 12 * 64, 13 * 64);
  rights.forEach((has, idx) => {
    if (has) planes.fill(1, (13 + idx) * 64, (14 + idx) * 64);
  });
  if (ep !== '-') {
    const sq = squareIndex(ep);
    planes[17 * 64 + (mirrored ? sq ^ 56 : sq)] = 1;
  }
  return { planes, mirrored };
}

/** Mask raw 1,880 Maia-2 logits to legal moves and compute normalized probabilities. */
export function decodeLegalMoves(
  logits: ArrayLike<number>,
  valueLogit: number | null,
  fen: string,
  targetElo: number,
  source: HumanPolicySource = 'maia_onnx',
): HumanMovePrediction {
  if (logits.length < MAIA_NUM_MOVES) {
    throw new Error(`Expected at least ${MAIA_NUM_MOVES} logits, got ${logits.length}`);
  }
  const chess = new Chess(cleanCastlingFen(fen));
  const mirrored = chess.turn() === 'b';
  const legal = chess.moves({ verbose: true });
  if (legal.length === 0) throw new Error('No legal moves in position');

  const scored = legal.map((mv) => {
    const uci = `${mv.from}${mv.to}${mv.promotion ?? ''}`;
    const lookup = mirrored ? mirrorUci(uci) : uci;
    const idx = MOVE_INDEX.get(lookup);
    const raw = idx != null ? Number(logits[idx]) : Number.NaN;
    const logit = Number.isFinite(raw) ? raw : -20;
    return { uci, san: mv.san, logit };
  });

  const maxLogit = Math.max(...scored.map((s) => s.logit));
  const exps = scored.map((s) => Math.exp(s.logit - maxLogit));
  const total = exps.reduce((sum, v) => sum + v, 0);
  const moves: HumanMoveProb[] = scored
    .map((s, i) => ({
      uci: s.uci,
      san: s.san,
      probability: total > 0 ? exps[i]! / total : 1 / scored.length,
    }))
    .sort((a, b) => (b.probability - a.probability) || a.uci.localeCompare(b.uci));

  let winProbability: number | null = null;
  if (valueLogit != null && Number.isFinite(valueLogit)) {
    const stm = Math.max(0, Math.min(1, valueLogit / 2 + 0.5));
    winProbability = mirrored ? 1 - stm : stm;
  }

  return {
    fen,
    target_elo: Math.round(targetElo),
    moves,
    win_probability: winProbability,
    source,
  };
}

function fenHash64(fen: string): bigint {
  let hash = 0xcbf29ce484222325n;
  const prime = 0x00000100000001b3n;
  const mask = 0xffffffffffffffffn;
  for (let i = 0; i < fen.length; i++) {
    hash = ((hash ^ BigInt(fen.charCodeAt(i) & 0xff)) * prime) & mask;
  }
  return hash;
}

function splitmix64(value: bigint): bigint {
  const mask = 0xffffffffffffffffn;
  let z = (value + 0x9e3779b97f4a7c15n) & mask;
  z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & mask;
  z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & mask;
  return (z ^ (z >> 31n)) & mask;
}

/** Deterministically sample one move from a human move prediction using `seed`. */
export function sampleHumanMove(
  prediction: HumanMovePrediction,
  seed: number,
  minP = DEFAULT_MIN_P,
): PracticeMoveChoice | null {
  if (prediction.moves.length === 0) return null;
  const filtered = prediction.moves.filter((m) => m.probability >= minP);
  const pool = filtered.length > 0 ? filtered : prediction.moves;
  const total = pool.reduce((sum, m) => sum + m.probability, 0);
  const probabilities = total > 0 ? pool.map((m) => m.probability / total) : pool.map(() => 1 / pool.length);

  const random = splitmix64(BigInt(Math.max(0, Math.trunc(seed))) ^ fenHash64(prediction.fen));
  const sample = Number(random >> 11n) / 9007199254740992; // 2^53
  let cumulative = 0;
  let selected = pool.length - 1;
  for (let i = 0; i < probabilities.length; i++) {
    cumulative += probabilities[i]!;
    if (sample < cumulative) {
      selected = i;
      break;
    }
  }
  return {
    uci: pool[selected]!.uci,
    probabilities,
  };
}

export interface PolicyEvaluator {
  evaluate(encoded: EncodedPosition, eloSelf: number, eloOppo: number): { logits: Float32Array; value: number | null };
  source: HumanPolicySource;
}

/**
 * Tiny deterministic Elo-conditioned mock policy for offline tests (mirrors `MockMaiaPolicy` in
 * `crates/openply-practice/src/maia.rs`).
 */
export function createMockMaiaPolicy(overrides: Record<string, number> = {}): PolicyEvaluator {
  return {
    source: 'mock_policy',
    evaluate(_encoded, eloSelf) {
      const skill = Math.max(0, Math.min(10, eloSelf)) / 10;
      const logits = new Float32Array(MAIA_NUM_MOVES);
      for (let idx = 0; idx < ALL_MOVES.length; idx++) {
        const uci = ALL_MOVES[idx]!;
        if (uci in overrides) {
          logits[idx] = overrides[uci]!;
          continue;
        }
        const f = uci.charCodeAt(2) - 97 - 3.5;
        const r = uci.charCodeAt(3) - 49 - 3.5;
        const center = Math.max(0, 5 - Math.hypot(f, r)) / 5;
        const castleBonus = uci === 'e1g1' || uci === 'e1c1' ? 0.8 * skill : 0;
        const promoBonus = uci.endsWith('q') ? 1.5 + 1.5 * skill : 0;
        logits[idx] = center * (0.6 + 2.4 * skill) + castleBonus + promoBonus;
      }
      return { logits, value: 0 };
    },
  };
}
