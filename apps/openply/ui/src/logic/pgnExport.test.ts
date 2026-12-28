import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { AnalysisTree, treeFromText } from './analysisTree';
import { bookmarksToExportPayload, markPgnLocalOnly, pgnIsLocalOnly, renderAnnotatedPgn } from './pgnExport';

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

describe('the mark of a screenshot position', () => {
  it('is added once, inside the headers, and survives a re-import', () => {
    const fen = '6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1';
    const pgn = new AnalysisTree(fen).toPgn('Study');
    expect(pgnIsLocalOnly(pgn)).toBe(false);
    const marked = markPgnLocalOnly(pgn);
    expect(marked).toContain('[Event "Study"]\n[OpenPlyLocalOnly "1"]\n[SetUp');
    expect(pgnIsLocalOnly(marked)).toBe(true);
    expect(markPgnLocalOnly(marked)).toBe(marked);
    expect(pgnIsLocalOnly('\uFEFF[ openplylocalonly  "1" ]\r\n\r\n1. e4 *')).toBe(true);
    expect(pgnIsLocalOnly('[OpenPlyLocalOnly "0"]')).toBe(false);
    for (const marked of [
      '[Event "x"] [OpenPlyLocalOnly "1"] [White "a"]\n\n1. e4 *',
      '[OpenPlyLocalOnly "1"] 1. e4 *',
      '[Event "x"]\r[OpenPlyLocalOnly "1"]\r\r1. e4 *',
      '[Event "a \\"b\\" ]"][OpenPlyLocalOnly " 1 "',
    ]) {
      expect(pgnIsLocalOnly(marked), marked).toBe(true);
    }
    expect(pgnIsLocalOnly('[Event "[OpenPlyLocalOnly \\"1\\"]"]\n\n1. e4 *')).toBe(false);
    expect(pgnIsLocalOnly('{ [OpenPlyLocalOnly "1"] } 1. e4 *')).toBe(false);
    expect(markPgnLocalOnly('[Event "x"] 1. e4\ne5 *')).toBe(
      '[OpenPlyLocalOnly "1"]\n\n[Event "x"] 1. e4\ne5 *',
    );
    expect(treeFromText(marked)?.root.fen).toBe(fen);
    expect(markPgnLocalOnly('1. e4 *')).toBe('[OpenPlyLocalOnly "1"]\n\n1. e4 *');
  });
});
