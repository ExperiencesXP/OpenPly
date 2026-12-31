import { t as tr } from '../../../i18n';
import type { PuzzleSolveState } from '../../../logic/puzzles';
import { escapeHtml as esc, icons } from '../../icons';
import { prefersReducedMotion } from '../../motion';

/** Pause at the starting position before move 1 so any reset glide and miss tone finish first. */
export const SOLUTION_START_MS = 350;
/** Readable pause between consecutive moves of a revealed puzzle solution. */
export const SOLUTION_STEP_MS = 800;

export interface SolutionPlayback {
  /** Currently displayed ply (0 = startFen, 1..length = after move ply - 1). */
  readonly ply: number;
  /** True while automatic stepping timers are active. */
  readonly playing: boolean;
  /** Stop automatic playback without changing the board. Idempotent. */
  stop(): void;
}

export interface SolutionPlaybackOptions {
  startMs?: number;
  stepMs?: number;
  reducedMotion?: boolean;
}

/**
 * Play a revealed puzzle solution move by move from the starting position (ply 0) to `length`.
 * Under `prefers-reduced-motion`, no timers run and playback lands on the first solution move
 * (ply 1, or 0 if the line is empty) so the user sees how the line begins and can step manually.
 */
export function playSolution(
  length: number,
  onStep: (ply: number) => void,
  options: SolutionPlaybackOptions = {},
): SolutionPlayback {
  const total = Number.isFinite(length) ? Math.max(0, Math.trunc(length)) : 0;
  const reduced = options.reducedMotion ?? prefersReducedMotion();
  if (reduced || total === 0) {
    const initial = reduced ? Math.min(1, total) : 0;
    return {
      get ply() { return initial; },
      get playing() { return false; },
      stop() {},
    };
  }
  const startMs = options.startMs ?? SOLUTION_START_MS;
  const stepMs = options.stepMs ?? SOLUTION_STEP_MS;
  let ply = 0;
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const tick = () => {
    timer = undefined;
    if (stopped) return;
    ply += 1;
    if (ply >= total) {
      stopped = true;
      onStep(ply);
      return;
    }
    try {
      onStep(ply);
    } catch (error) {
      stopped = true;
      throw error;
    }
    if (!stopped) timer = setTimeout(tick, stepMs);
  };

  timer = setTimeout(tick, startMs);

  return {
    get ply() { return ply; },
    get playing() { return !stopped; },
    stop() {
      if (stopped) return;
      stopped = true;
      if (timer !== undefined) {
        clearTimeout(timer);
        timer = undefined;
      }
    },
  };
}

/** Board position and last-move UCI at `ply` (0 = startFen, 1..played.length = after that move). */
export function solutionPosition(state: PuzzleSolveState, ply: number): { fen: string; lastMove: string | null } {
  const clamped = Math.max(0, Math.min(state.played.length, ply));
  const step = state.played[clamped - 1];
  if (step) return { fen: step.after, lastMove: step.uci.slice(0, 4) };
  return {
    fen: state.startFen,
    lastMove: state.setupMove ? state.setupMove.from + state.setupMove.to : null,
  };
}

/** Interactive solution move list with step controls, shared by Today and Woodpecker. */
export function solutionLineMarkup(state: PuzzleSolveState, ply: number, actionAttr = 'data-action'): string {
  const moves = state.played;
  if (!moves.length) return '';
  const steps = moves.map((move, i) => {
    const before = moves[i - 1]?.after ?? state.startFen;
    const prefix = before.split(' ')[5] + (before.split(' ')[1] === 'w' ? '.' : '…');
    return `<button type="button" ${actionAttr}="step" data-ply="${i + 1}" aria-current="${ply === i + 1}"><small>${esc(prefix)}</small>${esc(move.san)}</button>`;
  }).join('');
  const nav = (to: number, label: string, icon: string) =>
    `<button type="button" ${actionAttr}="step" data-ply="${to}" aria-label="${esc(label)}" title="${esc(label)}" ${to < 0 || to > moves.length || to === ply ? 'disabled' : ''}>${icon}</button>`;
  return `<section class="puzzle-line">
    <div><h3>${tr('training.puzzles.solution')}</h3>
    <div class="puzzle-nav">
      ${nav(0, tr('training.puzzles.startOfLine'), icons.first(15))}${nav(ply - 1, tr('training.puzzles.previousMove'), icons.prev(15))}
      ${nav(ply + 1, tr('training.puzzles.nextMove'), icons.next(15))}${nav(moves.length, tr('training.puzzles.endOfLine'), icons.last(15))}
    </div></div>
    <div class="puzzle-steps">${steps}</div>
  </section>`;
}

/** Update the highlighted move and nav buttons in place so clicks and focus are not disrupted. */
export function updateSolutionLine(root: ParentNode | null | undefined, ply: number, total: number): void {
  if (!root || typeof root.querySelectorAll !== 'function') return;
  root.querySelectorAll<HTMLButtonElement>('.puzzle-steps button[data-ply]').forEach((button) => {
    button.setAttribute('aria-current', String(Number(button.dataset['ply']) === ply));
  });
  const targets = [0, ply - 1, ply + 1, total];
  root.querySelectorAll<HTMLButtonElement>('.puzzle-nav button[data-ply]').forEach((button, index) => {
    const to = targets[index];
    if (to === undefined) return;
    const wasFocused = typeof document !== 'undefined' && document.activeElement === button;
    button.dataset['ply'] = String(to);
    button.disabled = to < 0 || to > total || to === ply;
    if (wasFocused && button.disabled) {
      root.querySelector<HTMLElement>('.puzzle-steps button[aria-current="true"]')?.focus?.({ preventScroll: true });
    }
  });
}
