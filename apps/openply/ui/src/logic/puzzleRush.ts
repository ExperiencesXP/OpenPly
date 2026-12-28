import { t as tr } from '../i18n';
import type { Puzzle } from '../data/puzzleTypes';
import { playPuzzleMove, startPuzzle, type PlayedPuzzleMove, type PuzzleSolveState } from './puzzles';

export type RushMinutes = 3 | 5 | null;
export type RushEndReason = 'time' | 'strikes' | 'exhausted';

export interface RushStartInput {
  puzzles: readonly Puzzle[];
  seed: number;
  now: number;
  minutes: RushMinutes;
}

export interface RushPuzzleState {
  puzzle: Puzzle;
  index: number;
  fen: string;
  remaining: string[];
  lastMove: PuzzleSolveState['lastMove'];
  played: PlayedPuzzleMove[];
}

export interface RushSnapshot {
  status: 'running' | 'finished';
  score: number;
  strikes: number;
  solved: number;
  streak: number;
  puzzleIndex: number;
  startedAt: number;
  endsAt: number | null;
  remainingMs: number | null;
  current: RushPuzzleState | null;
  endReason: RushEndReason | null;
}

export interface RushMoveResult {
  move?: PlayedPuzzleMove;
  correct: boolean;
  solvedPuzzle: boolean;
  finished: boolean;
  score: number;
  strikes: number;
  expected: string;
  endReason: RushEndReason | null;
}

export function mulberry32(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let value = state;
    value = Math.imul(value ^ (value >>> 15), value | 1);
    value ^= value + Math.imul(value ^ (value >>> 7), value | 61);
    return ((value ^ (value >>> 14)) >>> 0) / 4_294_967_296;
  };
}

export function pointsFor(rating: number): number {
  return Math.max(1, Math.round(rating / 400));
}

function shuffled<T>(items: readonly T[], random: () => number): T[] {
  const copy = [...items];
  for (let index = copy.length - 1; index > 0; index -= 1) {
    const swap = Math.floor(random() * (index + 1));
    [copy[index], copy[swap]] = [copy[swap] as T, copy[index] as T];
  }
  return copy;
}

/** Rating points between two rungs of the ladder, and the puzzles a run takes from each. */
const RUNG = 50;
const PER_RUNG = 2;
const MAX_RUN = 200;

/**
 * A run climbs: a couple of random puzzles from each rating step, easiest step first. What is left
 * over follows, hardest first, so a strong run stays hard instead of ending.
 */
function ladder(puzzles: readonly Puzzle[], random: () => number): Puzzle[] {
  const rungs = new Map<number, Puzzle[]>();
  for (const puzzle of shuffled(puzzles, random)) {
    const rung = Math.floor(puzzle.rating / RUNG);
    rungs.set(rung, [...(rungs.get(rung) ?? []), puzzle]);
  }
  const climb = [...rungs].sort(([a], [b]) => a - b).map(([, rung]) => rung);
  return [
    ...climb.flatMap((rung) => rung.slice(0, PER_RUNG)),
    ...climb.reverse().flatMap((rung) => rung.slice(PER_RUNG)),
  ];
}

class RushFace {
  constructor(
    readonly puzzle: Puzzle,
    readonly index: number,
    public state: PuzzleSolveState,
  ) {}

  view(): RushPuzzleState {
    return {
      puzzle: this.puzzle,
      index: this.index,
      fen: this.state.fen,
      remaining: this.state.solverMoves.slice(this.state.index),
      played: this.state.played,
      lastMove: this.state.lastMove,
    };
  }
}

/** Seeded three-strike Rush. Time is always supplied by the caller; survival has no deadline. */
export class PuzzleRushSession {
  private index = 0;
  private face: RushFace | null = null;
  private scoreValue = 0;
  private strikesValue = 0;
  private solvedValue = 0;
  private streakValue = 0;
  private finishedValue = false;
  private endReasonValue: RushEndReason | null = null;
  private readonly endsAt: number | null;

  private constructor(
    private readonly prepared: Puzzle[],
    private readonly startedAt: number,
    minutes: RushMinutes,
  ) {
    this.endsAt = minutes === null ? null : startedAt + minutes * 60_000;
    this.face = this.faceAt(0);
  }

  static start(input: RushStartInput): PuzzleRushSession {
    const usable: Puzzle[] = [];
    // A puzzle that cannot be played makes room for the next one.
    for (const puzzle of ladder(input.puzzles, mulberry32(input.seed))) {
      if (usable.length === MAX_RUN) break;
      try {
        startPuzzle(puzzle);
        usable.push(puzzle);
      } catch {
        /* a broken line */
      }
    }
    if (usable.length === 0) throw new Error(tr('training.puzzleRush.puzzleRushNeedsAtLeastOne'));
    return new PuzzleRushSession(usable, input.now, input.minutes);
  }

  snapshot(now: number): RushSnapshot {
    const expired = this.endsAt !== null && !this.finishedValue && now >= this.endsAt;
    const finished = this.finishedValue || expired;
    return {
      status: finished ? 'finished' : 'running',
      score: this.scoreValue,
      strikes: this.strikesValue,
      solved: this.solvedValue,
      streak: this.streakValue,
      puzzleIndex: this.index,
      startedAt: this.startedAt,
      endsAt: this.endsAt,
      remainingMs: this.endsAt === null ? null : Math.max(0, this.endsAt - now),
      current: finished || this.face === null ? null : this.face.view(),
      endReason: this.finishedValue ? this.endReasonValue : expired ? 'time' : null,
    };
  }

  tick(now: number): RushSnapshot {
    if (this.endsAt !== null && now >= this.endsAt) this.finish('time');
    return this.snapshot(now);
  }

  playMove(uci: string, now: number): RushMoveResult {
    this.tick(now);
    this.assertRunning();
    const face = this.face as RushFace;
    const expected = face.state.solverMoves[face.state.index] as string;
    const result = playPuzzleMove(face.state, uci);
    const move = result.played[face.state.played.length];
    if (result.status === 'failed') return { ...this.strike(expected), move };
    face.state = result;
    if (result.status === 'active') {
      return { ...this.result(true, false, expected), move };
    }
    this.scoreValue += pointsFor(face.puzzle.rating);
    this.solvedValue += 1;
    this.streakValue += 1;
    this.advance();
    return { ...this.result(true, true, expected), move };
  }

  skip(now: number): RushMoveResult {
    this.tick(now);
    this.assertRunning();
    const face = this.face as RushFace;
    return this.strike(face.state.solverMoves[face.state.index] ?? '');
  }

  private result(correct: boolean, solvedPuzzle: boolean, expected: string): RushMoveResult {
    return {
      correct,
      solvedPuzzle,
      finished: this.finishedValue,
      score: this.scoreValue,
      strikes: this.strikesValue,
      expected,
      endReason: this.endReasonValue,
    };
  }

  private strike(expected: string): RushMoveResult {
    this.strikesValue += 1;
    this.streakValue = 0;
    if (this.strikesValue >= 3) this.finish('strikes');
    else this.advance();
    return this.result(false, false, expected);
  }

  private advance(): void {
    this.index += 1;
    this.face = this.faceAt(this.index);
    if (this.face === null) this.finish('exhausted');
  }

  private faceAt(index: number): RushFace | null {
    const puzzle = this.prepared[index];
    return puzzle ? new RushFace(puzzle, index, startPuzzle(puzzle)) : null;
  }

  private assertRunning(): void {
    if (this.finishedValue) throw new Error(tr('training.puzzleRush.thisPuzzleRushRunHasFinished'));
  }

  private finish(reason: RushEndReason): void {
    if (this.finishedValue) return;
    this.finishedValue = true;
    this.endReasonValue = reason;
    this.face = null;
  }
}

/** Production interval driver kept separate so fake-timer tests can verify the deadline. */
export class RushTicker {
  private timer: ReturnType<typeof setInterval> | null = null;

  constructor(
    private readonly session: PuzzleRushSession,
    private readonly now: () => number,
    private readonly onTick: (snapshot: RushSnapshot) => void = () => undefined,
  ) {}

  start(): void {
    if (this.timer !== null) return;
    this.timer = setInterval(() => {
      const snapshot = this.session.tick(this.now());
      this.onTick(snapshot);
      if (snapshot.status === 'finished') this.stop();
    }, 250);
  }

  stop(): void {
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
  }
}
