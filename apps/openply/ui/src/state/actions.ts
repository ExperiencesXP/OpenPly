import { Chess } from 'chess.js';
import { playUci } from '../data/chessutil';
import type { ReviewSource } from '../data/source';
import { retryEligible, type Arrow, type ReviewSettings, type Span, type VisualButton } from '../data/types';
import { formatScore, toWhitePov } from '../logic/evalmath';
import type { KeyAction } from '../logic/keyboard';
import { clampPly, navTargets, nextTarget, prevTarget, type NavFilter } from '../logic/nav';
import { evaluateRetry } from '../logic/retry';
import { Voice } from '../ui/voice';
import {
  canRetry,
  fenAtPly,
  plyAnalysis,
  plyNote,
  plyPosition,
  totalPlies,
  userColor,
} from './selectors';
import type { Store, Variation } from './store';

const AUTOPLAY_MS = 1250;
const VARIATION_MS = 850;

const t = (text: string): Span => ({ kind: 'text', text });

/** All user intents. The DOM layer calls these; they only touch the store. */
export class Controller {
  private autoplayTimer: number | null = null;
  private variationTimer: number | null = null;
  private toastTimer: number | null = null;
  readonly voice = new Voice();

  constructor(
    readonly store: Store,
    private readonly source: ReviewSource,
  ) {}

  get s() {
    return this.store.state;
  }

  /* ------------------------------------------------------------------ loading */

  async init(): Promise<void> {
    const [settings, games] = await Promise.all([this.source.getSettings(), this.source.listGames()]);
    this.store.set({ settings, games });
    await this.loadGame(this.pickInitialGame(games.map((g) => g.id)));
  }

  private pickInitialGame(ids: string[]): string {
    const wanted = new URLSearchParams(location.search).get('game');
    return wanted && ids.includes(wanted) ? wanted : (ids[0] ?? 'game-1');
  }

  async loadGame(id: string): Promise<void> {
    this.stopAll();
    try {
      const bundle = await this.source.getBundle(id);
      this.store.set({
        gameId: id,
        bundle,
        loadError: null,
        screen: 'summary',
        ply: bundle.analysis.plies.length,
        flipped: false,
        filter: null,
        variation: null,
        retry: null,
        explore: null,
        promotion: null,
        retried: [],
        hover: null,
        gamePickerOpen: false,
        coachCollapsed: false,
        deeperOpen: false,
      });
    } catch (e) {
      this.store.set({ loadError: e instanceof Error ? e.message : String(e) });
    }
  }

  /* --------------------------------------------------------------- navigation */

  private clearTransient(): Partial<ReturnType<() => typeof this.store.state>> {
    this.clearVariationTimer();
    return { variation: null, retry: null, explore: null, promotion: null, hover: null };
  }

  startReview(filter: NavFilter | null = null, ply?: number): void {
    const first = ply ?? this.firstTarget(filter);
    this.store.set({
      ...this.clearTransient(),
      screen: 'review',
      filter,
      ply: clampPly(first, totalPlies(this.s)),
      deeperOpen: false,
    });
    this.speakCard();
  }

  private firstTarget(filter: NavFilter | null): number {
    const targets = this.targets(filter);
    return targets[0] ?? 0;
  }

  private targets(filter: NavFilter | null = this.s.filter): number[] {
    if (!this.s.bundle) return [];
    return navTargets(this.s.bundle.analysis, filter, this.s.settings.highlight_key_moves_for, userColor(this.s));
  }

  backToSummary(): void {
    this.stopAll();
    this.store.set({ ...this.clearTransient(), screen: 'summary', ply: totalPlies(this.s), filter: null });
  }

  goto(ply: number, opts: { keepAutoplay?: boolean } = {}): void {
    if (!this.s.bundle) return;
    if (!opts.keepAutoplay) this.stopAutoplay();
    const next = clampPly(ply, totalPlies(this.s));
    this.store.set({ ...this.clearTransient(), screen: 'review', ply: next, deeperOpen: false });
    this.speakCard();
  }

  next(): void {
    this.goto(this.s.ply + 1);
  }
  prev(): void {
    this.goto(this.s.ply - 1);
  }
  first(): void {
    this.goto(0);
  }
  last(): void {
    this.goto(totalPlies(this.s));
  }

  nextKey(): void {
    const tgt = nextTarget(this.targets(), this.s.ply);
    if (tgt != null) this.goto(tgt);
    else this.toast(this.s.filter ? 'That was the last one' : 'No more key moves');
  }

  prevKey(): void {
    const tgt = prevTarget(this.targets(), this.s.ply);
    if (tgt != null) this.goto(tgt);
    else this.toast('No earlier key move');
  }

  clearFilter(): void {
    this.store.set({ filter: null });
  }

  flip(): void {
    this.store.set({ flipped: !this.s.flipped });
  }

  /* ----------------------------------------------------------------- autoplay */

  toggleAutoplay(): void {
    if (this.s.autoplay) this.stopAutoplay();
    else this.startAutoplay();
  }

  private startAutoplay(): void {
    if (this.s.screen !== 'review') this.store.set({ screen: 'review' });
    if (this.s.ply >= totalPlies(this.s)) this.goto(0, { keepAutoplay: true });
    this.store.set({ autoplay: true });
    this.scheduleAutoplay();
  }

  private scheduleAutoplay(): void {
    this.clearAutoplayTimer();
    if (!this.s.autoplay) return;
    const step = () => {
      if (!this.s.autoplay) return;
      if (this.s.ply >= totalPlies(this.s)) {
        this.stopAutoplay();
        return;
      }
      this.goto(this.s.ply + 1, { keepAutoplay: true });
      if (this.s.ply >= totalPlies(this.s)) this.stopAutoplay();
      else if (!this.s.settings.voice) this.autoplayTimer = window.setTimeout(step, AUTOPLAY_MS);
    };
    if (this.s.settings.voice && this.voice.supported) {
      // Narrated auto-advance: wait for the card to be read, then move on.
      const narrateThenStep = () => {
        if (!this.s.autoplay) return;
        this.voice.onIdle(() => {
          if (!this.s.autoplay) return;
          this.autoplayTimer = window.setTimeout(() => {
            step();
            if (this.s.autoplay) narrateThenStep();
          }, 350);
        });
      };
      narrateThenStep();
    } else {
      this.autoplayTimer = window.setTimeout(step, AUTOPLAY_MS);
    }
  }

  stopAutoplay(): void {
    this.clearAutoplayTimer();
    if (this.s.autoplay) this.store.set({ autoplay: false });
    this.voice.cancel();
  }

  private clearAutoplayTimer(): void {
    if (this.autoplayTimer != null) window.clearTimeout(this.autoplayTimer);
    this.autoplayTimer = null;
  }

  private clearVariationTimer(): void {
    if (this.variationTimer != null) window.clearInterval(this.variationTimer);
    this.variationTimer = null;
  }

  stopAll(): void {
    this.stopAutoplay();
    this.clearVariationTimer();
  }

  /* ---------------------------------------------------------- coach variations */

  private setVariation(v: Variation | null, animate = true): void {
    this.clearVariationTimer();
    this.store.set({ variation: v, retry: null, explore: null, promotion: null });
    if (v && animate && v.ucis.length > 0) {
      this.variationTimer = window.setInterval(() => {
        const cur = this.s.variation;
        if (!cur || cur.idx >= cur.ucis.length) {
          this.clearVariationTimer();
          return;
        }
        this.store.set({ variation: { ...cur, idx: cur.idx + 1 } });
      }, VARIATION_MS);
    }
  }

  private buildVariation(
    kind: Variation['kind'],
    startFen: string,
    ucis: string[],
    label: string,
    note: Span[],
    arrows: Arrow[],
  ): Variation | null {
    const fens = [startFen];
    const played: string[] = [];
    const sans: string[] = [];
    let chess = new Chess(startFen);
    for (const u of ucis) {
      const r = playUci(chess.fen(), u);
      if (!r) break;
      chess = r.chess;
      fens.push(chess.fen());
      played.push(u);
      sans.push(r.move.san);
    }
    if (fens.length === 1 && ucis.length > 0) return null;
    return { kind, fens, ucis: played, sans, idx: 0, label, note, arrows };
  }

  /** Space: play / hide the continuation after the move on the board. */
  toggleShow(): void {
    if (this.s.variation) {
      this.setVariation(null);
      return;
    }
    this.show();
  }

  show(): void {
    const pos = plyPosition(this.s);
    const next = plyPosition(this.s, this.s.ply + 1);
    const line = next?.lines[0];
    if (!pos || !next || !line) {
      this.toast('No continuation to show');
      return;
    }
    const ucis = line.pv.slice(0, 6);
    const note: Span[] = [t('Likely continuation: ')];
    line.pv_san.slice(0, 6).forEach((san, i) => {
      note.push({ kind: 'move', san, uci: line.pv[i] ?? '' }, t(' '));
    });
    const v = this.buildVariation('show', pos.fen_after, ucis, 'Continuation', note, []);
    this.setVariation(v);
  }

  best(): void {
    const p = plyAnalysis(this.s);
    const pos = plyPosition(this.s);
    if (!p || !pos || !p.best_uci) return;
    if (p.best_uci === p.uci) {
      this.toast('You played the best move');
      return;
    }
    const line = pos.lines[0];
    const ucis = (line?.pv ?? [p.best_uci]).slice(0, 3);
    const sans = (line?.pv_san ?? []).slice(0, 3);
    const white = line ? toWhitePov(line.score, p.color) : null;
    const note: Span[] = [
      t('Best was '),
      { kind: 'move', san: sans[0] ?? p.best_uci, uci: p.best_uci },
      ...(white ? [t('. Your score would have been '), { kind: 'eval' as const, text: formatScore(white) }, t('.')] : [t('.')]),
    ];
    const v = this.buildVariation('best', pos.fen_before, ucis, 'Best move', note, [
      { from: p.best_uci.slice(0, 2), to: p.best_uci.slice(2, 4), color: 'green' },
    ]);
    this.setVariation(v);
  }

  visual(button: VisualButton): void {
    const pos = plyPosition(this.s);
    if (!pos) return;
    if (this.s.variation?.label === button.label) {
      this.setVariation(null);
      return;
    }
    const start = button.from_before ? pos.fen_before : pos.fen_after;
    const v = this.buildVariation('visual', start, button.line, button.label, [t(`${button.label}.`)], button.arrows);
    this.setVariation(v);
  }

  /* -------------------------------------------------------------------- retry */

  startRetry(): void {
    if (!canRetry(this.s)) {
      this.toast('Retry is available for inaccuracies, mistakes, misses and blunders');
      return;
    }
    this.clearVariationTimer();
    this.store.set({
      variation: null,
      explore: null,
      promotion: null,
      retry: {
        ply: this.s.ply,
        status: 'try',
        attempts: 0,
        hintShown: false,
        lastWrong: null,
        solvedWith: null,
      },
    });
  }

  /** The user played `uci` (full UCI incl. promotion piece) in the retry drill. */
  retryMove(uci: string): void {
    const r = this.s.retry;
    const p = r ? plyAnalysis(this.s, r.ply) : null;
    const pos = r ? plyPosition(this.s, r.ply) : null;
    if (!r || !p || !pos) return;
    const verdict = evaluateRetry(uci, p.best_uci, pos.lines);
    if (verdict === 'wrong') {
      this.store.set({
        promotion: null,
        retry: { ...r, status: 'wrong', attempts: r.attempts + 1, lastWrong: uci },
      });
      return;
    }
    this.store.set({
      promotion: null,
      retry: { ...r, status: 'solved', solvedWith: uci },
      retried: this.s.retried.includes(r.ply) ? this.s.retried : [...this.s.retried, r.ply],
    });
  }

  retryHint(): void {
    const r = this.s.retry;
    if (r) this.store.set({ retry: { ...r, hintShown: true } });
  }

  retryReveal(): void {
    const r = this.s.retry;
    if (r) this.store.set({ retry: { ...r, status: 'revealed', hintShown: true } });
  }

  endRetry(): void {
    this.store.set({ retry: null, promotion: null });
  }

  /* ------------------------------------------------------------------ explore */

  startExplore(): void {
    this.clearVariationTimer();
    this.stopAutoplay();
    const fen = this.s.retry && this.s.retry.status !== 'solved'
      ? (plyPosition(this.s, this.s.retry.ply)?.fen_before ?? fenAtPly(this.s, this.s.ply))
      : fenAtPly(this.s, this.s.ply);
    const p = plyAnalysis(this.s);
    const last: [string, string] | null = p ? [p.uci.slice(0, 2), p.uci.slice(2, 4)] : null;
    this.store.set({
      variation: null,
      retry: null,
      promotion: null,
      explore: { fen, lastMove: last, history: [{ fen, lastMove: last }], from: this.s.ply },
    });
  }

  exploreMove(uci: string): void {
    const ex = this.s.explore;
    if (!ex) return;
    const r = playUci(ex.fen, uci);
    if (!r) return;
    const lastMove: [string, string] = [uci.slice(0, 2), uci.slice(2, 4)];
    const fen = r.chess.fen();
    this.store.set({
      promotion: null,
      explore: { ...ex, fen, lastMove, history: [...ex.history, { fen, lastMove }] },
    });
  }

  exploreUndo(): void {
    const ex = this.s.explore;
    if (!ex || ex.history.length <= 1) return;
    const history = ex.history.slice(0, -1);
    const top = history[history.length - 1]!;
    this.store.set({ explore: { ...ex, history, fen: top.fen, lastMove: top.lastMove } });
  }

  exitExplore(): void {
    this.store.set({ explore: null, promotion: null });
  }

  /* ---------------------------------------------------------------- promotion */

  requestPromotion(from: string, to: string, color: 'w' | 'b', context: 'retry' | 'explore'): void {
    this.store.set({ promotion: { from, to, color, context } });
  }

  choosePromotion(piece: 'q' | 'r' | 'b' | 'n'): void {
    const pr = this.s.promotion;
    if (!pr) return;
    const uci = `${pr.from}${pr.to}${piece}`;
    if (pr.context === 'retry') this.retryMove(uci);
    else this.exploreMove(uci);
  }

  cancelPromotion(): void {
    this.store.set({ promotion: null });
  }

  /* ----------------------------------------------------------------- settings */

  async updateSettings(patch: Partial<ReviewSettings>): Promise<void> {
    const settings = { ...this.s.settings, ...patch };
    this.store.set({ settings });
    if (!settings.voice) this.voice.cancel();
    await this.source.setSettings(settings);
  }

  async setClassLabel(cls: keyof ReviewSettings['class_labels'], label: string): Promise<void> {
    const labels = { ...this.s.settings.class_labels };
    if (label.trim()) labels[cls] = label;
    else delete labels[cls];
    await this.updateSettings({ class_labels: labels });
  }

  openSettings(open: boolean): void {
    this.store.set({ settingsOpen: open, gamePickerOpen: false });
  }

  toggleGamePicker(): void {
    this.store.set({ gamePickerOpen: !this.s.gamePickerOpen });
  }

  toggleExpanded(key: string): void {
    this.store.set({ expanded: { ...this.s.expanded, [key]: !this.s.expanded[key] } });
  }

  /* -------------------------------------------------------------------- voice */

  speakCard(): void {
    if (!this.s.settings.voice || this.s.screen !== 'review') return;
    const note = plyNote(this.s);
    if (!note) return;
    this.voice.speakNote(note, this.s.settings);
  }

  toast(msg: string): void {
    if (this.toastTimer != null) window.clearTimeout(this.toastTimer);
    this.store.set({ toast: msg });
    this.toastTimer = window.setTimeout(() => this.store.set({ toast: null }), 2600);
  }

  /* ----------------------------------------------------------------- keyboard */

  handleKey(a: KeyAction): void {
    const s = this.s;
    if (a === 'escape') {
      if (s.promotion) this.cancelPromotion();
      else if (s.settingsOpen) this.openSettings(false);
      else if (s.gamePickerOpen) this.toggleGamePicker();
      else if (s.explore) this.exitExplore();
      else if (s.retry) this.endRetry();
      else if (s.variation) this.setVariation(null);
      else if (s.autoplay) this.stopAutoplay();
      return;
    }
    if (s.settingsOpen || s.promotion) return;
    if (s.screen === 'summary') {
      if (a === 'flip') this.flip();
      else if (a === 'next' || a === 'nextKey') this.startReview();
      return;
    }
    switch (a) {
      case 'prev':
        return this.prev();
      case 'next':
        return this.next();
      case 'prevKey':
        return this.prevKey();
      case 'nextKey':
        return this.nextKey();
      case 'first':
        return this.first();
      case 'last':
        return this.last();
      case 'flip':
        return this.flip();
      case 'best':
        return this.best();
      case 'retry':
        return this.startRetry();
      case 'toggleShow':
        return this.toggleShow();
      case 'explore':
        return s.explore ? this.exitExplore() : this.startExplore();
    }
  }
}

export { retryEligible };
