import { Chess } from 'chess.js';
import type { DrawShape } from '@lichess-org/chessground/draw';
import { playUci } from '../data/chessutil';
import type { Arrow, Color, MoveClass } from '../data/types';
import { activeCandidate } from '../logic/compare';
import { isSpoilerHidden, isJournalBlind, trickyAt } from './selectors';
import { destsFor, effectivePlyAnalysis, effectivePlyNote, effectivePlyPosition, fenAtPly, orientation, turnOf } from './selectors';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { whyNotArrows } from '../logic/whyNot';
import type { AppState } from './store';

export interface BoardModel {
  fen: string;
  lastMove: [string, string] | undefined;
  check: Color | undefined;
  orientation: Color;
  mode: 'view' | 'retry' | 'explore' | 'guess' | 'playout' | 'spoiler' | 'journal' | 'whynot';
  movableColor: Color | undefined;
  dests: Map<string, string[]>;
  shapes: DrawShape[];
  badge: { square: string; cls: MoveClass; tricky?: boolean } | null;
  hintSquare: string | null;
  /** Changes whenever the board must be re-synchronised with state after a rejected user move. */
  resetKey: string;
}

const toShape = (a: Arrow): DrawShape => ({ orig: a.from as never, dest: a.to as never, brush: a.color });

function checkOf(fen: string): Color | undefined {
  try {
    return new Chess(fen).inCheck() ? turnOf(fen) : undefined;
  } catch {
    return undefined;
  }
}

function lastOf(uci: string | undefined | null): [string, string] | undefined {
  return uci && uci.length >= 4 ? [uci.slice(0, 2), uci.slice(2, 4)] : undefined;
}

export function boardModel(s: AppState): BoardModel {
  const orient = orientation(s);
  const base = {
    orientation: orient,
    movableColor: undefined,
    dests: new Map<string, string[]>(),
    shapes: [] as DrawShape[],
    badge: null,
    hintSquare: null,
    mode: 'view' as const,
  };
  const resetKey = `${s.retry?.attempts ?? 0}|${s.promotion ? 1 : 0}|${s.explore?.history.length ?? 0}|${s.playout?.moves.length ?? 0}|${s.spoilerFree ? Object.keys(s.spoilerFree.choices).length : 0}`;

  if (s.playout) {
    const po = s.playout;
    if (po.comparison && po.inspect) {
      const row = po.comparison.rows[po.inspect.offset];
      const cell = po.inspect.side === 'original' ? row?.original : row?.practice;
      if (cell) {
        return {
          ...base,
          fen: cell.fen,
          lastMove: lastOf(cell.uci),
          check: checkOf(cell.fen),
          badge: cell.cls && s.settings.show_class_on_board ? { square: cell.uci.slice(2, 4), cls: cell.cls } : null,
          resetKey,
        };
      }
    }
    const turn = turnOf(po.fen);
    const dests = destsFor(po.fen);
    const canPlay = !po.finished && !po.busy && turn === po.userColor && dests.size > 0;
    return {
      ...base,
      fen: po.fen,
      lastMove: po.lastMove ?? undefined,
      check: checkOf(po.fen),
      mode: canPlay ? 'playout' : 'view',
      movableColor: canPlay ? po.userColor : undefined,
      dests: canPlay ? dests : base.dests,
      shapes: po.hintArrow ? [toShape(po.hintArrow)] : [],
      resetKey,
    };
  }

  if (s.compare) {
    const cand = activeCandidate(s.compare);
    const fen = cand.fens[Math.min(cand.idx, cand.fens.length - 1)] ?? s.compare.rootFen;
    const uci = cand.idx > 0 ? cand.ucis[cand.idx - 1] : undefined;
    const shapes: DrawShape[] = [];
    if (cand.idx === 0 && cand.uci.length >= 4) {
      shapes.push(toShape({
        from: cand.uci.slice(0, 2),
        to: cand.uci.slice(2, 4),
        color: cand.rank === 1 ? 'green' : cand.kind === 'played' ? 'blue' : 'orange',
      }));
    }
    return {
      ...base,
      fen,
      lastMove: lastOf(uci),
      check: checkOf(fen),
      shapes,
      badge: cand.idx === 1 && cand.cls && s.settings.show_class_on_board ? { square: cand.uci.slice(2, 4), cls: cand.cls } : null,
      resetKey,
    };
  }

  if (s.threat && s.threat.fens.length > 0) {
    const t = s.threat;
    const fen = t.fens[Math.min(t.idx, t.fens.length - 1)] ?? fenAtPly(s, s.ply);
    const uci = t.idx > 0 ? t.ucis[t.idx - 1] : undefined;
    return {
      ...base,
      fen,
      lastMove: lastOf(uci),
      check: checkOf(fen),
      shapes: t.arrows.map(toShape),
      resetKey,
    };
  }

  if (s.whyNot) {
    const w = s.whyNot;
    const picking = w.phase === 'pick' || w.phase === 'error';
    const fen = picking ? w.fen : w.fens[Math.min(w.idx, w.fens.length - 1)] ?? w.fen;
    const uci = picking ? undefined : w.idx > 0 ? w.ucis[w.idx - 1] : undefined;
    return {
      ...base,
      fen,
      lastMove: lastOf(uci),
      check: checkOf(fen),
      mode: picking ? 'whynot' : 'view',
      movableColor: picking ? turnOf(fen) : undefined,
      dests: picking ? destsFor(fen) : base.dests,
      shapes: whyNotArrows(w).map(toShape),
      resetKey: `${resetKey}|wn${w.phase}`,
    };
  }

  if (s.guess) {
    const root = fenAtPly(s, s.ply);
    const move = s.guess.uci ? playUci(root, s.guess.uci) : null;
    const fen = move?.chess.fen() ?? root;
    return {
      ...base,
      fen,
      lastMove: lastOf(s.guess.uci),
      check: checkOf(fen),
      mode: move ? 'view' : 'guess',
      movableColor: move ? undefined : turnOf(fen),
      dests: move ? base.dests : destsFor(fen),
      resetKey,
    };
  }

  // Explore and review branches: legal moves for the side to move, with branch feedback.
  if (s.explore) {
    const turn = turnOf(s.explore.fen);
    const hidden = isSpoilerHidden(s);
    const p = hidden ? null : (s.explore.feedback?.analysis ?? null);
    const note = hidden ? null : (s.explore.feedback?.note ?? null);
    const shapes: DrawShape[] = [];
    if (p && (s.settings.arrows === 'coach' || s.settings.arrows === 'both') && note) {
      shapes.push(...note.arrows.map(toShape));
    }
    if (
      p?.best_uci &&
      p.best_uci !== p.uci &&
      shouldShareBestMove(p.class) &&
      (s.settings.arrows === 'best' || s.settings.arrows === 'both')
    ) {
      shapes.push(toShape({ from: p.best_uci.slice(0, 2), to: p.best_uci.slice(2, 4), color: 'green' }));
    }
    return {
      ...base,
      fen: s.explore.fen,
      lastMove: s.explore.lastMove ?? undefined,
      check: checkOf(s.explore.fen),
      mode: 'explore',
      movableColor: turn,
      dests: destsFor(s.explore.fen),
      shapes,
      badge: p && s.settings.show_class_on_board ? { square: p.uci.slice(2, 4), cls: p.class } : null,
      resetKey,
    };
  }

  const hoverShapes: DrawShape[] = [];
  if (s.hover?.uci) {
    hoverShapes.push({
      orig: s.hover.uci.slice(0, 2) as never,
      dest: s.hover.uci.slice(2, 4) as never,
      brush: 'orange',
    });
  }
  // A square named in the coach text is only pointed at: blue is reserved for the opponent's plan.
  if (s.hover?.square) hoverShapes.push({ orig: s.hover.square as never, brush: 'orange' });

  // Retry drill.
  if (s.retry) {
    const pos = effectivePlyPosition(s, s.retry.ply);
    const p = effectivePlyAnalysis(s, s.retry.ply);
    if (pos && p) {
      if (s.retry.status === 'solved' && s.retry.solvedWith) {
        const r = playUci(pos.fen_before, s.retry.solvedWith);
        const fen = r?.chess.fen() ?? pos.fen_after;
        return {
          ...base,
          fen,
          lastMove: lastOf(s.retry.solvedWith),
          check: checkOf(fen),
          badge: { square: s.retry.solvedWith.slice(2, 4), cls: 'best' },
          resetKey,
        };
      }
      if (s.retry.status === 'revealed' && p.best_uci) {
        return {
          ...base,
          fen: pos.fen_before,
          lastMove: lastOf(effectivePlyAnalysis(s, s.retry.ply - 1)?.uci ?? s.bundle?.game.moves[s.retry.ply - 2]?.uci),
          check: checkOf(pos.fen_before),
          shapes: [toShape({ from: p.best_uci.slice(0, 2), to: p.best_uci.slice(2, 4), color: 'green' }), ...hoverShapes],
          resetKey,
        };
      }
      return {
        ...base,
        fen: pos.fen_before,
        lastMove: lastOf(effectivePlyAnalysis(s, s.retry.ply - 1)?.uci ?? s.bundle?.game.moves[s.retry.ply - 2]?.uci),
        check: checkOf(pos.fen_before),
        mode: 'retry',
        movableColor: p.color,
        dests: destsFor(pos.fen_before),
        hintSquare: s.retry.hintShown && p.best_uci ? p.best_uci.slice(0, 2) : null,
        shapes: hoverShapes,
        resetKey,
      };
    }
  }

  // A line played from a coach button.
  if (s.variation) {
    const v = s.variation;
    const fen = v.fens[Math.min(v.idx, v.fens.length - 1)] ?? fenAtPly(s, s.ply);
    return {
      ...base,
      fen,
      lastMove: v.idx > 0 ? lastOf(v.ucis[v.idx - 1]) : lastOf(effectivePlyAnalysis(s)?.uci),
      check: checkOf(fen),
      shapes: [...v.arrows.map(toShape), ...hoverShapes],
      resetKey,
    };
  }

  // Pre-reveal Decision Journal: show the position before the move so the user can pick a candidate
  // move and record their evaluation without seeing the played move or engine verdict.
  if (isJournalBlind(s) && s.decisionJournal?.draft) {
    const draft = s.decisionJournal.draft;
    const candidateShapes: DrawShape[] =
      draft.candidateUci.length >= 4
        ? [toShape({ from: draft.candidateUci.slice(0, 2), to: draft.candidateUci.slice(2, 4), color: 'blue' })]
        : [];
    return {
      ...base,
      fen: draft.fen,
      lastMove: lastOf(effectivePlyAnalysis(s, draft.ply - 1)?.uci),
      check: checkOf(draft.fen),
      mode: 'journal',
      movableColor: draft.color,
      dests: destsFor(draft.fen),
      shapes: [...candidateShapes, ...hoverShapes],
      badge: null,
      resetKey: `${resetKey}|j:${draft.ply}:${draft.candidateUci}`,
    };
  }

  // Plain review.
  const fen = fenAtPly(s, s.ply);
  const p = effectivePlyAnalysis(s);
  const hidden = isSpoilerHidden(s);
  const shapes: DrawShape[] = [];
  if (s.screen === 'review' && p && !hidden) {
    const mode = s.settings.arrows;
    const note = effectivePlyNote(s);
    if ((mode === 'coach' || mode === 'both') && note) shapes.push(...note.arrows.map(toShape));
    if ((mode === 'best' || mode === 'both') && p.best_uci && p.best_uci !== p.uci && shouldShareBestMove(p.class)) {
      shapes.push(toShape({ from: p.best_uci.slice(0, 2), to: p.best_uci.slice(2, 4), color: 'green' }));
    }
  }
  const nextMove = s.bundle?.game.moves[s.ply];
  const spoilerInteractive =
    hidden &&
    s.screen === 'review' &&
    !!nextMove &&
    (s.spoilerFree?.side === 'both' || s.spoilerFree?.side === turnOf(fen)) &&
    !s.spoilerFree?.choices[s.ply + 1];
  const canTryMove = s.screen === 'review';
  return {
    ...base,
    fen,
    lastMove: lastOf(p?.uci ?? (s.bundle && !hasEngineAnalysis(s.bundle) ? s.bundle.game.moves[s.ply - 1]?.uci : undefined)),
    check: checkOf(fen),
    mode: spoilerInteractive ? 'spoiler' : canTryMove ? 'explore' : 'view',
    movableColor: canTryMove ? turnOf(fen) : undefined,
    dests: canTryMove ? destsFor(fen) : new Map<string, string[]>(),
    shapes: [...shapes, ...hoverShapes],
    badge: s.screen === 'review' && p && !hidden && s.settings.show_class_on_board
      ? { square: p.uci.slice(2, 4), cls: p.class, ...(trickyAt(s, p) ? { tricky: true } : {}) }
      : null,
    resetKey,
  };
}

function shouldShareBestMove(cls: MoveClass): boolean {
  return cls === 'good' || cls === 'inaccuracy' || cls === 'mistake' || cls === 'miss' || cls === 'blunder';
}

/** Position of a square as percentages of the board edge (top-left corner of the square). */
export function squarePercent(square: string, orient: Color): { x: number; y: number } {
  const file = square.charCodeAt(0) - 97;
  const rank = Number(square[1]) - 1;
  return orient === 'w' ? { x: file * 12.5, y: (7 - rank) * 12.5 } : { x: (7 - file) * 12.5, y: rank * 12.5 };
}
