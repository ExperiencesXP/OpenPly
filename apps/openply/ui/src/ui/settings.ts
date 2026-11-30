import { DEFAULT_CLASS_LABELS, DEFAULT_VOICE_OPTIONS, MOVE_CLASSES, type ArrowMode, type MoveClass, type ReviewSettings, type VoiceOptions } from '../data/types';
import { PITCH_RANGE, QUALITY_LABEL, RATE_RANGE, clampPitch, clampRate, voiceQuality, type VoiceLike, type VoiceMenu } from '../logic/speech';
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

export function boardCoachSection(st: ReviewSettings): string {
  return `<section>
    <h3>Board and coach</h3>
    ${row('Arrows', seg(st, 'arrows', [
      { value: 'both', label: 'Both' },
      { value: 'coach', label: 'Coach' },
      { value: 'best', label: 'Best move' },
      { value: 'off', label: 'Off' },
    ], 'Arrows'), 'Green is the better move, red a threat, orange the main idea, blue the opponent\u2019s plan.')}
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
  </section>`;
}

const fmtRate = (n: number) => `${n.toFixed(2).replace(/0$/, '')}\u00d7`;
const fmtPitch = (n: number) => (Math.abs(n - 1) < 0.001 ? 'Normal' : `${n > 1 ? '+' : '\u2212'}${Math.round(Math.abs(n - 1) * 100)}%`);

function voiceOptionLabel(v: VoiceLike): string {
  return `${v.name} \u2014 ${QUALITY_LABEL[voiceQuality(v)]}${v.localService ? '' : ', online'}`;
}

/** Read-aloud: on/off, which voice, how fast and how high, and a button to hear it. */
export function voiceSection(st: ReviewSettings, menu: VoiceMenu): string {
  const opts = { ...DEFAULT_VOICE_OPTIONS, ...st.voice_options };
  const rate = clampRate(opts.rate);
  const pitch = clampPitch(opts.pitch);
  if (!menu.supported) {
    return `<section>
    <h3>Voice</h3>
    ${toggle(st, 'voice', 'Read aloud', 'Reads the coach card; with autoplay it waits for the voice before moving on.')}
    <p class="set-hint pad">This system offers no speech synthesis, so read-aloud stays silent here.</p>
  </section>`;
  }
  const saved = opts.name;
  const missing = saved && !menu.voices.some((v) => v.name === saved);
  const autoName = menu.auto ? `Automatic (${escapeHtml(menu.auto.name)})` : 'Automatic';
  const options = [
    `<option value="" ${!saved || missing ? 'selected' : ''}>${autoName}</option>`,
    ...menu.voices.map((v) => `<option value="${escapeHtml(v.name)}" ${v.name === saved ? 'selected' : ''}>${escapeHtml(voiceOptionLabel(v))}</option>`),
  ].join('');
  const hasGood = menu.voices.some((v) => voiceQuality(v) === 'natural' || voiceQuality(v) === 'enhanced');
  const tip = menu.voices.length === 0
    ? 'Loading the system\u2019s voices\u2026'
    : missing
      ? `\u201c${escapeHtml(saved)}\u201d is not installed on this computer, so the automatic voice is used.`
      : hasGood
        ? 'Natural and Enhanced voices sound the most human. Online voices need an internet connection.'
        : 'Only basic voices are installed. Better ones are free: on Windows add a natural voice under Settings \u203a Time & language \u203a Speech; on macOS download an Enhanced or Premium voice under System Settings \u203a Accessibility \u203a Spoken Content.';
  return `<section>
    <h3>Voice</h3>
    ${toggle(st, 'voice', 'Read aloud', 'Reads the coach card; with autoplay it waits for the voice before moving on.')}
    <div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voiceName">Voice</label><span class="set-hint">${tip}</span></div>
      <div class="voice-pick"><select id="voiceName" class="voice-select" data-voice="name">${options}</select>
      <button class="chip-btn" data-action="testVoice" title="Hear a sample sentence">${icons.speaker(14)}<span>Test</span></button></div></div>
    <div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voiceRate">Speed</label></div>
      <div class="voice-range"><input id="voiceRate" class="voice-slider" type="range" data-voice="rate" min="${RATE_RANGE.min}" max="${RATE_RANGE.max}" step="${RATE_RANGE.step}" value="${rate}" aria-valuetext="${fmtRate(rate)}"><output data-voice-out="rate">${fmtRate(rate)}</output></div></div>
    <div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voicePitch">Pitch</label></div>
      <div class="voice-range"><input id="voicePitch" class="voice-slider" type="range" data-voice="pitch" min="${PITCH_RANGE.min}" max="${PITCH_RANGE.max}" step="${PITCH_RANGE.step}" value="${pitch}" aria-valuetext="${fmtPitch(pitch)}"><output data-voice-out="pitch">${fmtPitch(pitch)}</output></div></div>
    ${saved || rate !== 1 || pitch !== 1 ? `<div class="set-row"><div class="set-text"><span class="set-hint">Back to the automatic voice at normal speed and pitch.</span></div><button class="chip-btn" data-action="resetVoice">${icons.retry(14)}<span>Reset</span></button></div>` : ''}
  </section>`;
}

/** The voice controls' current values, read from the form so Test plays what is on screen. */
function voiceFromForm(root: ParentNode, st: ReviewSettings): VoiceOptions {
  const base = { ...DEFAULT_VOICE_OPTIONS, ...st.voice_options };
  const name = root.querySelector<HTMLSelectElement>('[data-voice="name"]')?.value;
  const rate = root.querySelector<HTMLInputElement>('[data-voice="rate"]')?.value;
  const pitch = root.querySelector<HTMLInputElement>('[data-voice="pitch"]')?.value;
  return {
    name: name === undefined ? base.name : name || null,
    rate: rate === undefined ? base.rate : clampRate(Number(rate)),
    pitch: pitch === undefined ? base.pitch : clampPitch(Number(pitch)),
  };
}

/** Slider readouts follow the thumb; nothing is saved until it is let go. */
export function handleVoiceInput(t: HTMLInputElement, root: ParentNode): boolean {
  const key = t.dataset?.['voice'];
  if (key !== 'rate' && key !== 'pitch') return false;
  const n = Number(t.value);
  const text = key === 'rate' ? fmtRate(n) : fmtPitch(n);
  const out = root.querySelector<HTMLElement>(`[data-voice-out="${key}"]`);
  if (out) out.textContent = text;
  t.setAttribute('aria-valuetext', text);
  return true;
}

/** Save a voice, speed or pitch change and let the user hear it. */
export function handleVoiceChange(ctl: Controller, t: HTMLElement, root: ParentNode): boolean {
  if (!t.dataset?.['voice']) return false;
  const options = voiceFromForm(root, ctl.store.state.settings);
  void ctl.updateSettings({ voice_options: options });
  ctl.voice.preview(options);
  return true;
}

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
    ${toggle(st, 'risky_layer', 'Risky moves', 'Marks dubious moves that left the opponent only one good reply, and whether they found it.')}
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
export function renderSettings(s: AppState, ctlVoiceMenu: VoiceMenu): string {
  const st = s.settings;
  return `<div class="drawer-scrim" data-action="closeSettings"></div>
  <aside class="drawer" role="dialog" aria-modal="true" aria-label="Review settings" tabindex="-1">
    <header class="drawer-head"><h2>Review settings</h2><button class="icon-btn" data-action="closeSettings" aria-label="Close settings">${icons.close(20)}</button></header>
    <div class="drawer-body">
      ${boardCoachSection(st)}
      ${voiceSection(st, ctlVoiceMenu)}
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
  const d = el.dataset;
  const st = ctl.store.state.settings;
  switch (d['action']) {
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
    case 'testVoice':
      ctl.voice.preview(voiceFromForm(root, st));
      return true;
    case 'resetVoice':
      ctl.voice.cancel();
      void ctl.updateSettings({ voice_options: null });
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
