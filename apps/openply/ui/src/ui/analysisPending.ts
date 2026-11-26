import { passLabel } from '../logic/refine';
import { hasEngineAnalysis } from '../logic/unanalysed';
import type { AppState } from '../state/store';
import { escapeHtml, icons } from './icons';

export interface PendingBarModel {
  phase: NonNullable<AppState['pending']>['phase'];
  queuePosition: number | null;
  queueCount: number;
  prioritise: boolean;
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
  return {
    phase: pending.phase,
    queuePosition: queueIndex >= 0 ? queueIndex + 1 : null,
    queueCount: queue?.queuedCount ?? 0,
    prioritise: queueIndex >= 0,
    done,
    total,
    percent,
    depth: progress?.depth ?? 0,
    pass: progress ? passLabel(progress) : '1 of 3',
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
    : `<div class="ap-track" role="progressbar" aria-label="Engine analysis progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${model.percent}"><i style="width:${model.percent}%"></i></div>`;
  let detail = 'Preparing the analysis queue';
  if (model.phase === 'queued') {
    detail = model.queuePosition == null
      ? 'Waiting in the analysis queue'
      : `Queue position ${model.queuePosition} of ${model.queueCount}`;
  } else if (model.phase === 'running') {
    detail = `${model.done} / ${model.total} positions · pass ${model.pass} · depth ${model.depth || '…'}${model.eta ? ` · ETA ${model.eta}` : ''}`;
  } else if (model.phase === 'noengine') {
    detail = model.message ?? 'No chess engine was found. You can still explore the game.';
  } else if (model.phase === 'failed') {
    detail = model.message ?? 'The analysis stopped before the first pass. You can still explore the game.';
  } else if (model.phase === 'cancelled') {
    detail = 'Analysis cancelled. You can still explore the game or start it again.';
  }
  const prioritise = model.prioritise
    ? `<button class="chip-btn" data-action="prioritiseAnalysis" title="Move this game to the front of the pending queue; the running game is not interrupted">${icons.chevronUp(14)}<span>Prioritise</span></button>`
    : '';
  const retry = ['failed', 'cancelled', 'noengine'].includes(model.phase)
    ? `<button class="chip-btn" data-action="retryAnalysis" data-primary>${icons.retry(14)}<span>Try again</span></button>`
    : '';
  const settings = model.phase === 'noengine'
    ? `<button class="chip-btn" data-action="goSettings" data-section="engine">${icons.gear(14)}<span>Engine settings</span></button>`
    : '';
  const cancel = ['queued', 'running', 'requesting'].includes(model.phase)
    ? `<button class="icon-btn" data-action="cancelAnalysis" aria-label="Cancel analysis" title="Cancel analysis">${icons.close(16)}</button>`
    : '';
  return `<aside class="analysis-pending" aria-label="Analysis status">
    <div class="ap-copy"><strong>No engine analysis yet</strong><span class="ap-detail">${escapeHtml(detail)}</span></div>
    <div class="ap-progress">${progress}</div>
    <div class="ap-actions">${prioritise}${retry}${settings}${cancel}</div>
  </aside>`;
}
