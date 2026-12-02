import { describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { computeLayout } from '../logic/layout';
import { initialState, type AppState } from '../state/store';
import { renderCoach } from './coach';
import { renderControls } from './controls';
import {
  renderComparePanel,
  renderFindInGamesPanel,
  renderGradeExplainCard,
  renderPlayoutPanel,
  renderSpoilerRevealPanel,
  renderTablebasePanel,
  renderThreatPanel,
} from './reviewPanels';

async function baseState(): Promise<AppState> {
  const bundle = await new FixtureSource().getBundle('game-1');
  return {
    ...initialState(1280, 800),
    bundle,
    gameId: bundle.game.id,
    screen: 'review',
    ply: 1,
    layout: computeLayout(1280, 800, false),
  };
}

describe('Review feature UI renderers', () => {
  it('renders spoiler-free coach and controls hiding grades while unrevealed', async () => {
    const s = await baseState();
    const hidden: AppState = {
      ...s,
      spoilerFree: { side: 'both', revealed: false, choices: {} },
    };
    const coach = renderCoach(hidden);
    expect(coach.html).toContain('Spoiler-free replay');
    expect(coach.html).toContain('Reveal game');
    expect(coach.html).not.toContain('Why this grade?');

    const controls = renderControls(hidden);
    expect(controls).toContain('revealSpoilerFree');
    expect(controls).toContain('exitSpoilerFree');
  });

  it('renders Compare, Threat, Playout, Spoiler Reveal, Grade Explain, Tablebase, and Find-in-games panels', async () => {
    const s = await baseState();

    const cmpHtml = renderComparePanel({
      ...s,
      compare: {
        ply: 1,
        rootFen: s.bundle!.positions[0]!.fen_before,
        activeId: 'played',
        candidates: [
          {
            id: 'played',
            kind: 'played',
            label: 'Played',
            rank: null,
            uci: 'e2e4',
            san: 'e4',
            cls: 'best',
            score: { kind: 'cp', value: 25 },
            ucis: ['e2e4', 'e7e5'],
            sans: ['e4', 'e5'],
            fens: [s.bundle!.positions[0]!.fen_before, s.bundle!.positions[0]!.fen_after],
            idx: 1,
          },
        ],
      },
    });
    expect(cmpHtml).toContain('Compare candidates');
    expect(cmpHtml).toContain('Step each line independently');

    const threatHtml = renderThreatPanel({
      ...s,
      threat: {
        ply: 1,
        loading: false,
        error: null,
        tab: 'defence',
        idx: 0,
        fens: [],
        ucis: [],
        sans: [],
        arrows: [],
        report: {
          fen_before: s.bundle!.positions[0]!.fen_before,
          fen_after: s.bundle!.positions[0]!.fen_after,
          threat: null,
          punishment: null,
          defence: null,
          defence_supported: false,
          threat_note: 'Threat note',
          punishment_note: 'Punish note',
          defence_note: 'Defence unavailable',
        },
      },
    });
    expect(threatHtml).toContain("Opponent's threat");
    expect(threatHtml).toContain('Defence unavailable');

    const gradeHtml = renderGradeExplainCard({
      ...s,
      gradeExplainOpen: true,
      gradeChanges: {
        1: {
          ply: 1,
          fromClass: 'mistake',
          toClass: 'inaccuracy',
          fromDepth: 10,
          toDepth: 18,
          fromEpLoss: 0.16,
          toEpLoss: 0.08,
        },
      },
    });
    expect(gradeHtml).toContain('Evaluation loss');
    expect(gradeHtml).toContain('Grade changed on a deeper pass (10 → 18)');
    expect(gradeHtml).toContain('Before the move: depth');

    const tbHtml = renderTablebasePanel({
      ...s,
      tablebase: {
        open: true,
        loading: false,
        fen: '8/8/8/8/8/5k2/p7/R5K1 w - - 80 60',
        error: null,
        report: {
          fen: '8/8/8/8/8/5k2/p7/R5K1 w - - 80 60',
          eligible: true,
          piece_count: 4,
          halfmove_clock: 80,
          plies_to_fifty: 20,
          requires_opt_in: false,
          network_enabled: true,
          reason: null,
          outcome: 'win',
          raw_category: 'cursed-win',
          fifty_move_draw: false,
          dtz: 1,
          dtm: 9,
          moves: [
            {
              uci: 'a1a2',
              san: 'Rxa2',
              outcome: 'win',
              raw_category: 'loss',
              fifty_move_draw: false,
              zeroing: true,
              dtm: -8,
              dtz: -8,
              checkmate: false,
              stalemate: false,
              insufficient_material: false,
              plies_to_fifty: 100,
            },
          ],
        },
      },
    });
    expect(tbHtml).toContain('Tablebase (Syzygy)');
    expect(tbHtml).toContain('Rxa2');

    const pmHtml = renderFindInGamesPanel({
      ...s,
      positionMatches: {
        open: true,
        loading: false,
        fen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
        error: null,
        result: {
          fen: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
          normalized_epd: 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -',
          total_matches: 1,
          matches: [
            {
              game_id: 'game-9',
              ply: 4,
              played_san: 'Bc4',
              played_uci: 'f1c4',
              white: 'Alice',
              black: 'Bob',
              user_color: 'w',
              opening: null,
              result: '1-0',
              started_at: null,
              is_current_game: false,
            },
          ],
        },
      },
    });
    expect(pmHtml).toContain('Alice vs Bob');
    expect(pmHtml).toContain('data-ply="4"');

    const sfReveal = renderSpoilerRevealPanel({
      ...s,
      spoilerFree: {
        side: 'both',
        revealed: true,
        choices: {
          1: {
            ply: 1,
            color: 'w',
            chosenUci: 'e2e4',
            chosenSan: 'e4',
            originalUci: 'e2e4',
            originalSan: 'e4',
            originalClass: 'best',
            bestUci: 'e2e4',
            bestSan: 'e4',
            matchedOriginal: true,
            matchedBest: true,
          },
        },
      },
    });
    expect(sfReveal).toContain('Choices vs Original');
    expect(sfReveal).toContain('1/1 matched the game move');

    const poHtml = renderPlayoutPanel({
      ...s,
      playout: {
        fromPly: 2,
        startFen: s.bundle!.positions[1]!.fen_after,
        userColor: 'w',
        rating: 1600,
        fen: s.bundle!.positions[1]!.fen_after,
        lastMove: null,
        hintArrow: null,
        moves: [],
        busy: false,
        finished: false,
        result: '*',
        feedback: 'Play your move against Stockfish.',
        comparison: null,
        inspect: null,
      },
    });
    expect(poHtml).toContain('Play out from ply 2');
    expect(poHtml).toContain('Stockfish (1600)');
  });
});
