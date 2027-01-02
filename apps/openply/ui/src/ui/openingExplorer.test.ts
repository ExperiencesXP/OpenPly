import { describe, expect, it, vi } from 'vitest';
import type { AppSource, ArchiveExplorer, RemoteExplorer } from '../data/appTypes';
import { OpeningExplorer, renderOpeningExplorer } from './openingExplorer';

const LOCAL: ArchiveExplorer = {
  fen: 'fen',
  opening: null,
  own_games: [
    { id: 'direct', opponent: 'Opponent', color: 'w', result: '1-0', started_at: 1_000, ply: 4 },
    { id: 'transposed', opponent: 'Other', color: 'b', result: '1-0', started_at: 2_000, ply: 4 },
  ],
  moves: [
    { san: 'd4', uci: 'd2d4', games: 2, wins: 1, draws: 0, losses: 1, score: 0.5, last_played: 2_000, game_ids: ['transposed', 'direct'] },
  ],
};
const REMOTE: RemoteExplorer = {
  database: 'masters',
  fen: 'fen',
  opening: null,
  white: 431551,
  draws: 610338,
  black: 326236,
  moves: [
    { uci: 'e2e4', san: 'e4', average_rating: 2390, white: 431551, draws: 610338, black: 326236, opening: { eco: 'B00', name: "King's Pawn Game", book_plies: 1 } },
  ],
  requires_token: false,
  cached: true,
};

describe('the opening explorer', () => {
  it('shows own moves, score, recency and evidence links beside the remote database', () => {
    const html = renderOpeningExplorer({ local: LOCAL, remote: REMOTE, localError: null, remoteError: null, loading: false, database: 'masters', tokenSaved: false });
    expect(html).toContain('Your games');
    expect(html).toContain('data-action="playOpeningMove"');
    expect(html).toContain('data-uci="d2d4"');
    expect(html).toContain('50%');
    expect(html).toContain('Last played');
    expect(html).toContain('data-action="openGame"');
    expect(html).toContain('data-id="transposed"');
    expect(html).toContain('data-ply="4"');
    expect(html).toContain('data-uci="e2e4"');
    expect(html).toContain('Cached');
    expect(html).toContain('Masters');
    expect(html).toContain('Lichess');
  });

  it('has useful empty states for a position with no games', () => {
    const html = renderOpeningExplorer({ local: { ...LOCAL, own_games: [], moves: [] }, remote: { ...REMOTE, white: 0, draws: 0, black: 0, moves: [] }, localError: null, remoteError: null, loading: false, database: 'masters', tokenSaved: false });
    expect(html).toContain('No games from your archive reach this position.');
    expect(html).toContain('No games in this database.');
  });

  it('lets players follow book moves without an archive match or remote data', () => {
    const local = { ...LOCAL, own_games: [], moves: [], book_moves: [{ san: 'Nxd4', uci: 'f3d4' }] };
    const html = renderOpeningExplorer({ local, remote: null, localError: null, remoteError: 'Offline', loading: false, database: 'masters', tokenSaved: false });
    expect(html).toContain('Book continuations');
    expect(html).toContain('data-action="playOpeningMove" data-uci="f3d4"');
    expect(html).toContain('>Nxd4</button>');
  });

  it('sends no position to Lichess where it shows by itself until the user turned that on', async () => {
    const source = {
      archiveOpeningExplorer: vi.fn(async () => LOCAL),
      openingExplorer: vi.fn(async () => REMOTE),
    };
    const host = { innerHTML: '', firstElementChild: null } as unknown as HTMLElement;
    const explorer = new OpeningExplorer(host, source as unknown as AppSource, async () => true);
    explorer.update({ fen: 'a', open: true, tokenSaved: false, online: false });
    explorer.setDatabase('lichess');
    await vi.waitFor(() => expect(host.innerHTML).toContain('data-uci="d2d4"'));
    expect(source.openingExplorer).not.toHaveBeenCalled();
    expect(host.innerHTML).toContain('data-action="explorerOnline"');

    explorer.update({ fen: 'a', open: true, tokenSaved: false, online: true });
    await vi.waitFor(() => expect(host.innerHTML).toContain('data-uci="e2e4"'));
    expect(source.openingExplorer).toHaveBeenCalledWith('lichess', 'a', null);
    expect(host.innerHTML).toContain('data-action="explorerOffline"');

    explorer.update({ fen: 'b', open: true, tokenSaved: false, online: false });
    await vi.waitFor(() => expect(host.innerHTML).toContain('data-action="explorerOnline"'));
    expect(source.openingExplorer).toHaveBeenCalledTimes(1);
  });

  it('puts Lichess database access behind a token setting without leaking a saved token', () => {
    const html = renderOpeningExplorer({ local: LOCAL, remote: { ...REMOTE, database: 'lichess', requires_token: true, moves: [] }, localError: null, remoteError: null, loading: false, database: 'lichess', tokenSaved: true });
    expect(html).toContain('requires an OAuth token');
    expect(html).toContain('type="password"');
    expect(html).toContain('class="ox-token-label"');
    expect(html).toContain('data-action="saveExplorerToken"');
    expect(html).not.toContain('value="test-secret-token"');
  });
});
