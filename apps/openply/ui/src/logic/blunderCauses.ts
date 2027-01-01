import { catalogs, t as tr, type MessageKey } from '../i18n';
import type { BlunderCause, ErrorCause } from '../data/types';

const LABEL_KEYS: Record<BlunderCause, MessageKey> = {
  hung_piece: 'summary.hungAPiece',
  one_move_tactic: 'summary.missedAOneMoveTactic',
  mate: 'summary.allowedMate',
  endgame_technique: 'summary.endgameTechnique',
  miscounted_exchange: 'summary.miscountedAnExchange',
  allowed_fork: 'summary.allowedAFork',
  pin_or_skewer: 'summary.fellForAPinOrSkewer',
  discovered_attack: 'summary.allowedADiscoveredAttack',
  trapped_piece: 'summary.gotAPieceTrapped',
  removed_defender: 'summary.lostAKeyDefender',
  combination: 'summary.missedATacticalSequence',
  lost_pawn: 'summary.droppedAPawn',
  allowed_promotion: 'summary.letAPawnPromote',
  other: 'summary.other',
};

/** Causes only the game summary names, for errors that are not (only) a loss. */
const ERROR_LABEL_KEYS: Record<Exclude<ErrorCause, BlunderCause>, MessageKey> = {
  missed_mate: 'summary.cause.missedMate',
  missed_faster_mate: 'summary.cause.missedFasterMate',
  missed_promotion: 'summary.cause.missedPromotion',
  missed_free_piece: 'summary.cause.missedFreePiece',
  missed_fork: 'summary.cause.missedFork',
  missed_pin_or_skewer: 'summary.cause.missedPinOrSkewer',
  missed_discovered_attack: 'summary.cause.missedDiscoveredAttack',
  missed_trapped_piece: 'summary.cause.missedTrappedPiece',
  missed_removed_defender: 'summary.cause.missedRemovedDefender',
  missed_material: 'summary.cause.missedMaterial',
  missed_pawn: 'summary.cause.missedPawn',
  allowed_stalemate: 'summary.cause.allowedStalemate',
  exposed_king: 'summary.cause.exposedKing',
  allowed_passed_pawn: 'summary.cause.allowedPassedPawn',
  threw_away_win: 'summary.cause.threwAwayWin',
  lost_castling: 'summary.cause.lostCastling',
  chased_piece: 'summary.cause.chasedPiece',
  gave_away_advantage: 'summary.cause.gaveAwayAdvantage',
  handed_over_advantage: 'summary.cause.handedOverAdvantage',
};

const CLAIM_PREFIX = 'errors:cause:';

/** The cause an Insights claim is about: `undefined` for any other claim, `null` when the claim
 *  names a cause this build does not know. */
export function claimCause(claimId: string): BlunderCause | null | undefined {
  if (!claimId.startsWith(CLAIM_PREFIX)) return undefined;
  const cause = claimId.slice(CLAIM_PREFIX.length);
  return Object.hasOwn(LABEL_KEYS, cause) ? cause as BlunderCause : null;
}

/** The cause an English label of openply-insights names, in any case. */
export function causeOf(label: string): BlunderCause | null {
  const text = label.toLowerCase();
  const found = Object.entries(LABEL_KEYS).find(([, key]) => String(catalogs.en[key]).toLowerCase() === text);
  return found ? found[0] as BlunderCause : null;
}

/** The cause in the interface language; `fallback` covers an id this build does not know. */
export function causeLabel(cause: string, fallback = cause): string {
  const key = (LABEL_KEYS as Partial<Record<string, MessageKey>>)[cause];
  return key ? tr(key) : fallback;
}

/** The heading for the errors of one cause in the game summary. */
export function errorCauseLabel(cause: ErrorCause): string {
  if (cause === 'other') return tr('summary.cause.unclear');
  const key = (ERROR_LABEL_KEYS as Partial<Record<string, MessageKey>>)[cause];
  return key ? tr(key) : causeLabel(cause, tr('summary.cause.unclear'));
}
