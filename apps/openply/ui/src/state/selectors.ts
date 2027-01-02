import { t as tr } from '../i18n';
import { navTargets } from '../logic/nav';
import { buildGuide, type GuideView } from '../logic/guide';
import { trickyMove, type TrickyMove } from '../logic/risky';
import { Chess } from 'chess.js';
import { accuracyReports } from '../data/derive';
import { accuracyReportFor } from '../logic/accuracy';
import { legalDests, playUci } from '../data/chessutil';
import {
  retryEligible,
  DEFAULT_PAUSE_TYPES,
  type AccuracyReport,
  type CoachNote,
  type Color,
  type EvaluationSource,
  type PlyAnalysis,
  type PlyPosition,
  type PositionEvaluation,
  type Score,
} from '../data/types';
import { positionEvaluationAt, terminalScore } from '../logic/branch';
import { clocksAtPly } from '../logic/clock';
import { toWhitePov } from '../logic/evalmath';
import { activeCandidate } from '../logic/compare';
import { isSpoilerHidden as isSpoilerModeHidden } from '../logic/spoilerFree';
import { isJournalBlind } from '../logic/decisionJournal';
import { hasEngineAnalysis, ungradedPlies } from '../logic/unanalysed';
import type { AppState } from './store';

export { isJournalBlind };

/** True whenever engine evaluations, grades, and best-move arrows must stay hidden (spoiler-free OR pre-reveal decision journal). */
export function isSpoilerHidden(state: Pick<AppState, 'spoilerFree' | 'decisionJournal'>): boolean {
  return isSpoilerModeHidden(state) || isJournalBlind(state);
}

/** Current FEN displayed on the active board across all review modes. */
export function activeFen(s: AppState): string {
  if (!s.bundle) return START_FEN;
  if (s.playout) {
    if (s.playout.comparison && s.playout.inspect) {
      const row = s.playout.comparison.rows[s.playout.inspect.offset];
      const cell = s.playout.inspect.side === 'original' ? row?.original : row?.practice;
      if (cell) return cell.fen;
    }
    return s.playout.fen;
  }
  if (s.compare) {
    const cand = activeCandidate(s.compare);
    return cand.fens[Math.min(cand.idx, cand.fens.length - 1)] ?? s.compare.rootFen;
  }
  if (s.threat && s.threat.fens.length > 0) {
    return s.threat.fens[Math.min(s.threat.idx, s.threat.fens.length - 1)] ?? fenAtPly(s, s.ply);
  }
  if (s.whyNot) return s.whyNot.fens[Math.min(s.whyNot.idx, s.whyNot.fens.length - 1)] ?? s.whyNot.fen;
  if (s.explore) return s.explore.fen;
  if (s.variation) return s.variation.fens[Math.min(s.variation.idx, s.variation.fens.length - 1)] ?? fenAtPly(s, s.ply);
  return fenAtPly(s, s.ply);
}

export const START_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

export function totalPlies(s: AppState): number {
  return s.bundle?.analysis.plies.length || s.bundle?.game.moves.length || 0;
}

export function isHiddenCloud(s: AppState, src?: EvaluationSource | null): boolean {
  if (src === 'cdb') return !s.settings.cloud_cdb_evals;
  return (src == null || src === 'lichess') && !s.settings.cloud_evals;
}

export function previewSourceLabel(src?: EvaluationSource | null): string {
  if (src === 'cdb') return tr('selector.chessDb');
  if (src === 'desktop' || src === 'wasm') return tr('selector.localEngine');
  return tr('selector.lichessCloud');
}

export function isCloudOnlySource(src?: EvaluationSource | null): boolean {
  return src === 'lichess' || src === 'cdb';
}

/** Graded plies, or SAN/clock-only placeholders before the first pass lands. */
export function displayPlies(s: AppState): PlyAnalysis[] {
  const bundle = s.bundle;
  if (!bundle) return [];
  if (hasEngineAnalysis(bundle)) return bundle.analysis.plies;
  const plies = ungradedPlies(bundle.game);
  return plies.map((p) => cloudGradeAt(s, p.ply)?.analysis ?? p);
}

/**
 * Whether move `ply` has a grade to show: every move once the engine has analysed the game,
 * before that the opening/seeded moves graded from local cache, live Pass 0, or Lichess cloud.
 */
export function isGraded(s: AppState, ply: number): boolean {
  return !!s.bundle && (hasEngineAnalysis(s.bundle) || !!cloudGradeAt(s, ply));
}

/** The pre-completion grade of move `ply`, only while the game has no full engine analysis. */
export function cloudGradeAt(s: AppState, ply: number) {
  if (!s.bundle || hasEngineAnalysis(s.bundle)) return null;
  const g = s.cloudGrades[ply];
  if (!g) return null;
  if (isHiddenCloud(s, g.source)) return null;
  return g;
}

/** A key that changes whenever the visible pre-completion grades do (for render caches). */
export function cloudGradesRev(s: AppState): string {
  if (!s.bundle || hasEngineAnalysis(s.bundle)) return '';
  return Object.keys(s.cloudGrades)
    .flatMap((key) => {
      const ply = Number(key);
      const g = cloudGradeAt(s, ply);
      return g ? [`${ply}${g.source ?? ''}${g.analysis.class[0]}${g.confirmed ? '+' : ''}`] : [];
    })
    .join(',');
}

export function plyAnalysis(s: AppState, ply = s.ply): PlyAnalysis | null {
  return ply >= 1 ? (s.bundle?.analysis.plies[ply - 1] ?? null) : null;
}

export function plyPosition(s: AppState, ply = s.ply): PlyPosition | null {
  return ply >= 1 ? (s.bundle?.positions[ply - 1] ?? null) : null;
}

function sanLine(fen: string, pv: string[]): string[] {
  let chess: Chess;
  try {
    chess = new Chess(fen);
  } catch {
    return [];
  }
  const sans: string[] = [];
  for (const uci of pv) {
    const played = playUci(chess.fen(), uci);
    if (!played) break;
    sans.push(played.move.san);
    chess = played.chess;
  }
  return sans;
}

export function cloudPlyPosition(s: AppState, ply = s.ply): PlyPosition | null {
  if (!s.bundle || ply < 1 || hasEngineAnalysis(s.bundle)) return null;
  const src = s.cloudPreviewSources?.[ply - 1] ?? s.cloudGrades[ply]?.source ?? null;
  if (isHiddenCloud(s, src)) return null;
  const ev = s.cloudPreview[ply - 1];
  if (!ev || ev.lines.length === 0) return null;
  const base = plyPosition(s, ply);
  const move = s.bundle.game.moves[ply - 1];
  const fen_before = base?.fen_before ?? ev.fen;
  const fen_after = base?.fen_after ?? move?.fen_after ?? '';
  let legal_moves = base?.legal_moves ?? 0;
  if (!base) {
    try {
      legal_moves = new Chess(fen_before).moves().length;
    } catch {
      legal_moves = 0;
    }
  }
  return {
    ply: base?.ply ?? ply,
    fen_before,
    fen_after,
    lines: ev.lines.map((line) => ({
      uci: line.uci,
      score: line.score,
      pv: line.pv,
      pv_san: sanLine(fen_before, line.pv),
    })),
    depth: ev.depth,
    source: src ?? 'lichess',
    legal_moves,
    sacrifice: base?.sacrifice ?? false,
  };
}

export function effectivePlyAnalysis(s: AppState, ply = s.ply): PlyAnalysis | null {
  return plyAnalysis(s, ply) ?? cloudGradeAt(s, ply)?.analysis ?? null;
}

export function effectivePlyPosition(s: AppState, ply = s.ply): PlyPosition | null {
  if (!s.bundle || ply < 1) return null;
  const local = plyPosition(s, ply);
  if (hasEngineAnalysis(s.bundle)) return local;
  return cloudPlyPosition(s, ply) ?? local;
}

export function effectivePlyNote(s: AppState, ply = s.ply): CoachNote | null {
  return plyNote(s, ply) ?? cloudGradeAt(s, ply)?.note ?? null;
}

/** Suggestions come from the position after the opponent's move. */
export function repertoireReplies(s: AppState) {
  const position = plyPosition(s);
  if (!position) return [];
  const best = plyPosition(s, s.ply + 1)?.lines[0]?.uci ?? plyAnalysis(s, s.ply + 1)?.best_uci;
  const played = s.bundle?.game.moves[s.ply]?.uci;
  return [...new Set([best, played])].flatMap(uci => {
    if (!uci) return [];
    const reply = playUci(position.fen_after, uci);
    return reply ? [{ uci, san: reply.move.san, best: uci === best }] : [];
  });
}

/** Key of one move in the "Train this position" results. */
export function trainingKey(gameId: string, ply: number): string {
  return `${gameId}:${ply}`;
}

export function reviewTargets(s: AppState, filter = s.filter): number[] {
  if (!s.bundle || isSpoilerHidden(s)) return [];
  if (!filter && s.guide) return guideTargets(s, s.guide.side);
  return navTargets(s.bundle.analysis, filter, s.settings.highlight_key_moves_for, s.bundle.game.user_color,
    s.settings.pause_on_move_types, s.bundle.positions);
}

/** The selected stop types on one side (null: both), whatever side the settings highlight. */
export function guideTargets(s: AppState, side: Color | null): number[] {
  if (!s.bundle || isSpoilerHidden(s)) return [];
  return navTargets(s.bundle.analysis, null, side ? 'me' : 'both', side, s.settings.pause_on_move_types, s.bundle.positions);
}

/** The key-moments guide for the open game; null while it is closed or grades must stay hidden. */
export function guideView(s: AppState): GuideView | null {
  if (!s.bundle || !s.guide || s.screen !== 'review' || isSpoilerHidden(s)) return null;
  return buildGuide({
    bundle: s.bundle,
    guide: s.guide,
    targets: guideTargets(s, s.guide.side),
    types: s.settings.pause_on_move_types ?? DEFAULT_PAUSE_TYPES,
    examined: s.reviewProgress?.gameId === s.gameId ? s.reviewProgress.examinedPlies : [],
    gradeChanges: s.gradeChanges,
    liveStatus: s.analysis?.status ?? null,
    ply: s.ply,
  });
}

export function trickyAt(s: AppState, p: PlyAnalysis): TrickyMove | null {
  if (!s.settings.risky_layer || isSpoilerHidden(s)) return null;
  return trickyMove(p, plyPosition(s, p.ply + 1), s.bundle?.analysis.plies[p.ply] ?? null);
}

export function plyNote(s: AppState, ply = s.ply): CoachNote | null {
  return ply >= 1 ? (s.bundle?.coach[ply - 1] ?? null) : null;
}

export function userColor(s: AppState): Color {
  return s.bundle?.game.user_color ?? 'w';
}

/** Board orientation: the user's side at the bottom unless flipped. */
export function orientation(s: AppState): Color {
  const base = userColor(s);
  return s.flipped ? (base === 'w' ? 'b' : 'w') : base;
}

/** FEN of the position after `ply` plies. */
export function fenAtPly(s: AppState, ply: number): string {
  if (!s.bundle) return START_FEN;
  if (ply <= 0) return s.bundle.game.initial_fen || START_FEN;
  return s.bundle.positions[ply - 1]?.fen_after ?? START_FEN;
}

function whiteScore(evaluation: PositionEvaluation | null | undefined): Score | null {
  const line = evaluation?.lines[0];
  return evaluation && line ? toWhitePov(line.score, turnOf(evaluation.fen)) : null;
}

export function previewAt(s: AppState, ply: number) {
  const local = s.positionPreviews[ply];
  if (local?.lines.length) return { evaluation: local, label: tr('selector.localEngine') };
  const src = s.cloudPreviewSources?.[ply] ?? null;
  if (isHiddenCloud(s, src)) return null;
  const cloud = s.cloudPreview[ply];
  if (!cloud?.lines.length) return null;
  const label = previewSourceLabel(src);
  return { evaluation: cloud, label };
}

export function previewScoreAt(s: AppState, ply: number): { score: Score; source: string } | null {
  const preview = previewAt(s, ply);
  const score = whiteScore(preview?.evaluation);
  return preview && score ? { score, source: preview.label } : null;
}

export function guessEvaluation(s: AppState) {
  if (s.bundle && hasEngineAnalysis(s.bundle)) {
    const evaluation = positionEvaluationAt(s.bundle, fenAtPly(s, s.ply));
    if (evaluation?.lines.length) return { evaluation, label: tr('selector.reviewAnalysis') };
  }
  return previewAt(s, s.ply);
}

export function visiblePreview(s: AppState) {
  if (!s.bundle || (hasEngineAnalysis(s.bundle) && !s.guess) ||
      s.explore || s.variation || s.retry || s.guess?.uci === null) return null;
  return s.guess ? guessEvaluation(s) : previewAt(s, s.ply);
}

/** White-POV score of the position currently on screen, including a branch evaluation. */
export function displayedScore(s: AppState): Score | null {
  if (!s.bundle) return null;
  if (isSpoilerHidden(s)) return null;
  if (s.compare) {
    return activeCandidate(s.compare).score;
  }
  if (s.threat?.report) {
    const t = s.threat;
    const rep = s.threat.report;
    const line = t.tab === 'threat' ? rep.threat : t.tab === 'punishment' ? rep.punishment : rep.defence;
    if (line) return toWhitePov(line.score, turnOf(line.fen_start));
  }
  if (s.variation?.kind === 'preview') return null;
  if (s.guess) {
    if (!s.guess.uci) return null;
    if (s.guess.after) {
      const score = whiteScore(s.guess.after);
      if (score) return score;
      const board = new Chess(s.guess.after.fen);
      if (board.isCheckmate()) return toWhitePov({ kind: 'mate', value: -1 }, board.turn());
      if (board.isStalemate()) return { kind: 'cp', value: 0 };
    }
    const evaluation = guessEvaluation(s)?.evaluation;
    const line = evaluation?.lines.find((candidate) => candidate.uci === s.guess?.uci);
    return evaluation && line ? toWhitePov(line.score, turnOf(evaluation.fen)) : null;
  }
  if (s.explore) {
    const p = s.explore.feedback?.analysis;
    if (p) return toWhitePov(p.score_after, p.color);
    const score = s.explore.evaluation?.lines[0]?.score ?? terminalScore(s.explore.fen);
    return score ? toWhitePov(score, turnOf(s.explore.fen)) : null;
  }
  const plies = s.bundle.analysis.plies;
  if (!hasEngineAnalysis(s.bundle)) return whiteScore(visiblePreview(s)?.evaluation);
  if (s.retry && s.retry.status !== 'solved') {
    const p = plies[s.retry.ply - 1];
    return p ? toWhitePov(p.score_before, p.color) : null;
  }
  const ply = s.ply;
  if (ply === 0) {
    const first = plies[0];
    return first ? toWhitePov(first.score_before, first.color) : { kind: 'cp', value: 0 };
  }
  const p = plies[ply - 1];
  return p ? toWhitePov(p.score_after, p.color) : null;
}

export function whiteSeries(s: AppState): number[] {
  if (!s.bundle || !hasEngineAnalysis(s.bundle)) return [];
  const plies = s.bundle.analysis.plies;
  const out: Score[] = [];
  const first = plies[0];
  if (first) out.push(toWhitePov(first.score_before, first.color));
  for (const p of plies) out.push(toWhitePov(p.score_after, p.color));
  return out.map((x) => (x.kind === 'mate' ? (x.value > 0 ? 10000 : -10000) : x.value)).map((cp) => {
    const c = Math.max(-1000, Math.min(1000, cp));
    return 50 + 50 * (2 / (1 + Math.exp(-0.00368208 * c)) - 1);
  });
}

export function clocksForDisplay(s: AppState): { w: number | null; b: number | null } {
  if (!s.bundle) return { w: null, b: null };
  const ply = s.retry && s.retry.status !== 'solved' ? s.retry.ply - 1 : s.ply;
  return clocksAtPly(s.bundle.game, ply);
}

/** Accuracy per side for the active method, plus the retry-adjusted figure when different. */
export function accuracyFor(
  s: AppState,
): { report: AccuracyReport; adjusted: AccuracyReport | null } | null {
  if (!s.bundle) return null;
  const a = s.bundle.analysis;
  const report = accuracyReportFor(a, s.settings.accuracy_method);
  if (s.retried.length === 0) return { report, adjusted: null };
  const plies = a.plies.map((p) =>
    s.retried.includes(p.ply) ? { ...p, class: 'best' as const, ep_loss: 0, move_accuracy: 100 } : p,
  );
  const r = accuracyReports(plies);
  return { report, adjusted: s.settings.accuracy_method === 'lichess' ? r.lichess : r.ep };
}

export interface MoveListRow {
  num: number;
  w: PlyAnalysis | null;
  b: PlyAnalysis | null;
}

export function moveRows(s: AppState): MoveListRow[] {
  const plies = displayPlies(s);
  const rows: MoveListRow[] = [];
  for (let i = 0; i < plies.length; i += 2) {
    rows.push({ num: i / 2 + 1, w: plies[i] ?? null, b: plies[i + 1] ?? null });
  }
  return rows;
}

export function canRetry(s: AppState): boolean {
  const p = effectivePlyAnalysis(s);
  const n = effectivePlyNote(s);
  const pos = effectivePlyPosition(s);
  return !!p && !!n && !!pos && n.retry_available && retryEligible(p.class);
}

/** Legal destinations for the position of an interactive board. */
export function destsFor(fen: string): Map<string, string[]> {
  return legalDests(new Chess(fen)) as unknown as Map<string, string[]>;
}

export function turnOf(fen: string): Color {
  return fen.split(' ')[1] === 'b' ? 'b' : 'w';
}

/** "Why this grade?" starts open where the move list's own column leaves the coach room for it. */
export function gradeExplainShown(s: Pick<AppState, 'gradeExplainOpen' | 'layout'>): boolean {
  return s.gradeExplainOpen ?? s.layout.moves > 0;
}
