/** Small PGN helpers for the import screen. The backend does the real parsing. */
import { formatDecimal } from '../i18n';

export interface PgnFile {
  name: string;
  size: number;
  text: string;
}

/** Games in a PGN text: every `[Event "` tag line starts one; bare movetext counts as one game. */
export function countGames(text: string): number {
  const t = text.trim();
  if (!t) return 0;
  const tagged = t.match(/^\s*\[Event\s+"/gim)?.length ?? 0;
  if (tagged > 0) return tagged;
  const seven = t.match(/^\s*\[\w+\s+"[^"]*"\]\s*$/gm)?.length ?? 0;
  if (seven > 0) return 1;
  return /\b1\.\s*[A-Za-z]/.test(t) ? 1 : 0;
}

/** Pasted text and dropped files as one PGN, blank-line separated. */
export function mergePgnSources(pasted: string, files: readonly PgnFile[]): string {
  return [pasted.trim(), ...files.map((f) => f.text.trim())].filter(Boolean).join('\n\n');
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${formatDecimal(n / 1024, n < 10 * 1024 ? 1 : 0)} KB`;
  return `${formatDecimal(n / (1024 * 1024), 1)} MB`;
}
