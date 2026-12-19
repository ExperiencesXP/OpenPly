import {
  MOVE_CLASSES,
  type Color,
  type MoveClass,
  type Phase,
  type SideAccuracy,
} from '../data/types';
import { describeTimeControl, formatClock, hasClockData, timeCard } from '../logic/clock';
import {
  blunderCauses,
  classCounts,
  conversion,
  gradeFromAccuracy,
  keyMoments,
  openingReport,
  phaseOfSide,
  tactics,
} from '../logic/insights';
import { practicePlan, practicePrompt } from '../logic/practicePlan';
import { accuracyFor, trickyAt, reviewTargets } from '../state/selectors';
import type { AppState } from '../state/store';
import type { Controller } from '../state/actions';
import { ClockStrip, EvalGraph } from './charts';
import { classLabel, fmtAcc, spansToHtml } from './format';
import { analysisRev } from '../logic/refine';
import { hasEngineAnalysis } from '../logic/unanalysed';
import { classBadge, escapeHtml, icons } from './icons';
import { renderPrinciplesPanel } from './principles';
import { conversionMoments, levelComparison, type ConversionMoment, type LevelComparison } from '../logic/personal';
import { reviewProgressSummary } from '../logic/reviewProgress';

const CAUSE_LABEL: Record<string, string> = {
  hung_piece: 'Hung a piece',
  one_move_tactic: 'Missed a one-move tactic',
  mate: 'Allowed mate',
  endgame_technique: 'Endgame technique',
  other: 'Other',
};

const PHASES: { id: Phase; label: string }[] = [
  { id: 'opening', label: 'Opening' },
  { id: 'middlegame', label: 'Middlegame' },
  { id: 'endgame', label: 'Endgame' },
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
  const seg = `<div class="seg seg-sm" role="group" aria-label="Accuracy method">
    <button data-action="accMethod" data-method="lichess" aria-pressed="${method === 'lichess'}">Lichess</button>
    <button data-action="accMethod" data-method="chess_com_style" aria-pressed="${method === 'chess_com_style'}" title="An approximation built on expected points; chess.com does not publish its formula">chess.com-style</button></div>`;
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
    const sideLabel = c === 'w' ? 'White' : 'Black';
    const you = `<button class="you-btn${isMe ? ' is-me' : ''}" data-action="markSelf" data-color="${c}" aria-pressed="${isMe}" title="${isMe ? `You played ${sideLabel}. Click to clear.` : `Mark ${sideLabel} as you`}">${isMe ? 'You' : 'This is me'}</button>`;
    return `<div class="acc-card">
      <div class="acc-id"><span class="pl-colour ${c === 'w' ? 'is-white' : 'is-black'}"></span><span class="acc-name">${escapeHtml(p.name)}</span>${you}</div>
      <div class="acc-rating">${p.rating ? `Rating ${p.rating}` : 'Unrated'}</div>
      <div class="acc-num" data-fk="acc:${c}" data-fv="${fmtAcc(a.overall)}">${fmtAcc(a.overall)}${showAdj ? `<span class="acc-adj" title="Accuracy if your retried moves had been played in the game">${fmtAcc(adj!.overall)} adj.</span>` : ''}</div>
      <div class="acc-label">Accuracy</div>
      ${level && c === owner ? levelLine(level) : ''}
      <dl class="acc-phases">${PHASES.map((ph) => {
        const vs = level && c === owner ? level.phases[ph.id] : undefined;
        const tip = vs ? ` title="${escapeHtml(`Your ${level!.speed} ${ph.label.toLowerCase()} average: ${fmtAcc(vs.average)} (${signed(vs.delta)})`)}"` : '';
        return `<div${tip}><dt>${ph.label.slice(0, 4)}.</dt><dd>${fmtAcc(phaseOfSide(a, ph.id))}</dd></div>`;
      }).join('')}</dl>
    </div>`;
  };
  return section('Players', `<div class="acc-grid">${card('w')}${card('b')}</div>`, seg, 'sec-players');
}

const signed = (x: number) => `${x >= 0 ? '+' : '\u2212'}${Math.abs(x).toFixed(1)}`;

/** One line under the owner's accuracy: this game against their usual level at this speed. */
function levelLine(level: LevelComparison): string {
  const tone = Math.abs(level.delta) < 2 ? 'even' : level.delta > 0 ? 'up' : 'down';
  const tip = `${signed(level.delta)} against your ${level.speed} average of ${fmtAcc(level.average)}, the mean accuracy of your ${level.games} analysed ${level.speed} games. Hover a phase for its own average.`;
  return `<div class="acc-vs" data-tone="${tone}" title="${escapeHtml(tip)}"><b>${signed(level.delta)}</b> vs avg ${fmtAcc(level.average)}</div>`;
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
    const label = cls === 'tricky' ? 'Tricky' : escapeHtml(classLabel(s.settings, cls));
    const badge = cls === 'tricky' ? '<span class="tricky-badge" title="Also counted in its original class">!?</span>' : classBadge(cls, 22);
    const dim = w + b === 0 ? ' is-zero' : '';
    const cellBtn = (n: number, c: Color) =>
      n > 0
        ? `<button class="ct-n" data-fk="ct:${cls}:${c}" data-fv="${n}" data-action="classRow" data-cls="${cls}" data-color="${c}" aria-label="${n} ${label} for ${escapeHtml(sideName(s, c))}, step through">${n}</button>`
        : `<span class="ct-n is-zero" data-fk="ct:${cls}:${c}" data-fv="0">0</span>`;
    return `<div class="ct-row${dim}" style="--cls:var(--c-${cls})">
      <span class="ct-label"><button class="ct-name" data-action="classRow" data-cls="${cls}" data-color="" ${w + b === 0 ? 'disabled' : ''}>${label}</button></span>
      ${cellBtn(w, 'w')}<span class="ct-ico">${badge}</span>${cellBtn(b, 'b')}
    </div>`;
  }).join('');
  return section(
    'Move classification',
    `<div class="ct"><div class="ct-head"><span></span><span class="ct-who"><i class="pl-colour is-white"></i><span class="ct-who-n">${escapeHtml(sideName(s, 'w'))}</span></span><span></span><span class="ct-who"><i class="pl-colour is-black"></i><span class="ct-who-n">${escapeHtml(sideName(s, 'b'))}</span></span></div>${rows}</div>`,
  );
}

function ratingBlock(s: AppState): string {
  const r = s.bundle!.analysis.ratings;
  const open = !!s.expanded['ratingMethod'];
  return section(
    'Game rating',
    `<div class="rating-grid">
      <div><span class="rating-n" data-fk="rate:w" data-fv="${r.white ?? ''}">${r.white ?? '\u2013'}</span><span class="rating-who">${escapeHtml(sideName(s, 'w'))}</span></div>
      <div><span class="rating-n" data-fk="rate:b" data-fv="${r.black ?? ''}">${r.black ?? '\u2013'}</span><span class="rating-who">${escapeHtml(sideName(s, 'b'))}</span></div>
    </div>
    <p class="muted small"><span class="tag">Estimate</span> The level each side played at in this game. <button class="link" data-action="expand" data-key="ratingMethod" aria-expanded="${open}">How is it estimated?</button></p>
    ${open ? `<p class="small note-box">Method <code>${escapeHtml(r.method)}</code>: each player’s accuracy is compared with a baseline and anchored on their own rating. It is a documented approximation, not a rating change, and it is not comparable with chess.com’s Game Rating.</p>` : ''}`,
  );
}

function phaseGrades(s: AppState): string {
  const a = accuracyFor(s)!.report;
  const starts = s.bundle!.analysis.phase_starts;
  const tiles = PHASES.map((ph) => {
    const one = (c: Color) => {
      const acc = phaseOfSide(c === 'w' ? a.white : a.black, ph.id);
      const g = gradeFromAccuracy(acc);
      return g
        ? `<span class="pg-ico" data-fk="pg:${ph.id}:${c}" data-fv="${g}" title="${escapeHtml(sideName(s, c))}: ${fmtAcc(acc)} accuracy">${classBadge(g, 26)}</span>`
        : `<span class="pg-none" title="Not reached in this game">\u2013</span>`;
    };
    return `<div class="pg-tile"><span class="pg-name">${ph.label}</span><div class="pg-icons">${one('w')}${one('b')}</div></div>`;
  }).join('');
  const note = starts[1] == null ? 'The game ended before an endgame was reached.' : '';
  return section('Phase grades', `<div class="pg-grid">${tiles}</div>${note ? `<p class="muted small">${note}</p>` : ''}`);
}

function timeBlock(s: AppState): string {
  const b = s.bundle!;
  const tc = b.game.time_control;
  if (!hasClockData(b.game)) {
    const reason = tc.daily_seconds_per_move != null ? 'Daily games have no clock analytics.' : 'This game has no clock data.';
    return section('Time', `<p class="muted">${reason}</p>`);
  }
  const card = timeCard(b.game, b.analysis)!;
  const onset = card.pressureOnset
    ? `Ply ${card.pressureOnset.ply}`
    : 'None';
  return section(
    'Time',
    `<div class="stat-row">
      <div class="stat"><span class="stat-n">${onset}</span><span class="stat-l">Time pressure began</span></div>
      <div class="stat"><span class="stat-n">${card.epLostUnder10s.toFixed(2)}</span><span class="stat-l">Points lost under 10 s</span></div>
      <div class="stat"><span class="stat-n">${card.trivialSeconds.toFixed(1)}s</span><span class="stat-l">On book and forced moves</span></div>
    </div>
    <p class="muted small">${escapeHtml(describeTimeControl(tc) || tc.raw)} \u00b7 ${tc.speed ?? 'unknown speed'} \u00b7 final clocks ${formatClock(b.game.moves.at(-2)?.clock_ms ?? null)} / ${formatClock(b.game.moves.at(-1)?.clock_ms ?? null)}</p>`,
  );
}

function reviewProgressBlock(s: AppState): string {
  const b = s.bundle!;
  const prog = reviewProgressSummary(b.analysis, s.reviewProgress);
  const statusLabel = prog.status === 'reviewed'
    ? 'Reviewed'
    : prog.status === 'in_review'
      ? 'In review'
      : 'Not reviewed';
  const keyText = prog.totalKeyMoments > 0
    ? `${prog.examinedKeyMoments}/${prog.totalKeyMoments} key moments`
    : 'No critical moments';
  const extras = [
    prog.variationsCount > 0 ? `${prog.variationsCount} variation${prog.variationsCount === 1 ? '' : 's'}` : '',
    prog.explanationsCount > 0 ? `${prog.explanationsCount} explanation${prog.explanationsCount === 1 ? '' : 's'}` : '',
  ].filter(Boolean).join(' · ');

  const actions = prog.status === 'in_review'
    ? `<button class="chip-btn" data-action="resumeReview" data-primary>${icons.play(12)}<span>Resume review</span></button>
       <button class="chip-btn" data-action="markReviewed">${icons.check(12)}<span>Mark reviewed</span></button>
       <button class="chip-btn" data-action="resetReviewProgress"><span>Reset</span></button>`
    : prog.status === 'reviewed'
      ? `<button class="chip-btn" data-action="startReview">${icons.play(12)}<span>Review again</span></button>
         <button class="chip-btn" data-action="resetReviewProgress"><span>Reset progress</span></button>`
      : `<button class="chip-btn" data-action="startReview" data-primary>${icons.play(12)}<span>Start review</span></button>`;

  return `<section class="sum-progress is-${prog.status}" aria-label="Review progress">
    <div class="sum-prog-head">
      <span class="rv-pill is-${prog.status}">${escapeHtml(statusLabel)}</span>
      <span class="sum-prog-counts">${escapeHtml(keyText)}${extras ? ` · ${escapeHtml(extras)}` : ''}</span>
    </div>
    <div class="sum-prog-actions">${actions}</div>
  </section>`;
}

function practiceBlock(s: AppState): string {
  const bundle = s.bundle!;
  const plan = practicePlan(bundle, s.retried);
  if (!plan.total) return '';
  const owner = bundle.game.user_color;
  const scope = owner ? (owner === 'w' ? 'White' : 'Black') : 'Both sides';
  const heading = `Practice · ${plan.solved}/${plan.total} solved`;
  if (!plan.remaining.length) return section(heading, `<p>${scope} · All retry positions solved.</p>`);
  const rows = plan.remaining.slice(0, 3).map(p => {
    const number = bundle.positions[p.ply - 1].fen_before.split(' ')[5];
    const label = `${number}${p.color === 'w' ? '.' : '…'} ${p.san}`;
    return `<li><button class="practice-row" data-action="practiceMove" data-ply="${p.ply}">
      ${classBadge(p.class, 20)}<span><b>${escapeHtml(label)} · ${escapeHtml(classLabel(s.settings, p.class))}</b>
      <span>${practicePrompt(p)}</span></span><strong>Retry</strong></button></li>`;
  }).join('');
  return section(heading, `<p class="muted small">${scope} · Up to three unsolved moves, largest expected loss first.</p>
    <ol class="practice-list">${rows}</ol>`);
}

function keyMomentsBlock(s: AppState): string {
  const km = keyMoments(s.bundle!.analysis);
  const stops = reviewTargets(s, null);
  const actionBtn = stops.length
    ? `<button class="chip-btn" data-action="tour" data-primary>${icons.play(12)}<span>Take the tour · ${stops.length}</span></button>`
    : '';
  if (km.length === 0) return section('Key moments', '<p class="muted">No key moves in this game.</p>', actionBtn);
  const examined = new Set(s.reviewProgress?.examinedPlies ?? []);
  const nextPly = km.find((k) => !examined.has(k.ply))?.ply ?? null;
  return section(
    'Key moments',
    `<ol class="km">${km
      .map((k) => {
        const done = examined.has(k.ply);
        const isNext = !done && k.ply === nextPly && s.reviewProgress?.status === 'in_review';
        const stateTag = done
          ? `<span class="km-state is-done" title="Examined">${icons.check(13)}</span>`
          : isNext
            ? '<span class="km-state is-next" title="Resume here">Next</span>'
            : '';
        return `<li><button class="km-row${done ? ' is-examined' : ''}${isNext ? ' is-next' : ''}" data-action="goto" data-ply="${k.ply}" data-review="1">${classBadge(k.cls, 22)}<span class="km-move">${escapeHtml(k.label)}</span><span class="km-gist">${escapeHtml(k.gist)}</span>${stateTag}${icons.chevronRight(16)}</button></li>`;
      })
      .join('')}</ol>`,
    actionBtn,
  );
}

export function openingBlock(s: AppState): string {
  const { game, repertoire_deviation: deviation } = s.bundle!;
  const rep = game.user_color && deviation ? `<div class="repertoire-note">
    <strong>${escapeHtml(deviation.repertoire_name)}</strong>
    <span>${deviation.deviation_by === 'user' ? 'You' : 'Your opponent'} left the repertoire at
    <button class="link" data-action="goto" data-ply="${deviation.deviation_ply}" data-review="1">ply ${deviation.deviation_ply} · ${escapeHtml(deviation.played_san)}</button>.</span>
    ${deviation.prepared_moves.length ? `<span>Prepared <b>${escapeHtml(deviation.prepared_moves.map(m => m.san).join(', '))}</b></span>` : ''}
  </div>` : '';
  if (game.origin) {
    const origin = game.origin;
    const prefix = origin.ply > 0 ? `Ply ${origin.ply} from ` : 'Start position of ';
    return section(
      'Opening',
      `<p class="op-name">${escapeHtml(prefix)}<button class="link" data-action="openOrigin" data-game="${escapeHtml(origin.game_id)}" data-ply="${origin.ply}" title="Open the source game at this position">${escapeHtml(origin.label.trim() || 'another game')}</button></p>
      <p class="muted small">This game began from that position, so its moves are not a fresh opening. The link opens the source review at the same ply.</p>${rep}`,
    );
  }
  const o = openingReport(game, s.bundle!.analysis);
  const row = (k: string, v: string) => `<div class="kv"><dt>${k}</dt><dd>${v}</dd></div>`;
  const who = (c: Color) => escapeHtml(sideName(s, c));
  return section(
    'Opening',
    `<p class="op-name">${escapeHtml(o.name ?? 'Unknown opening')}${o.eco ? ` <span class="tag">${escapeHtml(o.eco)}</span>` : ''}</p>
    <dl class="kvs">
      ${row('Book depth', `${o.bookMoves} move${o.bookMoves === 1 ? '' : 's'} (${o.bookPlies} plies)`)}
      ${row(rep ? 'Book deviation' : 'First deviation', o.firstDeviation ? `<button class="link" data-action="goto" data-ply="${o.firstDeviation.ply}" data-review="1">${escapeHtml(o.firstDeviation.label)}</button> by ${who(o.firstDeviation.by)}` : '\u2013')}
      ${row('First mistake', o.firstMistake ? `<button class="link" data-action="goto" data-ply="${o.firstMistake.ply}" data-review="1">${escapeHtml(o.firstMistake.label)}</button> by ${who(o.firstMistake.by)}` : 'None')}
      ${row('Eval leaving theory', o.evalWhenLeaving ?? '\u2013')}
    </dl>${rep}`,
  );
}

function extras(s: AppState): string {
  const b = s.bundle!;
  const principlesHtml = renderPrinciplesPanel(b.principles, { w: sideName(s, 'w'), b: sideName(s, 'b') }, s.expanded);

  const moments = conversionMoments(b.game, b.analysis);
  const owner = b.game.user_color;
  const momentRow = (m: ConversionMoment) => {
    const label = owner
      ? m.thrower === owner ? 'Missed win' : 'Swindle'
      : `${m.thrower === 'w' ? 'White' : 'Black'} let it go`;
    const tone = owner ? (m.thrower === owner ? 'missed' : 'saved') : 'neutral';
    const moveNo = `${Math.ceil(m.ply / 2)}${m.thrower === 'w' ? '.' : '\u2026'} ${m.san}`;
    const tip = `${m.thrower === 'w' ? 'White' : 'Black'} went from ${m.before} to ${m.after}${m.recovered ? ', and still won' : ''}. Open this move.`;
    const canConvert = !owner || m.thrower === owner;
    const convertBtn = canConvert
      ? `<button class="cv-convert-btn" data-action="convertChallenge" data-ply="${m.ply}" title="Convert this position from before ${escapeHtml(moveNo)} with the exact original clock">Convert under clock</button>`
      : '';
    return `<li class="cv-item"><button class="cv-row" data-action="goto" data-ply="${m.ply}" data-review="1" title="${escapeHtml(tip)}"><span class="cv-tag" data-tone="${tone}">${escapeHtml(label)}</span><span class="cv-move">${escapeHtml(moveNo)}</span><span class="cv-eval">${escapeHtml(m.before)} \u2192 ${escapeHtml(m.after)}</span>${icons.chevronRight(14)}</button>${convertBtn}</li>`;
  };
  const momentsHtml = moments.length
    ? `<ol class="cv-list">${moments.map(momentRow).join('')}</ol>`
    : '<p class="muted small">No winning position was let go in this game.</p>';
  const conv = (c: Color) => {
    const v = conversion(b.game, b.analysis, c);
    const res = v.result === 'won' ? 'won' : v.result === 'lost' ? 'lost' : v.result === 'drawn' ? 'drew' : 'result unknown';
    return `<div class="conv"><b>${escapeHtml(sideName(s, c))}</b> reached a winning position ${v.reached} time${v.reached === 1 ? '' : 's'}, threw ${v.thrown === 0 ? 'none' : v.thrown} away, and ${res}.</div>`;
  };

  const causeRows = (c: Color) => {
    const m = blunderCauses(b.analysis, c);
    const items = Object.entries(m);
    return `<div class="cause"><b>${escapeHtml(sideName(s, c))}</b>${items.length ? `<ul>${items.map(([k, n]) => `<li>${escapeHtml(CAUSE_LABEL[k] ?? k)} <span class="muted">\u00d7 ${n}</span></li>`).join('')}</ul>` : '<p class="muted small">No serious errors.</p>'}</div>`;
  };

  const tac = (c: Color) => {
    const t = tactics(b.analysis, c);
    const list = (xs: typeof t.found, empty: string) =>
      xs.length ? xs.map((p) => `<button class="link" data-action="goto" data-ply="${p.ply}" data-review="1">${Math.ceil(p.ply / 2)}${p.color === 'w' ? '.' : '\u2026'} ${escapeHtml(p.san)}</button>`).join(', ') : `<span class="muted">${empty}</span>`;
    return `<div class="tac"><b>${escapeHtml(sideName(s, c))}</b><div>Found: ${list(t.found, 'none')}</div><div>Missed: ${list(t.missed, 'none')}</div></div>`;
  };

  return `<section class="sum-section"><div class="sum-h"><h3>Deeper insight</h3></div>
    ${expandable(s, 'principles', 'Principles', principlesHtml)}
    ${expandable(s, 'conversion', `Missed wins and swindles${moments.length ? ` \u00b7 ${moments.length}` : ''}`, conv('w') + conv('b') + momentsHtml)}
    ${expandable(s, 'causes', 'Why the blunders happened', causeRows('w') + causeRows('b'))}
    ${expandable(s, 'tactics', 'Tactics found and missed', tac('w') + tac('b'))}
  </section>`;
}

/** The summary content (spec 2.1). Re-rendered when its inputs change; charts are re-attached. */
export class SummaryView {
  private key = '';
  private graph: EvalGraph | null = null;
  private strip: ClockStrip | null = null;

  constructor(
    private readonly el: HTMLElement,
    private readonly ctl: Controller,
  ) {}

  update(s: AppState): void {
    if (!s.bundle) return;
    const key = JSON.stringify([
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
      <button class="chip-btn" data-action="startSpoilerFree">${icons.eyeOff(14)}<span>Replay without spoilers</span></button>
      <button class="chip-btn" data-action="openExportPgn">${icons.download(14)}<span>Export annotated PGN</span></button>
    </div>`;
    if (!hasEngineAnalysis(b)) {
      this.graph?.destroy();
      this.strip?.destroy();
      this.graph = null;
      this.strip = null;
      this.el.innerHTML = `<section class="sum-coach"><p>No engine analysis yet. Step through the game while the first pass runs; the summary will appear here.</p></section>${sumActions}`;
      return;
    }
    const clockOk = hasClockData(b.game);
    const html = `
      <section class="sum-coach">${s.settings.coach_avatar ? '<span class="coach-avatar" aria-hidden="true"></span>' : ''}<p>${spansToHtml(b.summaryLine, 'best', s.settings)}</p></section>
      ${reviewProgressBlock(s)}
      ${sumActions}
      ${section(
        'Evaluation',
        `<div class="sum-graph" id="sumGraph"></div>${clockOk && s.clockOverlay ? '<div class="sum-strip" id="sumStrip"></div>' : ''}`,
        clockOk
          ? `<button class="switch" role="switch" aria-checked="${s.clockOverlay}" data-action="clockOverlay"><span class="switch-track"><span class="switch-thumb"></span></span><span>Clock</span></button>`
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
    this.el.innerHTML = html;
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
