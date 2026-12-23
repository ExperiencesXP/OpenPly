import type { CoachReply, ReviewBundle } from '../data/types';
import { documentLanguage } from './locale';
import { en, t, type MessageKey } from './messages';

// Existing archives store rendered text spans without template IDs. Match only complete,
// parameter-free sentences from openply-coach/src/copy.rs. Unknown prose stays intact.
const storedCopy = new Map<string, MessageKey>();
for (const key of Object.keys(en) as MessageKey[]) {
  const text = en[key];
  if (key.startsWith('coach.copy.') && typeof text === 'string') storedCopy.set(text, key);
}

export function localizeCoachText(text: string): string {
  if (documentLanguage() === 'en') return text;
  const key = storedCopy.get(text);
  return key ? t(key) : text;
}

const isKey = (key: string): key is MessageKey => Object.hasOwn(en, key);

/**
 * The visible wording of a question, or null when this version has none: skip the question then.
 * `ply` is the move the conversation belongs to; leave it out for `ReviewBundle.talk`. A question
 * about the reader's own move says "I"; one about the opponent's move, or about a game that is not the
 * reader's, does not.
 */
export function coachQuestionText(
  reply: Pick<CoachReply, 'question' | 'about'>,
  bundle: { game: Pick<ReviewBundle['game'], 'user_color'>; analysis: { plies: readonly { ply: number; color: string }[] } },
  ply?: number,
): string | null {
  const owner = bundle.game.user_color;
  const at = ply ?? reply.about?.ply;
  const mover = at === undefined ? owner : bundle.analysis.plies.find((p) => p.ply === at)?.color;
  const other = `coachVoice.askOther.${reply.question}`;
  const key = (!owner || mover !== owner) && isKey(other) ? other : `coachVoice.ask.${reply.question}`;
  if (!isKey(key)) return null;
  const text = t(key, reply.about ? { san: reply.about.san } : {});
  return text.includes('{san}') ? null : text;
}
