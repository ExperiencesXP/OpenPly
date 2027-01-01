import type { AppSource } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { MoveClass, PositionEvaluation, ReviewSettings } from '../data/types';
import { t as tr } from '../i18n';
import { classLabel } from '../ui/format';

/** Move grades in Train: the badge on the played piece, and strong moves that are not the answer. */

const KEY = 'openply.train.grades';
/** An engine that takes longer than this must not hold up the exercise. */
const GRADE_LIMIT_MS = 5000;
/** How long a strong move that is not the answer stays on the board before it is taken back. */
export const NEAR_MISS_MS = 1500;

export function trainGradesOn(): boolean {
  try { return localStorage.getItem(KEY) !== 'off'; } catch { return true; }
}

export function toggleTrainGrades(): void {
  try { localStorage.setItem(KEY, trainGradesOn() ? 'off' : 'on'); } catch { /* Storage may be disabled. */ }
}

export interface MoveBadge {
  uci: string;
  cls: MoveClass;
}

type GradeSource = Pick<AppSource, 'practiceCoachMove'>;

/** The engine's grade of a move, or null when there is no engine, it fails or it takes too long. */
export async function gradeTrainMove(
  source: GradeSource,
  fen: string,
  uci: string,
  beforeEval: PositionEvaluation | null = null,
): Promise<MoveClass | null> {
  if (!source.practiceCoachMove) return null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const limit = new Promise<null>((resolve) => { timer = setTimeout(() => resolve(null), GRADE_LIMIT_MS); });
    const userColor = fen.split(' ')[1] === 'b' ? 'b' : 'w';
    return (await Promise.race([source.practiceCoachMove({ fenBefore: fen, uci, userColor, beforeEval }), limit]))?.class ?? null;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

/** As strong as the answer, or nearly: playing it must not count as a mistake. */
export function isNearMiss(cls: MoveClass | null): cls is MoveClass {
  return cls === 'best' || cls === 'excellent' || cls === 'great' || cls === 'brilliant';
}

/** "Nf3 is a strong move (Excellent), but not the one we are looking for." */
export function nearMissMessage(fen: string, uci: string, cls: MoveClass, settings?: ReviewSettings): string {
  return tr('training.grades.nearMiss', {
    move: playUci(fen, uci)?.move.san ?? uci,
    grade: classLabel(settings ?? { class_labels: {} }, cls),
  });
}
