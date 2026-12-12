import type { PuzzleStats } from '../../../data/puzzleTypes';
import type { ReviewSettings } from '../../../data/types';
import { traceLine } from '../../../logic/lineStudy';
import type { PuzzleSolveState } from '../../../logic/puzzles';
import { classLabel } from '../../format';
import { classBadge, escapeHtml as esc, icons } from '../../icons';

export function themeLabel(theme: string): string {
  return theme.replace(/([a-z])([A-Z0-9])/g, '$1 $2').replace(/^./, letter => letter.toUpperCase());
}

interface PanelOptions {
  title: string;
  stats: PuzzleStats;
  settings: ReviewSettings;
  drill: string;
  ply: number;
  replying: boolean;
  canChangeTheme: boolean;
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
    <div><h3>${state.status === 'revealed' ? 'Solution' : 'Your line'}</h3>
    ${review ? `<div class="puzzle-nav">
      ${nav(0, 'Start of line', icons.first(15))}${nav(ply - 1, 'Previous move', icons.prev(15))}
      ${nav(ply + 1, 'Next move', icons.next(15))}${nav(moves.length, 'End of line', icons.last(15))}
    </div>` : ''}</div>
    <div class="puzzle-steps">${steps}</div>
  </section>`;
}

function controls(state: PuzzleSolveState, hintNumber: number, replying: boolean): string {
  const hintAction = ['Coach hint', 'Show piece', 'Show move', 'Move shown'][hintNumber];
  const retryHere = state.status === 'failed' && state.index > 0;
  const actions = {
    hint: `<button data-action="hint" aria-keyshortcuts="H" ${state.hint === 'move' || replying ? 'disabled' : ''}>${icons.bulb(18)} ${hintAction} <kbd>H</kbd></button>`,
    solution: `<button data-action="solution" aria-keyshortcuts="S" title="Show solution (S) · counts as a miss">${icons.eye(16)} Solution</button>`,
    retry: `<button data-action="retry" aria-keyshortcuts="R" title="Restart puzzle (R)">${icons.retry(16)} ${retryHere ? 'Restart' : 'Retry'}</button>`,
    resume: `<button data-action="continue">${icons.retry(16)} Retry this move</button>`,
    next: `<button data-action="next" aria-keyshortcuts="N" title="Next puzzle (N)">Next puzzle ${icons.chevronRight(16)}</button>`,
  };
  // Keep the visual order and the keyboard tab order identical.
  let buttons = [actions.next, actions.retry];
  if (state.status === 'active') buttons = [actions.hint, actions.solution, actions.retry, actions.next];
  if (state.status === 'failed') buttons = retryHere
    ? [actions.resume, actions.solution, actions.retry, actions.next]
    : [actions.retry, actions.solution, actions.next];
  return `<div class="puzzle-controls">${buttons.join('')}</div>`;
}

export function solvePanel(state: PuzzleSolveState, options: PanelOptions): string {
  const { title, stats, settings, drill, ply, replying, canChangeTheme } = options;
  const { puzzle, status, orientation, hint, played } = state;
  const active = status === 'active';
  const failed = status === 'failed';
  const side = orientation === 'white' ? 'White' : 'Black';
  const step = played[ply - 1];
  const reviewing = !active && (ply !== played.length || status === 'revealed');
  const grade = step?.cls ? classLabel(settings, step.cls) : '';
  let heading = `${side} to move`;
  let message = state.message;
  if (reviewing) {
    heading = ply ? 'Line review' : 'Starting position';
    const before = played[ply - 2]?.after ?? state.startFen;
    message = (step && traceLine(before, [step.uci])[0]?.detail) ?? 'Step through the moves to review the line.';
  } else if (failed) heading = 'Try again';
  else if (status === 'solved') heading = 'Puzzle solved';
  else if (replying) {
    heading = 'Correct!';
    message = 'Watch for the reply.';
  } else if (!hint && state.feedback === 'correct' && step) {
    message = `${step.san} was the reply. Find your next move.`;
  } else if (!hint && state.attempts === 0 && !drill) {
    message = 'Find the best move. Start by looking for checks, captures and threats.';
  }
  const hintNumber = hint === 'idea' ? 1 : hint === 'piece' ? 2 : hint === 'move' ? 3 : 0;
  const moveNumber = replying ? state.index : state.index + 1;
  const progress = state.solverMoves.map((_, i) => `<i class="${i < state.index ? 'done' : ''}"></i>`).join('');
  const origin = puzzle.origin;
  const source = origin ? `<button class="puzzle-origin" data-action="review-game" data-game-id="${esc(origin.game_id)}">vs ${esc(origin.opponent)}, move ${Math.ceil(origin.ply / 2)} ${icons.chevronRight(14)}</button>`
    : `<span>Lichess CC0 · ${puzzle.source === 'lichess_starter' ? 'Starter set' : 'Local database'}</span>`;
  return `<section class="puzzle-panel puzzle-solve" data-feedback="${state.feedback ?? ''}">
    <header class="puzzle-meta">
      ${canChangeTheme ? `<button data-action="themes">${esc(title)} ${icons.chevronDown(15)}</button>` : `<strong>${esc(title)}</strong>`}
      <span>Rating <b data-puzzle-rating>${Math.round(stats.rating.rating)}</b></span><span>Streak <b data-puzzle-streak>${stats.current_streak}</b></span>
    </header>
    <div class="puzzle-coach">
      <div class="puzzle-coach-head">
        ${settings.coach_avatar ? '<span class="coach-avatar" aria-hidden="true"></span>' : ''}
        <div><strong>Coach${hintNumber ? ` · Hint ${hintNumber} of 3` : ''}</strong>
        <h2>${active && !replying ? `<i class="turn-dot ${orientation}"></i>` : ''}${heading}</h2></div>
        ${step?.cls ? `<span class="puzzle-grade">${classBadge(step.cls, 20, grade)}${esc(step.san)} · ${esc(grade)}</span>` : ''}
      </div>
      <p>${esc(message)}</p>
    </div>
    ${active ? `<div class="puzzle-progress"><span>Move ${moveNumber} of ${state.solverMoves.length}</span><div>${progress}</div></div>` : ''}
    ${controls(state, hintNumber, replying)}
    ${active ? `<form class="puzzle-entry"><input name="move" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Enter a move in SAN or UCI" placeholder="Type a move, e.g. Nf3 or g1f3" ${replying ? 'disabled' : ''}><button ${replying ? 'disabled' : ''}>Play</button></form>` : ''}
    ${played.length ? line(state, options) : ''}
    ${drill && origin ? `<p class="drill-original">Original grade · <strong>${esc(classLabel(settings, origin.mistake_class))}</strong></p>${drill}` : ''}
    ${!active && !failed && !drill ? `<div class="puzzle-reveal"><strong>${puzzle.rating}</strong><span>puzzle rating</span><div>${puzzle.themes.slice(0, 6).map(theme => `<span class="puzzle-theme-chip">${esc(themeLabel(theme))}</span>`).join('')}</div></div>` : ''}
    <footer>${source}</footer>
  </section>`;
}
