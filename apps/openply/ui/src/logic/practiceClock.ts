import type { Color } from '../data/types';

export interface PracticeClockConfig {
  whiteMs: number;
  blackMs: number;
  incrementMs: number;
  active: Color;
  /** Injectable monotonic clock in ms (defaults to `performance.now()`). */
  now?: () => number;
}

export interface PracticeClockSnapshot {
  whiteMs: number;
  blackMs: number;
  incrementMs: number;
  active: Color | null;
  running: boolean;
  flagged: Color | null;
}

/**
 * Dual countdown chess clock with Fischer increment for Clock-Restored Conversion Challenges.
 * Uses an injectable monotonic timestamp so unit tests run deterministically offline.
 */
export class PracticeClock {
  private whiteMs: number;
  private blackMs: number;
  readonly incrementMs: number;
  private active: Color | null;
  private running = false;
  private flagged: Color | null = null;
  private turnStartedAt: number | null = null;
  private readonly now: () => number;

  constructor(config: PracticeClockConfig) {
    this.whiteMs = Math.max(0, Math.round(config.whiteMs));
    this.blackMs = Math.max(0, Math.round(config.blackMs));
    this.incrementMs = Math.max(0, Math.round(config.incrementMs));
    this.active = config.active;
    this.now = config.now ?? (() => (typeof performance !== 'undefined' ? performance.now() : Date.now()));
  }

  start(turn?: Color): PracticeClockSnapshot {
    if (this.flagged) return this.snapshot();
    if (turn) this.active = turn;
    this.running = true;
    this.turnStartedAt = this.now();
    return this.snapshot();
  }

  pause(): PracticeClockSnapshot {
    this.settleElapsed();
    this.running = false;
    this.turnStartedAt = null;
    return this.snapshot();
  }

  private settleElapsed(): number {
    if (!this.running || this.turnStartedAt == null || !this.active || this.flagged) return 0;
    const current = this.now();
    const elapsed = Math.max(0, Math.round(current - this.turnStartedAt));
    this.turnStartedAt = current;
    if (this.active === 'w') {
      this.whiteMs = Math.max(0, this.whiteMs - elapsed);
      if (this.whiteMs === 0) {
        this.flagged = 'w';
        this.running = false;
      }
    } else {
      this.blackMs = Math.max(0, this.blackMs - elapsed);
      if (this.blackMs === 0) {
        this.flagged = 'b';
        this.running = false;
      }
    }
    return elapsed;
  }

  /** Tick the active clock and report the latest snapshot (detecting timeout flags). */
  tick(): PracticeClockSnapshot {
    this.settleElapsed();
    return this.snapshot();
  }

  /**
   * Commit a move by `mover`: deducts elapsed think time, checks for flag, applies Fischer
   * increment if time remains, and hands the clock to the opponent.
   */
  commitMove(mover: Color, pauseNext = false): { remainingMs: number; thinkMs: number; flagged: boolean } {
    const thinkMs = this.running && this.active === mover ? this.settleElapsed() : 0;
    if (this.flagged === mover) {
      return { remainingMs: 0, thinkMs, flagged: true };
    }
    if (mover === 'w') {
      this.whiteMs += this.incrementMs;
    } else {
      this.blackMs += this.incrementMs;
    }
    this.active = mover === 'w' ? 'b' : 'w';
    if (pauseNext) this.running = false;
    if (this.running) {
      this.turnStartedAt = this.now();
    }
    return {
      remainingMs: mover === 'w' ? this.whiteMs : this.blackMs,
      thinkMs,
      flagged: false,
    };
  }

  remainingFor(color: Color): number {
    const snap = this.snapshot();
    return color === 'w' ? snap.whiteMs : snap.blackMs;
  }

  snapshot(): PracticeClockSnapshot {
    let whiteMs = this.whiteMs;
    let blackMs = this.blackMs;
    let flagged = this.flagged;
    if (this.running && this.turnStartedAt != null && this.active && !flagged) {
      const elapsed = Math.max(0, Math.round(this.now() - this.turnStartedAt));
      if (this.active === 'w') {
        whiteMs = Math.max(0, whiteMs - elapsed);
        if (whiteMs === 0) flagged = 'w';
      } else {
        blackMs = Math.max(0, blackMs - elapsed);
        if (blackMs === 0) flagged = 'b';
      }
    }
    return {
      whiteMs,
      blackMs,
      incrementMs: this.incrementMs,
      active: this.active,
      running: this.running && !flagged,
      flagged,
    };
  }
}
