import { t as tr } from '../i18n';
import { heldByPause } from '../logic/queue';
import { passLabel } from '../logic/refine';
import { hasEngineAnalysis } from '../logic/unanalysed';
import type { AppState } from '../state/store';
import { escapeHtml, icons } from './icons';

export interface PendingBarModel {
  phase: NonNullable<AppState['pending']>['phase'];
  queuePosition: number | null;
  queueCount: number;
  prioritise: boolean;
  /** The queue is paused and this game waits for it. */
  held: boolean;
  done: number;
  total: number;
  percent: number | null;
  depth: number;
  pass: string;
  eta: string | null;
  message: string | null;
}

function etaText(ms: number): string {
  const seconds = Math.max(1, Math.ceil(ms / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.ceil(seconds / 60);
  return `${minutes}m`;
}

/** The non-modal status for an unanalysed game whose board is already open. */
export function pendingBarModel(s: AppState): PendingBarModel | null {
  const pending = s.pending;
  if (!pending || !s.bundle || hasEngineAnalysis(s.bundle)) return null;
  const queue = s.analysisQueue;
  const queueIndex = queue?.queued.findIndex((entry) => entry.id === pending.id) ?? -1;
  const progress = pending.progress;
  const total = progress?.total || queue?.queued[queueIndex]?.positions || (pending.game?.moves.length ?? 0) + 1 || 0;
  const done = progress?.index != null ? Math.min(total, progress.index + 1) : 0;
  const running = pending.phase === 'running' && progress != null;
  const percent = running && total > 0 ? Math.round((done / total) * 100) : null;
  const pace = progress ? queue?.msPerPosition[progress.pass] : null;
  const eta = running && pace != null ? etaText(Math.max(0, total - done) * pace) : null;
  const held = heldByPause(queue, pending.id);
  // Also offered to a game the pause stopped halfway, where it can do more than change the order.
  const stopped = held && pending.phase === 'running' && s.settings.queue_prioritise_paused !== 'wait';
  return {
    phase: pending.phase,
    queuePosition: queueIndex >= 0 ? queueIndex + 1 : null,
    queueCount: queue?.queuedCount ?? 0,
    prioritise: queueIndex >= 0 || stopped,
    held,
    done,
    total,
    percent,
    depth: progress?.depth ?? 0,
    pass: progress ? passLabel(progress) : tr('boardView.analysisPending.1Of3'),
    eta,
    message: pending.message,
  };
}

/** Bottom-of-review progress, never a replacement for the board or a modal blocking card. */
export function renderAnalysisPending(s: AppState): string {
  const model = pendingBarModel(s);
  if (!model) return '';
  const progress = model.percent == null
    ? '<div class="ap-track is-indeterminate" aria-hidden="true"><i></i></div>'
    : `<div class="ap-track" role="progressbar" aria-label="${tr('boardView.analysisPending.engineAnalysisProgress')}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${model.percent}"><i style="width:${model.percent}%"></i></div>`;
  let detail = tr('boardView.analysisPending.preparingTheAnalysisQueue');
  if (model.phase === 'queued') {
    detail = model.queuePosition == null
      ? tr('boardView.analysisPending.waitingInTheAnalysisQueue')
      : tr(model.held ? 'boardView.analysisPending.pausedQueuePositionOf' : 'boardView.analysisPending.queuePositionOf', { value: model.queuePosition, value2: model.queueCount });
  } else if (model.phase === 'running' && model.held) {
    detail = tr('boardView.analysisPending.pausedAtPosition', { value: model.done, value2: model.total });
  } else if (model.phase === 'running') {
    detail = tr('boardView.analysisPending.positionsPassDepth', { value: model.done, value2: model.total, value3: model.pass, value4: model.depth || '…', value5: model.eta ? ` ${tr('boardView.analysisPending.eta', { value: model.eta })}` : '' });
  } else if (model.phase === 'noengine') {
    detail = model.message ?? tr('boardView.analysisPending.noChessEngineWasFoundYou');
  } else if (model.phase === 'failed') {
    detail = model.message ?? tr('boardView.analysisPending.theAnalysisStoppedBeforeTheFirst');
  } else if (model.phase === 'cancelled') {
    detail = tr('boardView.analysisPending.analysisCancelledYouCanStillExplore');
  }
  const effect = model.held ? s.settings.queue_prioritise_paused ?? 'run' : 'wait';
  const hint = tr(effect === 'run' ? 'boardView.analysisPending.runThisGameNow'
    : effect === 'resume' ? 'boardView.analysisPending.resumeWithThisGame'
      : 'boardView.analysisPending.moveThisGameToTheFront');
  const prioritise = model.prioritise
    ? `<button class="chip-btn" data-action="prioritiseAnalysis" title="${hint}">${icons.chevronUp(14)}<span>${tr('boardView.analysisPending.prioritise')}</span></button>`
    : '';
  const retry = ['failed', 'cancelled', 'noengine'].includes(model.phase)
    ? `<button class="chip-btn" data-action="retryAnalysis" data-primary>${icons.retry(14)}<span>${tr('insights.tryAgain')}</span></button>`
    : '';
  const settings = model.phase === 'noengine'
    ? `<button class="chip-btn" data-action="goSettings" data-section="engine">${icons.gear(14)}<span>${tr('engine.settings')}</span></button>`
    : '';
  const cancel = ['queued', 'running', 'requesting'].includes(model.phase)
    ? `<button class="icon-btn" data-action="cancelAnalysis" aria-label="${tr('boardView.analysisPending.cancelAnalysis')}" title="${tr('boardView.analysisPending.cancelAnalysis')}">${icons.close(16)}</button>`
    : '';
  return `<aside class="analysis-pending" aria-label="${tr('boardView.analysisPending.analysisStatus')}">
    <div class="ap-copy"><strong>${tr('coach.noEngineAnalysisYet')}</strong><span class="ap-detail">${escapeHtml(detail)}</span></div>
    <div class="ap-progress">${progress}</div>
    <div class="ap-actions">${prioritise}${retry}${settings}${cancel}</div>
  </aside>`;
}
