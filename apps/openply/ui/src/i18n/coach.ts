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
