import type { PlyAnalysis } from '../data/types';
import { documentLanguage, t } from '../i18n';
import { formatDelta, formatThink, hasClockData, paceDelta } from '../logic/clock';
import { previewSourceLabel, cloudGradeAt, cloudGradesRev, displayPlies, isGraded, isSpoilerHidden, moveRows, trickyAt, reviewTargets } from '../state/selectors';
import { hasEngineAnalysis } from '../logic/unanalysed';
import type { AppState } from '../state/store';
import { analysisRev } from '../logic/refine';
import { classLabel } from './format';
import { classBadge, escapeHtml, icons, trickyBadge } from './icons';
import { scrollBehavior } from './motion';

function trickyMark(s: AppState, p: PlyAnalysis, size: number): string {
  const tricky = trickyAt(s, p);
  if (!tricky) return '';
  const title = tricky.found == null
    ? t('reviewMoves.trickyOnly', { san: tricky.refutationSan })
    : tricky.found
      ? t('reviewMoves.trickyFound', { san: tricky.refutationSan })
      : t('reviewMoves.trickyMissed', { san: tricky.refutationSan });
  return trickyBadge(size, title);
}

function timeCell(s: AppState, p: PlyAnalysis): string {
  if (!s.settings.show_time_per_move || !s.bundle || !hasClockData(s.bundle.game) || p.think_ms == null) return '';
  const d = paceDelta(s.bundle.game, p.think_ms);
  const sign = d == null ? '' : d > 0 ? 'is-over' : 'is-under';
  return `<span class="ml-time"><span class="ml-think">${formatThink(p.think_ms)}</span> <span class="ml-delta ${sign}" title="${escapeHtml(t('reviewMoves.againstPace'))}">${formatDelta(d)}</span></span>`;
}

/**
 * A move button's accessible name. It starts with everything the button shows, in the same order (SAN, the
 * spoiler-free guess, the tricky mark, the think time and the pace delta), so speech input can target what is
 * on screen (WCAG 2.5.3). What the badges mean follows. The markup keeps a space between those parts: without
 * one the visible text reads as a single word ("e43.2s").
 */
export function moveLabel(s: AppState, p: PlyAnalysis, opts: { graded: boolean; cloud: boolean; delta: boolean }): string {
  const tricky = opts.graded && !opts.cloud && !!trickyAt(s, p);
  const choice = s.spoilerFree?.revealed ? s.spoilerFree.choices[p.ply] : undefined;
  const timed = s.settings.show_time_per_move && !!s.bundle && hasClockData(s.bundle.game) && p.think_ms != null;
  const shown = [
    p.san,
    choice ? (choice.matchedOriginal ? '✓' : choice.chosenSan) : '',
    tricky ? '!?' : '',
    timed ? formatThink(p.think_ms) : '',
    timed && opts.delta ? formatDelta(paceDelta(s.bundle!.game, p.think_ms!)) : '',
  ].filter(Boolean).join(' ');
  const details: string[] = [];
  if (choice) details.push(choiceTitle(choice));
  if (opts.graded) {
    details.push(classLabel(s.settings, p.class));
    if (p.best_class === 'great') details.push(missedTitle(s));
    if (opts.cloud) details.push(previewSourceLabel(s.cloudGrades?.[p.ply]?.source));
    if (tricky) details.push(t('boardView.moves.tricky'));
  }
  return [shown, ...details].join(', ');
}

function missedTitle(s: AppState): string {
  return t('boardView.moves.wasAvailable', { value: classLabel(s.settings, 'great') });
}

function choiceTitle(choice: { matchedOriginal: boolean; chosenSan: string }): string {
  return choice.matchedOriginal ? t('boardView.moves.matchedPlayedMove') : t('boardView.moves.youGuessed', { value: choice.chosenSan });
}

/** The engine's move here would have been great: a small badge next to the move. */
function missedCell(s: AppState, p: PlyAnalysis): string {
  if (p.best_class !== 'great') return '';
  const label = missedTitle(s);
  return `<span class="ml-missed" title="${escapeHtml(label)}">${classBadge('great', 11, label)}</span>`;
}

function spoilerChoiceBadge(s: AppState, p: PlyAnalysis): string {
  const sf = s.spoilerFree;
  if (!sf?.revealed) return '';
  const choice = sf.choices[p.ply];
  if (!choice) return '';
  return `<span class="ml-choice ${choice.matchedOriginal ? 'is-match' : 'is-diff'}" title="${escapeHtml(choiceTitle(choice))}">${escapeHtml(choice.matchedOriginal ? '✓' : choice.chosenSan)}</span>`;
}

function cell(s: AppState, p: PlyAnalysis | null, stops: Set<number>): string {
  if (!p) return '<span class="ml-cell is-empty"></span>';
  const spoiler = isSpoilerHidden(s);
  const engine = !spoiler && !!s.bundle && hasEngineAnalysis(s.bundle);
  const cloud = !spoiler && !engine && !!cloudGradeAt(s, p.ply);
  const graded = engine || cloud;
  const hl = graded && stops.has(p.ply) ? ' is-key' : '';
  const tp = engine && s.settings.turning_point_layer && p.turning_point ? `<span class="ml-tp" title="${escapeHtml(t('reviewMoves.turningPoint'))}"></span>` : '';
  const rk = engine ? trickyMark(s, p, 16) : '';
  const label = `${Math.ceil(p.ply / 2)}${p.color === 'w' ? '.' : '...'} ${moveLabel(s, p, { graded, cloud, delta: true })}`;
  return `<button class="ml-cell${hl}${graded ? '' : ' is-ungraded'}${cloud ? ' is-cloud' : ''}" data-action="goto" data-ply="${p.ply}"${graded ? ` style="--cls:var(--c-${p.class})"` : ''} aria-label="${escapeHtml(label)}"${cloud ? ` title="${escapeHtml(t('reviewMoves.cloudTitle', { source: previewSourceLabel(s.cloudGrades?.[p.ply]?.source) }))}"` : ''}>
    ${graded ? classBadge(p.class, 16) : ''}<span class="ml-san">${escapeHtml(p.san)}</span> ${spoilerChoiceBadge(s, p)} ${graded ? missedCell(s, p) : ''}${tp}${rk} ${timeCell(s, p)}</button>`;
}

/**
 * Move the "current move" marker to `ply`: the class for the eye and `aria-current` for screen
 * readers, taken off the previous move too so only one move is ever announced as current.
 */
export function markCurrentMove(root: ParentNode, ply: number): HTMLElement | null {
  root.querySelectorAll('.is-current, [aria-current]').forEach((n) => {
    n.classList.remove('is-current');
    n.removeAttribute('aria-current');
  });
  const btn = root.querySelector<HTMLElement>(`[data-ply="${ply}"]`);
  if (btn) {
    btn.classList.add('is-current');
    btn.setAttribute('aria-current', 'true');
  }
  return btn;
}

/** True on the first update of a review: the step-through was entered, or another game opened in it. */
class ReviewEntry {
  private shown = '';

  enters(s: AppState): boolean {
    const now = s.screen === 'review' ? `${s.gameId}` : '';
    const entered = now !== '' && now !== this.shown;
    this.shown = now;
    return entered;
  }
}

/** Landscape move list: number | white | black, with class icons and a time column. */
export class MoveList {
  private key = '';
  private spoilerBaseKey = '';
  private spoilerPly = -1;
  private body: HTMLElement;
  private current = -1;
  private lastPly = -1;
  private lastGameId = '';
  private entry = new ReviewEntry();
  private stamp = 0;

  constructor(el: HTMLElement) {
    el.innerHTML = `<div class="ml-head" aria-hidden="true"><span></span><span>${escapeHtml(t('summary.white'))}</span><span>${escapeHtml(t('summary.black'))}</span></div><div class="ml-body" role="list" aria-label="${escapeHtml(t('reviewMoves.moves'))}"></div>`;
    this.body = el.querySelector('.ml-body') as HTMLElement;
  }

  update(s: AppState): void {
    if (!s.bundle) return;
    const spoiler = isSpoilerHidden(s);
    const sfRev = s.spoilerFree ? `${s.spoilerFree.revealed}|${Object.keys(s.spoilerFree.choices).length}` : '0';
    const baseKey = `${documentLanguage()}|${s.gameId}|${analysisRev(s.bundle.analysis)}|${s.settings.show_time_per_move}|${s.settings.highlight_key_moves_for}|${s.bundle.game.user_color}|${s.settings.pause_on_move_types}|${s.guide ? s.guide.side ?? 'both' : ''}|${s.settings.turning_point_layer}|${!!s.settings.risky_layer}|${JSON.stringify(s.settings.class_labels)}|${sfRev}|${cloudGradesRev(s)}`;
    const key = `${baseKey}|${spoiler ? s.ply : 'full'}`;
    if (key !== this.key) {
      if (spoiler && baseKey === this.spoilerBaseKey && this.spoilerPly >= 0 && s.ply > this.spoilerPly) {
        const stops = new Set<number>();
        const rows = moveRows(s);
        for (const r of rows) {
          if (!r.w) continue;
          const wNew = r.w.ply > this.spoilerPly && r.w.ply <= s.ply;
          const bNew = r.b != null && r.b.ply > this.spoilerPly && r.b.ply <= s.ply;
          if (!wNew && !bNew) continue;
          if (wNew) {
            const b = bNew ? r.b : null;
            this.body.insertAdjacentHTML(
              'beforeend',
              `<div class="ml-row" role="listitem"><span class="ml-n">${r.num}.</span>${cell(s, r.w, stops)}${cell(s, b, stops)}</div>`,
            );
          } else if (bNew) {
            const lastRow = this.body.lastElementChild;
            const empty = lastRow?.querySelector('.ml-cell.is-empty');
            if (empty) empty.outerHTML = cell(s, r.b, stops);
          }
        }
        this.key = key;
        this.spoilerPly = s.ply;
      } else {
        const preserveScroll = this.lastGameId === s.gameId && this.lastGameId !== '';
        const savedScrollTop = preserveScroll ? this.body.scrollTop : 0;
        this.key = key;
        this.lastGameId = s.gameId;
        this.spoilerBaseKey = spoiler ? baseKey : '';
        this.spoilerPly = spoiler ? s.ply : -1;
        this.current = -1;
        const head = this.body.previousElementSibling;
        if (head) head.innerHTML = `<span></span><span>${escapeHtml(t('summary.white'))}</span><span>${escapeHtml(t('summary.black'))}</span>`;
        this.body.setAttribute('aria-label', t('reviewMoves.moves'));
        const stops = new Set(reviewTargets(s, null));
        const rows = moveRows(s)
          .filter((r) => !spoiler || (r.w != null && r.w.ply <= s.ply))
          .map((r) => (spoiler && r.b && r.b.ply > s.ply ? { ...r, b: null } : r));
        this.body.innerHTML = rows
          .map(
            (r) =>
              `<div class="ml-row" role="listitem"><span class="ml-n">${r.num}.</span>${cell(s, r.w, stops)}${cell(s, r.b, stops)}</div>`,
          )
          .join('');
        if (preserveScroll) this.body.scrollTop = savedScrollTop;
      }
    }
    if (s.changed.stamp !== this.stamp) {
      this.stamp = s.changed.stamp;
      for (const p of s.changed.plies) this.body.querySelector(`[data-ply="${p}"] .badge`)?.classList.add('is-regraded');
    }
    const ply = s.retry && s.retry.status !== 'solved' ? s.retry.ply : s.ply;
    const entered = this.entry.enters(s);
    if (entered) this.body.scrollTo({ top: 0, behavior: 'instant' });
    if (ply === this.current && !entered) return;
    // A redraw of the same position (a deeper pass, a setting) leaves a list scrolled by hand alone.
    const moved = ply !== this.lastPly;
    this.current = ply;
    this.lastPly = ply;
    const btn = markCurrentMove(this.body, ply);
    if (btn && (moved || entered)) this.scrollTo(btn, entered ? 'instant' : scrollBehavior());
    // The start position has no move to scroll to.
    else if (!btn && moved && !entered) this.body.scrollTo({ top: 0, behavior: scrollBehavior() });
  }

  /** Back on the screen after being hidden, when nothing could scroll. */
  reveal(): void {
    const btn = markCurrentMove(this.body, this.current);
    if (btn) this.scrollTo(btn);
  }

  /** Bring the current move fully into view with a margin, so it is never cut at the scroll edge. */
  private scrollTo(btn: HTMLElement, behavior: ScrollBehavior = scrollBehavior()): void {
    const b = this.body;
    const margin = 28;
    const area = b.getBoundingClientRect();
    const r = btn.getBoundingClientRect();
    if (r.top < area.top + margin) b.scrollBy({ top: r.top - (area.top + margin), behavior });
    else if (r.bottom > area.bottom - margin) b.scrollBy({ top: r.bottom - (area.bottom - margin), behavior });
  }
}

/** Portrait move strip: a horizontal scroller with arrows on both sides and inline time badges. */
export class MoveStrip {
  private key = '';
  private spoilerBaseKey = '';
  private spoilerPly = -1;
  private track: HTMLElement;
  private current = -1;
  private lastPly = -1;
  private lastGameId = '';
  private entry = new ReviewEntry();
  private stamp = 0;

  constructor(el: HTMLElement) {
    el.innerHTML = `<button class="ms-arrow" data-action="prev" aria-label="${escapeHtml(t('reviewMoves.previousMove'))}">${icons.chevronLeft(20)}</button>
      <div class="ms-track" role="list" aria-label="${escapeHtml(t('reviewMoves.moves'))}"></div>
      <button class="ms-arrow" data-action="next" aria-label="${escapeHtml(t('reviewMoves.nextMove'))}">${icons.chevronRight(20)}</button>`;
    this.track = el.querySelector('.ms-track') as HTMLElement;
  }

  private renderChip(s: AppState, p: PlyAnalysis, spoiler: boolean, engine: boolean): string {
    const graded = !spoiler && isGraded(s, p.ply);
    const rk = graded && engine ? trickyMark(s, p, 14) : '';
    const label = moveLabel(s, p, { graded, cloud: graded && !engine, delta: false });
    const num = p.color === 'w' ? `<span class="ms-n">${Math.ceil(p.ply / 2)}.</span>` : '';
    const missed = graded &&
      p.best_class === 'great'
        ? `<span class="ms-missed" title="${escapeHtml(missedTitle(s))}">${classBadge('great', 10)}</span>`
        : '';
    const time =
      s.settings.show_time_per_move && hasClockData(s.bundle!.game) && p.think_ms != null
        ? `<span class="ms-time">${formatThink(p.think_ms)}</span>`
        : '';
    return `<span class="ms-item" role="listitem">${num}<button class="ms-chip${graded ? '' : ' is-ungraded'}" data-action="goto" data-ply="${p.ply}" aria-label="${escapeHtml(label)}">${graded ? classBadge(p.class, 15) : ''}<span>${escapeHtml(p.san)}</span> ${spoilerChoiceBadge(s, p)} ${missed}${rk} ${time}</button></span>`;
  }

  update(s: AppState): void {
    if (!s.bundle) return;
    const spoiler = isSpoilerHidden(s);
    const sfRev = s.spoilerFree ? `${s.spoilerFree.revealed}|${Object.keys(s.spoilerFree.choices).length}` : '0';
    const baseKey = `${documentLanguage()}|${s.gameId}|${analysisRev(s.bundle.analysis)}|${s.settings.show_time_per_move}|${!!s.settings.risky_layer}|${JSON.stringify(s.settings.class_labels)}|${sfRev}|${cloudGradesRev(s)}`;
    const key = `${baseKey}|${spoiler ? s.ply : 'full'}`;
    if (key !== this.key) {
      const engine = hasEngineAnalysis(s.bundle);
      if (spoiler && baseKey === this.spoilerBaseKey && this.spoilerPly >= 0 && s.ply > this.spoilerPly) {
        const added = displayPlies(s).filter((p) => p.ply > this.spoilerPly && p.ply <= s.ply);
        if (added.length) {
          this.track.insertAdjacentHTML('beforeend', added.map((p) => this.renderChip(s, p, true, engine)).join(''));
        }
        this.key = key;
        this.spoilerPly = s.ply;
      } else {
        const preserveScroll = this.lastGameId === s.gameId && this.lastGameId !== '';
        const savedScrollLeft = preserveScroll ? this.track.scrollLeft : 0;
        this.key = key;
        this.lastGameId = s.gameId;
        this.spoilerBaseKey = spoiler ? baseKey : '';
        this.spoilerPly = spoiler ? s.ply : -1;
        this.current = -1;
        this.track.previousElementSibling?.setAttribute('aria-label', t('reviewMoves.previousMove'));
        this.track.setAttribute('aria-label', t('reviewMoves.moves'));
        this.track.nextElementSibling?.setAttribute('aria-label', t('reviewMoves.nextMove'));
        const plies = spoiler ? displayPlies(s).filter((p) => p.ply <= s.ply) : displayPlies(s);
        this.track.innerHTML = plies.map((p) => this.renderChip(s, p, spoiler, engine)).join('');
        if (preserveScroll) this.track.scrollLeft = savedScrollLeft;
      }
    }
    if (s.changed.stamp !== this.stamp) {
      this.stamp = s.changed.stamp;
      for (const p of s.changed.plies) this.track.querySelector(`[data-ply="${p}"] .badge`)?.classList.add('is-regraded');
    }
    const ply = s.retry && s.retry.status !== 'solved' ? s.retry.ply : s.ply;
    const entered = this.entry.enters(s);
    if (!entered && ply === this.current) return;
    const moved = ply !== this.lastPly;
    this.current = ply;
    this.lastPly = ply;
    const chip = markCurrentMove(this.track, ply);
    if (chip && (moved || entered)) {
      const left = chip.offsetLeft - this.track.offsetLeft - this.track.clientWidth / 2 + chip.offsetWidth / 2;
      this.track.scrollTo({ left: Math.max(0, left), behavior: scrollBehavior() });
    } else if (!chip && (moved || entered)) this.track.scrollTo({ left: 0, behavior: scrollBehavior() });
  }

  /** Back on the screen after being hidden, when nothing could scroll. */
  reveal(): void {
    const chip = this.track.querySelector<HTMLElement>('.is-current');
    if (chip) this.track.scrollLeft = chip.offsetLeft - this.track.offsetLeft - this.track.clientWidth / 2 + chip.offsetWidth / 2;
  }
}
