import { Chess } from 'chess.js';
import type { Puzzle } from '../data/puzzleTypes';

export type SolveStatus = 'active' | 'solved' | 'failed' | 'revealed';
export type SolveFeedback = 'correct' | 'wrong' | null;
export type HintLevel = 'piece' | 'move' | null;

export interface PlayedPuzzleMove {
  uci: string;
  san: string;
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
  hint: HintLevel;
}

interface PuzzleLine {
  startFen: string;
  solverMoves: string[];
  opponentMoves: string[];
  setupMove: { from: string; to: string } | null;
}

function parts(uci: string): { from: string; to: string; promotion?: string } {
  const promotion = uci.slice(4, 5).toLowerCase();
  return {
    from: uci.slice(0, 2),
    to: uci.slice(2, 4),
    ...(promotion ? { promotion } : {}),
  };
}

function move(board: Chess, uci: string) {
  return board.move(parts(uci));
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
        setupMove = { from: uci.slice(0, 2), to: uci.slice(2, 4) };
        startFen = board.fen();
      }
    }
    solverToMove = !solverToMove;
  });
  if (startFen === null || solverMoves.length === 0) throw new Error(`Puzzle ${puzzle.id} has no solver move`);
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
    message: `Find the best move for ${board.turn() === 'w' ? 'White' : 'Black'}.`,
    played: [],
    attempts: 0,
    lastMove: line.setupMove,
    feedback: null,
    hint: null,
  };
}

export function puzzleDests(fen: string): { color: 'w' | 'b'; dests: Map<string, string[]> } | null {
  try {
    const board = new Chess(fen);
    const dests = new Map<string, string[]>();
    for (const candidate of board.moves({ verbose: true })) {
      const targets = dests.get(candidate.from) ?? [];
      targets.push(candidate.to);
      dests.set(candidate.from, targets);
    }
    return { color: board.turn(), dests };
  } catch {
    return null;
  }
}

export function parsePuzzleInput(fen: string, raw: string): string | null {
  try {
    const board = new Chess(fen);
    const played = /^[a-h][1-8][a-h][1-8][qrbnQRBN]?$/.test(raw.trim()) ? move(board, raw.trim().toLowerCase()) : board.move(raw.trim());
    return `${played.from}${played.to}${played.promotion ?? ''}`;
  } catch {
    return null;
  }
}

export function playPuzzleMove(state: PuzzleSolveState, rawUci: string): PuzzleSolveState {
  if (state.status !== 'active') return state;
  const expected = state.solverMoves[state.index];
  if (!expected) return state;
  // The first submitted move starts an attempt. Reply moves and later moves in the line share it.
  const attempts = state.index === 0 ? state.attempts + 1 : state.attempts;
  const uci = rawUci.toLowerCase();
  const before = new Chess(state.fen);
  let played;
  try {
    played = move(before, uci);
  } catch {
    return { ...state, status: 'failed', attempts, feedback: 'wrong', message: 'That is not a legal move here. Try again.' };
  }
  const normalized = `${played.from}${played.to}${played.promotion ?? ''}`;
  const isExpected = normalized === expected;
  const isAlternative = state.index === 0 && state.puzzle.accepted_moves.includes(normalized);
  const matingMove = before.isCheckmate();
  if (!isExpected && !isAlternative && !matingMove) {
    return {
      ...state,
      status: 'failed',
      attempts,
      lastMove: { from: played.from, to: played.to },
      feedback: 'wrong',
      message: 'Not the winning idea. Retry or ask for a hint.',
    };
  }

  const index = state.index + 1;
  const playedMoves = [...state.played, { uci: normalized, san: played.san }];
  // An accepted Multi-PV alternative has no stored reply line. It wins immediately unless it mates.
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
    message: solved ? `Solved in ${attempts} ${attempts === 1 ? 'attempt' : 'attempts'}.` : 'Correct. Keep going.',
    played: reply ? [...playedMoves, { uci: `${reply.from}${reply.to}${reply.promotion ?? ''}`, san: reply.san }] : playedMoves,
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
    message: 'Try again from the starting position.',
    played: [],
    lastMove: state.setupMove,
    feedback: null,
    hint: null,
  };
}

export function puzzleHint(state: PuzzleSolveState): PuzzleSolveState {
  const expected = state.solverMoves[state.index];
  if (!expected) return state;
  const hint = state.hint === null ? 'piece' : 'move';
  return {
    ...state,
    hint,
    message: hint === 'piece' ? `Look at the piece on ${expected.slice(0, 2)}.` : `Play ${expected.slice(0, 2)} to ${expected.slice(2, 4)}.`,
  };
}

export function showPuzzleSolution(state: PuzzleSolveState): PuzzleSolveState {
  const board = new Chess(state.startFen);
  const played: PlayedPuzzleMove[] = [];
  state.solverMoves.forEach((uci, index) => {
    const own = move(board, uci);
    played.push({ uci, san: own.san });
    const replyIndex = state.puzzle.convention === 'opponent-first' ? index + 1 : index;
    const replyUci = state.opponentMoves[replyIndex];
    if (replyUci && index + 1 < state.solverMoves.length) {
      const reply = move(board, replyUci);
      played.push({ uci: replyUci, san: reply.san });
    }
  });
  return {
    ...state,
    fen: board.fen(),
    index: state.solverMoves.length,
    status: 'revealed',
    message: 'Solution revealed. Review the line, then try the next puzzle.',
    played,
    feedback: null,
    hint: null,
  };
}
