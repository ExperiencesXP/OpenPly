import { t as tr, tn } from '../i18n';
import { practicePlan, practicePrompt, retryFeedback } from '../logic/practicePlan';
import { playUci } from '../data/chessutil';
import { retryEligible } from '../data/types';
import { formatScore } from '../logic/evalmath';
import {
  displayedScore,
  isJournalBlind,
  isSpoilerHidden,
  plyAnalysis,
  plyNote,
  plyPosition,
  canRetry,
  guessEvaluation,
  destsFor,
  fenAtPly,
} from '../state/selectors';
import type { AppState } from '../state/store';
import { classLabel, resolveClassTokens, spansToHtml } from './format';
import { classBadge, escapeHtml, icons } from './icons';
import { navTargets } from '../logic/nav';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { renderPrincipleCard, violationsAt } from './principles';
import { renderGradeExplainCard } from './reviewPanels';
import { cloudGradeAt, riskyAt, userColor } from '../state/selectors';
import { moveDifficulty, type MoveDifficulty } from '../logic/difficulty';
import { thinkFact } from '../logic/thinkFacts';
import { habitLine } from '../logic/personal';
import './brilliant.css';

/** One quiet line after the coach's sentences: how hard the position was, from the stored engine lines. */
export function renderDifficulty(d: MoveDifficulty): string {
  const full = `${d.label}: ${d.detail}`;
  return `<p class="coach-meta" data-tone="${d.tone}" title="${escapeHtml(tr('coach.difficultyHelp', { full }))}"><i class="cm-dot" aria-hidden="true"></i><span class="cm-label">${escapeHtml(d.label)}</span><span class="cm-detail">${escapeHtml(d.detail)}</span></p>`;
}

const btn = (action: string, icon: string, label: string, extra = '', title = '') =>
  `<button class="chip-btn" data-action="${action}" ${extra} ${title ? `title="${escapeHtml(title)}"` : ''}>${icon}<span>${escapeHtml(label)}</span></button>`;

function evalChip(s: AppState): string {
  const score = displayedScore(s);
  if (!score) return '';
  const txt = formatScore(score);
  const white = score.kind === 'mate' ? score.value > 0 : score.value >= 0;
  return `<span class="eval-chip ${white ? 'is-white' : 'is-black'}" title="${tr('coach.evaluationAfterTheMoveWhite')}">${txt}</span>`;
}

function avatar(s: AppState): string {
  return s.settings.coach_avatar ? `<span class="coach-avatar" aria-hidden="true"></span>` : '';
}

function collapseBtn(s: AppState): string {
  return `<button class="icon-btn coach-collapse" data-action="coachCollapse" aria-expanded="${!s.coachCollapsed}" aria-label="${s.coachCollapsed ? tr('coach.expandCoach') : tr('coach.collapseCoach')}">${s.coachCollapsed ? icons.chevronDown(18) : icons.chevronUp(18)}</button>`;
}

function shell(
  s: AppState,
  cls: string,
  head: string,
  body: string,
  actions: string,
  chip = '',
  key = '',
  lead = '',
): { html: string; key: string } {
  const html = `<article class="coach-card${s.coachCollapsed ? ' is-collapsed' : ''}" data-cls="${cls}" aria-live="polite" aria-label="${tr('settings.coach')}">
    <header class="coach-head">${avatar(s)}<div class="coach-title">${head}</div>${chip}${collapseBtn(s)}</header>
    ${s.coachCollapsed ? '' : `${lead}<div class="coach-body">${body}</div><footer class="coach-actions">${actions}</footer>`}
  </article>`;
  return { html, key };
}

export function renderCoach(s: AppState, canAnalyse = true, canLookupCloud = true): { html: string; key: string } {
  if (!s.bundle) return { html: '', key: 'none' };
  if (s.variation?.kind === 'preview') {
    const line = s.variation;
    return shell(s, 'intro', `<h2>${tr('coach.line', { label: escapeHtml(line.label) })}</h2>`,
      `<p class="line">${line.sans.map((san, i) => `<span class="${i < line.idx ? 'is-played' : ''}">${escapeHtml(san)}</span>`).join(' ')}</p>`,
      '', '', 'preview-line');
  }
  if (s.guess) {
    const preview = guessEvaluation(s);
    const best = preview?.evaluation.lines[0];
    const pick = s.guess.uci;
    const inLines = preview?.evaluation.lines.some((line) => line.uci === pick);
    const message = !pick ? tr('coach.guessPrompt') : best?.uci === pick
      ? tr('coach.youFoundTheTopMove') : inLines ? tr('coach.guessInLines')
        : s.guess.after ? tr('coach.yourMoveWasAnalysed') : tr('coach.yourMoveHasNoPreview');
    const actions = pick && best ? btn('previewLine', icons.play(14), tr('coach.showBestLine')) : '';
    const analyse = pick && !inLines && !s.guess.after && canAnalyse
      ? btn('analyseGuess', icons.play(14), s.searchingPosition ? tr('coach.analysing') : tr('coach.analyseMyMove'), s.searchingPosition ? 'disabled' : '') : '';
    return shell(s, 'intro', `<h2>${tr('coach.guessTheMove')}</h2>`, `<p>${message}</p>`, actions + analyse, evalChip(s), 'guess');
  }
  if (isJournalBlind(s)) {
    const draft = s.decisionJournal?.draft;
    const plyNum = draft?.ply ?? Math.max(1, s.ply);
    const side = draft?.color === 'b' ? tr('summary.black') : tr('summary.white');
    const picked = draft?.candidateSan ? tr('coach.candidate', { candidateSan: draft.candidateSan }) : '';
    return shell(
      s,
      'intro',
      `<span class="mode-ico">${icons.edit(20)}</span><h2>${tr('coach.decisionJournalEngineHidden')}</h2>`,
      `<p>${tr('coach.journalPrompt', { plyNum, side, picked: escapeHtml(picked) })}</p>`,
      btn('closeDecisionJournal', icons.close(14), tr('coach.closeJournal')),
      '',
      `journal-blind|${plyNum}|${draft?.candidateUci ?? ''}`,
    );
  }
  if (isSpoilerHidden(s)) {
    const sf = s.spoilerFree!;
    const nextPly = s.ply + 1;
    const total = s.bundle.game.moves.length;
    const choice = sf.choices[nextPly];
    const pickedCount = Object.keys(sf.choices).length;
    const status = nextPly > total
      ? tn('coach.replayComplete', pickedCount)
      : choice
      ? tr('coach.yourGuessForPlyStep', { nextPly, chosenSan: choice.chosenSan })
      : tr('coach.gradesEvaluationAndResultAre', { nextPly });
    return shell(
      s,
      'intro',
      `<span class="mode-ico">${icons.eyeOff(20)}</span><h2>${tr('coach.spoilerFreeReplay')}</h2>`,
      `<p>${escapeHtml(status)}</p>`,
      `${btn('revealSpoilerFree', icons.eye(14), tr('coach.revealGameChoices'), 'data-primary')}${btn('exitSpoilerFree', icons.back(14), tr('coach.exit'))}`,
      '',
      `spoiler|${s.ply}|${pickedCount}|${choice?.chosenUci ?? ''}`,
    );
  }
  const cloudGrade = !s.explore && !s.variation && !s.guess ? cloudGradeAt(s, s.ply) : null;
  if (cloudGrade) {
    const p = cloudGrade.analysis;
    const note = cloudGrade.note;
    const head = note
      ? `${classBadge(p.class, 24, classLabel(s.settings, p.class))}<h2>${spansToHtml(note.headline, p.class, s.settings)}</h2>`
      : `${classBadge(p.class, 24, classLabel(s.settings, p.class))}<h2>${tr('coach.classification', { san: escapeHtml(p.san), value: escapeHtml(classLabel(s.settings, p.class).toLowerCase()) })}</h2>`;
    const parts = [`<p class="variation-label"><span class="tag">${tr('coach.lichessCloudLocalAnalysisPending')}</span></p>`];
    if (note?.why.length) parts.push(`<p class="why">${spansToHtml(note.why, p.class, s.settings)}</p>`);
    if (note?.better.length) parts.push(`<p class="better">${spansToHtml(note.better, p.class, s.settings)}</p>`);
    return shell(s, p.class, head, parts.join(''), '', evalChip(s), `cloud|${s.ply}|${p.class}|${cloudGrade.confirmed}`);
  }
  if (!hasEngineAnalysis(s.bundle) && !s.explore) {
    const playable = destsFor(fenAtPly(s, s.ply)).size > 0;
    return shell(
      s,
      'intro',
      `<h2>${tr('coach.noEngineAnalysisYet')}</h2>`,
      `<p>${tr('coach.gradesPending')}</p>`,
      (canLookupCloud && s.settings.cloud_evals ? btn('firstUncovered', icons.next(14),
        s.checkingCoverage ? tr('coach.checkingPositions') : tr('coach.firstPositionWithoutAnEval'), s.checkingCoverage ? 'disabled' : '') : '') +
      (playable ? btn('guess', icons.explore(14), tr('coach.guessTheMove')) : '') +
      (canAnalyse && playable && !s.positionPreviews[s.ply] ? btn('analyseReviewPosition', icons.play(14),
        s.searchingPosition ? tr('coach.analysing') : tr('coach.analyseThisPositionFirst'), s.searchingPosition ? 'disabled' : '') : ''),
      evalChip(s),
      'unanalysed',
    );
  }

  if (s.explore) {
    const ex = s.explore;
    const f = ex.feedback;
    const actions = `${btn('exploreUndo', icons.prev(14), tr('coach.undo'), ex.history.length <= 1 ? 'disabled' : '')}${ex.history.length > 1 ? btn('saveExploreBranch', icons.gitBranch(14), tr('coach.saveBranch')) : ''}${btn('pinBoard', icons.pin(14), tr('coach.pin'))}${btn('exitExplore', icons.back(14), tr('coach.backToReview'), 'data-primary')}`;
    const key = `explore|${ex.history.length}|${f?.status ?? 'root'}|${f?.analysis?.class ?? 'none'}|${f?.message ?? ''}`;
    if (!f) {
      return shell(
        s,
        'explore',
        `<span class="mode-ico">${icons.explore(20)}</span><h2>${tr('coach.explore')}</h2>`,
        `<p>${tr('coach.freeBoardFromThisPosition')} <kbd>Esc</kbd> ${tr('coach.returnsToTheReview')}</p>`,
        actions,
        '',
        key,
      );
    }
    const tag = `<p class="variation-label"><span class="tag">${tr('coach.branchMainlineUnchanged')}</span></p>`;
    if (f.status !== 'ready') {
      return shell(
        s,
        'explore',
        `<span class="mode-ico">${icons.explore(20)}</span><h2>${tr('coach.branch', { san: escapeHtml(f.san) })}</h2>`,
        `${tag}<p${f.status === 'unavailable' ? ' class="is-wrong"' : ''}>${escapeHtml(f.message ?? '')}</p>`,
        actions,
        evalChip(s),
        key,
      );
    }
    const p = f.analysis;
    const note = f.note;
    const head = p && note
      ? `${classBadge(p.class, 24, classLabel(s.settings, p.class))}<h2>${spansToHtml(note.headline, p.class, s.settings)}</h2>`
      : `<span class="mode-ico">${icons.explore(20)}</span><h2>${tr('coach.branch', { san: escapeHtml(f.san) })}</h2>`;
    const parts = [tag];
    if (f.message) parts.push(`<p>${escapeHtml(f.message)}</p>`);
    if (p && note) {
      if (note.why.length) parts.push(`<p class="why">${spansToHtml(note.why, p.class, s.settings)}</p>`);
      if (note.better.length) parts.push(`<p class="better">${spansToHtml(note.better, p.class, s.settings)}</p>`);
    }
    return shell(s, p?.class ?? 'explore', head, parts.join(''), actions, evalChip(s), key);
  }

  if (s.retry) {
    const r = s.retry;
    const p = plyAnalysis(s, r.ply);
    const pos = plyPosition(s, r.ply);
    if (p && pos) {
      const side = p.color === 'w' ? tr('summary.white') : tr('summary.black');
      const bestSan = p.best_uci ? playUci(pos.fen_before, p.best_uci)?.move.san ?? p.best_uci : '';
      let body = '';
      let actions = '';
      if (r.status === 'try') {
        body = `<p>${tr('coach.youPlayed')} <span class="sp sp-move">${escapeHtml(p.san)}</span>${tr('coach.retryPrompt', { value: resolveClassTokens('{a:class}', p.class, s.settings), side })}</p>`;
        body += `<p class="hint">${practicePrompt(p)}</p>`;
        actions = btn('retryHint', icons.bulb(14), tr('coach.hint')) + btn('endRetry', icons.close(14), tr('coach.cancel'));
        if (r.hintShown) {
          body += `<p class="hint">${tr('coach.hintSquare', { value: escapeHtml(p.best_uci?.slice(0, 2) ?? '') })}</p>`;
          actions = btn('retryReveal', icons.eye(14), tr('coach.showSolution')) + btn('endRetry', icons.close(14), tr('coach.cancel'));
        }
      } else if (r.status === 'wrong') {
        body = `<p class="is-wrong">${escapeHtml(retryFeedback(pos, r.lastWrong))}</p>${r.hintShown ? `<p class="hint">${tr('coach.hintLookAtThePiece')} <span class="sp sp-square">${escapeHtml(p.best_uci?.slice(0, 2) ?? '')}</span>.</p>` : ''}`;
        actions = `${r.hintShown ? '' : btn('retryHint', icons.bulb(14), tr('coach.hint'))}${r.attempts >= 2 || r.hintShown ? btn('retryReveal', icons.eye(14), tr('coach.showSolution')) : ''}${btn('endRetry', icons.close(14), tr('coach.cancel'))}`;
      } else if (r.status === 'solved') {
        const exact = r.solvedWith === p.best_uci;
        body = `<p class="is-solved">${tr('coach.adjustedAccuracy', { value: exact ? tr('coach.thatIsTheBestMove') : tr('coach.aGoodAlternativeAboutAs') })}</p>`;
        actions = `${btn('endRetry', icons.check(14), tr('coach.continue'), 'data-primary')}${btn('startExplore', icons.explore(14), tr('coach.explore'))}`;
      } else {
        body = `<p>${tr('coach.theBestMoveWas')} <span class="sp sp-move" data-hover-uci="${escapeHtml(p.best_uci ?? '')}" tabindex="0">${escapeHtml(bestSan)}</span>.</p>`;
        actions = `${btn('endRetry', icons.check(14), tr('coach.done'), 'data-primary')}${btn('startExplore', icons.explore(14), tr('coach.explore'))}`;
      }
      if (r.status === 'solved' || r.status === 'revealed') {
        actions += btn('studyLines', icons.eye(14), tr('coach.studyLines'));
        const plan = practicePlan(s.bundle, s.retried);
        const current = plan.remaining.findIndex(move => move.ply === p.ply);
        const next = plan.remaining[current + 1];
        if (plan.total) body += `<p class="muted small">${tr('summary.practiceSolved', { solved: plan.solved, total: plan.total })}</p>`;
        if (next) actions += btn('practiceMove', icons.retry(14), tr('coach.nextRetry'), `data-ply="${next.ply}"`);
      }
      return shell(
        s,
        r.status === 'solved' ? 'best' : p.class,
        `<span class="mode-ico">${icons.retry(20)}</span><h2>${r.status === 'solved' ? tr('coach.wellFound') : tr('coach.findABetterMove')}</h2>`,
        body,
        actions,
        '',
        `retry|${r.ply}|${r.status}|${r.attempts}|${r.hintShown}`,
      );
    }
  }

  const p = plyAnalysis(s);
  const note = plyNote(s);

  if (!p || !note) {
    // Start of the game, step-through not begun.
    const targets = navTargets(s.bundle.analysis, s.filter, s.settings.highlight_key_moves_for, userColor(s));
    return shell(
      s,
      'intro',
      `<h2>${tr('coach.readyWhenYouAre')}</h2>`,
      `<p>${spansToHtml(s.bundle.summaryLine, 'best', s.settings)}</p><p class="muted">${tn('coach.keyMomentToLookAt', targets.length)} <kbd>→</kbd> ${tr('coach.toStepThroughOrJump')}</p>`,
      btn('nextKey', icons.keyNext(14), tr('coach.firstKeyMove'), 'data-primary'),
      '',
      'intro',
    );
  }

  // The badge is the shortest way to "Why this grade?" (it toggles the same card).
  const head = `<button class="badge-btn" data-action="toggleGradeExplain" aria-expanded="${s.gradeExplainOpen}" aria-label="${tr('coach.classExplanationLabel', { value: escapeHtml(classLabel(s.settings, p.class)) })}" title="${tr('coach.explainGrade')}">${classBadge(p.class, 24, classLabel(s.settings, p.class))}</button><h2>${spansToHtml(note.headline, p.class, s.settings)}</h2>`;
  const chip = evalChip(s);

  if (s.variation) {
    const v = s.variation;
    const total = v.ucis.length;
    const progress = total > 0 ? `<span class="muted">${Math.min(v.idx, total)}/${total}</span>` : '';
    return shell(
      s,
      p.class,
      head,
      `<p class="variation-label"><span class="tag">${escapeHtml(v.label)}</span> ${progress}</p><p>${spansToHtml(v.note, p.class, s.settings)}</p>${v.sans.length ? `<p class="line">${v.sans.map((x, i) => `<span class="${i < v.idx ? 'is-played' : ''}">${escapeHtml(x)}</span>`).join(' ')}</p>` : ''}`,
      `${btn('toggleShow', icons.eye(14), tr('coach.hide'), 'data-primary', 'Space')}${btn('startExplore', icons.explore(14), tr('coach.explore'), '', 'E')}`,
      chip,
      `variation|${p.ply}|${v.label}|${Math.min(v.idx, total)}`,
    );
  }

  const parts: string[] = [];
  if (note.why.length) parts.push(`<p class="why">${spansToHtml(note.why, p.class, s.settings)}</p>`);
  if (note.missed?.length && p.best_class === 'great') {
    const label = classLabel(s.settings, 'great');
    parts.push(
      `<p class="missed is-great">${classBadge('great', 18, label)}<span>${spansToHtml(note.missed, 'great', s.settings)}</span></p>`,
    );
  }
  if (note.better.length) parts.push(`<p class="better">${spansToHtml(note.better, p.class, s.settings)}</p>`);
  if (p.best_uci && p.best_uci !== p.uci && plyPosition(s)) {
    const reply = plyPosition(s, p.ply + 1);
    const line = reply?.lines[0];
    const response = reply && line ? playUci(reply.fen_before, line.uci)?.move.san : null;
    const prompt = response && retryEligible(p.class)
      ? `<span>${tr('coach.afterCheckTheReply', { san: escapeHtml(p.san) })} <b>${escapeHtml(response)}</b>.</span>` : '';
    parts.push(`<div class="coach-study">${prompt}<button class="more-btn" data-action="studyLines">${tr('coach.studyPlayedAndBestLines')}</button></div>`);
  }
  // Optional Risky layer: a dubious move that left the opponent a single good reply.
  const risky = s.settings.risky_layer ? riskyAt(s, p) : null;
  if (risky) {
    const opp = p.color === 'w' ? tr('summary.black') : tr('summary.white');
    const outcome = risky.found ? tr('coach.foundIt', { opp }) : tr('coach.missedIt', { opp });
    parts.push(`<p class="risky-line"><span class="risky-glyph" aria-hidden="true">!?</span><span><b>${tr('coach.risky')}</b> ${tr('coach.only')} <span class="sp sp-move" data-hover-uci="${escapeHtml(risky.refutationUci)}" tabindex="0">${escapeHtml(risky.refutationSan)}</span> ${tr('coach.onlyReply', { opp, value: Math.round(risky.trapGap * 100), outcome })}</span></p>`);
  }
  const fact = thinkFact(s.bundle.analysis.plies, p.ply);
  if (note.time.length || fact) {
    const clause = note.time.length ? spansToHtml(note.time, p.class, s.settings) : '';
    const extra = fact ? `<span class="tc-fact" data-kind="${fact.kind}">${escapeHtml(fact.text)}</span>` : '';
    parts.push(`<p class="time-clause">${icons.clock(14)}<span>${[clause, extra].filter(Boolean).join(' ')}</span></p>`);
  }
  // The player's own recurring pattern behind this error, from their history at this speed.
  const habit = s.personal?.gameId === s.gameId && s.personal
    ? habitLine(s.personal.report, p, s.bundle.game.user_color, s.bundle.principles)
    : null;
  if (habit) {
    parts.push(`<p class="habit-line" data-kind="${habit.kind}" title="${tr('coach.patternSource')}">${icons.retry(14)}<span><b>${tr('coach.yourPattern')}</b> ${escapeHtml(habit.text)}</span></p>`);
  }
  // How hard the position was: a footnote after the coach's own words, so it never pushes them
  // out of a short card.
  const difficulty = moveDifficulty(p, plyPosition(s, p.ply));
  if (difficulty) parts.push(renderDifficulty(difficulty));
  if (note.deeper.length) {
    const pinLabel = s.deeperPinned ? tr('coach.unpinDetails') : tr('coach.pinMoreOpenBetweenMoves');
    parts.push(
      `<div class="more-row"><button class="more-btn" data-action="deeper" aria-expanded="${s.deeperOpen}">${s.deeperOpen ? tr('coach.less') : tr('coach.more')}${s.deeperOpen ? icons.chevronUp(14) : icons.chevronDown(14)}</button>` +
      `<button class="more-pin${s.deeperPinned ? ' is-pinned' : ''}" data-action="deeperPin" aria-pressed="${s.deeperPinned}" aria-label="${pinLabel}" title="${pinLabel}">${icons.pin(13)}</button></div>`,
    );
    if (s.deeperOpen) {
      parts.push(`<ul class="deeper">${note.deeper.map((row) => `<li>${spansToHtml(row, p.class, s.settings)}</li>`).join('')}</ul>`);
    }
  }
  const gradeChange = s.gradeChanges[p.ply];
  parts.push(
    `<button class="more-btn" data-action="toggleGradeExplain" aria-expanded="${s.gradeExplainOpen}">${tr('coach.whyThisGrade', { value: p.boundary ? tr('coach.borderline') : '', value2: gradeChange ? tr('coach.updatedAtD', { toDepth: gradeChange.toDepth }) : '', value3: s.gradeExplainOpen ? icons.chevronUp(14) : icons.chevronDown(14) })}</button>`,
  );
  if (s.gradeExplainOpen) {
    parts.push(renderGradeExplainCard(s));
  }

  const acts: string[] = [];
  const hasContinuation = !!plyPosition(s, s.ply + 1);
  if (hasContinuation) acts.push(btn('toggleShow', icons.eye(14), tr('coach.show'), '', 'Space'));
  if (p.best_uci && p.best_uci !== p.uci) acts.push(btn('best', icons.star(14), tr('class.best'), '', 'B'));
  if (canRetry(s) && retryEligible(p.class)) acts.push(btn('retry', icons.retry(14), tr('summary.retry'), 'data-primary', 'R'));
  for (const [i, b] of note.buttons.entries()) {
    acts.push(btn('visual', b.action === 'show_idea' ? icons.bulb(14) : icons.crosshair(14), b.label, `data-index="${i}"`));
  }
  // Compare, Threat and Play out live in the tool row above the card, not here (one place each).
  acts.push(btn('startExplore', icons.explore(14), tr('coach.explore'), '', 'E'));

  // The principle the move broke sits at the top of the card, above the coach's own words.
  const principle = renderPrincipleCard(violationsAt(s.bundle.principles, p.ply), !!s.expanded['principleCard']);
  return shell(s, p.class, head, parts.join(''), acts.join(''), chip, `note|${p.ply}|${s.personal?.loadedAt ?? ''}|${s.settings.risky_layer ? 'r' : ''}|${s.deeperOpen}|${s.deeperPinned}|${s.gradeExplainOpen}|${gradeChange?.toClass ?? ''}|${p.boundary ? 'b' : ''}`, principle);
}

/** Coach card host: swaps the markup when it changes and cross-fades when the note changes. */
export class CoachCard {
  private lastHtml = '';
  private lastKey = '';
  private stamp = 0;

  constructor(private readonly el: HTMLElement) {}

  update(s: AppState, canAnalyse: boolean, canLookupCloud: boolean): void {
    const { html, key } = renderCoach(s, canAnalyse, canLookupCloud);
    const regraded = s.changed.stamp !== this.stamp && s.changed.plies.includes(s.ply);
    this.stamp = s.changed.stamp;
    if (html === this.lastHtml && !regraded) return;
    const noteChanged = key.split('|').slice(0, 2).join('|') !== this.lastKey.split('|').slice(0, 2).join('|');
    this.lastHtml = html;
    this.lastKey = key;
    const body = this.el.querySelector('.coach-body');
    const scroll = body && !noteChanged ? body.scrollTop : 0;
    this.el.innerHTML = html;
    const nb = this.el.querySelector('.coach-body');
    if (nb && scroll) nb.scrollTop = scroll;
    if (regraded) this.el.querySelector('.coach-head .badge')?.classList.add('is-regraded');
    if (noteChanged) {
      this.el.classList.remove('fx-in');
      void this.el.offsetWidth;
      this.el.classList.add('fx-in');
    }
  }
}
