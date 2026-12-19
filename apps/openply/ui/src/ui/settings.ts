import { DEFAULT_CLASS_LABELS, DEFAULT_PAUSE_TYPES, PAUSE_TYPES, MOVE_CLASSES, type PauseType, type ArrowMode, type MoveClass, type ReviewSettings } from '../data/types';
import { handleVoiceAction, voiceSection, type FullVoiceMenu } from './voiceSettings';
import { ladderDepths } from '../logic/queue';
import type { Controller } from '../state/actions';
import type { AppState } from '../state/store';
import { classBadge, escapeHtml, icons } from './icons';

/**
 * Review settings (docs/review-spec.md 2.3), rendered as sections so the same markup serves the
 * review's quick drawer and the Settings screen. Controls carry `data-action`; `handleSettingsAction`
 * is the one place that turns those clicks into controller calls.
 */

export function seg<K extends keyof ReviewSettings>(
  s: ReviewSettings,
  key: K,
  options: { value: string; label: string; title?: string }[],
  label: string,
): string {
  return `<div class="seg" role="group" aria-label="${escapeHtml(label)}">${options
    .map(
      (o) =>
        `<button data-action="set" data-key="${key}" data-value="${o.value}" aria-pressed="${String(s[key]) === o.value}" ${o.title ? `title="${escapeHtml(o.title)}"` : ''}>${escapeHtml(o.label)}</button>`,
    )
    .join('')}</div>`;
}

export function toggle(s: ReviewSettings, key: keyof ReviewSettings, label: string, hint = ''): string {
  const on = Boolean(s[key]);
  return `<div class="set-row"><div class="set-text"><span class="set-label">${escapeHtml(label)}</span>${hint ? `<span class="set-hint">${escapeHtml(hint)}</span>` : ''}</div>
    <button class="switch" role="switch" aria-checked="${on}" aria-label="${escapeHtml(label)}" data-action="toggleSetting" data-key="${key}"><span class="switch-track"><span class="switch-thumb"></span></span></button></div>`;
}

export function row(label: string, control: string, hint = ''): string {
  return `<div class="set-row is-stack"><div class="set-text"><span class="set-label">${escapeHtml(label)}</span>${hint ? `<span class="set-hint">${escapeHtml(hint)}</span>` : ''}</div>${control}</div>`;
}

function pauseSettings(st: ReviewSettings): string {
  const selected: readonly PauseType[] = st.pause_on_move_types ?? DEFAULT_PAUSE_TYPES;
  const boxes = PAUSE_TYPES.map((type) => {
    const label = type === 'book_end' ? 'Book end' : type === 'tricky' ? 'Tricky (!?)' : DEFAULT_CLASS_LABELS[type];
    return `<label><input type="checkbox" data-action="pauseType" value="${type}" ${selected.includes(type) ? 'checked' : ''}> ${label}</label>`;
  }).join('');
  return row('Pause on chosen move types', `
    <div class="pause-types" role="group" aria-label="Pause on chosen move types">${boxes}</div>
    ${seg(st, 'highlight_key_moves_for', [
      { value: 'me', label: 'My moves only' },
      { value: 'opponent', label: 'Opponent' },
      { value: 'both', label: 'Both' },
    ], 'Pause and highlight moves for')}`,
    'Next key move (↓), previous (↑), Tour and autoplay use these stops. Book end marks the last book move. Clear all to play through.');
}

export function boardCoachSection(st: ReviewSettings): string {
  const norm: ReviewSettings = {
    ...st,
    coach_addressing: st.coach_addressing ?? 'you',
    game_owner_scope: st.game_owner_scope ?? 'archive',
  };
  return `<section>
    <h3>Board and coach</h3>
    ${row('Arrows', seg(norm, 'arrows', [
      { value: 'both', label: 'Both' },
      { value: 'coach', label: 'Coach' },
      { value: 'best', label: 'Best move' },
      { value: 'off', label: 'Off' },
    ], 'Arrows'), 'Green is the better move, red a threat, orange the main idea, blue the opponent\u2019s plan.')}
    ${toggle(norm, 'show_class_on_board', 'Show class on board', 'A badge on the square the piece moved to.')}
    ${pauseSettings(norm)}
    ${toggle(norm, 'show_time_per_move', 'Show time spent per move', 'Think time and the gap to an even pace.')}
    ${row('Eval bar location', seg(norm, 'eval_bar_location', [
      { value: 'auto', label: 'Auto' },
      { value: 'left', label: 'Left' },
      { value: 'right', label: 'Right' },
    ], 'Eval bar location'), 'Auto: right of the board on wide windows, left on narrow ones.')}
    ${toggle(norm, 'coach_avatar', 'Coach avatar')}
    ${row('Coach refers to players as', seg(norm, 'coach_addressing', [
      { value: 'you', label: 'You' },
      { value: 'colors', label: 'White & Black' },
      { value: 'names', label: 'Usernames' },
    ], 'Coach refers to players as'), 'How the coach names each side in move notes and the summary. \u201cYou\u201d falls back to White and Black when neither side is marked as you.')}
    ${row('Marking yourself in a game', seg(norm, 'game_owner_scope', [
      { value: 'archive', label: 'Save to library' },
      { value: 'session', label: 'This review only' },
    ], 'Marking yourself in a game'), 'Whether marking White or Black as you updates Library and Insights, or stays in the current review.')}
  </section>`;
}

export { handleVoiceChange, handleVoiceInput, voiceSection } from './voiceSettings';

export function analysisSection(st: ReviewSettings, opts: { recompute: boolean }): string {
  const recompute = opts.recompute
    ? `<div class="set-row"><div class="set-text"><span class="set-label">Recompute analysis</span><span class="set-hint">Runs the engine again on the open game at the chosen depth.</span></div>
        <button class="chip-btn" data-action="recompute">${icons.retry(14)}<span>Recompute</span></button></div>`
    : '';
  const [fast, deep, maximum] = ladderDepths(st.engine_depths);
  return `<section>
    <h3>Analysis</h3>
    ${row('Depth', seg(st, 'analysis_depth', [
      { value: 'fast', label: `Fast \u00b7 ${fast}`, title: `One quick pass to depth ${fast}. The summary opens at once.` },
      { value: 'deep', label: `Deep \u00b7 ${deep}`, title: `Adds a second pass to depth ${deep}.` },
      { value: 'maximum', label: `Maximum \u00b7 ${maximum}`, title: `Goes on to depth ${maximum}. The slowest, and the most exact.` },
    ], 'Analysis depth'), `How deep the engine goes when you analyse a game, one or many. It stops there, and any game can be deepened later, from its review or the Library.`)}
    ${recompute}
    ${row('Accuracy method', seg(st, 'accuracy_method', [
      { value: 'lichess', label: 'Lichess (default)' },
      { value: 'chess_com_style', label: 'chess.com-style', title: 'An approximation: chess.com does not publish its formula' },
    ], 'Accuracy method'), st.accuracy_method === 'lichess' ? 'Lichess\u2019s published formula, exactly.' : 'Built on expected points. chess.com does not publish its maths, so this is a documented approximation.')}
  </section>`;
}

/**
 * Lichess cloud evaluations: the one opt-in that sends anything off this machine. The text says
 * exactly what is sent and what the realistic gain is (openings only).
 */
export function cloudSection(st: ReviewSettings): string {
  const lichessOn = st.cloud_evals === true;
  const cdbOn = st.cloud_cdb_evals === true;
  const anyOn = lichessOn || cdbOn;
  return `<section>
    <h3>Cloud evaluations</h3>
    <p class="set-hint pad">Lichess and chessdb.cn keep databases of positions that have already been analysed. A lookup can be instant and deep, but it is a lookup, not a search: coverage is best in openings. OpenPly asks Lichess first, then chessdb.cn, and remembers each answer separately in your archive.</p>
    ${toggle(st, 'cloud_evals', 'Use Lichess cloud evaluations', 'Show available Lichess scores on the review board while local analysis runs. Mainly speeds up openings. Position lookups send the FEN to Lichess and are cached in your archive.')}
    ${toggle(st, 'cloud_cdb_evals', 'Use chessdb.cn evaluations', 'Off by default. A second cache after Lichess. Only querypv results with a real reported depth seed analysis; queryall is never given an invented depth. Lookups use learn=0 and never queue your positions for public analysis.')}
    ${toggle(st, 'cloud_import_evals', 'Keep Lichess’s own analysis when importing Lichess games', 'Off by default. Lichess exports its per-move evaluations for the games it analysed; OpenPly keeps them and seeds the review, so those games need fewer local passes.')}
    <p class="set-hint pad">${anyOn ? `On. Only the FEN of each position OpenPly looks up — the board and whose turn it is — leaves this computer, one request per provider at a time and at most one per second${lichessOn ? ' to lichess.org' : ''}${lichessOn && cdbOn ? ' and' : ''}${cdbOn ? ' to chessdb.cn' : ''}, and nothing else is sent: no game, player names, account or computer details. Turn both off and OpenPly stops asking.` : 'Off. Nothing about your games leaves this computer; every position is analysed by the engine here.'}</p>
  </section>`;
}

export function appearanceSection(st: ReviewSettings): string {
  return `<section>
    <h3>Appearance</h3>
    ${row('Theme', seg(st, 'theme', [
      { value: 'dark', label: 'Dark' },
      { value: 'light', label: 'Light' },
    ], 'Theme'))}
  </section>`;
}

export function layersSection(st: ReviewSettings): string {
  return `<section>
    <h3>Class layers</h3>
    ${toggle(st, 'turning_point_layer', 'Turning points', 'Marks the moves where the game was decided.')}
    ${toggle(st, 'risky_layer', 'Tricky (!?)', 'Show moves that left just one good reply and whether it was found. Accuracy stays the same. Tricky stops can be selected independently.')}
  </section>`;
}

export function classNamesSection(st: ReviewSettings): string {
  const labels = MOVE_CLASSES.map(
    (c) => `<div class="lbl-row" style="--cls:var(--c-${c})">
      ${classBadge(c, 22)}
      <input class="lbl-input" type="text" maxlength="24" value="${escapeHtml(st.class_labels[c] ?? '')}" placeholder="${DEFAULT_CLASS_LABELS[c]}" data-class="${c}" aria-label="Label for ${DEFAULT_CLASS_LABELS[c]}" autocomplete="off" spellcheck="false" />
      <button class="icon-btn" data-action="resetLabel" data-class="${c}" aria-label="Reset ${DEFAULT_CLASS_LABELS[c]} label" title="Reset to default" ${st.class_labels[c] ? '' : 'disabled'}>${icons.retry(15)}</button>
    </div>`,
  ).join('');
  return `<section>
    <h3>Class names</h3>
    <p class="set-hint pad">Rename any class. Only the display text changes; counts, colours and exports keep the canonical class.</p>
    <div class="lbl-grid">${labels}</div>
  </section>`;
}

/** The review's quick drawer: the review-related sections only. */
export function renderSettings(s: AppState, ctlVoiceMenu: FullVoiceMenu): string {
  const st = s.settings;
  return `<div class="drawer-scrim" data-action="closeSettings"></div>
  <aside class="drawer" role="dialog" aria-modal="true" aria-label="Review settings" tabindex="-1">
    <header class="drawer-head"><h2>Review settings</h2><button class="icon-btn" data-action="closeSettings" aria-label="Close settings">${icons.close(20)}</button></header>
    <div class="drawer-body">
      ${boardCoachSection(st)}
      ${voiceSection(st, ctlVoiceMenu, true)}
      ${analysisSection(st, { recompute: !!s.bundle })}
      ${appearanceSection(st)}
      ${layersSection(st)}
      ${classNamesSection(st)}
      <p class="set-hint pad">Engine, accounts and the Ply Link host live under Settings in the navigation.</p>
    </div>
  </aside>`;
}

/** Settings controls shared by the drawer and the Settings screen. True when the click was one of them. */
export function handleSettingsAction(ctl: Controller, el: HTMLElement, root: ParentNode): boolean {
  if (handleVoiceAction(ctl, el, root)) return true;
  const d = el.dataset;
  const st = ctl.store.state.settings;
  switch (d['action']) {
    case 'pauseType': {
      const input = el as HTMLInputElement;
      const selected: readonly PauseType[] = st.pause_on_move_types ?? DEFAULT_PAUSE_TYPES;
      const types = PAUSE_TYPES.filter((type) => type === input.value ? input.checked : selected.includes(type));
      void ctl.updateSettings({ pause_on_move_types: types });
      return true;
    }
    case 'set': {
      const key = d['key'] as keyof ReviewSettings;
      void ctl.updateSettings({ [key]: d['value'] as ArrowMode } as Partial<ReviewSettings>);
      return true;
    }
    case 'toggleSetting': {
      const key = d['key'] as keyof ReviewSettings;
      void ctl.updateSettings({ [key]: !st[key] } as Partial<ReviewSettings>);
      return true;
    }
    case 'accMethod':
      void ctl.updateSettings({ accuracy_method: d['method'] as ReviewSettings['accuracy_method'] });
      return true;
    case 'resetLabel': {
      const cls = d['class'] as MoveClass;
      void ctl.setClassLabel(cls, '');
      const input = root.querySelector<HTMLInputElement>(`.lbl-input[data-class="${cls}"]`);
      if (input) input.value = '';
      (el as HTMLButtonElement).disabled = true;
      return true;
    }
    case 'recompute':
      void ctl.recompute();
      return true;
    default:
      return false;
  }
}

/** The label inputs report on `change`; this keeps the reset buttons in step. */
export function handleLabelChange(ctl: Controller, t: HTMLInputElement, root: ParentNode): boolean {
  if (!t.classList?.contains('lbl-input')) return false;
  void ctl.setClassLabel(t.dataset['class'] as MoveClass, t.value);
  const reset = root.querySelector<HTMLButtonElement>(`[data-action="resetLabel"][data-class="${t.dataset['class']}"]`);
  if (reset) reset.disabled = !t.value.trim();
  return true;
}
