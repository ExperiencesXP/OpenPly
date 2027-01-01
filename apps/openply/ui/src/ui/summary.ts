import { documentLanguage, formatDecimal, t as tr, tn } from '../i18n';
import {
  MOVE_CLASSES,
  type Color,
  type ErrorCause,
  type MoveClass,
  type Phase,
  type PlyAnalysis,
  type SideAccuracy,
} from '../data/types';
import { playUci } from '../data/chessutil';
import { describeTimeControl, formatClock, hasClockData, timeCard } from '../logic/clock';
import {
  classCounts,
  conversion,
  errorCauses,
  gradeFromAccuracy,
  keyMoments,
  openingReport,
  phaseOfSide,
  tactics,
} from '../logic/insights';
import { errorCauseLabel } from '../logic/blunderCauses';
import { practicePlan, practicePrompt } from '../logic/practicePlan';
import { accuracyFor, guideTargets, trickyAt, reviewTargets } from '../state/selectors';
import { gameMoveLabel, guideNotice } from '../logic/guide';
import { guideNoticeText } from './guideBar';
import type { AppState } from '../state/store';
import type { Controller } from '../state/actions';
import { ClockStrip, EvalGraph } from './charts';
import { classLabel, coachSummaryHtml, fmtAcc } from './format';
import { analysisRev } from '../logic/refine';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { classBadge, escapeHtml, icons, trickyBadge } from './icons';
import { renderPrinciplesPanel } from './principles';
import { conversionMoments, levelComparison, type ConversionMoment, type LevelComparison } from '../logic/personal';
import { reviewProgressSummary } from '../logic/reviewProgress';

const phases = (): { id: Phase; label: string }[] => [
  { id: 'opening', label: tr('summary.opening') },
  { id: 'middlegame', label: tr('summary.middlegame') },
  { id: 'endgame', label: tr('summary.endgame') },
];

function section(title: string, body: string, extra = '', id = ''): string {
  return `<section class="sum-section"${id ? ` id="${id}"` : ''}><div class="sum-h"><h3>${escapeHtml(title)}</h3>${extra}</div>${body}</section>`;
}

function expandable(s: AppState, key: string, title: string, body: string): string {
  const open = !!s.expanded[key];
  return `<div class="xp${open ? ' is-open' : ''}"><button class="xp-btn" data-action="expand" data-key="${key}" aria-expanded="${open}">${escapeHtml(title)}${open ? icons.chevronUp(16) : icons.chevronDown(16)}</button>${open ? `<div class="xp-body">${body}</div>` : ''}</div>`;
}

function sideName(s: AppState, c: Color): string {
  const g = s.bundle!.game;
  return c === 'w' ? g.white.name : g.black.name;
}

function playersAccuracy(s: AppState): string {
  const b = s.bundle!;
  const acc = accuracyFor(s)!;
  const method = s.settings.accuracy_method;
  const seg = `<div class="seg seg-sm" role="group" aria-label="${tr('settings.accuracyMethod')}">
    <button data-action="accMethod" data-method="lichess" aria-pressed="${method === 'lichess'}">Lichess</button>
    <button data-action="accMethod" data-method="chess_com_style" aria-pressed="${method === 'chess_com_style'}" title="${tr('summary.anApproximationBuiltOnExpected')}">${tr('summary.chessComStyle')}</button></div>`;
  const owner = b.game.user_color;
  const ownAcc = owner ? (owner === 'w' ? acc.report.white : acc.report.black) : null;
  const level = owner && ownAcc && s.personal?.gameId === s.gameId && s.personal
    ? levelComparison(s.personal.report, b.game.time_control.speed, ownAcc.overall, {
        opening: ownAcc.opening,
        middlegame: ownAcc.middlegame,
        endgame: ownAcc.endgame,
      })
    : null;
  const card = (c: Color) => {
    const p = c === 'w' ? b.game.white : b.game.black;
    const a: SideAccuracy = c === 'w' ? acc.report.white : acc.report.black;
    const adj: SideAccuracy | null = acc.adjusted ? (c === 'w' ? acc.adjusted.white : acc.adjusted.black) : null;
    const showAdj = adj && adj.overall != null && a.overall != null && Math.abs(adj.overall - a.overall) >= 0.05;
    const isMe = owner === c;
    const sideLabel = c === 'w' ? tr('summary.white') : tr('summary.black');
    const you = `<button class="you-btn${isMe ? ' is-me' : ''}" data-action="markSelf" data-color="${c}" aria-pressed="${isMe}" title="${isMe ? tr('summary.youPlayedClickToClear', { sideLabel }) : tr('summary.markAsYou', { sideLabel })}">${isMe ? tr('settings.you') : tr('summary.thisIsMe')}</button>`;
    return `<div class="acc-card">
      <div class="acc-id"><span class="pl-colour ${c === 'w' ? 'is-white' : 'is-black'}"></span><span class="acc-name">${escapeHtml(p.name)}</span>${you}</div>
      <div class="acc-rating">${p.rating ? tr('summary.rating', { rating: p.rating }) : tr('summary.unrated')}</div>
      <div class="acc-num" data-fk="acc:${c}" data-fv="${fmtAcc(a.overall)}">${fmtAcc(a.overall)}${showAdj ? `<span class="acc-adj" title="${tr('summary.accuracyIfYourRetriedMoves')}">${tr('summary.adjusted', { value: fmtAcc(adj!.overall) })}</span>` : ''}</div>
      <div class="acc-label">${tr('summary.accuracy')}</div>
      ${level && c === owner ? levelLine(level) : ''}
      <dl class="acc-phases">${phases().map((ph) => {
        const vs = level && c === owner ? level.phases[ph.id] : undefined;
        const tip = vs ? ` title="${escapeHtml(tr('summary.averagePhase', { value: level!.speed, value2: ph.label.toLowerCase(), average: fmtAcc(vs.average), value3: signed(vs.delta) }))}"` : '';
        return `<div${tip}><dt>${ph.label.slice(0, 4)}.</dt><dd>${fmtAcc(phaseOfSide(a, ph.id))}</dd></div>`;
      }).join('')}</dl>
    </div>`;
  };
  return section(tr('summary.players'), `<div class="acc-grid">${card('w')}${card('b')}</div>`, seg, 'sec-players');
}

const signed = (x: number) => `${x >= 0 ? '+' : '\u2212'}${formatDecimal(Math.abs(x), 1)}`;

/** One line under the owner's accuracy: this game against their usual level at this speed. */
function levelLine(level: LevelComparison): string {
  const tone = Math.abs(level.delta) < 2 ? 'even' : level.delta > 0 ? 'up' : 'down';
  const tip = tr('summary.levelComparison', { value: signed(level.delta), speed: level.speed, average: fmtAcc(level.average), games: level.games, speed2: level.speed });
  return `<div class="acc-vs" data-tone="${tone}" title="${escapeHtml(tip)}"><b>${signed(level.delta)}</b> ${tr('summary.compareAverage', { average: fmtAcc(level.average) })}</div>`;
}

function classTable(s: AppState): string {
  const counts = classCounts(s.bundle!.analysis);
  const classes: (MoveClass | 'tricky')[] = [...MOVE_CLASSES];
  const tricky = { w: 0, b: 0 };
  if (s.settings.risky_layer) {
    classes.push('tricky');
    for (const p of s.bundle!.analysis.plies) {
      if (trickyAt(s, p)) tricky[p.color]++;
    }
  }
  const rows = classes.map((cls) => {
    const w = cls === 'tricky' ? tricky.w : counts.w[cls];
    const b = cls === 'tricky' ? tricky.b : counts.b[cls];
    const label = cls === 'tricky' ? tr('summary.tricky') : escapeHtml(classLabel(s.settings, cls));
    const badge = cls === 'tricky' ? trickyBadge(22, tr('summary.trickyHelp')) : classBadge(cls, 22);
    const dim = w + b === 0 ? ' is-zero' : '';
    const cellBtn = (n: number, c: Color) =>
      n > 0
        ? `<button class="ct-n" data-fk="ct:${cls}:${c}" data-fv="${n}" data-action="classRow" data-cls="${cls}" data-color="${c}" aria-label="${tr('summary.forStepThrough', { value: n, value2: label, value3: escapeHtml(sideName(s, c)) })}">${n}</button>`
        : `<span class="ct-n is-zero" data-fk="ct:${cls}:${c}" data-fv="0">0</span>`;
    return `<div class="ct-row${dim}" style="--cls:var(--c-${cls})">
      <span class="ct-label"><button class="ct-name" data-action="classRow" data-cls="${cls}" data-color="" ${w + b === 0 ? 'disabled' : ''}>${label}</button></span>
      ${cellBtn(w, 'w')}<span class="ct-ico">${badge}</span>${cellBtn(b, 'b')}
    </div>`;
  }).join('');
  return section(
    tr('summary.moveClassification'),
    `<div class="ct"><div class="ct-head"><span></span><span class="ct-who"><i class="pl-colour is-white"></i><span class="ct-who-n">${escapeHtml(sideName(s, 'w'))}</span></span><span></span><span class="ct-who"><i class="pl-colour is-black"></i><span class="ct-who-n">${escapeHtml(sideName(s, 'b'))}</span></span></div>${rows}</div>`,
  );
}

function ratingBlock(s: AppState): string {
  const r = s.bundle!.analysis.ratings;
  const open = !!s.expanded['ratingMethod'];
  return section(
    tr('summary.gameRating'),
    `<div class="rating-grid">
      <div><span class="rating-n" data-fk="rate:w" data-fv="${r.white ?? ''}">${r.white ?? '\u2013'}</span><span class="rating-who">${escapeHtml(sideName(s, 'w'))}</span></div>
      <div><span class="rating-n" data-fk="rate:b" data-fv="${r.black ?? ''}">${r.black ?? '\u2013'}</span><span class="rating-who">${escapeHtml(sideName(s, 'b'))}</span></div>
    </div>
    <p class="muted small"><span class="tag">${tr('summary.estimate')}</span> ${tr('summary.theLevelEachSidePlayed')} <button class="link" data-action="expand" data-key="ratingMethod" aria-expanded="${open}">${tr('summary.howIsItEstimated')}</button></p>
    ${open ? `<p class="small note-box">${tr('summary.method')} <code>${escapeHtml(r.method)}</code>${tr('summary.ratingDescription')}</p>` : ''}`,
  );
}

function phaseGrades(s: AppState): string {
  const a = accuracyFor(s)!.report;
  const starts = s.bundle!.analysis.phase_starts;
  const tiles = phases().map((ph) => {
    const one = (c: Color) => {
      const acc = phaseOfSide(c === 'w' ? a.white : a.black, ph.id);
      const g = gradeFromAccuracy(acc);
      return g
        ? `<span class="pg-ico" data-fk="pg:${ph.id}:${c}" data-fv="${g}" title="${tr('summary.playerAccuracy', { value: escapeHtml(sideName(s, c)), acc: fmtAcc(acc) })}">${classBadge(g, 26)}</span>`
        : `<span class="pg-none" title="${tr('summary.notReachedInThisGame')}">–</span>`;
    };
    return `<div class="pg-tile"><span class="pg-name">${ph.label}</span><div class="pg-icons">${one('w')}${one('b')}</div></div>`;
  }).join('');
  const note = starts[1] == null ? tr('summary.noEndgame') : '';
  return section(tr('summary.phaseGrades'), `<div class="pg-grid">${tiles}</div>${note ? `<p class="muted small">${note}</p>` : ''}`);
}

function timeBlock(s: AppState): string {
  const b = s.bundle!;
  const tc = b.game.time_control;
  if (!hasClockData(b.game)) {
    const reason = tc.daily_seconds_per_move != null ? tr('summary.dailyGamesHaveNoClock') : tr('summary.thisGameHasNoClock');
    return section(tr('summary.time'), `<p class="muted">${reason}</p>`);
  }
  const card = timeCard(b.game, b.analysis)!;
  const onset = card.pressureOnset
    ? tr('summary.ply', { ply: card.pressureOnset.ply })
    : tr('summary.none');
  return section(
    tr('summary.time'),
    `<div class="stat-row">
      <div class="stat"><span class="stat-n">${onset}</span><span class="stat-l">${tr('summary.timePressureBegan')}</span></div>
      <div class="stat"><span class="stat-n">${formatDecimal(card.epLostUnder10s, 2)}</span><span class="stat-l">${tr('summary.pointsLostUnder10S')}</span></div>
      <div class="stat"><span class="stat-n">${formatDecimal(card.trivialSeconds, 1)}s</span><span class="stat-l">${tr('summary.onBookAndForcedMoves')}</span></div>
    </div>
    <p class="muted small">${tr('summary.finalClocks', { value: escapeHtml(describeTimeControl(tc) || tc.raw), value2: tc.speed ?? tr('summary.unknownSpeed'), value3: formatClock(b.game.moves.at(-2)?.clock_ms ?? null), value4: formatClock(b.game.moves.at(-1)?.clock_ms ?? null) })}</p>`,
  );
}

function reviewProgressBlock(s: AppState): string {
  const b = s.bundle!;
  const prog = reviewProgressSummary(b.analysis, s.reviewProgress);
  const statusLabel = prog.status === 'reviewed'
    ? tr('summary.reviewed')
    : prog.status === 'in_review'
      ? tr('summary.inReview')
      : tr('summary.notReviewed');
  const keyText = prog.totalKeyMoments > 0
    ? tr('summary.keyMomentsCount', { examinedKeyMoments: prog.examinedKeyMoments, totalKeyMoments: prog.totalKeyMoments })
    : tr('summary.noCriticalMoments');
  const extras = [
    prog.variationsCount > 0 ? tn('summary.variation', prog.variationsCount) : '',
    prog.explanationsCount > 0 ? tn('summary.explanation', prog.explanationsCount) : '',
  ].filter(Boolean).join(' · ');

  const actions = prog.status === 'in_review'
    ? `<button class="chip-btn" data-action="resumeReview" data-primary>${icons.play(12)}<span>${tr('summary.resumeReview')}</span></button>
       <button class="chip-btn" data-action="markReviewed">${icons.check(12)}<span>${tr('summary.markReviewed')}</span></button>
       <button class="chip-btn" data-action="resetReviewProgress"><span>${tr('settings.reset')}</span></button>`
    : prog.status === 'reviewed'
      ? `<button class="chip-btn" data-action="startReview">${icons.play(12)}<span>${tr('summary.reviewAgain')}</span></button>
         <button class="chip-btn" data-action="resetReviewProgress"><span>${tr('summary.resetProgress')}</span></button>`
      : ''; // "Start review" is always in the controls below.

  return `<section class="sum-progress is-${prog.status}" aria-label="${tr('summary.reviewProgress')}">
    <div class="sum-prog-head">
      <span class="rv-pill is-${prog.status}">${escapeHtml(statusLabel)}</span>
      <span class="sum-prog-counts">${escapeHtml(keyText)}${extras ? ` · ${escapeHtml(extras)}` : ''}</span>
    </div>
    ${actions ? `<div class="sum-prog-actions">${actions}</div>` : ''}
  </section>`;
}

function practiceBlock(s: AppState): string {
  const bundle = s.bundle!;
  const plan = practicePlan(bundle, s.retried);
  if (!plan.total) return '';
  const owner = bundle.game.user_color;
  const scope = owner ? (owner === 'w' ? tr('summary.white') : tr('summary.black')) : tr('summary.bothSides');
  const heading = tr('summary.practiceSolved', { solved: plan.solved, total: plan.total });
  if (!plan.remaining.length) return section(heading, `<p>${tr('summary.allRetryPositionsSolved', { scope })}</p>`);
  const rows = plan.remaining.slice(0, 3).map(p => {
    const number = bundle.positions[p.ply - 1].fen_before.split(' ')[5];
    const label = `${number}${p.color === 'w' ? '.' : '…'} ${p.san}`;
    return `<li><button class="practice-row" data-action="practiceMove" data-ply="${p.ply}">
      ${classBadge(p.class, 20)}<span><b>${escapeHtml(label)} · ${escapeHtml(classLabel(s.settings, p.class))}</b>
      <span>${practicePrompt(p)}</span></span><strong>${tr('summary.retry')}</strong></button></li>`;
  }).join('');
  return section(heading, `<p class="muted small">${tr('summary.upToThreeUnsolvedMoves', { scope })}</p>
    <ol class="practice-list">${rows}</ol>`);
}

export function keyMomentsBlock(s: AppState): string {
  const km = keyMoments(s.bundle!.analysis);
  const stops = reviewTargets(s, null);
  // The tour follows the settings. When those stop at both sides, the player's own moves are one press away.
  const owner = s.bundle!.game.user_color;
  const mine = owner && s.settings.highlight_key_moves_for === 'both' ? guideTargets(s, owner) : [];
  const tour = (label: string, count: number, primary: boolean, side = '') =>
    `<button class="chip-btn" data-action="tour"${side}${primary ? ' data-primary' : ''}>${icons.play(12)}<span>${label} · ${count}</span></button>`;
  const ownTour = mine.length > 0 && mine.length < stops.length;
  const actionBtn = stops.length
    ? `<div class="km-actions">${ownTour ? tour(tr('guide.myMoments'), mine.length, true, ` data-side="${owner}"`) : ''}${tour(tr('summary.takeTheTour'), stops.length, !ownTour)}</div>`
    : '';
  const notice = guideNoticeText(guideNotice(s.bundle!, s.analysis?.status ?? null));
  const note = notice ? `<p class="muted small km-note">${escapeHtml(notice)}</p>` : '';
  if (km.length === 0) return section(tr('summary.keyMoments'), `<p class="muted">${notice ? tr('guide.noneSoFar') : tr('summary.noKeyMoves')}</p>${note}`, actionBtn);
  const examined = new Set(s.reviewProgress?.examinedPlies ?? []);
  const nextPly = km.find((k) => !examined.has(k.ply))?.ply ?? null;
  return section(
    tr('summary.keyMoments'),
    `${note}<ol class="km">${km
      .map((k) => {
        const label = gameMoveLabel(s.bundle!, k);
        const done = examined.has(k.ply);
        const isNext = !done && k.ply === nextPly && s.reviewProgress?.status === 'in_review';
        const stateTag = done
          ? `<span class="km-state is-done" title="${tr('summary.examined')}">${icons.check(13)}</span>`
          : isNext
            ? `<span class="km-state is-next" title="${tr('summary.resumeHere')}">${tr('summary.next')}</span>`
            : '';
        return `<li><button class="km-row${done ? ' is-examined' : ''}${isNext ? ' is-next' : ''}" data-action="goto" data-ply="${k.ply}" data-review="1">${classBadge(k.cls, 22)}<span class="km-move">${escapeHtml(label)}</span><span class="km-gist">${escapeHtml(k.gist)}</span>${stateTag}${icons.chevronRight(16)}</button></li>`;
      })
      .join('')}</ol>`,
    actionBtn,
  );
}

export function openingBlock(s: AppState): string {
  const { game, repertoire_deviation: deviation } = s.bundle!;
  const rep = game.user_color && deviation ? `<div class="repertoire-note">
    <strong>${escapeHtml(deviation.repertoire_name)}</strong>
    <span>${tr(deviation.deviation_by === 'user' ? 'summary.youLeftRepertoire' : 'summary.opponentLeftRepertoire', { move:
    `<button class="link" data-action="goto" data-ply="${deviation.deviation_ply}" data-review="1">${tr('summary.atPly', { ply: deviation.deviation_ply })} · ${escapeHtml(deviation.played_san)}</button>` })}</span>
    ${deviation.prepared_moves.length ? `<span>${tr('summary.prepared', { moves: `<b>${escapeHtml(deviation.prepared_moves.map(m => m.san).join(', '))}</b>` })}</span>` : ''}
  </div>` : '';
  if (game.origin) {
    const origin = game.origin;
    const prefix = origin.ply > 0 ? tr('summary.plyFrom', { ply: origin.ply }) : tr('summary.startPositionOf');
    return section(
      tr('summary.opening'),
      `<p class="op-name">${escapeHtml(prefix)}<button class="link" data-action="openOrigin" data-game="${escapeHtml(origin.game_id)}" data-ply="${origin.ply}" title="${tr('summary.sourceGameLink')}">${escapeHtml(origin.label.trim() || tr('summary.anotherGame'))}</button></p>
      <p class="muted small">${tr('summary.sourceGameHelp')}</p>${rep}`,
    );
  }
  const o = openingReport(game, s.bundle!.analysis);
  const row = (k: string, v: string) => `<div class="kv"><dt>${k}</dt><dd>${v}</dd></div>`;
  const who = (c: Color) => escapeHtml(sideName(s, c));
  return section(
    tr('summary.opening'),
    `<p class="op-name">${escapeHtml(o.name ?? tr('summary.unknownOpening'))}${o.eco ? ` <span class="tag">${escapeHtml(o.eco)}</span>` : ''}</p>
    <dl class="kvs">
      ${row(tr('summary.bookDepth'), tn('summary.bookDepthValue', o.bookMoves, { plies: o.bookPlies }))}
      ${row(tr(rep ? 'summary.bookDeviation' : 'summary.firstDeviation'), o.firstDeviation ? `<button class="link" data-action="goto" data-ply="${o.firstDeviation.ply}" data-review="1">${escapeHtml(o.firstDeviation.label)}</button> ${tr('summary.by', { value: who(o.firstDeviation.by) })}` : '\u2013')}
      ${row(tr('summary.firstMistake'), o.firstMistake ? `<button class="link" data-action="goto" data-ply="${o.firstMistake.ply}" data-review="1">${escapeHtml(o.firstMistake.label)}</button> ${tr('summary.by', { value: who(o.firstMistake.by) })}` : tr('summary.none'))}
      ${row(tr('summary.evalLeavingTheory'), o.evalWhenLeaving ?? '\u2013')}
    </dl>${rep}`,
  );
}

const VAGUE_CAUSES: ReadonlySet<ErrorCause> = new Set(['other', 'threw_away_win', 'gave_away_advantage', 'handed_over_advantage']);

/** Every serious error under its cause, each move with its grade in words. */
export function errorCausesBody(s: AppState): string {
  const analysis = s.bundle!.analysis;
  /** What to play instead, where the cause alone does not say what went wrong. */
  const better = (p: PlyAnalysis) => {
    const fen = s.bundle!.positions[p.ply - 1]?.fen_before;
    const san = fen && p.best_uci ? playUci(fen, p.best_uci)?.move.san : null;
    return san ? `, ${tr('summary.cause.better', { move: san })}` : '';
  };
  const move = (p: PlyAnalysis, cause: ErrorCause) =>
    `<span class="cause-move"><button class="link" data-action="goto" data-ply="${p.ply}" data-review="1">${escapeHtml(gameMoveLabel(s.bundle!, p))}</button> (${escapeHtml(classLabel(s.settings, p.class) + (VAGUE_CAUSES.has(cause) ? better(p) : ''))})</span>`;
  const rows = (c: Color) => {
    const groups = errorCauses(analysis, c);
    const body = groups.length
      ? `<ul>${groups.map((g) => `<li>${escapeHtml(errorCauseLabel(g.cause))}: ${g.moves.map((p) => move(p, g.cause)).join(', ')}</li>`).join('')}</ul>`
      : `<p class="muted small">${tr('summary.noSeriousErrors')}</p>`;
    return `<div class="cause"><b>${escapeHtml(sideName(s, c))}</b>${body}</div>`;
  };
  // A first pass, or one that stopped early, has not seen every error.
  const notice = guideNoticeText(guideNotice(s.bundle!, s.analysis?.status ?? null));
  return rows('w') + rows('b') + (notice ? `<p class="muted small">${escapeHtml(notice)}</p>` : '');
}

function extras(s: AppState): string {
  const b = s.bundle!;
  const principlesHtml = renderPrinciplesPanel(b.principles, { w: sideName(s, 'w'), b: sideName(s, 'b') }, s.expanded);

  const moments = conversionMoments(b.game, b.analysis);
  const owner = b.game.user_color;
  const momentRow = (m: ConversionMoment) => {
    const label = owner
      ? m.thrower === owner ? tr('summary.missedWin') : tr('summary.swindle')
      : tr('summary.letItGo', { value: m.thrower === 'w' ? tr('summary.white') : tr('summary.black') });
    const tone = owner ? (m.thrower === owner ? 'missed' : 'saved') : 'neutral';
    const moveNo = `${Math.ceil(m.ply / 2)}${m.thrower === 'w' ? '.' : '\u2026'} ${m.san}`;
    const tip = tr('summary.conversionTooltip', { value: m.thrower === 'w' ? tr('summary.white') : tr('summary.black'), before: m.before, after: m.after, value2: m.recovered ? tr('summary.andStillWon') : '' });
    const canConvert = !owner || m.thrower === owner;
    const convertBtn = canConvert
      ? `<button class="cv-convert-btn" data-action="convertChallenge" data-ply="${m.ply}" title="${escapeHtml(tr('summary.convertHelp', { move: moveNo }))}">${tr('summary.convert')}</button>`
      : '';
    return `<li class="cv-item"><button class="cv-row" data-action="goto" data-ply="${m.ply}" data-review="1" title="${escapeHtml(tip)}"><span class="cv-tag" data-tone="${tone}">${escapeHtml(label)}</span><span class="cv-move">${escapeHtml(moveNo)}</span><span class="cv-eval">${escapeHtml(m.before)} \u2192 ${escapeHtml(m.after)}</span>${icons.chevronRight(14)}</button>${convertBtn}</li>`;
  };
  const momentsHtml = moments.length
    ? `<ol class="cv-list">${moments.map(momentRow).join('')}</ol>`
    : `<p class="muted small">${tr('summary.noWinningPositionWasLet')}</p>`;
  const conv = (c: Color) => {
    const v = conversion(b.game, b.analysis, c);
    const res = v.result === 'won' ? tr('summary.won') : v.result === 'lost' ? tr('summary.lost') : v.result === 'drawn' ? tr('summary.drawn') : tr('summary.resultUnknown');
    return `<div class="conv"><b>${escapeHtml(sideName(s, c))}</b> ${tn('summary.conversion', v.reached, { thrown: v.thrown, res })}</div>`;
  };

  const tac = (c: Color) => {
    const t = tactics(b.analysis, c);
    const list = (xs: typeof t.found, empty: string) =>
      xs.length ? xs.map((p) => `<button class="link" data-action="goto" data-ply="${p.ply}" data-review="1">${Math.ceil(p.ply / 2)}${p.color === 'w' ? '.' : '\u2026'} ${escapeHtml(p.san)}</button>`).join(', ') : `<span class="muted">${empty}</span>`;
    return `<div class="tac"><b>${escapeHtml(sideName(s, c))}</b><div>${tr('summary.found', { value: list(t.found, tr('summary.none').toLowerCase()) })}</div><div>${tr('summary.missed', { value: list(t.missed, tr('summary.none').toLowerCase()) })}</div></div>`;
  };

  return `<section class="sum-section"><div class="sum-h"><h3>${tr('summary.deeperInsight')}</h3></div>
    ${expandable(s, 'principles', tr('summary.principles'), principlesHtml)}
    ${expandable(s, 'conversion', tr('summary.missedWinsAndSwindles', { value: moments.length ? ` · ${moments.length}` : '' }), conv('w') + conv('b') + momentsHtml)}
    ${expandable(s, 'causes', tr('summary.whyTheMistakesHappened'), errorCausesBody(s))}
    ${expandable(s, 'tactics', tr('summary.tacticsFoundAndMissed'), tac('w') + tac('b'))}
  </section>`;
}

/** The summary content (spec 2.1). Re-rendered when its inputs change; charts are re-attached. */
export class SummaryView {
  private key = '';
  /** What the coach says about the game. The conversation about it follows in the same section. */
  private readonly line: HTMLElement;
  private readonly talk: HTMLElement;
  /** Everything after the coach. Redrawn on its own, so typing in the conversation survives. */
  private readonly rest: HTMLElement;
  private graph: EvalGraph | null = null;
  private strip: ClockStrip | null = null;

  constructor(
    private readonly el: HTMLElement,
    private readonly ctl: Controller,
  ) {
    el.innerHTML = '<section class="sum-coach"><div class="sum-line"></div></section><div class="sum-rest"></div>';
    this.talk = el.querySelector<HTMLElement>('.sum-coach')!;
    this.line = el.querySelector<HTMLElement>('.sum-line')!;
    this.rest = el.querySelector<HTMLElement>('.sum-rest')!;
  }

  /** Take the conversation in, below the line about the game. */
  adopt(conversation: HTMLElement): void {
    if (conversation.parentElement !== this.talk) this.talk.append(conversation);
  }

  update(s: AppState): void {
    if (!s.bundle) return;
    const key = JSON.stringify([
      documentLanguage(),
      s.gameId,
      s.settings.accuracy_method,
      s.settings.class_labels,
      s.settings.risky_layer,
      s.settings.pause_on_move_types,
      s.settings.highlight_key_moves_for,
      s.expanded,
      s.clockOverlay,
      s.retried,
      s.bundle.game.user_color,
      s.settings.theme,
      analysisRev(s.bundle.analysis),
      guideNotice(s.bundle, s.analysis?.status ?? null),
      s.bundle.game.origin,
      s.bundle.repertoire_deviation,
      s.personal?.gameId === s.gameId ? s.personal?.loadedAt : null,
      s.reviewProgress?.status ?? 'unreviewed',
      s.reviewProgress?.examinedPlies.length ?? 0,
      s.reviewProgress?.examinedVariations.length ?? 0,
      s.reviewProgress?.examinedExplanations.length ?? 0,
    ]);
    if (key === this.key) {
      this.graph?.update(s);
      this.strip?.update(s);
      return;
    }
    this.key = key;
    const b = s.bundle;
    const sumActions = `<div class="sum-quick-actions">
      <button class="chip-btn" data-action="startSpoilerFree">${icons.eyeOff(14)}<span>${tr('summary.replayWithoutSpoilers')}</span></button>
      <button class="chip-btn" data-action="openExportPgn">${icons.download(14)}<span>${tr('summary.exportAnnotatedPGN')}</span></button>
    </div>`;
    if (!hasEngineAnalysis(b)) {
      this.graph?.destroy();
      this.strip?.destroy();
      this.graph = null;
      this.strip = null;
      this.line.innerHTML = `<p>${tr('summary.noEngineAnalysisYetStep')}</p>`;
      this.rest.innerHTML = sumActions;
      return;
    }
    const clockOk = hasClockData(b.game);
    const line = `${s.settings.coach_avatar ? '<span class="coach-avatar" aria-hidden="true"></span>' : ''}<div class="sum-said">${coachSummaryHtml(b, s.settings)}</div>`;
    const html = `
      ${reviewProgressBlock(s)}
      ${sumActions}
      ${section(
        tr('summary.evaluation'),
        `<div class="sum-graph" id="sumGraph"></div>${clockOk && s.clockOverlay ? '<div class="sum-strip" id="sumStrip"></div>' : ''}`,
        clockOk
          ? `<button class="switch" role="switch" aria-checked="${s.clockOverlay}" data-action="clockOverlay"><span class="switch-track"><span class="switch-thumb"></span></span><span>${tr('summary.clock')}</span></button>`
          : '',
      )}
      ${playersAccuracy(s)}
      ${practiceBlock(s)}
      ${classTable(s)}
      ${ratingBlock(s)}
      ${phaseGrades(s)}
      ${timeBlock(s)}
      ${keyMomentsBlock(s)}
      ${openingBlock(s)}
      ${extras(s)}`;
    const scroll = this.el.scrollTop;
    const before = this.snapshot();
    this.graph?.destroy();
    this.strip?.destroy();
    this.line.innerHTML = line;
    this.rest.innerHTML = html;
    this.el.scrollTop = scroll;
    const g = this.el.querySelector<HTMLElement>('#sumGraph');
    const st = this.el.querySelector<HTMLElement>('#sumStrip');
    this.graph = g ? new EvalGraph(g, { onPick: (ply) => this.ctl.startReview(null, ply) }) : null;
    this.strip = st ? new ClockStrip(st, { onPick: (ply) => this.ctl.startReview(null, ply) }) : null;
    this.graph?.update(s);
    this.strip?.update(s);
    this.flashChanged(before);
  }

  /** Values of the figures that can change while a deeper pass lands (counts, accuracy, grades). */
  private snapshot(): Map<string, string> {
    const m = new Map<string, string>();
    this.el.querySelectorAll<HTMLElement>('[data-fk]').forEach((n) => m.set(n.dataset['fk'] as string, n.dataset['fv'] ?? ''));
    return m;
  }

  /** The figures whose value moved since the last render pulse once, in place. */
  private flashChanged(before: Map<string, string>): void {
    if (before.size === 0) return;
    this.el.querySelectorAll<HTMLElement>('[data-fk]').forEach((n) => {
      const prev = before.get(n.dataset['fk'] as string);
      if (prev !== undefined && prev !== (n.dataset['fv'] ?? '')) n.classList.add('is-bumped');
    });
  }
}

export type { MoveClass };
