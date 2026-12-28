import { localizeError } from '../../../i18n/errors';
import { t as tr, tn } from '../../../i18n';
import { playUci } from '../../../data/chessutil';
import { spansToText } from '../../../data/coachGen';
import { addResult, emptyTotals, loadTrainingTotals, recordTraining, type TrainingResult } from '../../../data/trainingResults';
import type { ShieldDrill } from '../../../data/puzzleTypes';
import { markShieldPlayed } from '../../../logic/trainingToday';
import { escapeHtml } from '../../icons';
import { PracticeBoard } from '../practice/board';
import type { TrainSectionDeps } from '../registry';

export function mountBlunderShield(host: HTMLElement, deps: TrainSectionDeps): () => void {
  const view = new ShieldView(host, deps);
  void view.load();
  void view.loadTotals();
  return () => view.dispose();
}

class ShieldView {
  private drills: ShieldDrill[] = [];
  private index = 0;
  private streak = 0;
  private seconds = 15;
  private totals = emptyTotals();
  private totalsProblem = '';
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
    this.host.innerHTML = `<p class="practice-loading">${tr('training.blunderShield.findingTrapsInYourGames')}</p>`;
    try {
      if (!this.deps.source.blunderShield) {
        this.home(tr('training.blunderShield.openTheDesktopAppToPractise'));
        return;
      }
      const drills = await this.deps.source.blunderShield(100);
      if (this.disposed) return;
      this.drills = drills;
      this.home(drills.length ? '' : tr('training.blunderShield.noTrapsReadyYetAnalyseGames'));
    } catch (error) {
      if (!this.disposed) this.home(localizeError(error), true);
    }
  }

  async loadTotals(): Promise<void> {
    try {
      const totals = await loadTrainingTotals(this.deps.source, 'blunder_shield');
      if (this.disposed) return;
      this.totals = totals;
      this.paintTotals();
    } catch (error) {
      console.warn('Training results: archive unavailable', error);
      this.paintTotals(tr('training.results.couldNotLoad'));
    }
  }

  private paintTotals(problem = ''): void {
    if (this.disposed) return;
    this.totalsProblem = problem;
    const line = this.host.querySelector<HTMLElement>('[data-shield-totals]');
    if (line) line.textContent = this.totalsText();
  }

  private totalsText(): string {
    const { completed, solved } = this.totals;
    const total = completed > 0 ? tn('training.results.shieldTotals', completed, { value: Math.round((100 * solved) / completed) }) : '';
    return [total, this.totalsProblem].filter(Boolean).join(' · ');
  }

  private save(drill: ShieldDrill, solved: boolean, elapsed: number): void {
    const result: TrainingResult = {
      id: crypto.randomUUID(), section: 'blunder_shield', drill_id: `game:${drill.game_id}:shield:${drill.ply}`,
      game_id: drill.game_id, ply: drill.ply, solved, score: null, elapsed_ms: Math.round(elapsed),
      details: { limit_ms: this.seconds * 1000 }, finished_at: Date.now(),
    };
    this.totals = addResult(this.totals, result);
    recordTraining(this.deps.source, result).then(() => this.paintTotals(), (error: unknown) => {
      console.warn('Training results: not saved', error);
      this.paintTotals(tr('training.results.notSaved'));
    });
  }

  private home(message = '', retry = false): void {
    this.deps.coach?.hide();
    this.board?.dispose();
    this.board = undefined;
    this.host.innerHTML = `<section class="practice-home drill-home">
      <header class="practice-home-head"><div><p class="practice-kicker">${tr('training.blunderShield.fromYOURGAMES')}</p>
        <h2>${tr('training.blunderShield.blunderShield')}</h2><p>${tr('training.blunderShield.oneMoveLedToTroubleIn')}</p></div></header>
      <div class="practice-panel">${message ? `<p role="status">${escapeHtml(message)}</p>` : ''}
        ${retry ? `<button class="chip-btn" data-action="retry">${tr('insights.tryAgain')}</button>` : ''}
        <p class="practice-muted" role="status" data-shield-totals>${this.totalsText()}</p>
        ${this.drills.length ? `<h3>${tr('training.blunderShield.timePerPosition')}</h3><div class="drill-actions">
          ${[10, 15, 20].map((s) => `<button class="chip-btn" data-action="time" data-value="${s}" aria-pressed="${s === this.seconds}">${tr('training.blunderShield.seconds', { value: s })}</button>`).join('')}
          </div><div class="drill-actions"><button class="btn-primary" data-action="start">${tr('training.blunderShield.startS', { value: this.seconds })}</button>
          <span class="practice-muted">${tn('training.blunderShield.ready', this.drills.length)}</span></div>` : ''}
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
      case 'end': this.home(tr('training.blunderShield.finalStreak', { value: this.streak })); break;
    }
  };

  private start(): void {
    this.deps.coach?.hide();
    const drill = this.drills[this.index]!;
    this.choices = Math.random() < 0.5 ? [drill.safe, drill.trap] : [drill.trap, drill.safe];
    this.board?.dispose();
    this.host.innerHTML = `<section class="practice-play">
      <header class="practice-goal-banner drill-banner"><h2>${tr('training.blunderShield.blunderShield')}</h2><strong data-streak>${tr('training.blunderShield.streak', { value: this.streak })}</strong>
        <progress max="${this.seconds}" value="${this.seconds}" aria-label="${tr('training.blunderShield.timeRemaining')}"></progress><span class="drill-clock" role="timer">${this.seconds}s</span></header>
      <div class="practice-board-layout"><div class="practice-board" aria-label="${tr('training.blunderShield.candidateMoves')}"></div>
        <aside class="practice-coach"><h3>${tr('training.puzzles.toMove', { value: drill.fen.split(' ')[1] === 'w' ? tr('summary.white') : tr('summary.black') })}</h3>
        <p>${tr('training.blunderShield.whichMoveAvoidsTheTrap')}</p><div class="drill-actions">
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
    this.save(drill, correct, this.seconds * 1000 - remaining);
    this.host.querySelector<HTMLElement>('[data-streak]')!.textContent = tr('training.blunderShield.streak', { value: this.streak });
    this.deps.coach?.show({
      key: `shield:${drill.game_id}:${drill.ply}`,
      fen: drill.fen,
      solution: [drill.safe],
      solved: correct,
      gameId: drill.game_id,
      ply: drill.ply,
    });
    const trap = playUci(drill.fen, drill.trap)!;
    const safe = playUci(drill.fen, drill.safe)!;
    this.position(trap.chess.fen(), drill.trap, [{ uci: drill.refutation[0]!, brush: 'red' }]);
    const line = drill.refutation.map((uci) => trap.chess.move(uci).san).join(' ');
    const note = drill.note;
    const explanation = [note.why, note.missed?.length ? note.missed : note.better].map(spansToText).join(' ');
    this.host.querySelector<HTMLElement>('.practice-coach')!.innerHTML = `<h3 role="status">${remaining === 0 ? tr('training.blunderShield.timeSUp') : correct ? tr('training.blunderShield.trapAvoided') : tr('training.blunderShield.caughtInTheTrap')}</h3>
      <p class="practice-better">${tr('training.blunderShield.safeMove', { value: escapeHtml(safe.move.san) })}</p>
      <p class="drill-line">${tr('training.blunderShield.afterYourTheOpponentCanPlay', { value: escapeHtml(trap.move.san) })} <strong>${escapeHtml(line)}</strong></p>
      <p>${escapeHtml(explanation)}</p><div class="drill-actions">
        <button class="btn-primary" data-action="next">${this.index + 1 === this.drills.length ? tr('training.blunderShield.repeatDrills') : tr('training.blunderShield.nextTrap')}</button>
        <button class="chip-btn" data-action="game">${tr('training.blunderShield.sourceGame')}</button>
        <button class="chip-btn" data-action="end">${tr('training.blunderShield.finish')}</button>
      </div>`;
  }
}
