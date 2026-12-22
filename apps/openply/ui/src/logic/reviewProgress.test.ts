import { afterEach, describe, expect, it } from 'vitest';
import { FixtureSource } from '../data/fixtureSource';
import { PreviewSource } from '../data/previewSource';
import {
  clearReviewProgress,
  connectReviewProgress,
  flushReviewProgress,
  readReviewProgress,
  resetReviewProgressStore,
  writeReviewProgress,
} from '../data/reviewProgress';
import { Controller } from '../state/actions';
import { LiveModel } from '../state/live';
import { Store, initialState } from '../state/store';
import {
  firstUnexaminedKeyMoment,
  keyMomentPliesFor,
  markReviewComplete,
  recordExaminedExplanation,
  recordExaminedPosition,
  recordExaminedVariation,
  resumePlyForReview,
  reviewProgressSummary,
  type ReviewProgress,
} from './reviewProgress';
import { DEFAULT_FILTERS, activeFilterCount, filterChips, queryFromFilters } from './library';

afterEach(() => {
  resetReviewProgressStore();
});

describe('resumable review sessions', () => {
  it('tracks examined key moments, variations, and coach explanations and transitions unreviewed -> in_review -> reviewed', async () => {
    const source = new PreviewSource();
    const bundle = await source.getBundle('game-1');
    const keyPlies = keyMomentPliesFor(bundle.analysis);
    expect(keyPlies.length).toBeGreaterThanOrEqual(2);

    // Initially unreviewed even though the game is fully engine-analysed.
    const initial = reviewProgressSummary(bundle.analysis, null);
    expect(initial.status).toBe('unreviewed');
    expect(initial.examinedKeyMoments).toBe(0);
    expect(initial.nextUnexaminedPly).toBe(keyPlies[0]);

    // Examining the first key moment moves status to in_review and advances resume ply to the second.
    let progress = recordExaminedPosition(null, 'game-1', bundle.analysis, keyPlies[0]!, {
      explanationVisible: true,
      now: 100,
    });
    expect(progress).not.toBeNull();
    expect(progress!.status).toBe('in_review');
    expect(progress!.examinedPlies).toEqual([keyPlies[0]]);
    expect(progress!.examinedExplanations).toEqual([keyPlies[0]]);
    expect(firstUnexaminedKeyMoment(bundle.analysis, progress)).toBe(keyPlies[1]);
    expect(resumePlyForReview(bundle.analysis, progress)).toBe(keyPlies[1]);

    // Recording a variation and an explicit coach explanation persists alongside examined plies.
    progress = recordExaminedVariation(progress, 'game-1', bundle.analysis, keyPlies[0]!, 'best', 200);
    expect(progress!.examinedVariations).toEqual([`${keyPlies[0]}:best`]);
    progress = recordExaminedExplanation(progress, 'game-1', bundle.analysis, keyPlies[0]!, 250) ?? progress;

    // Examining every remaining key moment marks the game as reviewed.
    for (const ply of keyPlies.slice(1)) {
      progress = recordExaminedPosition(progress, 'game-1', bundle.analysis, ply, {
        explanationVisible: true,
        now: 300,
      }) ?? progress;
    }
    expect(progress!.status).toBe('reviewed');
    expect(firstUnexaminedKeyMoment(bundle.analysis, progress)).toBeNull();

    // Mark reviewed helper works directly from unreviewed as well.
    const marked = markReviewComplete(null, 'game-1', bundle.analysis, 400);
    expect(marked.status).toBe('reviewed');
    expect(marked.examinedPlies).toEqual(keyPlies);
  });

  it('persists through Controller and resumes at the first unexamined critical moment on reopen', async () => {
    const source = new PreviewSource();
    await connectReviewProgress({
      get: (id) => source.getReviewProgress(id),
      list: () => source.listReviewProgress(),
      save: (p: ReviewProgress) => source.saveReviewProgress(p),
      reset: (id) => source.resetReviewProgress(id),
    });

    const store = new Store(initialState(1280, 800));
    const live = new LiveModel(source);
    const ctl = new Controller(store, source, live);

    await ctl.loadGame('game-1');
    const bundle = store.state.bundle!;
    const keyPlies = keyMomentPliesFor(bundle.analysis);
    expect(keyPlies.length).toBeGreaterThanOrEqual(2);
    // Unreviewed game opens on summary as before.
    expect(store.state.screen).toBe('summary');

    // Step to the first key moment and inspect variations and deeper explanation.
    ctl.startReview(null, keyPlies[0]!);
    ctl.openCompare();
    ctl.closeCompare();
    ctl.startExplore();
    ctl.exitExplore();
    ctl.toggleDeeper();
    await flushReviewProgress();

    const saved = await source.getReviewProgress('game-1');
    expect(saved).not.toBeNull();
    expect(saved!.status).toBe('in_review');
    expect(saved!.examinedPlies).toContain(keyPlies[0]);
    expect(saved!.examinedVariations).toContain(`${keyPlies[0]}:compare`);
    expect(saved!.examinedVariations).toContain(`${keyPlies[0]}:explore`);
    expect(saved!.examinedExplanations).toContain(keyPlies[0]);

    // Library reflects In review state and filters on review_status, distinct from engine analysis.
    const inReviewRows = await source.listLibrary({ review_status: 'in_review' });
    expect(inReviewRows.some((r) => r.id === 'game-1' && r.review_status === 'in_review')).toBe(true);

    // Reopening the game resumes directly at the first unexamined critical moment!
    ctl.closeGame();
    await ctl.loadGame('game-1');
    expect(store.state.screen).toBe('review');
    expect(store.state.ply).toBe(keyPlies[1]);

    // Resetting clears the persisted session.
    ctl.resetReviewProgress();
    await flushReviewProgress();
    expect(readReviewProgress('game-1')).toBeNull();
    expect(await source.getReviewProgress('game-1')).toBeNull();

    // Direct store write/clear round-trip.
    writeReviewProgress(saved!);
    await flushReviewProgress();
    expect(readReviewProgress('game-1')?.status).toBe('in_review');
    clearReviewProgress('game-1');
    await flushReviewProgress();
    expect(readReviewProgress('game-1')).toBeNull();
  });

  it('wires reviewStatus filter into Library queries, counts, and chips', () => {
    const f = { ...DEFAULT_FILTERS, reviewStatus: 'in_review' as const };
    expect(queryFromFilters(f, 0).review_status).toBe('in_review');
    expect(activeFilterCount(f)).toBe(1);
    expect(filterChips(f)).toEqual([{ label: 'In review', clear: 'reviewStatus' }]);
  });
});

describe('a review finished before a deeper pass', () => {
  it('reopens a finished review when a later pass finds another key moment', async () => {
    const b = await new FixtureSource().getBundle('game-1');
    const done = markReviewComplete(null, 'game-1', b.analysis, 1);
    expect(reviewProgressSummary(b.analysis, done).status).toBe('reviewed');
    b.analysis.plies[29]!.class = 'mistake';
    expect(reviewProgressSummary(b.analysis, done)).toMatchObject({ status: 'in_review', nextUnexaminedPly: 30 });
    const again = recordExaminedPosition(done, 'game-1', b.analysis, 30, { now: 2 });
    expect(reviewProgressSummary(b.analysis, again).status).toBe('reviewed');
    // A moment that disappears does not reopen it.
    b.analysis.plies[29]!.class = 'good';
    b.analysis.plies[7]!.class = 'good';
    expect(reviewProgressSummary(b.analysis, done).status).toBe('reviewed');
  });
});
