export type ChecklistStepId = 'engine' | 'games' | 'review';

export interface ChecklistFacts {
  /** True once engine, accounts, archive counts and review progress have all settled. */
  ready: boolean;
  /** True when a chess engine is configured or detected on this computer. */
  hasEngine: boolean;
  /** True when at least one Lichess or Chess.com account is linked. */
  hasAccount: boolean;
  /** Total games in the archive (unfiltered). */
  gameCount: number;
  /** True when the user has opened a game review, saved review progress, or has analysed games. */
  hasReview: boolean;
  /** Follows the same setting that turns first-time tips off and on. */
  tipsEnabled: boolean;
  /** True when the user explicitly dismissed the checklist. */
  dismissed: boolean;
  /** False in the browser preview unless `?tips` is requested. */
  auto: boolean;
}

export interface ChecklistStep {
  id: ChecklistStepId;
  done: boolean;
  /** Whether the step's action button can be acted on right now. */
  actionable: boolean;
}

export interface ChecklistState {
  visible: boolean;
  steps: readonly ChecklistStep[];
  doneCount: number;
  totalCount: number;
  allDone: boolean;
  /** The first undone step that can be acted on right now, highlighted as the primary action. */
  nextStep: ChecklistStepId | null;
}

export function evaluateChecklist(facts: ChecklistFacts): ChecklistState {
  const engineDone = facts.hasEngine;
  const gamesDone = facts.hasAccount || facts.gameCount > 0;
  const reviewDone = facts.hasReview;
  const steps: readonly ChecklistStep[] = [
    { id: 'engine', done: engineDone, actionable: !engineDone },
    { id: 'games', done: gamesDone, actionable: !gamesDone },
    { id: 'review', done: reviewDone, actionable: !reviewDone && facts.gameCount > 0 },
  ];
  const doneCount = steps.filter((s) => s.done).length;
  const allDone = doneCount === steps.length;
  const visible = facts.auto && facts.tipsEnabled && !facts.dismissed && facts.ready && !allDone;
  const nextStep = steps.find((s) => !s.done && s.actionable)?.id ?? null;
  return {
    visible,
    steps,
    doneCount,
    totalCount: steps.length,
    allDone,
    nextStep,
  };
}
