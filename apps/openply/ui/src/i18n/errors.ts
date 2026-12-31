import { documentLanguage, t } from './index';

/**
 * Translates common Rust backend error strings (`AppError` in `src-tauri/src/error.rs` and
 * common inner errors from `openply-engine`, `openply-import`, `openply-core`, `openply-cloud`,
 * `openply-puzzles`) while preserving the technical detail. Unknown errors pass through unchanged.
 */

type ErrorPattern = [RegExp, (match: RegExpExecArray) => string];

/** A chess site that gave no answer: `Unreachable` in `crates/openply-import/src/net.rs`. */
const UNREACHABLE_PATTERNS: ErrorPattern[] = [
  [/^(.+) could not be reached\. Check your internet/, (m) => t('rustError.unreachableOffline', { service: m[1]! })],
  [/^(.+) could not be reached: the connection was refused or cut off/, (m) => t('rustError.unreachableDropped', { service: m[1]! })],
  [/^(.+) could not be reached: it did not answer in time/, (m) => t('rustError.unreachableTimeout', { service: m[1]! })],
  [/^(.+) could not be reached: no secure connection/, (m) => t('rustError.unreachableTls', { service: m[1]! })],
  [/^(.+) could not be reached\. Try again/, (m) => t('rustError.unreachableOther', { service: m[1]! })],
];

const INNER_PATTERNS: ErrorPattern[] = [
  ...UNREACHABLE_PATTERNS,
  [/^clear or replace the saved API key before changing servers$/, () => t('coachAi.changeServer')],
  [/^engine binary not found: (.+)$/, (m) => t('rustError.engineBinaryNotFound', { detail: m[1]! })],
  [/^engine failed to start: (.+)$/, (m) => t('rustError.engineFailedToStart', { detail: m[1]! })],
  [/^engine protocol error: (.+)$/, (m) => t('rustError.engineProtocol', { detail: m[1]! })],
  [/^engine exited unexpectedly$/, () => t('rustError.engineExited')],
  [/^engine timed out after (\d+) ms$/, (m) => t('rustError.engineTimedOut', { ms: Number(m[1]!) })],
  [/^the translation language may only have /, () => t('openingTranslation.languageInvalid')],
  [/^analysis cancelled$/, () => t('rustError.analysisCancelled')],
  [/^invalid position: (.+)$/, (m) => t('rustError.invalidPosition', { detail: m[1]! })],
  [/^network error: (.+)$/, (m) => t('rustError.network', { detail: m[1]! })],
  [/^HTTP (\d+) from (.+)$/, (m) => t('rustError.httpStatus', { status: m[1]!, url: m[2]! })],
  [/^rate limited by (.+); retry later$/, (m) => t('rustError.rateLimited', { host: m[1]! })],
  [/^user not found: (.+)$/, (m) => t('rustError.userNotFound', { detail: m[1]! })],
  [
    /^Lichess rejected the saved token; it may be invalid or revoked\. Replace or remove it in Settings\.$/,
    () => t('rustError.lichessInvalidToken'),
  ],
  [
    /^could not save the Lichess sync token: no system keychain is available$/,
    () => t('rustError.lichessTokenNeedsKeychain'),
  ],
  [
    /^the Lichess token cannot contain spaces or line breaks$/,
    () => t('rustError.lichessTokenFormat'),
  ],
  [/^unexpected response: (.+)$/, (m) => t('rustError.unexpectedResponse', { detail: m[1]! })],
  [/^PGN parse error in game (\d+): (.+)$/, (m) => t('rustError.pgnParse', { index: Number(m[1]!), detail: m[2]! })],
  [
    /^illegal move ([^\s]+) at ply (\d+) in game (\d+)$/,
    (m) => t('rustError.illegalMovePgn', { san: m[1]!, ply: Number(m[2]!), index: Number(m[3]!) }),
  ],
  [/^database error: (.+)$/, (m) => t('rustError.database', { detail: m[1]! })],
  [
    /^archive schema version (\d+) is newer than this build supports \((\d+)\)$/,
    (m) => t('rustError.archiveSchemaNewer', { found: Number(m[1]!), supported: Number(m[2]!) }),
  ],
  [/^not found: (.+)$/, (m) => t('rustError.notFound', { detail: m[1]! })],
  [/^unknown puzzle: (.+)$/, (m) => t('rustError.unknownPuzzle', { detail: m[1]! })],
  [/^repertoire name cannot be empty$/, () => t('training.practice.nameEmpty')],
  [/^repertoire name must be (\d+) characters or fewer$/, (m) => t('training.practice.nameTooLong', { value: Number(m[1]!) })],
  [/^a repertoire with that name already exists for this colour$/, () => t('training.practice.nameInUse')],
  [/^woodpecker set name cannot be empty$/, () => t('training.woodpecker.nameEmpty')],
  [/^woodpecker set name must be (\d+) characters or fewer$/, (m) => t('training.woodpecker.nameTooLong', { value: Number(m[1]!) })],
  [/^a woodpecker set with that name already exists$/, () => t('training.woodpecker.nameInUse')],
  [/^cloud eval request failed: (.+)$/, (m) => t('rustError.cloudEvalFailed', { detail: m[1]! })],
  [/^lichess\.org rate limited cloud lookups; lookups are paused$/, () => t('rustError.lichessRateLimited')],
  [/^chessdb\.cn rate limited cloud lookups; lookups are paused$/, () => t('rustError.chessdbRateLimited')],
];

const OUTER_PATTERNS: ErrorPattern[] = [
  [/^archive error: (.+)$/, (m) => t('rustError.archive', { detail: translateInner(m[1]!) })],
  [/^game not found: (.+)$/, (m) => t('rustError.gameNotFound', { detail: m[1]! })],
  [/^game (.+) has not been analysed yet$/, (m) => t('rustError.notAnalysed', { id: m[1]! })],
  [/^settings: (.+)$/, (m) => t('rustError.settings', { detail: translateInner(m[1]!) })],
  [/^engine: (.+)$/, (m) => t('rustError.engine', { detail: translateInner(m[1]!) })],
  [/^import: (.+)$/, (m) => t('rustError.import', { detail: translateInner(m[1]!) })],
  [/^Ply Link host: (.+)$/, (m) => t('rustError.link', { detail: translateInner(m[1]!) })],
  [/^grading failed: (.+)$/, (m) => t('rustError.grading', { detail: translateInner(m[1]!) })],
  [/^opening explorer: (.+)$/, (m) => t('rustError.explorer', { detail: translateInner(m[1]!) })],
  [/^updater: (.+)$/, (m) => t('rustError.updater', { detail: translateInner(m[1]!) })],
  [/^invalid input: (.+)$/, (m) => t('rustError.invalidInput', { detail: translateInner(m[1]!) })],
  [/^Coach AI: (.+)$/, (m) => t('rustError.coachAi', { detail: translateInner(m[1]!) })],
];

function translateInner(detail: string): string {
  for (const [pattern, render] of INNER_PATTERNS) {
    const match = pattern.exec(detail);
    if (match) return render(match);
  }
  return detail;
}

/** Extract a user-facing error message and translate common Rust errors while keeping technical details. */
export function localizeError(error: unknown): string {
  const raw = error instanceof Error ? error.message : typeof error === 'string' ? error : JSON.stringify(error);
  if (!raw || documentLanguage() === 'en') return raw;
  for (const [pattern, render] of OUTER_PATTERNS) {
    const match = pattern.exec(raw);
    if (match) return render(match);
  }
  return translateInner(raw);
}
