import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { bookmarksToExportPayload, renderAnnotatedPgn } from './pgnExport';

describe('annotated PGN export and reimport verification', () => {
  it('exports selected grades, saved variations, and notes and verifies reimport', async () => {
    const bundle = await new FixtureSource().getBundle('game-1');
    const { variations, notes } = bookmarksToExportPayload(
      [
        {
          gameId: bundle.game.id,
          ply: 1,
          position: 'Ply 1 · e4',
          game: 'Test',
          note: 'Key opening choice',
          branches: [
            {
              id: 'b1',
              name: 'Sicilian try',
              rootFen: bundle.positions[0]!.fen_after,
              createdAt: 100,
              moves: [
                {
                  id: 'n1',
                  uci: 'c7c5',
                  san: 'c5',
                  fen: '',
                  note: 'Sharp asymmetric defense',
                  children: [],
                },
              ],
            },
          ],
        },
      ],
      bundle.game.id,
      null,
      true,
      true,
    );

    const exported = renderAnnotatedPgn(bundle, {
      game_id: bundle.game.id,
      include_grades: true,
      selected_classes: ['blunder', 'mistake'],
      include_evals: true,
      include_clocks: true,
      include_coach_notes: true,
      variations,
      notes,
    });

    expect(exported.verified).toBe(true);
    expect(exported.warning).toBeNull();
    expect(exported.reimported_plies).toBe(bundle.game.moves.length);
    expect(exported.pgn).toContain('Key opening choice');
    expect(exported.pgn).toContain('({ Sicilian try } 1... c5 { Sharp asymmetric defense })');
    expect(exported.pgn).toContain('[%eval');
  });
});
