import type { DeepLinkEvent } from '../data/appTypes';
import { isPlayerPlatform, type PlayerIdentity } from './player';

/** Where the app is. The hash carries it, so reloads, links and the browser build all agree. */
export type Route =
  | { name: 'library'; player?: string }
  | ({ name: 'player' } & PlayerIdentity)
  | { name: 'opening'; opening: string }
  // `spoilerFree` opens the replay without spoilers instead of the summary.
  | { name: 'review'; gameId: string; ply?: number; spoilerFree?: true }
  | { name: 'import'; source?: 'chesscom' | 'lichess'; user?: string; pgn?: string }
  // `view` is left out for the overview, so `#/insights` stays its address.
  | { name: 'insights'; view?: Exclude<InsightsViewName, 'overview'> }
  // An imported file travels only in the pending navigation, never in the hash.
  | { name: 'analysis'; image?: File; fen?: string; sourceGameId?: string; sourcePly?: number }
  // `puzzleId` opens that exercise in Puzzles; `rating` is its rating, which narrows the lookup.
  | { name: 'train'; section?: string; repertoireId?: string; fen?: string; puzzleId?: string; rating?: number }
  | { name: 'settings'; section?: string };

/** The views of Insights, in tab order. */
export const INSIGHTS_VIEWS = ['overview', 'openings', 'tactics', 'time', 'progress'] as const;
export type InsightsViewName = (typeof INSIGHTS_VIEWS)[number];

export const insightsRoute = (view: InsightsViewName): Route => (view === 'overview' ? { name: 'insights' } : { name: 'insights', view });

export const ROUTE_NAMES = ['library', 'player', 'opening', 'insights', 'train', 'analysis', 'review', 'import', 'settings'] as const;
export type RouteName = (typeof ROUTE_NAMES)[number];

export const DEFAULT_ROUTE: Route = { name: 'library' };

/** `#/review/chesscom:123` -> a route. Anything unknown falls back to the library. */
export function parseRoute(hash: string): Route {
  const raw = hash.replace(/^#\/?/, '');
  const [path = '', query = ''] = raw.split('?', 2);
  const params = new URLSearchParams(query);
  const parts = path.split('/').filter(Boolean);
  switch (parts[0]) {
    case 'player': {
      const [, platform, rawUsername] = parts;
      if (parts.length !== 3 || !platform || !isPlayerPlatform(platform) || !rawUsername) return DEFAULT_ROUTE;
      const username = safeDecode(rawUsername).trim();
      return username ? { name: 'player', platform, username } : DEFAULT_ROUTE;
    }
    case 'opening': {
      // The name is one encoded segment; a stray `/` in an unencoded link still belongs to it.
      const opening = safeDecode(parts.slice(1).join('/')).trim();
      return opening ? { name: 'opening', opening } : DEFAULT_ROUTE;
    }
    case 'review': {
      const id = parts.slice(1).join('/');
      if (!id) return DEFAULT_ROUTE;
      // `?ply=N` opens the step-through on that ply (a violation, a key move); plain links do not.
      const ply = parsePly(params.get('ply'));
      return {
        name: 'review',
        gameId: safeDecode(id),
        ...(ply == null ? {} : { ply }),
        ...(params.get('spoiler-free') === '1' ? { spoilerFree: true as const } : {}),
      };
    }
    case 'import': {
      const source = params.get('source');
      const route: Route = { name: 'import' };
      if (source === 'chesscom' || source === 'lichess') route.source = source;
      const user = params.get('user');
      if (user) route.user = user;
      return route;
    }
    case 'insights':
      // An unknown view opens the overview rather than leaving Insights.
      return insightsRoute(INSIGHTS_VIEWS.find((view) => view === parts[1]) ?? 'overview');
    case 'analysis': {
      const fen = params.get('fen');
      const sourceGameId = params.get('game');
      const sourcePly = parsePly(params.get('ply'));
      return {
        name: 'analysis',
        ...(fen ? { fen } : {}),
        ...(sourceGameId ? { sourceGameId } : {}),
        ...(sourceGameId && sourcePly !== null ? { sourcePly } : {}),
      };
    }
    case 'train': {
      if (parts.length === 1) return { name: 'train' };
      if (parts.length !== 2 || !parts[1]) return DEFAULT_ROUTE;
      const section = safeDecode(parts[1]);
      const repertoireId = section === 'practice' ? params.get('repertoire') : null;
      const fen = params.get('fen');
      const puzzleId = section === 'puzzles' ? params.get('puzzle') : null;
      if (puzzleId) {
        const rating = parsePly(params.get('rating'));
        return { name: 'train', section, puzzleId, ...(rating != null ? { rating } : {}) };
      }
      return repertoireId ? { name: 'train', section, repertoireId, ...(fen ? { fen } : {}) } : { name: 'train', section };
    }
    case 'puzzles':
      return parts.length === 1 ? { name: 'train', section: 'puzzles' } : DEFAULT_ROUTE;
    case 'settings': {
      const section = params.get('section');
      return section ? { name: 'settings', section } : { name: 'settings' };
    }
    case 'library': {
      const player = params.get('player');
      return player ? { name: 'library', player } : DEFAULT_ROUTE;
    }
    default:
      return DEFAULT_ROUTE;
  }
}

/**
 * The same page once its replay without spoilers has been revealed or left. History has to forget
 * the request, or coming Back (from Train, say) would hide the game again.
 */
export function withoutReplayFlag(route: Route): Route {
  if (route.name !== 'review' || !route.spoilerFree) return route;
  const { spoilerFree: _shown, ...rest } = route;
  return rest;
}

export function formatRoute(route: Route): string {
  switch (route.name) {
    case 'player':
      return `#/player/${route.platform}/${encodeURIComponent(route.username)}`;
    case 'opening':
      return `#/opening/${encodeURIComponent(route.opening)}`;
    case 'review': {
      const q = [route.ply != null ? `ply=${route.ply}` : '', route.spoilerFree ? 'spoiler-free=1' : ''].filter(Boolean).join('&');
      return `#/review/${encodeURIComponent(route.gameId)}${q ? `?${q}` : ''}`;
    }
    case 'import': {
      const q = new URLSearchParams();
      if (route.source) q.set('source', route.source);
      if (route.user) q.set('user', route.user);
      const s = q.toString();
      return s ? `#/import?${s}` : '#/import';
    }
    case 'insights':
      return route.view ? `#/insights/${route.view}` : '#/insights';
    case 'analysis': {
      const params = [];
      if (route.fen) params.push(`fen=${encodeURIComponent(route.fen)}`);
      if (route.sourceGameId) {
        params.push(`game=${encodeURIComponent(route.sourceGameId)}`);
        if (route.sourcePly != null) params.push(`ply=${route.sourcePly}`);
      }
      return params.length ? `#/analysis?${params.join('&')}` : '#/analysis';
    }
    case 'train': {
      const repertoire = route.section === 'practice' && route.repertoireId ? `?repertoire=${encodeURIComponent(route.repertoireId)}` : '';
      const fen = repertoire && route.fen ? `&fen=${encodeURIComponent(route.fen)}` : '';
      const rating = route.rating != null ? `&rating=${route.rating}` : '';
      const puzzle = route.section === 'puzzles' && route.puzzleId ? `?puzzle=${encodeURIComponent(route.puzzleId)}${rating}` : '';
      return route.section ? `#/train/${encodeURIComponent(route.section)}${repertoire}${fen}${puzzle}` : '#/train';
    }
    case 'settings':
      return route.section ? `#/settings?section=${encodeURIComponent(route.section)}` : '#/settings';
    case 'library':
      return route.player ? `#/library?player=${encodeURIComponent(route.player)}` : '#/library';
  }
}

/** A ply from the hash: a non-negative integer, anything else is ignored. */
function parsePly(raw: string | null): number | null {
  if (raw == null || !/^\d{1,4}$/.test(raw)) return null;
  return Number(raw);
}

function safeDecode(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/**
 * The route a validated `deep-link` event opens. Links only navigate or pre-fill; nothing here (or
 * anywhere downstream) starts work on its own.
 */
export function routeFromDeepLink(link: DeepLinkEvent): Route {
  switch (link.kind) {
    case 'review':
      return { name: 'review', gameId: link.game_id };
    case 'open':
      return { name: 'import', pgn: link.pgn };
    case 'import': {
      const route: Route = { name: 'import' };
      if (link.source === 'chesscom' || link.source === 'lichess') route.source = link.source;
      if (link.user) route.user = link.user;
      return route;
    }
    case 'player':
      return isPlayerPlatform(link.platform)
        ? { name: 'player', platform: link.platform, username: link.username }
        : DEFAULT_ROUTE;
    case 'insights':
      return { name: 'insights' };
    case 'train':
      return link.section ? { name: 'train', section: link.section } : { name: 'train' };
  }
}

export function sameRoute(a: Route, b: Route): boolean {
  return formatRoute(a) === formatRoute(b) && (a.name !== 'import' || b.name !== 'import' || a.pgn === b.pgn);
}
