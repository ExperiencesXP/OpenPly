import { formatPercentValue, t as tr } from '../i18n';
import type { CandidateExplanation, ThreatLine } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { Arrow, CoachNote, ReviewBundle, Score, Span } from '../data/types';
import { parseCandidateMove } from './decisionJournal';
import { scoreToEp } from './evalmath';
import { classPoints, lossBand, tiesForBest } from './grading';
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
    return { ...resetWhyNot(state), error: tr('boardView.whyNot.isNotALegalMoveIn', { value: trimmed }) };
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
  get mate_threat() { return tr('boardView.whyNot.mateThreat'); },
  get back_rank_threat() { return tr('boardView.whyNot.backRankWeakness'); },
  get promotion_threat() { return tr('boardView.whyNot.promotionThreat'); },
  get fork() { return tr('boardView.whyNot.fork'); },
  get pin_absolute() { return tr('boardView.whyNot.pinToTheKing'); },
  get pin_relative() { return tr('boardView.whyNot.pin'); },
  get skewer() { return tr('boardView.whyNot.skewer'); },
  get discovered_attack() { return tr('boardView.whyNot.discoveredAttack'); },
  get hanging_piece() { return tr('boardView.whyNot.loosePiece'); },
  get trapped_piece() { return tr('boardView.whyNot.trappedPiece'); },
  get overloaded_defender() { return tr('boardView.whyNot.overloadedDefender'); },
  get double_check() { return tr('boardView.whyNot.doubleCheck'); },
  get discovered_check() { return tr('boardView.whyNot.discoveredCheck'); },
  get removed_defender() { return tr('boardView.whyNot.removedDefender'); },
  get deflection() { return tr('boardView.whyNot.deflection'); },
  get decoy() { return tr('boardView.whyNot.decoy'); },
  get interference() { return tr('boardView.whyNot.interference'); },
  get intermezzo() { return tr('boardView.whyNot.intermezzo'); },
  get desperado() { return tr('boardView.whyNot.desperado'); },
  get x_ray() { return tr('boardView.whyNot.xRay'); },
  get battery() { return tr('boardView.whyNot.battery'); },
  get zugzwang() { return tr('boardView.whyNot.zugzwang'); },
};

export function motifLabel(id: string): string {
  return MOTIF_LABEL[id] ?? id.replace(/_/g, ' ');
}

/* ------------------------------------------------- offline fallback (preview / no engine) */

function scoreLabel(score: Score): string {
  if (score.kind === 'mate') return score.value >= 0 ? `M${score.value}` : `-M${-score.value}`;
  const pawns = score.value / 100;
  return score.value > 0 ? `+${pawns.toFixed(1)}` : pawns.toFixed(1);
}

const pct = (ep: number) => formatPercentValue(Math.round(Math.max(0, Math.min(1, ep)) * 100));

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
  const grading = bundle.analysis.grading;
  const rating = candidate.move.color === 'w' ? grading.white_rating : grading.black_rating;
  const classBefore = classPoints((best ?? line).score, rating);
  const classLoss = Math.max(0, classBefore - classPoints(line.score, rating));
  const cls = isBest || (best && tiesForBest(best.score, line.score, true)) ? 'best' : lossBand(classLoss);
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
  const costly = cls === 'inaccuracy' || cls === 'mistake' || cls === 'blunder';
  const why: Span[] = costly && reply
    ? [{ kind: 'text', text: `${tr('boardView.whyNot.after')} ` }, candSpan, { kind: 'text', text: `${tr('boardView.whyNot.theReply')} ` }, { kind: 'move', san: expanded.sans[1] ?? reply, uci: reply }, { kind: 'text', text: ` ${tr('boardView.whyNot.isStrongAndTheEvaluationDrops')} ` }, { kind: 'eval', text: scoreLabel(line.score) }, { kind: 'text', text: '.' }]
    : isBest
      ? [candSpan, { kind: 'text', text: ` ${tr('boardView.whyNot.isTheEngineSTopChoice')}` }]
      : [candSpan, { kind: 'text', text: ` ${tr('boardView.whyNot.isAReasonableAlternativeThatKeeps')} ` }, { kind: 'eval', text: scoreLabel(line.score) }, { kind: 'text', text: '.' }];
  const bestSan = best ? (best.pv_san[0] ?? best.uci) : null;
  const better: Span[] = best && !isBest && loss > 0
    ? [{ kind: 'move', san: bestSan ?? best.uci, uci: best.uci }, { kind: 'text', text: ` ${tr('boardView.whyNot.wasTheEngineSChoiceKeeping')} ` }, { kind: 'eval', text: scoreLabel(best.score) }, { kind: 'text', text: '.' }]
    : [];
  const deeper: Span[][] = [];
  if (bestEp != null && bestSan) {
    deeper.push([{ kind: 'text', text: tr('boardView.whyNot.expectedPointsAfterAgainstAfterLost', { value: pct(candEp), value2: san, value3: pct(bestEp), value4: bestSan, value5: pct(loss) }) }]);
  }
  if (isPlayed) deeper.push([{ kind: 'text', text: tr('boardView.whyNot.thisIsTheMovePlayedIn') }]);
  deeper.push([{ kind: 'text', text: tr('boardView.whyNot.takenFromTheGameSStored') }]);
  const note: CoachNote = {
    ply: 0,
    class: cls,
    headline: [candSpan, { kind: 'text', text: ` ${tr('boardView.whyNot.wouldBe')} ` }],
    why,
    better,
    missed: [],
    time: [],
    deeper,
    arrows,
    buttons: expanded.ucis.length > 1
      ? [{ action: 'show_threat', label: costly ? tr('boardView.whyNot.showRefutation') : tr('boardView.whyNot.showLine'), line: expanded.ucis, from_before: true, arrows }]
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
