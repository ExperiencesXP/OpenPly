import { writeDeeperPinned } from '../data/coachPrefs';
import type { AppSource } from '../data/appTypes';
import { readDecisionEntries, removeDecisionEntry, writeDecisionEntry } from '../data/decisionJournal';
import type { PositionEvaluation } from '../data/types';
import {
  compareDecisionWithCoach,
  createDraftForPly,
  parseCandidateMove,
  type ConfidenceLevel,
  type DecisionDraft,
  type EvalAssessment,
} from '../logic/decisionJournal';
import { clampPly } from '../logic/nav';
import { t as tr } from '../i18n';
import { localizeError } from '../i18n/errors';
import { nextPositionSearchLimit, POSITION_SEARCH_STEP } from '../ui/positionMatches';
import { activeFen, displayedScore, effectivePlyAnalysis, totalPlies } from './selectors';
import type { AppState, Store } from './store';

export interface ReviewPanelsActionsHost {
  readonly store: Store;
  readonly source: AppSource;
  stopAll(): void;
  clearTransient(): Partial<AppState>;
  goto(ply: number): void;
  noteExaminedExplanation(ply?: number): void;
  branchEval(fen: string): PositionEvaluation | null;
  toast(msg: string): void;
}

/** Decision journal, tablebase lookup, find-in-games search, deeper/grade explain, pinned board, and PGN export. */
export class ReviewPanelsActions {
  private tablebaseToken = 0;
  private positionLookupToken = 0;
  private positionLookupLimit: number = POSITION_SEARCH_STEP[0];
  private positionPollTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly host: ReviewPanelsActionsHost) {}

  private get store(): Store {
    return this.host.store;
  }

  private get source(): AppSource {
    return this.host.source;
  }

  private get s(): AppState {
    return this.host.store.state;
  }

  resetPositionLookup(): void {
    this.clearPositionPoll();
    this.positionLookupToken++;
    this.positionLookupLimit = POSITION_SEARCH_STEP[0];
  }

  /* --------------------------------------------------- tablebase & find games */

  syncActivePanels(): void {
    if (!this.s.bundle || this.s.screen !== 'review') return;
    const fen = activeFen(this.s);
    if (this.s.tablebase.open && !this.s.tablebase.loading && this.s.tablebase.fen !== fen) {
      void this.loadTablebaseForActiveFen();
    }
    if (this.s.positionMatches.open && !this.s.positionMatches.loading && this.s.positionMatches.fen !== fen) {
      void this.loadPositionMatchesForActiveFen();
    }
    const j = this.s.decisionJournal;
    if (j?.open) {
      const targetPly = this.s.ply >= 1 ? this.s.ply : 1;
      const currentPly = j.activeEntry?.ply ?? j.draft?.ply ?? null;
      if (currentPly !== targetPly) {
        const existing = j.entries.find((e) => e.gameId === this.s.gameId && e.ply === targetPly) ?? null;
        this.store.set({
          decisionJournal: {
            ...j,
            blind: existing ? false : true,
            activeEntry: existing,
            draft: existing ? null : createDraftForPly(this.s.bundle, targetPly),
            error: null,
          },
        });
      }
    }
  }

  /* ---------------------------------------------- decision journal & calibration */

  toggleDecisionJournal(tab?: 'entry' | 'calibration' | 'history'): void {
    const bundle = this.s.bundle;
    if (!bundle) return;
    const cur = this.s.decisionJournal;
    if (cur?.open && (!tab || cur.tab === tab)) {
      this.closeDecisionJournal();
      return;
    }
    this.host.stopAll();
    const targetPly = this.s.ply >= 1 ? this.s.ply : 1;
    const entries = readDecisionEntries();
    const existing = entries.find((e) => e.gameId === bundle.game.id && e.ply === targetPly) ?? null;
    this.store.set({
      ...this.host.clearTransient(),
      screen: 'review',
      ply: targetPly,
      decisionJournal: {
        open: true,
        tab: tab ?? 'entry',
        blind: existing ? false : true,
        draft: existing ? null : createDraftForPly(bundle, targetPly),
        activeEntry: existing,
        entries,
        error: null,
      },
    });
  }

  closeDecisionJournal(): void {
    if (this.s.decisionJournal) this.store.set({ decisionJournal: null, promotion: null });
  }

  setDecisionJournalTab(tab: 'entry' | 'calibration' | 'history'): void {
    const j = this.s.decisionJournal;
    if (!j) return;
    this.store.set({
      decisionJournal: { ...j, tab, entries: readDecisionEntries(), error: null },
    });
  }

  startNewDecisionAssessment(): void {
    const bundle = this.s.bundle;
    const j = this.s.decisionJournal;
    if (!bundle || !j) return;
    const targetPly = this.s.ply >= 1 ? this.s.ply : 1;
    this.store.set({
      decisionJournal: {
        ...j,
        tab: 'entry',
        blind: true,
        activeEntry: null,
        draft: createDraftForPly(bundle, targetPly),
        error: null,
      },
    });
  }

  updateDecisionDraft(patch: Partial<Pick<DecisionDraft, 'userEval' | 'confidence' | 'reasoning' | 'tags'>>): void {
    const j = this.s.decisionJournal;
    if (!j?.draft) return;
    this.store.set({
      decisionJournal: {
        ...j,
        draft: { ...j.draft, ...patch },
        error: null,
      },
    });
  }

  setDecisionEval(userEval: EvalAssessment): void {
    this.updateDecisionDraft({ userEval });
  }

  setDecisionConfidence(confidence: ConfidenceLevel): void {
    this.updateDecisionDraft({ confidence });
  }

  toggleDecisionTag(tag: string): void {
    const j = this.s.decisionJournal;
    if (!j?.draft) return;
    const has = j.draft.tags.includes(tag);
    const tags = has ? j.draft.tags.filter((t) => t !== tag) : [...j.draft.tags, tag];
    this.updateDecisionDraft({ tags });
  }

  journalPickMove(uci: string): void {
    const j = this.s.decisionJournal;
    if (!j?.draft) return;
    const parsed = parseCandidateMove(j.draft.fen, uci);
    if (!parsed) return;
    this.store.set({
      promotion: null,
      decisionJournal: {
        ...j,
        draft: { ...j.draft, candidateUci: parsed.uci, candidateSan: parsed.san },
        error: null,
      },
    });
  }

  journalPickMoveInput(input: string): boolean {
    const j = this.s.decisionJournal;
    if (!j?.draft) return false;
    const trimmed = input.trim();
    if (!trimmed) {
      this.store.set({
        decisionJournal: { ...j, draft: { ...j.draft, candidateUci: '', candidateSan: '' }, error: null },
      });
      return true;
    }
    const parsed = parseCandidateMove(j.draft.fen, trimmed);
    if (!parsed) {
      this.store.set({
        decisionJournal: { ...j, error: tr('reviewAction.illegalCandidateMove', { move: trimmed }) },
      });
      return false;
    }
    this.store.set({
      decisionJournal: {
        ...j,
        draft: { ...j.draft, candidateUci: parsed.uci, candidateSan: parsed.san },
        error: null,
      },
    });
    return true;
  }

  submitDecisionJournal(): void {
    const bundle = this.s.bundle;
    const j = this.s.decisionJournal;
    if (!bundle || !j?.draft) return;
    if (!j.draft.candidateUci) {
      this.store.set({
        decisionJournal: {
          ...j,
          error: tr('reviewAction.journalPickCandidate'),
        },
      });
      return;
    }
    const revealed = compareDecisionWithCoach(j.draft, bundle);
    const entries = writeDecisionEntry(revealed);
    this.store.set({
      decisionJournal: {
        ...j,
        tab: 'entry',
        blind: false,
        draft: null,
        activeEntry: revealed,
        entries,
        error: null,
      },
    });
    this.host.toast(
      revealed.matchedBest
        ? tr('reviewAction.journalMatchedBest', { san: revealed.candidateSan })
        : revealed.missedDefense
          ? tr('reviewAction.journalMissedDefense', { san: revealed.engineBestSan ?? tr('reviewAction.journalMissedDefenseFallback') })
          : tr('reviewAction.journalSaved'),
    );
  }

  deleteDecisionJournalEntry(id: string): void {
    const j = this.s.decisionJournal;
    const entries = removeDecisionEntry(id);
    if (!j) return;
    const clearedActive = j.activeEntry?.id === id;
    this.store.set({
      decisionJournal: {
        ...j,
        entries,
        activeEntry: clearedActive ? null : j.activeEntry,
        draft: clearedActive && this.s.bundle ? createDraftForPly(this.s.bundle, this.s.ply >= 1 ? this.s.ply : 1) : j.draft,
        blind: clearedActive ? true : j.blind,
      },
    });
  }

  toggleTablebase(): void {
    const open = !this.s.tablebase.open;
    this.store.set({ tablebase: { ...this.s.tablebase, open } });
    if (open) void this.loadTablebaseForActiveFen();
  }

  async loadTablebaseForActiveFen(): Promise<void> {
    if (!this.s.bundle) return;
    const fen = activeFen(this.s);
    const lookup = this.source.reviewTablebase;
    if (!lookup) {
      this.store.set({
        tablebase: { open: true, loading: false, fen, report: null, error: tr('reviewAction.tablebaseUnavailable') },
      });
      return;
    }
    const token = ++this.tablebaseToken;
    this.store.set({ tablebase: { ...this.s.tablebase, open: true, loading: true, fen, error: null } });
    try {
      const report = await lookup.call(this.source, fen, this.s.bundle.game.id);
      if (token !== this.tablebaseToken) return;
      this.store.set({ tablebase: { open: true, loading: false, fen, report, error: null } });
    } catch (e) {
      if (token !== this.tablebaseToken) return;
      this.store.set({ tablebase: { open: true, loading: false, fen, report: null, error: localizeError(e) } });
    }
  }

  async setTablebaseNetwork(enabled: boolean): Promise<void> {
    try {
      await this.source.practiceSetTablebase(enabled);
      await this.loadTablebaseForActiveFen();
    } catch (e) {
      this.host.toast(tr('reviewAction.couldNotUpdateTablebase', { error: localizeError(e) }));
    }
  }

  private clearPositionPoll(): void {
    if (this.positionPollTimer != null) {
      clearTimeout(this.positionPollTimer);
      this.positionPollTimer = null;
    }
  }

  toggleFindInGames(): void {
    const open = !this.s.positionMatches.open;
    this.clearPositionPoll();
    if (!open) {
      this.positionLookupToken++;
      this.positionLookupLimit = POSITION_SEARCH_STEP[0];
    }
    this.store.set({ positionMatches: { ...this.s.positionMatches, open } });
    if (open) {
      this.positionLookupLimit = POSITION_SEARCH_STEP[0];
      void this.loadPositionMatchesForActiveFen(true);
    }
  }

  morePositionMatches(): void {
    if (!this.s.positionMatches.open) return;
    this.positionLookupLimit = nextPositionSearchLimit(this.positionLookupLimit);
    void this.loadPositionMatchesForActiveFen(false);
  }

  async loadPositionMatchesForActiveFen(resetLimit = true): Promise<void> {
    if (!this.s.bundle) return;
    this.clearPositionPoll();
    const fen = activeFen(this.s);
    if (resetLimit && fen !== this.s.positionMatches.fen) {
      this.positionLookupLimit = POSITION_SEARCH_STEP[0];
    }
    const lookup = this.source.reviewFindPosition;
    if (!lookup) {
      this.store.set({
        positionMatches: { open: true, loading: false, fen, result: null, error: tr('reviewAction.positionLookupUnavailable') },
      });
      return;
    }
    const token = ++this.positionLookupToken;
    const prevResult = fen === this.s.positionMatches.fen ? this.s.positionMatches.result : null;
    this.store.set({
      positionMatches: { open: true, loading: true, fen, result: prevResult, error: null },
    });
    try {
      const result = await lookup.call(this.source, fen, this.s.gameId, this.positionLookupLimit);
      if (token !== this.positionLookupToken || !this.s.positionMatches.open) return;
      this.store.set({ positionMatches: { open: true, loading: false, fen, result, error: null } });
      if (result.index_complete === false && this.s.screen === 'review') {
        this.positionPollTimer = setTimeout(() => {
          if (this.s.positionMatches.open && this.s.screen === 'review' && token === this.positionLookupToken) {
            void this.loadPositionMatchesForActiveFen(false);
          }
        }, 1500);
      }
    } catch (e) {
      if (token !== this.positionLookupToken || !this.s.positionMatches.open) return;
      this.store.set({ positionMatches: { open: true, loading: false, fen, result: null, error: localizeError(e) } });
    }
  }

  /* --------------------------------------------------- grade explain & pin/pgn */

  /** Open or close the coach's "More" section. Closing it also releases a pin. */
  toggleDeeper(): void {
    const open = !this.s.deeperOpen;
    if (!open && this.s.deeperPinned) writeDeeperPinned(false);
    this.store.set({ deeperOpen: open, deeperPinned: open && this.s.deeperPinned });
    if (open) this.host.noteExaminedExplanation();
  }

  /** Pin the "More" section open between moves (pinning opens it), or release the pin. */
  toggleDeeperPin(): void {
    const pinned = !this.s.deeperPinned;
    writeDeeperPinned(pinned);
    this.store.set({ deeperPinned: pinned, deeperOpen: pinned || this.s.deeperOpen });
    if (pinned) this.host.noteExaminedExplanation();
  }

  toggleGradeExplain(): void {
    const open = !this.s.gradeExplainOpen;
    this.store.set({ gradeExplainOpen: open });
    if (open) this.host.noteExaminedExplanation();
  }

  pinCurrentBoard(): void {
    if (!this.s.bundle) return;
    const fen = activeFen(this.s);
    const isBranch = Boolean(this.s.explore || this.s.compare || this.s.threat || this.s.whyNot || this.s.playout || this.s.variation);
    let label = this.s.ply === 0 ? tr('reviewAction.startPosition') : tr('reviewAction.plyLabel', { ply: this.s.ply, san: this.s.bundle.game.moves[this.s.ply - 1]?.san ?? '' });
    let lastMove: [string, string] | null = null;
    if (this.s.explore) {
      label = tr('reviewAction.branchFromPly', { ply: this.s.explore.from });
      lastMove = this.s.explore.lastMove;
    } else if (this.s.compare) {
      const cand = this.s.compare.candidates.find((c) => c.id === this.s.compare?.activeId);
      label = cand ? tr('reviewAction.candidateLabelPly', { label: cand.label, ply: this.s.compare.ply }) : label;
      const uci = cand && cand.idx > 0 ? cand.ucis[cand.idx - 1] : undefined;
      lastMove = uci && uci.length >= 4 ? [uci.slice(0, 2), uci.slice(2, 4)] : null;
    } else {
      const p = effectivePlyAnalysis(this.s);
      lastMove = p?.uci && p.uci.length >= 4 ? [p.uci.slice(0, 2), p.uci.slice(2, 4)] : null;
    }
    this.store.set({
      pinnedBoard: {
        fen,
        ply: this.s.ply,
        label,
        lastMove,
        score: displayedScore(this.s),
        fromBranch: isBranch,
      },
    });
  }

  unpinBoard(): void {
    if (this.s.pinnedBoard) this.store.set({ pinnedBoard: null });
  }

  jumpToPinnedBoard(): void {
    const pinned = this.s.pinnedBoard;
    if (!pinned || !this.s.bundle) return;
    if (!pinned.fromBranch) {
      this.host.goto(pinned.ply);
      return;
    }
    this.host.stopAll();
    const cached = this.host.branchEval(pinned.fen);
    this.store.set({
      ...this.host.clearTransient(),
      screen: 'review',
      ply: clampPly(pinned.ply, totalPlies(this.s)),
      explore: {
        fen: pinned.fen,
        lastMove: pinned.lastMove,
        history: [{ fen: pinned.fen, lastMove: pinned.lastMove, evaluation: cached, feedback: null }],
        from: pinned.ply,
        evaluation: cached,
        feedback: null,
      },
    });
  }

  openExportPgn(open: boolean): void {
    this.store.set({ exportOpen: open });
  }
}
