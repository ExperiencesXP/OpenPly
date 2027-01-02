import type { ExploreState, ExploreStep } from '../state/store';

/** Every position of the explored line: the ones up to the board, then the ones stepped back from. */
export function exploreSteps(ex: ExploreState): ExploreStep[] {
  return ex.future?.length ? [...ex.history, ...ex.future] : ex.history;
}

/** Where the board stands in the line: 0 is the position it left the game from. */
export function exploreIndex(ex: ExploreState): number {
  return ex.history.length - 1;
}

/** True once a move was tried: the arrow keys then belong to the line, not to the game. */
export function hasExploreLine(ex: ExploreState): boolean {
  return exploreSteps(ex).length > 1;
}

/** The same line with the board on position `index`; the moves after it are kept. */
export function exploreAt(ex: ExploreState, index: number): ExploreState {
  const steps = exploreSteps(ex);
  if (!steps.length) return ex;
  const at = Math.max(0, Math.min(steps.length - 1, index));
  const top = steps[at]!;
  return {
    ...ex,
    history: steps.slice(0, at + 1),
    future: steps.slice(at + 1),
    fen: top.fen,
    lastMove: top.lastMove,
    evaluation: top.evaluation,
    feedback: top.feedback,
  };
}
