import { DEFAULT_CLASS_LABELS, MOVE_CLASSES, type ReviewSettings } from '../data/types';
import type { AppState } from '../state/store';
import { classBadge, escapeHtml, icons } from './icons';

function seg<K extends keyof ReviewSettings>(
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

function toggle(s: ReviewSettings, key: keyof ReviewSettings, label: string, hint = ''): string {
  const on = Boolean(s[key]);
  return `<div class="set-row"><div class="set-text"><span class="set-label">${escapeHtml(label)}</span>${hint ? `<span class="set-hint">${escapeHtml(hint)}</span>` : ''}</div>
    <button class="switch" role="switch" aria-checked="${on}" aria-label="${escapeHtml(label)}" data-action="toggleSetting" data-key="${key}"><span class="switch-track"><span class="switch-thumb"></span></span></button></div>`;
}

function row(label: string, control: string, hint = ''): string {
  return `<div class="set-row is-stack"><div class="set-text"><span class="set-label">${escapeHtml(label)}</span>${hint ? `<span class="set-hint">${escapeHtml(hint)}</span>` : ''}</div>${control}</div>`;
}

export function renderSettings(s: AppState): string {
  const st = s.settings;
  const labels = MOVE_CLASSES.map(
    (c) => `<div class="lbl-row" style="--cls:var(--c-${c})">
      ${classBadge(c, 22)}
      <input class="lbl-input" type="text" maxlength="24" value="${escapeHtml(st.class_labels[c] ?? '')}" placeholder="${DEFAULT_CLASS_LABELS[c]}" data-class="${c}" aria-label="Label for ${DEFAULT_CLASS_LABELS[c]}" autocomplete="off" spellcheck="false" />
      <button class="icon-btn" data-action="resetLabel" data-class="${c}" aria-label="Reset ${DEFAULT_CLASS_LABELS[c]} label" title="Reset to default" ${st.class_labels[c] ? '' : 'disabled'}>${icons.retry(15)}</button>
    </div>`,
  ).join('');

  return `<div class="drawer-scrim" data-action="closeSettings"></div>
  <aside class="drawer" role="dialog" aria-modal="true" aria-label="Review settings">
    <header class="drawer-head"><h2>Review settings</h2><button class="icon-btn" data-action="closeSettings" aria-label="Close settings">${icons.close(20)}</button></header>
    <div class="drawer-body">
      <section>
        <h3>Board and coach</h3>
        ${row('Arrows', seg(st, 'arrows', [
          { value: 'both', label: 'Both' },
          { value: 'coach', label: 'Coach' },
          { value: 'best', label: 'Best move' },
          { value: 'off', label: 'Off' },
        ], 'Arrows'), 'Green is the better move, red a threat, orange the main idea, blue the opponent’s plan.')}
        ${toggle(st, 'show_class_on_board', 'Show class on board', 'A badge on the square the piece moved to.')}
        ${row('Highlight key moves for', seg(st, 'highlight_key_moves_for', [
          { value: 'both', label: 'Both' },
          { value: 'me', label: 'Me' },
          { value: 'opponent', label: 'Opponent' },
        ], 'Highlight key moves for'), 'Also decides which moves Next key move visits.')}
        ${toggle(st, 'show_time_per_move', 'Show time spent per move', 'Think time and the gap to an even pace.')}
        ${row('Eval bar location', seg(st, 'eval_bar_location', [
          { value: 'auto', label: 'Auto' },
          { value: 'left', label: 'Left' },
          { value: 'right', label: 'Right' },
        ], 'Eval bar location'), 'Auto: right of the board on wide windows, left on narrow ones.')}
        ${toggle(st, 'coach_avatar', 'Coach avatar')}
        ${toggle(st, 'voice', 'Read aloud', 'Reads the coach card; with autoplay it waits for the voice before moving on.')}
      </section>
      <section>
        <h3>Analysis</h3>
        ${row('Depth', seg(st, 'analysis_depth', [
          { value: 'fast', label: 'Fast' },
          { value: 'deep', label: 'Deep' },
          { value: 'maximum', label: 'Maximum' },
        ], 'Analysis depth'))}
        <div class="set-row"><div class="set-text"><span class="set-label">Recompute analysis</span><span class="set-hint">Runs the engine again at the chosen depth. Available in the desktop app; the browser preview shows stored fixtures.</span></div>
          <button class="chip-btn" disabled>${icons.retry(14)}<span>Recompute</span></button></div>
        ${row('Accuracy method', seg(st, 'accuracy_method', [
          { value: 'lichess', label: 'Lichess (default)' },
          { value: 'chess_com_style', label: 'chess.com-style', title: 'An approximation: chess.com does not publish its formula' },
        ], 'Accuracy method'), st.accuracy_method === 'lichess' ? 'Lichess’s published formula, exactly.' : 'Built on expected points. chess.com does not publish its maths, so this is a documented approximation.')}
      </section>
      <section>
        <h3>Appearance</h3>
        ${row('Theme', seg(st, 'theme', [
          { value: 'dark', label: 'Dark' },
          { value: 'light', label: 'Light' },
        ], 'Theme'))}
      </section>
      <section>
        <h3>Class layers</h3>
        ${toggle(st, 'turning_point_layer', 'Turning points', 'Marks the moves where the game was decided.')}
        <div class="set-row is-disabled"><div class="set-text"><span class="set-label">Risky moves</span><span class="set-hint">Arrives with the reference database.</span></div><span class="tag">Soon</span></div>
      </section>
      <section>
        <h3>Class names</h3>
        <p class="set-hint pad">Rename any class. Only the display text changes; counts, colours and exports keep the canonical class.</p>
        <div class="lbl-grid">${labels}</div>
      </section>
    </div>
  </aside>`;
}
