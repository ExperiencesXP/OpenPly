import { readFileSync } from 'node:fs';
import { afterEach, expect, it } from 'vitest';
import { setLanguage, setLocale, t } from './index';
import { localizeError } from './errors';

afterEach(() => {
  setLanguage('auto');
  setLocale('en-US');
});

it('translates common AppError and inner Rust errors while keeping technical details', () => {
  setLanguage('de');
  setLocale('de-DE');
  expect(localizeError('engine: engine binary not found: /usr/games/stockfish')).toBe(
    'Engine: Engine-Datei nicht gefunden: /usr/games/stockfish',
  );
  expect(localizeError('import: HTTP 429 from https://lichess.org/api/games')).toBe(
    'Import: HTTP 429 von https://lichess.org/api/games',
  );
  expect(localizeError('game lichess:abc has not been analysed yet')).toBe(
    'Partie lichess:abc wurde noch nicht analysiert',
  );
  expect(localizeError('archive error: archive schema version 99 is newer than this build supports (18)')).toBe(
    'Archivfehler: Archiv-Schemaversion 99 ist neuer als von dieser Version unterstützt (18)',
  );
  expect(localizeError(new Error('engine: engine timed out after 5000 ms'))).toBe(
    'Engine: Engine-Zeitüberschreitung nach 5.000 ms',
  );

  setLanguage('es');
  setLocale('es-ES');
  expect(localizeError('import: user not found: magnus')).toBe('Importación: Usuario no encontrado: magnus');
  expect(localizeError('import: PGN parse error in game 2: unexpected token')).toBe(
    'Importación: Error al analizar PGN en la partida 2: unexpected token',
  );
});

it('says in every language that a chess site gave no answer', () => {
  // The five texts of `Unreachable` in crates/openply-import/src/net.rs.
  const texts = [
    'rustError.unreachableOffline',
    'rustError.unreachableDropped',
    'rustError.unreachableTimeout',
    'rustError.unreachableTls',
    'rustError.unreachableOther',
  ] as const;
  setLanguage('en');
  const raw = texts.map((key) => t(key, { service: 'Chess.com' }));
  const rust = readFileSync('../../../crates/openply-import/src/net.rs', 'utf8');
  for (const text of raw) {
    expect(rust).toContain(`"${text.replace('Chess.com could not be reached', '')}"`);
    expect(localizeError(text)).toBe(text);
  }
  for (const language of ['de', 'es'] as const) {
    setLanguage(language);
    texts.forEach((key, i) => {
      expect(localizeError(raw[i])).toBe(t(key, { service: 'Chess.com' }));
      expect(localizeError(raw[i])).not.toBe(raw[i]);
    });
  }
});

it('leaves English and unknown errors untouched', () => {
  setLanguage('en');
  expect(localizeError('engine: engine exited unexpectedly')).toBe('engine: engine exited unexpectedly');
  setLanguage('de');
  expect(localizeError('Some custom error detail')).toBe('Some custom error detail');
  expect(localizeError('')).toBe('');
});

it('explains a refused translation language', () => {
  setLanguage('de');
  const raw = 'settings: the translation language may only have letters, spaces, hyphens, apostrophes and parentheses, up to 40 characters';
  expect(localizeError(raw)).toContain('höchstens 40 Zeichen');
  setLanguage('auto');
});

it('translates rejected Lichess sync token and missing keychain errors', () => {
  const rejected = 'import: Lichess rejected the saved token; it may be invalid or revoked. Replace or remove it in Settings.';
  setLanguage('de');
  expect(localizeError(rejected)).toContain('ungültig oder widerrufen');
  setLanguage('es');
  expect(localizeError(rejected)).toContain('inválido o haber sido revocado');

  const noKeychain = 'settings: could not save the Lichess sync token: no system keychain is available';
  setLanguage('de');
  expect(localizeError(noKeychain)).toContain('Schlüsselbund');
  setLanguage('es');
  expect(localizeError(noKeychain)).toContain('llavero del sistema');
});
