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
    <div class="pn-players"><span class="pl-colour is-white"></span><b>${escapeHtml(g.white.name)}</b>${rating(g.white.rating)}<span class="pn-vs">vs</span><span class="pl-colour is-black"></span><b>${escapeHtml(g.black.name)}</b>${rating(g.black.rating)}</div>
    ${facts ? `<div class="pn-facts">${escapeHtml(facts)}</div>` : ''}
  </div>`;
}

const back = `<button class="chip-btn" data-action="openLibrary">${icons.back(14)}<span>Back to library</span></button>`;

export function renderPending(p: PendingGame): string {
  const head = header(p);
  switch (p.phase) {
    case 'loading':
    case 'requesting':
      return `<div class="pn-card" role="status" aria-live="polite">${head}
        <div class="pn-spin" aria-hidden="true"></div>
        <h2>${p.phase === 'loading' ? 'Opening the game' : 'Starting the analysis'}</h2>
        <p class="muted">This only takes a moment.</p></div>`;
    case 'queued':
      return `<div class="pn-card" role="status" aria-live="polite">${head}
        <div class="pn-bar is-indeterminate" aria-hidden="true"><i></i></div>
        <h2>Waiting for the engine</h2>
        <p class="muted">This game has no analysis yet. It is queued, and the summary opens as soon as the fast pass lands.</p>
        <div class="pn-actions"><button class="chip-btn" data-action="cancelAnalysis">${icons.close(14)}<span>Cancel</span></button>${back}</div></div>`;
    case 'running': {
      const pr = p.progress;
      const pct = pr ? passPercent(pr) : 0;
      const pass = pr ? passLabel(pr) : '1 of 3';
      return `<div class="pn-card" role="status" aria-live="polite">${head}
        <div class="pn-bar" role="progressbar" aria-label="Analysis progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}"><i style="width:${pct}%"></i></div>
        <h2>Analysing the game</h2>
        <p class="pn-line"><span class="pn-num">${pct}%</span><span>pass ${pass}</span><span>depth ${pr?.depth || '\u2026'}</span></p>
        <p class="muted">The summary opens as soon as this fast pass is done. Deeper passes then refine it while you read.</p>
        <div class="pn-actions"><button class="chip-btn" data-action="cancelAnalysis">${icons.close(14)}<span>Cancel</span></button>${back}</div></div>`;
    }
    case 'noengine':
      return `<div class="pn-card is-warn" role="alert">${head}
        <h2>No chess engine found</h2>
        <p class="muted">${escapeHtml(p.message ?? 'OpenPly needs a UCI engine such as Stockfish to analyse games.')} Install Stockfish or point OpenPly at its executable in Settings.</p>
        <div class="pn-actions"><button class="chip-btn" data-action="goSettings" data-section="engine" data-primary>${icons.gear(14)}<span>Engine settings</span></button><button class="chip-btn" data-action="retryAnalysis">${icons.retry(14)}<span>Try again</span></button>${back}</div></div>`;
    case 'failed':
      return `<div class="pn-card is-warn" role="alert">${head}
        <h2>The analysis did not finish</h2>
        <p class="muted">${escapeHtml(p.message ?? 'The engine stopped before the first pass was done.')}</p>
        <div class="pn-actions"><button class="chip-btn" data-action="retryAnalysis" data-primary>${icons.retry(14)}<span>Try again</span></button><button class="chip-btn" data-action="goSettings" data-section="engine">${icons.gear(14)}<span>Engine settings</span></button>${back}</div></div>`;
    case 'cancelled':
      return `<div class="pn-card" role="status">${head}
        <h2>Analysis cancelled</h2>
        <p class="muted">Nothing was stored for this game. You can start it again whenever you like.</p>
        <div class="pn-actions"><button class="chip-btn" data-action="retryAnalysis" data-primary>${icons.retry(14)}<span>Analyse again</span></button>${back}</div></div>`;
  }
}

export function renderLoadError(message: string): string {
  return `<div class="pn-card is-warn" role="alert">
    <h2>This game could not be opened</h2>
    <p class="muted">${escapeHtml(message)}</p>
    <div class="pn-actions"><button class="chip-btn" data-action="retryAnalysis" data-primary>${icons.retry(14)}<span>Try again</span></button>${back}</div></div>`;
}
