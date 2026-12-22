import { t as tr } from '../i18n';
import { Chess, DEFAULT_POSITION } from 'chess.js';
import type {
  AppSource,
  OpeningRepertoire,
  RepertoireMoveStat,
  RepertoirePosition,
} from '../data/appTypes';
import { legalDests, playUci } from '../data/chessutil';
import type { Game, MoveRecord, RepertoireDeviation } from '../data/types';

export function repertoireKey(fen: string): string {
  return fen.split(/\s+/).slice(0, 4).join(' ');
}

/** Browser preview counterpart of openply_practice::repertoire::find_repertoire_deviation. */
export function findRepertoireDeviation(game: Game, saved: OpeningRepertoire[]): RepertoireDeviation | undefined {
  if (!game.user_color) return;
  let candidates = saved.filter(r => r.color === game.user_color);
  if (!candidates.length) return;
  const limit = Math.max(...candidates.map(r => r.max_plies));
  let chess = new Chess(game.initial_fen || undefined);
  let matched = 0;
  for (const [index, record] of game.moves.slice(0, limit).entries()) {
    const key = repertoireKey(chess.fen());
    const played = playUci(chess.fen(), record.uci);
    if (!played) return;
    const known = candidates.filter(r => index < r.max_plies).map(rep => ({
      rep, moves: rep.positions.find(p => p.fen === key)?.moves ?? [],
    }));
    const continuing = known.filter(({ moves }) => moves.some(m => m.uci === record.uci));
    const alternative = known.find(c => c.moves.length);
    if (continuing.length) {
      candidates = continuing.map(c => c.rep);
      matched++;
    } else if (matched || (alternative && key !== repertoireKey(DEFAULT_POSITION))) {
      if (!alternative) return;
      const user = chess.turn() === game.user_color;
      return {
        repertoire_id: alternative.rep.id,
        repertoire_name: alternative.rep.name,
        matched_plies: matched,
        deviation_ply: index + 1,
        deviation_by: user ? 'user' : 'opponent',
        played_san: record.san,
        played_uci: record.uci,
        prepared_moves: user ? alternative.moves.map(({ san, uci }) => ({ san, uci })) : [],
      };
    }
    chess = played.chess;
  }
  return undefined;
}

export function repertoireScore(stat: RepertoireMoveStat): number {
  return stat.games === 0 ? 0 : (stat.wins + stat.draws * 0.5) / stat.games;
}

function randomUnit(seed: number, fen: string): number {
  let hash = seed >>> 0;
  for (const char of fen) hash = Math.imul(hash ^ char.charCodeAt(0), 16_777_619) >>> 0;
  hash += 0x6d2b79f5;
  let value = hash;
  value = Math.imul(value ^ (value >>> 15), value | 1);
  value ^= value + Math.imul(value ^ (value >>> 7), value | 61);
  return ((value ^ (value >>> 14)) >>> 0) / 4_294_967_296;
}

export class RepertoireDrill {
  readonly moves: MoveRecord[] = [];
  feedback = tr('training.practiceRepertoire.playYourPreparedMoveOpponentReplies');
  mistakes = 0;
  awaitingOpponent = false;
  complete = false;
  private chess: Chess;
  private seed: number;

  constructor(
    private readonly source: AppSource,
    readonly repertoire: OpeningRepertoire,
    seed = 1,
    readonly startFen = repertoire.initial_fen,
  ) {
    this.seed = seed;
    this.chess = new Chess(startFen);
    // The opponent moves first whenever the starting position is not the repertoire side's turn.
    this.awaitingOpponent = this.chess.turn() !== repertoire.color;
    if (!this.awaitingOpponent && !this.expected) {
      this.complete = true;
      this.feedback = tr('training.practiceRepertoire.noPreparedMoveIsRecordedFor');
    }
  }

  get fen(): string {
    return this.chess.fen();
  }

  get lastMove(): string | null {
    return this.moves.at(-1)?.uci ?? null;
  }

  get dests(): Map<string, string[]> {
    return legalDests(this.chess) as unknown as Map<string, string[]>;
  }

  private position(): RepertoirePosition | undefined {
    return this.repertoire.positions.find((position) => position.fen === repertoireKey(this.fen));
  }

  get expected(): RepertoireMoveStat | null {
    const turn = this.chess.turn();
    return turn === this.repertoire.color ? (this.position()?.moves[0] ?? null) : null;
  }

  statsAt(fen: string): RepertoireMoveStat[] {
    const key = repertoireKey(fen);
    return this.repertoire.positions.find((position) => position.fen === key)?.moves ?? [];
  }

  private record(uci: string, san: string): void {
    this.moves.push({
      ply: this.moves.length + 1,
      san,
      uci,
      fen_after: this.fen,
      clock_ms: null,
      think_ms: null,
    });
  }

  async play(uci: string): Promise<boolean> {
    const expected = this.expected;
    const position = this.position();
    if (!expected || !position) {
      this.feedback = this.complete ? tr('training.practiceRepertoire.thisPreparedLineIsComplete') : tr('training.practiceRepertoire.noPreparedMoveIsRecordedForMore');
      return false;
    }
    const played = playUci(this.fen, uci);
    if (!played) {
      this.feedback = tr('training.practice.thatIsNotALegalMove');
      return false;
    }
    if (!position.moves.some(move => move.uci === uci)) {
      this.mistakes += 1;
      await this.source.practiceReviewMove(this.repertoire.id, position.fen, expected.uci, false);
      this.feedback = tr('training.practiceRepertoire.isNotYourPreparedMoveIs', { value: played.move.san, value2: expected.san });
      return false;
    }
    await this.source.practiceReviewMove(this.repertoire.id, position.fen, uci, true);
    this.chess = played.chess;
    this.record(uci, played.move.san);
    this.awaitingOpponent = true;
    this.feedback = tr('training.practiceRepertoire.correct', { value: played.move.san });
    return true;
  }

  private opponentChoice(): RepertoireMoveStat | null {
    const position = this.position();
    if (!position || position.moves.length === 0) return null;
    const total = position.moves.reduce((sum, move) => sum + move.games + move.book_weight, 0);
    if (total === 0) return position.moves[0] ?? null;
    let needle = randomUnit(this.seed++, position.fen) * total;
    for (const move of position.moves) {
      const weight = move.games + move.book_weight;
      if (needle < weight) return move;
      needle -= weight;
    }
    return position.moves.at(-1) ?? null;
  }

  async respond(): Promise<RepertoireMoveStat | null> {
    if (!this.awaitingOpponent || this.complete) return null;
    const choice = this.opponentChoice();
    if (!choice) {
      this.awaitingOpponent = false;
      this.complete = true;
      this.feedback = tr('training.practiceRepertoire.preparedLineCompleteMistakesRemainQueued');
      return null;
    }
    const played = playUci(this.fen, choice.uci);
    if (!played) throw new Error(tr('training.practiceRepertoire.repertoireContainsAnIllegalOpponentMove', { value: choice.uci }));
    this.chess = played.chess;
    this.record(choice.uci, played.move.san);
    this.awaitingOpponent = false;
    this.complete = !this.expected;
    const frequency = choice.games ? ` ${tr('training.practiceRepertoire.recorded', { value: choice.games })}` : '';
    this.feedback = tr('training.practiceRepertoire.opponentMove', { value: played.move.san, value2: frequency, value3: this.complete ? tr('training.practiceRepertoire.preparedLineComplete') : tr('training.practiceRepertoire.playYourPreparedMove') });
    return choice;
  }
}
