import { describe, expect, it } from 'vitest';
import {
  editorToFen,
  epFilesForTurn,
  isLegalEditor,
  parseEditorFen,
  parsePlacement,
  pruneCastling,
  validateEditor,
  type EditorState,
} from './boardEditor';
import { START_FEN } from './analysisTree';

const state = (fen: string): EditorState => {
  const parsed = parseEditorFen(fen);
  if (!parsed) throw new Error(`test FEN did not parse: ${fen}`);
  return parsed;
};

describe('parseEditorFen / editorToFen', () => {
  it('round-trips the start position exactly', () => {
    expect(editorToFen(state(START_FEN))).toBe(START_FEN);
  });

  it('round-trips several FENs, preserving castling, ep and counters', () => {
    const fens = [
      START_FEN,
      // Chessground-style ep without a capturer: preserved verbatim, not normalised away.
      'rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1',
      'r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 4 25',
      '4k3/8/8/8/8/8/8/4K3 b - - 0 99',
      '8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1',
      'rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3',
    ];
    for (const fen of fens) {
      expect(editorToFen(state(fen))).toBe(fen);
    }
  });

  it('accepts a 4-field EPD and defaults the counters to 0 1', () => {
    const parsed = state('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -');
    expect(parsed.halfmove).toBe(0);
    expect(parsed.fullmove).toBe(1);
    expect(editorToFen(parsed)).toBe(START_FEN);
  });

  it('ignores Chessground promoted-piece ~ markers in the placement', () => {
    const parsed = state('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBN~R w KQkq - 0 1');
    expect(editorToFen(parsed)).toBe(START_FEN);
    const cg = parsePlacement('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBN~R');
    expect(cg?.get('h1')).toEqual({ color: 'w', role: 'r' });
    expect(cg?.size).toBe(32);
  });

  it('rejects malformed input', () => {
    expect(parseEditorFen('not a fen')).toBeNull();
    expect(parseEditorFen('')).toBeNull();
    expect(parseEditorFen('8/8/8/8/8/8/8 w - - 0 1')).toBeNull(); // 7 ranks
    expect(parseEditorFen('8/8/8/8/8/8/8/8P w - - 0 1')).toBeNull(); // 9 squares in rank 1
    expect(parseEditorFen('9/8/8/8/8/8/8/8 w - - 0 1')).toBeNull(); // digit 9
    expect(parseEditorFen('8/8/8/8/8/8/8/8 x - - 0 1')).toBeNull(); // bad turn
    expect(parseEditorFen('8/8/8/8/8/8/8/8 w KK - 0 1')).toBeNull(); // duplicate right
    expect(parseEditorFen('8/8/8/8/8/8/8/8 w KX - 0 1')).toBeNull(); // unknown right
    expect(parseEditorFen('8/8/8/8/8/8/8/8 w - e4 0 1')).toBeNull(); // ep on the wrong file rank shape
    expect(parseEditorFen('8/8/8/8/8/8/8/8 w - - x 1')).toBeNull(); // bad counter
    expect(parseEditorFen('8/8/8/8/8/8/8/8 w - - 0 1 2 3')).toBeNull(); // too many fields
  });

  it('keeps negative counters so the validator can explain them', () => {
    const parsed = state('4k3/8/8/8/8/8/8/4K3 w - - -5 1');
    expect(parsed.halfmove).toBe(-5);
  });
});

describe('validateEditor', () => {
  it('accepts legal positions', () => {
    expect(validateEditor(state(START_FEN))).toEqual([]);
    // After 1.e4 (chess.js canonical form: no ep without a capturer).
    expect(validateEditor(state('rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1'))).toEqual([]);
    // A real ep capture with full castling rights (after 1.e4 d5 2.e5 f5).
    expect(validateEditor(state('rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3'))).toEqual([]);
    // A quiet endgame with counters.
    expect(validateEditor(state('8/8/8/8/5k2/8/4P3/4K3 w - - 12 60'))).toEqual([]);
    expect(isLegalEditor(state(START_FEN))).toBe(true);
  });

  it('reports an empty board', () => {
    expect(validateEditor(state('8/8/8/8/8/8/8/8 w - - 0 1'))).toEqual(['The board is empty.']);
    expect(isLegalEditor(state('8/8/8/8/8/8/8/8 w - - 0 1'))).toBe(false);
  });

  it('reports a missing king and more than one king', () => {
    const missing = validateEditor(state('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQ1BNR w KQkq - 0 1'));
    expect(missing.some((m) => m.includes('White is missing a king'))).toBe(true);
    const doubled = validateEditor(state('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RN1KKB1R w - - 0 1'));
    expect(doubled.some((m) => m.includes('White has more than one king'))).toBe(true);
  });

  it('reports pawns on the first or eighth rank', () => {
    const errors = validateEditor(state('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKP1R w - - 0 1'));
    expect(errors.some((m) => m.includes('pawn on the first or eighth rank'))).toBe(true);
  });

  it('reports too many pawns and too many pieces for a side', () => {
    const pawns = validateEditor(state('rnbqkbnr/pppppppp/8/8/P7/8/PPPPPPPP/RNBQKBNR w - - 0 1'));
    expect(pawns.some((m) => m.includes('more than 8 pawns'))).toBe(true);
    const pieces = validateEditor(state('rnbqkbnr/pppppppp/8/8/8/N7/PPPPPPPP/RNBQKBNR w - - 0 1'));
    expect(pieces.some((m) => m.includes('more than 16 pieces'))).toBe(true);
  });

  it('reports adjacent kings', () => {
    const errors = validateEditor(state('8/8/8/8/8/8/Kk6/8 w - - 0 1'));
    expect(errors.some((m) => m.includes('kings stand next to each other'))).toBe(true);
  });

  it('reports the side that just moved leaving itself in check', () => {
    const errors = validateEditor(state('k7/8/8/8/8/8/8/R6K w - - 0 1'));
    expect(errors.some((m) => m.includes('cannot leave its own king in check'))).toBe(true);
  });

  it('reports castling rights without the king or rook on its square', () => {
    const noRook = validateEditor(state('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBN1 w KQkq - 0 1'));
    expect(noRook).toContain("White's kingside castling right needs the king on e1 and a rook on h1.");
    const noKing = validateEditor(state('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQ1BNR w Q - 0 1'));
    expect(noKing).toContain("White's queenside castling right needs the king on e1 and a rook on a1.");
    const blackRook = validateEditor(state('rnbqkbn1/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w k - 0 1'));
    expect(blackRook).toContain("Black's kingside castling right needs the king on e8 and a rook on h8.");
  });

  it('reports every kind of en-passant problem', () => {
    const wrongRankWhite = validateEditor(state('4k3/8/8/8/8/8/8/4K3 w - e3 0 1'));
    expect(wrongRankWhite.some((m) => m.includes('sixth rank when White is to move'))).toBe(true);
    const wrongRankBlack = validateEditor(state('4k3/8/8/8/8/8/8/4K3 b - e6 0 1'));
    expect(wrongRankBlack.some((m) => m.includes('third rank when Black is to move'))).toBe(true);
    const occupied = validateEditor(state('4k3/8/4p3/4p3/8/8/8/4K3 w - e6 1 2'));
    expect(occupied.some((m) => m.includes('e6 is occupied'))).toBe(true);
    const noPusher = validateEditor(state('4k3/8/8/8/8/8/8/4K3 w - e6 0 1'));
    expect(noPusher.some((m) => m.includes('needs a black pawn on e5'))).toBe(true);
    const originFull = validateEditor(state('4k3/4p3/8/4p3/8/8/8/4K3 w - e6 1 2'));
    expect(originFull.some((m) => m.includes('needs e7 to be empty'))).toBe(true);
    const noCapturer = validateEditor(state('4k3/8/8/4p3/8/8/8/4K3 w - e6 1 2'));
    expect(noCapturer.some((m) => m.includes('No white pawn on d5 or f5 can capture on e6'))).toBe(true);
  });

  it('reports impossible material (more promoted pieces than missing pawns)', () => {
    const errors = validateEditor(state('rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/QQ2KBNR w KQkq - 0 1'));
    expect(errors.some((m) => m.includes('more non-pawn pieces than its pawns allow'))).toBe(true);
  });

  it('reports invalid move counters', () => {
    const halfmove = validateEditor(state('4k3/8/8/8/8/8/8/4K3 w - - -5 1'));
    expect(halfmove.some((m) => m.includes('halfmove clock'))).toBe(true);
    const fullmove = validateEditor(state('4k3/8/8/8/8/8/8/4K3 w - - 0 0'));
    expect(fullmove.some((m) => m.includes('fullmove number'))).toBe(true);
  });

  it('returns every applicable message, not just the first', () => {
    // No kings at all, a pawn on h1, and an impossible castling right.
    const errors = validateEditor(state('8/8/8/8/8/8/8/P6p w KQkq - 0 1'));
    expect(errors.length).toBeGreaterThan(2);
  });
});

describe('pruneCastling', () => {
  it('keeps rights whose king and rook are home', () => {
    const pruned = pruneCastling(state('r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1'));
    expect(pruned.castling).toEqual({ K: true, Q: true, k: true, q: true });
  });

  it('clears a right when the rook is missing', () => {
    const pruned = pruneCastling(state('r3k2r/8/8/8/8/8/8/R3K3 w KQkq - 0 1'));
    expect(pruned.castling).toEqual({ K: false, Q: true, k: true, q: true });
    const prunedBlack = pruneCastling(state('r3k3/8/8/8/8/8/8/R3K2R w KQkq - 0 1'));
    expect(prunedBlack.castling).toEqual({ K: true, Q: true, k: false, q: true });
  });

  it('clears a side’s rights when the king is off its square', () => {
    const pruned = pruneCastling(state('r3k2r/8/8/8/8/8/8/R2K3R w KQkq - 0 1'));
    expect(pruned.castling).toEqual({ K: false, Q: false, k: true, q: true });
  });

  it('does not mutate the input state', () => {
    const before = state('r3k2r/8/8/8/8/8/8/R3K3 w KQkq - 0 1');
    const snapshot = { ...before.castling };
    pruneCastling(before);
    expect(before.castling).toEqual(snapshot);
  });
});

describe('epFilesForTurn', () => {
  it('offers rank 6 for White and rank 3 for Black', () => {
    const white = epFilesForTurn(state(START_FEN));
    expect(white).toEqual(['a6', 'b6', 'c6', 'd6', 'e6', 'f6', 'g6', 'h6']);
    const black = epFilesForTurn(state('rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1'));
    expect(black).toEqual(['a3', 'b3', 'c3', 'd3', 'e3', 'f3', 'g3', 'h3']);
    expect(white).not.toContain('e3');
    expect(black).not.toContain('e6');
  });
});
