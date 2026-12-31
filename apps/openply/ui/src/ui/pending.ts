import { formatPercentValue, t as tr } from '../i18n';
import { formatTimeControl, passPercent, speedLabel } from '../logic/library';
import { passLabel } from '../logic/refine';
import type { PendingGame } from '../state/store';
import { escapeHtml, icons } from './icons';

/**
 * What the review shows before it has anything to review: the game is loading, queued for the
 * engine, running its fast pass, or the analysis could not start. Each state says what is going on
 * and what the user can do about it.
 */

function header(p: PendingGame): string {
  const g = p.game;
  if (!g) return '';
  const tc = [formatTimeControl(g.time_control.raw), speedLabel(g.time_control.speed)].filter(Boolean).join(' ');
  const facts = [g.opening?.name, tc, g.result !== '*' ? g.result : ''].filter(Boolean).join(' \u00b7 ');
  const rating = (n: number | null) => (n ? ` <span class="pn-rating">${n}</span>` : '');
  return `<div class="pn-game">
    <div class="pn-players"><span class="pl-colour is-white"></span><b>${escapeHtml(g.white.name)}</b>${rating(g.white.rating)}<span class="pn-vs">${tr('boardView.pending.vs')}</span><span class="pl-colour is-black"></span><b>${escapeHtml(g.black.name)}</b>${rating(g.black.rating)}</div>
    ${facts ? `<div class="pn-facts">${escapeHtml(facts)}</div>` : ''}
  </div>`;
}

const back = () => `<button class="chip-btn" data-action="openLibrary">${icons.back(14)}<span>${tr('boardView.pending.backToLibrary')}</span></button>`;

export function renderPending(p: PendingGame): string {
  const head = header(p);
  switch (p.phase) {
    case 'loading':
    case 'requesting':
      return `<div class="pn-card" role="status" aria-live="polite">${head}
        <div class="pn-spin" aria-hidden="true"></div>
        <h2>${p.phase === 'loading' ? tr('boardView.pending.openingTheGame') : tr('boardView.pending.startingTheAnalysis')}</h2>
        <p class="muted">${tr('boardView.pending.thisOnlyTakesAMoment')}</p></div>`;
    case 'queued':
      return `<div class="pn-card" role="status" aria-live="polite">${head}
        <div class="pn-bar is-indeterminate" aria-hidden="true"><i></i></div>
        <h2>${tr('boardView.pending.waitingForTheEngine')}</h2>
        <p class="muted">${tr('boardView.pending.thisGameHasNoAnalysisYet')}</p>
        <div class="pn-actions"><button class="chip-btn" data-action="cancelAnalysis">${icons.close(14)}<span>${tr('modal.cancel')}</span></button>${back()}</div></div>`;
    case 'running': {
      const pr = p.progress;
      const pct = pr ? passPercent(pr) : 0;
      const pass = pr ? passLabel(pr) : tr('boardView.analysisPending.1Of3');
      return `<div class="pn-card" role="status" aria-live="polite">${head}
        <div class="pn-bar" role="progressbar" aria-label="${tr('boardView.pending.analysisProgress')}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}"><i style="width:${pct}%"></i></div>
        <h2>${tr('boardView.pending.analysingTheGame')}</h2>
        <p class="pn-line"><span class="pn-num">${formatPercentValue(pct)}</span><span>${tr('boardView.pending.pass', { value: pass })}</span><span>${tr('boardView.pending.depth', { value: pr?.depth || '\u2026' })}</span></p>
        <p class="muted">${tr('boardView.pending.theSummaryOpensAsSoonAs')}</p>
        <div class="pn-actions"><button class="chip-btn" data-action="cancelAnalysis">${icons.close(14)}<span>${tr('modal.cancel')}</span></button>${back()}</div></div>`;
    }
    case 'noengine':
      return `<div class="pn-card is-warn" role="alert">${head}
        <h2>${tr('boardView.pending.noChessEngineFound')}</h2>
        <p class="muted">${tr('boardView.pending.installStockfishOrPointOpenPlyAt', { value: escapeHtml(p.message ?? tr('boardView.pending.openplyNeedsAUCIEngineSuch')) })}</p>
        <div class="pn-actions"><button class="chip-btn" data-action="goSettings" data-section="engine" data-primary>${icons.gear(14)}<span>${tr('engine.settings')}</span></button><button class="chip-btn" data-action="retryAnalysis">${icons.retry(14)}<span>${tr('insights.tryAgain')}</span></button>${back()}</div></div>`;
    case 'failed':
      return `<div class="pn-card is-warn" role="alert">${head}
        <h2>${tr('boardView.pending.theAnalysisDidNotFinish')}</h2>
        <p class="muted">${escapeHtml(p.message ?? tr('boardView.pending.theEngineStoppedBeforeTheFirst'))}</p>
        <div class="pn-actions"><button class="chip-btn" data-action="retryAnalysis" data-primary>${icons.retry(14)}<span>${tr('insights.tryAgain')}</span></button><button class="chip-btn" data-action="goSettings" data-section="engine">${icons.gear(14)}<span>${tr('engine.settings')}</span></button>${back()}</div></div>`;
    case 'cancelled':
      return `<div class="pn-card" role="status">${head}
        <h2>${tr('boardView.pending.analysisCancelled')}</h2>
        <p class="muted">${tr('boardView.pending.nothingWasStoredForThisGame')}</p>
        <div class="pn-actions"><button class="chip-btn" data-action="retryAnalysis" data-primary>${icons.retry(14)}<span>${tr('boardView.pending.analyseAgain')}</span></button>${back()}</div></div>`;
  }
}

export function renderLoadError(message: string): string {
  return `<div class="pn-card is-warn" role="alert">
    <h2>${tr('boardView.pending.thisGameCouldNotBeOpened')}</h2>
    <p class="muted">${escapeHtml(message)}</p>
    <div class="pn-actions"><button class="chip-btn" data-action="retryAnalysis" data-primary>${icons.retry(14)}<span>${tr('insights.tryAgain')}</span></button>${back()}</div></div>`;
}
