import { Chess } from 'chess.js';
import { playUci } from '../data/chessutil';
import type {
  Game,
  GameAnalysis,
  PlyAnalysis,
  PlyPosition,
  ReviewBundle,
  SideAccuracy,
} from '../data/types';

const INITIAL_FEN = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';

/** A stored analysis always has grades; the empty shell made below deliberately has none. */
export function hasEngineAnalysis(bundle: ReviewBundle): boolean {
  return bundle.analysis.plies.length > 0 || bundle.analysis.depth > 0;
}

const emptySide = (): SideAccuracy => ({ overall: null, opening: null, middlegame: null, endgame: null });

/** A view-only game shell: real moves, clocks and FENs, but no evaluation or classification. */
export function unanalysedBundle(game: Game): ReviewBundle {
  const analysis: GameAnalysis = {
    game_id: game.id,
    grading: {
      white_rating: game.white.rating,
      black_rating: game.black.rating,
      rules_version: 'not-analysed',
    },
    status: 'partial',
    depth: 0,
    plies: [],
    accuracy: { method: 'lichess', white: emptySide(), black: emptySide() },
    alt_accuracy: { method: 'chess_com_style', white: emptySide(), black: emptySide() },
    ratings: { white: null, black: null, method: 'not-analysed' },
    phase_starts: [null, null],
    created_at: 0,
  };
  let before = game.initial_fen || INITIAL_FEN;
  const positions: PlyPosition[] = game.moves.map((move, index) => {
    const after = move.fen_after || playUci(before, move.uci)?.chess.fen() || before;
    let legalMoves = 0;
    try {
      legalMoves = new Chess(before).moves().length;
    } catch {
      // The board view reports an invalid position; do not invent legal alternatives.
    }
    const position: PlyPosition = {
      ply: move.ply || index + 1,
      fen_before: before,
      fen_after: after,
      lines: [],
      depth: 0,
      legal_moves: legalMoves,
      sacrifice: false,
    };
    before = after;
    return position;
  });
  return {
    game,
    analysis,
    coach: [],
    summaryLine: [{ kind: 'text', text: 'No engine analysis yet' }],
    positions,
    principles: { rules_version: 'not-analysed', white: [], black: [] },
  };
}

/** Move-list rows need SAN and clock data before grading exists. These placeholders are never scored or badged. */
export function ungradedPlies(game: Game): PlyAnalysis[] {
  return game.moves.map((move, index) => ({
    ply: move.ply || index + 1,
    color: index % 2 === 0 ? 'w' : 'b',
    san: move.san,
    uci: move.uci,
    phase: 'opening',
    score_before: { kind: 'cp', value: 0 },
    score_after: { kind: 'cp', value: 0 },
    ep_before: 0,
    ep_after: 0,
    ep_loss: 0,
    class: 'best',
    overridden_band: null,
    turning_point: false,
    best_uci: null,
    best_pv: [],
    ep_if_best: null,
    think_ms: move.think_ms,
    pressure: null,
    motifs: [],
    blunder_cause: null,
    sacrificed_material: 0,
    best_class: null,
    move_accuracy: 0,
  }));
}
