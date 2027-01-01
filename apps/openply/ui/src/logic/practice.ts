import { documentLanguage, t as tr } from '../i18n';
import { gradeTrainMove, type MoveBadge } from './trainGrades';
import { Chess } from 'chess.js';
import type {
  AppSource,
  ConversionChallenge,
  EngineOpponent,
  HumanPolicySource,
  PracticeCoachFeedback,
  PracticeGameInput,
  PracticeLesson,
  PracticeMiniReview,
  PracticeMoveJudgement,
  TablebaseResponse,
} from '../data/appTypes';
import { legalDests, playUci } from '../data/chessutil';
import type { CoachNote, Color, GameOrigin, GameResult, MoveClass, MoveRecord, PositionEvaluation, Span } from '../data/types';
import type { MaiaClient } from '../maia/client';
import {
  DEFAULT_FALLBACK_CLOCK_MS,
  gradeConversionAttempt,
  type ConversionGrade,
} from './conversionChallenge';
import { PracticeClock, type PracticeClockSnapshot } from './practiceClock';

export interface PlayCoachNudge {
  ply: number;
  fenBefore: string;
  uci: string;
  san: string;
  class: MoveClass;
  epLoss: number;
  bestUci: string | null;
  bestSan: string | null;
  note: CoachNote | null;
  headlineText: string;
  whyText: string;
  hintText: string;
  hintShown: boolean;
}

export interface PracticeSessionOptions {
  lesson?: PracticeLesson;
  fen?: string;
  userColor?: Color;
  rating?: number | null;
  /** A Stockfish opponent whose strength the player set. It plays instead of Maia and `rating`. */
  opponent?: EngineOpponent | null;
  exact?: boolean;
  startedAt?: number;
  seed?: number;
  /** Set when the session begins from a position inside an archived game. */
  origin?: GameOrigin | null;
  /** Optional local Maia-2 ONNX client (falls back to Stockfish softmax when absent/uninstalled). */
  maia?: MaiaClient | null;
  /** Prefer local Maia ONNX when installed (default true for rated play). */
  useMaia?: boolean;
  /** Enable live Play Coach mode (async Stockfish + openply-coach mistake nudges). */
  coachMode?: boolean;
  /** Enable local TTS voice commentary for Play Coach nudges. */
  coachVoice?: boolean;
  /** Clock-restored conversion challenge metadata. */
  conversionChallenge?: ConversionChallenge | null;
  /** Injectable monotonic clock in ms for deterministic clock tests. */
  clockNow?: () => number;
}

/** Own moves the tablebase must have confirmed as drawing before a drawn lesson may be claimed. */
export const HELD_DRAW_MOVES = 10;

/** The name an engine opponent has in the archive. */
function engineName(strength: EngineOpponent['strength']): string {
  if (strength.kind === 'elo') return `Stockfish ${strength.value}`;
  return strength.kind === 'skill' ? `Stockfish Skill Level ${strength.value}` : 'Stockfish';
}

/** The coach's headline, which is written for English. Other languages have a sentence of their own. */
function headlineOf(note: { headline: Span[] } | null): string {
  return documentLanguage() === 'en' ? spansPlainText(note?.headline) : '';
}

function spansPlainText(spans: readonly Span[] | undefined): string {
  if (!spans || spans.length === 0) return '';
  return spans
    .map((s) => {
      if (s.kind === 'move') return s.san;
      return s.text;
    })
    .join('')
    .trim();
}

/** Interactive play state. The view only renders this object and forwards board/actions to it. */
export class PracticeSession {
  readonly userColor: Color;
  readonly lesson: PracticeLesson | null;
  readonly rating: number | null;
  readonly opponent: EngineOpponent | null;
  readonly origin: GameOrigin | null;
  readonly conversionChallenge: ConversionChallenge | null;
  readonly clock: PracticeClock | null;
  judging: 'exact' | 'approximate' = 'approximate';
  feedback = '';
  moves: MoveRecord[] = [];
  awaitingOpponent = false;
  resultKept = true;
  lastJudgement: PracticeMoveJudgement | null = null;
  hintArrow: { orig: string; dest: string } | null = null;
  orientation: Color;
  review: PracticeMiniReview | null = null;
  conversionGrade: ConversionGrade | null = null;
  flaggedColor: Color | null = null;
  drawClaimed = false;
  lastOpponentSource: HumanPolicySource | 'tablebase' | null = null;

  coachMode: boolean;
  coachVoice: boolean;
  coachChecking = false;
  coachNudge: PlayCoachNudge | null = null;
  lastCoachStatus: string | null = null;

  private chess: Chess;
  readonly initialFen: string;
  /** `initialFen` as chess.js writes it, to compare with the positions of the moves. */
  private readonly startFen: string;
  private readonly startedAt: number;
  private readonly exactRequested: boolean;
  private readonly maia: MaiaClient | null;
  private readonly useMaia: boolean;
  private readonly tablebase = new Map<string, TablebaseResponse>();
  private grade: (MoveBadge & { ply: number }) | null = null;
  private readonly evaluations = new Map<string, PositionEvaluation>();
  private keptHistory: boolean[] = [];
  private seed: number;

  constructor(
    private readonly source: AppSource,
    options: PracticeSessionOptions,
  ) {
    this.lesson = options.lesson ?? null;
    this.conversionChallenge = options.conversionChallenge ?? null;
    this.initialFen = options.fen ?? this.conversionChallenge?.fen ?? options.lesson?.fen ?? new Chess().fen();
    this.chess = new Chess(this.initialFen);
    this.startFen = this.chess.fen();
    this.userColor = options.userColor ?? this.conversionChallenge?.user_color ?? (this.chess.turn() === 'w' ? 'w' : 'b');
    this.opponent = options.opponent ?? null;
    const rating = options.rating !== undefined
      ? options.rating
      : this.conversionChallenge
        ? Math.max(800, Math.min(2200, this.conversionChallenge.opponent_rating ?? 1500))
        : null;
    const strength = this.opponent?.strength;
    this.rating = strength ? (strength.kind === 'elo' ? strength.value : null) : rating;
    this.origin = options.origin ?? this.conversionChallenge?.origin ?? null;
    this.exactRequested = options.exact === true && this.lesson != null;
    this.startedAt = options.startedAt ?? Date.now();
    this.seed = options.seed ?? 1;
    this.orientation = this.userColor;
    this.maia = options.maia ?? null;
    this.useMaia = options.useMaia !== false;
    this.coachMode = options.coachMode === true && !this.lesson && !this.conversionChallenge;
    this.coachVoice = options.coachVoice === true;

    if (this.conversionChallenge) {
      const whiteMs = this.conversionChallenge.white_clock_ms ?? DEFAULT_FALLBACK_CLOCK_MS;
      const blackMs = this.conversionChallenge.black_clock_ms ?? DEFAULT_FALLBACK_CLOCK_MS;
      this.clock = new PracticeClock({
        whiteMs,
        blackMs,
        incrementMs: this.conversionChallenge.increment_ms,
        active: this.chess.turn() === 'b' ? 'b' : 'w',
        now: options.clockNow,
      });
    } else {
      this.clock = null;
    }
  }

  async start(): Promise<void> {
    this.awaitingOpponent = this.chess.turn() !== this.userColor;
    if (this.clock && !this.awaitingOpponent) {
      this.clock.start(this.userColor);
    }
    if (this.exactRequested) {
      try {
        await this.tablebaseAt(this.fen);
        this.judging = 'exact';
        this.feedback = tr('training.practice.exactSyzygyJudgingTheOpponentChooses');
      } catch {
        this.judging = 'approximate';
        this.feedback = tr('training.practice.tablebaseUnavailableEngineJudgingIsApproximate');
      }
    } else if (this.conversionChallenge) {
      this.feedback = tr('training.practice.convertThisPositionUnderYourOriginal', { value: this.conversionChallenge.eval_before });
    } else if (this.coachMode) {
      this.feedback = tr('training.practice.playCoachActiveStockfishChecksEach');
    } else {
      this.feedback = tr('training.practice.engineJudgingIsApproximateUseThe');
    }
  }

  get fen(): string {
    return this.chess.fen();
  }

  get turn(): Color {
    return this.chess.turn() === 'b' ? 'b' : 'w';
  }

  get isGameOver(): boolean {
    return this.flaggedColor != null || this.drawClaimed || this.chess.isCheckmate() || this.isDrawnByRule;
  }

  /** Half-moves since the last capture or pawn move. */
  private get quietPlies(): number {
    return Number(this.fen.split(' ')[4]) || 0;
  }

  /** How often the position on the board has occurred. `chess` is rebuilt for every move, so it cannot tell. */
  private get occurrences(): number {
    const key = (fen: string) => fen.split(' ').slice(0, 4).join(' ');
    const now = key(this.fen);
    return [this.startFen, ...this.moves.map((move) => move.fen_after)].filter((fen) => key(fen) === now).length;
  }

  /**
   * Draws that need no claim: stalemate, too little material, the same position five times, 75
   * quiet moves. Where the player has to win, the defender claims after 50 quiet moves.
   */
  private get isDrawnByRule(): boolean {
    const mustWin = this.conversionChallenge != null || (this.lesson != null && this.lesson.goal.kind !== 'draw');
    return this.chess.isStalemate()
      || this.chess.isInsufficientMaterial()
      || this.quietPlies >= (mustWin ? 100 : 150)
      || this.occurrences >= 5;
  }

  /**
   * Own moves still to hold before a drawn lesson may be claimed, or null when that is not on
   * offer. The start is a draw already, so "the position is drawn" alone would reward giving up at
   * once. Every own move must have kept the draw by the tablebase, against its best replies.
   */
  get heldDrawMovesLeft(): number | null {
    if (this.lesson?.goal.kind !== 'draw' || this.judging !== 'exact' || !this.resultKept || this.isGameOver) return null;
    const first = this.startFen.split(' ')[1];
    const own = this.moves.filter((_, index) => (index % 2 === 0) === (first === this.userColor)).length;
    return Math.max(0, HELD_DRAW_MOVES - own);
  }

  /** Why the player may claim a draw now, or null. Only the player to move can claim. */
  get drawClaim(): 'threefold' | 'fifty' | 'held' | null {
    if (this.moves.length === 0 || this.isGameOver || this.review || this.awaitingOpponent || this.coachNudge
      || this.turn !== this.userColor) return null;
    if (this.occurrences >= 3) return 'threefold';
    if (this.quietPlies >= 100) return 'fifty';
    return this.heldDrawMovesLeft === 0 ? 'held' : null;
  }

  /** End the game as a draw, when one can be claimed. */
  claimDraw(): boolean {
    if (!this.drawClaim) return false;
    this.drawClaimed = true;
    this.clock?.pause();
    return true;
  }

  get lastMove(): string | null {
    return this.moves.at(-1)?.uci ?? null;
  }

  get dests(): Map<string, string[]> {
    return legalDests(this.chess) as unknown as Map<string, string[]>;
  }

  get result(): GameResult {
    if (this.flaggedColor === 'w') return '0-1';
    if (this.flaggedColor === 'b') return '1-0';
    if (this.chess.isCheckmate()) return this.chess.turn() === 'w' ? '0-1' : '1-0';
    if (this.drawClaimed || this.isDrawnByRule) return '1/2-1/2';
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

  /** Tick the active conversion clock; sets `flaggedColor` if a player reaches 0 ms. */
  tickClock(): PracticeClockSnapshot | null {
    if (!this.clock || this.review || this.isGameOver) return this.clock?.snapshot() ?? null;
    const snap = this.clock.tick();
    if (snap.flagged && !this.flaggedColor) {
      this.flaggedColor = snap.flagged;
      this.awaitingOpponent = false;
      this.feedback = snap.flagged === this.userColor
        ? tr('training.practice.timeExpiredYourClockHit0')
        : tr('training.practice.opponentFlaggedOnTimeYouWin');
    }
    return snap;
  }

  private markApproximate(): void {
    this.judging = 'approximate';
    this.feedback = tr('training.practice.tablebaseUnavailableEngineJudgingIsApproximateMore');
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

  private record(
    uci: string,
    san: string,
    kept: boolean,
    clockMs: number | null = null,
    thinkMs: number | null = null,
  ): void {
    this.moves.push({
      ply: this.moves.length + 1,
      san,
      uci,
      fen_after: this.fen,
      clock_ms: clockMs,
      think_ms: thinkMs,
    });
    this.keptHistory.push(kept);
  }

  /** The grade to show on the piece of the last graded move, while that piece still stands there. */
  get badge(): MoveBadge | null {
    const grade = this.grade;
    if (!grade || this.moves[grade.ply - 1]?.uci !== grade.uci) return null;
    const moved = this.moves.slice(grade.ply);
    const square = grade.uci.slice(2, 4);
    return moved.some((later) => later.uci.slice(0, 2) === square || later.uci.slice(2, 4) === square) ? null : grade;
  }

  /** Grade the player's latest move. It runs beside the game and never delays or stops it. */
  async gradeLastMove(): Promise<void> {
    const index = this.moves.length - 1;
    const move = this.moves[index];
    const before = this.moves[index - 1]?.fen_after ?? this.startFen;
    if (!move || before.split(' ')[1] !== this.userColor || this.grade?.ply === index + 1) return;
    const cls = await gradeTrainMove(this.source, before, move.uci, this.evaluations.get(before) ?? null);
    if (cls && this.moves[index] === move) this.grade = { ply: index + 1, uci: move.uci, cls };
  }

  async play(uci: string): Promise<PracticeMoveJudgement | null> {
    if (this.awaitingOpponent || this.review || this.coachNudge || this.isGameOver) return null;
    const beforeFen = this.fen;
    const played = playUci(beforeFen, uci);
    if (!played) {
      this.feedback = tr('training.practice.thatIsNotALegalMove');
      return null;
    }
    this.hintArrow = null;
    this.lastCoachStatus = null;

    let clockMs: number | null = null;
    let thinkMs: number | null = null;
    if (this.clock) {
      // Engine analysis and reply latency are machine overhead, not opponent think time.
      const committed = this.clock.commitMove(this.userColor, true);
      clockMs = committed.remainingMs;
      thinkMs = committed.thinkMs;
      if (committed.flagged) {
        this.flaggedColor = this.userColor;
        this.awaitingOpponent = false;
        this.feedback = tr('training.practice.timeExpiredYourClockHit0');
        return null;
      }
    }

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

    if (this.judging === 'approximate' && !this.coachMode) {
      // The clock is already charged, so an engine failure must not take the move back.
      try {
        await this.analyse(beforeFen);
        this.feedback = tr('training.practice.approximateEngineJudgingPlayed', { value: played.move.san });
      } catch {
        this.feedback = tr('training.practice.played', { value: played.move.san });
      }
    }

    this.chess = played.chess;
    this.record(uci, played.move.san, judgement?.keeps_result ?? true, clockMs, thinkMs);
    this.grade = null;

    if (this.coachMode && !this.isGameOver) {
      this.coachChecking = true;
      this.feedback = tr('training.practice.coachIsChecking', { value: played.move.san });
      try {
        const coachFeedback = await this.evaluateCoachMove(beforeFen, uci);
        if (coachFeedback) {
          this.grade = { ply: this.moves.length, uci, cls: coachFeedback.class };
          this.evaluations.set(coachFeedback.before_eval.fen, coachFeedback.before_eval);
          this.evaluations.set(coachFeedback.after_eval.fen, coachFeedback.after_eval);
          if (coachFeedback.is_nudge) {
            this.coachNudge = this.buildCoachNudge(beforeFen, uci, played.move.san, coachFeedback);
            this.feedback = this.coachNudge.headlineText;
            this.awaitingOpponent = false;
            return judgement;
          }
          const headline = headlineOf(coachFeedback.note);
          this.lastCoachStatus = headline || tr('training.practice.looksSolid', { value: played.move.san, value2: tr(`class.${coachFeedback.class}`) });
          this.feedback = this.lastCoachStatus;
        }
      } catch {
        // Never block play if coach evaluation fails; continue smoothly.
        this.feedback = tr('training.practice.played', { value: played.move.san });
      } finally {
        this.coachChecking = false;
      }
    }

    if (this.isGameOver && this.clock) {
      this.clock.pause();
    }
    this.awaitingOpponent = !this.isGameOver;
    return judgement;
  }

  private async evaluateCoachMove(
    beforeFen: string,
    uci: string,
  ): Promise<PracticeCoachFeedback | null> {
    const cachedBefore = this.evaluations.get(beforeFen) ?? null;
    if (this.source.practiceCoachMove) {
      return this.source.practiceCoachMove({
        fenBefore: beforeFen,
        uci,
        userColor: this.userColor,
        beforeEval: cachedBefore,
      });
    }
    // Lightweight fallback if source only exposes `analysePosition`.
    const before = cachedBefore ?? (await this.analyse(beforeFen));
    const after = await this.analyse(this.fen);
    if (!before || !after) return null;
    const scoreCp = (ev: PositionEvaluation) => {
      const s = ev.lines[0]?.score;
      if (!s) return 0;
      if (s.kind === 'mate') return s.value > 0 ? 10_000 : -10_000;
      return s.value;
    };
    const cpBefore = scoreCp(before);
    const cpAfter = -scoreCp(after); // after is opponent to move
    const drop = Math.max(0, cpBefore - cpAfter);
    const cls: MoveClass = drop >= 250 ? 'blunder' : drop >= 120 ? 'mistake' : 'good';
    const bestUci = before.lines[0]?.uci ?? null;
    const bestMove = bestUci ? playUci(beforeFen, bestUci) : null;
    return {
      class: cls,
      is_nudge: cls === 'mistake' || cls === 'blunder',
      ep_loss: Math.min(1, drop / 500),
      best_uci: bestUci,
      best_san: bestMove?.move.san ?? null,
      note: null,
      before_eval: before,
      after_eval: after,
    };
  }

  private buildCoachNudge(
    fenBefore: string,
    uci: string,
    san: string,
    feedback: PracticeCoachFeedback,
  ): PlayCoachNudge {
    const note = feedback.note;
    const label = feedback.class === 'blunder' ? tr('training.practice.aBlunder') : feedback.class === 'miss' ? tr('training.practice.aMissedChance') : tr('training.practice.aMistake');
    const headlineText = headlineOf(note) || tr('training.practice.is', { value: san, value2: label });
    const whyText = spansPlainText(note?.why) || tr('training.practice.thatMoveConcedesASubstantialAdvantage');
    const missedText = spansPlainText(note?.missed);
    const betterText = spansPlainText(note?.better);
    const hintText = missedText || betterText || (feedback.best_san ? tr('training.practice.tryInstead', { value: feedback.best_san }) : tr('training.practice.lookForAStrongerMoveThat'));
    return {
      ply: this.moves.length,
      fenBefore,
      uci,
      san,
      class: feedback.class,
      epLoss: feedback.ep_loss,
      bestUci: feedback.best_uci,
      bestSan: feedback.best_san,
      note,
      headlineText,
      whyText,
      hintText,
      hintShown: false,
    };
  }

  /** Play Coach action: undo the mistake and let the user try a different move. */
  retryCoachMove(): void {
    if (!this.coachNudge) return;
    if (this.moves.length > 0) {
      this.moves.pop();
      this.keptHistory.pop();
    }
    this.chess = new Chess(this.coachNudge.fenBefore);
    this.coachNudge = null;
    this.hintArrow = null;
    this.awaitingOpponent = false;
    this.feedback = tr('training.practice.takeAnotherLookAndTryA');
  }

  /** Play Coach action: reveal the openply-coach hint/motif and draw the best-move arrow. */
  revealCoachHint(): void {
    if (!this.coachNudge) return;
    this.coachNudge = { ...this.coachNudge, hintShown: true };
    const uci = this.coachNudge.bestUci;
    const arrow = this.coachNudge.note?.arrows[0];
    if (uci && uci.length >= 4) {
      this.hintArrow = { orig: uci.slice(0, 2), dest: uci.slice(2, 4) };
    } else if (arrow) {
      this.hintArrow = { orig: arrow.from, dest: arrow.to };
    }
  }

  /** Play Coach action: accept the move and let the opponent respond. */
  dismissCoachNudge(): void {
    if (!this.coachNudge) return;
    this.coachNudge = null;
    this.hintArrow = null;
    this.awaitingOpponent = !this.isGameOver;
    this.feedback = tr('training.practice.continuingFromYourMove');
  }

  async respond(): Promise<string | null> {
    if (this.isGameOver || this.review || this.coachNudge) {
      this.awaitingOpponent = false;
      return null;
    }
    let uci: string | null = null;
    if (this.judging === 'exact') {
      try {
        const tablebase = await this.tablebaseAt(this.fen);
        uci = (await this.source.practiceBestDefence(tablebase))?.uci ?? null;
        if (uci) this.lastOpponentSource = 'tablebase';
      } catch {
        this.markApproximate();
      }
    }
    if (this.judging === 'approximate') {
      if (this.opponent) {
        uci = (await this.source.practiceChooseMove(this.fen, null, this.seed++, this.opponent)).uci;
        this.lastOpponentSource = 'engine_fallback';
      } else if (this.useMaia && this.maia && this.rating != null && this.rating >= 800 && this.rating <= 2200) {
        const chosen = await this.maia.chooseMove(this.fen, this.rating, this.seed++, {
          fallbackSource: this.source,
        });
        uci = chosen.uci;
        this.lastOpponentSource = chosen.source;
      } else {
        uci = (await this.source.practiceChooseMove(this.fen, this.rating, this.seed++)).uci;
        this.lastOpponentSource = 'engine_fallback';
      }
    }
    if (!uci) {
      this.awaitingOpponent = false;
      return null;
    }
    const opponentColor: Color = this.userColor === 'w' ? 'b' : 'w';
    let clockMs: number | null = null;
    let thinkMs: number | null = null;
    if (this.clock) {
      const committed = this.clock.commitMove(opponentColor);
      clockMs = committed.remainingMs;
      thinkMs = committed.thinkMs;
      if (committed.flagged) {
        this.flaggedColor = opponentColor;
        this.awaitingOpponent = false;
        this.feedback = tr('training.practice.opponentFlaggedOnTimeYouWin');
        return null;
      }
    }
    const played = playUci(this.fen, uci);
    if (!played) throw new Error(tr('training.practice.theOpponentReturnedAnIllegalMove', { value: uci }));
    this.chess = played.chess;
    this.record(uci, played.move.san, true, clockMs, thinkMs);
    if (!this.isGameOver) this.clock?.start(this.userColor);
    this.awaitingOpponent = false;
    const actor = this.judging === 'exact'
      ? tr('training.practice.longestTablebaseDefence')
      : this.lastOpponentSource === 'maia_onnx' || this.lastOpponentSource === 'mock_policy'
        ? `Maia-2 (${this.rating ?? 1500})`
        : tr('training.practice.engineReplyApproximateJudging');
    this.feedback = `${actor}: ${played.move.san}.`;
    return uci;
  }

  takeback(): void {
    if (this.moves.length === 0) return;
    if (this.coachNudge) {
      this.retryCoachMove();
      return;
    }
    const userToMove = this.chess.turn() === this.userColor;
    // Only the opponent's first move is on the board: there is no move of the user to take back.
    if (userToMove && this.moves.length === 1) return;
    const remove = userToMove ? 2 : 1;
    for (let index = 0; index < remove; index += 1) {
      this.moves.pop();
      this.keptHistory.pop();
    }
    this.chess = new Chess(this.initialFen);
    for (const record of this.moves) {
      const replayed = playUci(this.fen, record.uci);
      if (!replayed) throw new Error(tr('training.practice.couldNotReplayPracticeMove', { value: record.uci }));
      this.chess = replayed.chess;
    }
    this.resultKept = this.keptHistory.every(Boolean);
    this.drawClaimed = false;
    this.awaitingOpponent = false;
    this.lastJudgement = null;
    this.hintArrow = null;
    this.coachNudge = null;
    this.review = null;
    this.conversionGrade = null;
    this.feedback = tr('training.practice.takebackCompleteTryADifferentMove');
  }

  async hint(): Promise<void> {
    if (this.coachNudge) {
      this.revealCoachHint();
      return;
    }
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
      this.feedback = tr('training.practice.noHintIsAvailableInThis');
      return;
    }
    this.hintArrow = { orig: uci.slice(0, 2), dest: uci.slice(2, 4) };
    this.feedback = tr('training.practice.hintShownAsAnArrowMake');
  }

  flip(): void {
    this.orientation = this.orientation === 'w' ? 'b' : 'w';
  }

  private finishing: Promise<PracticeMiniReview> | null = null;

  async finish(): Promise<PracticeMiniReview> {
    if (this.review) return this.review;
    return this.finishing ??= this.saveReview().finally(() => { this.finishing = null; });
  }

  private async saveReview(): Promise<PracticeMiniReview> {
    if (this.moves.length === 0 && !this.flaggedColor) {
      throw new Error(tr('training.practice.playAtLeastOneMoveBefore'));
    }
    this.clock?.pause();
    const opponentName = this.lastOpponentSource === 'maia_onnx' || this.lastOpponentSource === 'mock_policy'
      ? `Maia-2 ${this.rating ?? 1500}`
      : this.opponent
        ? engineName(this.opponent.strength)
        : this.rating != null
          ? `Stockfish ${this.rating}`
          : 'OpenPly Engine';

    const input: PracticeGameInput = {
      initial_fen: this.initialFen,
      user_color: this.userColor,
      result: this.result,
      started_at: this.startedAt,
      moves: this.moves,
      origin: this.origin,
      opponent_name: opponentName,
      opponent_rating: this.rating,
      time_control: this.conversionChallenge
        ? {
            raw: this.conversionChallenge.time_control_raw || '-',
            initial_ms: Math.max(
              this.conversionChallenge.white_clock_ms ?? 0,
              this.conversionChallenge.black_clock_ms ?? 0,
            ),
            increment_ms: this.conversionChallenge.increment_ms,
            delay_ms: 0,
            delay_kind: 'none',
            periods: [],
            daily_seconds_per_move: null,
            speed: null,
            speed_origin: 'derived',
          }
        : null,
    };
    const review = await this.source.practiceFinish(input, [...this.evaluations.values()]);
    if (this.lesson) {
      await this.source.practiceRecordLesson(this.lesson.id, this.succeeded, this.moves.length);
    }
    this.review = review;
    this.awaitingOpponent = false;
    this.coachNudge = null;

    if (this.conversionChallenge) {
      const userMovesPlayed = this.moves.filter((_, idx) => {
        const startTurn = this.initialFen.split(' ')[1] === 'b' ? 'b' : 'w';
        const mover: Color = idx % 2 === 0 ? startTurn : (startTurn === 'w' ? 'b' : 'w');
        return mover === this.userColor;
      }).length;
      this.conversionGrade = gradeConversionAttempt({
        userColor: this.userColor,
        result: this.result,
        flaggedColor: this.flaggedColor,
        finalUserClockMs: this.clock ? this.clock.remainingFor(this.userColor) : null,
        miniReview: review,
        userMovesPlayed,
      });
      this.feedback = this.conversionGrade.summary;
    } else {
      this.feedback = this.lesson
        ? this.succeeded
          ? tr('training.practice.lessonCompleteYourPracticeGameAnd')
          : tr('training.practice.goalNotMetYetYourPractice')
        : tr('training.practice.practiceGameSavedYourMiniReview');
    }
    return review;
  }
}
