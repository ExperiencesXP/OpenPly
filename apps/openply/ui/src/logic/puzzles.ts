import { t as tr, tn } from '../i18n';
import { Chess, type Move } from 'chess.js';
import { legalDests } from '../data/chessutil';
import type { MoveClass } from '../data/types';
import { coachHint, type HintLevel } from './puzzleCoach';
import type { Puzzle } from '../data/puzzleTypes';

export type SolveStatus = 'active' | 'solved' | 'failed' | 'revealed';
export type SolveFeedback = 'correct' | 'wrong' | null;

export interface PlayedPuzzleMove {
  uci: string;
  san: string;
  after: string;
  cls: MoveClass | null;
}

export function puzzleStep(move: Move, cls: MoveClass | null): PlayedPuzzleMove {
  return { uci: move.lan, san: move.san, after: move.after, cls };
}

export interface PuzzleSolveState {
  puzzle: Puzzle;
  rawFen: string;
  startFen: string;
  fen: string;
  orientation: 'white' | 'black';
  setupMove: { from: string; to: string } | null;
  solverMoves: string[];
  opponentMoves: string[];
  index: number;
  status: SolveStatus;
  message: string;
  played: PlayedPuzzleMove[];
  attempts: number;
  lastMove: { from: string; to: string } | null;
  feedback: SolveFeedback;
  hint: HintLevel | null;
  /** A hint gave a move of this puzzle away, so solving it no longer counts as solved. */
  moveShown: boolean;
  /** Set to `message` while that message is about a strong move that was not the answer. */
  near?: string;
}

interface PuzzleLine {
  startFen: string;
  solverMoves: string[];
  opponentMoves: string[];
  setupMove: { from: string; to: string } | null;
}

export function moveSquares(uci: string): { from: string; to: string } {
  return { from: uci.slice(0, 2), to: uci.slice(2, 4) };
}

function move(board: Chess, uci: string) {
  const promotion = uci.slice(4, 5).toLowerCase();
  return board.move({ ...moveSquares(uci), promotion: promotion || undefined });
}

export function puzzleLine(puzzle: Puzzle): PuzzleLine {
  const board = new Chess(puzzle.fen);
  const solverMoves: string[] = [];
  const opponentMoves: string[] = [];
  let solverToMove = puzzle.convention === 'solver-first';
  let startFen: string | null = solverToMove ? puzzle.fen : null;
  let setupMove: { from: string; to: string } | null = null;
  puzzle.moves.forEach((uci, index) => {
    const before = board.fen();
    move(board, uci);
    if (solverToMove) {
      solverMoves.push(uci);
      startFen ??= before;
    } else {
      opponentMoves.push(uci);
      if (index === 0 && puzzle.convention === 'opponent-first') {
        setupMove = moveSquares(uci);
        startFen = board.fen();
      }
    }
    solverToMove = !solverToMove;
  });
  if (startFen === null || solverMoves.length === 0) throw new Error(tr('training.puzzles.puzzleHasNoSolverMove', { value: puzzle.id }));
  return { startFen, solverMoves, opponentMoves, setupMove };
}

export function startPuzzle(puzzle: Puzzle): PuzzleSolveState {
  const line = puzzleLine(puzzle);
  const board = new Chess(line.startFen);
  return {
    puzzle,
    rawFen: puzzle.fen,
    startFen: line.startFen,
    fen: line.startFen,
    orientation: board.turn() === 'w' ? 'white' : 'black',
    setupMove: line.setupMove,
    solverMoves: line.solverMoves,
    opponentMoves: line.opponentMoves,
    index: 0,
    status: 'active',
    message: tr('training.puzzles.findTheBestMoveFor', { value: board.turn() === 'w' ? tr('summary.white') : tr('summary.black') }),
    played: [],
    attempts: 0,
    lastMove: line.setupMove,
    feedback: null,
    hint: null,
    moveShown: false,
  };
}

export function puzzleDests(fen: string): { color: 'w' | 'b'; dests: Map<string, string[]> } | null {
  try {
    const board = new Chess(fen);
    return { color: board.turn(), dests: legalDests(board) };
  } catch {
    return null;
  }
}

export function parsePuzzleInput(fen: string, raw: string): string | null {
  try {
    const board = new Chess(fen);
    const played = /^[a-h][1-8][a-h][1-8][qrbnQRBN]?$/.test(raw.trim()) ? move(board, raw.trim().toLowerCase()) : board.move(raw.trim());
    return played.from === played.to ? null : played.lan;
  } catch {
    return null;
  }
}

// Only describe a legal consequence. A puzzle line cannot prove that a
// different move loses, and the stored reply may no longer be legal.
function missedMove(board: Chess, played: Move): string {
  if (board.isStalemate()) return tr('training.puzzles.replyStalemate');
  const replies = board.moves({ verbose: true });
  const mate = replies.find(m => m.san.endsWith('#'));
  if (mate) return tr('training.puzzles.replyMate', { value: mate.san });
  const capture = replies.find(m => m.captured && m.to === played.to);
  if (capture) return tr('training.puzzles.replyCapture', { value: capture.san });
  const check = replies.find(m => m.san.endsWith('+'));
  if (check) return tr('training.puzzles.replyCheck', { value: check.san });
  return tr('training.puzzles.thatMoveMissesTheSolutionTry');
}

export function playPuzzleMove(state: PuzzleSolveState, rawUci: string): PuzzleSolveState {
  if (state.status !== 'active') return state;
  const expected = state.solverMoves[state.index];
  if (!expected) return state;
  // The first submitted move starts an attempt. Reply moves and later moves in the line share it.
  const attempts = state.attempts + Number(state.feedback === null);
  const uci = rawUci.toLowerCase();
  const before = new Chess(state.fen);
  let played;
  try {
    played = move(before, uci);
  } catch {
    return { ...state, status: 'failed', attempts, feedback: 'wrong', hint: null, message: tr('training.puzzles.thatIsNotALegalMove') };
  }
  const normalized = played.lan;
  const isExpected = normalized === expected;
  const isAlternative = state.index === 0 && state.puzzle.accepted_moves.includes(normalized);
  const matingMove = before.isCheckmate();
  if (!isExpected && !isAlternative && !matingMove) {
    return {
      ...state,
      status: 'failed',
      attempts,
      lastMove: { from: played.from, to: played.to },
      played: [...state.played, puzzleStep(played, 'miss')],
      feedback: 'wrong',
      hint: null,
      message: missedMove(before, played),
    };
  }

  const index = state.index + 1;
  // Puzzle outcomes only. Full engine grades are available for game drills.
  const playedMoves = [...state.played, puzzleStep(played, isExpected || matingMove ? 'best' : 'good')];
  // An accepted Multi-PV alternative has no stored reply line.
  const alternativeFinished = isAlternative && !isExpected;
  let reply: ReturnType<typeof move> | null = null;
  if (isExpected && !matingMove && index < state.solverMoves.length) {
    const replyIndex = state.puzzle.convention === 'opponent-first' ? index : index - 1;
    const replyUci = state.opponentMoves[replyIndex];
    if (replyUci) reply = move(before, replyUci);
  }
  const solved = alternativeFinished || matingMove || index >= state.solverMoves.length;
  return {
    ...state,
    fen: before.fen(),
    index,
    status: solved ? 'solved' : 'active',
    message: solved ? tn('training.puzzles.attempts', attempts) : tr('training.puzzles.correctKeepGoing'),
    played: reply ? [...playedMoves, puzzleStep(reply, null)] : playedMoves,
    attempts,
    lastMove: reply ? { from: reply.from, to: reply.to } : { from: played.from, to: played.to },
    feedback: 'correct',
    hint: null,
  };
}

export function retryPuzzle(state: PuzzleSolveState): PuzzleSolveState {
  return {
    ...state,
    fen: state.startFen,
    index: 0,
    status: 'active',
    message: tr('training.puzzles.tryAgainFromTheStartingPosition'),
    played: [],
    lastMove: state.setupMove,
    feedback: null,
    hint: null,
  };
}

export function retryDecision(state: PuzzleSolveState): PuzzleSolveState {
  if (state.status !== 'failed' || !state.index) return retryPuzzle(state);
  // A rejected move is visible in review, but fen still holds the decision position.
  const played = state.played.slice(0, state.index * 2);
  const reply = played.at(-1)!;
  return {
    ...state, played, status: 'active', hint: null, feedback: null,
    lastMove: moveSquares(reply.uci), message: tr('training.puzzles.tryADifferentContinuationFromHere'),
  };
}

export function puzzleHint(state: PuzzleSolveState): PuzzleSolveState {
  const expected = state.solverMoves[state.index];
  if (state.status !== 'active' || !expected || state.hint === 'move') return state;
  const hint = !state.hint ? 'idea' : state.hint === 'idea' ? 'piece' : 'move';
  return { ...state, hint, moveShown: state.moveShown || hint === 'move', message: coachHint(state.fen, expected, hint) };
}

/** A single hint: which piece moves, and not where to. */
export function pieceHint(state: PuzzleSolveState): PuzzleSolveState {
  const expected = state.solverMoves[state.index];
  if (state.status !== 'active' || !expected || state.hint) return state;
  return { ...state, hint: 'piece', message: coachHint(state.fen, expected, 'piece') };
}

/** A strong move that is not the answer: nothing is lost, and the same decision is open again. */
export function nearMiss(state: PuzzleSolveState, message: string): PuzzleSolveState {
  return { ...state, message, near: message };
}

/** The same failed attempt with the engine's grade on the move instead of a plain miss. */
export function withGrade(state: PuzzleSolveState, cls: MoveClass | null): PuzzleSolveState {
  const last = state.played.at(-1);
  return cls && last ? { ...state, played: [...state.played.slice(0, -1), { ...last, cls }] } : state;
}

export function showPuzzleSolution(state: PuzzleSolveState): PuzzleSolveState {
  const board = new Chess(state.startFen);
  const played: PlayedPuzzleMove[] = [];
  state.solverMoves.forEach((uci, index) => {
    const own = move(board, uci);
    played.push(puzzleStep(own, 'best'));
    const replyIndex = state.puzzle.convention === 'opponent-first' ? index + 1 : index;
    const replyUci = state.opponentMoves[replyIndex];
    if (replyUci && index + 1 < state.solverMoves.length) {
      const reply = move(board, replyUci);
      played.push(puzzleStep(reply, null));
    }
  });
  return {
    ...state,
    fen: board.fen(),
    index: state.solverMoves.length,
    status: 'revealed',
    lastMove: moveSquares(played.at(-1)!.uci),
    message: tr('training.puzzles.solutionRevealedReviewTheLineThen'),
    played,
    feedback: null,
    hint: null,
  };
}
