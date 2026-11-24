import type { DeepLinkEvent } from '../data/appTypes';

/** Where the app is. The hash carries it, so reloads, links and the browser build all agree. */
export type Route =
  | { name: 'library'; player?: string }
  | { name: 'review'; gameId: string }
  | { name: 'import'; source?: 'chesscom' | 'lichess'; user?: string; pgn?: string }
  | { name: 'insights' }
  | { name: 'settings'; section?: string };

export const ROUTE_NAMES = ['library', 'insights', 'review', 'import', 'settings'] as const;
export type RouteName = (typeof ROUTE_NAMES)[number];

export const DEFAULT_ROUTE: Route = { name: 'library' };

/** `#/review/chesscom:123` -> a route. Anything unknown falls back to the library. */
export function parseRoute(hash: string): Route {
  const raw = hash.replace(/^#\/?/, '');
  const [path = '', query = ''] = raw.split('?', 2);
  const params = new URLSearchParams(query);
  const parts = path.split('/').filter(Boolean);
  switch (parts[0]) {
    case 'review': {
      const id = parts.slice(1).join('/');
      return id ? { name: 'review', gameId: safeDecode(id) } : DEFAULT_ROUTE;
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
      return { name: 'insights' };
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

export function formatRoute(route: Route): string {
  switch (route.name) {
    case 'review':
      return `#/review/${encodeURIComponent(route.gameId)}`;
    case 'import': {
      const q = new URLSearchParams();
      if (route.source) q.set('source', route.source);
      if (route.user) q.set('user', route.user);
      const s = q.toString();
      return s ? `#/import?${s}` : '#/import';
    }
    case 'insights':
      return '#/insights';
    case 'settings':
      return route.section ? `#/settings?section=${encodeURIComponent(route.section)}` : '#/settings';
    case 'library':
      return route.player ? `#/library?player=${encodeURIComponent(route.player)}` : '#/library';
  }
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
      return { name: 'library', player: link.username };
    case 'insights':
      return { name: 'insights' };
  }
}

export function sameRoute(a: Route, b: Route): boolean {
  return formatRoute(a) === formatRoute(b) && (a.name !== 'import' || b.name !== 'import' || a.pgn === b.pgn);
}
