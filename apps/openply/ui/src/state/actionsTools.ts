import type { AppSource } from '../data/appTypes';
import { playUci } from '../data/chessutil';
import { buildCompareState, jumpCandidate, selectCandidate, stepCandidate } from '../logic/compare';
import { applyThreatTab, defaultThreatTab, fallbackThreatReport, jumpThreatState, stepThreatState, type ThreatTab } from '../logic/threat';
import { hasEngineAnalysis } from '../logic/unanalysed';
import {
  applyExplanation,
  chooseCandidate,
  failWhyNot,
  fallbackCandidateExplanation,
  jumpWhyNotState,
  resetWhyNot,
  showRefutation,
  startWhyNot,
  stepWhyNotState,
} from '../logic/whyNot';
import {
  chatHistory,
  applyCoachProgress,
  coachAiConfigured,
  failCoachTurn,
  pushAssistantTurn,
  pushUserTurn,
  resetCoachChatMessages,
  tellBuiltIn,
  type BuiltInReply,
  type CoachAbout,
} from '../logic/coachChat';
import { t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import { spansToPlain } from '../ui/format';
import { coachMayAnswer, coachTarget, currentTalk, plyFrom, reviewCoachView } from './coachContext';
import { effectivePlyAnalysis, effectivePlyPosition } from './selectors';
import type { AppState, Store } from './store';

export interface ReviewToolsActionsHost {
  readonly store: Store;
  readonly source: AppSource;
  stopAll(): void;
  clearTransient(): Partial<AppState>;
  noteExaminedVariation(ply: number, variationId: string): void;
  replayUcisInExplore(fromPly: number, rootFen: string, ucis: readonly string[]): void;
  backToSummary(): void;
  goto(ply: number): void;
  toast(msg: string): void;
}

/** Review analysis tools: Compare candidates, Opponent threat, "Ask why not…", and "Ask Coach". */
export class ReviewToolsActions {
  private threatToken = 0;
  private whyNotToken = 0;
  private coachChatToken = 0;

  constructor(private readonly host: ReviewToolsActionsHost) {}

  private get store(): Store {
    return this.host.store;
  }

  private get source(): AppSource {
    return this.host.source;
  }

  private get s(): AppState {
    return this.host.store.state;
  }

  cancelTransient(): void {
    this.threatToken++;
    this.whyNotToken++;
  }

  bumpCoachChatToken(): void {
    this.coachChatToken++;
  }

  /* -------------------------------------------------------- compare candidates */

  openCompare(): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    if (this.s.compare) {
      this.closeCompare();
      return;
    }
    this.host.stopAll();
    const targetPly = this.s.ply >= 1 ? Math.min(this.s.ply, bundle.positions.length) : 1;
    const effPos = effectivePlyPosition(this.s, targetPly);
    const effAn = effectivePlyAnalysis(this.s, targetPly);
    const preview = this.s.positionPreviews[this.s.ply] ?? this.s.cloudPreview[targetPly - 1] ?? this.s.cloudPreview[this.s.ply] ?? null;
    const compareBundle = hasEngineAnalysis(bundle) || (!effPos && !effAn)
      ? bundle
      : {
          ...bundle,
          analysis: effAn
            ? { ...bundle.analysis, plies: Object.assign([], bundle.analysis.plies, { [targetPly - 1]: effAn }) }
            : bundle.analysis,
          positions: effPos
            ? Object.assign([], bundle.positions, { [targetPly - 1]: effPos })
            : bundle.positions,
        };
    const compare = buildCompareState(compareBundle, this.s.ply, preview);
    if (!compare) {
      this.host.toast(tr('reviewAction.noCandidates'));
      return;
    }
    this.store.set({ ...this.host.clearTransient(), screen: 'review', compare });
    this.host.noteExaminedVariation(this.s.ply, 'compare');
  }

  closeCompare(): void {
    if (this.s.compare) this.store.set({ compare: null });
  }

  selectCompareCandidate(id: string): void {
    if (!this.s.compare) return;
    this.store.set({ compare: selectCandidate(this.s.compare, id) });
  }

  stepCompareCandidate(id: string, delta: number): void {
    if (!this.s.compare) return;
    this.store.set({ compare: stepCandidate(this.s.compare, id, delta) });
  }

  jumpCompareCandidate(id: string, idx: number): void {
    if (!this.s.compare) return;
    this.store.set({ compare: jumpCandidate(this.s.compare, id, idx) });
  }

  exploreFromCompare(id: string): void {
    const cmp = this.s.compare;
    const cand = cmp?.candidates.find((c) => c.id === id);
    if (!cmp || !cand) return;
    const steps = Math.min(cand.idx, cand.ucis.length);
    const rootFen = cand.fens[0]!;
    this.store.set({ ...this.host.clearTransient(), screen: 'review' });
    this.host.replayUcisInExplore(cmp.ply > 0 ? cmp.ply - 1 : 0, rootFen, cand.ucis.slice(0, steps));
  }

  /* ----------------------------------------------------------- opponent threat */

  async openThreat(): Promise<void> {
    const bundle = this.s.bundle;
    if (!bundle) return;
    if (this.s.threat) {
      this.closeThreat();
      return;
    }
    const targetPly = this.s.ply >= 1 ? this.s.ply : 1;
    const pos = effectivePlyPosition(this.s, targetPly);
    const an = effectivePlyAnalysis(this.s, targetPly);
    if (!pos) {
      this.host.toast(tr('reviewAction.noMoveForThreats'));
      return;
    }
    this.host.stopAll();
    this.host.noteExaminedVariation(targetPly, 'threat');
    const token = ++this.threatToken;
    const initial = {
      ply: targetPly,
      loading: true,
      error: null,
      report: null,
      tab: 'threat' as ThreatTab,
      idx: 0,
      fens: [pos.fen_after],
      ucis: [],
      sans: [],
      arrows: [],
    };
    this.store.set({ ...this.host.clearTransient(), screen: 'review', threat: initial });
    this.threatToken = token;

    try {
      const report = this.source.reviewThreat
        ? await this.source.reviewThreat({
            gameId: bundle.game.id,
            ply: targetPly,
            fenBefore: pos.fen_before,
            fenAfter: pos.fen_after,
            playedUci: an?.uci ?? null,
          })
        : fallbackThreatReport(bundle, targetPly);
      if (token !== this.threatToken || this.store.state.threat?.ply !== targetPly) return;
      if (!report) {
        this.store.set({ threat: { ...initial, loading: false, error: tr('reviewAction.threatUnavailable') } });
        return;
      }
      const tab = defaultThreatTab(report);
      this.store.set({ threat: applyThreatTab({ ...initial, loading: false, report }, tab) });
    } catch (e) {
      if (token !== this.threatToken || this.store.state.threat?.ply !== targetPly) return;
      const fallback = fallbackThreatReport(bundle, targetPly);
      if (fallback) {
        const tab = defaultThreatTab(fallback);
        this.store.set({ threat: applyThreatTab({ ...initial, loading: false, report: fallback }, tab) });
      } else {
        this.store.set({ threat: { ...initial, loading: false, error: localizeError(e) } });
      }
    }
  }

  closeThreat(): void {
    this.threatToken++;
    if (this.s.threat) this.store.set({ threat: null });
  }

  selectThreatTab(tab: ThreatTab): void {
    if (!this.s.threat) return;
    this.store.set({ threat: applyThreatTab(this.s.threat, tab) });
  }

  stepThreat(delta: number): void {
    if (!this.s.threat) return;
    this.store.set({ threat: stepThreatState(this.s.threat, delta) });
  }

  jumpThreat(idx: number): void {
    if (!this.s.threat) return;
    this.store.set({ threat: jumpThreatState(this.s.threat, idx) });
  }

  /* ----------------------------------------------------------- "Ask why not…" */

  /** Open (or close) the "why not" picker for the current move. Never edits the game. */
  openWhyNot(): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    if (this.s.whyNot) {
      this.closeWhyNot();
      return;
    }
    const state = startWhyNot(bundle, this.s.ply);
    if (!state) {
      this.host.toast(tr('reviewAction.noMoveToAskAbout'));
      return;
    }
    this.host.stopAll();
    this.host.noteExaminedVariation(state.ply, 'whynot');
    this.store.set({ ...this.host.clearTransient(), screen: 'review', whyNot: state });
  }

  closeWhyNot(): void {
    this.whyNotToken++;
    if (this.s.whyNot) this.store.set({ whyNot: null, promotion: null });
  }

  /** A move played on the board while picking. */
  async whyNotMove(uci: string): Promise<void> {
    this.store.set({ promotion: null });
    await this.askWhyNot(uci);
  }

  /** Ask about a typed SAN or UCI move (or a board move). */
  async askWhyNot(input: string): Promise<void> {
    const current = this.s.whyNot;
    const bundle = this.s.bundle;
    if (!current || !bundle) return;
    const chosen = chooseCandidate(current, input);
    this.store.set({ whyNot: chosen });
    if (chosen.phase !== 'loading' || !chosen.candidateUci) return;
    const token = ++this.whyNotToken;
    const candidateUci = chosen.candidateUci;
    const stale = () => token !== this.whyNotToken || this.s.whyNot?.candidateUci !== candidateUci;
    try {
      const report = this.source.explainCandidateMove
        ? await this.source.explainCandidateMove({
            fen: chosen.fen,
            playedUci: chosen.playedUci,
            candidateUci,
            gameId: bundle.game.id,
            ply: chosen.ply,
          })
        : fallbackCandidateExplanation(bundle, chosen.ply, candidateUci);
      if (stale() || !this.s.whyNot) return;
      this.store.set({
        whyNot: report
          ? applyExplanation(this.s.whyNot, report)
          : failWhyNot(this.s.whyNot, tr('reviewAction.whyNotNoEngine')),
      });
    } catch (e) {
      if (stale() || !this.s.whyNot) return;
      const fallback = fallbackCandidateExplanation(bundle, chosen.ply, candidateUci);
      this.store.set({
        whyNot: fallback ? applyExplanation(this.s.whyNot, fallback) : failWhyNot(this.s.whyNot, localizeError(e)),
      });
    }
  }

  /** Ask about another move in the same position. */
  whyNotAgain(): void {
    this.whyNotToken++;
    if (this.s.whyNot) this.store.set({ whyNot: resetWhyNot(this.s.whyNot) });
  }

  stepWhyNot(delta: number): void {
    if (this.s.whyNot) this.store.set({ whyNot: stepWhyNotState(this.s.whyNot, delta) });
  }

  jumpWhyNot(idx: number): void {
    if (this.s.whyNot) this.store.set({ whyNot: jumpWhyNotState(this.s.whyNot, idx) });
  }

  showWhyNotRefutation(): void {
    if (this.s.whyNot) this.store.set({ whyNot: showRefutation(this.s.whyNot) });
  }

  /* ----------------------------------------------------------- "Ask Coach" (opt-in) */

  toggleCoachChat(open?: boolean): void {
    const chat = this.s.coachChat;
    this.store.set({ coachChat: { ...chat, open: open ?? !chat.open } });
  }

  setCoachChatDraft(draft: string): void {
    this.store.set({ coachChat: { ...this.s.coachChat, draft } });
  }

  clearCoachChat(): void {
    this.coachChatToken++;
    this.store.set({ coachChat: resetCoachChatMessages(this.s.coachChat) });
  }

  /** Put an offered question and its stored answer into the conversation. Contacts nothing. */
  tellCoach(reply: BuiltInReply): void {
    const view = reviewCoachView(this.s, false);
    if (!view.about || !view.builtIn) return;
    const { cls } = view.builtIn;
    const best = view.about.ply ? effectivePlyAnalysis(this.s, view.about.ply)?.best_uci : undefined;
    this.store.set({ coachChat: tellBuiltIn(this.s.coachChat, reply, spansToPlain(reply.answer, cls, this.s.settings), cls, view.about, best) });
  }

  /**
   * Ask the configured model about the move or position on screen, or the whole game on its
   * summary. The question, the history and which game/ply/FEN it is about go to the desktop shell,
   * which gathers the verified facts itself.
   */
  async askCoach(question: string, model: string | null = null): Promise<void> {
    const text = question.trim();
    const chat = this.s.coachChat;
    if (!text || chat.busy) return;
    if (!this.source.coachChat || !coachAiConfigured(this.s.settings)) {
      this.store.set({ coachChat: { ...chat, error: tr('reviewAction.coachAiOff') } });
      return;
    }
    if (!coachMayAnswer(this.s)) return;
    const { request, about } = coachTarget(this.s);
    const history = chatHistory(currentTalk(this.s), about);
    const token = ++this.coachChatToken;
    this.store.set({ coachChat: pushUserTurn(chat, text, about) });
    try {
      const reply = await this.source.coachChat({ ...request, history, question: text, model }, (event) => {
        if (token === this.coachChatToken) this.store.set({ coachChat: applyCoachProgress(this.s.coachChat, event) });
      });
      if (token !== this.coachChatToken) return;
      this.store.set({ coachChat: pushAssistantTurn(this.s.coachChat, reply) });
    } catch (e) {
      if (token !== this.coachChatToken) return;
      this.store.set({ coachChat: failCoachTurn(this.s.coachChat, localizeError(e)) });
    }
  }

  /** Go to what an answer was about: its move, or the game's summary. */
  goToCoachTopic(about: CoachAbout): void {
    if (about.key === 'game') this.host.backToSummary();
    else if (about.ply) this.host.goto(about.ply);
  }

  /** Play a verified chip's line on the board, from the position it was checked in. */
  playCoachLine(fen: string, ucis: string[], label: string): void {
    if (!this.s.bundle || ucis.length === 0) return;
    const fens = [fen];
    const sans: string[] = [];
    const played: string[] = [];
    let current = fen;
    for (const uci of ucis) {
      const r = playUci(current, uci);
      if (!r) break;
      current = r.chess.fen();
      fens.push(current);
      sans.push(r.move.san);
      played.push(uci);
    }
    if (played.length === 0) return;
    this.host.stopAll();
    // From the summary the board has no move yet: show the line where the game reached it.
    const ply = this.s.screen === 'summary' ? plyFrom(this.s, fen) ?? this.s.ply : this.s.ply;
    this.store.set({
      ...this.host.clearTransient(),
      screen: 'review',
      ply,
      variation: {
        kind: 'preview',
        fens,
        ucis: played,
        sans,
        idx: 1,
        label,
        note: [{ kind: 'text', text: tr('coachChat.lineNote', { line: sans.join(' ') }) }],
        arrows: [],
      },
    });
  }
}
