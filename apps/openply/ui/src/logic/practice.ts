import { Chess } from 'chess.js';
import type {
  AppSource,
  PracticeGameInput,
  PracticeLesson,
  PracticeMiniReview,
  PracticeMoveJudgement,
  TablebaseResponse,
} from '../data/appTypes';
import { legalDests, playUci } from '../data/chessutil';
import type { Color, GameOrigin, GameResult, MoveRecord, PositionEvaluation } from '../data/types';

export interface PracticeSessionOptions {
  lesson?: PracticeLesson;
  fen?: string;
  userColor?: Color;
  rating?: number | null;
  exact?: boolean;
  startedAt?: number;
  seed?: number;
  /** Set when the session begins from a position inside an archived game. */
  origin?: GameOrigin | null;
}

/** Interactive play state. The view only renders this object and forwards board/actions to it. */
export class PracticeSession {
  readonly userColor: Color;
  readonly lesson: PracticeLesson | null;
  readonly rating: number | null;
  readonly origin: GameOrigin | null;
  judging: 'exact' | 'approximate' = 'approximate';
  feedback = '';
  moves: MoveRecord[] = [];
  awaitingOpponent = false;
  resultKept = true;
  lastJudgement: PracticeMoveJudgement | null = null;
  hintArrow: { orig: string; dest: string } | null = null;
  orientation: Color;
  review: PracticeMiniReview | null = null;

  private chess: Chess;
  private readonly initialFen: string;
  private readonly startedAt: number;
  private readonly exactRequested: boolean;
  private readonly tablebase = new Map<string, TablebaseResponse>();
  private readonly evaluations = new Map<string, PositionEvaluation>();
  private keptHistory: boolean[] = [];
  private seed: number;

  constructor(
    private readonly source: AppSource,
    options: PracticeSessionOptions,
  ) {
    this.lesson = options.lesson ?? null;
    this.initialFen = options.fen ?? options.lesson?.fen ?? new Chess().fen();
    this.chess = new Chess(this.initialFen);
    this.userColor = options.userColor ?? (this.chess.turn() === 'w' ? 'w' : 'b');
    this.rating = options.rating ?? null;
    this.origin = options.origin ?? null;
    this.exactRequested = options.exact === true && this.lesson != null;
    this.startedAt = options.startedAt ?? Date.now();
    this.seed = options.seed ?? 1;
    this.orientation = this.userColor;
  }

  async start(): Promise<void> {
    this.awaitingOpponent = this.chess.turn() !== this.userColor;
    if (this.exactRequested) {
      try {
        await this.tablebaseAt(this.fen);
        this.judging = 'exact';
        this.feedback = 'Exact Syzygy judging. The opponent chooses the longest defence.';
      } catch {
        this.judging = 'approximate';
        this.feedback = 'Tablebase unavailable. Engine judging is approximate; no result is presented as exact.';
      }
    } else {
      this.feedback = 'Engine judging is approximate. Use the goal and post-game review to guide your play.';
    }
  }

  get fen(): string {
    return this.chess.fen();
  }

  get isGameOver(): boolean {
    return this.chess.isGameOver();
  }

  get lastMove(): string | null {
    return this.moves.at(-1)?.uci ?? null;
  }

  get dests(): Map<string, string[]> {
    return legalDests(this.chess) as unknown as Map<string, string[]>;
  }

  get result(): GameResult {
    if (this.chess.isCheckmate()) return this.chess.turn() === 'w' ? '0-1' : '1-0';
    if (this.chess.isDraw()) return '1/2-1/2';
    return '*';
  }

  get succeeded(): boolean {
    if (!this.isGameOver || !this.resultKept || !this.lesson) return false;
    const userWon = (this.result === '1-0' && this.userColor === 'w') || (this.result === '0-1' && this.userColor === 'b');
    const goal = this.lesson.goal;
    if (goal.kind === 'win') return userWon;
    if (goal.kind === 'draw') return this.result === '1/2-1/2';
    if ('moves' in goal) return userWon && this.moves.length <= goal.moves * 2;
    return false;
  }

  private markApproximate(): void {
    this.judging = 'approximate';
    this.feedback = 'Tablebase unavailable. Engine judging is approximate.';
  }

  private async tablebaseAt(fen: string): Promise<TablebaseResponse> {
    const cached = this.tablebase.get(fen);
    if (cached) return cached;
    const response = await this.source.practiceTablebase(fen);
    this.tablebase.set(fen, response);
    return response;
  }

  private async analyse(fen: string): Promise<PositionEvaluation | null> {
    const cached = this.evaluations.get(fen);
    if (cached) return cached;
    if (!this.source.analysePosition) return null;
    const evaluation = await this.source.analysePosition(fen, 12);
    this.evaluations.set(fen, evaluation);
    return evaluation;
  }

  private record(uci: string, san: string, kept: boolean): void {
    this.moves.push({
      ply: this.moves.length + 1,
      san,
      uci,
      fen_after: this.fen,
      clock_ms: null,
      think_ms: null,
    });
    this.keptHistory.push(kept);
  }

  async play(uci: string): Promise<PracticeMoveJudgement | null> {
    if (this.awaitingOpponent || this.review) return null;
    const beforeFen = this.fen;
    const played = playUci(beforeFen, uci);
    if (!played) {
      this.feedback = 'That is not a legal move in this position.';
      return null;
    }
    this.hintArrow = null;
    let judgement: PracticeMoveJudgement | null = null;
    if (this.judging === 'exact' && this.lesson) {
      try {
        const before = await this.tablebaseAt(beforeFen);
        judgement = await this.source.practiceJudge(before, uci, this.lesson.goal);
        this.lastJudgement = judgement;
        this.resultKept &&= judgement.keeps_result;
        this.feedback = judgement.feedback;
      } catch {
        this.markApproximate();
      }
    }
    if (this.judging === 'approximate') {
      await this.analyse(beforeFen);
      this.feedback = `Approximate engine judging: ${played.move.san} played.`;
    }
    this.chess = played.chess;
    this.record(uci, played.move.san, judgement?.keeps_result ?? true);
    this.awaitingOpponent = !this.isGameOver;
    return judgement;
  }

  async respond(): Promise<string | null> {
    if (this.isGameOver || this.review) {
      this.awaitingOpponent = false;
      return null;
    }
    let uci: string | null = null;
    if (this.judging === 'exact') {
      try {
        const tablebase = await this.tablebaseAt(this.fen);
        uci = (await this.source.practiceBestDefence(tablebase))?.uci ?? null;
      } catch {
        this.markApproximate();
      }
    }
    if (this.judging === 'approximate') {
      uci = (await this.source.practiceChooseMove(this.fen, this.rating, this.seed++)).uci;
    }
    if (!uci) {
      this.awaitingOpponent = false;
      return null;
    }
    const played = playUci(this.fen, uci);
    if (!played) throw new Error(`The opponent returned an illegal move: ${uci}`);
    this.chess = played.chess;
    this.record(uci, played.move.san, true);
    this.awaitingOpponent = false;
    this.feedback = `${this.judging === 'exact' ? 'Longest tablebase defence' : 'Engine reply (approximate judging)'}: ${played.move.san}.`;
    return uci;
  }

  takeback(): void {
    if (this.moves.length === 0) return;
    const remove = this.chess.turn() === this.userColor && this.moves.length > 1 ? 2 : 1;
    for (let index = 0; index < remove; index += 1) {
      this.moves.pop();
      this.keptHistory.pop();
    }
    this.chess = new Chess(this.initialFen);
    for (const record of this.moves) {
      const replayed = playUci(this.fen, record.uci);
      if (!replayed) throw new Error(`Could not replay practice move ${record.uci}`);
      this.chess = replayed.chess;
    }
    this.resultKept = this.keptHistory.every(Boolean);
    this.awaitingOpponent = false;
    this.lastJudgement = null;
    this.hintArrow = null;
    this.review = null;
    this.feedback = 'Takeback complete. Try a different move.';
  }

  async hint(): Promise<void> {
    let uci: string | null = null;
    if (this.judging === 'exact') {
      try {
        uci = (await this.source.practiceBestDefence(await this.tablebaseAt(this.fen)))?.uci ?? null;
      } catch {
        this.markApproximate();
      }
    }
    if (this.judging === 'approximate') {
      uci = (await this.analyse(this.fen))?.lines[0]?.uci ?? null;
    }
    if (!uci || uci.length < 4) {
      this.feedback = 'No hint is available in this position.';
      return;
    }
    this.hintArrow = { orig: uci.slice(0, 2), dest: uci.slice(2, 4) };
    this.feedback = 'Hint shown as an arrow. Make the move when you are ready.';
  }

  flip(): void {
    this.orientation = this.orientation === 'w' ? 'b' : 'w';
  }

  async finish(): Promise<PracticeMiniReview> {
    if (this.review) return this.review;
    if (this.moves.length === 0) throw new Error('Play at least one move before requesting a review.');
    const input: PracticeGameInput = {
      initial_fen: this.initialFen,
      user_color: this.userColor,
      result: this.result,
      started_at: this.startedAt,
      moves: this.moves,
      origin: this.origin,
    };
    const review = await this.source.practiceFinish(input, [...this.evaluations.values()]);
    if (this.lesson) {
      await this.source.practiceRecordLesson(this.lesson.id, this.succeeded, this.moves.length);
    }
    this.review = review;
    this.awaitingOpponent = false;
    this.feedback = this.lesson
      ? this.succeeded
        ? 'Lesson complete. Your practice game and mini review are saved.'
        : 'Goal not met yet. Your practice game and mini review are saved.'
      : 'Practice game saved. Your mini review is ready.';
    return review;
  }
}
