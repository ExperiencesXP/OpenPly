import { expect, it } from 'vitest';

/**
 * Guard against new hard-coded English strings in UI templates under `src/ui/**`.
 * Every visible label, title, placeholder and accessible name belongs in `en.ts`, `es.ts` and `de.ts`.
 *
 * Exceptions below are strictly limited to non-translatable proper nouns, chess/notation acronyms,
 * keycap names, and technical format placeholders (paths, URLs, FEN/PGN/branch examples).
 */

const ALLOWED_LITERALS = new Set<string>([
  // Chess notation, tablebase metrics, and keycap labels (language-independent)
  'FEN',
  'PGN',
  'ECO',
  'DTZ',
  'DTM',
  'Esc',
  // Proper nouns: product, platform, and model names
  'OpenPly',
  'Lichess',
  'chess.com',
  'Ply Link',
  'Maia-2 ONNX',
  // Technical format placeholders (URLs, paths, FEN/PGN/game-id/git-branch examples)
  'https://…',
  'https://api.example.com/v1',
  'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
  'C:\\\\Chess\\\\stockfish\\\\stockfish.exe',
  'C:\\\\Chess\\\\lc0\\\\lc0.exe',
  'lichess:abcdefgh',
  'main',
  '[Event &quot;Repertoire&quot;]&#10;&#10;1. e4 e5 2. Nf3 Nc6 *',
]);

const uiSources = import.meta.glob<string>('../ui/**/*.ts', {
  query: '?raw',
  import: 'default',
  eager: true,
});

const ATTR_RE = /(?:aria-label|title|placeholder)="([^"$<>{][^"]*)"/g;
const TAG_TEXT_RE = />([A-Za-z][^<>${}\n]*[A-Za-z])</g;

function stripComments(source: string): string {
  return source
    .split(/\r?\n/)
    .map((line) => {
      const trimmed = line.trim();
      return trimmed.startsWith('//') || trimmed.startsWith('*') || trimmed.startsWith('/*') ? '' : line;
    })
    .join('\n');
}

it('keeps visible UI template text and accessible attributes in the i18n catalogs', () => {
  const files = Object.entries(uiSources).filter(([file]) => !file.endsWith('.test.ts'));
  expect(files.length).toBeGreaterThan(40);

  const violations: string[] = [];
  for (const [file, raw] of files) {
    const cleaned = stripComments(raw);
    for (const match of cleaned.matchAll(ATTR_RE)) {
      const value = match[1]!.trim();
      if (/[A-Za-z]{2,}/.test(value) && !ALLOWED_LITERALS.has(value)) {
        violations.push(`${file}: attr="${value}"`);
      }
    }
    for (const match of cleaned.matchAll(TAG_TEXT_RE)) {
      const value = match[1]!.trim();
      if (/[A-Za-z]{2,}/.test(value) && !ALLOWED_LITERALS.has(value)) {
        violations.push(`${file}: >${value}<`);
      }
    }
  }

  expect(violations).toEqual([]);
});
