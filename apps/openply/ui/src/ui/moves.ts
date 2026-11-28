import { isKeyClass, type Color, type PlyAnalysis } from '../data/types';
import { formatDelta, formatThink, hasClockData, paceDelta } from '../logic/clock';
import { displayPlies, isSpoilerHidden, moveRows, userColor } from '../state/selectors';
import { hasEngineAnalysis } from '../logic/unanalysed';
import type { AppState } from '../state/store';
import { analysisRev } from '../logic/refine';
import { classLabel } from './format';
import { classBadge, escapeHtml, icons } from './icons';

function isHighlighted(s: AppState, p: PlyAnalysis): boolean {
  if (!isKeyClass(p.class)) return false;
  const f = s.settings.highlight_key_moves_for;
  if (f === 'both') return true;
  const me: Color = userColor(s);
  return f === 'me' ? p.color === me : p.color !== me;
}

function timeCell(s: AppState, p: PlyAnalysis): string {
  if (!s.settings.show_time_per_move || !s.bundle || !hasClockData(s.bundle.game) || p.think_ms == null) return '';
  const d = paceDelta(s.bundle.game, p.think_ms);
  const sign = d == null ? '' : d > 0 ? 'is-over' : 'is-under';
  return `<span class="ml-time"><span class="ml-think">${formatThink(p.think_ms)}</span><span class="ml-delta ${sign}" title="Against the even-pace budget">${formatDelta(d)}</span></span>`;
}

/** The engine's move here would have been brilliant or great: a small badge next to the move. */
function missedCell(s: AppState, p: PlyAnalysis): string {
  if (p.best_class !== 'brilliant' && p.best_class !== 'great') return '';
  const label = `${classLabel(s.settings, p.best_class)} was available`;
  return `<span class="ml-missed" title="${escapeHtml(label)}">${classBadge(p.best_class, 11, label)}</span>`;
}

function hasCloudMarker(s: AppState, ply: number): boolean {
  return !isSpoilerHidden(s) && !!s.settings.cloud_evals && s.guess?.uci !== null &&
    (!!s.cloudPreview[ply]?.lines.length || s.bundle?.positions[ply]?.source === 'lichess');
}

function cloudMarker(): string {
  return '<span class="move-cloud" aria-hidden="true" title="Lichess cloud evaluation available"></span>';
}

function spoilerChoiceBadge(s: AppState, p: PlyAnalysis): string {
  const sf = s.spoilerFree;
  if (!sf?.revealed) return '';
  const choice = sf.choices[p.ply];
  if (!choice) return '';
  return `<span class="ml-choice ${choice.matchedOriginal ? 'is-match' : 'is-diff'}" title="${escapeHtml(choice.matchedOriginal ? 'Matched played move' : `You guessed ${choice.chosenSan}`)}">${escapeHtml(choice.matchedOriginal ? '✓' : choice.chosenSan)}</span>`;
}

function cell(s: AppState, p: PlyAnalysis | null): string {
  if (!p) return '<span class="ml-cell is-empty"></span>';
  const spoiler = isSpoilerHidden(s);
  const graded = !spoiler && !!s.bundle && hasEngineAnalysis(s.bundle);
  const hl = graded && isHighlighted(s, p) ? ' is-key' : '';
  const tp = graded && s.settings.turning_point_layer && p.turning_point ? '<span class="ml-tp" title="Turning point"></span>' : '';
  const missed = graded && p.best_class ? `, ${classLabel(s.settings, p.best_class)} was available` : '';
  const cloud = hasCloudMarker(s, p.ply);
  const label = `${Math.ceil(p.ply / 2)}${p.color === 'w' ? '.' : '...'} ${p.san}${graded ? `, ${classLabel(s.settings, p.class)}${missed}` : ''}${cloud ? ', Lichess cloud evaluation available' : ''}`;
  return `<button class="ml-cell${hl}${graded ? '' : ' is-ungraded'}" data-action="goto" data-ply="${p.ply}"${graded ? ` style="--cls:var(--c-${p.class})"` : ''} aria-label="${escapeHtml(label)}">
    ${graded ? classBadge(p.class, 16) : ''}<span class="ml-san">${escapeHtml(p.san)}</span>${spoilerChoiceBadge(s, p)}${cloud ? cloudMarker() : ''}${graded ? missedCell(s, p) : ''}${tp}${timeCell(s, p)}</button>`;
}

/** Landscape move list: number | white | black, with class icons and a time column. */
export class MoveList {
  private key = '';
  private body: HTMLElement;
  private current = -1;
  private stamp = 0;
  private cloudPreview: AppState['cloudPreview'] | null = null;

  constructor(el: HTMLElement) {
    el.innerHTML = `<div class="ml-head" aria-hidden="true"><span></span><span>White</span><span>Black</span></div><div class="ml-body" role="list" aria-label="Moves"></div>`;
    this.body = el.querySelector('.ml-body') as HTMLElement;
  }

  update(s: AppState): void {
    if (!s.bundle) return;
    const spoiler = isSpoilerHidden(s);
    const sfRev = s.spoilerFree ? `${s.spoilerFree.revealed}|${Object.keys(s.spoilerFree.choices).length}` : '0';
    const key = `${s.gameId}|${analysisRev(s.bundle.analysis)}|${s.settings.show_time_per_move}|${s.settings.highlight_key_moves_for}|${s.settings.turning_point_layer}|${JSON.stringify(s.settings.class_labels)}|${s.settings.cloud_evals}|${s.guess?.uci === null}|${spoiler ? s.ply : 'full'}|${sfRev}`;
    if (key !== this.key || this.cloudPreview !== s.cloudPreview) {
      this.key = key;
      this.cloudPreview = s.cloudPreview;
      this.current = -1;
      const rows = moveRows(s)
        .filter((r) => !spoiler || (r.w != null && r.w.ply <= s.ply))
        .map((r) => (spoiler && r.b && r.b.ply > s.ply ? { ...r, b: null } : r));
      this.body.innerHTML = rows
        .map(
          (r) =>
            `<div class="ml-row" role="listitem"><span class="ml-n">${r.num}.</span>${cell(s, r.w)}${cell(s, r.b)}</div>`,
        )
        .join('');
    }
    if (s.changed.stamp !== this.stamp) {
      this.stamp = s.changed.stamp;
      for (const p of s.changed.plies) this.body.querySelector(`[data-ply="${p}"] .badge`)?.classList.add('is-regraded');
    }
    const ply = s.retry && s.retry.status !== 'solved' ? s.retry.ply : s.ply;
    if (ply === this.current) return;
    this.current = ply;
    this.body.querySelectorAll('.is-current').forEach((n) => n.classList.remove('is-current'));
    const btn = this.body.querySelector<HTMLElement>(`[data-ply="${ply}"]`);
    if (btn) {
      btn.classList.add('is-current');
      btn.setAttribute('aria-current', 'true');
      this.scrollTo(btn);
    }
  }

  /** Bring the current move fully into view with a margin, so it is never cut at the scroll edge. */
  private scrollTo(btn: HTMLElement): void {
    const b = this.body;
    const margin = 28;
    const area = b.getBoundingClientRect();
    const r = btn.getBoundingClientRect();
    if (r.top < area.top + margin) b.scrollBy({ top: r.top - (area.top + margin), behavior: 'smooth' });
    else if (r.bottom > area.bottom - margin) b.scrollBy({ top: r.bottom - (area.bottom - margin), behavior: 'smooth' });
  }
}

/** Portrait move strip: a horizontal scroller with arrows on both sides and inline time badges. */
export class MoveStrip {
  private key = '';
  private track: HTMLElement;
  private current = -1;
  private stamp = 0;
  private cloudPreview: AppState['cloudPreview'] | null = null;

  constructor(el: HTMLElement) {
    el.innerHTML = `<button class="ms-arrow" data-action="prev" aria-label="Previous move">${icons.chevronLeft(20)}</button>
      <div class="ms-track" role="list" aria-label="Moves"></div>
      <button class="ms-arrow" data-action="next" aria-label="Next move">${icons.chevronRight(20)}</button>`;
    this.track = el.querySelector('.ms-track') as HTMLElement;
  }

  update(s: AppState): void {
    if (!s.bundle) return;
    const spoiler = isSpoilerHidden(s);
    const sfRev = s.spoilerFree ? `${s.spoilerFree.revealed}|${Object.keys(s.spoilerFree.choices).length}` : '0';
    const key = `${s.gameId}|${analysisRev(s.bundle.analysis)}|${s.settings.show_time_per_move}|${JSON.stringify(s.settings.class_labels)}|${s.settings.cloud_evals}|${s.guess?.uci === null}|${spoiler ? s.ply : 'full'}|${sfRev}`;
    if (key !== this.key || this.cloudPreview !== s.cloudPreview) {
      this.key = key;
      this.cloudPreview = s.cloudPreview;
      this.current = -1;
      const plies = spoiler ? displayPlies(s).filter((p) => p.ply <= s.ply) : displayPlies(s);
      const graded = !spoiler && !!s.bundle && hasEngineAnalysis(s.bundle);
      this.track.innerHTML = plies
        .map((p) => {
          const num = p.color === 'w' ? `<span class="ms-n">${Math.ceil(p.ply / 2)}.</span>` : '';
          const missed = graded &&
            (p.best_class === 'brilliant' || p.best_class === 'great')
              ? `<span class="ms-missed" title="${escapeHtml(`${classLabel(s.settings, p.best_class)} was available`)}">${classBadge(p.best_class, 10)}</span>`
              : '';
          const cloud = hasCloudMarker(s, p.ply);
          const time =
            s.settings.show_time_per_move && hasClockData(s.bundle!.game) && p.think_ms != null
              ? `<span class="ms-time">${formatThink(p.think_ms)}</span>`
              : '';
          return `${num}<button class="ms-chip${graded ? '' : ' is-ungraded'}" role="listitem" data-action="goto" data-ply="${p.ply}" aria-label="${escapeHtml(`${p.san}${graded ? `, ${classLabel(s.settings, p.class)}` : ''}${cloud ? ', Lichess cloud evaluation available' : ''}`)}">${graded ? classBadge(p.class, 15) : ''}<span>${escapeHtml(p.san)}</span>${spoilerChoiceBadge(s, p)}${cloud ? cloudMarker() : ''}${missed}${time}</button>`;
        })
        .join('');
    }
    if (s.changed.stamp !== this.stamp) {
      this.stamp = s.changed.stamp;
      for (const p of s.changed.plies) this.track.querySelector(`[data-ply="${p}"] .badge`)?.classList.add('is-regraded');
    }
    const ply = s.retry && s.retry.status !== 'solved' ? s.retry.ply : s.ply;
    if (ply === this.current) return;
    this.current = ply;
    this.track.querySelectorAll('.is-current').forEach((n) => n.classList.remove('is-current'));
    const chip = this.track.querySelector<HTMLElement>(`[data-ply="${ply}"]`);
    if (chip) {
      chip.classList.add('is-current');
      const left = chip.offsetLeft - this.track.offsetLeft - this.track.clientWidth / 2 + chip.offsetWidth / 2;
      this.track.scrollTo({ left: Math.max(0, left), behavior: 'smooth' });
    } else this.track.scrollTo({ left: 0, behavior: 'smooth' });
  }
}
