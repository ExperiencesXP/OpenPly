import { trainGradesOn } from '../../../logic/trainGrades';
import { comboLabel } from '../../../logic/puzzleFeedback';
import { puzzleSoundsOn } from '../../../logic/sounds';
import { t as tr, tKnown } from '../../../i18n';
import type { PuzzleStats } from '../../../data/puzzleTypes';
import type { ReviewSettings } from '../../../data/types';
import { traceLine } from '../../../logic/lineStudy';
import type { PuzzleSolveState } from '../../../logic/puzzles';
import { classLabel } from '../../format';
import { classBadge, escapeHtml as esc, icons } from '../../icons';

/** A puzzle theme in the reader's words. A theme Lichess adds later shows its own name, spaced out. */
export function themeLabel(theme: string): string {
  return tKnown(`training.theme.${theme}`)
    ?? theme.replace(/([a-z])([A-Z0-9])/g, '$1 $2').toLowerCase().replace(/^./, letter => letter.toUpperCase());
}

interface PanelOptions {
  title: string;
  guide?: string;
  schedule?: string;
  stats: PuzzleStats;
  settings: ReviewSettings;
  drill: string;
  ply: number;
  replying: boolean;
  canChangeTheme: boolean;
  /** Empty in the mode that always counts. */
  ratedSwitch: string;
}

function line(state: PuzzleSolveState, { settings, ply, replying }: PanelOptions): string {
  const review = state.status !== 'active';
  const moves = replying ? state.played.slice(0, ply) : state.played;
  const steps = moves.map((move, i) => {
    const before = moves[i - 1]?.after ?? state.startFen;
    const prefix = before.split(' ')[5] + (before.split(' ')[1] === 'w' ? '.' : '…');
    const badge = move.cls ? classBadge(move.cls, 16, classLabel(settings, move.cls)) : '';
    const content = `<small>${esc(prefix)}</small>${esc(move.san)}${badge}`;
    return review
      ? `<button data-action="step" data-ply="${i + 1}" aria-current="${ply === i + 1}">${content}</button>`
      : `<span>${content}</span>`;
  }).join('');
  const nav = (to: number, label: string, icon: string) =>
    `<button data-action="step" data-ply="${to}" aria-label="${label}" title="${label}" ${to < 0 || to > moves.length || to === ply ? 'disabled' : ''}>${icon}</button>`;
  return `<section class="puzzle-line">
    <div><h3>${state.status === 'revealed' ? tr('training.puzzles.solution') : tr('training.puzzles.yourLine')}</h3>
    ${review ? `<div class="puzzle-nav">
      ${nav(0, tr('training.puzzles.startOfLine'), icons.first(15))}${nav(ply - 1, tr('training.puzzles.previousMove'), icons.prev(15))}
      ${nav(ply + 1, tr('training.puzzles.nextMove'), icons.next(15))}${nav(moves.length, tr('training.puzzles.endOfLine'), icons.last(15))}
    </div>` : ''}</div>
    <div class="puzzle-steps">${steps}</div>
  </section>`;
}

function controls(state: PuzzleSolveState, hintNumber: number, replying: boolean): string {
  const hintAction = [tr('training.puzzles.coachHint'), tr('training.puzzles.showPiece'), tr('training.puzzles.showMove'), tr('training.puzzles.moveShown')][hintNumber];
  const retryHere = state.status === 'failed' && state.index > 0;
  const actions = {
    hint: `<button data-action="hint" aria-keyshortcuts="H" ${state.hint === 'move' || replying ? 'disabled' : ''}>${icons.bulb(18)} ${hintAction} <kbd>H</kbd></button>`,
    solution: `<button data-action="solution" aria-keyshortcuts="S" title="${tr('training.puzzles.showSolutionSCountsAsA')}">${tr('training.puzzles.solutionMore', { value: icons.eye(16) })}</button>`,
    retry: `<button data-action="retry" aria-keyshortcuts="R" title="${tr('training.puzzles.restartPuzzleR')}">${icons.retry(16)} ${retryHere ? tr('training.puzzles.restart') : tr('summary.retry')}</button>`,
    resume: `<button data-action="continue">${tr('training.puzzles.retryThisMove', { value: icons.retry(16) })}</button>`,
    next: `<button data-action="next" aria-keyshortcuts="N" title="${tr('training.puzzles.nextPuzzleN')}">${tr('training.puzzles.nextPuzzle', { value: icons.chevronRight(16) })}</button>`,
  };
  // Keep the visual order and the keyboard tab order identical.
  let buttons = [actions.next, actions.retry];
  if (state.status === 'active') buttons = [actions.hint, actions.solution, actions.retry, actions.next];
  if (state.status === 'failed') buttons = retryHere
    ? [actions.resume, actions.solution, actions.retry, actions.next]
    : [actions.retry, actions.solution, actions.next];
  return `<div class="puzzle-controls">${buttons.join('')}</div>`;
}

export function solveCoachBody(state: PuzzleSolveState, settings: ReviewSettings, ply: number, replying: boolean, drill: string): string {
  const { status, orientation, hint, played } = state;
  const active = status === 'active';
  const failed = status === 'failed';
  const side = orientation === 'white' ? tr('summary.white') : tr('summary.black');
  const step = played[ply - 1];
  const reviewing = !active && (ply !== played.length || status === 'revealed');
  const grade = step?.cls ? classLabel(settings, step.cls) : '';
  let heading = tr('training.puzzles.toMove', { value: side });
  let message = state.message;
  if (reviewing) {
    heading = ply ? tr('training.puzzles.lineReview') : tr('training.puzzles.startingPosition');
    const before = played[ply - 2]?.after ?? state.startFen;
    message = (step && traceLine(before, [step.uci])[0]?.detail) ?? tr('training.puzzles.stepThroughTheMovesToReview');
  } else if (failed) heading = tr('insights.tryAgain');
  else if (status === 'solved') heading = tr('training.puzzles.puzzleSolved');
  else if (replying) {
    heading = tr('training.puzzles.correct');
    message = tr('training.puzzles.watchForTheReply');
  } else if (active && state.near === state.message) {
    heading = tr('training.grades.nearly');
  } else if (!hint && state.feedback === 'correct' && step) {
    message = tr('training.puzzles.wasTheReplyFindYourNext', { value: step.san });
  } else if (!hint && state.attempts === 0 && !drill) {
    message = tr('training.puzzles.findTheBestMoveStartBy');
  }
  const hintNumber = hint === 'idea' ? 1 : hint === 'piece' ? 2 : hint === 'move' ? 3 : 0;
  return `<div class="puzzle-coach-head">
        ${settings.coach_avatar ? '<span class="coach-avatar" aria-hidden="true"></span>' : ''}
        <div><strong>${tr('training.puzzles.coach', { value: hintNumber ? ` ${tr('training.puzzles.hintOf3', { value: hintNumber })}` : '' })}</strong>
        <h2>${active && !replying ? `<i class="turn-dot ${orientation}"></i>` : ''}${heading}</h2></div>
        ${step?.cls ? `<span class="puzzle-grade">${classBadge(step.cls, 20, grade)}${esc(step.san)} · ${esc(grade)}</span>` : ''}
      </div>
      <p>${esc(message)}</p>`;
}

export function solvePanel(state: PuzzleSolveState, options: PanelOptions): string {
  const { title, stats, settings, drill, ply, replying, canChangeTheme } = options;
  const { puzzle, status, hint, played } = state;
  const active = status === 'active';
  const failed = status === 'failed';
  const hintNumber = hint === 'idea' ? 1 : hint === 'piece' ? 2 : hint === 'move' ? 3 : 0;
  const moveNumber = replying ? state.index : state.index + 1;
  const progress = state.solverMoves.map((_, i) => `<i class="${i < state.index ? 'done' : ''}"></i>`).join('');
  const origin = puzzle.origin;
  const source = origin ? `<button class="puzzle-origin" data-action="review-game" data-game-id="${esc(origin.game_id)}">${tr('training.puzzles.vsMove', { value: esc(origin.opponent), value2: Math.ceil(origin.ply / 2), value3: icons.chevronRight(14) })}</button>`
    : `<span>Lichess CC0 · ${puzzle.source === 'lichess_starter' ? tr('training.puzzles.starterSet') : tr('training.puzzles.localDatabase')}</span>`;
  return `<section class="puzzle-panel puzzle-solve" data-feedback="${state.feedback ?? ''}">
    <header class="puzzle-meta">
      ${canChangeTheme ? `<button data-action="themes">${esc(title)} ${icons.chevronDown(15)}</button>` : `<strong>${esc(title)}</strong>`}
      <span>${tr('insights.rating')} <b data-puzzle-rating>${Math.round(stats.rating.rating)}</b></span><span data-puzzle-streak>${comboLabel(stats.current_streak)}</span>
      ${options.ratedSwitch}
      <button class="chip-btn" data-action="sounds" aria-pressed="${puzzleSoundsOn()}">${tr('training.puzzles.sounds')}</button>
      <button class="chip-btn" data-action="grades" aria-pressed="${trainGradesOn()}">${tr('training.grades.toggle')}</button>
    </header>
    <div class="puzzle-coach">
      ${solveCoachBody(state, settings, ply, replying, drill)}
    </div>
    ${active ? `<div class="puzzle-progress"><span>${tr('training.puzzles.moveOf', { value: moveNumber, value2: state.solverMoves.length })}</span><div>${progress}</div></div>` : ''}
    ${controls(state, hintNumber, replying)}
    ${active ? `<form class="puzzle-entry"><input name="move" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="${tr('training.puzzles.enterAMoveInSANOr')}" placeholder="${tr('training.puzzles.typeAMoveEGNf3')}" ${replying ? 'disabled' : ''}><button ${replying ? 'disabled' : ''}>${tr('training.puzzles.play')}</button></form>` : ''}
    ${played.length ? line(state, options) : ''}
    ${drill && origin ? `<p class="drill-original">${tr('training.puzzles.originalGrade')} <strong>${esc(classLabel(settings, origin.mistake_class))}</strong></p>${drill}` : ''}
    ${!active && !failed && !drill ? `<div class="puzzle-reveal"><strong>${puzzle.rating}</strong><span>${tr('training.puzzles.puzzleRating')}</span><div>${puzzle.themes.slice(0, 6).map(theme => `<span class="puzzle-theme-chip">${esc(themeLabel(theme))}</span>`).join('')}</div></div>` : ''}
    ${active && options.guide ? `<p>${esc(options.guide)}</p>` : ''}
    <p data-puzzle-schedule role="status">${esc(options.schedule ?? '')}</p>
    ${failed || status === 'revealed' ? `<a class="puzzle-delay-link" href="#/settings?section=puzzles">${tr('training.puzzles.missDelayLink')}</a>` : ''}
    <footer>${source}</footer>
  </section>`;
}
