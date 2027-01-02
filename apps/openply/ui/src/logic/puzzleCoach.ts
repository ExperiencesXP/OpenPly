import { formatDayMonth, t as tr, tn } from '../i18n';
import { Chess } from 'chess.js';
import { forkTargets, newPin, playUci } from '../data/chessutil';
import { COACH_PERSONAS, type CoachDetail, type CoachPersona, type ReviewSettings } from '../data/types';

export type HintLevel = 'idea' | 'piece' | 'move';

/** Derive clues from the current decision. A theme can refer to a much later move. */
export function coachHint(fen: string, uci: string, level: HintLevel): string {
  const result = playUci(fen, uci);
  if (!result) return tr('training.puzzleCoach.thisMoveIsUnavailableInThe');
  const { chess, move } = result;
  const piece = tr(`training.piece.${move.piece}`);
  if (level === 'piece') return tr('training.puzzleCoach.lookAtYourOnWhichSquares', { value: piece, value2: move.from });
  if (level === 'move') {
    const promotion = move.promotion ? ` ${tr('training.puzzleCoach.promoteToA', { value: tr(`boardPromo.${({ q: 'queen', r: 'rook', b: 'bishop', n: 'knight' } as const)[move.promotion as 'q' | 'r' | 'b' | 'n']}`) })}` : '';
    return tr('training.puzzleCoach.playTo', { value: move.san, value2: move.from, value3: move.to, value4: promotion });
  }
  if (chess.isCheckmate()) return tr('training.puzzleCoach.youHaveMateInOneWhich');
  if (move.promotion) return tr('training.puzzleCoach.aPawnCanReachTheLast');
  if (move.isEnPassant()) return tr('training.puzzleCoach.lookAtTheLastPawnAdvance');
  const targets = forkTargets(chess, move);
  if (targets.length) {
    const names = targets.map(square => tr(`training.piece.${chess.get(square)!.type}`));
    return tr('training.puzzleCoach.lookForAForkCanYou', { value: names[0], value2: names[1] });
  }
  const pin = newPin(chess, move);
  if (pin) return tr('training.puzzleCoach.lookAlongTheLineThroughAnd', { value: pin.front, value2: pin.back });
  const target = chess.board().flat().find(cell => cell && cell.color === chess.turn() && cell.type !== 'p' && cell.type !== 'k'
    && chess.attackers(cell.square, move.color).includes(move.to));
  if (chess.inCheck()) {
    if (target) return tr('training.puzzleCoach.whichCheckAlsoAttacksTheOn', { value: tr(`training.piece.${target.type}`), value2: target.square });
    const replies = chess.moves().length;
    if (replies === 1) return tr('training.puzzleCoach.findACheckThatLeavesYour');
    return move.captured ? tr('training.puzzleCoach.whichCaptureAlsoGivesCheckCalculate')
      : tr('training.puzzleCoach.lookForACheckCompareThe');
  }
  if (move.captured) return tr('training.puzzleCoach.lookForAWayToTake', { value: tr(`training.piece.${move.captured}`) });
  if (new Chess(fen).inCheck()) return tr('training.puzzleCoach.yourKingIsInCheckCompare');
  if (move.isKingsideCastle() || move.isQueensideCastle()) return tr('training.puzzleCoach.canYouBringARookInto');
  if (target) return tr('training.puzzleCoach.lookForAQuietMoveThat', { value: tr(`training.piece.${target.type}`), value2: target.square });
  return tr('training.puzzleCoach.lookForAQuietMoveOn', { value: move.to.charAt(0) });
}

/* ------------------------------------------------------------- the coach in Today */

export interface TrainingVoice {
  persona: CoachPersona;
  detail: CoachDetail;
}

export function trainingVoice(settings?: ReviewSettings): TrainingVoice {
  return {
    persona: COACH_PERSONAS.find((id) => id === settings?.coach_persona) ?? 'classic',
    detail: settings?.coach_detail ?? 'normal',
  };
}

const quietKey = 'openply.today.coach';

/** Whether the coach talks in Today. There is no app-wide switch for the built-in coach. */
export function trainingCoachOn(): boolean {
  try { return localStorage.getItem(quietKey) !== 'off'; } catch { return true; }
}

export function toggleTrainingCoach(): void {
  try { localStorage.setItem(quietKey, trainingCoachOn() ? 'off' : 'on'); } catch { /* Storage may be disabled. */ }
}

/** Why a session looks as it does. Counts cover the exercises in it, not the whole backlog. */
export interface SessionFacts {
  /** Puzzle attempts before this session. */
  attempts: number;
  /** Puzzles and repertoire positions that are due. */
  due: number;
  /** Puzzles from the player's own games that are not also due. */
  mistakes: number;
  opponent?: string;
  /** The theme the weak-theme puzzle was picked for. */
  weak?: string;
  lesson: boolean;
  /** The lesson was moved up because Insights found an endgame weakness. */
  endgame: boolean;
  /** More reviews are due than fit in. */
  waiting: boolean;
  /** The player asked for this session in Insights or an opening. */
  focus: boolean;
}

type Reason = 'due' | 'mistakes' | 'weak';

/** What each personality brings up first. */
const NOTICES: Record<CoachPersona, readonly Reason[]> = {
  classic: ['due', 'mistakes', 'weak'],
  mentor: ['mistakes', 'due', 'weak'],
  tactician: ['weak', 'mistakes', 'due'],
  strategist: ['due', 'weak', 'mistakes'],
  competitor: ['mistakes', 'weak', 'due'],
};

/** The lead line alone, with the one fact that matters most, or with all of them. */
function compose({ detail }: TrainingVoice, lead: string, facts: string[]): string {
  return [lead, ...facts.slice(0, detail === 'brief' ? 0 : detail === 'normal' ? 1 : undefined)].join(' ');
}

export function sessionOpening(facts: SessionFacts, voice: TrainingVoice, themeName: (theme: string) => string): string {
  const { persona } = voice;
  const reasons = NOTICES[persona].filter((reason) => facts[reason]);
  const lead = facts.focus ? 'focus' : reasons[0] ?? (facts.attempts ? 'steady' : 'new');
  const theme = facts.weak ? themeName(facts.weak) : '';
  const say = (key: Parameters<typeof tn>[0], reason: string) =>
    tn(key, reason === 'due' ? facts.due : reason === 'mistakes' ? facts.mistakes : 0, { value: theme });
  const opponent = facts.opponent ? [tr('todayCoach.why.opponent', { value: facts.opponent })] : [];
  const why = [
    ...(lead === 'mistakes' ? opponent : []),
    ...reasons.filter((reason) => reason !== lead)
      .flatMap((reason) => [say(`todayCoach.why.${reason}`, reason), ...(reason === 'mistakes' ? opponent : [])]),
  ];
  if (facts.endgame) why.push(tr('todayCoach.why.endgame'));
  else if (facts.lesson) why.push(tr('todayCoach.why.lesson'));
  if (facts.waiting) why.push(tr('todayCoach.why.waiting'));
  return compose(voice, say(`todayCoach.open.${persona}.${lead}`, lead), why);
}

/** What just happened: `retried` is solved after a miss, `shown` has the answer on the board. */
export type TrainingEvent = 'solved' | 'missed' | 'retried' | 'shown' | 'played';

/** The run of first-try solves, which decides between "well done", a comeback and a streak. */
export class SessionReactions {
  private row = 0;
  private lastMissed = false;
  private readonly said = { solved: 0, missed: 0 };

  /** `idea` names the themes and is said only once the solution is out. '' is nothing to add. */
  next(event: TrainingEvent, voice: TrainingVoice, idea = '', due: number | null = null): string {
    const { persona, detail } = voice;
    const comeback = event === 'solved' && this.lastMissed;
    if (event === 'solved') {
      this.row++;
      this.lastMissed = false;
    } else if (event === 'missed' || event === 'shown') {
      this.row = 0;
      this.lastMissed = true;
    }
    const streak = event === 'solved' && this.row % 3 === 0;
    if (detail === 'brief' && !streak && !comeback && (event === 'solved' || event === 'played')) return '';
    let line: string;
    if (streak) line = tr(`todayCoach.react.${persona}.streak`, { value: this.row });
    else if (comeback) line = tr(`todayCoach.react.${persona}.recovered`);
    else if (event === 'solved' || event === 'missed') {
      line = tr(`todayCoach.react.${persona}.${event}${this.said[event]++ % 2 ? '2' : '1'}`);
    } else line = tr(`todayCoach.react.${persona}.${event}`);
    const more: string[] = [];
    if (detail === 'detailed') {
      if (idea && event !== 'missed') more.push(tr('todayCoach.react.idea', { value: idea }));
      if (due) more.push(tr('todayCoach.react.back', { value: formatDayMonth(due) }));
    }
    return [line, ...more].join(' ');
  }
}

export interface SessionResult {
  exercises: number;
  attempted: number;
  /** Exercises with a right and a wrong answer, and those right on the first try. */
  answered: number;
  right: number;
  /** Due positions still known. */
  kept: number;
  /** The theme that gained most, in percent. */
  improved?: { theme: string; before: number; after: number };
  /** When the positions of this session are due again. */
  returns: readonly number[];
}

export function sessionClosing(result: SessionResult, voice: TrainingVoice, themeName: (theme: string) => string): string {
  const { exercises, attempted, answered, right, improved, kept, returns } = result;
  const lead = !attempted ? 'light'
    : right === exercises ? 'all'
      : answered && !right ? 'tough' : 'mixed';
  const gains: string[] = [];
  if (improved) {
    gains.push(tr('todayCoach.close.improved', { value: themeName(improved.theme), value2: improved.before, value3: improved.after }));
  }
  if (kept) gains.push(tn('todayCoach.close.kept', kept));
  const back = returns.length
    ? [tn('todayCoach.close.back', returns.length, { value: formatDayMonth(Math.min(...returns)) })] : [];
  // What improved and what comes back are both part of the ending, so normal length keeps one of each.
  return [compose(voice, tr(`todayCoach.close.${voice.persona}.${lead}`), gains),
    ...(voice.detail === 'brief' ? [] : back)].join(' ');
}
