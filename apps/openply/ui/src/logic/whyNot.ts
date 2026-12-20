import type { CandidateExplanation, ThreatLine } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { Arrow, CoachNote, MoveClass, ReviewBundle, Score, Span } from '../data/types';
import { parseCandidateMove } from './decisionJournal';
import { scoreToEp } from './evalmath';
import { clampPly } from './nav';
import { expandThreatLine } from './threat';

/**
 * "Ask why not…" in Review: the user names any legal move in the position before the current
 * ply's move and gets the engine's deterministic verdict with its refutation. The game PGN is
 * never touched; the line is replayed on the board like the threat panel's lines.
 */
export interface WhyNotState {
  /** The ply whose move is questioned (1-based); the candidate replaces it. */
  ply: number;
  /** The position the candidate is played from (before ply `ply`). */
  fen: string;
  playedUci: string | null;
  playedSan: string | null;
  phase: 'pick' | 'loading' | 'ready' | 'error';
  candidateUci: string | null;
  candidateSan: string | null;
  error: string | null;
  report: CandidateExplanation | null;
  /** Replay of the candidate and its refutation: fens[0] = `fen`. */
  idx: number;
  fens: string[];
  ucis: string[];
  sans: string[];
}

/** The pick state for `ply` (the current ply, or the first move at the start position). */
export function startWhyNot(bundle: ReviewBundle, ply: number): WhyNotState | null {
  const target = ply >= 1 ? ply : 1;
  const pos = bundle.positions[target - 1];
  if (!pos) return null;
  const move = bundle.game.moves[target - 1];
  return {
    ply: target,
    fen: pos.fen_before,
    playedUci: move?.uci ?? bundle.analysis.plies[target - 1]?.uci ?? null,
    playedSan: move?.san ?? bundle.analysis.plies[target - 1]?.san ?? null,
    phase: 'pick',
    candidateUci: null,
    candidateSan: null,
    error: null,
    report: null,
    idx: 0,
    fens: [pos.fen_before],
    ucis: [],
    sans: [],
  };
}

/** Back to choosing a move, keeping the position. */
export function resetWhyNot(state: WhyNotState): WhyNotState {
  return {
    ...state,
    phase: 'pick',
    candidateUci: null,
    candidateSan: null,
    error: null,
    report: null,
    idx: 0,
    fens: [state.fen],
    ucis: [],
    sans: [],
  };
}

/** Accept a typed SAN/UCI or a board move; an illegal one stays in the pick phase with an error. */
export function chooseCandidate(state: WhyNotState, input: string): WhyNotState {
  const trimmed = input.trim();
  if (!trimmed) return { ...state, error: null };
  const parsed = parseCandidateMove(state.fen, trimmed);
  if (!parsed) {
    return { ...resetWhyNot(state), error: `“${trimmed}” is not a legal move in this position.` };
  }
  const after = playUci(state.fen, parsed.uci);
  return {
    ...state,
    phase: 'loading',
    candidateUci: parsed.uci,
    candidateSan: parsed.san,
    error: null,
    report: null,
    idx: after ? 1 : 0,
    fens: after ? [state.fen, after.chess.fen()] : [state.fen],
    ucis: after ? [parsed.uci] : [],
    sans: after ? [parsed.san] : [],
  };
}

/** Show the explanation: the board starts on the candidate itself. */
export function applyExplanation(state: WhyNotState, report: CandidateExplanation): WhyNotState {
  const line: ThreatLine = report.refutation ?? {
    fen_start: report.fen,
    ucis: [report.candidate.uci],
    sans: [report.candidate.san],
    score: report.candidate.score ?? { kind: 'cp', value: 0 },
    arrows: report.note.arrows,
  };
  const expanded = expandThreatLine(line);
  return {
    ...state,
    phase: 'ready',
    report,
    error: null,
    idx: expanded.ucis.length > 0 ? 1 : 0,
    fens: expanded.fens,
    ucis: expanded.ucis,
    sans: expanded.sans,
  };
}

export function failWhyNot(state: WhyNotState, error: string): WhyNotState {
  return { ...state, phase: 'error', error };
}

export function stepWhyNotState(state: WhyNotState, delta: number): WhyNotState {
  if (state.ucis.length === 0) return state;
  return { ...state, idx: clampPly(state.idx + delta, state.ucis.length) };
}

export function jumpWhyNotState(state: WhyNotState, idx: number): WhyNotState {
  if (state.ucis.length === 0) return state;
  return { ...state, idx: clampPly(idx, state.ucis.length) };
}

/** "Show refutation": step to the opponent's reply (or the end of a shorter line). */
export function showRefutation(state: WhyNotState): WhyNotState {
  return jumpWhyNotState(state, Math.min(2, state.ucis.length));
}

/** Arrows for the current replay step: the card's arrows on the candidate, none further on. */
export function whyNotArrows(state: WhyNotState): Arrow[] {
  if (state.phase === 'ready' && state.report && state.idx <= 1) return state.report.note.arrows;
  if (state.phase === 'pick' && state.playedUci && state.playedUci.length >= 4) {
    return [{ from: state.playedUci.slice(0, 2), to: state.playedUci.slice(2, 4), color: 'blue' }];
  }
  return [];
}

/** How a motif id reads in the card ("fork", "hanging piece"). Mirrors `review_tools::motif_phrase`. */
export const MOTIF_LABEL: Record<string, string> = {
  mate_threat: 'mate threat',
  back_rank_threat: 'back-rank weakness',
  promotion_threat: 'promotion threat',
  fork: 'fork',
  pin_absolute: 'pin to the king',
  pin_relative: 'pin',
  skewer: 'skewer',
  discovered_attack: 'discovered attack',
  hanging_piece: 'loose piece',
  trapped_piece: 'trapped piece',
  overloaded_defender: 'overloaded defender',
};

export function motifLabel(id: string): string {
  return MOTIF_LABEL[id] ?? id.replace(/_/g, ' ');
}

/* ------------------------------------------------- offline fallback (preview / no engine) */

// Mirrors openply_analysis::grade (rules openply-grading-15).
const EXCELLENT_MAX_EP = 0.03;
const GOOD_MAX_EP = 0.06;
const INACCURACY_MAX_EP = 0.1;
const MISTAKE_MAX_EP = 0.32;

// Classification curve (openply-analysis tuning.rs EpCurve::default, no rating known here). The bands
// are defined on it, not on the display curve that `scoreToEp` returns.
function classPoints(score: Score): number {
  const cp = score.kind === 'cp' ? score.value : score.value > 0 ? 7000 : -7000;
  const logistic = (scale: number) => 1 / (1 + Math.exp(-cp / scale));
  return 0.85 * logistic(110) + 0.15 * logistic(3300);
}

function lossBand(loss: number, isBest: boolean): MoveClass {
  if (isBest) return 'best';
  if (loss <= EXCELLENT_MAX_EP + 1e-9) return 'excellent';
  if (loss <= GOOD_MAX_EP + 1e-9) return 'good';
  if (loss <= INACCURACY_MAX_EP + 1e-9) return 'inaccuracy';
  if (loss <= MISTAKE_MAX_EP + 1e-9) return 'mistake';
  return 'blunder';
}

function scoreLabel(score: Score): string {
  if (score.kind === 'mate') return score.value >= 0 ? `M${score.value}` : `-M${-score.value}`;
  const pawns = score.value / 100;
  return score.value > 0 ? `+${pawns.toFixed(1)}` : pawns.toFixed(1);
}

const pct = (ep: number) => `${Math.round(Math.max(0, Math.min(1, ep)) * 100)}%`;

/**
 * A "Why not…?" card from the game's stored multi-PV lines only, for the browser preview or when
 * the local engine cannot run. Returns null when the candidate is not among those lines: OpenPly
 * does not guess a verdict it has not computed.
 */
export function fallbackCandidateExplanation(
  bundle: ReviewBundle,
  ply: number,
  candidateUci: string,
): CandidateExplanation | null {
  const pos = bundle.positions[ply - 1];
  if (!pos) return null;
  const candidate = playUci(pos.fen_before, candidateUci);
  if (!candidate) return null;
  const uci = `${candidate.move.from}${candidate.move.to}${candidate.move.promotion ?? ''}`;
  const line = pos.lines.find((l) => l.uci === uci);
  if (!line) return null;
  const best = pos.lines[0] ?? null;
  const playedMove = bundle.game.moves[ply - 1] ?? null;
  const playedAnalysis = bundle.analysis.plies[ply - 1] ?? null;
  const candEp = scoreToEp(line.score);
  const bestEp = best ? scoreToEp(best.score) : null;
  const loss = bestEp == null ? 0 : Math.max(0, bestEp - candEp);
  const isBest = best?.uci === uci;
  const classLoss = best ? Math.max(0, classPoints(best.score) - classPoints(line.score)) : 0;
  const cls = lossBand(classLoss, isBest);
  const playedUci = playedMove?.uci ?? playedAnalysis?.uci ?? null;
  const isPlayed = playedUci === uci;
  const playedEp = isPlayed ? candEp : playedAnalysis ? playedAnalysis.ep_after : null;
  const ucis = line.pv.slice(0, 9);
  const expanded = expandThreatLine({ fen_start: pos.fen_before, ucis, sans: line.pv_san.slice(0, 9), score: line.score, arrows: [] });
  const san = candidate.move.san;
  const candSpan: Span = { kind: 'move', san, uci };
  const arrows: Arrow[] = [{ from: uci.slice(0, 2), to: uci.slice(2, 4), color: 'orange' }];
  const reply = expanded.ucis[1];
  if (reply) arrows.push({ from: reply.slice(0, 2), to: reply.slice(2, 4), color: 'red' });
  if (best && !isBest) arrows.push({ from: best.uci.slice(0, 2), to: best.uci.slice(2, 4), color: 'green' });
  const costly = loss > GOOD_MAX_EP;
  const why: Span[] = costly && reply
    ? [{ kind: 'text', text: 'After ' }, candSpan, { kind: 'text', text: ', the reply ' }, { kind: 'move', san: expanded.sans[1] ?? reply, uci: reply }, { kind: 'text', text: ' is strong and the evaluation drops to ' }, { kind: 'eval', text: scoreLabel(line.score) }, { kind: 'text', text: '.' }]
    : isBest
      ? [candSpan, { kind: 'text', text: " is the engine's top choice here." }]
      : [candSpan, { kind: 'text', text: ' is a reasonable alternative that keeps the evaluation at ' }, { kind: 'eval', text: scoreLabel(line.score) }, { kind: 'text', text: '.' }];
  const bestSan = best ? (best.pv_san[0] ?? best.uci) : null;
  const better: Span[] = best && !isBest && loss > 0
    ? [{ kind: 'move', san: bestSan ?? best.uci, uci: best.uci }, { kind: 'text', text: " was the engine's choice, keeping " }, { kind: 'eval', text: scoreLabel(best.score) }, { kind: 'text', text: '.' }]
    : [];
  const deeper: Span[][] = [];
  if (bestEp != null && bestSan) {
    deeper.push([{ kind: 'text', text: `Expected points: ${pct(candEp)} after ${san} against ${pct(bestEp)} after ${bestSan} (${pct(loss)} lost).` }]);
  }
  if (isPlayed) deeper.push([{ kind: 'text', text: 'This is the move played in the game.' }]);
  deeper.push([{ kind: 'text', text: "Taken from the game's stored engine lines." }]);
  const note: CoachNote = {
    ply: 0,
    class: cls,
    headline: [candSpan, { kind: 'text', text: ' would be ' }],
    why,
    better,
    missed: [],
    time: [],
    deeper,
    arrows,
    buttons: expanded.ucis.length > 1
      ? [{ action: 'show_threat', label: costly ? 'Show refutation' : 'Show line', line: expanded.ucis, from_before: true, arrows }]
      : [],
    retry_available: false,
  };
  return {
    fen: pos.fen_before,
    fen_after: candidate.chess.fen(),
    candidate: { uci, san, score: line.score, ep: candEp },
    best: best ? { uci: best.uci, san: bestSan ?? best.uci, score: best.score, ep: bestEp } : null,
    played: playedUci ? { uci: playedUci, san: playedMove?.san ?? playedAnalysis?.san ?? playedUci, score: null, ep: playedEp } : null,
    is_best: isBest,
    is_played: isPlayed,
    ep_loss_vs_best: bestEp == null ? null : loss,
    ep_delta_vs_played: playedEp == null ? null : candEp - playedEp,
    class: cls,
    motifs_created: [],
    opponent_threats: [],
    refutation_motifs: [],
    refutation: expanded.ucis.length > 1
      ? { fen_start: pos.fen_before, ucis: expanded.ucis, sans: expanded.sans, score: line.score, arrows }
      : null,
    note,
    depth: pos.depth,
    source: 'cache',
  };
}
