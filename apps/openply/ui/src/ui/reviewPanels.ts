import { documentLanguage, formatDecimal, formatPercentValue, t as tr } from '../i18n';
import type { ReviewTablebaseMove } from '../data/appTypes';
import { renderPositionMatchesBody } from './positionMatches';
import { formatScore, toWhitePov } from '../logic/evalmath';
import { explainGrade, type GradeExplanation } from '../logic/gradeExplain';
import { summarizeSpoilerChoices } from '../logic/spoilerFree';
import { tablebaseOutcome } from '../logic/tablebase';
import type { ThreatTab } from '../logic/threat';
import { KIND_LABEL, SCOPE_LABEL, type SessionKind, type SessionScope } from '../logic/session';
import {
  CONFIDENCE_OPTIONS,
  DECISION_TAGS,
  EVAL_OPTIONS,
  computeCalibrationReport,
  evalLabelText,
  evalRank,
} from '../logic/decisionJournal';
import { effectivePlyAnalysis, effectivePlyPosition, gradeExplainShown, plyAnalysis, turnOf } from '../state/selectors';
import { motifLabel } from '../logic/whyNot';
import type { AppState } from '../state/store';
import { classLabel, spansToHtml } from './format';
import { classBadge, escapeHtml, icons } from './icons';

/** Feature 1: Side-by-side candidate move comparison with independent line playback. */
export function renderComparePanel(s: AppState): string {
  const cmp = s.compare;
  if (!cmp) return '';
  const cards = cmp.candidates
    .map((c) => {
      const active = c.id === cmp.activeId;
      const score = c.score ? formatScore(c.score) : '–';
      const badge = c.cls ? classBadge(c.cls, 15, classLabel(s.settings, c.cls)) : '';
      const movesHtml = c.sans
        .map(
          (san, idx) =>
            `<button class="cmp-mv${idx + 1 === c.idx ? ' is-at' : ''}${idx < c.idx ? ' is-played' : ''}" data-action="compareJump" data-id="${escapeHtml(c.id)}" data-idx="${idx + 1}">${escapeHtml(san)}</button>`,
        )
        .join(' ');
      return `<article class="cmp-card${active ? ' is-active' : ''}">
        <header class="cmp-card-head">
          <button class="cmp-pick" data-action="compareSelect" data-id="${escapeHtml(c.id)}" aria-pressed="${active}">
            ${badge}<span class="cmp-kind">${escapeHtml(c.label)}</span>
            <strong>${escapeHtml(c.san)}</strong>
          </button>
          <span class="cmp-eval">${escapeHtml(score)}</span>
        </header>
        <div class="cmp-line">${movesHtml}</div>
        <footer class="cmp-card-foot">
          <button class="chip-btn" data-action="compareJump" data-id="${escapeHtml(c.id)}" data-idx="0" ${c.idx === 0 ? 'disabled' : ''}>${tr('boardView.reviewPanels.start')}</button>
          <button class="chip-btn" data-action="compareStep" data-id="${escapeHtml(c.id)}" data-delta="-1" ${c.idx === 0 ? 'disabled' : ''}>${tr('boardView.reviewPanels.prev')}</button>
          <span class="cmp-pos">${c.idx}/${c.ucis.length}</span>
          <button class="chip-btn" data-action="compareStep" data-id="${escapeHtml(c.id)}" data-delta="1" ${c.idx >= c.ucis.length ? 'disabled' : ''}>${tr('summary.next')}</button>
          <button class="chip-btn" data-action="compareExplore" data-id="${escapeHtml(c.id)}">${tr('coach.explore')}</button>
        </footer>
      </article>`;
    })
    .join('');

  return `<section class="rv-panel rv-compare" aria-label="${tr('boardView.reviewPanels.compareCandidateMoves')}">
    <header class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.compareCandidatesPly', { value: icons.columns(16), value2: cmp.ply || 1 })}</h3>
      <button class="chip-btn" data-action="closeCompare">${icons.close(14)}<span>${tr('settings.close')}</span></button>
    </header>
    <p class="rv-muted">${tr('boardView.reviewPanels.stepEachLineIndependentlyFromThe')}</p>
    <div class="cmp-grid">${cards}</div>
  </section>`;
}

/** Feature 2: Opponent's threat, punishment after played move, and engine-supported defence. */
export function renderThreatPanel(s: AppState): string {
  const t = s.threat;
  if (!t) return '';
  const tabBtn = (tab: ThreatTab, label: string) =>
    `<button class="ox-tab" data-action="threatTab" data-tab="${tab}" aria-pressed="${t.tab === tab}">${label}</button>`;

  let body = '';
  if (t.loading) {
    body = `<p class="rv-muted">${tr('boardView.reviewPanels.analysingThreatPunishmentAndDefence')}</p>`;
  } else if (t.error) {
    body = `<p class="is-wrong" role="alert">${escapeHtml(t.error)}</p>`;
  } else if (t.report) {
    const r = t.report;
    const note = t.tab === 'threat' ? r.threat_note : t.tab === 'punishment' ? r.punishment_note : r.defence_note;
    const unsupported = t.tab === 'defence' && !r.defence_supported;
    const moves = t.sans
      .map(
        (san, idx) =>
          `<button class="cmp-mv${idx + 1 === t.idx ? ' is-at' : ''}" data-action="threatJump" data-idx="${idx + 1}">${escapeHtml(san)}</button>`,
      )
      .join(' ');
    body = `
      <p class="rv-threat-note${unsupported ? ' is-muted' : ''}">${escapeHtml(note)}</p>
      ${t.sans.length > 0 ? `<div class="cmp-line">${moves}</div>
        <div class="rv-step-row">
          <button class="chip-btn" data-action="threatStep" data-delta="-1" ${t.idx === 0 ? 'disabled' : ''}>${tr('boardView.reviewPanels.prev')}</button>
          <span class="cmp-pos">${t.idx}/${t.ucis.length}</span>
          <button class="chip-btn" data-action="threatStep" data-delta="1" ${t.idx >= t.ucis.length ? 'disabled' : ''}>${tr('summary.next')}</button>
        </div>` : ''}`;
  }

  return `<section class="rv-panel rv-threat" aria-label="${tr('boardView.reviewPanels.opponentThreatAnalysis')}">
    <header class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.opponentSThreatPly', { value: icons.shield(16), value2: t.ply })}</h3>
      <button class="chip-btn" data-action="closeThreat">${icons.close(14)}<span>${tr('settings.close')}</span></button>
    </header>
    <div class="ox-tabs" role="group" aria-label="${tr('boardView.reviewPanels.threatViewMode')}">
      ${tabBtn('threat', tr('boardView.reviewPanels.threat'))}
      ${tabBtn('punishment', tr('boardView.reviewPanels.punishment'))}
      ${tabBtn('defence', tr('boardView.reviewPanels.defence'))}
    </div>
    ${body}
  </section>`;
}

const pctText = (ep: number) => formatPercentValue(Math.round(Math.max(0, Math.min(1, ep)) * 100));

/** "Ask why not…": pick any legal move, get the engine-checked verdict and its refutation. */
export function renderWhyNotPanel(s: AppState): string {
  const w = s.whyNot;
  if (!w) return '';
  const played = w.playedSan ? ` ${tr('boardView.reviewPanels.insteadOf')} <strong>${escapeHtml(w.playedSan)}</strong>` : '';
  let body = '';
  if (w.phase === 'pick' || w.phase === 'error') {
    body = `
      <p class="rv-muted">${tr('boardView.reviewPanels.playMove', { played, san: '<code>Nf3</code>', uci: '<code>g1f3</code>' })}</p>
      <form class="wn-ask" data-whynot-form>
        <label class="sr-only" for="whyNotInput">${tr('boardView.reviewPanels.moveToAskAbout')}</label>
        <input id="whyNotInput" class="wn-input" type="text" inputmode="text" autocomplete="off" spellcheck="false" placeholder="${escapeHtml(tr('reviewPanels.placeholderMove'))}" maxlength="12">
        <button class="chip-btn" type="submit" data-action="whyNotSubmit">${tr('boardView.reviewPanels.askWhyNot')}</button>
      </form>
      ${w.error ? `<p class="is-wrong" role="alert">${escapeHtml(w.error)}</p>` : ''}`;
  } else if (w.phase === 'loading') {
    body = `<p class="rv-muted" role="status">${tr('boardView.reviewPanels.checkingMove', { move: `<strong>${escapeHtml(w.candidateSan ?? '')}</strong>` })}</p>`;
  } else if (w.report) {
    const r = w.report;
    const note = r.note;
    const cls = r.class;
    const head = r.is_best
      ? tr('boardView.reviewPanels.isTheEngineSTopChoice', { value: spansToHtml(note.headline.slice(0, 1), cls, s.settings) })
      : documentLanguage() === 'en'
        ? spansToHtml([...note.headline, { kind: 'text', text: '{a:class}.' }], cls, s.settings)
        : tr('boardView.reviewPanels.wouldBe', { move: spansToHtml(note.headline.slice(0, 1), cls, s.settings), label: escapeHtml(classLabel(s.settings, cls)) });
    const stats: string[] = [];
    if (r.candidate.score) stats.push(`<span>${tr('boardView.reviewPanels.evalAfter', { value: escapeHtml(r.candidate.san) })} <b>${escapeHtml(formatScore(toWhitePov(r.candidate.score, turnOf(r.fen))))}</b></span>`);
    if (r.best && !r.is_best && r.best.score) stats.push(`<span>${tr('boardView.reviewPanels.best', { value: escapeHtml(r.best.san) })} <b>${escapeHtml(formatScore(toWhitePov(r.best.score, turnOf(r.fen))))}</b></span>`);
    if (r.ep_loss_vs_best != null && !r.is_best) stats.push(`<span>${tr('boardView.reviewPanels.expectedPointsLost')} <b>${pctText(r.ep_loss_vs_best)}</b></span>`);
    if (r.ep_delta_vs_played != null && !r.is_played && r.played) {
      const d = r.ep_delta_vs_played;
      const word = Math.abs(d) < 0.005 ? tr('boardView.reviewPanels.aboutEqualTo') : d > 0 ? tr('boardView.reviewPanels.betterThan', { value: pctText(d) }) : tr('boardView.reviewPanels.worseThan', { value: pctText(-d) });
      stats.push(`<span>${escapeHtml(word)} ${escapeHtml(r.played.san)}</span>`);
    }
    const motifs = [...new Set([...r.refutation_motifs, ...r.opponent_threats])];
    const motifChips = motifs.length
      ? `<p class="wn-motifs"><span class="rv-muted">${tr('boardView.reviewPanels.opponentSTactics')}</span> ${motifs.map((m) => `<span class="wn-motif">${escapeHtml(motifLabel(m))}</span>`).join(' ')}</p>`
      : '';
    const created = r.motifs_created.length
      ? `<p class="wn-motifs"><span class="rv-muted">${tr('boardView.reviewPanels.creates', { value: escapeHtml(r.candidate.san) })}</span> ${r.motifs_created.map((m) => `<span class="wn-motif is-own">${escapeHtml(motifLabel(m))}</span>`).join(' ')}</p>`
      : '';
    const moves = w.sans
      .map((san, idx) => `<button class="cmp-mv${idx + 1 === w.idx ? ' is-at' : ''}${idx === 0 ? ' is-candidate' : ''}" data-action="whyNotJump" data-idx="${idx + 1}">${escapeHtml(san)}</button>`)
      .join(' ');
    const refuteLabel = note.buttons[0]?.label ?? tr('boardView.reviewPanels.showRefutation');
    const source = r.source === 'engine' ? tr('boardView.reviewPanels.localEngineDepth', { value: r.depth }) : r.source === 'preview' ? tr('boardView.reviewPanels.storedEngineLinesPreview') : tr('boardView.reviewPanels.storedEngineLines');
    body = `
      <p class="wn-head">${classBadge(cls, 16, classLabel(s.settings, cls))}<span>${head}</span></p>
      <p class="rv-threat-note">${spansToHtml(note.why, cls, s.settings)}</p>
      ${note.better.length ? `<p class="rv-threat-note wn-better">${spansToHtml(note.better, cls, s.settings)}</p>` : ''}
      ${stats.length ? `<p class="wn-stats">${stats.join('')}</p>` : ''}
      ${motifChips}${created}
      ${w.sans.length > 1 ? `<div class="rv-step-row"><button class="chip-btn" data-action="whyNotRefutation" ${w.idx >= 2 ? 'aria-pressed="true"' : ''}>${icons.crosshair(14)}<span>${escapeHtml(refuteLabel)}</span></button></div>` : ''}
      ${w.sans.length > 0 ? `<div class="cmp-line" aria-label="${tr('boardView.reviewPanels.candidateLine')}">${moves}</div>
        <div class="rv-step-row">
          <button class="chip-btn" data-action="whyNotStep" data-delta="-1" ${w.idx === 0 ? 'disabled' : ''}>${tr('boardView.reviewPanels.prev')}</button>
          <span class="cmp-pos">${w.idx}/${w.ucis.length}</span>
          <button class="chip-btn" data-action="whyNotStep" data-delta="1" ${w.idx >= w.ucis.length ? 'disabled' : ''}>${tr('summary.next')}</button>
        </div>` : ''}
      ${note.deeper.length ? `<ul class="deeper wn-deeper">${note.deeper.map((row) => `<li>${spansToHtml(row, cls, s.settings)}</li>`).join('')}</ul>` : ''}
      <p class="rv-muted wn-source">${tr('boardView.reviewPanels.noLanguageModelInvolved', { value: escapeHtml(source) })}</p>
      <div class="rv-step-row"><button class="chip-btn" data-action="whyNotAgain">${tr('boardView.reviewPanels.askAboutAnotherMove')}</button></div>`;
  }
  return `<section class="rv-panel rv-whynot" aria-label="${tr('boardView.reviewPanels.whyNotThisMove')}">
    <header class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.whyNotPly', { value: icons.info(16), value2: w.ply })}</h3>
      <button class="chip-btn" data-action="closeWhyNot">${icons.close(14)}<span>${tr('settings.close')}</span></button>
    </header>
    ${body}
  </section>`;
}

/** Feature 3: Play out this position vs Stockfish and compare continuation afterward. */
export function renderPlayoutPanel(s: AppState): string {
  const po = s.playout;
  if (!po) return '';

  if (!po.finished || !po.comparison) {
    const moves = po.moves.map((m) => `<span class="po-mv">${m.ply}. ${escapeHtml(m.san)}</span>`).join(' ');
    return `<section class="rv-panel rv-playout" aria-label="${tr('boardView.reviewPanels.playOutPosition')}">
      <header class="rv-panel-head">
        <h3>${tr('boardView.reviewPanels.playOutFromPly', { value: icons.swords(16), value2: po.fromPly })}</h3>
        <button class="chip-btn" data-action="closePlayout">${icons.close(14)}<span>${tr('settings.close')}</span></button>
      </header>
      <div class="po-meta">
        <span>${tr('boardView.reviewPanels.playingVsStockfish', { value: po.userColor === 'w' ? tr('summary.white') : tr('summary.black'), value2: po.rating == null ? tr('boardView.reviewPanels.fullStrength') : `${po.rating}` })}</span>
      </div>
      <div class="po-controls">
        <label class="po-strength">${tr('insights.strength')}
          <select id="playoutRating" data-action="playoutSetup">
            ${[800, 1200, 1600, 2000, 2400].map((r) => `<option value="${r}" ${po.rating === r ? 'selected' : ''}>${r}</option>`).join('')}
            <option value="full" ${po.rating == null ? 'selected' : ''}>${tr('boardView.reviewPanels.fullStrength')}</option>
          </select>
        </label>
        <button class="chip-btn" data-action="playoutTakeback" ${po.busy || po.moves.length === 0 ? 'disabled' : ''}>${tr('boardView.reviewPanels.takeback')}</button>
        <button class="chip-btn" data-action="playoutHint" ${po.busy ? 'disabled' : ''}>${tr('coach.hint')}</button>
        <button class="chip-btn" data-primary data-action="finishPlayout" ${po.busy || po.moves.length === 0 ? 'disabled' : ''}>${tr('boardView.reviewPanels.finishAmpCompare')}</button>
      </div>
      <p class="rv-muted">${escapeHtml(po.feedback)}</p>
      ${moves ? `<div class="po-moves">${moves}</div>` : ''}
    </section>`;
  }

  const cmp = po.comparison;
  const rows = cmp.rows
    .slice(0, 30)
    .map((row) => {
      const origSel = po.inspect?.side === 'original' && po.inspect.offset === row.offset ? ' is-selected' : '';
      const pracSel = po.inspect?.side === 'practice' && po.inspect.offset === row.offset ? ' is-selected' : '';
      return `<tr class="${row.diverged ? 'is-diverged' : ''}">
        <td>${escapeHtml(row.moveLabel)}</td>
        <td>${row.original ? `<button class="po-cell${origSel}" data-action="inspectPlayout" data-side="original" data-offset="${row.offset}">${row.original.cls ? classBadge(row.original.cls, 13) : ''}${escapeHtml(row.original.san)}</button>` : '–'}</td>
        <td>${row.practice ? `<button class="po-cell${pracSel}" data-action="inspectPlayout" data-side="practice" data-offset="${row.offset}">${row.practice.cls ? classBadge(row.practice.cls, 13) : ''}${escapeHtml(row.practice.san)}</button>` : '–'}</td>
      </tr>`;
    })
    .join('');

  return `<section class="rv-panel rv-playout" aria-label="${tr('boardView.reviewPanels.playOutComparison')}">
    <header class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.playOutVsOriginal', { value: icons.swords(16) })}</h3>
      <button class="chip-btn" data-action="closePlayout">${icons.close(14)}<span>${tr('coach.backToReview')}</span></button>
    </header>
    <div class="po-summary">
      <span>${tr('boardView.reviewPanels.original')} <b>${escapeHtml(cmp.originalResult)}</b>${cmp.originalEndScore ? ` (${formatScore(cmp.originalEndScore)})` : ''}</span>
      <span>${tr('boardView.reviewPanels.playOut')} <b>${escapeHtml(cmp.practiceResult)}</b>${cmp.practiceAccuracy != null ? ` ${tr('boardView.reviewPanels.acc', { value: formatDecimal(cmp.practiceAccuracy, 1) })}` : ''}</span>
      <span>${cmp.firstDivergence == null ? tr('boardView.reviewPanels.matchedOriginalMoves') : tr('boardView.reviewPanels.firstDivergenceAtHalfMove', { value: cmp.firstDivergence + 1 })}</span>
    </div>
    <div class="po-table-wrap">
      <table class="po-table">
        <thead><tr><th>${tr('insights.move')}</th><th>${tr('boardView.reviewPanels.originalMore')}</th><th>${tr('boardView.reviewPanels.playOutMore')}</th></tr></thead>
        <tbody>${rows || `<tr><td colspan="3">${tr('boardView.reviewPanels.noMovesCompared')}</td></tr>`}</tbody>
      </table>
    </div>
    <div class="po-save-row">
      <input id="playoutBranchName" type="text" placeholder="${tr('boardView.reviewPanels.branchNameOptional')}" maxlength="60">
      <button class="chip-btn" data-action="savePlayoutBranch">${icons.gitBranch(14)}<span>${tr('boardView.reviewPanels.saveVariation')}</span></button>
    </div>
  </section>`;
}

/** Feature 4: Spoiler-free reveal comparison of user choices vs original moves. */
export function renderSpoilerRevealPanel(s: AppState): string {
  const sf = s.spoilerFree;
  if (!sf || !sf.revealed) return '';
  const summary = summarizeSpoilerChoices(sf.choices);
  const rows = summary.rows
    .map((r) => `<tr class="${r.matchedOriginal ? 'is-match' : 'is-diff'}">
      <td><button class="link" data-action="goto" data-ply="${r.ply}">${Math.ceil(r.ply / 2)}${r.color === 'w' ? '.' : '...'} ${escapeHtml(r.originalSan)}</button>${r.originalClass ? classBadge(r.originalClass, 13) : ''}</td>
      <td>${escapeHtml(r.chosenSan)}${r.matchedOriginal ? ` <span class="sf-tag">${tr('boardView.reviewPanels.matched')}</span>` : ''}${r.matchedBest ? ` <span class="sf-tag is-best">${tr('class.best')}</span>` : ''}</td>
      <td>${escapeHtml(r.bestSan ?? '–')}</td>
    </tr>`)
    .join('');

  return `<section class="rv-panel rv-spoiler-reveal" aria-label="${tr('boardView.reviewPanels.spoilerFreeComparison')}">
    <header class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.choicesVsOriginal', { value: icons.eye(16) })}</h3>
      <button class="chip-btn" data-action="exitSpoilerFree">${icons.close(14)}<span>${tr('coach.done')}</span></button>
    </header>
    <p class="rv-muted">${summary.total === 0 ? tr('boardView.reviewPanels.noMovesGuessedBeforeReveal') : tr('boardView.reviewPanels.matchedTheGameMoveMatchedEngine', { value: summary.matchedOriginal, value2: summary.total, value3: summary.matchedBest, value4: summary.total })}</p>
    ${summary.rows.length > 0 ? `<div class="po-table-wrap"><table class="po-table"><thead><tr><th>${tr('boardView.reviewPanels.originalMore')}</th><th>${tr('boardView.reviewPanels.yourChoice')}</th><th>${tr('boardView.reviewPanels.engineBest')}</th></tr></thead><tbody>${rows}</tbody></table></div>` : ''}
  </section>`;
}

function currentGradeExplanation(s: AppState): GradeExplanation | null {
  if (!s.bundle || !gradeExplainShown(s)) return null;
  const p = effectivePlyAnalysis(s);
  if (!p) return null;
  const hasLocal = !!plyAnalysis(s, p.ply);
  const beforePos = effectivePlyPosition(s, p.ply);
  return explainGrade(
    s.bundle,
    p.ply,
    s.gradeChanges[p.ply] ?? null,
    s.analysis,
    s.settings,
    hasLocal
      ? undefined
      : {
          analysis: p,
          before: beforePos && !beforePos.source ? { ...beforePos, source: 'lichess' } : beforePos,
          after: effectivePlyPosition(s, p.ply + 1),
        },
  );
}

function gradeChangeHtml(s: AppState, change: GradeExplanation['gradeChange']): string {
  return change
    ? `<div class="ge-change" role="status">
        <strong>${tr('boardView.reviewPanels.gradeChangedOnADeeperPass')}</strong>
        ${classBadge(change.fromClass, 14)} ${escapeHtml(classLabel(s.settings, change.fromClass))}
        → ${classBadge(change.toClass, 14)} ${escapeHtml(classLabel(s.settings, change.toClass))}
      </div>`
    : '';
}

function gradeBoundaryHtml(s: AppState, b: GradeExplanation['boundary']): string {
  return b
    ? `<div><dt>${tr('boardView.reviewPanels.onAGradeBoundary')}</dt><dd>${tr('boardView.reviewPanels.vsTheCutoff', { value: formatDecimal(b.lossPct, 1), value2: b.cutoffPct.toFixed(0), value3: escapeHtml(classLabel(s.settings, b.below)), value4: escapeHtml(classLabel(s.settings, b.above)), value5: b.checkedDepth ? `<small>${tr('boardView.reviewPanels.reCheckedAtDepthWithA', { value: b.checkedDepth })}</small>` : '' })}</dd></div>`
    : '';
}

/**
 * The same facts in a few tight lines, for the coach card of the wide layout. It sits outside the
 * scrolling text, and `toggle` stays visible when the reader folds it.
 */
export function renderGradeExplainDock(s: AppState, toggle: string): string {
  const exp = currentGradeExplanation(s);
  const head = `<div class="ge-dock-head">${toggle}${exp ? `<code title="${tr('boardView.reviewPanels.rulesVersion')}">${escapeHtml(exp.rulesVersion)}</code>` : ''}</div>`;
  if (!exp) return `<section class="ge-dock" aria-label="${tr('boardView.reviewPanels.gradeExplanation')}">${head}</section>`;
  const band = exp.overriddenBand
    ? ` <span class="ge-band" title="${tr('boardView.reviewPanels.lossBandOverridden')}">${escapeHtml(classLabel(s.settings, exp.overriddenBand))} → ${escapeHtml(classLabel(s.settings, exp.cls))}</span>`
    : '';
  // The box under the heading has one height for every move (review-tools.css); what rarely does not
  // fit, like a grade that changed on a deeper pass, scrolls inside it.
  return `<section class="ge-dock is-open" aria-label="${tr('boardView.reviewPanels.gradeExplanation')}">
    ${head}
    <div class="ge-dock-body" tabindex="0" role="group" aria-label="${tr('boardView.reviewPanels.gradeExplanation')}">
      <dl class="ge-facts">
        <div><dt>${tr('boardView.reviewPanels.evaluationLoss')}</dt><dd>${tr('boardView.reviewPanels.ep', { value: formatDecimal(exp.epLossPct, 1), value2: escapeHtml(exp.scoreBeforeText), value3: escapeHtml(exp.scoreAfterText) })}</dd></div>
        <div><dt>${tr('boardView.reviewPanels.moveAccuracy')}</dt><dd>${formatPercentValue(exp.moveAccuracy, 1)}</dd></div>
        <div><dt class="sr-only">${tr('boardView.reviewPanels.depthAmpSource')}</dt><dd>${depthAndSource(exp)}</dd></div>
      </dl>
      <p class="ge-rule"><b>${escapeHtml(exp.ruleTitle)}</b>${band} <span class="ge-detail">${escapeHtml(exp.ruleDetail)}</span></p>
      ${gradeChangeHtml(s, exp.gradeChange)}
      ${exp.boundary ? `<dl class="ge-facts">${gradeBoundaryHtml(s, exp.boundary)}</dl>` : ''}
    </div>
  </section>`;
}

function depthAndSource(exp: GradeExplanation): string {
  return tr('boardView.reviewPanels.depth', { value: exp.positionDepth, value2: escapeHtml(exp.sourceLabel), value3: exp.provisional ? ` ${tr('boardView.reviewPanels.refining')}` : '', value4: exp.cloudNote ? `<small>${escapeHtml(exp.cloudNote)}</small>` : '' });
}

/** Feature 8: Detailed grade explanation + deeper-pass grade-change badge. */
export function renderGradeExplainCard(s: AppState): string {
  const exp = currentGradeExplanation(s);
  if (!exp) return '';
  return `<section class="ge-card" aria-label="${tr('boardView.reviewPanels.gradeExplanation')}">
    ${gradeChangeHtml(s, exp.gradeChange)}
    <dl class="ge-grid">
      <div><dt>${tr('boardView.reviewPanels.evaluationLoss')}</dt><dd>${tr('boardView.reviewPanels.ep', { value: formatDecimal(exp.epLossPct, 1), value2: escapeHtml(exp.scoreBeforeText), value3: escapeHtml(exp.scoreAfterText) })}</dd></div>
      <div><dt>${tr('boardView.reviewPanels.moveAccuracy')}</dt><dd>${formatPercentValue(exp.moveAccuracy, 1)}</dd></div>
      <div><dt>${tr('boardView.reviewPanels.ruleApplied')}</dt><dd><b>${escapeHtml(exp.ruleTitle)}</b><small>${escapeHtml(exp.ruleDetail)}</small></dd></div>
      ${exp.overriddenBand ? `<div><dt>${tr('boardView.reviewPanels.lossBandOverridden')}</dt><dd>${escapeHtml(classLabel(s.settings, exp.overriddenBand))} → ${escapeHtml(classLabel(s.settings, exp.cls))}</dd></div>` : ''}
      <div><dt>${tr('boardView.reviewPanels.depthAmpSource')}</dt><dd>${depthAndSource(exp)}</dd></div>
      ${gradeBoundaryHtml(s, exp.boundary)}
      <div><dt>${tr('boardView.reviewPanels.rulesVersion')}</dt><dd><code>${escapeHtml(exp.rulesVersion)}</code></dd></div>
    </dl>
  </section>`;
}

/** Feature 6: Tablebase view for legal moves in eligible positions, with 50-move rule accounting. */
export function renderTablebasePanel(s: AppState): string {
  const tb = s.tablebase;
  if (!tb.open) return '';

  let body = '';
  if (tb.loading) {
    body = `<p class="rv-muted">${tr('boardView.reviewPanels.checkingTablebase')}</p>`;
  } else if (tb.error) {
    body = `<p class="is-wrong" role="alert">${escapeHtml(tb.error)}</p>`;
  } else if (tb.report) {
    const r = tb.report;
    if (!r.eligible) {
      body = `<p class="rv-muted">${escapeHtml(r.reason ?? tr('boardView.reviewPanels.positionIsNotEligibleForSyzygy'))}</p>`;
    } else if (r.requires_opt_in) {
      body = `<p class="rv-muted">${escapeHtml(r.reason ?? '')}</p>
        <button class="chip-btn" data-primary data-action="enableTablebase">${tr('boardView.analysis.enableTablebaseLookup')}</button>`;
    } else {
      const outcomeBadge = r.outcome
        ? `<span class="tb-outcome is-${escapeHtml(r.outcome)}">${escapeHtml(tablebaseOutcome(r.outcome).toUpperCase())}${r.fifty_move_draw ? ` ${tr('boardView.reviewPanels.50MoveRule')}` : ''}</span>`
        : '';
      const row = (m: ReviewTablebaseMove) => `<tr>
        <td><button class="link" data-action="playTablebaseMove" data-uci="${escapeHtml(m.uci)}">${escapeHtml(m.san)}</button></td>
        <td><span class="tb-outcome is-${escapeHtml(m.outcome)}">${escapeHtml(tablebaseOutcome(m.outcome))}</span>${m.fifty_move_draw ? ` <span class="tb-50">${tr('boardView.reviewPanels.50Move')}</span>` : ''}${m.zeroing ? ` <span class="tb-zero" title="${tr('boardView.reviewPanels.resets50MoveClock')}">${tr('boardView.reviewPanels.0Clock')}</span>` : ''}</td>
        <td>${m.dtz != null ? m.dtz : '–'}</td>
        <td>${m.dtm != null ? m.dtm : '–'}</td>
      </tr>`;
      body = `<div class="tb-summary">
          ${outcomeBadge}
          <span>${tr('boardView.reviewPanels.pieces50MoveClock100Plies', { value: r.piece_count, value2: r.halfmove_clock, value3: r.plies_to_fifty })}</span>
        </div>
        <div class="po-table-wrap"><table class="po-table">
          <thead><tr><th>${tr('insights.move')}</th><th>${tr('boardView.reviewPanels.outcome')}</th><th>DTZ</th><th>DTM</th></tr></thead>
          <tbody>${r.moves.map(row).join('')}</tbody>
        </table></div>`;
    }
  }

  return `<section class="rv-panel rv-tablebase" aria-label="${tr('boardView.reviewPanels.tablebaseView')}">
    <header class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.tablebaseSyzygy', { value: icons.tablebase(16) })}</h3>
      <button class="chip-btn" data-action="toggleTablebase">${icons.close(14)}<span>${tr('settings.close')}</span></button>
    </header>
    ${body}
  </section>`;
}

/** Feature 7: Review-owned archive position lookup returning exact game/ply links. */
export function renderFindInGamesPanel(s: AppState): string {
  const pm = s.positionMatches;
  if (!pm.open) return '';

  const body = renderPositionMatchesBody(
    { loading: pm.loading, error: pm.error, result: pm.result },
    { attr: 'action', openAction: 'openGame', moreAction: 'morePositionMatches' },
  );

  return `<section class="rv-panel rv-find-games" aria-label="${tr('boardView.reviewPanels.findThisPositionInMyGames')}">
    <header class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.thisPositionInMyGames', { value: icons.search(16) })}</h3>
      <button class="chip-btn" type="button" data-action="toggleFindInGames">${icons.close(14)}<span>${tr('settings.close')}</span></button>
    </header>
    ${body}
  </section>`;
}

/** Review across games: what to step through, and where to look (logic/session.ts). */
export function renderSessionSetupPanel(s: AppState): string {
  const setup = s.sessionSetup;
  if (!setup.open) return '';
  const game = s.bundle?.game;
  const seg = (action: string, current: string, options: [string, string, boolean?][]) =>
    `<div class="seg seg-sm" role="group">${options
      .map(([value, label, disabled]) => `<button data-action="${action}" data-value="${value}" aria-pressed="${current === value}"${disabled ? ' disabled' : ''}>${escapeHtml(label)}</button>`)
      .join('')}</div>`;
  const kinds = (Object.keys(KIND_LABEL) as SessionKind[]).map((k): [string, string] => [k, KIND_LABEL[k]]);
  const scopes = (Object.keys(SCOPE_LABEL) as SessionScope[]).map((k): [string, string, boolean] => [
    k,
    SCOPE_LABEL[k],
    (k === 'opening' && !game?.opening?.eco) || (k === 'speed' && !game?.time_control.speed),
  ]);
  return `<section class="rv-panel rv-session" aria-label="${tr('boardView.reviewPanels.reviewAcrossGames')}">
    <div class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.reviewAcrossGamesMore', { value: icons.library(16) })}</h3>
      <button class="chip-btn" data-action="toggleSessionSetup">${icons.close(14)}<span>${tr('settings.close')}</span></button>
    </div>
    <p class="rv-muted">${tr('boardView.reviewPanels.stepThroughYourOwnMovesOf')}</p>
    <div class="ss-row"><span class="ss-label">${tr('boardView.reviewPanels.what')}</span>${seg('sessionKind', setup.spec.kind, kinds)}</div>
    <div class="ss-row"><span class="ss-label">${tr('boardView.reviewPanels.where')}</span>${seg('sessionScope', setup.spec.scope, scopes)}</div>
    ${setup.error ? `<p class="rv-muted" role="status">${escapeHtml(setup.error)}</p>` : ''}
    <div class="ss-go"><button class="chip-btn" data-primary data-action="startSession" ${setup.loading ? 'disabled' : ''}>${icons.play(12)}<span>${setup.loading ? tr('boardView.reviewPanels.collectingMoves') : tr('boardView.reviewPanels.start')}</span></button></div>
  </section>`;
}

/** The running session: one line with where you are, previous / next and close. */
export function renderSessionBar(s: AppState): string {
  const session = s.session;
  if (!session) return '';
  const stop = session.stops[session.index]!;
  const here = s.gameId === stop.gameId;
  const moveNo = `${Math.ceil(stop.ply / 2)}${stop.ply % 2 ? '.' : '\u2026'} ${stop.san}`;
  const last = session.index >= session.stops.length - 1;
  return `<div class="session-bar" role="navigation" aria-label="${tr('boardView.reviewPanels.reviewAcrossGames')}">
    <div class="sb-main">
      <span class="sb-title">${escapeHtml(session.title)}</span>
      <button class="sb-where link" data-action="sessionStep" data-delta="0" title="${tr('boardView.reviewPanels.openThisStop')}"${here && s.ply === stop.ply ? ' aria-current="true"' : ''}>${classBadge(stop.cls, 14)}<span>${escapeHtml(stop.opponent)} · ${escapeHtml(moveNo)}</span></button>
    </div>
    <div class="sb-nav">
      <button class="icon-btn" data-action="sessionStep" data-delta="-1" aria-label="${tr('boardView.reviewPanels.previousStop')}" ${session.index === 0 ? 'disabled' : ''}>${icons.prev(16)}</button>
      <span class="sb-count" aria-live="polite">${session.index + 1} / ${session.stops.length}</span>
      <button class="icon-btn" data-action="sessionStep" data-delta="1" aria-label="${tr('boardView.reviewPanels.nextStop')}" ${last ? 'disabled' : ''}>${icons.next(16)}</button>
      <button class="icon-btn" data-action="endSession" aria-label="${tr('boardView.reviewPanels.endTheSession')}" title="${tr('boardView.reviewPanels.endTheSession')}">${icons.close(16)}</button>
    </div>
  </div>`;
}

/** Decision journal & longitudinal calibration panel. */
export function renderDecisionJournalPanel(s: AppState): string {
  const j = s.decisionJournal;
  if (!j || !j.open) return '';

  const tabBtn = (id: 'entry' | 'calibration' | 'history', label: string) =>
    `<button class="ox-tab" data-action="journalTab" data-tab="${id}" aria-pressed="${j.tab === id}">${escapeHtml(label)}</button>`;

  let body = '';
  if (j.tab === 'entry') {
    if (j.activeEntry && !j.blind) {
      const e = j.activeEntry;
      const evalDelta = e.engineEvalLabel
        ? evalRank(e.userEval) - evalRank(e.engineEvalLabel)
        : 0;
      const evalVerdict = e.evalAccurate
        ? `<span class="dj-badge is-good">${tr('boardView.reviewPanels.accurate')}</span>`
        : evalDelta > 0
          ? `<span class="dj-badge is-warn">${tr('boardView.reviewPanels.tooOptimistic')}</span>`
          : `<span class="dj-badge is-info">${tr('boardView.reviewPanels.tooPessimistic')}</span>`;
      const moveVerdict = e.matchedBest
        ? `<span class="dj-badge is-good">${tr('boardView.reviewPanels.matchedEngineBest')}</span>`
        : `<span class="dj-badge is-warn">${tr('boardView.reviewPanels.missedEngineBest')}</span>`;
      const confLabel = CONFIDENCE_OPTIONS.find((c) => c.level === e.confidence)?.label ?? tr('boardView.reviewPanels.level', { value: e.confidence });
      const defenseAlert = e.missedDefense
        ? `<div class="dj-alert is-warn" role="status"><strong>${tr('boardView.reviewPanels.defensiveResourceMissed')}</strong> ${tr('boardView.reviewPanels.youAssessedAndPickedWhileThe', { value: escapeHtml(evalLabelText(e.userEval)), value2: escapeHtml(e.candidateSan), value3: escapeHtml(e.engineBestSan ?? tr('boardView.reviewPanels.anotherDefence')) })}</div>`
        : '';
      body = `
        <div class="dj-compare">
          <div class="dj-cmp-card">
            <span class="dj-k">${tr('summary.evaluation')}</span>
            <div class="dj-v"><b>${tr('boardView.reviewPanels.you')}</b> ${escapeHtml(evalLabelText(e.userEval))} · <b>${tr('boardView.reviewPanels.engine')}</b> ${escapeHtml(e.engineEvalLabel ? evalLabelText(e.engineEvalLabel) : '–')}</div>
            ${evalVerdict}
          </div>
          <div class="dj-cmp-card">
            <span class="dj-k">${tr('boardView.reviewPanels.candidateMove')}</span>
            <div class="dj-v"><b>${tr('boardView.reviewPanels.you')}</b> ${escapeHtml(e.candidateSan)} · <b>${tr('boardView.reviewPanels.bestMore')}</b> ${escapeHtml(e.engineBestSan ?? '–')}${e.playedSan ? ` · <b>${tr('boardView.reviewPanels.game')}</b> ${escapeHtml(e.playedSan)}` : ''}</div>
            ${moveVerdict}
          </div>
          <div class="dj-cmp-card">
            <span class="dj-k">${tr('boardView.reviewPanels.confidence')}</span>
            <div class="dj-v">${escapeHtml(confLabel)}</div>
          </div>
        </div>
        ${defenseAlert}
        ${e.reasoning ? `<div class="dj-note"><span class="dj-k">${tr('boardView.reviewPanels.yourReasoning')}</span><p>${escapeHtml(e.reasoning)}</p></div>` : ''}
        ${e.coachSummary ? `<div class="dj-note"><span class="dj-k">${tr('boardView.reviewPanels.coachComparison')}</span><p>${escapeHtml(e.coachSummary)}</p></div>` : ''}
        <div class="dj-actions">
          <button class="chip-btn" data-action="journalNewAssessment">${icons.edit(13)}<span>${tr('boardView.reviewPanels.reAssessPly', { value: e.ply })}</span></button>
          <button class="chip-btn" data-action="journalTab" data-tab="calibration"><span>${tr('boardView.reviewPanels.viewCalibration')}</span></button>
        </div>`;
    } else if (j.draft) {
      const d = j.draft;
      const evalPills = EVAL_OPTIONS.map(
        (opt) => `<button type="button" class="dj-pill" data-action="journalEval" data-eval="${opt.id}" aria-pressed="${d.userEval === opt.id}">${escapeHtml(opt.label)}</button>`,
      ).join('');
      const confPills = CONFIDENCE_OPTIONS.map(
        (opt) => `<button type="button" class="dj-pill" data-action="journalConf" data-conf="${opt.level}" aria-pressed="${d.confidence === opt.level}" title="${escapeHtml(opt.label)}">${formatPercentValue(Math.round(opt.expected * 100))}</button>`,
      ).join('');
      const tagPills = DECISION_TAGS.map(
        (t) => `<button type="button" class="dj-pill" data-action="journalTag" data-tag="${t.id}" aria-pressed="${d.tags.includes(t.id)}">${escapeHtml(t.label)}</button>`,
      ).join('');
      body = `
        <p class="rv-muted">${tr('boardView.reviewPanels.plyToMoveEngineAmpGrades', { value: d.ply, value2: d.color === 'w' ? tr('summary.white') : tr('summary.black') })}</p>
        <div class="dj-field">
          <span class="dj-k">${tr('boardView.reviewPanels.1YourEvaluation')}</span>
          <div class="dj-pills" role="group" aria-label="${tr('boardView.reviewPanels.yourEvaluation')}">${evalPills}</div>
        </div>
        <div class="dj-field">
          <label class="dj-k" for="journalMoveInput">${tr('boardView.reviewPanels.2CandidateMovePlayOnBoard')}</label>
          <input id="journalMoveInput" class="dj-input" type="text" value="${escapeHtml(d.candidateSan)}" placeholder="${escapeHtml(tr('reviewPanels.placeholderMoveOrUci'))}" autocomplete="off" spellcheck="false" />
        </div>
        <div class="dj-field">
          <span class="dj-k">${tr('boardView.reviewPanels.3Confidence')}</span>
          <div class="dj-pills" role="group" aria-label="${tr('boardView.reviewPanels.confidenceLevel')}">${confPills}</div>
        </div>
        <div class="dj-field">
          <span class="dj-k">${tr('boardView.reviewPanels.focusTagsOptional')}</span>
          <div class="dj-pills" role="group" aria-label="${tr('boardView.reviewPanels.decisionTags')}">${tagPills}</div>
        </div>
        <div class="dj-field">
          <label class="dj-k" for="journalReasoning">${tr('boardView.reviewPanels.4Reasoning')}</label>
          <textarea id="journalReasoning" class="dj-textarea" rows="3" placeholder="${tr('boardView.reviewPanels.whatThreatPlanOrTacticalResource')}">${escapeHtml(d.reasoning)}</textarea>
        </div>
        ${j.error ? `<p class="is-wrong" role="alert">${escapeHtml(j.error)}</p>` : ''}
        <div class="dj-actions">
          <button class="chip-btn" data-primary data-action="journalSubmit">${icons.eye(14)}<span>${tr('boardView.reviewPanels.saveAmpRevealEngine')}</span></button>
        </div>`;
    } else {
      body = `<p class="rv-muted">${tr('boardView.reviewPanels.stepToAMoveToLog')}</p>`;
    }
  } else if (j.tab === 'calibration') {
    const rep = computeCalibrationReport(j.entries);
    if (rep.revealedEntries === 0) {
      body = `<p class="rv-muted">${tr('boardView.reviewPanels.logAndRevealYourFirstDecision')}</p>`;
    } else {
      const pct = (v: number | null) => (v == null ? '–' : formatPercentValue(Math.round(v * 100)));
      const gapText = rep.calibrationGap == null
        ? '–'
        : rep.calibrationGap >= 0.1
          ? tr('boardView.reviewPanels.over', { value: Math.round(rep.calibrationGap * 100) })
          : rep.calibrationGap <= -0.1
            ? tr('boardView.reviewPanels.under', { value: Math.round(rep.calibrationGap * 100) })
            : tr('boardView.reviewPanels.calibrated');
      const patternsHtml = rep.patterns.length > 0
        ? `<div class="dj-patterns">${rep.patterns
            .map(
              (p) => `<div class="dj-pattern is-${p.tone}"><strong>${escapeHtml(p.title)}</strong><p>${escapeHtml(p.detail)}</p></div>`,
            )
            .join('')}</div>`
        : `<p class="rv-muted">${tr('boardView.reviewPanels.logAFewMoreDecisionsTo')}</p>`;
      const bucketRows = rep.buckets
        .filter((b) => b.count > 0)
        .map(
          (b) => `<tr><td>${escapeHtml(b.label)}</td><td>${b.count}</td><td>${formatPercentValue(b.expectedPct)}</td><td>${b.moveHitPct == null ? '–' : formatPercentValue(b.moveHitPct)}</td><td>${b.evalHitPct == null ? '–' : formatPercentValue(b.evalHitPct)}</td></tr>`,
        )
        .join('');
      body = `
        <div class="dj-stats">
          <div class="dj-stat"><b>${rep.revealedEntries}</b><span>${tr('boardView.reviewPanels.logged')}</span></div>
          <div class="dj-stat"><b>${pct(rep.moveHitRate)}</b><span>${tr('settings.bestMove')}</span></div>
          <div class="dj-stat"><b>${pct(rep.evalAccuracyRate)}</b><span>${tr('boardView.reviewPanels.evalMatch')}</span></div>
          <div class="dj-stat"><b>${escapeHtml(gapText)}</b><span>${tr('boardView.reviewPanels.calibration')}</span></div>
          <div class="dj-stat"><b>${rep.missedDefenseCount}</b><span>${tr('boardView.reviewPanels.missedDefense')}</span></div>
        </div>
        ${patternsHtml}
        ${bucketRows ? `<div class="po-table-wrap"><table class="po-table"><thead><tr><th>${tr('boardView.reviewPanels.confidence')}</th><th>N</th><th>${tr('boardView.reviewPanels.exp')}</th><th>${tr('insights.move')}</th><th>${tr('boardView.reviewPanels.eval')}</th></tr></thead><tbody>${bucketRows}</tbody></table></div>` : ''}`;
    }
  } else {
    if (j.entries.length === 0) {
      body = `<p class="rv-muted">${tr('boardView.reviewPanels.noJournalEntriesYet')}</p>`;
    } else {
      const items = j.entries
        .slice(0, 40)
        .map((e) => {
          const flags = [
            e.matchedBest ? `<span class="dj-badge is-good">${tr('class.best')}</span>` : `<span class="dj-badge is-warn">${tr('insights.motifMissed')}</span>`,
            e.missedDefense ? `<span class="dj-badge is-warn">${tr('boardView.reviewPanels.defense')}</span>` : '',
          ].filter(Boolean).join(' ');
          return `<li class="dj-log-item">
            <div class="dj-log-head">
              <button class="link" data-action="openGame" data-id="${escapeHtml(e.gameId)}" data-ply="${e.ply}">${tr('boardView.reviewPanels.plyVs', { value: e.ply, value2: escapeHtml(e.candidateSan), value3: escapeHtml(e.engineBestSan ?? '–') })}</button>
              <span class="dj-log-meta">${escapeHtml(evalLabelText(e.userEval))} / ${escapeHtml(e.engineEvalLabel ? evalLabelText(e.engineEvalLabel) : '–')} · ${formatPercentValue(Math.round((CONFIDENCE_OPTIONS.find((c) => c.level === e.confidence)?.expected ?? 0.6) * 100))}</span>
            </div>
            <div class="dj-log-foot">
              <span>${flags}</span>
              ${e.reasoning ? `<span class="dj-log-reason">${escapeHtml(e.reasoning)}</span>` : ''}
              <button class="icon-btn" data-action="journalDeleteEntry" data-id="${escapeHtml(e.id)}" aria-label="${tr('boardView.reviewPanels.deleteEntry')}" title="${tr('boardView.reviewPanels.deleteEntry')}">${icons.close(12)}</button>
            </div>
          </li>`;
        })
        .join('');
      body = `<ul class="dj-log">${items}</ul>`;
    }
  }

  return `<section class="rv-panel rv-journal" aria-label="${tr('boardView.reviewPanels.decisionJournalAndCalibration')}">
    <header class="rv-panel-head">
      <h3>${tr('boardView.reviewPanels.decisionJournal', { value: icons.edit(16) })}</h3>
      <button class="chip-btn" data-action="closeDecisionJournal">${icons.close(14)}<span>${tr('settings.close')}</span></button>
    </header>
    <div class="ox-tabs" role="group" aria-label="${tr('boardView.reviewPanels.decisionJournalViews')}">
      ${tabBtn('entry', tr('boardView.reviewPanels.assessCompare'))}
      ${tabBtn('calibration', tr('boardView.reviewPanels.calibration'))}
      ${tabBtn('history', tr('boardView.reviewPanels.log', { value: j.entries.length }))}
    </div>
    ${body}
  </section>`;
}

