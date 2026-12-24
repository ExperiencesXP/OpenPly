import { catalogs, t as tr, type MessageKey } from '../i18n';
import type { BlunderCause } from '../data/types';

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
