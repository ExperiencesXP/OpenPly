import type { PositionEvaluation } from '../data/types';
import { playUci } from '../data/chessutil';
import { t as tr } from '../i18n';
import { formatScore, toWhitePov } from '../logic/evalmath';
import { exploreIndex, exploreSteps, hasExploreLine } from '../logic/exploreLine';
import type { AppState } from '../state/store';
import { escapeHtml } from './icons';

/** Moves shown of one engine line. */
const LINE_MOVES = 10;

function moveNumber(fenBefore: string, first: boolean): string {
  const fields = fenBefore.split(' ');
  if (fields[1] === 'w') return `${fields[5]}. `;
  return first ? `${fields[5]}... ` : '';
}

/** What is known about the position on the board: the deeper search for the lines, or the grade's. */
export function variationEvaluation(s: AppState): PositionEvaluation | null {
  const ex = s.explore;
  if (!ex) return null;
  return s.variationLines.evaluation?.fen === ex.fen ? s.variationLines.evaluation : ex.evaluation;
}

/** The engine's two best lines. Always two rows, so nothing moves while a search is running. */
export function variationLinesHtml(fen: string, evaluation: PositionEvaluation | null): string {
  const color = fen.split(' ')[1] === 'b' ? 'b' : 'w';
  return [0, 1].map((i) => {
    const line = evaluation?.lines[i];
    const moves: string[] = [];
    let at = fen;
    for (const uci of line ? (line.pv.length ? line.pv : [line.uci]).slice(0, LINE_MOVES) : []) {
      const played = playUci(at, uci);
      if (!played) break;
      const ucis = (line!.pv.length ? line!.pv : [line!.uci]).slice(0, moves.length + 1).join(' ');
      moves.push(`<button data-action="exploreLine" data-ucis="${escapeHtml(ucis)}">${moveNumber(at, moves.length === 0)}${escapeHtml(played.move.san)}</button>`);
      at = played.chess.fen();
    }
    return line && moves.length
      ? `<li><b>${formatScore(toWhitePov(line.score, color))}</b><span class="vd-row">${moves.join('')}</span></li>`
      : '<li aria-hidden="true"><b>–</b></li>';
  }).join('');
}

/**
 * Under the coach's text while a variation is explored: its moves, and the engine's lines when they
 * are switched on. Each row has a fixed height, so stepping through moves nothing.
 */
export function renderVariationDock(s: AppState): string {
  const ex = s.explore;
  if (!ex) return '';
  const steps = exploreSteps(ex);
  const now = exploreIndex(ex);
  const moves = steps.slice(1).map((step, i) => {
    const before = steps[i]!.fen;
    return `<button data-action="exploreStep" data-index="${i + 1}" class="${i + 1 > now ? 'is-ahead' : ''}"${i + 1 === now ? ' aria-current="step"' : ''}>${moveNumber(before, i === 0)}${escapeHtml(step.feedback?.san ?? '')}</button>`;
  }).join('');
  const line = hasExploreLine(ex)
    ? `<div class="vd-row vd-moves" role="group" aria-label="${escapeHtml(tr('coach.variationMoves'))}"><button data-action="exploreStep" data-index="0"${now === 0 ? ' aria-current="step"' : ''}>${escapeHtml(tr('coach.variationStart'))}</button>${moves}</div>`
    : '';
  const lines = s.variationLines.on
    ? `<ol class="vd-lines" aria-live="off" aria-label="${escapeHtml(tr('coach.engineLines'))}">${variationLinesHtml(ex.fen, variationEvaluation(s))}</ol>`
    : '';
  return line || lines ? `<section class="variation-dock">${line}${lines}</section>` : '';
}
