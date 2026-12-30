import { describe, expect, it, vi } from 'vitest';
import type { PositionLookupResult } from '../data/appTypes';
import { nextPositionSearchLimit, PositionMatchesPanel, renderPositionMatchesBody } from './positionMatches';

class FakeHost {
  hidden = true;
  innerHTML = '';
  attrs = new Map<string, string>();
  private clickHandler: ((event: Event) => void) | null = null;

  setAttribute(name: string, value: string): void {
    this.attrs.set(name, value);
  }

  addEventListener(type: string, fn: (event: Event) => void): void {
    if (type === 'click') this.clickHandler = fn;
  }

  click(dataset: Record<string, string>): void {
    const target = {
      closest: (sel: string) => (sel === '[data-pm]' ? { dataset } : null),
    };
    this.clickHandler?.({ target } as unknown as Event);
  }
}

const sampleResult = (over: Partial<PositionLookupResult> = {}): PositionLookupResult => ({
  fen: 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1',
  normalized_epd: 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -',
  total_matches: 1,
  indexed_games: 10,
  total_games: 10,
  index_complete: true,
  matches: [
    {
      game_id: 'pgn:game-1',
      ply: 1,
      white: 'PlayerA',
      black: 'PlayerB',
      user_color: 'w',
      result: '1-0',
      started_at: null,
      opening: 'King Pawn',
      played_san: 'e5',
      played_uci: 'e7e5',
      is_current_game: false,
    },
  ],
  ...over,
});

describe('position search UI', () => {
  it('renders indexing progress, match counts, pagination and escapes names', () => {
    const html = renderPositionMatchesBody(
      {
        loading: false,
        error: null,
        result: sampleResult({
          total_matches: 150,
          indexed_games: 42_000,
          total_games: 100_000,
          index_complete: false,
          matches: [
            {
              ...sampleResult().matches[0]!,
              white: '<b>PlayerA</b>',
            },
          ],
        }),
      },
      { attr: 'pm', openAction: 'open', moreAction: 'more' },
    );
    expect(html).toContain('42,000');
    expect(html).toContain('100,000');
    expect(html).toContain('&lt;b&gt;PlayerA&lt;/b&gt;');
    expect(html).toContain('Showing 1 of 150 matches');
    expect(html).toContain('data-pm="more"');
  });

  it('steps pagination limits cleanly up to 500', () => {
    expect(nextPositionSearchLimit(100)).toBe(250);
    expect(nextPositionSearchLimit(250)).toBe(500);
    expect(nextPositionSearchLimit(500)).toBe(500);
  });

  it('opens a matched game at its exact ply and re-queries on position changes', async () => {
    const host = new FakeHost();
    const reviewFindPosition = vi.fn(async () => sampleResult());
    const openGame = vi.fn();
    const onToggle = vi.fn();
    const panel = new PositionMatchesPanel(host as unknown as HTMLElement, {
      source: { reviewFindPosition },
      openGame,
      onToggle,
    });

    panel.toggle('fen-1', null);
    await Promise.resolve();
    expect(onToggle).toHaveBeenCalledWith(true);
    expect(host.hidden).toBe(false);
    expect(reviewFindPosition).toHaveBeenCalledWith('fen-1', null, 100);
    expect(host.innerHTML).toContain('PlayerA vs PlayerB');

    host.click({ pm: 'open', id: 'pgn:game-1', ply: '1' });
    expect(openGame).toHaveBeenCalledWith('pgn:game-1', 1);

    panel.setPosition('fen-2', 'pgn:game-1');
    await Promise.resolve();
    expect(reviewFindPosition).toHaveBeenCalledWith('fen-2', 'pgn:game-1', 100);

    host.click({ pm: 'close' });
    expect(panel.isOpen).toBe(false);
    expect(host.hidden).toBe(true);
    expect(onToggle).toHaveBeenLastCalledWith(false);
  });
});
