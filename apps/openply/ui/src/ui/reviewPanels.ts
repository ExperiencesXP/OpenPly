import type { PositionMatch, ReviewTablebaseMove } from '../data/appTypes';
import { formatScore, toWhitePov } from '../logic/evalmath';
import { explainGrade } from '../logic/gradeExplain';
import { formatPlayed } from '../logic/library';
import { summarizeSpoilerChoices } from '../logic/spoilerFree';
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
import { plyAnalysis, turnOf } from '../state/selectors';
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

const pctText = (ep: number) => `${Math.round(Math.max(0, Math.min(1, ep)) * 100)}%`;

/** "Ask why not…": pick any legal move, get the engine-checked verdict and its refutation. */
export function renderWhyNotPanel(s: AppState): string {
  const w = s.whyNot;
  if (!w) return '';
  const played = w.playedSan ? ` instead of <strong>${escapeHtml(w.playedSan)}</strong>` : '';
  let body = '';
  if (w.phase === 'pick' || w.phase === 'error') {
    body = `
      <p class="rv-muted">Play any legal move on the board${played}, or type it (SAN like <code>Nf3</code> or UCI like <code>g1f3</code>). The game itself is not changed.</p>
      <form class="wn-ask" data-whynot-form>
        <label class="sr-only" for="whyNotInput">Move to ask about</label>
        <input id="whyNotInput" class="wn-input" type="text" inputmode="text" autocomplete="off" spellcheck="false" placeholder="e.g. Nf3" maxlength="12">
        <button class="chip-btn" type="submit" data-action="whyNotSubmit">Ask why not</button>
      </form>
      ${w.error ? `<p class="is-wrong" role="alert">${escapeHtml(w.error)}</p>` : ''}`;
  } else if (w.phase === 'loading') {
    body = `<p class="rv-muted" role="status">Checking <strong>${escapeHtml(w.candidateSan ?? '')}</strong> with the local engine…</p>`;
  } else if (w.report) {
    const r = w.report;
    const note = r.note;
    const cls = r.class;
    const head = r.is_best
      ? `${spansToHtml(note.headline.slice(0, 1), cls, s.settings)} is the engine’s top choice.`
      : spansToHtml([...note.headline, { kind: 'text', text: '{a:class}.' }], cls, s.settings);
    const stats: string[] = [];
    if (r.candidate.score) stats.push(`<span>Eval after ${escapeHtml(r.candidate.san)}: <b>${escapeHtml(formatScore(toWhitePov(r.candidate.score, turnOf(r.fen))))}</b></span>`);
    if (r.best && !r.is_best && r.best.score) stats.push(`<span>Best ${escapeHtml(r.best.san)}: <b>${escapeHtml(formatScore(toWhitePov(r.best.score, turnOf(r.fen))))}</b></span>`);
    if (r.ep_loss_vs_best != null && !r.is_best) stats.push(`<span>Expected points lost: <b>${pctText(r.ep_loss_vs_best)}</b></span>`);
    if (r.ep_delta_vs_played != null && !r.is_played && r.played) {
      const d = r.ep_delta_vs_played;
      const word = Math.abs(d) < 0.005 ? 'about equal to' : d > 0 ? `${pctText(d)} better than` : `${pctText(-d)} worse than`;
      stats.push(`<span>${escapeHtml(word)} ${escapeHtml(r.played.san)}</span>`);
    }
    const motifs = [...new Set([...r.refutation_motifs, ...r.opponent_threats])];
    const motifChips = motifs.length
      ? `<p class="wn-motifs"><span class="rv-muted">Opponent’s tactics:</span> ${motifs.map((m) => `<span class="wn-motif">${escapeHtml(motifLabel(m))}</span>`).join(' ')}</p>`
      : '';
    const created = r.motifs_created.length
      ? `<p class="wn-motifs"><span class="rv-muted">${escapeHtml(r.candidate.san)} creates:</span> ${r.motifs_created.map((m) => `<span class="wn-motif is-own">${escapeHtml(motifLabel(m))}</span>`).join(' ')}</p>`
      : '';
    const moves = w.sans
      .map((san, idx) => `<button class="cmp-mv${idx + 1 === w.idx ? ' is-at' : ''}${idx === 0 ? ' is-candidate' : ''}" data-action="whyNotJump" data-idx="${idx + 1}">${escapeHtml(san)}</button>`)
      .join(' ');
    const refuteLabel = note.buttons[0]?.label ?? 'Show refutation';
    const source = r.source === 'engine' ? `Local engine, depth ${r.depth}` : r.source === 'preview' ? 'Stored engine lines (preview)' : 'Stored engine lines';
    body = `
      <p class="wn-head">${classBadge(cls, 16, classLabel(s.settings, cls))}<span>${head}</span></p>
      <p class="rv-threat-note">${spansToHtml(note.why, cls, s.settings)}</p>
      ${note.better.length ? `<p class="rv-threat-note wn-better">${spansToHtml(note.better, cls, s.settings)}</p>` : ''}
      ${stats.length ? `<p class="wn-stats">${stats.join('')}</p>` : ''}
      ${motifChips}${created}
      ${w.sans.length > 1 ? `<div class="rv-step-row"><button class="chip-btn" data-action="whyNotRefutation" ${w.idx >= 2 ? 'aria-pressed="true"' : ''}>${icons.crosshair(14)}<span>${escapeHtml(refuteLabel)}</span></button></div>` : ''}
      ${w.sans.length > 0 ? `<div class="cmp-line" aria-label="Candidate line">${moves}</div>
        <div class="rv-step-row">
          <button class="chip-btn" data-action="whyNotStep" data-delta="-1" ${w.idx === 0 ? 'disabled' : ''}>Prev</button>
          <span class="cmp-pos">${w.idx}/${w.ucis.length}</span>
          <button class="chip-btn" data-action="whyNotStep" data-delta="1" ${w.idx >= w.ucis.length ? 'disabled' : ''}>Next</button>
        </div>` : ''}
      ${note.deeper.length ? `<ul class="deeper wn-deeper">${note.deeper.map((row) => `<li>${spansToHtml(row, cls, s.settings)}</li>`).join('')}</ul>` : ''}
      <p class="rv-muted wn-source">${escapeHtml(source)} · no language model involved.</p>
      <div class="rv-step-row"><button class="chip-btn" data-action="whyNotAgain">Ask about another move</button></div>`;
  }
  return `<section class="rv-panel rv-whynot" aria-label="Why not this move">
    <header class="rv-panel-head">
      <h3>${icons.info(16)} Why not…? · Ply ${w.ply}</h3>
      <button class="chip-btn" data-action="closeWhyNot">${icons.close(14)}<span>Close</span></button>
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
        ? '<span class="dj-badge is-good">Accurate</span>'
        : evalDelta > 0
          ? '<span class="dj-badge is-warn">Too optimistic</span>'
          : '<span class="dj-badge is-info">Too pessimistic</span>';
      const moveVerdict = e.matchedBest
        ? '<span class="dj-badge is-good">Matched engine best</span>'
        : '<span class="dj-badge is-warn">Missed engine best</span>';
      const confLabel = CONFIDENCE_OPTIONS.find((c) => c.level === e.confidence)?.label ?? `Level ${e.confidence}`;
      const defenseAlert = e.missedDefense
        ? `<div class="dj-alert is-warn" role="status"><strong>Defensive resource missed:</strong> You assessed ${escapeHtml(evalLabelText(e.userEval))} and picked ${escapeHtml(e.candidateSan)}, while the engine recommended ${escapeHtml(e.engineBestSan ?? 'another defence')}.</div>`
        : '';
      body = `
        <div class="dj-compare">
          <div class="dj-cmp-card">
            <span class="dj-k">Evaluation</span>
            <div class="dj-v"><b>You:</b> ${escapeHtml(evalLabelText(e.userEval))} · <b>Engine:</b> ${escapeHtml(e.engineEvalLabel ? evalLabelText(e.engineEvalLabel) : '–')}</div>
            ${evalVerdict}
          </div>
          <div class="dj-cmp-card">
            <span class="dj-k">Candidate move</span>
            <div class="dj-v"><b>You:</b> ${escapeHtml(e.candidateSan)} · <b>Best:</b> ${escapeHtml(e.engineBestSan ?? '–')}${e.playedSan ? ` · <b>Game:</b> ${escapeHtml(e.playedSan)}` : ''}</div>
            ${moveVerdict}
          </div>
          <div class="dj-cmp-card">
            <span class="dj-k">Confidence</span>
            <div class="dj-v">${escapeHtml(confLabel)}</div>
          </div>
        </div>
        ${defenseAlert}
        ${e.reasoning ? `<div class="dj-note"><span class="dj-k">Your reasoning</span><p>${escapeHtml(e.reasoning)}</p></div>` : ''}
        ${e.coachSummary ? `<div class="dj-note"><span class="dj-k">Coach comparison</span><p>${escapeHtml(e.coachSummary)}</p></div>` : ''}
        <div class="dj-actions">
          <button class="chip-btn" data-action="journalNewAssessment">${icons.edit(13)}<span>Re-assess ply ${e.ply}</span></button>
          <button class="chip-btn" data-action="journalTab" data-tab="calibration"><span>View calibration</span></button>
        </div>`;
    } else if (j.draft) {
      const d = j.draft;
      const evalPills = EVAL_OPTIONS.map(
        (opt) => `<button type="button" class="dj-pill" data-action="journalEval" data-eval="${opt.id}" aria-pressed="${d.userEval === opt.id}">${escapeHtml(opt.label)}</button>`,
      ).join('');
      const confPills = CONFIDENCE_OPTIONS.map(
        (opt) => `<button type="button" class="dj-pill" data-action="journalConf" data-conf="${opt.level}" aria-pressed="${d.confidence === opt.level}" title="${escapeHtml(opt.label)}">${Math.round(opt.expected * 100)}%</button>`,
      ).join('');
      const tagPills = DECISION_TAGS.map(
        (t) => `<button type="button" class="dj-pill" data-action="journalTag" data-tag="${t.id}" aria-pressed="${d.tags.includes(t.id)}">${escapeHtml(t.label)}</button>`,
      ).join('');
      body = `
        <p class="rv-muted">Ply ${d.ply} (${d.color === 'w' ? 'White' : 'Black'} to move) · Engine &amp; grades hidden until you save.</p>
        <div class="dj-field">
          <span class="dj-k">1. Your evaluation</span>
          <div class="dj-pills" role="group" aria-label="Your evaluation">${evalPills}</div>
        </div>
        <div class="dj-field">
          <label class="dj-k" for="journalMoveInput">2. Candidate move (play on board or type SAN/UCI)</label>
          <input id="journalMoveInput" class="dj-input" type="text" value="${escapeHtml(d.candidateSan)}" placeholder="e.g. Nf3 or e2e4" autocomplete="off" spellcheck="false" />
        </div>
        <div class="dj-field">
          <span class="dj-k">3. Confidence</span>
          <div class="dj-pills" role="group" aria-label="Confidence level">${confPills}</div>
        </div>
        <div class="dj-field">
          <span class="dj-k">Focus tags (optional)</span>
          <div class="dj-pills" role="group" aria-label="Decision tags">${tagPills}</div>
        </div>
        <div class="dj-field">
          <label class="dj-k" for="journalReasoning">4. Reasoning</label>
          <textarea id="journalReasoning" class="dj-textarea" rows="3" placeholder="What threat, plan, or tactical resource drives your choice?">${escapeHtml(d.reasoning)}</textarea>
        </div>
        ${j.error ? `<p class="is-wrong" role="alert">${escapeHtml(j.error)}</p>` : ''}
        <div class="dj-actions">
          <button class="chip-btn" data-primary data-action="journalSubmit">${icons.eye(14)}<span>Save &amp; reveal engine</span></button>
        </div>`;
    } else {
      body = '<p class="rv-muted">Step to a move to log a decision.</p>';
    }
  } else if (j.tab === 'calibration') {
    const rep = computeCalibrationReport(j.entries);
    if (rep.revealedEntries === 0) {
      body = '<p class="rv-muted">Log and reveal your first decision to start tracking calibration over time.</p>';
    } else {
      const pct = (v: number | null) => (v == null ? '–' : `${Math.round(v * 100)}%`);
      const gapText = rep.calibrationGap == null
        ? '–'
        : rep.calibrationGap >= 0.1
          ? `+${Math.round(rep.calibrationGap * 100)}% over`
          : rep.calibrationGap <= -0.1
            ? `${Math.round(rep.calibrationGap * 100)}% under`
            : 'Calibrated';
      const patternsHtml = rep.patterns.length > 0
        ? `<div class="dj-patterns">${rep.patterns
            .map(
              (p) => `<div class="dj-pattern is-${p.tone}"><strong>${escapeHtml(p.title)}</strong><p>${escapeHtml(p.detail)}</p></div>`,
            )
            .join('')}</div>`
        : '<p class="rv-muted">Log a few more decisions to detect calibration patterns (overconfidence, missed defenses, eval bias).</p>';
      const bucketRows = rep.buckets
        .filter((b) => b.count > 0)
        .map(
          (b) => `<tr><td>${escapeHtml(b.label)}</td><td>${b.count}</td><td>${b.expectedPct}%</td><td>${b.moveHitPct == null ? '–' : `${b.moveHitPct}%`}</td><td>${b.evalHitPct == null ? '–' : `${b.evalHitPct}%`}</td></tr>`,
        )
        .join('');
      body = `
        <div class="dj-stats">
          <div class="dj-stat"><b>${rep.revealedEntries}</b><span>Logged</span></div>
          <div class="dj-stat"><b>${pct(rep.moveHitRate)}</b><span>Best move</span></div>
          <div class="dj-stat"><b>${pct(rep.evalAccuracyRate)}</b><span>Eval match</span></div>
          <div class="dj-stat"><b>${escapeHtml(gapText)}</b><span>Calibration</span></div>
          <div class="dj-stat"><b>${rep.missedDefenseCount}</b><span>Missed defense</span></div>
        </div>
        ${patternsHtml}
        ${bucketRows ? `<div class="po-table-wrap"><table class="po-table"><thead><tr><th>Confidence</th><th>N</th><th>Exp.</th><th>Move</th><th>Eval</th></tr></thead><tbody>${bucketRows}</tbody></table></div>` : ''}`;
    }
  } else {
    if (j.entries.length === 0) {
      body = '<p class="rv-muted">No journal entries yet.</p>';
    } else {
      const items = j.entries
        .slice(0, 40)
        .map((e) => {
          const flags = [
            e.matchedBest ? '<span class="dj-badge is-good">Best</span>' : '<span class="dj-badge is-warn">Missed</span>',
            e.missedDefense ? '<span class="dj-badge is-warn">Defense</span>' : '',
          ].filter(Boolean).join(' ');
          return `<li class="dj-log-item">
            <div class="dj-log-head">
              <button class="link" data-action="openGame" data-id="${escapeHtml(e.gameId)}" data-ply="${e.ply}">Ply ${e.ply} · ${escapeHtml(e.candidateSan)} vs ${escapeHtml(e.engineBestSan ?? '–')}</button>
              <span class="dj-log-meta">${escapeHtml(evalLabelText(e.userEval))} / ${escapeHtml(e.engineEvalLabel ? evalLabelText(e.engineEvalLabel) : '–')} · ${Math.round((CONFIDENCE_OPTIONS.find((c) => c.level === e.confidence)?.expected ?? 0.6) * 100)}%</span>
            </div>
            <div class="dj-log-foot">
              <span>${flags}</span>
              ${e.reasoning ? `<span class="dj-log-reason">${escapeHtml(e.reasoning)}</span>` : ''}
              <button class="icon-btn" data-action="journalDeleteEntry" data-id="${escapeHtml(e.id)}" aria-label="Delete entry" title="Delete entry">${icons.close(12)}</button>
            </div>
          </li>`;
        })
        .join('');
      body = `<ul class="dj-log">${items}</ul>`;
    }
  }

  return `<section class="rv-panel rv-journal" aria-label="Decision journal and calibration">
    <header class="rv-panel-head">
      <h3>${icons.edit(16)} Decision journal</h3>
      <button class="chip-btn" data-action="closeDecisionJournal">${icons.close(14)}<span>Close</span></button>
    </header>
    <div class="ox-tabs" role="group" aria-label="Decision journal views">
      ${tabBtn('entry', 'Assess & Compare')}
      ${tabBtn('calibration', 'Calibration')}
      ${tabBtn('history', `Log (${j.entries.length})`)}
    </div>
    ${body}
  </section>`;
}

