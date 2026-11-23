import game1 from '../../fixtures/game-1.json';
import game2 from '../../fixtures/game-2.json';
import game3 from '../../fixtures/game-3.json';
import { buildCoachNotes, buildSummaryLine } from './coachGen';
import { buildFromFixture, type Fixture } from './derive';
import type { ReviewSource } from './source';
import {
  DEFAULT_SETTINGS,
  type CoachNote,
  type Game,
  type GameAnalysis,
  type ReviewBundle,
  type ReviewSettings,
  type Span,
} from './types';

const FIXTURES: Record<string, Fixture> = {
  'game-1': game1 as unknown as Fixture,
  'game-2': game2 as unknown as Fixture,
  'game-3': game3 as unknown as Fixture,
};

/** The archive owner in the design fixtures (decides the default board orientation). */
const FIXTURE_USER = 'thibault';

const SETTINGS_KEY = 'openply.review.settings.v1';

/** Browser-only ReviewSource: real analysed fixtures, generated coach notes, localStorage settings. */
export class FixtureSource implements ReviewSource {
  private cache = new Map<string, ReviewBundle>();

  async listGames(): Promise<{ id: string; title: string; subtitle: string }[]> {
    return Object.entries(FIXTURES).map(([id, fx]) => ({
      id,
      title: `${fx.headers['White'] ?? '?'} vs ${fx.headers['Black'] ?? '?'}`,
      subtitle: `${fx.headers['Opening'] ?? 'Game'} \u00b7 ${fx.headers['Result'] ?? '*'}`,
    }));
  }

  async getBundle(id: string): Promise<ReviewBundle> {
    const hit = this.cache.get(id);
    if (hit) return hit;
    const fx = FIXTURES[id];
    if (!fx) throw new Error(`Unknown fixture game: ${id}`);
    const { game, analysis, positions } = buildFromFixture(fx, id, FIXTURE_USER);
    const bundle: ReviewBundle = {
      game,
      analysis,
      positions,
      coach: buildCoachNotes(game, analysis, positions),
      summaryLine: buildSummaryLine(game, analysis),
    };
    this.cache.set(id, bundle);
    return bundle;
  }

  async getGame(id: string): Promise<Game> {
    return (await this.getBundle(id)).game;
  }
  async getAnalysis(id: string): Promise<GameAnalysis> {
    return (await this.getBundle(id)).analysis;
  }
  async getCoachNotes(id: string): Promise<CoachNote[]> {
    return (await this.getBundle(id)).coach;
  }
  async getSummaryLine(id: string): Promise<Span[]> {
    return (await this.getBundle(id)).summaryLine;
  }

  async getSettings(): Promise<ReviewSettings> {
    try {
      const raw = localStorage.getItem(SETTINGS_KEY);
      if (raw) return { ...DEFAULT_SETTINGS, ...(JSON.parse(raw) as Partial<ReviewSettings>) };
    } catch {
      /* corrupt or unavailable storage: fall back to defaults */
    }
    return { ...DEFAULT_SETTINGS };
  }

  async setSettings(settings: ReviewSettings): Promise<ReviewSettings> {
    try {
      localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
    } catch {
      /* storage unavailable (private mode): settings stay in memory for this session */
    }
    return settings;
  }
}
