import { t as tr, tn } from '../i18n';
import { richNote } from './richNote';
import { practicePlan, practicePrompt, retryFeedback } from '../logic/practicePlan';
import { playUci } from '../data/chessutil';
import { retryEligible } from '../data/types';
import { formatScore } from '../logic/evalmath';
import {
  displayedScore,
  effectivePlyAnalysis,
  effectivePlyPosition,
  isJournalBlind,
  isSpoilerHidden,
  plyAnalysis,
  plyNote,
  plyPosition,
  repertoireReplies,
  canRetry,
  guessEvaluation,
  destsFor,
  fenAtPly,
  trainingKey,
} from '../state/selectors';
import type { AppState, CloudGrade } from '../state/store';
import { COACH_PERSONAS, type CoachNote, type CoachPersona, type CoachQuestion, type PlyAnalysis, type ReviewSettings } from '../data/types';
import { classLabel, coachSummaryHtml, resolveClassTokens, spansToHtml } from './format';
import { classBadge, escapeHtml, icons, trickyBadge } from './icons';
import { formatRoute } from '../logic/router';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { renderPrincipleCard, violationsAt } from './principles';
import { renderGradeExplainCard } from './reviewPanels';
import { previewSourceLabel, cloudGradeAt, trickyAt, reviewTargets } from '../state/selectors';
import { moveDifficulty, type MoveDifficulty } from '../logic/difficulty';
import { thinkFact } from '../logic/thinkFacts';
import { habitLine } from '../logic/personal';
import './brilliant.css';
import './coachVoice.css';

/** One quiet line after the coach's sentences: how hard the position was, from the stored engine lines. */
export function renderDifficulty(d: MoveDifficulty): string {
  const full = `${d.label}: ${d.detail}`;
  return `<p class="coach-meta" data-tone="${d.tone}" title="${escapeHtml(tr('coach.difficultyHelp', { full }))}"><i class="cm-dot" aria-hidden="true"></i><span class="cm-label">${escapeHtml(d.label)}</span><span class="cm-detail">${escapeHtml(d.detail)}</span></p>`;
}

const btn = (action: string, icon: string, label: string, extra = '', title = '') =>
  `<button class="chip-btn" data-action="${action}" ${extra} ${title ? `title="${escapeHtml(title)}"` : ''}>${icon}<span>${escapeHtml(label)}</span></button>`;

/** Settings: one radio per personality, with what it notices and a line in its own words. */
export function coachPersonaPicker(current: CoachPersona): string {
  return `<div class="persona-list" role="radiogroup" aria-label="${escapeHtml(tr('coachVoice.personality'))}">${COACH_PERSONAS.map((id) => `<label>
      <input type="radio" name="coach_persona" data-action="set" data-key="coach_persona" data-value="${id}" ${id === current ? 'checked' : ''}>
      <span class="set-text"><span class="set-label">${escapeHtml(tr(`coachVoice.${id}.name`))}</span><span class="set-hint">${escapeHtml(tr(`coachVoice.${id}.description`))}</span><q class="set-hint">${escapeHtml(tr(`coachVoice.${id}.preview`))}</q></span>
    </label>`).join('')}</div>`;
}

/**
 * What the reader can ask back when the model's chat is kept apart (Settings → Coach AI). Otherwise
 * the questions belong to the conversation (`CoachChatDrawer`). The answers come with the note, from the stored analysis: opening
 * one never starts a search. `CoachCard` owns which one is open.
 */
function renderReplies(note: CoachNote, settings: ReviewSettings, open: CoachQuestion | null): { questions: string; answer: string } {
  if (!note.replies?.length) return { questions: '', answer: '' };
  const shown = note.replies.find((r) => r.question === open);
  const buttons = note.replies.map((r) =>
    `<button class="chip-btn" data-coach-reply="${r.question}" aria-expanded="${r === shown}"><span>${escapeHtml(tr(`coachVoice.ask.${r.question}`))}</span></button>`).join('');
  return {
    questions: `<div class="coach-replies" role="group" aria-label="${escapeHtml(tr('coachVoice.askTheCoach'))}">${buttons}</div>`,
    answer: shown ? `<p class="coach-answer">${spansToHtml(shown.answer, note.class, settings)}</p>` : '',
  };
}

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

/**
 * "Train this position": hands a reviewed error to Train, then says what happened and links to the
 * exercise. `data-train` marks whichever control is current, so keyboard focus can follow it.
 */
function trainHandoff(s: AppState, p: PlyAnalysis, canTrain: boolean): string {
  if (!canTrain || !retryEligible(p.class)) return '';
  const added = s.training[trainingKey(s.gameId, p.ply)];
  if (added === 'busy') {
    return btn('addToTraining', icons.plus(14), tr('coach.trainAdding'), `data-ply="${p.ply}" data-train aria-disabled="true"`);
  }
  if (!added) return btn('addToTraining', icons.plus(14), tr('coach.trainPosition'), `data-ply="${p.ply}" data-train`);
  if (!added.puzzle_id) return `<span class="train-status">${tr('coach.trainUnavailable')}</span>`;
  const status = added.status === 'already_there' ? tr('coach.trainAlready') : tr('coach.trainAdded');
  const rating = (p.color === 'w' ? s.bundle!.game.white.rating : s.bundle!.game.black.rating) ?? 1500;
  return `<span class="train-status is-done">${icons.check(14)}<span>${status}</span></span>` +
    btn('openExercise', icons.next(14), tr('coach.trainOpen'), `data-puzzle="${escapeHtml(added.puzzle_id)}" data-rating="${rating}" data-train`);
}

function repertoireCallout(s: AppState, canAnalyse: boolean): string {
  const d = s.bundle?.repertoire_deviation;
  const pos = plyPosition(s);
  if (!s.bundle?.game.user_color || !d || d.deviation_ply !== s.ply || !pos) return '';
  const name = escapeHtml(d.repertoire_name);
  const move = escapeHtml(d.played_san);
  if (d.deviation_by === 'user') {
    const route = formatRoute({ name: 'train', section: 'practice', repertoireId: d.repertoire_id, fen: pos.fen_before });
    const prepared = escapeHtml(d.prepared_moves.map(m => m.san).join(', '));
    return `<div class="repertoire-note"><span>${tr('coach.repertoire.youLeft', { move: `<b>${move}</b>`, name: `<b>${name}</b>`, prepared: `<b>${prepared}</b>` })}</span>
      <a class="link" href="${escapeHtml(route)}">${tr('coach.repertoire.drill')}</a></div>`;
  }
  const replies = repertoireReplies(s);
  const first = replies[0];
  const choice = replies.length > 1
    ? `<select aria-label="${tr('coach.repertoire.reply')}">${replies.map(r => `<option value="${escapeHtml(r.uci)}">${escapeHtml(r.san)} · ${tr(r.best ? 'coach.repertoire.engineBest' : 'coach.repertoire.played')}</option>`).join('')}</select>`
    : first ? `<span>${first.best ? tr('coach.repertoire.engineBest') : tr('coach.youPlayed')} <b>${escapeHtml(first.san)}</b></span>` : '';
  const canSave = first || (canAnalyse && destsFor(pos.fen_after).size > 0);
  return `<div class="repertoire-note"><span>${tr('coach.repertoire.opponentLeft', { name: `<b>${name}</b>`, move: `<b>${move}</b>` })}</span>
    ${choice}${canSave ? `<button class="link" data-action="addRepertoireReply" ${s.savingRepertoireReply ? 'disabled' : ''}>${tr(s.savingRepertoireReply ? 'coach.repertoire.saving' : 'coach.repertoire.add')}</button>` : ''}</div>`;
}

export function renderCoach(s: AppState, canAnalyse = true, canLookupCloud = true, canTrain = false, openReply: CoachQuestion | null = null, talk: string | null = null): { html: string; key: string } {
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
  if (s.retry) {
    const r = s.retry;
    const p = effectivePlyAnalysis(s, r.ply);
    const pos = effectivePlyPosition(s, r.ply);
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
        const handoff = hasEngineAnalysis(s.bundle) ? trainHandoff(s, p, canTrain) : '';
        actions = s.layout.mode === 'stack' ? handoff + actions : actions + handoff;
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
  // Lichess cloud grades arrive before the first local pass: render them as the full coach card.
  const cloudGrade = !s.explore && !s.guess ? cloudGradeAt(s, s.ply) : null;
  if (cloudGrade?.note) return renderNote(s, cloudGrade.analysis, cloudGrade.note, cloudGrade, canAnalyse, false, openReply, talk);
  if (cloudGrade && !s.variation) {
    const p = cloudGrade.analysis;
    return shell(s, p.class,
      `${classBadge(p.class, 24, classLabel(s.settings, p.class))}<h2>${tr('coach.classification', { san: escapeHtml(p.san), value: escapeHtml(classLabel(s.settings, p.class).toLowerCase()) })}</h2>`,
      `<p class="variation-label"><span class="tag">${tr('coach.localAnalysisPending', { source: previewSourceLabel(cloudGrade.source) })}</span></p>`,
      btn('startExplore', icons.explore(14), tr('coach.explore'), '', 'E'), evalChip(s), `cloud|${s.ply}|${p.class}|${cloudGrade.confirmed}|${cloudGrade.source}`);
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

  const p = plyAnalysis(s);
  const note = plyNote(s);

  if (!p || !note) {
    // Start of the game, step-through not begun.
    const targets = reviewTargets(s);
    return shell(
      s,
      'intro',
      `<h2>${tr('coach.readyWhenYouAre')}</h2>`,
      `${coachSummaryHtml(s.bundle, s.settings)}<p class="muted">${targets.length ? tn('coach.stops', targets.length, { down: '<kbd>↓</kbd>', right: '<kbd>→</kbd>' }) : tr('coach.noStops', { right: '<kbd>→</kbd>' })}</p>`,
      targets.length ? btn('nextKey', icons.keyNext(14), tr('coach.firstKeyMove'), 'data-primary') : '',
      '',
      'intro',
    );
  }

  return renderNote(s, p, note, null, canAnalyse, canTrain, openReply, talk);
}

/** The questions wait in the footer, always in view, until the first one starts the conversation. */
const asks = (chips: string) => (chips ? `<div class="coach-asks" role="group" aria-label="${escapeHtml(tr('coachVoice.askTheCoach'))}">${chips}</div>` : '');

/**
 * The coach's card for one graded move. `cloud` is set for a provisional Lichess cloud grade: the
 * same card, tagged as pending, without the pieces that need the local engine's stored lines.
 */
function renderNote(s: AppState, p: PlyAnalysis, note: CoachNote, cloud: CloudGrade | null, canAnalyse: boolean, canTrain: boolean, openReply: CoachQuestion | null, talk: string | null): { html: string; key: string } {
  const bundle = s.bundle!;
  const local = !cloud;
  // The badge is the shortest way to "Why this grade?" (it toggles the same card).
  const badge = `<button class="badge-btn" data-action="toggleGradeExplain" aria-expanded="${s.gradeExplainOpen}" aria-label="${tr('coach.classExplanationLabel', { value: escapeHtml(classLabel(s.settings, p.class)) })}" title="${tr('coach.explainGrade')}">${classBadge(p.class, 24, classLabel(s.settings, p.class))}</button>`;
  const head = `${badge}<h2>${spansToHtml(note.headline, p.class, s.settings)}</h2>`;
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

  const parts: string[] = [repertoireCallout(s, canAnalyse)];
  if (cloud) {
    parts.push(`<p class="variation-label"><span class="tag" title="${escapeHtml(tr('reviewMoves.cloudTitle', { source: previewSourceLabel(cloud.source) }))}">${tr('coach.localAnalysisPending', { source: previewSourceLabel(cloud.source) })}</span></p>`);
  }
  const tricky = local ? trickyAt(s, p) : null;
  if (tricky) {
    const opp = p.color === 'w' ? tr('summary.black') : tr('summary.white');
    const san = (p.color === 'w' ? '…' : '') + tricky.refutationSan;
    const held = tricky.bestEp > 0.55 ? tr('coach.trickyKeptEdge', { side: opp })
      : tricky.bestEp < 0.45 ? tr('coach.trickyGaveChance', { side: opp }) : tr('coach.trickyHeld', { side: opp });
    const outcome = tricky.found == null ? '' : tricky.found ? tr('coach.trickyFound', { side: opp }) : tr('coach.trickyMissed', { side: opp });
    const samples = s.trickySamples[`${fenAtPly(s, p.ply)}|${tricky.refutationUci}`] ?? [];
    const evidence = samples.map(({ source, missed, total }) =>
      tr('coach.trickyEvidence', { source, pct: Math.round(100 * missed / total), missed, total })).join('');
    const sanSpan = `<span class="sp sp-move" data-hover-uci="${escapeHtml(tricky.refutationUci)}" tabindex="0">${escapeHtml(san)}</span>`;
    const body = escapeHtml(tr('coach.trickyLine', { san: '\u0000', held, outcome, gap: Math.round(tricky.trapGap * 100), evidence })).replace('\u0000', sanSpan);
    parts.push(`<p class="tricky-line"><span class="tricky-ico" aria-hidden="true">${trickyBadge(18)}</span><span><b>${escapeHtml(tr('coach.tricky'))}</b> — ${body}</span></p>`);
  }
  // An opt-in rewrite from the user's model takes the place of these sentences once it has checked out.
  const rich = richNote(s);
  if (rich.body) parts.push(rich.body);
  if (note.why.length && !rich.body) parts.push(`<p class="why">${spansToHtml(note.why, p.class, s.settings)}</p>`);
  if (!rich.body && note.missed?.length && p.best_class === 'great') {
    const label = classLabel(s.settings, 'great');
    parts.push(
      `<p class="missed is-great">${classBadge('great', 18, label)}<span>${spansToHtml(note.missed, 'great', s.settings)}</span></p>`,
    );
  }
  if (note.better.length && !rich.body) parts.push(`<p class="better">${spansToHtml(note.better, p.class, s.settings)}</p>`);
  if (rich.footer) parts.push(rich.footer);
  if (note.aside?.length) parts.push(`<p class="aside">${spansToHtml(note.aside, p.class, s.settings)}</p>`);
  // The stacked card has room for a line or two of text: ask from its scrolling footer instead.
  const stacked = s.layout.mode === 'stack';
  const replies = talk === null ? renderReplies(note, s.settings, openReply) : { questions: asks(talk), answer: '' };
  if (talk === null) parts.push(stacked ? replies.answer : replies.questions + replies.answer);
  if (p.best_uci && p.best_uci !== p.uci && effectivePlyPosition(s)) {
    const reply = effectivePlyPosition(s, p.ply + 1);
    const line = reply?.lines[0];
    const response = reply && line ? playUci(reply.fen_before, line.uci)?.move.san : null;
    const prompt = response && !tricky && retryEligible(p.class)
      ? `<span>${tr('coach.afterCheckTheReply', { san: escapeHtml(p.san) })} <b>${escapeHtml(response)}</b>.</span>` : '';
    parts.push(`<div class="coach-study">${prompt}<button class="more-btn" data-action="studyLines">${tr('coach.studyPlayedAndBestLines')}</button></div>`);
  }
  const fact = thinkFact(bundle.analysis.plies, p.ply);
  if (note.time.length || fact) {
    const clause = note.time.length ? spansToHtml(note.time, p.class, s.settings) : '';
    const extra = fact ? `<span class="tc-fact" data-kind="${fact.kind}">${escapeHtml(fact.text)}</span>` : '';
    parts.push(`<p class="time-clause">${icons.clock(14)}<span>${[clause, extra].filter(Boolean).join(' ')}</span></p>`);
  }
  // The player's own recurring pattern behind this error, from their history at this speed.
  const habit = local && s.personal?.gameId === s.gameId && s.personal
    ? habitLine(s.personal.report, p, bundle.game.user_color, bundle.principles)
    : null;
  if (habit) {
    parts.push(`<p class="habit-line" data-kind="${habit.kind}" title="${tr('coach.patternSource')}">${icons.retry(14)}<span><b>${tr('coach.yourPattern')}</b> ${escapeHtml(habit.text)}</span></p>`);
  }
  // How hard the position was: a footnote after the coach's own words, so it never pushes them
  // out of a short card.
  const difficulty = moveDifficulty(p, effectivePlyPosition(s, p.ply));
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
  const hasContinuation = !!effectivePlyPosition(s, s.ply) && !!effectivePlyPosition(s, s.ply + 1)?.lines[0]?.pv.length;
  if (hasContinuation) acts.push(btn('toggleShow', icons.eye(14), tr('coach.show'), '', 'Space'));
  if (p.best_uci && p.best_uci !== p.uci) acts.push(btn('best', icons.star(14), tr('class.best'), '', 'B'));
  if (canRetry(s) && retryEligible(p.class)) acts.push(btn('retry', icons.retry(14), tr('summary.retry'), 'data-primary', 'R'));
  // A cloud grade has no stored analysis to build a drill from.
  const handoff = local ? trainHandoff(s, p, canTrain) : '';
  // The stacked footer is one scrolling row: lead with the handoff so it is never off-screen.
  if (handoff) acts.splice(stacked ? 0 : acts.length, 0, handoff);
  for (const [i, b] of note.buttons.entries()) {
    acts.push(btn('visual', b.action === 'show_idea' ? icons.bulb(14) : icons.crosshair(14), b.label, `data-index="${i}"`));
  }
  if (stacked) acts.splice(handoff ? 1 : 0, 0, replies.questions);
  else if (talk) acts.unshift(replies.questions);
  // Compare, Threat and Play out live in the tool row above the card, not here (one place each).
  acts.push(btn('startExplore', icons.explore(14), tr('coach.explore'), '', 'E'));
  acts.push(btn('openWhyNot', icons.info(14), tr('coach.whyNot'), `aria-pressed="${!!s.whyNot}"`, tr('coach.whyNotHelp')));

  // The principle the move broke sits at the top of the card, above the coach's own words.
  const principle = renderPrincipleCard(violationsAt(bundle.principles, p.ply), !!s.expanded['principleCard']);
  return shell(s, p.class, head, parts.join(''), acts.join(''), chip, `note|${p.ply}|${s.personal?.loadedAt ?? ''}|${s.settings.risky_layer ? 'r' : ''}|${s.deeperOpen}|${s.deeperPinned}|${s.gradeExplainOpen}|${gradeChange?.toClass ?? ''}|${p.boundary ? 'b' : ''}|${cloud ? `cloud:${p.class}:${cloud.confirmed}:${cloud.source}` : ''}`, principle);
}

/** The conversation the card takes in. The card only gives it room; the drawer runs it. */
export interface CoachThread {
  readonly root: HTMLElement;
  footerHtml(): string;
  pick(target: HTMLElement): void;
}

const replyKey = (s: AppState): string => `${s.gameId}|${s.ply}`;

/**
 * Coach card host: swaps the markup when it changes and resets scroll for a new note. A
 * conversation in it is never taken out of the page while it stays, so typing and focus survive.
 */
export class CoachCard {
  private lastHtml = '';
  private lastKey = '';
  private stamp = 0;
  /** The question the reader opened, for one move of one game. */
  private reply: { at: string; question: CoachQuestion } | null = null;
  private last: Parameters<CoachCard['update']> | null = null;
  private thread: CoachThread | null = null;

  constructor(private readonly el: HTMLElement) {
    el.addEventListener('click', (e) => {
      const target = e.target as HTMLElement;
      // The path as it was: the conversation answers its own chips, and has replaced this one by now.
      if (this.thread && !e.composedPath().includes(this.thread.root)) this.thread.pick(target);
      const question = target.closest<HTMLElement>('[data-coach-reply]')?.dataset['coachReply'] as CoachQuestion | undefined;
      if (!question || !this.last) return;
      const at = replyKey(this.last[0]);
      const open = this.reply?.at === at && this.reply.question === question;
      this.reply = open ? null : { at, question };
      const row = this.el.querySelector('.coach-actions')?.scrollLeft ?? 0;
      this.update(...this.last);
      this.el.querySelector('.coach-actions')?.scrollTo({ left: row });
      this.el.querySelector<HTMLElement>(`[data-coach-reply="${question}"]`)?.focus({ preventScroll: true });
      this.el.querySelector('.coach-answer')?.scrollIntoView({ block: 'nearest' });
    });
  }

  /** Swap the card around the conversation, or as a whole where there is none. */
  private swap(html: string): void {
    const root = this.thread?.root;
    const card = this.el.querySelector<HTMLElement>('.coach-card');
    const body = card?.querySelector<HTMLElement>(':scope > .coach-body');
    if (!root) {
      this.el.innerHTML = html;
      return;
    }
    const parts = this.el.ownerDocument.createElement('template');
    parts.innerHTML = html;
    const nextCard = parts.content.firstElementChild;
    const nextBody = nextCard?.querySelector<HTMLElement>(':scope > .coach-body');
    if (nextBody) {
      const note = this.el.ownerDocument.createElement('div');
      note.className = 'coach-note';
      note.append(...nextBody.childNodes);
      nextBody.append(note);
    }
    if (!card || !body?.contains(root) || !nextCard || !nextBody) {
      this.el.replaceChildren(parts.content);
      nextBody?.append(root);
      return;
    }
    for (const { name, value } of nextCard.attributes) card.setAttribute(name, value);
    for (const child of [...card.children]) if (child !== body) child.remove();
    body.querySelector('.coach-note')?.replaceWith(nextBody.firstElementChild!);
    const siblings = [...nextCard.children];
    const at = siblings.indexOf(nextBody);
    body.before(...siblings.slice(0, at));
    body.after(...siblings.slice(at + 1));
  }

  update(s: AppState, canAnalyse: boolean, canLookupCloud: boolean, canTrain: boolean, thread: CoachThread | null = null): void {
    this.last = [s, canAnalyse, canLookupCloud, canTrain, thread];
    const moved = this.thread !== thread || (!!thread && !s.coachCollapsed && !this.el.contains(thread.root));
    this.thread = thread;
    if (this.reply && this.reply.at !== replyKey(s)) this.reply = null;
    const chips = thread ? thread.footerHtml() : null;
    let { html, key } = renderCoach(s, canAnalyse, canLookupCloud, canTrain, this.reply?.question ?? null, chips);
    // The cards for other states (a line on the board, Explore) have no questions of their own.
    if (chips && !html.includes('coach-asks')) html = html.replace('<footer class="coach-actions">', (footer) => footer + asks(chips));
    const regraded = s.changed.stamp !== this.stamp && s.changed.plies.includes(s.ply);
    this.stamp = s.changed.stamp;
    if (html === this.lastHtml && !regraded && !moved) return;
    const noteChanged = key.split('|').slice(0, 2).join('|') !== this.lastKey.split('|').slice(0, 2).join('|');
    this.lastHtml = html;
    this.lastKey = key;
    const body = this.el.querySelector('.coach-body');
    const scroll = body && !noteChanged ? body.scrollTop : 0;
    const kept = noteChanged ? undefined : ['[data-train]', '[data-rich-note]'].find((part) => this.el.ownerDocument.activeElement?.matches(part));
    this.swap(html);
    if (kept) this.el.querySelector<HTMLElement>(kept)?.focus({ preventScroll: true });
    const nb = this.el.querySelector('.coach-body');
    if (nb) nb.scrollTop = scroll;
    if (regraded) this.el.querySelector('.coach-head .badge')?.classList.add('is-regraded');
  }
}
