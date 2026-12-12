import { playUci } from '../data/chessutil';
import { retryEligible, type PlyAnalysis, type PlyPosition, type ReviewBundle } from '../data/types';

/** Use the same eligibility as Retry, with a matching diagram and an actual target. */
export function practicePlan(bundle: ReviewBundle, solved: readonly number[]) {
  const done = new Set(solved);
  const owner = bundle.game.user_color;
  const targets = bundle.analysis.plies.filter(p => {
    const index = p.ply - 1;
    return (!owner || p.color === owner) && retryEligible(p.class)
      && p.best_uci && p.best_uci !== p.uci && bundle.coach[index]?.retry_available
      && bundle.positions[index]?.ply === p.ply;
  }).sort((a, b) => b.ep_loss - a.ep_loss || a.ply - b.ply);
  const remaining = targets.filter(p => !done.has(p.ply));
  return { remaining, total: targets.length, solved: targets.length - remaining.length };
}

/** A search prompt, intentionally free of engine moves and evaluation numbers. */
export function practicePrompt(p: PlyAnalysis): string {
  switch (p.blunder_cause) {
    case 'hung_piece': return 'Which piece would be left undefended after your move?';
    case 'one_move_tactic': return 'Before committing, check every forcing reply your opponent has.';
    case 'mate': return 'Look at both kings. Which checks cut off escape squares?';
    case 'endgame_technique': return 'Compare king activity and count the moves in each pawn race.';
  }
  if (p.class === 'miss') return 'Look for a forcing move before your opponent can regroup.';
  if (p.phase === 'opening') return 'Can you improve development while keeping your king safe?';
  if (p.phase === 'endgame') return 'Which piece can you activate without conceding a pawn?';
  return 'Compare two candidates. What is the strongest reply to each?';
}

/** A missing MultiPV entry is not evidence that a legal attempt loses. */
export function retryFeedback(pos: PlyPosition, attempt: string | null): string {
  const tried = attempt && playUci(pos.fen_before, attempt);
  if (!tried) return 'Try another move.';
  const san = tried.move.san;
  const line = pos.lines.find(candidate => candidate.uci === attempt);
  if (!line) return `${san} is outside the saved engine lines. Try another candidate.`;
  const reply = line.pv[0] === attempt && line.pv[1] && playUci(tried.chess.fen(), line.pv[1]);
  return reply
    ? `After ${san}, the engine expects ${reply.move.san}. Can you improve on that line?`
    : `${san} falls short of the top line. Try another candidate.`;
}
