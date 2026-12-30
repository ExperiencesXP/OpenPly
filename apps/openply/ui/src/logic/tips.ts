import type { ReviewSettings } from '../data/types';
import type { RouteName } from './router';

/** Every first-time tip. `welcome` offers the tour; `speed` waits for a long analysis. */
export type TipId = 'welcome' | 'speed' | 'import' | 'library' | 'review' | 'coach' | 'insights' | 'train' | 'analysis' | 'online';

/** The tips that belong to a screen, in the order they are given: one for each visit. */
const SCREEN_TIPS: Partial<Record<RouteName, readonly TipId[]>> = {
  import: ['import'],
  library: ['library'],
  review: ['review', 'coach'],
  insights: ['insights'],
  train: ['train'],
  analysis: ['analysis', 'online'],
};

/** How long the engine has to be at work before the speed tip is worth reading. */
export const SLOW_ANALYSIS_MS = 20_000;

type TipSettings = Pick<ReviewSettings, 'analysis_depth' | 'cloud_evals' | 'engine_threads' | 'coach_ai_provider'>;

/** A tip about something the user has already switched on is noise. */
function useful(id: TipId, settings: TipSettings): boolean {
  if (id === 'online') return !settings.cloud_evals;
  if (id === 'coach') return (settings.coach_ai_provider ?? 'off') === 'off';
  if (id === 'speed') return !(settings.cloud_evals && settings.analysis_depth === 'fast' && settings.engine_threads != null);
  return true;
}

/** Tips the first-start checklist already covers, so both do not prompt the user at once. */
const CHECKLIST_OVERLAP: ReadonlySet<TipId> = new Set(['welcome', 'library', 'import']);

export function nextTip(
  route: RouteName,
  seen: ReadonlySet<string>,
  settings: TipSettings,
  slow: boolean,
  checklistActive = false,
): TipId | null {
  const wanted: TipId[] = [
    ...(slow && (route === 'library' || route === 'review') ? ['speed' as const] : []),
    'welcome',
    ...(SCREEN_TIPS[route] ?? []),
  ];
  return wanted.find((id) => !seen.has(id) && !(checklistActive && CHECKLIST_OVERLAP.has(id)) && useful(id, settings)) ?? null;
}

/** Half of the computer's processor threads (`max` is all but one), or null when that is no gain over the default 2. */
export function fasterThreads(max: number | undefined): number | null {
  const half = Math.floor(((max ?? 1) + 1) / 2);
  return half > 2 ? half : null;
}
