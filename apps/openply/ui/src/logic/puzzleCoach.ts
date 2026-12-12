import { Chess } from 'chess.js';
import { forkTargets, newPin, PIECE_NAMES, playUci } from '../data/chessutil';

export type HintLevel = 'idea' | 'piece' | 'move';

/** Derive clues from the current decision. A theme can refer to a much later move. */
export function coachHint(fen: string, uci: string, level: HintLevel): string {
  const result = playUci(fen, uci);
  if (!result) return 'This move is unavailable in the current position.';
  const { chess, move } = result;
  const piece = PIECE_NAMES[move.piece];
  if (level === 'piece') return `Look at your ${piece} on ${move.from}. Which squares can it reach?`;
  if (level === 'move') {
    const promotion = move.promotion ? ` Promote to a ${PIECE_NAMES[move.promotion]}.` : '';
    return `Play ${move.san} (${move.from} to ${move.to}).${promotion}`;
  }
  if (chess.isCheckmate()) return 'You have mate in one. Which check covers every escape and leaves no way to block or capture?';
  if (move.promotion) return 'A pawn can reach the last rank. Compare the checks and threats each promotion creates.';
  if (move.isEnPassant()) return 'Look at the last pawn advance. Is there a capture available only on this turn?';
  const targets = forkTargets(chess, move);
  if (targets.length) {
    const names = targets.map(square => PIECE_NAMES[chess.get(square)!.type]);
    return `Look for a fork. Can you attack the ${names[0]} and the ${names[1]} with one piece?`;
  }
  const pin = newPin(chess, move);
  if (pin) return `Look along the line through ${pin.front} and ${pin.back}. Can you pin the nearer piece?`;
  const target = chess.board().flat().find(cell => cell && cell.color === chess.turn() && cell.type !== 'p' && cell.type !== 'k'
    && chess.attackers(cell.square, move.color).includes(move.to));
  if (chess.inCheck()) {
    if (target) return `Which check also attacks the ${PIECE_NAMES[target.type]} on ${target.square}? Consider what happens if the checking piece is taken.`;
    const replies = chess.moves().length;
    if (replies === 1) return 'Find a check that leaves your opponent only one legal reply.';
    return move.captured ? 'Which capture also gives check? Calculate how the king can escape.'
      : 'Look for a check. Compare the king moves, blocks and captures your opponent could play.';
  }
  if (move.captured) return `Look for a way to take a ${PIECE_NAMES[move.captured]}. What could your opponent recapture?`;
  if (new Chess(fen).inCheck()) return 'Your king is in check. Compare stepping away with blocking the attack.';
  if (move.isKingsideCastle() || move.isQueensideCastle()) return 'Can you bring a rook into play while moving your king to safety?';
  if (target) return `Look for a quiet move that attacks the ${PIECE_NAMES[target.type]} on ${target.square}.`;
  return `Look for a quiet move on the ${move.to[0]}-file. What changes if you improve a piece there?`;
}
