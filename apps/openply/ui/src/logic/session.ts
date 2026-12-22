import { t as tr } from '../i18n';
import type { GameQuery, LibraryRow } from '../data/appTypes';
import type { Color, Game, GameAnalysis, MoveClass } from '../data/types';

/**
 * Review across games: step through one kind of move (your blunders, say) in many games, with
 * the same coach card, one after another. The session is a flat list of (game, ply) stops.
 */
export type SessionKind = 'blunders' | 'errors' | 'misses';
export type SessionScope = 'recent' | 'opening' | 'speed';

export interface SessionSpec {
  kind: SessionKind;
  scope: SessionScope;
}

export interface SessionStop {
  gameId: string;
  ply: number;
  san: string;
  cls: MoveClass;
  /** "vs pawnstorm", for the session bar. */
  opponent: string;
}

export interface ReviewSession {
  spec: SessionSpec;
  title: string;
  stops: SessionStop[];
  index: number;
  games: number;
}

/** The setup panel's choices and its loading state. */
export interface SessionSetup {
  open: boolean;
  spec: SessionSpec;
  loading: boolean;
  error: string | null;
}

/** How many recent analysed games a session looks through. */
export const SESSION_GAMES = 25;

export const KIND_LABEL: Record<SessionKind, string> = {
  get blunders() { return tr('boardView.session.blunders'); },
  get errors() { return tr('boardView.session.mistakesAndWorse'); },
  get misses() { return tr('boardView.session.misses'); },
};

export const SCOPE_LABEL: Record<SessionScope, string> = {
  get recent() { return tr('boardView.session.lastGames', { value: SESSION_GAMES }); },
  get opening() { return tr('boardView.session.thisOpening'); },
  get speed() { return tr('boardView.session.thisTimeControl'); },
};

export function sessionClasses(kind: SessionKind): MoveClass[] {
  switch (kind) {
    case 'blunders':
      return ['blunder'];
    case 'misses':
      return ['miss'];
    case 'errors':
      return ['mistake', 'miss', 'blunder'];
  }
}

/** The library query for a session started from `game` (the one open in the review). */
export function sessionQuery(spec: SessionSpec, game: Pick<Game, 'opening' | 'time_control'>): GameQuery {
  const query: GameQuery = { analysed_only: true, sort: 'newest_first', limit: SESSION_GAMES };
  if (spec.scope === 'opening' && game.opening?.eco) query.opening_eco = game.opening.eco;
  if (spec.scope === 'speed' && game.time_control.speed) query.speed = game.time_control.speed;
  return query;
}

export function sessionTitle(spec: SessionSpec, game: Pick<Game, 'opening' | 'time_control'>): string {
  const where =
    spec.scope === 'opening' && game.opening
      ? game.opening.eco ?? game.opening.name
      : spec.scope === 'speed' && game.time_control.speed
        ? game.time_control.speed
        : tr('boardView.session.last', { value: SESSION_GAMES });
  return `${KIND_LABEL[spec.kind]} · ${where}`;
}

function opponentOf(row: Pick<LibraryRow, 'white' | 'black' | 'title'>, owner: Color): string {
  const opp = owner === 'w' ? row.black?.name : row.white?.name;
  return opp ? tr('boardView.session.vs', { value: opp }) : row.title;
}

/**
 * The stops: the owner's own moves of the chosen classes, game by game in the order given
 * (newest first), in move order within a game. Games without exactly one owner side are skipped.
 */
export function collectStops(
  games: { row: Pick<LibraryRow, 'id' | 'user_color' | 'white' | 'black' | 'title'>; analysis: GameAnalysis }[],
  kind: SessionKind,
): SessionStop[] {
  const classes = new Set(sessionClasses(kind));
  const stops: SessionStop[] = [];
  for (const { row, analysis } of games) {
    const owner = row.user_color;
    if (!owner) continue;
    for (const p of analysis.plies) {
      if (p.color !== owner || !classes.has(p.class)) continue;
      stops.push({ gameId: row.id, ply: p.ply, san: p.san, cls: p.class, opponent: opponentOf(row, owner) });
    }
  }
  return stops;
}

/** Move `delta` stops along the session, clamped; null when it would leave the session. */
export function stepSession(session: ReviewSession, delta: number): ReviewSession | null {
  const index = session.index + delta;
  if (index < 0 || index >= session.stops.length) return null;
  return { ...session, index };
}
