import { t as tr } from '../i18n';
import type { Game } from '../data/types';

/** The game the grader and coach templates need; the analysis board has no players or clock. */
export function boardGame(rootFen: string): Game {
  const nobody = { name: tr('nav.analysis'), rating: null, title: null };
  return {
    id: 'analysis-board',
    platform: 'unknown',
    external_id: null,
    url: null,
    white: nobody,
    black: nobody,
    user_color: null,
    result: '*',
    termination: null,
    time_control: { raw: '-', initial_ms: 0, increment_ms: 0, delay_ms: 0, delay_kind: 'none', periods: [], daily_seconds_per_move: null, speed: null, speed_origin: 'derived' },
    rated: null,
    started_at: null,
    initial_fen: rootFen,
    moves: [],
    opening: null,
  };
}
