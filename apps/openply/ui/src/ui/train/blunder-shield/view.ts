import { playUci } from '../../../data/chessutil';
import { spansToText } from '../../../data/coachGen';
import type { ShieldDrill } from '../../../data/puzzleTypes';
import { markShieldPlayed } from '../../../logic/trainingToday';
import { escapeHtml } from '../../icons';
import { PracticeBoard } from '../practice/board';
import type { TrainSectionDeps } from '../registry';

export function mountBlunderShield(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new ShieldView(host, deps);
  void view.load();
  return () => view.dispose();
}

class ShieldView {
  private drills: ShieldDrill[] = [];
  private index = 0;
  private streak = 0;
  private seconds = 15;
  private deadline = 0;
  private choices: string[] = [];
  private board?: PracticeBoard;
  private timer?: ReturnType<typeof setInterval>;
  private disposed = false;

  constructor(private readonly host: HTMLElement, private readonly deps: TrainSectionDeps) {
    host.addEventListener('click', this.onClick);
  }

  private stop(): void {
    clearInterval(this.timer);
    this.timer = undefined;
  }

  dispose(): void {
    this.disposed = true;
    this.stop();
    this.board?.dispose();
    this.host.removeEventListener('click', this.onClick);
  }

  async load(): Promise<void> {
    this.host.innerHTML = '<p class="practice-loading">Finding traps in your games…</p>';
    try {
      if (!this.deps.source.blunderShield) {
        this.home('Open the desktop app to practise with your local archive.');
        return;
      }
      const drills = await this.deps.source.blunderShield(100);
      if (this.disposed) return;
      this.drills = drills;
      this.home(drills.length ? '' : 'No traps ready yet. Analyse games with your colour set in the Library. Each drill needs a mistake or blunder costing at least 0.15 expected points and a saved reply.');
    } catch (error) {
      if (!this.disposed) this.home(String(error), true);
    }
  }

  private home(message = '', retry = false): void {
    this.board?.dispose();
    this.board = undefined;
    this.host.innerHTML = `<section class="practice-home drill-home">
      <header class="practice-home-head"><div><p class="practice-kicker">FROM YOUR GAMES</p>
        <h2>Blunder Shield</h2><p>One move led to trouble in your game. Pick the safer move before the clock runs out.</p></div></header>
      <div class="practice-panel">${message ? `<p role="status">${escapeHtml(message)}</p>` : ''}
        ${retry ? '<button class="chip-btn" data-action="retry">Try again</button>' : ''}
        ${this.drills.length ? `<h3>Time per position</h3><div class="drill-actions">
          ${[10, 15, 20].map((s) => `<button class="chip-btn" data-action="time" data-value="${s}" aria-pressed="${s === this.seconds}">${s} seconds</button>`).join('')}
          </div><div class="drill-actions"><button class="btn-primary" data-action="start">Start · ${this.seconds}s</button>
          <span class="practice-muted">${this.drills.length} ${this.drills.length === 1 ? 'position' : 'positions'} ready</span></div>` : ''}
      </div></section>`;
  }

  private onClick = (event: Event): void => {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-action]');
    if (!button) return;
    const value = Number(button.dataset['value']);
    switch (button.dataset['action']) {
      case 'retry': void this.load(); break;
      case 'time': this.seconds = value; this.home(); break;
      case 'start':
        this.index = 0;
        this.streak = 0;
        for (let i = this.drills.length - 1; i > 0; i--) {
          const j = Math.floor(Math.random() * (i + 1));
          [this.drills[i], this.drills[j]] = [this.drills[j]!, this.drills[i]!];
        }
        this.start();
        break;
      case 'choose': this.resolve(this.choices[value]); break;
      case 'next':
        this.index = (this.index + 1) % this.drills.length;
        this.start();
        break;
      case 'game': {
        const drill = this.drills[this.index]!;
        this.deps.go({ name: 'review', gameId: drill.game_id, ply: drill.ply });
        break;
      }
      case 'end': this.home(`Final streak · ${this.streak}`); break;
    }
  };

  private start(): void {
    const drill = this.drills[this.index]!;
    this.choices = Math.random() < 0.5 ? [drill.safe, drill.trap] : [drill.trap, drill.safe];
    this.board?.dispose();
    this.host.innerHTML = `<section class="practice-play">
      <header class="practice-goal-banner drill-banner"><h2>Blunder Shield</h2><strong data-streak>Streak · ${this.streak}</strong>
        <progress max="${this.seconds}" value="${this.seconds}" aria-label="Time remaining"></progress><span class="drill-clock" role="timer">${this.seconds}s</span></header>
      <div class="practice-board-layout"><div class="practice-board" aria-label="Candidate moves"></div>
        <aside class="practice-coach"><h3>${drill.fen.split(' ')[1] === 'w' ? 'White' : 'Black'} to move</h3>
        <p>Which move avoids the trap?</p><div class="drill-actions">
        ${this.choices.map((uci, i) => `<button class="chip-btn drill-choice" style="--arrow:${i ? '#f0a030' : '#5a9bd5'}" data-action="choose" data-value="${i}">${escapeHtml(playUci(drill.fen, uci)!.move.san)}</button>`).join('')}
        </div></aside></div></section>`;
    this.board = new PracticeBoard(this.host.querySelector<HTMLElement>('.practice-board')!, () => {});
    this.position(drill.fen, null, this.choices.map((uci, i) => ({ uci, brush: i ? 'orange' : 'blue' })));
    this.deadline = performance.now() + this.seconds * 1000;
    this.timer = setInterval(() => {
      const remaining = this.deadline - performance.now();
      if (remaining <= 0) this.resolve();
      else this.paintTime(remaining);
    }, 100);
  }

  private paintTime(remaining: number): void {
    this.host.querySelector<HTMLElement>('[role="timer"]')!.textContent = `${Math.ceil(remaining / 1000)}s`;
    this.host.querySelector<HTMLProgressElement>('progress')!.value = remaining / 1000;
  }

  private position(fen: string, lastMove: string | null, arrows: { uci: string; brush: string }[]): void {
    this.board?.update({ fen, lastMove, arrows, orientation: this.drills[this.index]!.fen.split(' ')[1] === 'w' ? 'w' : 'b',
      interactive: false, dests: new Map(), hintArrow: null });
  }

  private resolve(choice?: string): void {
    if (this.timer === undefined) return;
    this.stop();
    const remaining = Math.max(0, this.deadline - performance.now());
    this.paintTime(remaining);
    const drill = this.drills[this.index]!;
    const correct = remaining > 0 && choice === drill.safe;
    this.streak = correct ? this.streak + 1 : 0;
    markShieldPlayed();
    this.host.querySelector<HTMLElement>('[data-streak]')!.textContent = `Streak · ${this.streak}`;
    const trap = playUci(drill.fen, drill.trap)!;
    const safe = playUci(drill.fen, drill.safe)!;
    this.position(trap.chess.fen(), drill.trap, [{ uci: drill.refutation[0]!, brush: 'red' }]);
    const line = drill.refutation.map((uci) => trap.chess.move(uci).san).join(' ');
    const note = drill.note;
    const explanation = [note.why, note.missed?.length ? note.missed : note.better].map(spansToText).join(' ');
    this.host.querySelector<HTMLElement>('.practice-coach')!.innerHTML = `<h3 role="status">${remaining === 0 ? 'Time’s up' : correct ? 'Trap avoided' : 'Caught in the trap'}</h3>
      <p class="practice-better">Safe move · ${escapeHtml(safe.move.san)}</p>
      <p class="drill-line">After your ${escapeHtml(trap.move.san)}, the opponent can play <strong>${escapeHtml(line)}</strong></p>
      <p>${escapeHtml(explanation)}</p><div class="drill-actions">
        <button class="btn-primary" data-action="next">${this.index + 1 === this.drills.length ? 'Repeat drills' : 'Next trap'}</button>
        <button class="chip-btn" data-action="game">Source game</button>
        <button class="chip-btn" data-action="end">Finish</button>
      </div>`;
  }
}
