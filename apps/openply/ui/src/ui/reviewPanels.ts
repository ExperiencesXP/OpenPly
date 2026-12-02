import type { PositionMatch, ReviewTablebaseMove } from '../data/appTypes';
import { formatScore } from '../logic/evalmath';
import { explainGrade } from '../logic/gradeExplain';
import { formatPlayed } from '../logic/library';
import { summarizeSpoilerChoices } from '../logic/spoilerFree';
import type { ThreatTab } from '../logic/threat';
import { KIND_LABEL, SCOPE_LABEL, type SessionKind, type SessionScope } from '../logic/session';
import { plyAnalysis } from '../state/selectors';
import type { AppState } from '../state/store';
import { classLabel } from './format';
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
          <button class="chip-btn" data-action="compareJump" data-id="${escapeHtml(c.id)}" data-idx="0" ${c.idx === 0 ? 'disabled' : ''}>Start</button>
          <button class="chip-btn" data-action="compareStep" data-id="${escapeHtml(c.id)}" data-delta="-1" ${c.idx === 0 ? 'disabled' : ''}>Prev</button>
          <span class="cmp-pos">${c.idx}/${c.ucis.length}</span>
          <button class="chip-btn" data-action="compareStep" data-id="${escapeHtml(c.id)}" data-delta="1" ${c.idx >= c.ucis.length ? 'disabled' : ''}>Next</button>
          <button class="chip-btn" data-action="compareExplore" data-id="${escapeHtml(c.id)}">Explore</button>
        </footer>
      </article>`;
    })
    .join('');

  return `<section class="rv-panel rv-compare" aria-label="Compare candidate moves">
    <header class="rv-panel-head">
      <h3>${icons.columns(16)} Compare candidates · Ply ${cmp.ply || 1}</h3>
      <button class="chip-btn" data-action="closeCompare">${icons.close(14)}<span>Close</span></button>
    </header>
    <p class="rv-muted">Step each line independently from the same position.</p>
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
    body = '<p class="rv-muted">Analysing threat, punishment, and defence…</p>';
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
          <button class="chip-btn" data-action="threatStep" data-delta="-1" ${t.idx === 0 ? 'disabled' : ''}>Prev</button>
          <span class="cmp-pos">${t.idx}/${t.ucis.length}</span>
          <button class="chip-btn" data-action="threatStep" data-delta="1" ${t.idx >= t.ucis.length ? 'disabled' : ''}>Next</button>
        </div>` : ''}`;
  }

  return `<section class="rv-panel rv-threat" aria-label="Opponent threat analysis">
    <header class="rv-panel-head">
      <h3>${icons.shield(16)} Opponent's threat · Ply ${t.ply}</h3>
      <button class="chip-btn" data-action="closeThreat">${icons.close(14)}<span>Close</span></button>
    </header>
    <div class="ox-tabs" role="group" aria-label="Threat view mode">
      ${tabBtn('threat', 'Threat')}
      ${tabBtn('punishment', 'Punishment')}
      ${tabBtn('defence', 'Defence')}
    </div>
    ${body}
  </section>`;
}

/** Feature 3: Play out this position vs Stockfish and compare continuation afterward. */
export function renderPlayoutPanel(s: AppState): string {
  const po = s.playout;
  if (!po) return '';

  if (!po.finished || !po.comparison) {
    const moves = po.moves.map((m) => `<span class="po-mv">${m.ply}. ${escapeHtml(m.san)}</span>`).join(' ');
    return `<section class="rv-panel rv-playout" aria-label="Play out position">
      <header class="rv-panel-head">
        <h3>${icons.swords(16)} Play out from ply ${po.fromPly}</h3>
        <button class="chip-btn" data-action="closePlayout">${icons.close(14)}<span>Close</span></button>
      </header>
      <div class="po-meta">
        <span>Playing ${po.userColor === 'w' ? 'White' : 'Black'} vs Stockfish (${po.rating == null ? 'Full strength' : `${po.rating}`})</span>
      </div>
      <div class="po-controls">
        <label class="po-strength">Strength
          <select id="playoutRating" data-action="playoutSetup">
            ${[800, 1200, 1600, 2000, 2400].map((r) => `<option value="${r}" ${po.rating === r ? 'selected' : ''}>${r}</option>`).join('')}
            <option value="full" ${po.rating == null ? 'selected' : ''}>Full strength</option>
          </select>
        </label>
        <button class="chip-btn" data-action="playoutTakeback" ${po.busy || po.moves.length === 0 ? 'disabled' : ''}>Takeback</button>
        <button class="chip-btn" data-action="playoutHint" ${po.busy ? 'disabled' : ''}>Hint</button>
        <button class="chip-btn" data-primary data-action="finishPlayout" ${po.busy || po.moves.length === 0 ? 'disabled' : ''}>Finish &amp; compare</button>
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

  return `<section class="rv-panel rv-playout" aria-label="Play-out comparison">
    <header class="rv-panel-head">
      <h3>${icons.swords(16)} Play-out vs Original</h3>
      <button class="chip-btn" data-action="closePlayout">${icons.close(14)}<span>Back to review</span></button>
    </header>
    <div class="po-summary">
      <span>Original: <b>${escapeHtml(cmp.originalResult)}</b>${cmp.originalEndScore ? ` (${formatScore(cmp.originalEndScore)})` : ''}</span>
      <span>Play-out: <b>${escapeHtml(cmp.practiceResult)}</b>${cmp.practiceAccuracy != null ? ` · ${cmp.practiceAccuracy.toFixed(1)}% acc.` : ''}</span>
      <span>${cmp.firstDivergence == null ? 'Matched original moves' : `First divergence at half-move ${cmp.firstDivergence + 1}`}</span>
    </div>
    <div class="po-table-wrap">
      <table class="po-table">
        <thead><tr><th>Move</th><th>Original</th><th>Play-out</th></tr></thead>
        <tbody>${rows || '<tr><td colspan="3">No moves compared.</td></tr>'}</tbody>
      </table>
    </div>
    <div class="po-save-row">
      <input id="playoutBranchName" type="text" placeholder="Branch name (optional)" maxlength="60">
      <button class="chip-btn" data-action="savePlayoutBranch">${icons.gitBranch(14)}<span>Save variation</span></button>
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
      <td>${escapeHtml(r.chosenSan)}${r.matchedOriginal ? ' <span class="sf-tag">Matched</span>' : ''}${r.matchedBest ? ' <span class="sf-tag is-best">Best</span>' : ''}</td>
      <td>${escapeHtml(r.bestSan ?? '–')}</td>
    </tr>`)
    .join('');

  return `<section class="rv-panel rv-spoiler-reveal" aria-label="Spoiler-free comparison">
    <header class="rv-panel-head">
      <h3>${icons.eye(16)} Choices vs Original</h3>
      <button class="chip-btn" data-action="exitSpoilerFree">${icons.close(14)}<span>Done</span></button>
    </header>
    <p class="rv-muted">${summary.total === 0 ? 'No moves guessed before reveal.' : `${summary.matchedOriginal}/${summary.total} matched the game move · ${summary.matchedBest}/${summary.total} matched engine best.`}</p>
    ${summary.rows.length > 0 ? `<div class="po-table-wrap"><table class="po-table"><thead><tr><th>Original</th><th>Your choice</th><th>Engine best</th></tr></thead><tbody>${rows}</tbody></table></div>` : ''}
  </section>`;
}

/** Feature 8: Detailed grade explanation + deeper-pass grade-change badge. */
export function renderGradeExplainCard(s: AppState): string {
  if (!s.bundle || !s.gradeExplainOpen) return '';
  const p = plyAnalysis(s);
  if (!p) return '';
  const exp = explainGrade(s.bundle, p.ply, s.gradeChanges[p.ply] ?? null, s.analysis, s.settings);
  if (!exp) return '';

  const change = exp.gradeChange;
  const changeHtml = change
    ? `<div class="ge-change" role="status">
        <strong>Grade changed on a deeper pass:</strong>
        ${classBadge(change.fromClass, 14)} ${escapeHtml(classLabel(s.settings, change.fromClass))}
        → ${classBadge(change.toClass, 14)} ${escapeHtml(classLabel(s.settings, change.toClass))}
      </div>`
    : '';
  const b = exp.boundary;
  const boundaryHtml = b
    ? `<div><dt>On a grade boundary</dt><dd>${b.lossPct.toFixed(1)}% vs the ${b.cutoffPct.toFixed(0)}% ${escapeHtml(classLabel(s.settings, b.below))} / ${escapeHtml(classLabel(s.settings, b.above))} cutoff${b.checkedDepth ? `<small>Re-checked at depth ${b.checkedDepth} with a fresh hash</small>` : ''}</dd></div>`
    : '';

  return `<section class="ge-card" aria-label="Grade explanation">
    ${changeHtml}
    <dl class="ge-grid">
      <div><dt>Evaluation loss</dt><dd>${exp.epLossPct.toFixed(1)}% EP (${escapeHtml(exp.scoreBeforeText)} → ${escapeHtml(exp.scoreAfterText)})</dd></div>
      <div><dt>Move accuracy</dt><dd>${exp.moveAccuracy.toFixed(1)}%</dd></div>
      <div><dt>Rule applied</dt><dd><b>${escapeHtml(exp.ruleTitle)}</b><small>${escapeHtml(exp.ruleDetail)}</small></dd></div>
      ${exp.overriddenBand ? `<div><dt>Loss band overridden</dt><dd>${escapeHtml(classLabel(s.settings, exp.overriddenBand))} → ${escapeHtml(classLabel(s.settings, exp.cls))}</dd></div>` : ''}
      <div><dt>Depth &amp; source</dt><dd>Depth ${exp.positionDepth} · ${escapeHtml(exp.sourceLabel)}${exp.provisional ? ' · refining…' : ''}${exp.cloudNote ? `<small>${escapeHtml(exp.cloudNote)}</small>` : ''}</dd></div>
      ${boundaryHtml}
      <div><dt>Rules version</dt><dd><code>${escapeHtml(exp.rulesVersion)}</code></dd></div>
    </dl>
  </section>`;
}

/** Feature 6: Tablebase view for legal moves in eligible positions, with 50-move rule accounting. */
export function renderTablebasePanel(s: AppState): string {
  const tb = s.tablebase;
  if (!tb.open) return '';

  let body = '';
  if (tb.loading) {
    body = '<p class="rv-muted">Checking tablebase…</p>';
  } else if (tb.error) {
    body = `<p class="is-wrong" role="alert">${escapeHtml(tb.error)}</p>`;
  } else if (tb.report) {
    const r = tb.report;
    if (!r.eligible) {
      body = `<p class="rv-muted">${escapeHtml(r.reason ?? 'Position is not eligible for Syzygy tablebases.')}</p>`;
    } else if (r.requires_opt_in) {
      body = `<p class="rv-muted">${escapeHtml(r.reason ?? '')}</p>
        <button class="chip-btn" data-primary data-action="enableTablebase">Enable tablebase lookup</button>`;
    } else {
      const outcomeBadge = r.outcome
        ? `<span class="tb-outcome is-${escapeHtml(r.outcome)}">${escapeHtml(r.outcome.toUpperCase())}${r.fifty_move_draw ? ' · 50-move rule' : ''}</span>`
        : '';
      const row = (m: ReviewTablebaseMove) => `<tr>
        <td><button class="link" data-action="playTablebaseMove" data-uci="${escapeHtml(m.uci)}">${escapeHtml(m.san)}</button></td>
        <td><span class="tb-outcome is-${escapeHtml(m.outcome)}">${escapeHtml(m.outcome)}</span>${m.fifty_move_draw ? ' <span class="tb-50">50-move</span>' : ''}${m.zeroing ? ' <span class="tb-zero" title="Resets 50-move clock">0-clock</span>' : ''}</td>
        <td>${m.dtz != null ? m.dtz : '–'}</td>
        <td>${m.dtm != null ? m.dtm : '–'}</td>
      </tr>`;
      body = `<div class="tb-summary">
          ${outcomeBadge}
          <span>${r.piece_count} pieces · 50-move clock ${r.halfmove_clock}/100 (${r.plies_to_fifty} plies left)</span>
        </div>
        <div class="po-table-wrap"><table class="po-table">
          <thead><tr><th>Move</th><th>Outcome</th><th>DTZ</th><th>DTM</th></tr></thead>
          <tbody>${r.moves.map(row).join('')}</tbody>
        </table></div>`;
    }
  }

  return `<section class="rv-panel rv-tablebase" aria-label="Tablebase view">
    <header class="rv-panel-head">
      <h3>${icons.tablebase(16)} Tablebase (Syzygy)</h3>
      <button class="chip-btn" data-action="toggleTablebase">${icons.close(14)}<span>Close</span></button>
    </header>
    ${body}
  </section>`;
}

/** Feature 7: Review-owned archive position lookup returning exact game/ply links. */
export function renderFindInGamesPanel(s: AppState): string {
  const pm = s.positionMatches;
  if (!pm.open) return '';

  let body = '';
  if (pm.loading) {
    body = '<p class="rv-muted">Searching archived games…</p>';
  } else if (pm.error) {
    body = `<p class="is-wrong" role="alert">${escapeHtml(pm.error)}</p>`;
  } else if (pm.result) {
    const res = pm.result;
    if (res.matches.length === 0) {
      body = '<p class="rv-muted">No archived games reach this position.</p>';
    } else {
      const items = res.matches
        .map((m: PositionMatch) => `<li class="pm-item">
          <button class="pm-link" data-action="openGame" data-id="${escapeHtml(m.game_id)}" data-ply="${m.ply}">
            <span class="pm-players">${escapeHtml(m.white)} vs ${escapeHtml(m.black)}</span>
            <span class="pm-meta">Ply ${m.ply}${m.played_san ? ` · next ${escapeHtml(m.played_san)}` : ''} · ${escapeHtml(m.result)}${m.started_at ? ` · ${escapeHtml(formatPlayed(m.started_at, Date.now()))}` : ''}${m.is_current_game ? ' · current game' : ''}</span>
          </button>
        </li>`)
        .join('');
      body = `<p class="rv-muted">${res.total_matches} ${res.total_matches === 1 ? 'match' : 'matches'} across your archived games</p>
        <ul class="pm-list">${items}</ul>`;
    }
  }

  return `<section class="rv-panel rv-find-games" aria-label="Find this position in my games">
    <header class="rv-panel-head">
      <h3>${icons.search(16)} This position in my games</h3>
      <button class="chip-btn" data-action="toggleFindInGames">${icons.close(14)}<span>Close</span></button>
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
  return `<section class="rv-panel rv-session" aria-label="Review across games">
    <div class="rv-panel-head">
      <h3>${icons.library(16)} Review across games</h3>
      <button class="chip-btn" data-action="toggleSessionSetup">${icons.close(14)}<span>Close</span></button>
    </div>
    <p class="rv-muted">Step through your own moves of one kind in your recent analysed games, with the coach, one after another.</p>
    <div class="ss-row"><span class="ss-label">What</span>${seg('sessionKind', setup.spec.kind, kinds)}</div>
    <div class="ss-row"><span class="ss-label">Where</span>${seg('sessionScope', setup.spec.scope, scopes)}</div>
    ${setup.error ? `<p class="rv-muted" role="status">${escapeHtml(setup.error)}</p>` : ''}
    <div class="ss-go"><button class="chip-btn" data-primary data-action="startSession" ${setup.loading ? 'disabled' : ''}>${icons.play(12)}<span>${setup.loading ? 'Collecting moves…' : 'Start'}</span></button></div>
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
  return `<div class="session-bar" role="navigation" aria-label="Review across games">
    <div class="sb-main">
      <span class="sb-title">${escapeHtml(session.title)}</span>
      <button class="sb-where link" data-action="sessionStep" data-delta="0" title="Open this stop"${here && s.ply === stop.ply ? ' aria-current="true"' : ''}>${classBadge(stop.cls, 14)}<span>${escapeHtml(stop.opponent)} \u00b7 ${escapeHtml(moveNo)}</span></button>
    </div>
    <div class="sb-nav">
      <button class="icon-btn" data-action="sessionStep" data-delta="-1" aria-label="Previous stop" ${session.index === 0 ? 'disabled' : ''}>${icons.prev(16)}</button>
      <span class="sb-count" aria-live="polite">${session.index + 1} / ${session.stops.length}</span>
      <button class="icon-btn" data-action="sessionStep" data-delta="1" aria-label="Next stop" ${last ? 'disabled' : ''}>${icons.next(16)}</button>
      <button class="icon-btn" data-action="endSession" aria-label="End the session" title="End the session">${icons.close(16)}</button>
    </div>
  </div>`;
}
