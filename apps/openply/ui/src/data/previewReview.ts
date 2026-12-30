import { Chess } from 'chess.js';
import type {
  ArchiveExplorer,
  ArchiveMove,
  BranchGrade,
  BranchGradeInput,
  ExplorerDatabase,
  ExplorerGame,
  PositionLookupResult,
  PositionMatch,
  RemoteExplorer,
  ReviewSeed,
} from './appTypes';
import { buildCoachNotes, enrichBranchGrade, headlineWithClass } from './coachGen';
import type {
  Color,
  EvaluationSource,
  Game,
  GameAnalysis,
  PlyAnalysis,
  PlyPosition,
  PositionEvaluation,
  ReviewBundle,
  ReviewSettings,
} from './types';
import { makeBranchFeedback, positionEvaluationAt } from '../logic/branch';
import { openingAtPly, previewOpeningAt, previewOpeningHistory } from '../logic/opening';
import { PREVIEW_CLOUD_PLIES, type PreviewGame } from './previewArchive';

export function gradePreviewBranchMove(
  input: BranchGradeInput,
  precomputedHistory: ReturnType<typeof previewOpeningHistory> | null,
  addressing: ReviewSettings['coach_addressing'],
): BranchGrade {
  const epd4 = (fen: string) => fen.trim().split(/\s+/).slice(0, 4).join(' ');
  const requestedPly = input.ply;
  const validPly = requestedPly != null && Number.isInteger(requestedPly) && requestedPly >= 1 && requestedPly <= input.game.moves.length
    ? requestedPly
    : null;
  const move = validPly != null ? input.game.moves[validPly - 1] : undefined;
  const expectedBefore = validPly == null
    ? undefined
    : validPly === 1
      ? (input.game.initial_fen || 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1')
      : input.game.moves[validPly - 2]?.fen_after;
  const onMainline = validPly != null && !!move && !!expectedBefore && move.uci === input.uci && epd4(input.fenBefore) === epd4(expectedBefore);
  const ply = onMainline ? validPly : 1;
  const history = onMainline ? (precomputedHistory ?? previewOpeningHistory(input.game)) : [];
  let bookPlies = 0;
  for (let i = 1; i < history.length; i++) {
    if (history[i]) bookPlies = i;
  }
  const isBook = onMainline && ply >= 1 && ply <= bookPlies;
  const opening = isBook ? openingAtPly(history, ply).opening : null;
  const isLastBook = isBook && ply === bookPlies;
  const feedback = makeBranchFeedback({ ...input, ply });
  if (!feedback.analysis) {
    throw new Error(feedback.message ?? 'Cannot grade branch move without evaluations on both sides.');
  }
  const think = onMainline ? (move?.think_ms ?? null) : null;
  const resolvedAddressing = addressing ?? 'you';
  const analysis: PlyAnalysis = {
    ...feedback.analysis,
    ply,
    think_ms: think,
    ...(isBook ? { class: 'book' as const, ep_loss: 0 } : {}),
  };
  let note = feedback.note;
  if (isBook) {
    const sanLine = (fen: string, pv: string[]): string[] => {
      const sans: string[] = [];
      try {
        const chess = new Chess(fen);
        for (const uci of pv) {
          const m = chess.move({ from: uci.slice(0, 2), to: uci.slice(2, 4), promotion: uci[4] });
          sans.push(m.san);
        }
      } catch {
        // Stop on illegal PV move.
      }
      return sans;
    };
    const pos: PlyPosition = {
      ply,
      fen_before: input.fenBefore,
      fen_after: input.after.fen,
      depth: input.after.depth,
      legal_moves: new Chess(input.fenBefore).moves().length,
      sacrifice: false,
      lines: (input.before?.lines ?? []).map((line) => ({
        uci: line.uci,
        score: line.score,
        pv: line.pv,
        pv_san: sanLine(input.fenBefore, line.pv),
      })),
    };
    note = buildCoachNotes(input.game, { plies: [analysis] } as GameAnalysis, [pos], resolvedAddressing)[0] ?? note;
  } else if (note) {
    note = { ...note, headline: headlineWithClass(note.headline, analysis.class) };
  }
  return enrichBranchGrade(
    {
      analysis,
      note,
      opening,
      is_last_book: isLastBook,
    },
    { ...input, ply },
    resolvedAddressing,
  );
}

export function buildPreviewReviewSeed(
  game: Game,
  g: PreviewGame,
  tpl: ReviewBundle | null,
  cloudBundles: readonly ReviewBundle[],
  liveSet: ReadonlySet<number> | undefined,
  settings: ReviewSettings,
): ReviewSeed {
  const openings = previewOpeningHistory(game);
  const total_positions = game.moves.length + 1;
  const epd4 = (fen: string) => fen.trim().split(/\s+/).slice(0, 4).join(' ');
  const startFen = game.initial_fen || 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
  const positions: Record<number, PositionEvaluation> = {};
  const sources: Record<number, EvaluationSource> = {};
  let live_count = 0;

  for (let i = 0; i < total_positions; i++) {
    const fen = i === 0 ? startFen : game.moves[i - 1]!.fen_after;
    if (liveSet?.has(i) && tpl) {
      const hit = positionEvaluationAt(tpl, fen);
      if (hit?.lines.length) {
        positions[i] = { ...hit, fen };
        sources[i] = 'desktop';
        live_count++;
        continue;
      }
    }
    if (g.analysed && tpl) {
      const hit = positionEvaluationAt(tpl, fen);
      if (hit) {
        positions[i] = { ...hit, fen };
        sources[i] = 'desktop';
        continue;
      }
    }
    if (settings.cloud_evals) {
      const key = epd4(fen);
      for (const bundle of cloudBundles) {
        const index = bundle.positions.findIndex((p) => epd4(p.fen_before) === key);
        if (index < 0 || index >= PREVIEW_CLOUD_PLIES) continue;
        const hit = positionEvaluationAt(bundle, bundle.positions[index]!.fen_before);
        if (hit?.lines.length) {
          positions[i] = { ...hit, fen };
          sources[i] = 'lichess';
          break;
        }
      }
    }
  }

  const grades: Record<number, BranchGrade> = {};
  const addressing = settings.coach_addressing ?? 'you';
  let bookPlies = 0;
  for (let i = 1; i < openings.length; i++) {
    if (openings[i]) bookPlies = i;
  }
  for (let ply = 1; ply <= game.moves.length; ply++) {
    const before = positions[ply - 1];
    const after = positions[ply];
    if (!before?.lines.length || !after?.lines.length) continue;
    if (g.analysed && tpl && !g.imported && !liveSet?.size) {
      const analysis = tpl.analysis.plies[ply - 1];
      if (analysis) {
        const isBook = analysis.class === 'book';
        grades[ply] = {
          analysis,
          note: tpl.coach[ply - 1] ?? null,
          opening: isBook ? openingAtPly(openings, ply).opening : null,
          is_last_book: isBook && ply === bookPlies,
        };
        continue;
      }
    }
    const move = game.moves[ply - 1]!;
    const fenBefore = ply === 1 ? startFen : game.moves[ply - 2]!.fen_after;
    grades[ply] = gradePreviewBranchMove(
      {
        game,
        ply,
        uci: move.uci,
        san: move.san,
        fenBefore,
        before,
        after,
      },
      openings,
      addressing,
    );
  }

  return { openings, positions, grades, sources, live_count, total_positions };
}

export function buildArchiveExplorer(
  fen: string,
  entries: readonly { game: Game; color: Color }[],
  cachedLichess: RemoteExplorer | undefined,
): ArchiveExplorer {
  const key = (value: string): string => value.trim().split(/\s+/).slice(0, 4).join(' ');
  const target = key(fen);
  const matches = (value: string): boolean => key(value) === target;
  const ownGames: ExplorerGame[] = [];
  const groups = new Map<string, ArchiveMove & { decided: number; points: number }>();
  for (const { game, color } of entries) {
    let positionPly: number | null = matches(game.initial_fen) ? 0 : null;
    let next = positionPly === 0 ? game.moves[0] : undefined;
    if (positionPly === null) {
      const index = game.moves.findIndex((move) => matches(move.fen_after));
      if (index >= 0) {
        positionPly = index + 1;
        next = game.moves[index + 1];
      }
    }
    if (positionPly === null) continue;
    ownGames.push({
      id: game.id,
      opponent: color === 'w' ? game.black.name : game.white.name,
      color,
      result: game.result,
      started_at: game.started_at,
      ply: positionPly,
    });
    if (!next) continue;
    const group = groups.get(next.uci) ?? {
      san: next.san,
      uci: next.uci,
      games: 0,
      wins: 0,
      draws: 0,
      losses: 0,
      score: 0,
      last_played: null,
      game_ids: [],
      decided: 0,
      points: 0,
    };
    group.games += 1;
    if (game.result === '1/2-1/2') {
      group.draws += 1;
      group.decided += 1;
      group.points += 0.5;
    } else if ((game.result === '1-0' && color === 'w') || (game.result === '0-1' && color === 'b')) {
      group.wins += 1;
      group.decided += 1;
      group.points += 1;
    } else if (game.result !== '*') {
      group.losses += 1;
      group.decided += 1;
    }
    group.last_played = Math.max(group.last_played ?? Number.MIN_SAFE_INTEGER, game.started_at ?? Number.MIN_SAFE_INTEGER);
    group.game_ids.push(game.id);
    groups.set(next.uci, group);
  }
  ownGames.sort((a, b) => (b.started_at ?? -1) - (a.started_at ?? -1));
  const moves = [...groups.values()].map((group) => ({
    ...group,
    score: group.decided > 0 ? group.points / group.decided : 0,
    last_played: group.last_played === Number.MIN_SAFE_INTEGER ? null : group.last_played,
  }));
  moves.sort((a, b) => b.games - a.games || (b.last_played ?? -1) - (a.last_played ?? -1) || a.san.localeCompare(b.san));
  return {
    fen,
    opening: previewOpeningAt(fen),
    own_games: ownGames,
    moves,
    cached_lichess: cachedLichess ? { ...cachedLichess, cached: true } : null,
  };
}

export function previewRemoteExplorer(database: ExplorerDatabase, fen: string): RemoteExplorer {
  const start = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
  const afterE4 = 'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1';
  const sample = fen === start
    ? [
        { uci: 'e2e4', san: 'e4', average_rating: 2390, white: 431551, draws: 610338, black: 326236, opening: { eco: 'B00', name: "King's Pawn Game", book_plies: 1 } },
        { uci: 'd2d4', san: 'd4', average_rating: 2405, white: 342556, draws: 488326, black: 239633, opening: { eco: 'A40', name: "Queen's Pawn Game", book_plies: 1 } },
      ]
    : fen === afterE4
      ? [
          { uci: 'c7c5', san: 'c5', average_rating: 2388, white: 191340, draws: 232002, black: 167112, opening: { eco: 'B20', name: 'Sicilian Defense', book_plies: 2 } },
          { uci: 'e7e5', san: 'e5', average_rating: 2379, white: 170214, draws: 224411, black: 151204, opening: { eco: 'C20', name: "King's Pawn Game", book_plies: 2 } },
        ]
      : [];
  const white = sample.reduce((sum, move) => sum + move.white, 0);
  const draws = sample.reduce((sum, move) => sum + move.draws, 0);
  const black = sample.reduce((sum, move) => sum + move.black, 0);
  return {
    database,
    fen,
    opening: previewOpeningAt(fen),
    white,
    draws,
    black,
    moves: sample,
    requires_token: false,
    cached: false,
  };
}

export function findPositionMatches(
  fen: string,
  games: readonly Game[],
  currentGameId: string | null | undefined,
  limit: number,
): PositionLookupResult {
  const epd = (value: string) => {
    const parts = value.trim().split(/\s+/);
    if (parts.length < 4) return parts.slice(0, 4).join(' ');
    let ep = parts[3]!;
    if (ep !== '-') {
      try {
        const fullFen = parts.length === 4 ? `${parts.join(' ')} 0 1` : value.trim();
        const board = new Chess(fullFen);
        const hasLegalEp = board.moves({ verbose: true }).some((m) => m.isEnPassant());
        if (!hasLegalEp) ep = '-';
      } catch {
        ep = '-';
      }
    }
    return `${parts[0]} ${parts[1]} ${parts[2]} ${ep}`;
  };
  const targetEpd = epd(fen);
  const matches: PositionMatch[] = [];
  for (const game of games) {
    const isCurrent = currentGameId === game.id;
    const opening = game.opening?.name?.trim() || null;
    if (epd(game.initial_fen || 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1') === targetEpd) {
      const next = game.moves[0];
      matches.push({
        game_id: game.id,
        ply: 0,
        white: game.white.name,
        black: game.black.name,
        user_color: game.user_color,
        result: game.result,
        started_at: game.started_at,
        opening,
        played_san: next?.san ?? null,
        played_uci: next?.uci ?? null,
        is_current_game: isCurrent,
      });
    }
    for (let i = 0; i < game.moves.length; i++) {
      const mv = game.moves[i]!;
      if (epd(mv.fen_after) === targetEpd) {
        const next = game.moves[i + 1];
        matches.push({
          game_id: game.id,
          ply: i + 1,
          white: game.white.name,
          black: game.black.name,
          user_color: game.user_color,
          result: game.result,
          started_at: game.started_at,
          opening,
          played_san: next?.san ?? null,
          played_uci: next?.uci ?? null,
          is_current_game: isCurrent,
        });
      }
    }
  }
  matches.sort((a, b) =>
    Number(a.is_current_game) - Number(b.is_current_game) ||
    (b.started_at ?? -Infinity) - (a.started_at ?? -Infinity) ||
    a.game_id.localeCompare(b.game_id) ||
    a.ply - b.ply,
  );
  const clamped = Math.max(1, Math.min(500, limit));
  return {
    fen,
    normalized_epd: targetEpd,
    total_matches: matches.length,
    matches: matches.slice(0, clamped),
    indexed_games: games.length,
    total_games: games.length,
    index_complete: true,
  };
}
