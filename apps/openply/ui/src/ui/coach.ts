import { deeperHtml, missedHtml } from './coachParts';
import { hasExploreLine } from '../logic/exploreLine';
import { renderVariationDock } from './variationDock';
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
import type { CoachAskItem } from './coachChat';
import { classLabel, coachSummaryHtml, resolveClassTokens, spansToHtml } from './format';
import { classBadge, escapeHtml, icons, trickyBadge } from './icons';
import { formatRoute } from '../logic/router';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { renderPrincipleCard, violationsAt } from './principles';
import { renderGradeExplainCard, renderGradeExplainDock } from './reviewPanels';
import { previewSourceLabel, cloudGradeAt, gradeExplainShown, trickyAt, reviewTargets } from '../state/selectors';
import { moveDifficulty, type MoveDifficulty } from '../logic/difficulty';
import { thinkFact } from '../logic/thinkFacts';
import { habitLine } from '../logic/personal';
import './brilliant.css';
import './coachVoice.css';

export type { CoachAskItem };

const MENU_EDGE = 8;
const MENU_GAP = 6;
const MENU_MAX_H = 360;

/** One quiet line after the coach's sentences: how hard the position was, from the stored engine lines. */
export function renderDifficulty(d: MoveDifficulty): string {
  const full = `${d.label}: ${d.detail}`;
  return `<p class="coach-meta" data-tone="${d.tone}" title="${escapeHtml(tr('coach.difficultyHelp', { full }))}"><i class="cm-dot" aria-hidden="true"></i><span class="cm-label">${escapeHtml(d.label)}</span><span class="cm-detail">${escapeHtml(d.detail)}</span></p>`;
}

interface FootBtnOpts {
  primary?: boolean;
  secondary?: boolean;
  ariaLabel?: string;
  title?: string;
  shortcut?: string;
  extra?: string;
}

const footBtn = (action: string, icon: string, label: string, opts: FootBtnOpts = {}) => {
  const cls = ['chip-btn', opts.primary ? 'is-primary-step' : '', opts.secondary ? 'ca-secondary' : ''].filter(Boolean).join(' ');
  const attrs = [
    `data-action="${action}"`,
    opts.ariaLabel ? `aria-label="${escapeHtml(opts.ariaLabel)}"` : '',
    opts.title ? `title="${escapeHtml(opts.title)}"` : '',
    opts.shortcut ? `aria-keyshortcuts="${escapeHtml(opts.shortcut)}"` : '',
    opts.extra ?? '',
  ].filter(Boolean).join(' ');
  return `<button class="${cls}" ${attrs}>${icon}<span class="ca-label">${escapeHtml(label)}</span></button>`;
};

const iconBtn = (action: string, icon: string, label: string, opts: { title?: string; shortcut?: string; extra?: string } = {}) => {
  const attrs = [
    `data-action="${action}"`,
    `aria-label="${escapeHtml(label)}"`,
    `title="${escapeHtml(opts.title ?? label)}"`,
    opts.shortcut ? `aria-keyshortcuts="${escapeHtml(opts.shortcut)}"` : '',
    opts.extra ?? '',
  ].filter(Boolean).join(' ');
  return `<button class="chip-btn is-icon" ${attrs}>${icon}</button>`;
};

interface MenuBtnOpts {
  hint?: string;
  kbd?: string;
  role?: 'menuitem' | 'menuitemcheckbox';
  checked?: boolean;
  active?: boolean;
  shortcut?: string;
  extra?: string;
}

const menuBtn = (attrs: string, icon: string, label: string, opts: MenuBtnOpts = {}) => {
  const role = opts.role ?? 'menuitem';
  const roleAttrs = role === 'menuitemcheckbox' ? `role="menuitemcheckbox" aria-checked="${!!opts.checked}"` : 'role="menuitem"';
  const extra = [
    opts.shortcut ? `aria-keyshortcuts="${escapeHtml(opts.shortcut)}"` : '',
    opts.active ? 'aria-current="true"' : '',
    opts.extra ?? '',
  ].filter(Boolean).join(' ');
  const ico = icon ? `<span class="tm-ico" aria-hidden="true">${icon}</span>` : '';
  const hint = opts.hint ? `<span class="tm-hint">${escapeHtml(opts.hint)}</span>` : '';
  const kbd = opts.kbd ? `<span class="tm-kbd" aria-hidden="true">${escapeHtml(opts.kbd)}</span>` : '';
  return `<button class="tm-item${opts.active ? ' is-active' : ''}" type="button" ${roleAttrs} tabindex="-1" ${attrs}${extra ? ` ${extra}` : ''}>${ico}<span class="tm-text"><span class="tm-label">${escapeHtml(label)}</span>${hint}</span>${kbd}</button>`;
};

/**
 * Settings: one radio per personality, with what it notices and a line in its own words. `group`
 * names the radio group: the Settings screen and the review drawer are in the page together.
 */
export function coachPersonaPicker(current: CoachPersona, group: string): string {
  return `<div class="persona-list" role="radiogroup" aria-label="${escapeHtml(tr('coachVoice.personality'))}">${COACH_PERSONAS.map((id) => `<label>
      <input type="radio" name="coach_persona_${group}" data-action="set" data-key="coach_persona" data-value="${id}" ${id === current ? 'checked' : ''}>
      <span class="set-text"><span class="set-label">${escapeHtml(tr(`coachVoice.${id}.name`))}</span><span class="set-hint">${escapeHtml(tr(`coachVoice.${id}.description`))}</span><q class="set-hint">${escapeHtml(tr(`coachVoice.${id}.preview`))}</q></span>
    </label>`).join('')}</div>`;
}

/**
 * Separate-chat mode (Settings -> Coach AI -> Keep Ask Coach apart): stored answers open inline
 * in `.coach-body`, while the questions live in the card's Ask menu.
 */
function renderSeparateReplies(note: CoachNote, settings: ReviewSettings, open: CoachQuestion | null): { askMenu: string; answer: string } {
  if (!note.replies?.length) return { askMenu: '', answer: '' };
  const shown = note.replies.find((r) => r.question === open);
  const askMenu = note.replies.map((r) => {
    const active = r === shown;
    return menuBtn(
      `data-coach-reply="${r.question}"`,
      active ? icons.check(15) : icons.bulb(15),
      tr(`coachVoice.ask.${r.question}`),
      { active },
    );
  }).join('');
  return {
    askMenu,
    answer: shown ? `<p class="coach-answer">${spansToHtml(shown.answer, note.class, settings)}</p>` : '',
  };
}

/** Combined-chat mode: structured offers/starters/own/earlier rendered into `#coachAskMenu`. */
function renderCombinedAskMenu(items: CoachAskItem[] | null): string {
  if (!items?.length) return '';
  const questions = items.filter((it) => it.kind === 'built' || it.kind === 'ask');
  const extras = items.filter((it) => it.kind === 'own' || it.kind === 'earlier');
  const qHtml = questions.map((it) =>
    menuBtn(
      it.kind === 'built' ? `data-cc-built="${it.index}"` : `data-cc-ask="${it.index}"`,
      '',
      it.label,
    ),
  ).join('');
  const eHtml = extras.map((it) =>
    it.kind === 'own'
      ? menuBtn('data-cc-own', icons.edit(15), it.label)
      : menuBtn('data-cc-earlier', icons.retry(15), it.label),
  ).join('');
  const sep = qHtml && eHtml ? '<div class="cm-sep" role="separator"></div>' : '';
  return qHtml + sep + eHtml;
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

/** The button that opens the details, and the pin that keeps them open. */
function moreRow(s: AppState): string {
  const pinLabel = s.deeperPinned ? tr('coach.unpinDetails') : tr('coach.pinMoreOpenBetweenMoves');
  return `<span class="more-row"><button class="more-btn" data-action="deeper" aria-expanded="${s.deeperOpen}">${s.deeperOpen ? tr('coach.less') : tr('coach.more')}${s.deeperOpen ? icons.chevronUp(14) : icons.chevronDown(14)}</button>`
    + `<button class="more-pin${s.deeperPinned ? ' is-pinned' : ''}" data-action="deeperPin" aria-pressed="${s.deeperPinned}" aria-label="${pinLabel}" title="${pinLabel}">${icons.pin(13)}</button></span>`;
}

interface CoachFooter {
  main?: string;
  askMenu?: string;
  moreMenu?: string;
}

function shell(
  s: AppState,
  cls: string,
  head: string,
  body: string,
  footer: CoachFooter,
  chip = '',
  key = '',
  lead = '',
  dock = '',
): { html: string; key: string } {
  const main = footer.main ?? '';
  const askMenu = footer.askMenu ?? '';
  const moreMenu = footer.moreMenu ?? '';
  const askTrigger = askMenu
    ? `<button class="chip-btn ca-ask" type="button" data-coach-menu="coachAskMenu" aria-haspopup="menu" aria-expanded="false" aria-controls="coachAskMenu" aria-label="${escapeHtml(tr('coach.askLabel'))}" title="${escapeHtml(tr('coach.askLabel'))}">${icons.bulb(14)}<span class="ca-label">${escapeHtml(tr('coach.ask'))}</span>${icons.chevronDown(12)}</button>`
    : '';
  const moreTrigger = moreMenu
    ? `<button class="chip-btn is-icon ca-more" type="button" data-coach-menu="coachMoreMenu" aria-haspopup="menu" aria-expanded="false" aria-controls="coachMoreMenu" aria-label="${escapeHtml(tr('coach.moreActions'))}" title="${escapeHtml(tr('coach.moreActions'))}">${icons.more(16)}</button>`
    : '';
  const menus = askTrigger || moreTrigger ? `<div class="ca-menus">${askTrigger}${moreTrigger}</div>` : '';
  const hasFooter = Boolean(main || menus);
  const footerHtml = hasFooter ? `<footer class="coach-actions"><div class="ca-main">${main}</div>${menus}</footer>` : '';
  // Menus sit outside <article aria-live="polite"> so opening them never triggers live announcements,
  // while staying inside #coach so clicks still bubble to both CoachCard and ReviewApp.
  const popovers = s.coachCollapsed
    ? ''
    : `${askMenu ? `<div id="coachAskMenu" class="coach-menu" popover="manual" role="menu" aria-label="${escapeHtml(tr('coachVoice.askTheCoach'))}" hidden>${askMenu}</div>` : ''}${moreMenu ? `<div id="coachMoreMenu" class="coach-menu" popover="manual" role="menu" aria-label="${escapeHtml(tr('coach.moreActions'))}" hidden>${moreMenu}</div>` : ''}`;
  const html = `<article class="coach-card${s.coachCollapsed ? ' is-collapsed' : ''}" data-cls="${cls}" aria-live="polite" aria-label="${tr('settings.coach')}">
    <header class="coach-head">${avatar(s)}<div class="coach-title">${head}</div>${chip}${collapseBtn(s)}</header>
    ${s.coachCollapsed ? '' : `${lead}<div class="coach-body">${body}</div>${dock}${footerHtml}`}
  </article>${popovers}`;
  return { html, key };
}

/**
 * "Train this position": lives in the More menu before it is clicked, and shows an inline status
 * line inside `.coach-body` once triggered so the footer stays one row and Open exercise is one click away.
 */
function trainHandoff(s: AppState, p: PlyAnalysis, canTrain: boolean): { menu: string; body: string } {
  if (!canTrain || !retryEligible(p.class)) return { menu: '', body: '' };
  const added = s.training[trainingKey(s.gameId, p.ply)];
  if (added === 'busy') {
    return {
      menu: menuBtn(`data-action="addToTraining" data-ply="${p.ply}" data-train aria-disabled="true"`, icons.plus(15), tr('coach.trainAdding')),
      body: `<div class="coach-train-note"><span class="train-status">${escapeHtml(tr('coach.trainAdding'))}</span></div>`,
    };
  }
  if (!added) {
    return {
      menu: menuBtn(`data-action="addToTraining" data-ply="${p.ply}" data-train`, icons.plus(15), tr('coach.trainPosition')),
      body: '',
    };
  }
  if (!added.puzzle_id) {
    return {
      menu: menuBtn('disabled', icons.info(15), tr('coach.trainUnavailable')),
      body: `<div class="coach-train-note"><span class="train-status">${escapeHtml(tr('coach.trainUnavailable'))}</span></div>`,
    };
  }
  const status = added.status === 'already_there' ? tr('coach.trainAlready') : tr('coach.trainAdded');
  const rating = (p.color === 'w' ? s.bundle!.game.white.rating : s.bundle!.game.black.rating) ?? 1500;
  const openAttrs = `data-action="openExercise" data-puzzle="${escapeHtml(added.puzzle_id)}" data-rating="${rating}" data-train`;
  return {
    menu: menuBtn(openAttrs, icons.next(15), tr('coach.trainOpen'), { hint: status }),
    body: `<div class="coach-train-note"><span class="train-status is-done">${icons.check(14)}<span>${escapeHtml(status)}</span></span><button class="link" ${openAttrs}>${escapeHtml(tr('coach.trainOpen'))}</button></div>`,
  };
}

function repertoireCallout(s: AppState, canAnalyse: boolean): string {
  const d = s.bundle?.repertoire_deviation;
  const pos = plyPosition(s);
  if (!s.bundle?.game.user_color || !d || d.deviation_ply !== s.ply || !pos) return '';
  const name = escapeHtml(d.repertoire_name);
  const move = escapeHtml(d.played_san);
  if (d.deviation_by === 'user') {
    const route = formatRoute({ name: 'train', section: 'practice', repertoireId: d.repertoire_id, fen: pos.fen_before });
    const prepared = escapeHtml(d.prepared_moves.map((m) => m.san).join(', '));
    return `<div class="repertoire-note"><span>${tr('coach.repertoire.youLeft', { move: `<b>${move}</b>`, name: `<b>${name}</b>`, prepared: `<b>${prepared}</b>` })}</span>
      <a class="link" href="${escapeHtml(route)}">${tr('coach.repertoire.drill')}</a></div>`;
  }
  const replies = repertoireReplies(s);
  const first = replies[0];
  const choice = replies.length > 1
    ? `<select aria-label="${tr('coach.repertoire.reply')}">${replies.map((r) => `<option value="${escapeHtml(r.uci)}">${escapeHtml(r.san)} · ${tr(r.best ? 'coach.repertoire.engineBest' : 'coach.repertoire.played')}</option>`).join('')}</select>`
    : first ? `<span>${first.best ? tr('coach.repertoire.engineBest') : tr('coach.youPlayed')} <b>${escapeHtml(first.san)}</b></span>` : '';
  const canSave = first || (canAnalyse && destsFor(pos.fen_after).size > 0);
  return `<div class="repertoire-note"><span>${tr('coach.repertoire.opponentLeft', { name: `<b>${name}</b>`, move: `<b>${move}</b>` })}</span>
    ${choice}${canSave ? `<button class="link" data-action="addRepertoireReply" ${s.savingRepertoireReply ? 'disabled' : ''}>${tr(s.savingRepertoireReply ? 'coach.repertoire.saving' : 'coach.repertoire.add')}</button>` : ''}</div>`;
}

export function renderCoach(
  s: AppState,
  canAnalyse = true,
  canLookupCloud = true,
  canTrain = false,
  openReply: CoachQuestion | null = null,
  talk: CoachAskItem[] | null = null,
): { html: string; key: string } {
  if (!s.bundle) return { html: '', key: 'none' };
  // The conversation decides when it has nothing to offer, so every state passes its questions on.
  const combinedAsk = renderCombinedAskMenu(talk);

  if (s.variation?.kind === 'preview') {
    const line = s.variation;
    return shell(
      s,
      'intro',
      `<h2>${tr('coach.line', { label: escapeHtml(line.label) })}</h2>`,
      `<p class="line">${line.sans.map((san, i) => `<span class="${i < line.idx ? 'is-played' : ''}">${escapeHtml(san)}</span>`).join(' ')}</p>`,
      { askMenu: combinedAsk },
      '',
      'preview-line',
    );
  }
  if (s.guess) {
    const preview = guessEvaluation(s);
    const best = preview?.evaluation.lines[0];
    const pick = s.guess.uci;
    const inLines = preview?.evaluation.lines.some((line) => line.uci === pick);
    const message = !pick ? tr('coach.guessPrompt') : best?.uci === pick
      ? tr('coach.youFoundTheTopMove') : inLines ? tr('coach.guessInLines')
        : s.guess.after ? tr('coach.yourMoveWasAnalysed') : tr('coach.yourMoveHasNoPreview');
    const canShowBest = Boolean(pick && best);
    const canAnalyseMove = Boolean(pick && !inLines && !s.guess.after && canAnalyse);
    const analyseLabel = s.searchingPosition ? tr('coach.analysing') : tr('coach.analyseMyMove');
    let main = '';
    let moreMenu = '';
    if (canAnalyseMove) {
      main = footBtn('analyseGuess', icons.play(14), analyseLabel, { primary: true, extra: s.searchingPosition ? 'disabled' : '' });
      if (canShowBest) moreMenu = menuBtn('data-action="previewLine"', icons.play(15), tr('coach.showBestLine'));
    } else if (canShowBest) {
      main = footBtn('previewLine', icons.play(14), tr('coach.showBestLine'), { primary: true });
    }
    return shell(s, 'intro', `<h2>${tr('coach.guessTheMove')}</h2>`, `<p>${message}</p>`, { main, askMenu: combinedAsk, moreMenu }, evalChip(s), 'guess');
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
      { main: footBtn('closeDecisionJournal', icons.close(14), tr('coach.closeJournal')), askMenu: combinedAsk },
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
    const ex = s.explore;
    const status = ex && hasExploreLine(ex)
      ? tr(ex.future?.length ? 'coach.spoilerExploreStep' : 'coach.spoilerExploreReturn')
      : nextPly > total
        ? tn('coach.replayComplete', pickedCount)
        : choice
          ? tr('coach.yourGuessForPlyStep', { nextPly, chosenSan: choice.chosenSan })
          : tr('coach.gradesEvaluationAndResultAre', { nextPly });
    const exKey = ex ? `|ex:${ex.history.length}:${ex.future?.length ?? 0}` : '';
    return shell(
      s,
      'intro',
      `<span class="mode-ico">${icons.eyeOff(20)}</span><h2>${tr('coach.spoilerFreeReplay')}</h2>`,
      `<p>${escapeHtml(status)}</p>`,
      {
        askMenu: combinedAsk,
        main: footBtn('revealSpoilerFree', icons.eye(14), tr('coach.revealGameChoices'), { primary: true }),
        // Keep the full spoiler-warning label intact inside More (bottom controls also carry a 1-click Exit).
        moreMenu: menuBtn('data-action="exitSpoilerFree"', icons.back(15), tr('coach.exit')),
      },
      '',
      `spoiler|${s.ply}|${pickedCount}|${choice?.chosenUci ?? ''}${exKey}`,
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
      let main = '';
      let moreMenu = '';
      if (r.status === 'try') {
        body = `<p>${tr('coach.youPlayed')} <span class="sp sp-move">${escapeHtml(p.san)}</span>${tr('coach.retryPrompt', { value: escapeHtml(resolveClassTokens('{a:class}', p.class, s.settings)), side })}</p>`;
        body += `<p class="hint">${practicePrompt(p)}</p>`;
        if (r.hintShown) {
          body += `<p class="hint">${tr('coach.hintSquare', { value: escapeHtml(p.best_uci?.slice(0, 2) ?? '') })}</p>`;
          main = footBtn('retryReveal', icons.eye(14), tr('coach.showSolution'), { primary: true })
            + footBtn('endRetry', icons.close(14), tr('coach.cancel'), { secondary: true, ariaLabel: tr('coach.cancel'), title: tr('coach.cancel') });
        } else {
          main = footBtn('retryHint', icons.bulb(14), tr('coach.hint'), { primary: true })
            + footBtn('endRetry', icons.close(14), tr('coach.cancel'), { secondary: true, ariaLabel: tr('coach.cancel'), title: tr('coach.cancel') });
        }
      } else if (r.status === 'wrong') {
        body = `<p class="is-wrong">${escapeHtml(retryFeedback(pos, r.lastWrong))}</p>${r.hintShown ? `<p class="hint">${tr('coach.hintLookAtThePiece')} <span class="sp sp-square">${escapeHtml(p.best_uci?.slice(0, 2) ?? '')}</span>.</p>` : ''}`;
        main = `${r.hintShown ? '' : footBtn('retryHint', icons.bulb(14), tr('coach.hint'), { primary: true })}${r.attempts >= 2 || r.hintShown ? footBtn('retryReveal', icons.eye(14), tr('coach.showSolution'), { primary: r.hintShown }) : ''}${footBtn('endRetry', icons.close(14), tr('coach.cancel'), { secondary: true, ariaLabel: tr('coach.cancel'), title: tr('coach.cancel') })}`;
      } else if (r.status === 'solved') {
        const exact = r.solvedWith === p.best_uci;
        body = `<p class="is-solved">${tr('coach.adjustedAccuracy', { value: exact ? tr('coach.thatIsTheBestMove') : tr('coach.aGoodAlternativeAboutAs') })}</p>`;
        main = footBtn('endRetry', icons.check(14), tr('coach.continue'), { primary: true });
      } else {
        body = `<p>${tr('coach.theBestMoveWas')} <span class="sp sp-move" data-hover-uci="${escapeHtml(p.best_uci ?? '')}" tabindex="0">${escapeHtml(bestSan)}</span>.</p>`;
        main = footBtn('endRetry', icons.check(14), tr('coach.done'), { primary: true });
      }
      if (r.status === 'solved' || r.status === 'revealed') {
        const handoff = hasEngineAnalysis(s.bundle) ? trainHandoff(s, p, canTrain) : { menu: '', body: '' };
        if (handoff.body) body += handoff.body;
        const plan = practicePlan(s.bundle, s.retried);
        const current = plan.remaining.findIndex((move) => move.ply === p.ply);
        const next = plan.remaining[current + 1];
        if (plan.total) body += `<p class="muted small">${tr('summary.practiceSolved', { solved: plan.solved, total: plan.total })}</p>`;
        if (next) {
          main += footBtn('practiceMove', icons.retry(14), tr('coach.nextRetry'), {
            secondary: true,
            ariaLabel: tr('coach.nextRetry'),
            title: tr('coach.nextRetry'),
            extra: `data-ply="${next.ply}"`,
          });
        }
        moreMenu = [
          handoff.menu,
          menuBtn('data-action="studyLines"', icons.gitBranch(15), tr('coach.studyLines')),
          menuBtn('data-action="startExplore"', icons.explore(15), tr('coach.explore'), { kbd: 'E', shortcut: 'E' }),
        ].filter(Boolean).join('');
      }
      return shell(
        s,
        r.status === 'solved' ? 'best' : p.class,
        `<span class="mode-ico">${icons.retry(20)}</span><h2>${r.status === 'solved' ? tr('coach.wellFound') : tr('coach.findABetterMove')}</h2>`,
        body,
        { main, askMenu: combinedAsk, moreMenu },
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
    return shell(
      s,
      p.class,
      `${classBadge(p.class, 24, classLabel(s.settings, p.class))}<h2>${tr('coach.classification', { san: escapeHtml(p.san), value: escapeHtml(classLabel(s.settings, p.class).toLowerCase()) })}</h2>`,
      `<p class="variation-label"><span class="tag">${tr('coach.localAnalysisPending', { source: previewSourceLabel(cloudGrade.source) })}</span></p>`,
      {
        main: footBtn('startExplore', icons.explore(14), tr('coach.explore'), { primary: true, title: tr('coach.exploreTitle'), shortcut: 'E' }),
        askMenu: combinedAsk,
      },
      evalChip(s),
      `cloud|${s.ply}|${p.class}|${cloudGrade.confirmed}|${cloudGrade.source}`,
    );
  }
  if (!hasEngineAnalysis(s.bundle) && !s.explore) {
    const playable = destsFor(fenAtPly(s, s.ply)).size > 0;
    const candidates: { action: string; icon14: string; icon15: string; label: string; disabled?: boolean }[] = [];
    if (canAnalyse && playable && !s.positionPreviews[s.ply]) {
      candidates.push({
        action: 'analyseReviewPosition',
        icon14: icons.play(14),
        icon15: icons.play(15),
        label: s.searchingPosition ? tr('coach.analysing') : tr('coach.analyseThisPositionFirst'),
        disabled: s.searchingPosition,
      });
    }
    if (playable) {
      candidates.push({ action: 'guess', icon14: icons.explore(14), icon15: icons.explore(15), label: tr('coach.guessTheMove') });
    }
    if (canLookupCloud && s.settings.cloud_evals) {
      candidates.push({
        action: 'firstUncovered',
        icon14: icons.next(14),
        icon15: icons.next(15),
        label: s.checkingCoverage ? tr('coach.checkingPositions') : tr('coach.firstPositionWithoutAnEval'),
        disabled: s.checkingCoverage,
      });
    }
    const [first, ...rest] = candidates;
    const main = first ? footBtn(first.action, first.icon14, first.label, { primary: true, extra: first.disabled ? 'disabled' : '' }) : '';
    const moreMenu = rest.map((c) => menuBtn(`data-action="${c.action}"${c.disabled ? ' disabled' : ''}`, c.icon15, c.label)).join('');
    return shell(
      s,
      'intro',
      `<h2>${tr('coach.noEngineAnalysisYet')}</h2>`,
      `<p>${tr('coach.gradesPending')}</p>`,
      { main, askMenu: combinedAsk, moreMenu },
      evalChip(s),
      'unanalysed',
    );
  }

  if (s.explore) {
    const ex = s.explore;
    const f = ex.feedback;
    // Pin board already lives in the top bar (and narrow top-bar More menu) with Pin/Unpin state.
    const main = footBtn('exitExplore', icons.back(14), tr('coach.backToReview'), { primary: true })
      + iconBtn('exploreUndo', icons.prev(14), tr('coach.undo'), { extra: ex.history.length <= 1 ? 'disabled' : '' })
      + iconBtn('toggleVariationLines', icons.cpu(14), tr('coach.engineLines'), { extra: `aria-pressed="${s.variationLines.on}"` })
      + (hasExploreLine(ex) ? iconBtn('saveExploreBranch', icons.gitBranch(14), tr('coach.saveBranch')) : '');
    // A card without room for a fixed strip has it above the text, where it scrolls along.
    const strip = renderVariationDock(s);
    const dock = s.layout.moves > 0 ? strip : '';
    const top = dock ? '' : strip;
    const key = `explore|${ex.history.length}:${f?.uci ?? ''}|${f?.status ?? 'root'}|${f?.analysis?.class ?? 'none'}|${f?.message ?? ''}`;
    if (!f) {
      return shell(
        s,
        'explore',
        `<span class="mode-ico">${icons.explore(20)}</span><h2>${tr('coach.explore')}</h2>`,
        `${top}<p>${tr('coach.freeBoardFromThisPosition')} <kbd>Esc</kbd> ${tr('coach.returnsToTheReview')}</p>`,
        { main, askMenu: combinedAsk },
        '',
        key,
        '',
        dock,
      );
    }
    const tag = `<p class="variation-label"><span class="tag">${tr('coach.branchMainlineUnchanged')}</span></p>`;
    if (f.status !== 'ready') {
      return shell(
        s,
        'explore',
        `<span class="mode-ico">${icons.explore(20)}</span><h2>${tr('coach.branch', { san: escapeHtml(f.san) })}</h2>`,
        `${top}${tag}<p${f.status === 'unavailable' ? ' class="is-wrong"' : ''}>${escapeHtml(f.message ?? '')}</p>`,
        { main, askMenu: combinedAsk },
        evalChip(s),
        key,
        '',
        dock,
      );
    }
    const p = f.analysis;
    const note = f.note;
    const head = p && note
      ? `${classBadge(p.class, 24, classLabel(s.settings, p.class))}<h2>${spansToHtml(note.headline, p.class, s.settings)}</h2>`
      : `<span class="mode-ico">${icons.explore(20)}</span><h2>${tr('coach.branch', { san: escapeHtml(f.san) })}</h2>`;
    const parts = [top, tag];
    if (f.message) parts.push(`<p>${escapeHtml(f.message)}</p>`);
    if (p && note) {
      if (note.why.length) parts.push(`<p class="why">${spansToHtml(note.why, p.class, s.settings)}</p>`);
      if (note.missed?.length && p.best_class === 'great') parts.push(missedHtml(s.settings, note));
      if (note.better.length) parts.push(`<p class="better">${spansToHtml(note.better, p.class, s.settings)}</p>`);
      if (note.aside?.length) parts.push(`<p class="aside">${spansToHtml(note.aside, p.class, s.settings)}</p>`);
      const roomy = s.layout.moves > 0;
      if (note.deeper.length && !roomy) parts.push(`<div class="coach-disclosures">${moreRow(s)}</div>`);
      if (note.deeper.length && (roomy || s.deeperOpen)) parts.push(deeperHtml(s.settings, p, note));
    }
    return shell(s, p?.class ?? 'explore', head, parts.join(''), { main, askMenu: combinedAsk }, evalChip(s), key, '', dock);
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
      {
        main: targets.length ? footBtn('nextKey', icons.keyNext(14), tr('coach.firstKeyMove'), { primary: true }) : '',
        askMenu: combinedAsk,
      },
      '',
      'intro',
    );
  }

  return renderNote(s, p, note, null, canAnalyse, canTrain, openReply, talk);
}

/**
 * The coach's card for one graded move. `cloud` is set for a provisional Lichess cloud grade: the
 * same card, tagged as pending, without the pieces that need the local engine's stored lines.
 */
function renderNote(
  s: AppState,
  p: PlyAnalysis,
  note: CoachNote,
  cloud: CloudGrade | null,
  canAnalyse: boolean,
  canTrain: boolean,
  openReply: CoachQuestion | null,
  talk: CoachAskItem[] | null,
): { html: string; key: string } {
  const bundle = s.bundle!;
  const local = !cloud;
  // The badge is the shortest way to "Why this grade?" (it toggles the same card).
  const badge = `<button class="badge-btn" data-action="toggleGradeExplain" aria-expanded="${gradeExplainShown(s)}" aria-label="${tr('coach.classExplanationLabel', { value: escapeHtml(classLabel(s.settings, p.class)) })}" title="${tr('coach.explainGrade')}">${classBadge(p.class, 24, classLabel(s.settings, p.class))}</button>`;
  const head = `${badge}<h2>${spansToHtml(note.headline, p.class, s.settings)}</h2>`;
  const chip = evalChip(s);
  const combinedAsk = renderCombinedAskMenu(talk);
  const gradeChange = s.gradeChanges[p.ply];
  const explainBtn =
    `<button class="more-btn" data-action="toggleGradeExplain" aria-expanded="${gradeExplainShown(s)}">${tr('coach.whyThisGrade', { value: p.boundary ? tr('coach.borderline') : '', value2: gradeChange ? tr('coach.updatedAtD', { toDepth: gradeChange.toDepth }) : '', value3: gradeExplainShown(s) ? icons.chevronUp(14) : icons.chevronDown(14) })}</button>`;
  // With the move list in its own column the card has room: the details always show, and the grade
  // explanation is docked under the scrolling text, so it stays in place from move to move.
  const roomy = s.layout.moves > 0;
  const dock = roomy ? renderGradeExplainDock(s, explainBtn) : '';

  if (s.variation) {
    const v = s.variation;
    const total = v.ucis.length;
    const progress = total > 0 ? `<span class="muted">${Math.min(v.idx, total)}/${total}</span>` : '';
    return shell(
      s,
      p.class,
      head,
      `<p class="variation-label"><span class="tag">${escapeHtml(v.label)}</span> ${progress}</p><p>${spansToHtml(v.note, p.class, s.settings)}</p>${v.sans.length ? `<p class="line">${v.sans.map((x, i) => `<span class="${i < v.idx ? 'is-played' : ''}">${escapeHtml(x)}</span>`).join(' ')}</p>` : ''}`,
      {
        main: footBtn('toggleShow', icons.eye(14), tr('coach.hide'), { primary: true, title: tr('coach.hideTitle'), shortcut: 'Space' })
          + iconBtn('startExplore', icons.explore(14), tr('coach.exploreTitle'), { shortcut: 'E' }),
        askMenu: combinedAsk,
      },
      chip,
      `variation|${p.ply}|${v.label}|${Math.min(v.idx, total)}|${roomy ? 'dock' : ''}${gradeExplainShown(s)}`,
      '',
      dock,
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
    parts.push(missedHtml(s.settings, note));
  }
  if (note.better.length && !rich.body) parts.push(`<p class="better">${spansToHtml(note.better, p.class, s.settings)}</p>`);
  if (rich.footer) parts.push(rich.footer);
  const principle = renderPrincipleCard(violationsAt(bundle.principles, p.ply), !!s.expanded['principleCard']);
  // The lesson follows the coach's main sentences and scrolls with them so the card keeps its height.
  if (principle) parts.push(principle);
  if (note.aside?.length) parts.push(`<p class="aside">${spansToHtml(note.aside, p.class, s.settings)}</p>`);

  const separate = talk === null ? renderSeparateReplies(note, s.settings, openReply) : { askMenu: '', answer: '' };
  if (separate.answer) parts.push(separate.answer);

  const hasBest = Boolean(p.best_uci && p.best_uci !== p.uci);
  const canStudy = Boolean(hasBest && effectivePlyPosition(s));
  if (canStudy) {
    const reply = effectivePlyPosition(s, p.ply + 1);
    const line = reply?.lines[0];
    const response = reply && line ? playUci(reply.fen_before, line.uci)?.move.san : null;
    if (response && !tricky && retryEligible(p.class)) {
      parts.push(`<p class="coach-reply-hint">${tr('coach.afterCheckTheReply', { san: escapeHtml(p.san) })} <b>${escapeHtml(response)}</b>.</p>`);
    }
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
  // A cloud grade has no stored analysis to build a drill from.
  const handoff = local ? trainHandoff(s, p, canTrain) : { menu: '', body: '' };
  if (handoff.body) parts.push(handoff.body);

  // How hard the position was: a footnote after the coach's own words, so it never pushes them
  // out of a short card.
  const difficulty = moveDifficulty(p, effectivePlyPosition(s, p.ply));
  if (difficulty) parts.push(renderDifficulty(difficulty));

  const deeperShown = roomy || s.deeperOpen;
  // Share one compact row between More/Pin and Why this grade? so utility links don't stack.
  const disclosures: string[] = [];
  if (note.deeper.length && !roomy) {
    disclosures.push(moreRow(s));
  }
  if (!roomy) {
    disclosures.push(explainBtn);
    parts.push(`<div class="coach-disclosures">${disclosures.join('')}</div>`);
  }
  if (note.deeper.length && deeperShown) {
    parts.push(deeperHtml(s.settings, p, note));
  }
  if (!roomy && gradeExplainShown(s)) {
    parts.push(renderGradeExplainCard(s));
  }

  // Footer left: at most one labeled primary step + Best (on mistakes) + icon-only Show.
  const hasContinuation = Boolean(effectivePlyPosition(s, s.ply) && effectivePlyPosition(s, s.ply + 1)?.lines[0]?.pv.length);
  const hasRetry = canRetry(s) && retryEligible(p.class);
  let main = '';
  let exploreInMain = false;
  if (hasRetry) {
    main += footBtn('retry', icons.retry(14), tr('coach.retry'), {
      primary: true,
      ariaLabel: tr('coach.retryLabel'),
      title: tr('coach.retryTitle'),
      shortcut: 'R',
    });
    if (hasBest) {
      main += footBtn('best', icons.star(14), tr('class.best'), {
        secondary: true,
        ariaLabel: tr('class.best'),
        title: tr('coach.bestTitle'),
        shortcut: 'B',
      });
    }
    if (hasContinuation) {
      main += iconBtn('toggleShow', icons.eye(14), tr('coach.showTitle'), { shortcut: 'Space' });
    }
  } else if (hasBest) {
    main += footBtn('best', icons.star(14), tr('class.best'), {
      primary: true,
      ariaLabel: tr('class.best'),
      title: tr('coach.bestTitle'),
      shortcut: 'B',
    });
    if (hasContinuation) {
      main += iconBtn('toggleShow', icons.eye(14), tr('coach.showTitle'), { shortcut: 'Space' });
    }
  } else if (hasContinuation) {
    main += footBtn('toggleShow', icons.eye(14), tr('coach.show'), {
      primary: true,
      title: tr('coach.showTitle'),
      shortcut: 'Space',
    });
  } else {
    exploreInMain = true;
    main += footBtn('startExplore', icons.explore(14), tr('coach.explore'), {
      primary: true,
      title: tr('coach.exploreTitle'),
      shortcut: 'E',
    });
  }

  // Overflow menu: tactical visual proofs, Train handoff, Study lines, Why not, Explore.
  // Why not stays reachable here too because #reviewTools hides on short stacked screens while talking.
  const moreParts: string[] = [];
  if (note.buttons.length) {
    const visuals = note.buttons.map((b, i) =>
      menuBtn(`data-action="visual" data-index="${i}"`, b.action === 'show_idea' ? icons.bulb(15) : icons.crosshair(15), b.label),
    ).join('');
    moreParts.push(`<div role="group" aria-labelledby="cmBoardHead"><div id="cmBoardHead" class="cm-heading">${escapeHtml(tr('coach.onTheBoard'))}</div>${visuals}</div>`);
  }
  const restItems = [
    handoff.menu,
    canStudy ? menuBtn('data-action="studyLines"', icons.gitBranch(15), tr('coach.studyPlayedAndBestLines')) : '',
    menuBtn('data-action="openWhyNot"', icons.info(15), tr('coach.whyNot'), {
      role: 'menuitemcheckbox',
      checked: !!s.whyNot,
      hint: tr('coach.whyNotHelp'),
    }),
    !exploreInMain ? menuBtn('data-action="startExplore"', icons.explore(15), tr('coach.explore'), { kbd: 'E', shortcut: 'E' }) : '',
  ].filter(Boolean);
  if (moreParts.length && restItems.length) moreParts.push('<div class="cm-sep" role="separator"></div>');
  moreParts.push(...restItems);

  const askMenu = talk === null ? separate.askMenu : combinedAsk;
  return shell(
    s,
    p.class,
    head,
    parts.join(''),
    { main, askMenu, moreMenu: moreParts.join('') },
    chip,
    `note|${p.ply}|${s.personal?.loadedAt ?? ''}|${s.settings.risky_layer ? 'r' : ''}|${deeperShown}|${s.deeperPinned}|${roomy ? 'dock' : ''}${gradeExplainShown(s)}|${gradeChange?.toClass ?? ''}|${p.boundary ? 'b' : ''}|${cloud ? `cloud:${p.class}:${cloud.confirmed}:${cloud.source}` : ''}`,
    '',
    dock,
  );
}

/** The conversation the card takes in. The card only gives it room; the drawer runs it. */
export interface CoachThread {
  readonly root: HTMLElement;
  askItems(): CoachAskItem[];
  pick(target: HTMLElement): void;
}

const replyKey = (s: AppState): string => `${s.gameId}|${s.ply}`;

/** Place a top-layer popover menu anchored to its trigger, flipping above/below and clamping to viewport. */
function positionMenu(menu: HTMLElement, trigger: HTMLElement): void {
  const doc = menu.ownerDocument;
  const viewW = doc.documentElement.clientWidth;
  const viewH = doc.documentElement.clientHeight;
  const trRect = trigger.getBoundingClientRect();
  const availBelow = Math.max(0, viewH - trRect.bottom - MENU_EDGE - MENU_GAP);
  const availAbove = Math.max(0, trRect.top - MENU_EDGE - MENU_GAP);
  // Measure unconstrained height first so short menus open below when they fit.
  menu.style.maxHeight = `${MENU_MAX_H}px`;
  const naturalH = menu.scrollHeight;
  const openBelow = naturalH <= availBelow || availBelow >= availAbove;
  const chosenAvail = openBelow ? availBelow : availAbove;
  const maxH = Math.max(120, Math.min(MENU_MAX_H, chosenAvail));
  menu.style.maxHeight = `${Math.floor(maxH)}px`;
  const rect = menu.getBoundingClientRect();
  const top = openBelow
    ? Math.min(trRect.bottom + MENU_GAP, viewH - rect.height - MENU_EDGE)
    : Math.max(MENU_EDGE, trRect.top - MENU_GAP - rect.height);
  const left = Math.max(MENU_EDGE, Math.min(trRect.right - rect.width, viewW - rect.width - MENU_EDGE));
  menu.style.left = `${Math.round(left)}px`;
  menu.style.top = `${Math.round(Math.max(MENU_EDGE, top))}px`;
}

/**
 * Coach card host: swaps the markup when it changes, keeps an active inline conversation mounted,
 * and manages the top-layer Ask and More popover menus with keyboard navigation and focus return.
 */
export class CoachCard {
  private lastHtml = '';
  private lastKey = '';
  private stamp = 0;
  /** The question the reader opened (separate-chat mode), for one move of one game. */
  private reply: { at: string; question: CoachQuestion } | null = null;
  private last: Parameters<CoachCard['update']> | null = null;
  private thread: CoachThread | null = null;
  private openMenuId: string | null = null;
  private menuAbort: AbortController | null = null;
  private trainKeyboard = false;
  private trainSawBusy = false;
  private pendingStateFocus = false;

  constructor(private readonly el: HTMLElement) {
    el.addEventListener('click', (e) => {
      const target = e.target as HTMLElement;
      const trigger = target.closest<HTMLElement>('[data-coach-menu]');
      if (trigger) {
        const id = trigger.dataset['coachMenu'];
        if (!id) return;
        if (this.openMenuId === id) this.closeMenus(false);
        else this.openMenu(id, e.detail === 0 ? 'first' : 'none');
        return;
      }

      const menuItem = target.closest<HTMLElement>('.coach-menu .tm-item');
      if (menuItem) {
        if ((menuItem as HTMLButtonElement).disabled || menuItem.getAttribute('aria-disabled') === 'true') {
          e.stopPropagation();
          return;
        }
        const byKeyboard = e.detail === 0;
        const action = menuItem.dataset['action'];
        if (menuItem.matches('[data-cc-built], [data-cc-ask], [data-cc-own], [data-cc-earlier]')) {
          this.closeMenus(false);
          this.thread?.pick(menuItem);
          return;
        }
        const question = menuItem.dataset['coachReply'] as CoachQuestion | undefined;
        if (question && this.last) {
          this.closeMenus(false);
          const at = replyKey(this.last[0]);
          const open = this.reply?.at === at && this.reply.question === question;
          this.reply = open ? null : { at, question };
          this.update(...this.last);
          this.el.querySelector<HTMLElement>('[data-coach-menu="coachAskMenu"]')?.focus({ preventScroll: true });
          this.el.querySelector('.coach-answer')?.scrollIntoView({ block: 'nearest' });
          return;
        }
        if (action === 'studyLines') {
          // Focus the More trigger BEFORE bubbling so openLineStudy captures it as the dialog opener.
          this.closeMenus(true);
          return;
        }
        if (action === 'addToTraining') {
          this.trainKeyboard = byKeyboard;
          this.trainSawBusy = false;
          this.closeMenus(byKeyboard);
          return;
        }
        if (action === 'openWhyNot') {
          this.closeMenus(byKeyboard);
          if (byKeyboard) {
            this.el.ownerDocument.defaultView?.requestAnimationFrame(() => {
              this.el.ownerDocument.querySelector<HTMLElement>('#whyNotInput')?.focus({ preventScroll: true });
            });
          }
          return;
        }
        if (byKeyboard) this.pendingStateFocus = true;
        this.closeMenus(byKeyboard);
        return;
      }

      // Forward clicks on chips inside the inline conversation only when outside its own root.
      if (this.thread && !e.composedPath().includes(this.thread.root)) this.thread.pick(target);
    });

    el.addEventListener('keydown', (e) => {
      const trigger = (e.target as HTMLElement | null)?.closest<HTMLElement>('[data-coach-menu]');
      if (!trigger || this.openMenuId) return;
      const id = trigger.dataset['coachMenu'];
      if (!id) return;
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        e.stopPropagation();
        this.openMenu(id, e.key === 'ArrowUp' ? 'last' : 'first');
      }
    });
  }

  /** Close any open coach popover menu; refocus returns focus to its trigger when still mounted. */
  closeMenus(refocus = false): void {
    const id = this.openMenuId;
    if (!id) return;
    this.openMenuId = null;
    this.menuAbort?.abort();
    this.menuAbort = null;
    const menu = this.el.querySelector<HTMLElement>(`#${id}`);
    const trigger = this.el.querySelector<HTMLElement>(`[data-coach-menu="${id}"]`);
    if (menu) {
      if (typeof menu.hidePopover === 'function' && menu.matches(':popover-open')) menu.hidePopover();
      menu.hidden = true;
    }
    trigger?.setAttribute('aria-expanded', 'false');
    if (refocus && trigger?.isConnected) trigger.focus({ preventScroll: true });
  }

  private openMenu(id: string, focusMode: 'first' | 'last' | 'none'): void {
    this.closeMenus(false);
    // Keep only one menu open across the Review rail and top bar.
    this.el.closest('.app')?.querySelectorAll<HTMLDetailsElement>('details.tools-more[open]').forEach((d) => { d.open = false; });
    const menu = this.el.querySelector<HTMLElement>(`#${id}`);
    const trigger = this.el.querySelector<HTMLElement>(`[data-coach-menu="${id}"]`);
    if (!menu || !trigger) return;
    menu.hidden = false;
    if (typeof menu.showPopover === 'function' && !menu.matches(':popover-open')) menu.showPopover();
    trigger.setAttribute('aria-expanded', 'true');
    this.openMenuId = id;
    positionMenu(menu, trigger);

    const enabledItems = () => [...menu.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]:not(:disabled)')];
    if (focusMode !== 'none') {
      const items = enabledItems();
      const target = focusMode === 'last' ? items[items.length - 1] : items[0];
      target?.focus({ preventScroll: true });
    }

    const doc = this.el.ownerDocument;
    const win = doc.defaultView;
    const abort = new AbortController();
    const { signal } = abort;
    this.menuAbort = abort;

    // Capture before ReviewApp's global shortcuts so arrows/Space/letters never fire behind the menu.
    doc.addEventListener('keydown', (e) => {
      if (this.openMenuId !== id) return;
      const items = enabledItems();
      const at = items.indexOf(doc.activeElement as HTMLButtonElement);
      const focusAt = (i: number) => items[(i + items.length) % items.length]?.focus({ preventScroll: true });
      if (e.key === 'ArrowDown') {
        if (items.length) focusAt(at < 0 ? 0 : at + 1);
      } else if (e.key === 'ArrowUp') {
        if (items.length) focusAt(at < 0 ? items.length - 1 : at - 1);
      } else if (e.key === 'Home') {
        if (items.length) focusAt(0);
      } else if (e.key === 'End') {
        if (items.length) focusAt(items.length - 1);
      } else if (e.key === 'Escape') {
        this.closeMenus(true);
      } else if (e.key === 'Tab') {
        // Close without preventDefault so sequential keyboard navigation continues naturally.
        this.closeMenus(false);
        return;
      } else if (e.key === 'Enter' || e.key === ' ' || e.key === 'Spacebar') {
        // Let the native button click fire once without bubbling to Review's Space shortcut.
        e.stopPropagation();
        return;
      } else {
        e.stopPropagation();
        return;
      }
      e.preventDefault();
      e.stopPropagation();
    }, { capture: true, signal });

    doc.addEventListener('pointerdown', (e) => {
      const t = e.target as Node | null;
      if (t && (menu.contains(t) || trigger.contains(t))) return;
      this.closeMenus(false);
    }, { capture: true, signal });

    doc.addEventListener('scroll', (e) => {
      // Only a scroll that carries the trigger away leaves the menu behind; its own list or the note may scroll.
      if (e.target instanceof Node && !e.target.contains(trigger)) return;
      this.closeMenus(menu.contains(doc.activeElement));
    }, { capture: true, signal });

    if (win) {
      win.addEventListener('resize', () => this.closeMenus(menu.contains(doc.activeElement)), { signal });
      for (const evt of ['blur', 'hashchange']) {
        win.addEventListener(evt, () => this.closeMenus(false), { signal });
      }
    }
  }

  /** Swap the card and its sibling popover menus around an active conversation without detaching it. */
  private swap(html: string): void {
    this.closeMenus(false);
    const root = this.thread?.root;
    const card = this.el.querySelector<HTMLElement>('.coach-card');
    const body = card?.querySelector<HTMLElement>(':scope > .coach-body');
    if (!root) {
      this.el.innerHTML = html;
      return;
    }
    const parts = this.el.ownerDocument.createElement('template');
    parts.innerHTML = html;
    const nextCard = parts.content.querySelector<HTMLElement>('.coach-card');
    const nextMenus = [...parts.content.querySelectorAll<HTMLElement>('.coach-menu')];
    const nextBody = nextCard?.querySelector<HTMLElement>(':scope > .coach-body');
    if (nextBody) {
      const note = this.el.ownerDocument.createElement('div');
      note.className = 'coach-note';
      note.append(...nextBody.childNodes);
      nextBody.append(note);
    }
    if (!card || !body?.contains(root) || !nextCard || !nextBody) {
      this.el.replaceChildren(...(nextCard ? [nextCard] : []), ...nextMenus);
      nextBody?.append(root);
      return;
    }
    for (const oldMenu of [...this.el.querySelectorAll(':scope > .coach-menu')]) oldMenu.remove();
    for (const { name, value } of nextCard.attributes) card.setAttribute(name, value);
    for (const child of [...card.children]) if (child !== body) child.remove();
    body.querySelector('.coach-note')?.replaceWith(nextBody.firstElementChild!);
    const siblings = [...nextCard.children];
    const at = siblings.indexOf(nextBody);
    body.before(...siblings.slice(0, at));
    body.after(...siblings.slice(at + 1));
    card.after(...nextMenus);
  }

  update(s: AppState, canAnalyse: boolean, canLookupCloud: boolean, canTrain: boolean, thread: CoachThread | null = null): void {
    this.last = [s, canAnalyse, canLookupCloud, canTrain, thread];
    const moved = this.thread !== thread || (!!thread && !s.coachCollapsed && !this.el.contains(thread.root));
    this.thread = thread;
    if (this.reply && this.reply.at !== replyKey(s)) this.reply = null;
    const askItems = thread ? thread.askItems() : null;
    const { html, key } = renderCoach(s, canAnalyse, canLookupCloud, canTrain, this.reply?.question ?? null, askItems);
    const regraded = s.changed.stamp !== this.stamp && s.changed.plies.includes(s.ply);
    this.stamp = s.changed.stamp;
    if (html === this.lastHtml && !regraded && !moved) return;
    const noteChanged = key.split('|').slice(0, 2).join('|') !== this.lastKey.split('|').slice(0, 2).join('|');
    if (noteChanged) {
      this.trainKeyboard = false;
      this.trainSawBusy = false;
    }
    this.lastHtml = html;
    this.lastKey = key;
    const body = this.el.querySelector('.coach-body');
    const scroll = body && !noteChanged ? body.scrollTop : 0;
    const active = this.el.ownerDocument.activeElement;
    let restore: string | null = null;
    if (active instanceof HTMLElement && this.el.contains(active)) {
      const action = active.dataset['action'];
      if (action === 'exploreStep' && active.dataset['index'] != null) {
        restore = `[data-action="exploreStep"][data-index="${active.dataset['index']}"]`;
      } else if (action === 'exploreUndo' || action === 'toggleVariationLines') {
        restore = `[data-action="${action}"]`;
      } else if (action === 'exploreLine') {
        // The line now starts elsewhere: go on from the move it was played up to.
        restore = '.vd-moves [aria-current]';
      } else if (!noteChanged) {
        const kept = ['[data-train]', '[data-rich-note]'].find((part) => active.matches(part));
        if (kept) restore = `.coach-body ${kept}`;
      }
    }
    // A rewritten note or a deeper grade of the same move must not shut a menu that is being read.
    const menu = noteChanged ? null : this.openMenuId;
    const label = menu ? this.el.ownerDocument.activeElement?.closest('.coach-menu .tm-item')?.textContent : null;
    this.swap(html);
    if (menu) {
      this.openMenu(menu, 'none');
      if (label != null) {
        const items = [...this.el.querySelectorAll<HTMLElement>(`#${menu} .tm-item`)];
        (items.find((item) => item.textContent === label) ?? items[0])?.focus({ preventScroll: true });
      }
    }
    if (this.pendingStateFocus) {
      this.pendingStateFocus = false;
      const fallback = noteChanged
        ? '.coach-actions .is-primary-step, .coach-actions button'
        : '[data-coach-menu="coachMoreMenu"], .coach-actions button';
      this.el.querySelector<HTMLElement>(fallback)?.focus({ preventScroll: true });
    } else if (this.trainKeyboard && !noteChanged) {
      const trainState = s.training[trainingKey(s.gameId, s.ply)];
      if (trainState === 'busy') {
        this.trainSawBusy = true;
        this.el.querySelector<HTMLElement>('[data-coach-menu="coachMoreMenu"]')?.focus({ preventScroll: true });
      } else if (trainState || this.trainSawBusy) {
        this.trainKeyboard = false;
        this.trainSawBusy = false;
        const target = this.el.querySelector<HTMLElement>('.coach-train-note [data-action="openExercise"][data-train]')
          ?? this.el.querySelector<HTMLElement>('[data-coach-menu="coachMoreMenu"]');
        target?.focus({ preventScroll: true });
      }
    } else if (restore) {
      const target = this.el.querySelector<HTMLElement>(restore);
      if (target && !(target as HTMLButtonElement).disabled) {
        target.focus({ preventScroll: true });
      } else if (restore === '[data-action="exploreUndo"]') {
        this.el.querySelector<HTMLElement>('.coach-actions button:not(:disabled)')?.focus({ preventScroll: true });
      }
    }
    const step = this.el.querySelector<HTMLElement>('.vd-moves [aria-current]');
    // Sideways only: the row keeps the current move in view and nothing else scrolls.
    if (step?.parentElement) step.parentElement.scrollLeft = step.offsetLeft - step.parentElement.clientWidth / 2;
    const nb = this.el.querySelector('.coach-body');
    if (nb) nb.scrollTop = scroll;
    if (regraded) this.el.querySelector('.coach-head .badge')?.classList.add('is-regraded');
  }
}
