/**
 * Stand-in coach for FixtureSource: simple deterministic notes built from class + best move +
 * eval, in the exact `CoachNote` span shape of crates/openply-coach. The real coach (motif
 * detection, large template set) replaces this behind the same `ReviewSource`.
 */
import { documentLanguage } from '../i18n/locale';
import { formatScore, toWhitePov } from '../logic/evalmath';
import { formatClock, formatThink } from '../logic/clock';
import { PIECE_NAMES, forkTargets, newPin, materialBalance, playUci } from './chessutil';
import type { BranchGrade, BranchGradeInput } from './appTypes';
import type {
  Arrow,
  CoachAddressing,
  CoachNote,
  CoachReply,
  Game,
  GameAnalysis,
  MoveClass,
  Opening,
  PlyAnalysis,
  PlyPosition,
  ReviewBundle,
  Score,
  Span,
  VisualButton,
} from './types';
import { retryEligible } from './types';
import { Chess } from 'chess.js';
import type { Square } from 'chess.js';

const t = (text: string): Span => ({ kind: 'text', text });
const mv = (san: string, uci: string): Span => ({ kind: 'move', san, uci });
const sq = (text: string, square: string): Span => ({ kind: 'square', text, square });
const ev = (s: Score, color: 'w' | 'b'): Span => ({ kind: 'eval', text: formatScore(toWhitePov(s, color)) });

/** Deterministic variety: same inputs, same text; neighbouring plies pick different templates. */
function pick<T>(items: readonly T[], ply: number, salt = 0): T {
  const h = (ply * 2654435761 + salt * 40503) >>> 0;
  return items[h % items.length] as T;
}

function describeMove(uci: string, fen: string, san: string) {
  const r = playUci(fen, uci);
  if (!r) return null;
  const { move, chess } = r;
  return {
    move,
    chess,
    san: move.san || san,
    capturedName: move.captured ? PIECE_NAMES[move.captured] : null,
    isCheck: move.san.includes('+') || move.san.includes('#'),
    isMate: move.san.includes('#'),
  };
}

function fianchettoIdea({ move, chess }: NonNullable<ReturnType<typeof describeMove>>): Span[] | null {
  const flank = move.to[0];
  if (move.captured || (flank !== 'b' && flank !== 'g')) return null;
  const white = move.color === 'w';
  const wing = flank === 'g' ? 'kingside' : 'queenside';
  const bishopFile = flank === 'g' ? 'f' : 'c';
  const home: Square = `${bishopFile}${white ? '1' : '8'}`;
  const entry: Square = `${flank}${white ? '2' : '7'}`;
  if (move.piece === 'p' && move.from === entry) {
    const bishop = chess.get(home);
    return bishop?.type === 'b' && bishop.color === move.color
      ? [t('The pawn clears '), sq(entry, entry), t(` for a possible ${wing} fianchetto.`)] : null;
  }
  if (move.piece !== 'b' || move.from !== home || move.to !== entry) return null;
  const advancedPawn = (white ? ['3', '4'] : ['6', '5']).some(rank => {
    const pawn = chess.get(`${flank}${rank}` as Square);
    return pawn?.type === 'p' && pawn.color === move.color;
  });
  if (!advancedPawn) return null;

  const why = [t('The bishop develops to '), sq(entry, entry),
    t(`, completing the ${wing} fianchetto on the long diagonal.`)];
  const inside: Square = `${bishopFile}${white ? '3' : '6'}`;
  const blocker = chess.get(inside);
  if (blocker) {
    why.push(t(` The ${PIECE_NAMES[blocker.type]} on `), sq(inside, inside), t(' currently blocks the diagonal.'));
  } else {
    const centre: Square = `${flank === 'g' ? 'e' : 'd'}${white ? '4' : '5'}`;
    why.push(t(' Its line reaches '), sq(centre, centre), t('.'));
  }
  return why;
}

function moveIdea(played: NonNullable<ReturnType<typeof describeMove>>) {
  const { move, chess } = played;
  if (chess.isGameOver()) return null;
  const nameOn = (square: Square) => sq(`${PIECE_NAMES[chess.get(square)!.type]} on ${square}`, square);
  const forks = forkTargets(chess, move);
  if (forks.length >= 2) {
    return { forks, why: [t('The '), nameOn(move.to), t(' forks the '), nameOn(forks[0]!),
      t(' and the '), nameOn(forks[1]!), t('.')] };
  }
  const pin = newPin(chess, move);
  if (pin) {
    const { attacker, front, back } = pin;
    const pinType = chess.get(back)!.type === 'k' ? 'an absolute pin' : 'a relative pin';
    return { forks, why: [t('The '), nameOn(attacker), t(' holds the '), nameOn(front),
      t(` in ${pinType} to the `), nameOn(back), t('.')] };
  }
  const why = fianchettoIdea(played);
  return why && !played.isCheck && !new Chess(move.before).inCheck() ? { forks, why } : null;
}

function pawnControls(square: string, color: 'w' | 'b'): string[] {
  const file = square.charCodeAt(0) - 97;
  const rank = Number(square[1]);
  const next = rank + (color === 'w' ? 1 : -1);
  if (next < 1 || next > 8) return [];
  return [file - 1, file + 1]
    .filter((f) => f >= 0 && f < 8)
    .map((f) => `${String.fromCharCode(97 + f)}${next}`);
}

function knightControls(square: string): string[] {
  const file = square.charCodeAt(0) - 97;
  const rank = Number(square[1]) - 1;
  const controls = [
    [-2, -1], [-2, 1], [-1, -2], [-1, 2],
    [1, -2], [1, 2], [2, -1], [2, 1],
  ]
    .map(([df, dr]) => [file + (df as number), rank + (dr as number)] as const)
    .filter(([f, r]) => f >= 0 && f < 8 && r >= 0 && r < 8)
    .map(([f, r]) => `${String.fromCharCode(97 + f)}${r + 1}`);
  const central = ['d4', 'e4', 'd5', 'e5'].filter((sq) => controls.includes(sq));
  return central.length ? central : controls.slice(0, 3);
}

function squareSpans(squares: string[]): Span[] {
  const out: Span[] = [];
  squares.forEach((square, i) => {
    if (i > 0) out.push(t(i === squares.length - 1 ? ' and ' : ', '));
    out.push(sq(square, square));
  });
  return out;
}

function rayControls(chess: Chess, square: string, piece: 'b' | 'r' | 'q'): string[] {
  const directions: Record<typeof piece, [number, number][]> = {
    b: [[-1, -1], [-1, 1], [1, -1], [1, 1]],
    r: [[-1, 0], [1, 0], [0, -1], [0, 1]],
    q: [[-1, -1], [-1, 1], [1, -1], [1, 1], [-1, 0], [1, 0], [0, -1], [0, 1]],
  };
  const file = square.charCodeAt(0) - 97;
  const rank = Number(square[1]) - 1;
  const out: string[] = [];
  for (const [df, dr] of directions[piece]) {
    for (let n = 1; n < 8; n++) {
      const f = file + df * n;
      const r = rank + dr * n;
      if (f < 0 || f >= 8 || r < 0 || r >= 8) break;
      const target = `${String.fromCharCode(97 + f)}${r + 1}`;
      out.push(target);
      if (chess.get(target as Square)) break;
    }
  }
  const central = ['d4', 'e4', 'd5', 'e5'].filter((sq) => out.includes(sq));
  return [...central, ...out.filter((sq) => !central.includes(sq))].slice(0, 3);
}

interface Actor {
  subj: string;
  Subj: string;
  obj: string;
  poss: string;
  Poss: string;
  secondPerson: boolean;
}

function actorFor(game: Game, color: 'w' | 'b', addressing: CoachAddressing): Actor {
  if (addressing === 'you' && game.user_color) {
    if (game.user_color === color) {
      return { subj: 'you', Subj: 'You', obj: 'you', poss: 'your', Poss: 'Your', secondPerson: true };
    }
    return {
      subj: 'your opponent',
      Subj: 'Your opponent',
      obj: 'your opponent',
      poss: 'your opponent\u2019s',
      Poss: 'Your opponent\u2019s',
      secondPerson: false,
    };
  }
  if (addressing === 'names') {
    const raw = (color === 'w' ? game.white.name : game.black.name).trim();
    const other = (color === 'w' ? game.black.name : game.white.name).trim();
    const usable = (n: string) => n.length > 0 && n !== '?' && !/^unknown$/i.test(n);
    if (usable(raw) && raw.toLowerCase() !== other.toLowerCase()) {
      const poss = raw.endsWith('s') || raw.endsWith('S') ? `${raw}\u2019` : `${raw}\u2019s`;
      return { subj: raw, Subj: raw, obj: raw, poss, Poss: poss, secondPerson: false };
    }
  }
  const label = color === 'w' ? 'White' : 'Black';
  return { subj: label, Subj: label, obj: label, poss: `${label}\u2019s`, Poss: `${label}\u2019s`, secondPerson: false };
}

export function bookWhy(
  game: Game,
  p: PlyAnalysis,
  played: NonNullable<ReturnType<typeof describeMove>>,
  idea = moveIdea(played),
  addressing: CoachAddressing = 'you',
  opening: Opening | null = game.opening ?? null,
  isLastBook: boolean = game.opening?.book_plies === p.ply,
): Span[] {
  const from = p.uci.slice(0, 2);
  const to = p.uci.slice(2, 4);
  const why: Span[] = [];
  const central = ['d4', 'e4', 'd5', 'e5'].includes(to);
  const side = actorFor(game, p.color, addressing).obj;
  const done = (): Span[] => {
    if (isLastBook && opening) {
      const eco = opening.eco ? ` (${opening.eco})` : '';
      why.push(t(` This is the last book move in ${opening.name}${eco}; the next move leaves recognised opening theory.`));
    }
    return why;
  };

  if (idea) {
    why.push(...idea.why);
    return done();
  }

  if (played.move.piece === 'p') {
    if (played.move.captured) {
      why.push(
        t(`The ${from[0]}-pawn captures the ${played.capturedName} on `),
        sq(to, to),
        t(central && !['d', 'e'].includes(from[0] as string) ? ', trading a flank pawn for a central pawn' : ', changing the pawn structure'),
        t(` and leaving the ${from[0]}-file half-open for ${side}.`),
      );
      return done();
    }
    const controls = pawnControls(to, p.color);
    why.push(t(`The ${from[0]}-pawn ${central ? 'occupies the centre on ' : 'takes space on '}`), sq(to, to));
    if (controls.length) why.push(t(' and controls '), ...squareSpans(controls));
    why.push(t('.'));
    const queen = p.color === 'w' ? 'd1' : 'd8';
    if (from[0] === 'e') {
      const bishop = p.color === 'w' ? 'f1' : 'f8';
      why.push(t(` Moving off ${from} opens lines for the ${queen} queen and ${bishop}-bishop.`));
    } else if (from[0] === 'd') {
      const bishop = p.color === 'w' ? 'c1' : 'c8';
      why.push(t(` Moving off ${from} opens the ${bishop}-bishop’s diagonal.`));
    } else if (from[0] === 'c') {
      why.push(t(` Moving off ${from} opens the ${queen} queen’s queenside diagonal.`));
    }
    return done();
  }

  const moved = PIECE_NAMES[played.move.piece];
  if (played.move.captured) {
    why.push(t(`The ${moved} captures the ${played.capturedName} on `), sq(to, to));
    if (played.move.piece === 'n') {
      why.push(t(central ? ', taking a central post and contesting ' : ' and contesting '), ...squareSpans(knightControls(to)));
    } else if (played.move.piece === 'b' || played.move.piece === 'r' || played.move.piece === 'q') {
      why.push(t(' and controlling '), ...squareSpans(rayControls(played.chess, to, played.move.piece)));
    }
    why.push(t('.'));
    return done();
  }

  if (played.move.piece === 'n') {
    why.push(t('The knight develops from '), sq(from, from), t(' to '), sq(to, to), t(', contesting '), ...squareSpans(knightControls(to)), t('.'));
    if (from === 'g1' || from === 'g8') why.push(t(` Clearing ${from} also makes room for the king to castle.`));
  } else if (played.move.piece === 'b') {
    why.push(t('The bishop develops from '), sq(from, from), t(' to '), sq(to, to), t(', controlling '), ...squareSpans(rayControls(played.chess, to, 'b')), t('.'));
    if (from === 'f1' || from === 'f8') why.push(t(` Clearing ${from} also makes castling possible.`));
  } else if (played.move.piece === 'r') {
    const filePieces = played.chess.board().flat().filter((piece) => piece?.square[0] === to[0]);
    const ownPawn = filePieces.some((piece) => piece?.type === 'p' && piece.color === p.color);
    const anyPawn = filePieces.some((piece) => piece?.type === 'p');
    const fileKind = anyPawn ? (ownPawn ? `the ${to[0]}-file` : `a half-open ${to[0]}-file`) : `an open ${to[0]}-file`;
    why.push(t('The rook moves from '), sq(from, from), t(' to '), sq(to, to), t(`, taking ${fileKind} and controlling `), ...squareSpans(rayControls(played.chess, to, 'r')), t('.'));
  } else if (played.move.piece === 'q') {
    why.push(t('The queen develops from '), sq(from, from), t(' to '), sq(to, to), t(', controlling '), ...squareSpans(rayControls(played.chess, to, 'q')), t('.'));
  } else if (played.move.flags.includes('k') || played.move.flags.includes('q')) {
    const kingside = played.move.flags.includes('k');
    const rookFrom = `${kingside ? 'h' : 'a'}${from[1]}`;
    const rookTo = `${kingside ? 'f' : 'd'}${from[1]}`;
    why.push(t('Castling moves the king to '), sq(to, to), t(` and brings the rook from ${rookFrom} to ${rookTo}, taking the king off the ${from[0]}-file and activating the rook.`));
  } else {
    why.push(t('The king relocates from '), sq(from, from), t(' to '), sq(to, to), t('; castling is no longer available, so its safety on this square is now part of the plan.'));
  }
  return done();
}

export function buildCoachNotes(
  game: Game,
  analysis: GameAnalysis,
  positions: PlyPosition[],
  addressing: CoachAddressing = 'you',
): CoachNote[] {
  return analysis.plies.map((p, i) => noteFor(game, analysis, positions, p, i, addressing));
}

/** The class token a headline ends with: "is a mistake" for the error classes, "is best" otherwise. */
function classToken(cls: MoveClass): string {
  return retryEligible(cls) ? '{a:class}' : '{class}';
}

/**
 * The desktop coach ends every headline with `" is "` and leaves the class label to the UI (see
 * `coach_notes` in crates/openply-coach). Append the class token so the card, the share image and
 * read-aloud all say "Nh6 is a mistake" rather than stopping at "Nh6 is".
 *
 * Headlines that already carry a token are returned unchanged; so is a headline that does not end
 * in "is", which is a complete sentence of its own.
 */
export function headlineWithClass(headline: Span[], cls: MoveClass): Span[] {
  if (headline.some((s) => s.kind === 'text' && /\{(a:)?class\}/.test(s.text))) return headline;
  const last = headline[headline.length - 1];
  if (!last || last.kind !== 'text' || !/\bis\s*$/.test(last.text)) return headline;
  const text = `${last.text.replace(/\s*$/, '')} ${classToken(cls)}`;
  return [...headline.slice(0, -1), t(text)];
}

/**
 * Bring notes supplied by the desktop backend up to what the UI expects: every headline names
 * its class, and book moves get the concrete, position-aware explanation.
 */
export function withBookExplanations(bundle: ReviewBundle, addressing: CoachAddressing = 'you'): ReviewBundle {
  const coach = bundle.coach.map((original, i) => {
    const p = bundle.analysis.plies[i];
    const headline = headlineWithClass(original.headline, original.class);
    const note = headline === original.headline ? original : { ...original, headline };
    const pos = bundle.positions[i];
    // `bookWhy` writes English. In another language the desktop's own sentence stays.
    if (!p || p.class !== 'book' || !pos || documentLanguage() !== 'en') return note;
    const played = describeMove(p.uci, pos.fen_before, p.san);
    return played ? {
      ...note,
      headline: [mv(p.san, p.uci), t(' is {class}')],
      why: bookWhy(bundle.game, p, played, undefined, addressing),
    } : note;
  });
  return { ...bundle, coach };
}

/**
 * Bring a single branch grade returned by the backend (or preview) up to the UI contract:
 * complete `"X is "` headlines, and replace generic Rust `WHY_BOOK` with position-aware
 * `bookWhy` referencing the resolved `opening` and `is_last_book`.
 */
export function enrichBranchGrade(
  grade: BranchGrade,
  input: BranchGradeInput,
  addressing: CoachAddressing = 'you',
): BranchGrade {
  if (!grade.note) return grade;
  const headline = headlineWithClass(grade.note.headline, grade.analysis.class);
  let note = headline === grade.note.headline ? grade.note : { ...grade.note, headline };
  if (grade.analysis.class === 'book' && documentLanguage() === 'en') {
    const played = describeMove(grade.analysis.uci, input.fenBefore, grade.analysis.san);
    if (played) {
      note = {
        ...note,
        headline: [mv(grade.analysis.san, grade.analysis.uci), t(' is {class}')],
        why: bookWhy(
          input.game,
          grade.analysis,
          played,
          undefined,
          addressing,
          grade.opening ?? null,
          !!grade.is_last_book,
        ),
      };
    }
  }
  return note === grade.note ? grade : { ...grade, note };
}

function noteFor(
  game: Game,
  analysis: GameAnalysis,
  positions: PlyPosition[],
  p: PlyAnalysis,
  i: number,
  addressing: CoachAddressing = 'you',
): CoachNote {
  const pos = positions[i] as PlyPosition;
  const nextPos = positions[i + 1];
  const nextAn = analysis.plies[i + 1];
  const prevAn = analysis.plies[i - 1];
  const cls = p.class;
  const mover = p.color;
  const other: 'w' | 'b' = mover === 'w' ? 'b' : 'w';
  const m = actorFor(game, mover, addressing);
  const o = actorFor(game, other, addressing);

  const played = describeMove(p.uci, pos.fen_before, p.san);
  const idea = played && !retryEligible(cls) && cls !== 'forced' ? moveIdea(played) : null;
  const wasInCheck = played ? new Chess(pos.fen_before).inCheck() : false;
  const bestUci = p.best_uci;
  const best = bestUci ? describeMove(bestUci, pos.fen_before, bestUci) : null;
  const alternative = best && bestUci !== p.uci && (retryEligible(cls) || cls === 'good')
    ? moveIdea(best) : null;
  // The engine's best reply after the played move = the best move of the next position.
  const reply =
    nextAn && nextPos && nextAn.best_uci ? describeMove(nextAn.best_uci, nextPos.fen_before, nextAn.best_uci) : null;

  const toSq = p.uci.slice(2, 4);
  const movedPiece = played ? PIECE_NAMES[played.move.piece] : 'piece';
  const bestMoveSpan = best && bestUci ? mv(best.san, bestUci) : null;
  const replySpan = reply && nextAn?.best_uci ? mv(reply.san, nextAn.best_uci) : null;
  const afterScore = p.score_after;
  const ifBest: Score | null = pos.lines[0]?.score ?? null;

  // headline -------------------------------------------------------------
  const headline: Span[] = [mv(p.san, p.uci), t(` is ${classToken(cls)}`)];

  const why: Span[] = [];
  const better: Span[] = [];
  const timeSpans: Span[] = [];
  const deeper: Span[][] = [];
  const arrows: Arrow[] = [];
  const buttons: VisualButton[] = [];

  // A capture only counts as "winning" material when the mover cannot simply take back.
  const canRecapture =
    !!reply &&
    reply.move.captured !== undefined &&
    reply.chess.moves({ verbose: true }).some((m) => m.to === reply.move.to && m.captured !== undefined);
  const lostPieceAnswer = !!reply && reply.move.captured !== undefined && !canRecapture;
  const reCapturesMoved = lostPieceAnswer && reply!.move.to === toSq;
  const swingPawns = (Math.abs(p.score_before.value - p.score_after.value) / 100).toFixed(1);

  const isCheckmate = played?.chess.isCheckmate() ?? false;
  const isStalemate = played?.chess.isStalemate() ?? false;
  const isDeadDraw = played?.chess.isInsufficientMaterial() ?? false;

  if (isCheckmate) {
    why.push(t('Checkmate.'));
  } else if (cls === 'blunder' || cls === 'mistake' || cls === 'inaccuracy' || cls === 'miss') {
    if (isStalemate) {
      why.push(t('This is stalemate. The king is not in check and there are no legal moves, so the game is drawn.'));
    } else if (isDeadDraw) {
      why.push(t('The game is drawn by insufficient material. Neither side can checkmate.'));
    } else if (cls === 'miss') {
      const prev = prevAn ? prevAn.san : 'the last move';
      why.push(
        ...pick(
          [
            [t(`${o.Poss} `), mv(prev, prevAn?.uci ?? ''), t(` gave ${m.obj} a chance, but this lets it pass.`)],
            [t('After '), mv(prev, prevAn?.uci ?? ''), t(' there was something stronger available; this move does not use it.')],
          ] as Span[][],
          p.ply,
        ),
      );
    } else if (reCapturesMoved && reply) {
      why.push(
        ...pick(
          [
            [t(`The ${movedPiece} on `), sq(toSq, toSq), t(' is left hanging: '), replySpan as Span, t(' wins it.')],
            [t('This hangs the '), sq(`${movedPiece} on ${toSq}`, toSq), t(', and '), replySpan as Span, t(' takes it.')],
          ] as Span[][],
          p.ply,
        ),
      );
    } else if (lostPieceAnswer && reply && replySpan) {
      const capSq = reply.move.to;
      why.push(
        ...pick(
          [
            [t('It allows '), replySpan, t(`, winning the ${reply.capturedName ?? 'piece'} on `), sq(capSq, capSq), t('.')],
            [t('This drops the '), sq(`${reply.capturedName ?? 'piece'} on ${capSq}`, capSq), t(' to '), replySpan, t('.')],
          ] as Span[][],
          p.ply,
        ),
      );
    } else if (reply && reply.isCheck && replySpan && p.ep_loss >= 0.1) {
      why.push(t('It walks into '), replySpan, t(', and the initiative changes hands.'));
    } else if (cls === 'inaccuracy') {
      why.push(
        ...pick(
          [
            [t('A small slip: the evaluation slides from '), ev(p.score_before, mover), t(' to '), ev(afterScore, mover), t('.')],
            [t('Playable, but it gives up some of the position’s promise ('), ev(p.score_before, mover), t(' to '), ev(afterScore, mover), t(').')],
          ] as Span[][],
          p.ply,
        ),
      );
    } else {
      why.push(
        ...pick(
          [
            [t(`This hands over a large part of ${m.poss} position: `), ev(p.score_before, mover), t(' becomes '), ev(afterScore, mover), t('.')],
            [t(`The evaluation swings ${swingPawns} pawns against ${m.obj}, from `), ev(p.score_before, mover), t(' to '), ev(afterScore, mover), t('.')],
            ...(replySpan
              ? [[t(`It gives ${o.obj} `), replySpan, t(', and the position turns sharply: '), ev(afterScore, mover), t('.')]]
              : []),
          ] as Span[][],
          p.ply,
        ),
      );
    }
    if (!alternative && bestMoveSpan && best) {
      const reason = best.capturedName
        ? ` wins the ${best.capturedName}`
        : best.isMate
          ? ' delivers mate'
          : best.isCheck
            ? ' comes with check'
            : best.move.flags.includes('k') || best.move.flags.includes('q')
              ? ' gets the king to safety'
              : ' keeps things under control';
      better.push(bestMoveSpan, t(`${reason}`));
      if (ifBest) better.push(t(`; ${m.poss} score would have been `), ev(ifBest, mover));
      better.push(t('.'));
    }
  } else if (isStalemate) {
    why.push(t('This is stalemate. The king is not in check and there are no legal moves, so the game is drawn.'));
  } else if (isDeadDraw) {
    why.push(t('The game is drawn by insufficient material. Neither side can checkmate.'));
  } else if (idea && cls !== 'book' && cls !== 'brilliant') {
    why.push(...idea.why);
  } else if (cls === 'brilliant') {
    const given = played?.move.piece ? PIECE_NAMES[played.move.piece] : 'piece';
    const got = played?.capturedName ?? 'nothing yet';
    const stand = m.secondPerson ? 'stand' : 'stands';
    why.push(
      ...pick(
        [
          [mv(p.san, p.uci), t(` offers the ${given}, but the line works: after it ${m.subj} still ${stand} at `), ev(afterScore, mover), t('.')],
          [t(`A sound sacrifice: the ${given} is given up for the ${got}, and the engine keeps `), ev(afterScore, mover), t(` for ${m.obj}.`)],
        ] as Span[][],
        p.ply,
      ),
    );
  } else if (cls === 'great') {
    const second = pos.lines[1];
    why.push(
      ...pick(
        [
          [t('The move the position demands.'), ...(second ? [t(' The next-best option falls to '), ev(second.score, mover), t('.')] : [])],
          [t(`Hard to find: this one move keeps ${m.poss} edge`), ...(second ? [t(', while the alternatives drop to '), ev(second.score, mover)] : []), t('.')],
        ] as Span[][],
        p.ply,
      ),
    );
  } else if (cls === 'best' && wasInCheck) {
    why.push(
      ...pick(
        [
          [t(`The ${movedPiece} on `), sq(toSq, toSq), t(' answers the check and keeps the balance.')],
          [t(`This meets the check with the ${movedPiece} on `), sq(toSq, toSq), t(' and holds the position together.')],
          [t(`The ${movedPiece} on `), sq(toSq, toSq), t(' is the engine’s defensive choice, keeping the game level.')],
        ] as Span[][],
        p.ply,
      ),
    );
  } else if (cls === 'best') {
    why.push(
      ...pick(
        [
          [t('The engine’s first choice; it holds '), ev(afterScore, mover), t('.')],
          [t('Exactly what the position needs.')],
          [t('No better move was available here.')],
        ] as Span[][],
        p.ply,
      ),
    );
  } else if (cls === 'excellent' || cls === 'good') {
    why.push(
      ...pick(
        cls === 'excellent'
          ? ([
              [t('Almost the best: it keeps the evaluation at '), ev(afterScore, mover), t('.')],
              [t('A strong move that barely changes the picture.')],
            ] as Span[][])
          : ([
              [t('A solid move; the position stays at '), ev(afterScore, mover), t('.')],
              [t('Reasonable, though a sharper option existed.')],
            ] as Span[][]),
        p.ply,
      ),
    );
  } else if (cls === 'book') {
    if (played) why.push(...bookWhy(game, p, played, idea, addressing));
    else why.push(t(`This follows ${game.opening?.name ?? 'the opening book'}.`));
  } else if (cls === 'forced') {
    why.push(t('The only legal move.'));
  }

  if (cls === 'brilliant' && idea) why.push(t(' '), ...idea.why);
  if (alternative && bestMoveSpan) {
    better.push(bestMoveSpan, t(' was better. '), ...alternative.why);
    if (ifBest) better.push(t(` ${m.Poss} score would have been `), ev(ifBest, mover), t('.'));
  } else if (cls === 'good' && bestMoveSpan && bestUci !== p.uci) {
    better.push(t('The engine preferred '), bestMoveSpan, t('.'));
  }

  // time clause ----------------------------------------------------------
  const clock = game.moves[i]?.clock_ms ?? null;
  if (p.think_ms != null && clock != null && game.time_control.initial_ms > 0) {
    if (retryEligible(cls) && p.think_ms <= 3000) {
      timeSpans.push(t(`Played in ${formatThink(p.think_ms)} with ${formatClock(clock)} left; this position deserved more time.`));
    } else if (p.think_ms >= 30_000) {
      timeSpans.push(t(`A long think: ${formatThink(p.think_ms)}, leaving ${formatClock(clock)}.`));
    }
  }

  // deeper rows ----------------------------------------------------------
  if (bestUci && pos.lines[0]) {
    const pvSan = pos.lines[0].pv_san.slice(0, 6);
    const pvUci = pos.lines[0].pv.slice(0, 6);
    const row: Span[] = [t('Engine line: ')];
    pvSan.forEach((s, k) => {
      row.push(mv(s, pvUci[k] ?? ''));
      if (k < pvSan.length - 1) row.push(t(' '));
    });
    deeper.push(row);
  }
  deeper.push([t('Evaluation: '), ev(p.score_before, mover), t(' → '), ev(afterScore, mover)]);
  if (reply && replySpan && (reply.capturedName || reply.isCheck)) {
    deeper.push([t(`${o.Poss} best reply: `), replySpan, t(reply.capturedName ? ` (takes the ${reply.capturedName})` : ' (gives check)')]);
  }
  const bal = materialBalance(pos.fen_after);
  deeper.push([t(bal === 0 ? 'Material is level.' : `Material: ${bal > 0 ? 'White' : 'Black'} is up ${Math.abs(bal)}.`)]);
  if (p.blunder_cause) {
    const label: Record<string, string> = {
      hung_piece: 'a hung piece',
      one_move_tactic: 'a one-move tactic',
      mate: 'a mate threat',
      endgame_technique: 'endgame technique',
      other: 'something else',
    };
    deeper.push([t(`Cause: ${label[p.blunder_cause] ?? p.blunder_cause}.`)]);
  }

  // arrows: threats, ideas (the best-move arrow is separate, drawn from best_uci) ----------
  if (retryEligible(cls) && reply && nextAn?.best_uci && (lostPieceAnswer || (reply.isCheck && p.ep_loss >= 0.1))) {
    arrows.push({ from: nextAn.best_uci.slice(0, 2), to: nextAn.best_uci.slice(2, 4), color: 'red' });
  } else if (retryEligible(cls) && reply && nextAn?.best_uci) {
    arrows.push({ from: nextAn.best_uci.slice(0, 2), to: nextAn.best_uci.slice(2, 4), color: 'blue' });
  }
  if ((cls === 'brilliant' || cls === 'great') && played) {
    arrows.push({ from: p.uci.slice(0, 2), to: p.uci.slice(2, 4), color: 'orange' });
  }

  // visual buttons --------------------------------------------------------
  if (reply && nextAn?.best_uci && nextPos && retryEligible(cls) && lostPieceAnswer) {
    buttons.push({
      action: 'show_lost_piece',
      label: 'Show lost piece',
      line: [nextAn.best_uci],
      from_before: false,
      arrows: [{ from: nextAn.best_uci.slice(0, 2), to: nextAn.best_uci.slice(2, 4), color: 'red' }],
    });
  } else if (reply && nextAn?.best_uci && retryEligible(cls) && reply.isCheck && p.ep_loss >= 0.1) {
    buttons.push({
      action: reply.isMate ? 'show_mate' : 'show_threat',
      label: reply.isMate ? 'Show mate' : 'Show threat',
      line: [nextAn.best_uci],
      from_before: false,
      arrows: [{ from: nextAn.best_uci.slice(0, 2), to: nextAn.best_uci.slice(2, 4), color: 'red' }],
    });
  }
  if (idea?.forks.length) {
    buttons.push({
      action: 'show_fork',
      label: 'Show fork',
      line: [],
      from_before: false,
      arrows: idea.forks.map(target => ({ from: toSq, to: target, color: 'orange' })),
    });
  }
  if ((cls === 'brilliant' || cls === 'great') && pos.lines[0] && pos.lines[0].pv.length >= 3) {
    buttons.push({
      action: 'show_idea',
      label: 'Show idea',
      line: pos.lines[0].pv.slice(0, 4),
      from_before: true,
      arrows: [],
    });
  }

  const retry = retryEligible(cls) && !!bestUci && bestUci !== p.uci;
  return {
    ply: p.ply,
    class: cls,
    headline,
    why,
    better,
    time: timeSpans,
    deeper,
    arrows,
    buttons,
    retry_available: retry,
    replies: repliesFor(p, pos, replySpan),
  };
}

/** The questions the reader can ask back; the real coach words them per personality. */
function repliesFor(p: PlyAnalysis, pos: PlyPosition, reply: Span | null): CoachReply[] {
  if (p.class === 'book' || p.class === 'forced') return [];
  const percent = (ep: number) => `${Math.round(ep * 100)}%`;
  const line = pos.lines[0];
  const out: CoachReply[] = [
    { question: 'why', answer: [t(`Winning chances: ${percent(p.ep_before)} before the move, ${percent(p.ep_after)} after it.`)] },
  ];
  if (reply) out.push({ question: 'look_for', answer: [t('The reply to prepare for is '), reply, t('.')] });
  if (line && line.pv_san.length > 1) {
    out.push({
      question: 'plan',
      answer: [t('The plan starts with '), mv(line.pv_san[0]!, line.uci), t(`. The engine's line continues ${line.pv_san.slice(1, 6).join(' ')}.`)],
    });
  }
  return out.length > 1 ? out : [];
}

/** One sentence on how the game unfolded (summary row 1). */
export function buildSummaryLine(
  game: Game,
  analysis: GameAnalysis,
  addressing: CoachAddressing = 'you',
): Span[] {
  const plies = analysis.plies;
  const last = plies[plies.length - 1];
  if (!last) return [t('No moves to review.')];
  const worst = (c: 'w' | 'b'): PlyAnalysis | undefined =>
    plies.filter((p) => p.color === c).sort((a, b) => b.ep_loss - a.ep_loss)[0];
  const finalWhite = toWhitePov(last.score_after, last.color);
  const whiteCp = finalWhite.kind === 'mate' ? finalWhite.value * 10000 : finalWhite.value;
  const leader = Math.abs(whiteCp) < 80 ? null : whiteCp > 0 ? 'w' : 'b';
  const actor = (c: 'w' | 'b') => actorFor(game, c, addressing);
  const spans: Span[] = [];
  const moveNo = (p: PlyAnalysis) => Math.ceil(p.ply / 2);
  if (!leader) {
    spans.push(t('An evenly balanced game. '));
    const w = worst('w');
    const b = worst('b');
    if (w && w.ep_loss > 0.1) spans.push(t(`${actor('w').Poss} biggest slip was `), mv(w.san, w.uci), t(` on move ${moveNo(w)}. `));
    if (b && b.ep_loss > 0.1) spans.push(t(`${actor('b').Poss} was `), mv(b.san, b.uci), t(` on move ${moveNo(b)}.`));
    return spans;
  }
  const loser: 'w' | 'b' = leader === 'w' ? 'b' : 'w';
  const swing = plies
    .filter((p) => p.color === loser && (p.class === 'blunder' || p.class === 'mistake'))
    .sort((a, b) => b.ep_loss - a.ep_loss)
    .slice(0, 2)
    .sort((a, b) => a.ply - b.ply);
  spans.push(t(`${actor(leader).Subj} ended clearly better (`), { kind: 'eval', text: formatScore(finalWhite) }, t(')'));
  if (swing.length > 0) {
    spans.push(t(` after ${actor(loser).poss} `));
    swing.slice(0, 2).forEach((p, k) => {
      if (k > 0) spans.push(t(' and '));
      spans.push(mv(p.san, p.uci), t(` (move ${moveNo(p)})`));
    });
    spans.push(t('.'));
  } else {
    spans.push(t('.'));
  }
  const brill = plies.find((p) => p.class === 'brilliant');
  if (brill) {
    spans.push(t(' '), mv(brill.san, brill.uci), t(` on move ${moveNo(brill)} was ${actor(brill.color).poss} highlight.`));
  }
  return spans;
}

/** Plain text of a span list (screen readers, read-aloud). Class tokens must be resolved first. */
export function spansToText(spans: Span[]): string {
  return spans
    .map((s) => (s.kind === 'move' ? s.san : s.kind === 'square' ? s.text : s.kind === 'eval' ? s.text : s.text))
    .join('');
}

export type { MoveClass };
