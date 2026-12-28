import { Chess } from 'chess.js';
import type {
  ConversionChallenge,
  EngineOpponent,
  EngineStrength,
  HumanMovePrediction,
  LessonProgress,
  OpeningRepertoire,
  PracticeCategoryMastery,
  PracticeCoachFeedback,
  PracticeCoachMoveInput,
  PracticeGameInput,
  RepertoireReply,
  PracticeLesson,
  PracticeMiniReview,
  PracticeMoveChoice,
  PracticeMoveJudgement,
  PracticeOverview,
  RepertoireMoveStat,
  ReviewItem,
  ReviewSchedule,
  TablebaseMove,
  TablebaseResponse,
} from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { Color, Game, GameAnalysis, GameResult, MoveRecord } from '../data/types';
import { extractConversionChallenges } from './conversionChallenge';
import { repertoireKey } from './practiceRepertoire';
import { createMockMaiaPolicy, decodeLegalMoves, eloCategory, encodePosition } from '../maia/codec';

const lesson = (id: string, category: string, title: string, fen: string, goal: PracticeLesson['goal'], text: string): PracticeLesson => ({
  id,
  category,
  title,
  fen,
  goal,
  lesson: text,
  success_check: goal.kind === 'draw' ? 'Hold the draw.' : goal.kind === 'mate_in' ? `Mate in ${goal.moves}.` : 'Win the position.',
});

export const PREVIEW_LESSONS: PracticeLesson[] = [
  lesson('mate-in-one', 'basic_mates', 'Mate in one', '7k/8/5KQ1/8/8/8/8/8 w - - 0 1', { kind: 'mate_in', moves: 1 }, 'Cover g7 with support from your king.'),
  lesson('king-queen-mate', 'basic_mates', 'King and queen mate', '8/8/8/8/8/5k2/8/Q5K1 w - - 0 1', { kind: 'win' }, 'Shrink the box, then bring your king.'),
  lesson('king-rook-mate', 'basic_mates', 'King and rook mate', '8/8/8/8/8/5k2/8/R5K1 w - - 0 1', { kind: 'win' }, 'Build a box with the rook and shrink it safely.'),
  lesson('two-bishops-mate', 'basic_mates', 'Two bishops mate', '8/8/8/8/8/5k2/8/BB5K w - - 0 1', { kind: 'win' }, 'Keep the bishops on adjacent diagonals.'),
  lesson('bishop-knight-mate', 'basic_mates', 'Bishop and knight mate', '8/8/8/8/8/5k2/8/BN5K w - - 0 1', { kind: 'win' }, 'Drive to a corner of your bishop colour.'),
  lesson('opposition', 'pawn_endings', 'Hold the opposition', '8/8/8/3k4/8/3K4/3P4/8 w - - 0 1', { kind: 'draw' }, 'Use waiting moves to keep the draw.'),
  lesson('key-squares', 'pawn_endings', 'Take the key squares', '8/3k4/8/3K4/8/3P4/8/8 w - - 0 1', { kind: 'win' }, 'Lead with the king and escort the pawn.'),
  lesson('outside-passed-pawn', 'pawn_endings', 'Outside passed pawn', '8/8/8/3k4/8/3K1P2/6P1/8 w - - 0 1', { kind: 'win' }, 'Use the distant pawn as a decoy.'),
  lesson('square-of-the-pawn', 'pawn_endings', 'Square of the pawn', 'k7/8/8/8/8/8/3KP3/8 w - - 0 1', { kind: 'win' }, 'Race when the king cannot enter the square.'),
  lesson('pawn-breakthrough', 'pawn_endings', 'Pawn breakthrough', '8/pp6/8/PPP5/8/5k2/8/6K1 w - - 0 1', { kind: 'win' }, 'Sacrifice to split the defenders.'),
  lesson('lucena', 'rook_endings', 'Lucena: build a bridge', '3K4/3P1k2/8/8/8/8/2r5/3R4 w - - 0 1', { kind: 'win' }, 'Build a bridge against the checks.'),
  lesson('philidor', 'rook_endings', 'Philidor: sixth-rank defence', '6k1/R7/1r6/4P1K1/8/8/8/8 b - - 0 1', { kind: 'draw' }, 'Blockade, then check from behind.'),
  lesson('vancura', 'rook_endings', 'Vancura: side checks', '8/8/8/R6k/8/6P1/6K1/1r6 b - - 0 1', { kind: 'draw' }, 'Check from the side at a distance.'),
  lesson('cutting-king-off', 'rook_endings', 'Cut the king off', '8/8/8/8/8/4k3/8/R3K2R w - - 0 1', { kind: 'win' }, 'Make the cut before bringing your king.'),
  lesson('wrong-coloured-bishop', 'minor_piece_endings', 'Wrong-coloured bishop', '7k/7P/8/8/8/8/3B4/6K1 w - - 0 1', { kind: 'draw' }, 'The bishop cannot control the promotion square.'),
  lesson('knight-against-pawn', 'minor_piece_endings', 'Knight against a pawn', '8/8/8/8/3k4/8/3p4/3K1N2 w - - 0 1', { kind: 'draw' }, 'Eliminate the last pawn.'),
  lesson('queen-against-pawn', 'queen_endings', 'Queen against a seventh-rank pawn', '8/8/8/8/8/3k4/3p4/Q5K1 w - - 0 1', { kind: 'win' }, 'Force the king in front of its pawn.'),
];

const KR_FEN = '8/8/8/8/8/5k2/8/R5K1 w - - 0 1';
const KR_MOVES: TablebaseMove[] = [
  { uci: 'a1e1', san: 'Re1', category: 'loss', dtm: -24, dtz: -24, checkmate: false },
  { uci: 'a1a2', san: 'Ra2', category: 'draw', dtm: 0, dtz: 0, checkmate: false },
];
const FIXTURES = new Map<string, TablebaseResponse>([
  [KR_FEN, { category: 'win', dtm: 25, dtz: 25, checkmate: false, stalemate: false, insufficient_material: false, moves: KR_MOVES }],
  ['7k/8/5KQ1/8/8/8/8/8 w - - 0 1', { category: 'win', dtm: 1, dtz: 1, checkmate: false, stalemate: false, insufficient_material: false, moves: [{ uci: 'g6g7', san: 'Qg7#', category: 'loss', dtm: null, dtz: -1, checkmate: true }] }],
]);

function magnitude(value: number | null): number | null {
  return value == null ? null : Math.abs(value);
}

function pliesToMate(move: TablebaseMove): number | null {
  return move.checkmate ? 0 : magnitude(move.dtm);
}

/** Categories belong to the side to move after the move. Mirrors `result_rank` in tablebase.rs. */
const RESULT_RANK = ['win', 'cursed-win', 'draw', 'blessed-loss', 'loss'];
function resultRank(move: TablebaseMove): number {
  return move.checkmate ? 4 : RESULT_RANK.indexOf(move.category);
}
function isDrawn(move: TablebaseMove): boolean {
  const rank = resultRank(move);
  return rank >= 1 && rank <= 3;
}

/** The better result first, then the fastest win or the longest defence. Mirrors `best_of` in tablebase.rs. */
function bestOf(candidates: TablebaseMove[]): TablebaseMove | null {
  const rank = Math.max(...candidates.map(resultRank));
  if (rank < 0) return null;
  const tied = candidates.filter((move) => resultRank(move) === rank);
  if (rank === 2) return tied[0] ?? null;
  const byMate = tied.every((move) => pliesToMate(move) !== null);
  const key = (plies: number | null) => plies === null ? 1_000_000 : rank > 2 ? plies : -plies;
  const distance = (move: TablebaseMove) => key(byMate || move.checkmate ? pliesToMate(move) : magnitude(move.dtz));
  return [...tied].sort((a, b) =>
    distance(a) - distance(b) || key(magnitude(a.dtz)) - key(magnitude(b.dtz)) || a.uci.localeCompare(b.uci),
  )[0] ?? null;
}

function bestDefence(before: TablebaseResponse): TablebaseMove | null {
  if (before.category === 'loss') return bestOf(before.moves.filter((move) => resultRank(move) === 0));
  if (['draw', 'blessed-loss', 'cursed-win'].includes(before.category)) return bestOf(before.moves.filter(isDrawn));
  return bestOf(before.moves.filter((move) => resultRank(move) === 4));
}

function scheduleReview(previous: ReviewSchedule | undefined, correct: boolean, now: number): ReviewSchedule {
  const current = previous ?? { due_at: now, interval_days: 0, ease: 2.5, repetitions: 0, lapses: 0 };
  if (!correct) return { due_at: now + 600_000, interval_days: 0, ease: Math.max(1.3, current.ease - 0.2), repetitions: 0, lapses: current.lapses + 1 };
  const days = current.repetitions === 0 ? 1 : current.repetitions === 1 ? 3 : Math.ceil(Math.max(1, current.interval_days) * current.ease);
  return { due_at: now + days * 86_400_000, interval_days: days, ease: current.ease + 0.02, repetitions: current.repetitions + 1, lapses: current.lapses };
}

export const MAX_REPERTOIRE_NAME_LEN = 80;

export function validateRepertoireName(name: string): string {
  const trimmed = name.trim();
  if (!trimmed) throw new Error('repertoire name cannot be empty');
  if ([...trimmed].length > MAX_REPERTOIRE_NAME_LEN) {
    throw new Error(`repertoire name must be ${MAX_REPERTOIRE_NAME_LEN} characters or fewer`);
  }
  return trimmed;
}

/** Browser-only stand-in. Desktop verification always uses TauriSource, never this class. */
export class PracticePreviewStore {
  private enabled = false;
  private seededRepertoires = false;
  private readonly progress = new Map<string, LessonProgress>();
  private readonly repertoires = new Map<string, OpeningRepertoire>();
  private readonly reviews = new Map<string, ReviewSchedule>();
  private readonly tablebaseCache = new Map(FIXTURES);

  constructor(
    private readonly games: () => Promise<Game[]>,
    private readonly analysedGames?: () => Promise<Array<{ game: Game; analysis: GameAnalysis | null }>>,
    private readonly saveGame?: (game: Game) => void | Promise<void>,
  ) {}

  async practiceLessons(): Promise<PracticeLesson[]> {
    return PREVIEW_LESSONS;
  }

  async practiceOverview(): Promise<PracticeOverview> {
    const progress = [...this.progress.values()];
    const categories: PracticeCategoryMastery[] = [...new Set(PREVIEW_LESSONS.map((lesson) => lesson.category))].map((category) => {
      const lessons = PREVIEW_LESSONS.filter((lesson) => lesson.category === category);
      const relevant = lessons.map((lesson) => this.progress.get(lesson.id)).filter((item): item is LessonProgress => !!item);
      const completed = relevant.filter((item) => item.completions > 0).length;
      const attempts = relevant.reduce((sum, item) => sum + item.attempts, 0);
      const completions = relevant.reduce((sum, item) => sum + item.completions, 0);
      return {
        category,
        lessons: lessons.length,
        completed,
        attempts,
        completions,
        mastery: 100 * (0.6 * completed / lessons.length + 0.4 * (attempts ? completions / attempts : 0)),
      };
    });
    return { progress, categories, current_streak: Math.max(0, ...progress.map((item) => item.current_streak)) };
  }

  async practiceTablebase(fen: string): Promise<TablebaseResponse> {
    const cached = this.tablebaseCache.get(fen);
    if (cached) return cached;
    if (!this.enabled) throw new Error('Network judging is off. Only the FEN is sent when you enable it.');
    const response = await fetch(`https://tablebase.lichess.ovh/standard?fen=${encodeURIComponent(fen)}`);
    if (!response.ok) throw new Error(`Tablebase returned HTTP ${response.status}`);
    const parsed = await response.json() as TablebaseResponse;
    this.tablebaseCache.set(fen, parsed);
    return parsed;
  }

  async practiceJudge(before: TablebaseResponse, uci: string, goal: PracticeLesson['goal']): Promise<PracticeMoveJudgement> {
    const played = before.moves.find((move) => move.uci === uci);
    if (!played) throw new Error('Illegal tablebase move');
    const keeps = goal.kind === 'draw' ? isDrawn(played) : resultRank(played) === 4;
    const best = bestDefence({ ...before, category: goal.kind === 'draw' ? 'draw' : 'win' });
    // As in tablebase.rs: a best move chosen by DTZ says nothing about the fastest mate.
    const byMate = !!best && (best.checkmate
      || before.moves.every((move) => resultRank(move) !== resultRank(best) || pliesToMate(move) !== null));
    const cost = (distance: (move: TablebaseMove) => number | null) => {
      const from = best && resultRank(best) === resultRank(played) ? distance(best) : null;
      const to = distance(played);
      return from === null || to === null ? null : Math.max(0, to - from);
    };
    return {
      uci,
      san: played.san,
      keeps_result: keeps,
      best_uci: best?.uci ?? null,
      best_san: best?.san ?? null,
      drawing_move: isDrawn(played) ? played.san : null,
      dtm_cost: byMate ? cost(pliesToMate) : null,
      dtz_cost: cost((move) => magnitude(move.dtz)),
      feedback: keeps ? `${played.san} keeps the required result.` : goal.kind === 'draw' ? `${played.san} throws away the draw. ${best?.san ?? ''} holds it.` : isDrawn(played) ? `${played.san} throws away the win. ${best?.san ?? ''} keeps it.` : `${played.san} loses the position. ${best?.san ?? ''} keeps the win.`,
    };
  }

  async practiceBestDefence(before: TablebaseResponse): Promise<TablebaseMove | null> {
    return bestDefence(before);
  }

  async practiceTablebaseEnabled(): Promise<boolean> {
    return this.enabled;
  }

  async practiceSetTablebase(enabled: boolean): Promise<boolean> {
    this.enabled = enabled;
    return this.enabled;
  }

  async practiceRecordLesson(lessonId: string, succeeded: boolean, plies: number): Promise<LessonProgress> {
    const previous = this.progress.get(lessonId);
    const bestPlies = succeeded && previous?.best_result ? Math.min(plies, Number(previous.best_result.split(' ')[0])) : plies;
    const next: LessonProgress = {
      lesson_id: lessonId,
      attempts: (previous?.attempts ?? 0) + 1,
      completions: (previous?.completions ?? 0) + Number(succeeded),
      best_result: succeeded ? `${bestPlies} plies` : (previous?.best_result ?? null),
      current_streak: succeeded ? (previous?.current_streak ?? 0) + 1 : 0,
      best_streak: Math.max(previous?.best_streak ?? 0, succeeded ? (previous?.current_streak ?? 0) + 1 : 0),
      last_played_at: Date.now(),
      last_completed_at: succeeded ? Date.now() : (previous?.last_completed_at ?? null),
    };
    this.progress.set(lessonId, next);
    return next;
  }

  private buildRepertoire(name: string, color: Color, source: string, games: Game[], maxPlies: number): OpeningRepertoire {
    const positions = new Map<string, Map<string, RepertoireMoveStat>>();
    for (const game of games) {
      let chess = new Chess(game.initial_fen || undefined);
      const outcome = game.result === '1/2-1/2' ? 'draw' : game.result === '*' ? 'unknown' : (game.result === '1-0') === (color === 'w') ? 'win' : 'loss';
      if (outcome === 'unknown' && source !== 'pgn') continue;
      for (const record of game.moves.slice(0, maxPlies)) {
        const key = repertoireKey(chess.fen());
        const played = playUci(chess.fen(), record.uci);
        if (!played) break;
        const byMove = positions.get(key) ?? new Map<string, RepertoireMoveStat>();
        const stat = byMove.get(record.uci) ?? { uci: record.uci, san: record.san, games: 0, wins: 0, draws: 0, losses: 0, book_weight: 0 };
        if (outcome === 'unknown') stat.book_weight += 1;
        else stat.games += 1;
        if (outcome === 'win') stat.wins += 1;
        else if (outcome === 'draw') stat.draws += 1;
        else if (outcome === 'loss') stat.losses += 1;
        byMove.set(record.uci, stat);
        positions.set(key, byMove);
        chess = played.chess;
      }
    }
    return {
      // Like the desktop app: each colour has a repertoire of its own.
      id: `repertoire:${source}:${color === 'w' ? 'W' : 'B'}:${name.toLowerCase().replace(/\s+/g, '-')}`,
      name,
      color,
      source,
      max_plies: maxPlies,
      updated_at: Date.now(),
      positions: [...positions].map(([fen, moves]) => ({
        fen,
        moves: [...moves.values()].sort((a, b) =>
          (b.games + b.book_weight) - (a.games + a.book_weight) || a.uci.localeCompare(b.uci),
        ),
      })),
    };
  }

  async practiceMineRepertoire(name: string, color: Color, maxPlies: number): Promise<OpeningRepertoire> {
    this.seededRepertoires = true;
    const repertoire = this.buildRepertoire(name, color, 'games', await this.games(), maxPlies);
    this.refreshRepertoire(repertoire);
    return repertoire;
  }

  async practiceImportRepertoire(name: string, color: Color, pgn: string, maxPlies: number): Promise<OpeningRepertoire> {
    this.seededRepertoires = true;
    const games = pgn.trim().split(/\r?\n(?=\[Event\s+")/i).map((text) => {
      const chess = new Chess();
      chess.loadPgn(text);
      const history = chess.history({ verbose: true });
      const moves: MoveRecord[] = history.map((move, index) => ({
        ply: index + 1, san: move.san, uci: `${move.from}${move.to}${move.promotion ?? ''}`,
        fen_after: move.after, clock_ms: null, think_ms: null,
      }));
      return {
        initial_fen: history[0]?.before ?? chess.fen(),
        result: (chess.getHeaders()['Result'] ?? '*') as GameResult,
        moves,
      } as Game;
    });
    const repertoire = this.buildRepertoire(name, color, 'pgn', games, maxPlies);
    // Like the desktop import: a study whose lines all share a custom start keeps that start.
    const first = games[0]?.initial_fen;
    if (first && first !== new Chess().fen() && games.every((game) => game.initial_fen === first)) {
      repertoire.initial_fen = first;
    }
    this.refreshRepertoire(repertoire);
    return repertoire;
  }

  /** Like the desktop: the same name is refreshed, a renamed repertoire under the id is kept. */
  private refreshRepertoire(repertoire: OpeningRepertoire): void {
    const key = repertoire.name.trim().toLowerCase();
    const same = [...this.repertoires.values()].find((saved) =>
      saved.color === repertoire.color && saved.source === repertoire.source && saved.name.trim().toLowerCase() === key);
    const base = repertoire.id;
    if (same) repertoire.id = same.id;
    else for (let number = 2; this.repertoires.has(repertoire.id); number++) repertoire.id = `${base}:${number}`;
    this.repertoires.set(repertoire.id, repertoire);
  }

  async practiceRepertoires(): Promise<OpeningRepertoire[]> {
    if (!this.seededRepertoires) {
      this.seededRepertoires = true;
      if (this.repertoires.size === 0) {
        await this.practiceImportRepertoire('Preview main line', 'w', '[Event "Preview"]\n[Result "1-0"]\n\n1. e4 e5 2. Nf3 Nc6 1-0', 12);
      }
    }
    return [...this.repertoires.values()];
  }

  async practiceRenameRepertoire(repertoireId: string, name: string): Promise<OpeningRepertoire> {
    const trimmed = validateRepertoireName(name);
    const repertoire = this.repertoires.get(repertoireId);
    if (!repertoire) throw new Error(`unknown repertoire ${repertoireId}`);
    const key = trimmed.toLowerCase();
    for (const other of this.repertoires.values()) {
      if (other.id !== repertoireId && other.color === repertoire.color && other.name.trim().toLowerCase() === key) {
        throw new Error('a repertoire with that name already exists for this colour');
      }
    }
    const updated: OpeningRepertoire = { ...repertoire, name: trimmed };
    this.repertoires.set(repertoireId, updated);
    return updated;
  }

  async practiceDeleteRepertoire(repertoireId: string): Promise<boolean> {
    const prefix = `${repertoireId}|`;
    for (const key of [...this.reviews.keys()]) {
      if (key.startsWith(prefix)) this.reviews.delete(key);
    }
    return this.repertoires.delete(repertoireId);
  }

  async practiceAddRepertoireReply(input: RepertoireReply): Promise<void> {
    const rep = this.repertoires.get(input.repertoire_id);
    if (!rep) throw new Error('Repertoire not found');
    const before = new Chess(input.fen_before);
    const key = repertoireKey(before.fen());
    if (before.turn() === rep.color || !rep.positions.some(p => p.fen === key)
      || input.deviation_ply < 1 || input.deviation_ply > rep.max_plies) {
      throw new Error('Expected a known opponent position');
    }
    const opponent = playUci(before.fen(), input.played_uci);
    const reply = opponent && playUci(opponent.chess.fen(), input.reply_uci);
    if (!opponent || !reply) throw new Error('Illegal repertoire move');
    for (const { move } of [opponent, reply]) {
      const fen = repertoireKey(move.before);
      let pos = rep.positions.find(p => p.fen === fen);
      if (!pos) {
        pos = { fen, moves: [] };
        rep.positions.push(pos);
      }
      if (!pos.moves.some(m => m.uci === move.lan)) {
        pos.moves.push({ san: move.san, uci: move.lan, games: 0, wins: 0, losses: 0, draws: 0, book_weight: 1 });
      }
    }
    rep.max_plies = Math.max(rep.max_plies, input.deviation_ply + 1);
    rep.updated_at = Date.now();
  }

  async practiceOpeningStats(repertoireId: string, fen: string): Promise<RepertoireMoveStat[]> {
    const key = repertoireKey(fen);
    return this.repertoires.get(repertoireId)?.positions.find((position) => position.fen === key)?.moves ?? [];
  }

  async practiceReviewMove(repertoireId: string, fen: string, uci: string, correct: boolean): Promise<ReviewSchedule> {
    if (!this.repertoires.has(repertoireId)) throw new Error(`unknown repertoire ${repertoireId}`);
    const key = `${repertoireId}|${repertoireKey(fen)}|${uci}`;
    const next = scheduleReview(this.reviews.get(key), correct, Date.now());
    this.reviews.set(key, next);
    return next;
  }

  async practiceDueReviews(repertoireId: string): Promise<ReviewItem[]> {
    const now = Date.now();
    const due: ReviewItem[] = [];
    for (const [key, schedule] of this.reviews) {
      const [id, fen, uci] = key.split('|');
      if (id === repertoireId && schedule.due_at <= now && fen && uci) due.push({ fen, uci, schedule });
    }
    return due;
  }

  /** The ranges Stockfish reports. */
  async practiceEngineStrength(): Promise<EngineStrength> {
    return { elo: [1320, 3190], skill: [0, 20] };
  }

  async practiceChooseMove(fen: string, ratingWanted: number | null, seed: number, opponent?: EngineOpponent | null): Promise<PracticeMoveChoice> {
    // The preview has no engine: a strength the player set only picks from the same list.
    const rating = opponent ? (opponent.strength.kind === 'elo' ? opponent.strength.value : null) : ratingWanted;
    const chess = new Chess(fen);
    const moves = chess.moves({ verbose: true });
    if (moves.length === 0) throw new Error('No legal move');
    const preferred = [...moves].sort((a, b) => {
      const score = (move: typeof a) => ['e2e4', 'd2d4', 'g1f3', 'c2c4'].includes(`${move.from}${move.to}`) ? -1 : 0;
      return score(a) - score(b) || `${a.from}${a.to}`.localeCompare(`${b.from}${b.to}`);
    });
    const index = rating == null ? 0 : Math.min(preferred.length - 1, Math.floor((1 - Math.max(400, Math.min(2800, rating)) / 2800) * preferred.length + seed) % preferred.length);
    return { uci: `${preferred[index]!.from}${preferred[index]!.to}${preferred[index]!.promotion ?? ''}`, probabilities: preferred.map((_, i) => i === index ? 1 : 0) };
  }

  async practiceFromGame(gameId: string, ply: number): Promise<PracticeGameInput> {
    const game = (await this.games()).find((candidate) => candidate.id === gameId);
    if (!game) throw new Error('Game not found');
    let chess = new Chess(game.initial_fen || undefined);
    for (const record of game.moves.slice(0, ply)) {
      const played = playUci(chess.fen(), record.uci);
      if (!played) throw new Error('Illegal archived move');
      chess = played.chess;
    }
    return {
      initial_fen: chess.fen(),
      user_color: game.user_color ?? chess.turn(),
      result: '*',
      started_at: Date.now(),
      moves: [],
      origin: {
        game_id: game.id,
        ply,
        label: `${game.white.name} vs ${game.black.name}`,
        short_label:
          game.user_color === 'w' ? game.black.name : game.user_color === 'b' ? game.white.name : null,
      },
    };
  }

  async practiceFinish(input: PracticeGameInput, _evaluations: unknown): Promise<PracticeMiniReview> {
    const gameId = `practice:preview:${input.started_at}`;
    const initialFen = input.initial_fen.trim() || new Chess().fen();
    let fen = initialFen;
    const moves: MoveRecord[] = input.moves.map((record, index) => {
      const played = playUci(fen, record.uci);
      if (!played) throw new Error(`Illegal practice move: ${record.uci}`);
      fen = played.chess.fen();
      return {
        ply: index + 1,
        san: played.move.san,
        uci: record.uci,
        fen_after: fen,
        clock_ms: record.clock_ms ?? null,
        think_ms: record.think_ms ?? null,
      };
    });
    const final = new Chess(fen);
    const result: GameResult = input.result !== '*'
      ? input.result
      : final.isCheckmate()
        ? (final.turn() === 'w' ? '0-1' : '1-0')
        : final.isDraw() ? '1/2-1/2' : '*';
    const you = { name: 'You', rating: null, title: null };
    const opponent = {
      name: input.opponent_name ?? 'OpenPly Engine',
      rating: input.opponent_rating ?? null,
      title: null,
    };
    await this.saveGame?.({
      id: gameId,
      platform: 'practice',
      external_id: null,
      url: null,
      white: input.user_color === 'w' ? you : opponent,
      black: input.user_color === 'b' ? you : opponent,
      user_color: input.user_color,
      result,
      termination: 'Practice session',
      time_control: input.time_control ?? {
        raw: '-',
        initial_ms: 0,
        increment_ms: 0,
        delay_ms: 0,
        delay_kind: 'none',
        periods: [],
        daily_seconds_per_move: null,
        speed: null,
        speed_origin: 'derived',
      },
      rated: false,
      started_at: input.started_at,
      initial_fen: initialFen,
      moves,
      opening: null,
      origin: input.origin ?? null,
      favourite: false,
      tags: ['practice'],
    });
    return { game_id: gameId, accuracy: 90, mistakes: [], analysis: null as never };
  }

  async practicePredictHumanMoves(fen: string, targetElo: number): Promise<HumanMovePrediction> {
    const policy = createMockMaiaPolicy();
    const encoded = encodePosition(fen);
    const { logits, value } = policy.evaluate(encoded, eloCategory(targetElo), eloCategory(targetElo));
    return decodeLegalMoves(logits, value, fen, targetElo, 'engine_fallback');
  }

  async practiceCoachMove(input: PracticeCoachMoveInput): Promise<PracticeCoachFeedback> {
    const played = playUci(input.fenBefore, input.uci);
    if (!played) throw new Error(`Illegal move: ${input.uci}`);
    const chessBefore = new Chess(input.fenBefore);
    const legal = chessBefore.moves({ verbose: true });
    const best = legal.find((m) => m.captured) ?? legal[0];
    const bestUci = best ? `${best.from}${best.to}${best.promotion ?? ''}` : null;
    const bestSan = best?.san ?? null;
    const firstScore = input.beforeEval?.lines[0]?.score;
    const beforeCp = firstScore && firstScore.kind === 'cp' ? firstScore.value : 20;
    // Detect obvious hanging-piece/material drops in preview mode so Play Coach nudges work offline.
    const pieceVal: Record<string, number> = { p: 100, n: 320, b: 330, r: 500, q: 900, k: 0 };
    const matScore = (c: Chess, side: Color) =>
      c.board().flat().reduce((sum, sq) => sum + (sq ? (sq.color === side ? 1 : -1) * (pieceVal[sq.type] ?? 0) : 0), 0);
    const oppReplies = played.chess.moves({ verbose: true });
    const worstOppCapture = oppReplies.reduce((max, r) => Math.max(max, r.captured ? (pieceVal[r.captured] ?? 0) : 0), 0);
    const deltaCp = (matScore(played.chess, input.userColor) - matScore(chessBefore, input.userColor)) - worstOppCapture;
    const isBlunder = deltaCp <= -250;
    const isMistake = !isBlunder && deltaCp <= -120;
    const cls = isBlunder ? 'blunder' : isMistake ? 'mistake' : bestUci === input.uci ? 'best' : 'good';
    const epLoss = isBlunder ? 0.28 : isMistake ? 0.14 : 0.02;
    const afterCp = beforeCp + deltaCp;
    return {
      class: cls,
      is_nudge: isBlunder || isMistake,
      ep_loss: epLoss,
      best_uci: bestUci,
      best_san: bestSan,
      note: isBlunder || isMistake
        ? {
            ply: 1,
            class: cls,
            headline: [{ kind: 'text', text: `${played.move.san} is a ${cls}.` }],
            why: [{ kind: 'text', text: worstOppCapture >= 300 ? `It leaves material en prise to your opponent's capture.` : `It drops significant advantage compared to the strongest continuation.` }],
            better: bestSan && bestUci ? [{ kind: 'text', text: 'Consider ' }, { kind: 'move', san: bestSan, uci: bestUci }, { kind: 'text', text: ' instead.' }] : [],
            time: [],
            deeper: [],
            arrows: bestUci ? [{ from: bestUci.slice(0, 2), to: bestUci.slice(2, 4), color: 'green' }] : [],
            buttons: [],
            retry_available: true,
          }
        : null,
      before_eval: input.beforeEval ?? {
        fen: input.fenBefore,
        depth: 12,
        lines: bestUci ? [{ uci: bestUci, score: { kind: 'cp', value: beforeCp }, pv: [bestUci], depth: 12, nodes: null }] : [],
      },
      after_eval: {
        fen: played.chess.fen(),
        depth: 12,
        lines: oppReplies[0]
          ? [{ uci: `${oppReplies[0].from}${oppReplies[0].to}${oppReplies[0].promotion ?? ''}`, score: { kind: 'cp', value: -afterCp }, pv: [], depth: 12, nodes: null }]
          : [],
      },
    };
  }

  async practiceConversionChallenges(limit = 100): Promise<ConversionChallenge[]> {
    const out: ConversionChallenge[] = [];
    if (this.analysedGames) {
      const pairs = await this.analysedGames();
      for (const { game, analysis } of pairs) {
        if (!analysis || (game.tags ?? []).some((t) => t.toLowerCase() === 'practice')) continue;
        for (const ch of extractConversionChallenges(game, analysis, true)) {
          out.push(ch);
          if (out.length >= limit) return out;
        }
      }
    }
    return out;
  }
}
