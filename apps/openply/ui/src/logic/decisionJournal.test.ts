import { afterEach, describe, expect, it } from 'vitest';
import { PreviewSource } from '../data/previewSource';
import {
  connectDecisionJournal,
  flushDecisionJournal,
  readDecisionEntries,
  resetDecisionJournalStore,
} from '../data/decisionJournal';
import { Controller } from '../state/actions';
import { LiveModel } from '../state/live';
import { displayedScore, isJournalBlind, isSpoilerHidden } from '../state/selectors';
import { Store, initialState } from '../state/store';
import { renderDecisionJournalPanel } from '../ui/reviewPanels';
import { renderCoach } from '../ui/coach';
import {
  classifyEvalScore,
  compareDecisionWithCoach,
  computeCalibrationReport,
  createDraftForPly,
  parseCandidateMove,
  type DecisionEntry,
} from './decisionJournal';

afterEach(() => {
  resetDecisionJournalStore();
});

describe('decision journal and calibration', () => {
  it('classifies engine scores and parses SAN/UCI candidate moves accurately', () => {
    expect(classifyEvalScore({ kind: 'cp', value: 250 }).label).toBe('winning');
    expect(classifyEvalScore({ kind: 'cp', value: 110 }).label).toBe('better');
    expect(classifyEvalScore({ kind: 'cp', value: 15 }).label).toBe('equal');
    expect(classifyEvalScore({ kind: 'cp', value: -120 }).label).toBe('worse');
    expect(classifyEvalScore({ kind: 'cp', value: -350 }).label).toBe('losing');
    expect(classifyEvalScore({ kind: 'mate', value: 3 }).label).toBe('winning');
    expect(classifyEvalScore({ kind: 'mate', value: -2 }).label).toBe('losing');

    const startFen = 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
    expect(parseCandidateMove(startFen, 'Nf3')).toEqual({ uci: 'g1f3', san: 'Nf3' });
    expect(parseCandidateMove(startFen, 'e2e4')).toEqual({ uci: 'e2e4', san: 'e4' });
    expect(parseCandidateMove(startFen, 'invalid')).toBeNull();
  });

  it('hides engine before reveal, persists assessment on reveal, and compares with coach through Controller', async () => {
    const source = new PreviewSource();
    await connectDecisionJournal({
      list: (gameId) => source.listDecisionJournal(gameId),
      save: (entry: DecisionEntry) => source.saveDecisionEntry(entry),
      remove: (id) => source.deleteDecisionEntry(id),
    });

    const store = new Store(initialState(1280, 800));
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);

    await ctl.loadGame('game-1');
    const bundle = store.state.bundle!;
    const targetPly = bundle.analysis.plies.find((p) => p.class === 'blunder' || p.class === 'mistake')?.ply ?? 1;
    ctl.startReview(null, targetPly);

    // Opening Decision Journal enters blind pre-reveal mode, hiding engine score & coach answer.
    ctl.toggleDecisionJournal();
    expect(store.state.decisionJournal?.open).toBe(true);
    expect(isJournalBlind(store.state)).toBe(true);
    expect(isSpoilerHidden(store.state)).toBe(true);
    expect(displayedScore(store.state)).toBeNull();
    expect(renderCoach(store.state).html).toContain('Engine hidden');
    expect(renderDecisionJournalPanel(store.state)).toContain('Save &amp; reveal engine');

    // Record evaluation, candidate move, confidence, tags, and reasoning before revealing.
    const draft = store.state.decisionJournal!.draft!;
    const bestUci = bundle.analysis.plies[targetPly - 1]?.best_uci ?? bundle.positions[targetPly - 1]!.lines[0]!.uci;
    ctl.setDecisionEval('better');
    ctl.journalPickMove(bestUci);
    ctl.setDecisionConfidence(4);
    ctl.toggleDecisionTag('defense');
    ctl.updateDecisionDraft({ reasoning: 'Defend the threat before counterattacking.' });

    // Submit reveals the engine, persists the learning record, and renders side-by-side comparison.
    ctl.submitDecisionJournal();
    await flushDecisionJournal();

    expect(isJournalBlind(store.state)).toBe(false);
    expect(isSpoilerHidden(store.state)).toBe(false);
    expect(store.state.decisionJournal?.activeEntry?.matchedBest).toBe(true);
    expect(store.state.decisionJournal?.activeEntry?.reasoning).toContain('Defend the threat');
    expect(renderDecisionJournalPanel(store.state)).toContain('Matched engine best');

    // Entry persists in both local cache and backend archive.
    expect(readDecisionEntries()).toHaveLength(1);
    expect(await source.listDecisionJournal()).toHaveLength(1);
    expect(draft.ply).toBe(targetPly);

    // Deleting removes it from the persistent record.
    ctl.deleteDecisionJournalEntry(store.state.decisionJournal!.activeEntry!.id);
    await flushDecisionJournal();
    expect(await source.listDecisionJournal()).toHaveLength(0);
  });

  it('tracks calibration over time and flags chronic overconfidence and repeatedly missing defensive resources', async () => {
    const source = new PreviewSource();
    const bundle = await source.getBundle('game-1');
    const draft = createDraftForPly(bundle, 1)!;
    draft.candidateUci = 'a2a3';
    draft.candidateSan = 'a3';
    draft.userEval = 'winning';
    draft.confidence = 5;
    draft.tags = ['defense'];
    const sample = compareDecisionWithCoach(draft, bundle, 100);
    expect(sample.revealedAt).toBe(100);

    const makeEntry = (overrides: Partial<DecisionEntry>, idx: number): DecisionEntry => ({
      ...sample,
      id: `g1:${idx}`,
      ply: idx,
      confidence: 5,
      userEval: 'winning',
      engineEvalLabel: 'worse',
      matchedBest: false,
      evalAccurate: false,
      missedDefense: true,
      createdAt: 1000 + idx,
      updatedAt: 1000 + idx,
      ...overrides,
    });

    const entries: DecisionEntry[] = [
      makeEntry({}, 10),
      makeEntry({}, 14),
      makeEntry({ confidence: 4, userEval: 'better', engineEvalLabel: 'losing' }, 18),
      makeEntry({ confidence: 4, userEval: 'equal', engineEvalLabel: 'equal', matchedBest: true, evalAccurate: true, missedDefense: false }, 22),
    ];

    const report = computeCalibrationReport(entries);
    expect(report.revealedEntries).toBe(4);
    expect(report.moveHitRate).toBeCloseTo(0.25, 2);
    expect(report.evalAccuracyRate).toBeCloseTo(0.25, 2);
    expect(report.calibrationGap!).toBeGreaterThan(0.5);
    expect(report.overconfidenceCount).toBe(3);
    expect(report.missedDefenseCount).toBe(3);
    expect(report.optimismBiasCount).toBe(3);

    const ids = report.patterns.map((p) => p.id);
    expect(ids).toContain('overconfidence');
    expect(ids).toContain('missed-defense');
    expect(ids).toContain('optimism-bias');
  });
});
