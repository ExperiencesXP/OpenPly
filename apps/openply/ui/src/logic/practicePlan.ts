import { t as tr } from '../i18n';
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
    case 'hung_piece': return tr('coach.practice.undefended');
    case 'one_move_tactic':
    case 'miscounted_exchange':
    case 'allowed_fork':
    case 'pin_or_skewer':
    case 'discovered_attack':
    case 'trapped_piece':
    case 'removed_defender':
    case 'combination': return tr('coach.practice.forcing');
    case 'mate': return tr('coach.practice.mate');
    case 'allowed_promotion':
    case 'endgame_technique': return tr('coach.practice.race');
  }
  if (p.class === 'miss') return tr('coach.practice.miss');
  if (p.phase === 'opening') return tr('coach.practice.opening');
  if (p.phase === 'endgame') return tr('coach.practice.endgame');
  return tr('coach.practice.compare');
}

/** A missing MultiPV entry is not evidence that a legal attempt loses. */
export function retryFeedback(pos: PlyPosition, attempt: string | null): string {
  const tried = attempt && playUci(pos.fen_before, attempt);
  if (!tried) return tr('coach.practice.retry');
  const san = tried.move.san;
  const line = pos.lines.find(candidate => candidate.uci === attempt);
  if (!line) return tr('coach.practice.outside', { san });
  const reply = line.pv[0] === attempt && line.pv[1] && playUci(tried.chess.fen(), line.pv[1]);
  return reply
    ? tr('coach.practice.reply', { san, reply: reply.move.san })
    : tr('coach.practice.short', { san });
}
