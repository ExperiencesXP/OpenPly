import { t as tr } from '../i18n';
import { Chess } from 'chess.js';
import { forkTargets, newPin, playUci } from '../data/chessutil';

export type HintLevel = 'idea' | 'piece' | 'move';

/** Derive clues from the current decision. A theme can refer to a much later move. */
export function coachHint(fen: string, uci: string, level: HintLevel): string {
  const result = playUci(fen, uci);
  if (!result) return tr('training.puzzleCoach.thisMoveIsUnavailableInThe');
  const { chess, move } = result;
  const piece = tr(`training.piece.${move.piece}`);
  if (level === 'piece') return tr('training.puzzleCoach.lookAtYourOnWhichSquares', { value: piece, value2: move.from });
  if (level === 'move') {
    const promotion = move.promotion ? ` ${tr('training.puzzleCoach.promoteToA', { value: tr(`training.piece.${move.promotion}`) })}` : '';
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
