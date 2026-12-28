import { playUci } from '../data/chessutil';

/**
 * Every sound but speech: the moves on the boards and the puzzle results. Two switches, one volume
 * and one voice: a new sound ends the one before it, and a result replaces the sound of its move.
 */
export type MoveCue = 'move' | 'capture' | 'check' | 'end';
type Cue = MoveCue | 'correct' | 'wrong';

export const DEFAULT_VOLUME = 50;
const PUZZLE_KEY = 'openply.puzzleSounds';
/** Moves closer together than this are a held key or a jump through the game. */
const BURST_MS = 150;
/** A move this soon after a result is the move that was judged. */
const RESULT_MS = 250;

interface Note { type?: OscillatorType; from: number; to: number; at?: number; bend: number; length: number; level?: number }
const NOTES: Record<Cue, readonly Note[]> = {
  move: [{ type: 'triangle', from: 260, to: 150, bend: 0.05, length: 0.08, level: 1.6 }],
  capture: [
    { type: 'triangle', from: 420, to: 180, bend: 0.04, length: 0.07, level: 1.6 },
    { type: 'triangle', from: 200, to: 95, at: 0.035, bend: 0.07, length: 0.12, level: 2 },
  ],
  check: [
    { from: 620, to: 620, bend: 0.05, length: 0.1 },
    { from: 830, to: 830, at: 0.09, bend: 0.05, length: 0.16 },
  ],
  end: [
    { from: 523, to: 523, bend: 0.1, length: 0.22 },
    { from: 392, to: 392, at: 0.14, bend: 0.1, length: 0.24 },
    { from: 262, to: 262, at: 0.28, bend: 0.1, length: 0.42 },
  ],
  correct: [{ from: 440, to: 660, bend: 0.12, length: 0.2 }],
  wrong: [{ from: 330, to: 247, bend: 0.12, length: 0.2 }],
};

let moves = false;
let volume = DEFAULT_VOLUME;
let audio: AudioContext | undefined;
let playing: OscillatorNode[] = [];
let lastMove = -Infinity;
let lastResult = -Infinity;

export function toVolume(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.min(100, Math.max(0, Math.round(value))) : DEFAULT_VOLUME;
}

export function setSounds(moveSounds: unknown, soundVolume: unknown): void {
  moves = moveSounds === true;
  volume = toVolume(soundVolume);
}

export function puzzleSoundsOn(): boolean {
  try { return localStorage.getItem(PUZZLE_KEY) === 'on'; } catch { return false; }
}

export function togglePuzzleSounds(): void {
  try { localStorage.setItem(PUZZLE_KEY, puzzleSoundsOn() ? 'off' : 'on'); } catch { return; }
  puzzleTone(true);
}

export function puzzleTone(correct: boolean): void {
  if (!puzzleSoundsOn()) return;
  lastResult = performance.now();
  play(correct ? 'correct' : 'wrong', volume);
}

/** What the volume sounds like, also while the move sounds are off. */
export function playSample(at: number): void {
  play('move', at);
}

function playMove(cue: MoveCue): void {
  const now = performance.now();
  const burst = now - lastMove < BURST_MS;
  lastMove = now;
  if (!burst && now - lastResult >= RESULT_MS) play(cue, volume);
}

function play(cue: Cue, at: number): void {
  if (at <= 0) return;
  try {
    audio ??= new AudioContext();
    void audio.resume().catch(() => {});
    for (const tone of playing) tone.stop();
    const start = audio.currentTime;
    playing = NOTES[cue].map((note) => {
      const tone = audio!.createOscillator();
      const gain = audio!.createGain();
      const from = start + (note.at ?? 0);
      const level = 0.0012 * at * (note.level ?? 1);
      tone.type = note.type ?? 'sine';
      tone.frequency.setValueAtTime(note.from, from);
      tone.frequency.exponentialRampToValueAtTime(note.to, from + note.bend);
      gain.gain.setValueAtTime(level, from);
      gain.gain.exponentialRampToValueAtTime(level / 60, from + note.length);
      tone.connect(gain).connect(audio!.destination);
      tone.start(from);
      tone.stop(from + note.length + 0.01);
      return tone;
    });
  } catch { /* Audio is optional on embedded webviews. */ }
}

/** Pieces and side to move; the counters and the en passant field differ between sources. */
const position = (fen: string): string => fen.split(' ').slice(0, 2).join(' ');

function cueOf(played: NonNullable<ReturnType<typeof playUci>>): MoveCue {
  return played.chess.isGameOver() ? 'end' : played.chess.inCheck() ? 'check' : played.move.captured ? 'capture' : 'move';
}

/** The sound of the one move that leads from `before` to `after`; none for steps back and jumps. */
export function moveCue(before: string, after: string, move: readonly string[] | null | undefined): MoveCue | null {
  if (!before || !move || move.length < 2) return null;
  for (const promotion of ['', 'q', 'n', 'r', 'b']) {
    const played = playUci(before, `${move[0]}${move[1]}${promotion}`);
    if (played && position(played.chess.fen()) === position(after)) return cueOf(played);
  }
  return null;
}

/** The sounds of one board. It follows the position shown, so every way to make a move is covered. */
export class BoardSounds {
  private fen = '';
  /** The position after a move the user has just made here; it has sounded already. */
  private made = '';

  constructor(private readonly host: HTMLElement) {}

  /** The user has put a piece down. The screen may show the new position much later, or never. */
  userMove(uci: string): void {
    const played = moves ? playUci(this.fen, uci) : null;
    this.made = played?.chess.fen() ?? '';
    if (played) playMove(cueOf(played));
  }

  show(fen: string, lastMove: readonly string[] | null | undefined): void {
    if (fen === this.fen) return;
    const { fen: before, made } = this;
    this.fen = fen;
    this.made = '';
    if (!moves || (made && position(made) === position(fen))) return;
    // A board behind another screen keeps following its game.
    if (!this.host.getClientRects().length) return;
    const cue = moveCue(made, fen, lastMove) ?? moveCue(before, fen, lastMove);
    if (cue) playMove(cue);
  }
}
