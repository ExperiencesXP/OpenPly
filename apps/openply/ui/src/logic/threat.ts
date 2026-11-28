import { Chess } from 'chess.js';
import type { ThreatLine, ThreatReport } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import type { Arrow, ReviewBundle } from '../data/types';
import { clampPly } from './nav';

export type ThreatTab = 'threat' | 'punishment' | 'defence';

export interface ThreatViewState {
  ply: number;
  loading: boolean;
  error: string | null;
  report: ThreatReport | null;
  tab: ThreatTab;
  idx: number;
  fens: string[];
  ucis: string[];
  sans: string[];
  arrows: Arrow[];
}

export function expandThreatLine(line: ThreatLine | null): {
  fens: string[];
  ucis: string[];
  sans: string[];
  arrows: Arrow[];
} {
  if (!line) return { fens: [], ucis: [], sans: [], arrows: [] };
  const fens = [line.fen_start];
  const ucis: string[] = [];
  const sans: string[] = [];
  let chess = new Chess(line.fen_start);
  for (let i = 0; i < line.ucis.length; i++) {
    const uci = line.ucis[i]!;
    const res = playUci(chess.fen(), uci);
    if (!res) break;
    chess = res.chess;
    fens.push(chess.fen());
    ucis.push(uci);
    sans.push(line.sans[i] ?? res.move.san);
  }
  return { fens, ucis, sans, arrows: line.arrows };
}

export function lineForThreatTab(report: ThreatReport, tab: ThreatTab): ThreatLine | null {
  if (tab === 'threat') return report.threat;
  if (tab === 'punishment') return report.punishment;
  return report.defence_supported ? report.defence : null;
}

export function applyThreatTab(state: ThreatViewState, tab: ThreatTab): ThreatViewState {
  if (!state.report) return { ...state, tab, idx: 0, fens: [], ucis: [], sans: [], arrows: [] };
  const line = lineForThreatTab(state.report, tab);
  const expanded = expandThreatLine(line);
  return {
    ...state,
    tab,
    idx: expanded.ucis.length > 0 ? 1 : 0,
    ...expanded,
  };
}

export function stepThreatState(state: ThreatViewState, delta: number): ThreatViewState {
  if (state.ucis.length === 0) return state;
  return { ...state, idx: clampPly(state.idx + delta, state.ucis.length) };
}

export function jumpThreatState(state: ThreatViewState, idx: number): ThreatViewState {
  if (state.ucis.length === 0) return state;
  return { ...state, idx: clampPly(idx, state.ucis.length) };
}

export function defaultThreatTab(report: ThreatReport): ThreatTab {
  if (report.threat) return 'threat';
  if (report.punishment) return 'punishment';
  if (report.defence_supported && report.defence) return 'defence';
  return 'threat';
}

function nullMoveFen(fen: string): string | null {
  try {
    const chess = new Chess(fen);
    if (chess.inCheck()) return null;
    const parts = fen.split(/\s+/);
    if (parts.length < 4) return null;
    parts[1] = parts[1] === 'b' ? 'w' : 'b';
    parts[3] = '-';
    const next = parts.join(' ');
    new Chess(next);
    return next;
  } catch {
    return null;
  }
}

/** Deterministic offline fallback when no live backend `reviewThreat` is attached. */
export function fallbackThreatReport(bundle: ReviewBundle, ply: number): ThreatReport | null {
  const pos = bundle.positions[ply - 1];
  const an = bundle.analysis.plies[ply - 1];
  if (!pos || !an) return null;

  const nextPos = bundle.positions[ply] ?? null;
  const nextLine = nextPos?.lines[0] ?? null;

  const punishment: ThreatLine | null = nextLine
    ? {
        fen_start: pos.fen_after,
        ucis: nextLine.pv.slice(0, 6),
        sans: nextLine.pv_san.slice(0, 6),
        score: nextLine.score,
        arrows: nextLine.uci.length >= 4
          ? [{ from: nextLine.uci.slice(0, 2), to: nextLine.uci.slice(2, 4), color: 'blue' }]
          : [],
      }
    : null;

  const punishment_note = punishment
    ? `Strongest reply after ${an.san} is ${punishment.sans[0] ?? punishment.ucis[0]}.`
    : 'No follow-up punishment line is available after this move.';

  const nullFen = nullMoveFen(pos.fen_before);
  let threat: ThreatLine | null = null;
  let threat_note = 'No null-move threat search available offline.';
  if (!nullFen) {
    threat_note = 'Your king was already in check before this move.';
  } else {
    const nullChess = new Chess(nullFen);
    const legal = nullChess.moves({ verbose: true });
    // Check if opponent's punishment move was already a legal threat before our move (e.g. hanging piece / mate).
    const sameThreat = punishment?.ucis[0]
      ? legal.find((m) => `${m.from}${m.to}${m.promotion ?? ''}` === punishment.ucis[0])
      : undefined;
    const mateMove = legal.find((m) => m.san.includes('#'));
    const chosen = mateMove ?? sameThreat;
    if (chosen) {
      const uci = `${chosen.from}${chosen.to}${chosen.promotion ?? ''}`;
      threat = {
        fen_start: nullFen,
        ucis: [uci],
        sans: [chosen.san],
        score: punishment?.score ?? { kind: 'cp', value: 0 },
        arrows: [{ from: chosen.from, to: chosen.to, color: 'red' }],
      };
      threat_note = `If you pass the turn, the opponent threatens ${chosen.san}.`;
    }
  }

  const bestLine = pos.lines[0] ?? null;
  const playedIsBest = bestLine?.uci === an.uci;
  const defenceSupported = !!bestLine && !playedIsBest && an.ep_loss >= 0.04;
  const defence: ThreatLine | null = defenceSupported && bestLine
    ? {
        fen_start: pos.fen_before,
        ucis: bestLine.pv.slice(0, 6),
        sans: bestLine.pv_san.slice(0, 6),
        score: bestLine.score,
        arrows: [{ from: bestLine.uci.slice(0, 2), to: bestLine.uci.slice(2, 4), color: 'green' }],
      }
    : null;
  const defence_note = playedIsBest
    ? 'You already played the engine’s strongest move here.'
    : defenceSupported && defence
      ? `${defence.sans[0] ?? defence.ucis[0]} defends against the threat.`
      : 'The engine finds no significantly stronger defence against this threat.';

  return {
    fen_before: pos.fen_before,
    fen_after: pos.fen_after,
    threat,
    threat_note,
    punishment,
    punishment_note,
    defence,
    defence_supported: defenceSupported,
    defence_note,
  };
}
