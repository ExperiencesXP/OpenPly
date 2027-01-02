import { formatPercentValue, t as tr } from '../i18n';
import { ARROW_STYLES, BOARD_THEMES, PIECE_SETS, DEFAULT_PAUSE_TYPES, PAUSE_TYPES, MOVE_CLASSES, type PauseType, type ArrowMode, type ArrowStyle, type MoveClass, type ReviewSettings } from '../data/types';
import { handleVoiceAction, voiceSection, type FullVoiceMenu } from './voiceSettings';
import { ladderDepths } from '../logic/queue';
import {
  effectiveLimitMode,
  effectiveTimeLimits,
  formatSeconds,
  isTimeMode,
  msToSecondsInput,
} from '../logic/timedAnalysis';
import { coachPersonaPicker } from './coach';
import type { Controller } from '../state/actions';
import type { AppState } from '../state/store';
import { ARROW_LAYER_OPACITY, arrowShape, toArrowStyle } from '../logic/boardAnnotations';
import { boardVars, toBoardTheme, toPieceSet } from '../logic/boardTheme';
import { playSample, toVolume } from '../logic/sounds';
import { START_FEN } from '../logic/analysisTree';
import { miniBoardClass, miniBoardInner } from './miniBoard';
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
    const label = type === 'book_end' ? tr('settings.bookEnd') : type === 'tricky' ? tr('settings.tricky') : tr(`class.${type}`);
    return `<label><input type="checkbox" data-action="pauseType" value="${type}" ${selected.includes(type) ? 'checked' : ''}> ${label}</label>`;
  }).join('');
  return row(tr('settings.pauseTypes'), `
    <div class="pause-types" role="group" aria-label="${escapeHtml(tr('settings.pauseTypes'))}">${boxes}</div>`,
    tr('settings.pauseTypesHelp'));
}

/** The corner e1 to h4 of a board with a pawn move and a knight move, drawn like on the real boards. */
function arrowPreview(style: ArrowStyle): string {
  const paths = ([['e2', 'e4', 'green'], ['g1', 'f3', 'blue']] as const).map(([from, to, color]) => {
    const shape = arrowShape({ from, to, color }, 'w', style)!;
    return `<path d="${shape.d}" fill="${shape.fill}" fill-opacity="${shape.opacity}"/>`;
  }).join('');
  return `<span class="arrow-preview" aria-hidden="true"><span class="${miniBoardClass()}">${miniBoardInner({ fen: START_FEN })}<svg class="op-board-arrows" viewBox="0 0 8 8" opacity="${ARROW_LAYER_OPACITY[style]}">${paths}</svg></span></span>`;
}

/** `group` names the radio group: the Settings screen and the review drawer are in the page together. */
function arrowStylePicker(current: ArrowStyle, group: string): string {
  return `<div class="arrow-styles" role="radiogroup" aria-label="${escapeHtml(tr('settings.arrowStyle'))}">${ARROW_STYLES.map((id) => `<label>
      <input type="radio" name="arrow_style_${group}" data-action="set" data-key="arrow_style" data-value="${id}" ${id === current ? 'checked' : ''}>
      <span class="set-text"><span class="set-label">${escapeHtml(tr(`settings.arrowStyle.${id}`))}</span><span class="set-hint">${escapeHtml(tr(`settings.arrowStyle.${id}Help`))}</span>${arrowPreview(id)}</span>
    </label>`).join('')}</div>`;
}

/** One radio per choice. Each picture carries its own colours or pieces; the rest follows the page. */
function lookPicker(key: 'board_theme' | 'piece_set', label: string, group: string, options: { id: string; label: string; checked: boolean; art: string }[]): string {
  return row(label, `<div class="look-picks" role="radiogroup" aria-label="${escapeHtml(label)}">${options.map((o) => `<label>
      <input type="radio" name="${key}_${group}" data-action="set" data-key="${key}" data-value="${o.id}" ${o.checked ? 'checked' : ''}>${o.art}<span>${escapeHtml(o.label)}</span></label>`).join('')}</div>`);
}

function boardLookRows(st: ReviewSettings, group: string): string {
  const theme = toBoardTheme(st.board_theme);
  const pieces = toPieceSet(st.piece_set);
  const themes = BOARD_THEMES.map((id) => {
    const vars = boardVars(id);
    return { id, label: tr(`settings.boardTheme.${id}`), checked: id === theme, art: `<span class="look-swatch" aria-hidden="true" style="--board-light:${vars['--board-light']};--board-dark:${vars['--board-dark']}"></span>` };
  });
  const sets = PIECE_SETS.map((id) => ({
    id, label: tr(`settings.pieceSet.${id}`), checked: id === pieces, art: `<span class="cg-wrap look-swatch is-piece" aria-hidden="true" data-pieces="${id}"><piece class="knight white"></piece></span>`,
  }));
  // The board takes its look from the page, like every other board.
  const preview = miniBoardInner({ fen: 'r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3', lastMove: 'f1c4', coordinates: true });
  return `${lookPicker('board_theme', tr('settings.boardTheme'), group, themes)}
    ${lookPicker('piece_set', tr('settings.pieceSet'), group, sets)}
    <div class="set-row"><span class="look-preview" aria-hidden="true"><span class="${miniBoardClass()}">${preview}</span></span></div>`;
}

function soundRows(st: ReviewSettings, group: string): string {
  const volume = toVolume(st.sound_volume);
  const id = `soundVolume_${group}`;
  return `${toggle(st, 'move_sounds', tr('settings.moveSounds'), tr('settings.moveSoundsHelp'))}
    <div class="set-row is-stack"><div class="set-text"><label class="set-label" for="${id}">${escapeHtml(tr('settings.soundVolume'))}</label><span class="set-hint">${escapeHtml(tr('settings.soundVolumeHelp'))}</span></div>
      <div class="voice-range"><input id="${id}" class="voice-slider" type="range" data-sound-volume min="0" max="100" step="5" value="${volume}" aria-valuetext="${formatPercentValue(volume)}"><output for="${id}">${formatPercentValue(volume)}</output></div></div>`;
}

/** The volume's readout follows the thumb; nothing is saved until it is let go. */
export function handleVolumeInput(t: HTMLInputElement): boolean {
  if (t.dataset?.['soundVolume'] === undefined) return false;
  t.setAttribute('aria-valuetext', formatPercentValue(Number(t.value)));
  if (t.nextElementSibling) t.nextElementSibling.textContent = formatPercentValue(Number(t.value));
  return true;
}

export function handleVolumeChange(ctl: Controller, t: HTMLInputElement, root: ParentNode): boolean {
  if (t.dataset?.['soundVolume'] === undefined) return false;
  const volume = toVolume(Number(t.value));
  void ctl.updateSettings({ sound_volume: volume });
  playSample(volume);
  // The drawer is rebuilt on every change: keep keyboard focus on the slider.
  queueMicrotask(() => root.querySelector<HTMLElement>(`#${t.id}`)?.focus({ preventScroll: true }));
  return true;
}

export function boardCoachSection(st: ReviewSettings, group = 'screen'): string {
  const norm: ReviewSettings = {
    ...st,
    coach_addressing: st.coach_addressing ?? 'you',
    game_owner_scope: st.game_owner_scope ?? 'archive',
    coach_persona: st.coach_persona ?? 'classic',
    coach_detail: st.coach_detail ?? 'normal',
  };
  return `<section>
    <h3>${tr('settings.boardAndCoach')}</h3>
    ${boardLookRows(norm, group)}
    ${row(tr('settings.arrows'), seg(norm, 'arrows', [
      { value: 'both', label: tr('settings.both') },
      { value: 'coach', label: tr('settings.coach') },
      { value: 'best', label: tr('settings.bestMove') },
      { value: 'off', label: tr('settings.off') },
    ], tr('settings.arrows')), tr('settings.greenIsTheBetterMove'))}
    ${row(tr('settings.arrowStyle'), arrowStylePicker(toArrowStyle(st.arrow_style), group), tr('settings.arrowStyleHelp'))}
    ${soundRows(norm, group)}
    ${toggle(norm, 'show_class_on_board', tr('settings.showClassOnBoard'), tr('settings.aBadgeOnTheSquare'))}
    ${pauseSettings(norm)}
    ${row(tr('settings.highlightKeyMovesFor'), seg(norm, 'highlight_key_moves_for', [
      { value: 'both', label: tr('settings.both') },
      { value: 'me', label: tr('settings.me') },
      { value: 'opponent', label: tr('settings.opponent') },
    ], tr('settings.highlightKeyMovesFor')), tr('settings.alsoDecidesWhichMovesNext'))}
    ${toggle(norm, 'show_time_per_move', tr('settings.showTimeSpentPerMove'), tr('settings.thinkTimeAndTheGap'))}
    ${row(tr('settings.reviewLayout'), seg({ ...norm, review_layout: norm.review_layout === 'classic' ? 'classic' : 'wide' }, 'review_layout', [
      { value: 'wide', label: tr('settings.reviewLayout.wide') },
      { value: 'classic', label: tr('settings.reviewLayout.classic') },
    ], tr('settings.reviewLayout')), tr('settings.reviewLayoutHelp'))}
    ${row(tr('settings.analysisLayout'), seg({ ...norm, analysis_layout: norm.analysis_layout === 'classic' ? 'classic' : 'wide' }, 'analysis_layout', [
      { value: 'wide', label: tr('settings.reviewLayout.wide') },
      { value: 'classic', label: tr('settings.reviewLayout.classic') },
    ], tr('settings.analysisLayout')), tr('settings.analysisLayoutHelp'))}
    ${row(tr('settings.evalBarLocation'), seg(norm, 'eval_bar_location', [
      { value: 'auto', label: tr('settings.auto') },
      { value: 'left', label: tr('settings.left') },
      { value: 'right', label: tr('settings.right') },
    ], tr('settings.evalBarLocation')), tr('settings.autoRightOfTheBoard'))}
    ${toggle(norm, 'coach_avatar', tr('settings.coachAvatar'))}
    ${row(tr('coachVoice.personality'), coachPersonaPicker(norm.coach_persona!, group), tr('coachVoice.personalityHelp'))}
    ${row(tr('coachVoice.detail'), seg(norm, 'coach_detail', [
      { value: 'brief', label: tr('coachVoice.brief'), title: tr('coachVoice.briefHelp') },
      { value: 'normal', label: tr('coachVoice.normal'), title: tr('coachVoice.normalHelp') },
      { value: 'detailed', label: tr('coachVoice.detailed'), title: tr('coachVoice.detailedHelp') },
    ], tr('coachVoice.detail')), tr('coachVoice.detailHelp'))}
    ${row(tr('settings.coachRefersToPlayersAs'), seg(norm, 'coach_addressing', [
      { value: 'you', label: tr('settings.you') },
      { value: 'colors', label: tr('settings.whiteBlack') },
      { value: 'names', label: tr('settings.usernames') },
    ], tr('settings.coachRefersToPlayersAs')), tr('settings.addressingHelp'))}
    ${row(tr('settings.markingYourselfInAGame'), seg(norm, 'game_owner_scope', [
      { value: 'archive', label: tr('settings.saveToLibrary') },
      { value: 'session', label: tr('settings.thisReviewOnly') },
    ], tr('settings.markingYourselfInAGame')), tr('settings.whetherMarkingWhiteOrBlack'))}
  </section>`;
}

export { handleVoiceChange, handleVoiceInput, voiceSection } from './voiceSettings';

export function analysisSection(
  st: ReviewSettings,
  opts: { recompute: boolean; timeLimitsForm?: boolean; analysisMsg?: { ok: boolean; text: string } | null },
): string {
  const recompute = opts.recompute
    ? `<div class="set-row"><div class="set-text"><span class="set-label">${tr('settings.recomputeAnalysis')}</span><span class="set-hint">${tr('settings.recomputeHelp')}</span></div>
        <button class="chip-btn" data-action="recompute">${icons.retry(14)}<span>${tr('settings.recompute')}</span></button></div>`
    : '';
  const norm: ReviewSettings = {
    ...st,
    analysis_limit_mode: effectiveLimitMode(st),
    infinite_review: st.infinite_review === true,
  };
  const timeMode = isTimeMode(norm);
  const [fast, deep, maximum] = ladderDepths(st.engine_depths);
  const limits = effectiveTimeLimits(st.engine_time_limits);
  const fastTime = formatSeconds(limits.fast_ms);
  const deepTime = formatSeconds(limits.deep_ms);
  const maxTime = formatSeconds(limits.maximum_ms);
  const budgetOptions = timeMode
    ? [
        { value: 'fast', label: tr('timedAnalysis.fastTime', { time: fastTime }), title: tr('timedAnalysis.fastTimeTitle', { time: fastTime }) },
        { value: 'deep', label: tr('timedAnalysis.deepTime', { time: deepTime }), title: tr('timedAnalysis.deepTimeTitle', { time: deepTime }) },
        { value: 'maximum', label: tr('timedAnalysis.maximumTime', { time: maxTime }), title: tr('timedAnalysis.maximumTimeTitle', { time: maxTime }) },
      ]
    : [
        { value: 'fast', label: tr('settings.fast', { fast }), title: tr('settings.oneQuickPassToDepth', { fast }) },
        { value: 'deep', label: tr('settings.deep', { deep }), title: tr('settings.deepHelp', { deep }) },
        { value: 'maximum', label: tr('settings.maximum', { maximum }), title: tr('settings.maximumHelp', { maximum }) },
      ];
  const timeLimitsHtml = timeMode && opts.timeLimitsForm
    ? `<div class="set-row is-stack"><div class="set-text"><span class="set-label">${tr('timedAnalysis.timePerPositionTitle')}</span><span class="set-hint">${tr('timedAnalysis.timePerPositionHelp')}</span></div>
        <form class="inline-form depths" data-form="timeLimits">
          <label class="field num"><span>${tr('timedAnalysis.fastSecondsLabel')}</span><input name="fast_s" inputmode="decimal" value="${msToSecondsInput(limits.fast_ms)}" aria-label="${tr('timedAnalysis.fastSecondsLabel')}" /></label>
          <label class="field num"><span>${tr('timedAnalysis.deepSecondsLabel')}</span><input name="deep_s" inputmode="decimal" value="${msToSecondsInput(limits.deep_ms)}" aria-label="${tr('timedAnalysis.deepSecondsLabel')}" /></label>
          <label class="field num"><span>${tr('timedAnalysis.maximumSecondsLabel')}</span><input name="maximum_s" inputmode="decimal" value="${msToSecondsInput(limits.maximum_ms)}" aria-label="${tr('timedAnalysis.maximumSecondsLabel')}" /></label>
          <label class="field num"><span>${tr('timedAnalysis.minDepthLabel')}</span><input name="min_depth" inputmode="numeric" value="${limits.min_depth}" aria-label="${tr('timedAnalysis.minDepthLabel')}" /></label>
          <button class="chip-btn" type="submit" data-primary>${tr('timedAnalysis.saveTimeLimits')}</button><button class="chip-btn" type="button" data-action="resetTimeLimits" ${st.engine_time_limits ? '' : 'disabled'}>${tr('settings.reset')}</button>
        </form></div>`
    : '';
  const analysisMsgHtml = opts.analysisMsg
    ? `<p class="set-msg ${opts.analysisMsg.ok ? 'is-ok' : 'is-warn'}" role="${opts.analysisMsg.ok ? 'status' : 'alert'}">${opts.analysisMsg.ok ? icons.check(15) : icons.warn(15)}<span>${escapeHtml(opts.analysisMsg.text)}</span></p>`
    : '';
  return `<section>
    <h3>${tr('nav.analysis')}</h3>
    ${row(tr('timedAnalysis.limitBy'), seg(norm, 'analysis_limit_mode', [
      { value: 'depth', label: tr('timedAnalysis.modeDepth') },
      { value: 'time', label: tr('timedAnalysis.modeTime') },
    ], tr('timedAnalysis.limitBy')), tr('timedAnalysis.limitByHelp'))}
    ${row(
      timeMode ? tr('timedAnalysis.presetLabel') : tr('settings.depth'),
      seg(norm, 'analysis_depth', budgetOptions, timeMode ? tr('timedAnalysis.presetLabel') : tr('settings.analysisDepth')),
      timeMode ? tr('timedAnalysis.presetHelpTime') : tr('settings.howDeepTheEngineGoes'),
    )}
    ${timeLimitsHtml}
    ${analysisMsgHtml}
    ${toggle(norm, 'infinite_review', tr('continuous.settingLabel'), tr('continuous.settingHelp'))}
    ${recompute}
    ${row(tr('settings.accuracyMethod'), seg(st, 'accuracy_method', [
      { value: 'lichess', label: tr('settings.lichessDefault') },
      { value: 'chess_com_style', label: tr('summary.chessComStyle'), title: tr('settings.accuracyApproximation') },
    ], tr('settings.accuracyMethod')), st.accuracy_method === 'lichess' ? tr('settings.lichessSPublishedFormulaExactly') : tr('settings.builtOnExpectedPointsChess'))}
  </section>`;
}

/** What pausing, prioritising, opening a game and restarting do to the analysis queue. */
export function queueSection(st: ReviewSettings): string {
  return `<section>
    <h3>${tr('settings.queue')}</h3>
    ${row(tr('settings.queueOnPause'), seg(st, 'queue_on_pause', [
      { value: 'stop', label: tr('settings.queueOnPauseStop') },
      { value: 'finish', label: tr('settings.queueOnPauseFinish') },
    ], tr('settings.queueOnPause')), tr('settings.queueOnPauseHelp'))}
    ${row(tr('settings.queuePrioritise'), seg(st, 'queue_prioritise_paused', [
      { value: 'run', label: tr('settings.queuePrioritiseRun') },
      { value: 'resume', label: tr('settings.queuePrioritiseResume') },
      { value: 'wait', label: tr('settings.queuePrioritiseWait') },
    ], tr('settings.queuePrioritise')), tr('settings.queuePrioritiseHelp'))}
    ${row(tr('settings.queueOnOpen'), seg(st, 'queue_on_open', [
      { value: 'front', label: tr('settings.queueOnOpenFront') },
      { value: 'prioritise', label: tr('settings.queueOnOpenPrioritise') },
      { value: 'keep', label: tr('settings.queueOnOpenKeep') },
    ], tr('settings.queueOnOpen')), tr('settings.queueOnOpenHelp'))}
    ${row(tr('settings.queueOnStart'), seg(st, 'queue_on_start', [
      { value: 'keep', label: tr('settings.queueOnStartKeep') },
      { value: 'resume', label: tr('settings.queueOnStartResume') },
      { value: 'pause', label: tr('settings.queueOnStartPause') },
    ], tr('settings.queueOnStart')), tr('settings.queueOnStartHelp'))}
  </section>`;
}

/**
 * Lichess cloud evaluations: the one opt-in that sends anything off this machine. The text says
 * exactly what is sent and what the realistic gain is (openings only).
 */
export function cloudSection(st: ReviewSettings): string {
  const lichessOn = st.cloud_evals === true;
  const cdbOn = st.cloud_cdb_evals === true;
  const wikiOn = st.opening_wikibooks === true;
  const notes: string[] = [];
  if (lichessOn || cdbOn) notes.push(tr('settings.cloudPrivacy', { value: lichessOn ? tr('settings.toLichessOrg') : '', value2: lichessOn && cdbOn ? tr('settings.and') : '', value3: cdbOn ? tr('settings.toChessdbCn') : '' }));
  if (wikiOn) notes.push(tr('settings.wikibooksPrivacy'));
  if (!notes.length && st.cloud_import_evals !== true) notes.push(tr('settings.offNothingAboutYourGames'));
  return `<section>
    <h3>${tr('settings.cloudEvaluations')}</h3>
    <p class="set-hint pad">${tr('settings.lichessAndChessdbCnKeep')}</p>
    ${toggle(st, 'cloud_evals', tr('settings.useLichessCloudEvaluations'), tr('settings.lichessCloudHelp'))}
    ${toggle(st, 'cloud_cdb_evals', tr('settings.useChessdbCnEvaluations'), tr('settings.cdbHelp'))}
    ${toggle(st, 'cloud_import_evals', tr('settings.keepLichessSOwnAnalysis'), tr('settings.offByDefaultLichessExports'))}
    ${toggle(st, 'opening_wikibooks', tr('settings.useWikibooksOpeningDescriptions'), tr('settings.wikibooksOpeningHelp'))}
    ${notes.map((note) => `<p class="set-hint pad">${note}</p>`).join('')}
  </section>`;
}

export function appearanceSection(st: ReviewSettings, languageSelector = ''): string {
  return `<section>
    <h3>${tr('settings.appearance')}</h3>
    ${languageSelector}
    ${row(tr('settings.theme'), seg(st, 'theme', [
      { value: 'dark', label: tr('settings.dark') },
      { value: 'light', label: tr('settings.light') },
    ], tr('settings.theme')))}
  </section>`;
}

export function layersSection(st: ReviewSettings): string {
  return `<section>
    <h3>${tr('settings.classLayers')}</h3>
    ${toggle(st, 'turning_point_layer', tr('settings.turningPoints'), tr('settings.turningPointHelp'))}
    ${toggle(st, 'risky_layer', tr('settings.tricky'), tr('settings.trickyHelp'))}
  </section>`;
}

export function classNamesSection(st: ReviewSettings): string {
  const labels = MOVE_CLASSES.map(
    (c) => `<div class="lbl-row" style="--cls:var(--c-${c})">
      ${classBadge(c, 22)}
      <input class="lbl-input" type="text" maxlength="24" value="${escapeHtml(st.class_labels[c] ?? '')}" placeholder="${tr(`class.${c}`)}" data-class="${c}" aria-label="${tr('settings.labelFor', { value: tr(`class.${c}`) })}" autocomplete="off" spellcheck="false" />
      <button class="icon-btn" data-action="resetLabel" data-class="${c}" aria-label="${tr('settings.resetLabel', { value: tr(`class.${c}`) })}" title="${tr('settings.resetToDefault')}" ${st.class_labels[c] ? '' : 'disabled'}>${icons.retry(15)}</button>
    </div>`,
  ).join('');
  return `<section>
    <h3>${tr('settings.classNames')}</h3>
    <p class="set-hint pad">${tr('settings.classNamesHelp')}</p>
    <div class="lbl-grid">${labels}</div>
  </section>`;
}

/** The review's quick drawer: the review-related sections only. */
export function renderSettings(s: AppState, ctlVoiceMenu: FullVoiceMenu): string {
  const st = s.settings;
  return `<div class="drawer-scrim" data-action="closeSettings"></div>
  <div class="drawer" role="dialog" aria-modal="true" aria-label="${tr('settings.reviewSettings')}" tabindex="-1">
    <header class="drawer-head"><h2>${tr('settings.reviewSettings')}</h2><button class="icon-btn" data-action="closeSettings" aria-label="${tr('settings.closeSettings')}">${icons.close(20)}</button></header>
    <div class="drawer-body">
      ${boardCoachSection(st, 'drawer')}
      ${voiceSection(st, ctlVoiceMenu, true)}
      ${analysisSection(st, { recompute: !!s.bundle })}
      ${appearanceSection(st)}
      ${layersSection(st)}
      ${classNamesSection(st)}
      <p class="set-hint pad">${tr('settings.engineAccountsAndThePly')}</p>
    </div>
  </div>`;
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
      const radio = el.matches('input[type="radio"]:focus') ? `input[data-key="${key}"][data-value="${d['value']}"]` : '';
      void ctl.updateSettings({ [key]: d['value'] as ArrowMode } as Partial<ReviewSettings>);
      // The drawer is rebuilt on every change: keep keyboard focus on the chosen option.
      if (radio) queueMicrotask(() => root.querySelector<HTMLElement>(radio)?.focus({ preventScroll: true }));
      return true;
    }
    case 'toggleSetting': {
      const key = d['key'] as keyof ReviewSettings;
      void ctl.updateSettings({ [key]: !st[key] } as Partial<ReviewSettings>);
      if (key === 'move_sounds' && !st[key]) playSample(toVolume(st.sound_volume));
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
