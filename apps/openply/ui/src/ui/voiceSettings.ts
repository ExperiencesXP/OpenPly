import { documentLanguage, formatDecimal, formatNumber, formatPercentValue, t as tr, tKnown } from '../i18n';
/**
 * The Voice settings: read-aloud on/off, which engine (the system's voices or a downloadable neural
 * model), which voice, speed, and the downloads themselves.
 *
 * Rendering is a pure function of the settings and `Voice.menu()`; clicks and changes come back
 * through `handleVoiceAction` / `handleVoiceChange`. The Settings screen shows everything; the
 * review's drawer shows the compact form (voice, speed, Test) with a link to the rest.
 */
import { DEFAULT_VOICE_OPTIONS, type ReviewSettings, type VoiceOptions } from '../data/types';
import { PITCH_RANGE, RATE_RANGE, clampPitch, clampRate, voiceQuality, type VoiceLike, type VoiceMenu } from '../logic/speech';
import { speechLanguage, speechLanguageName, type SpeechLanguage } from '../logic/speechLanguage';
import { ENGINE_INFO, findModel, modelsFor, formatMB, missingBytes, modelBytes, type CatalogVoice, type TtsEngine, type VoiceModel } from '../tts/catalog';
import type { Controller } from '../state/actions';
import { escapeHtml as esc, icons } from './icons';
import { optionsFor, withVoice, type NeuralMenu } from './voice';

export type FullVoiceMenu = VoiceMenu & { languages?: SpeechLanguage[]; neural?: NeuralMenu };
type Panel = 'system' | TtsEngine;

const ENGINES: TtsEngine[] = ['kokoro', 'kitten', 'piper'];

/** Which engine's panel is open. View state only; picking a voice is what changes the setting. */
let openPanel: Panel | null = null;

/** Which language's voice the Settings screen shows; the page's own until another is picked. */
let openLanguage: SpeechLanguage | null = null;

export function voiceSettingsLanguage(): SpeechLanguage {
  return openLanguage ?? documentLanguage();
}

export function voicePanelKey(): string {
  return `${openPanel ?? ''}|${voiceSettingsLanguage()}`;
}

const fmtRate = (n: number) => `${formatNumber(n, { minimumFractionDigits: 1, maximumFractionDigits: 2 })}×`;
const fmtPitch = (n: number) => (Math.abs(n - 1) < 0.001 ? tr('voiceSettings.normal') : `${n > 1 ? '+' : '−'}${formatPercentValue(Math.round(Math.abs(n - 1) * 100))}`);

function toggleRow(on: boolean, key: string, label: string, hint: string): string {
  return `<div class="set-row"><div class="set-text"><span class="set-label">${esc(label)}</span><span class="set-hint">${esc(hint)}</span></div>
    <button class="switch" role="switch" aria-checked="${on}" aria-label="${esc(label)}" data-action="toggleSetting" data-key="${key}"><span class="switch-track"><span class="switch-thumb"></span></span></button></div>`;
}

function systemVoiceLabel(v: VoiceLike): string {
  return `${v.name} — ${tr(`voiceSettings.${voiceQuality(v)}`)}${v.localService ? '' : `, ${tr('voiceSettings.online')}`}`;
}

function accentLabel(v: CatalogVoice): string {
  if (v.accent === 'US') return tr('voiceSettings.american');
  if (v.accent === 'UK') return tr('voiceSettings.british');
  if (v.accent === 'Scottish') return tr('voiceSettings.scottish');
  const region = /^[a-z]+_([A-Z]{2})-/.exec(v.id)?.[1];
  return region ? new Intl.DisplayNames(documentLanguage(), { type: 'region' }).of(region) ?? v.accent : v.accent;
}

function genderLabel(v: CatalogVoice): string {
  return tr(v.gender === 'female' ? 'voiceSettings.female' : 'voiceSettings.male');
}

function modelLabel(m: VoiceModel): string {
  if (m.engine === 'piper') return m.voices[0]?.name ?? m.label;
  return tKnown(`voiceSettings.${m.id}Label`) ?? m.label;
}

function piperLicense(m: VoiceModel): string {
  const license = m.license.replace(/^Voice data: /, '');
  return tr('voiceSettings.voiceData', {
    license: license === 'see model card' ? tr('voiceSettings.seeModelCard')
      : license === 'public domain' ? tr('voiceSettings.publicDomain') : license,
  });
}

function modelDescription(m: VoiceModel): string {
  const v = m.voices[0];
  if (m.engine !== 'piper' || !v) return tKnown(`voiceSettings.${m.id}`) ?? m.blurb;
  return tr('voiceSettings.piperVoice', {
    accent: accentLabel(v),
    gender: genderLabel(v),
    quality: tr(m.quality === 'high' ? 'voiceSettings.highQuality' : 'voiceSettings.mediumQuality'),
  });
}

function neuralVoiceLabel(v: CatalogVoice): string {
  const bits = [accentLabel(v), genderLabel(v)];
  if (v.grade) bits.push(tr('voiceSettings.grade', { grade: v.grade }));
  return `${v.name} — ${bits.join(', ')}`;
}

/** The engine whose voice is in use: the chosen model's, once it is on disk. */
function activeEngine(opts: VoiceOptions, installed: readonly string[]): Panel {
  const m = findModel(opts.model);
  return m && installed.includes(m.id) ? m.engine : 'system';
}

function speedRow(rate: number): string {
  return `<div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voiceRate">${tr('insights.speed')}</label></div>
      <div class="voice-range"><input id="voiceRate" class="voice-slider" type="range" data-voice="rate" min="${RATE_RANGE.min}" max="${RATE_RANGE.max}" step="${RATE_RANGE.step}" value="${rate}" aria-valuetext="${fmtRate(rate)}"><output data-voice-out="rate">${fmtRate(rate)}</output></div></div>`;
}

function testButton(): string {
  return `<button class="chip-btn" data-action="testVoice" title="${tr('voiceSettings.hearASampleSentence')}">${icons.speaker(14)}<span>${tr('voiceSettings.test')}</span></button>`;
}

/** That the system cannot read the language, and what to do about it. English has the default voice. */
function languageNotice(language: SpeechLanguage): string {
  const text = tr(modelsFor(language).length ? 'voiceSettings.noVoiceDownload' : 'voiceSettings.noVoiceForLanguage', { language: speechLanguageName(language) });
  return `<p class="set-msg is-warn" role="status">${icons.warn(15)}<span>${esc(text)}</span></p>`;
}

function languageRow(menu: FullVoiceMenu, language: SpeechLanguage): string {
  const options = (menu.languages ?? []).map((l) => `<option value="${l}"${l === language ? ' selected' : ''}>${esc(speechLanguageName(l))}</option>`).join('');
  return options && `<div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voiceLanguage">${tr('voiceSettings.language')}</label><span class="set-hint">${tr('voiceSettings.languageHint')}</span></div>
      <div class="voice-pick"><select id="voiceLanguage" class="voice-select" data-voice="language">${options}</select></div></div>`;
}

/* --------------------------------------------------------------- system */

function systemPanel(opts: VoiceOptions, menu: FullVoiceMenu, active: boolean): string {
  const foreign = (menu.language ?? 'en') !== 'en';
  // The notice above says why there is no voice to pick.
  if (foreign && !menu.voices.length) return '';
  if (!menu.supported) return `<p class="set-hint pad">${tr('voiceSettings.thisSystemOffersNoSpeech')}</p>`;
  const saved = opts.name;
  const missing = saved && !menu.voices.some((v) => v.name === saved);
  const autoName = menu.auto ? tr('voiceSettings.automaticName', { name: esc(menu.auto.name) }) : tr('voiceSettings.automatic');
  const options = [
    `<option value="" ${!saved || missing ? 'selected' : ''}>${autoName}</option>`,
    ...menu.voices.map((v) => `<option value="${esc(v.name)}" ${v.name === saved ? 'selected' : ''}>${esc(systemVoiceLabel(v))}</option>`),
  ].join('');
  const hasGood = menu.voices.some((v) => voiceQuality(v) === 'natural' || voiceQuality(v) === 'enhanced');
  const tip = menu.voices.length === 0
    ? tr('voiceSettings.loadingTheSystemSVoices')
    : missing && !foreign
      ? tr('voiceSettings.voiceMissing', { saved: esc(saved) })
      : hasGood
        ? tr('voiceSettings.naturalAndEnhancedVoicesSound')
        : tr('voiceSettings.onlyBasicVoicesAreInstalled');
  const pitch = clampPitch(opts.pitch);
  return `<div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voiceName">${tr('voiceSettings.systemVoice')}</label><span class="set-hint">${tip}</span></div>
      <div class="voice-pick"><select id="voiceName" class="voice-select" data-voice="name">${options}</select>
      ${active ? '' : `<button class="chip-btn" data-action="voiceUseSystem">${tr('voiceSettings.use')}</button>`}</div></div>
    <div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voicePitch">${tr('voiceSettings.pitch')}</label><span class="set-hint">${tr('voiceSettings.systemVoicesOnly')}</span></div>
      <div class="voice-range"><input id="voicePitch" class="voice-slider" type="range" data-voice="pitch" min="${PITCH_RANGE.min}" max="${PITCH_RANGE.max}" step="${PITCH_RANGE.step}" value="${pitch}" aria-valuetext="${fmtPitch(pitch)}"><output data-voice-out="pitch">${fmtPitch(pitch)}</output></div></div>`;
}

/* --------------------------------------------------------------- neural */

function progress(n: NeuralMenu | undefined, id: string): { pct: number; text: string } | null {
  const d = n?.status?.download;
  if (!d || d.model_id !== id || d.phase !== 'downloading') return null;
  const pct = d.total_bytes ? Math.min(100, Math.floor((d.downloaded_bytes / d.total_bytes) * 100)) : 0;
  return { pct, text: tr('voice.progress', { value: formatMB(d.downloaded_bytes), value2: formatMB(d.total_bytes) }) };
}

function modelRow(m: VoiceModel, opts: VoiceOptions, n: NeuralMenu | undefined): string {
  const st = n?.status;
  const installed = !!st?.installed.includes(m.id);
  const inUse = installed && opts.model === m.id;
  const busy = st?.download.phase === 'downloading';
  const prog = progress(n, m.id);
  const need = missingBytes(m, new Set(st?.present_files ?? []));
  const total = modelBytes(m);
  let action: string;
  if (prog) {
    action = `<div class="vm-progress" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${prog.pct}" aria-label="${tr('voiceSettings.downloading', { label: esc(modelLabel(m)) })}"><i style="width:${prog.pct}%"></i></div><span class="vm-size">${prog.text}</span><button class="chip-btn" data-action="voiceCancel">${tr('coach.cancel')}</button>`;
  } else if (inUse) {
    action = `<span class="vm-state is-on">${tr('voiceSettings.activeIndicator', { value: icons.check(14) })}</span><button class="icon-btn vm-del" data-action="voiceDelete" data-model="${m.id}" aria-label="${tr('voiceSettings.delete', { family: esc(m.family), label: esc(modelLabel(m)) })}" title="${tr('voiceSettings.deleteSize', { value: formatMB(total) })}">${icons.trash(15)}</button>`;
  } else if (installed) {
    action = `<button class="chip-btn" data-primary data-action="voiceUse" data-model="${m.id}">${tr('voiceSettings.use')}</button><button class="icon-btn vm-del" data-action="voiceDelete" data-model="${m.id}" aria-label="${tr('voiceSettings.delete', { family: esc(m.family), label: esc(modelLabel(m)) })}" title="${tr('voiceSettings.deleteSize', { value: formatMB(total) })}">${icons.trash(15)}</button>`;
  } else {
    const label = need < total ? tr('voiceSettings.downloadRemaining', { value: formatMB(need) }) : tr('voiceSettings.downloadSize', { value: formatMB(need) });
    action = `<button class="chip-btn" data-action="voiceDownload" data-model="${m.id}"${busy ? ` disabled title="${tr('voiceSettings.anotherVoiceIsDownloading')}"` : ''}>${icons.download(14)}<span>${label}</span></button>`;
  }
  const failed = st?.download.model_id === m.id && (st.download.phase === 'failed') && st.download.error;
  return `<li class="vm-row${inUse ? ' is-active' : ''}" data-model-row="${m.id}">
    <div class="vm-text"><span class="vm-name">${esc(modelLabel(m))}</span><span class="vm-blurb">${esc(modelDescription(m))}</span>${m.engine === 'piper' ? `<span class="vm-meta">${esc(piperLicense(m))} · <a href="${esc(m.modelCard ?? m.source)}" target="_blank" rel="noreferrer">${tr('voiceSettings.modelCard')}</a></span>` : ''}${failed ? `<span class="vm-error" role="alert">${esc(failed)}</span>` : ''}</div>
    <div class="vm-action">${action}</div></li>`;
}

function voicePicker(m: VoiceModel, opts: VoiceOptions): string {
  if (m.voices.length < 2) return '';
  const chosen = opts.neural_voice && m.voices.some((v) => v.id === opts.neural_voice) ? opts.neural_voice : m.defaultVoice;
  const groups = new Map<string, CatalogVoice[]>();
  for (const v of m.voices) {
    const g = tr(v.gender === 'female' ? 'voiceSettings.women' : 'voiceSettings.men', { accent: accentLabel(v) });
    groups.set(g, [...(groups.get(g) ?? []), v]);
  }
  const optionsHtml = [...groups]
    .map(([g, vs]) => `<optgroup label="${esc(g)}">${vs.map((v) => `<option value="${esc(v.id)}"${v.id === chosen ? ' selected' : ''}>${esc(neuralVoiceLabel(v))}</option>`).join('')}</optgroup>`)
    .join('');
  return `<div class="set-row is-stack"><div class="set-text"><label class="set-label" for="neuralVoice">${tr('settings.voice')}</label>${m.engine === 'kokoro' ? `<span class="set-hint">${tr('voiceSettings.gradesAreKokoroSOwn')}</span>` : ''}</div>
    <div class="voice-pick"><select id="neuralVoice" class="voice-select" data-voice="neural">${optionsHtml}</select></div></div>`;
}

function runtimeLine(n: NeuralMenu | undefined, model: VoiceModel | null): string {
  if (!n || !model) return '';
  if (n.warming) return `<p class="vm-runtime" role="status">${tr('voiceSettings.loadingIntoMemory', { family: esc(model.family) })}</p>`;
  const r = n.runtime;
  if (!r || r.model !== model.id) return '';
  const where = r.backend === 'webgpu' ? tr('voiceSettings.theGraphicsCardWebGPU') : tr('voiceSettings.theProcessor', { threads: r.threads, value: r.threads === 1 ? tr('settings.thread') : tr('settings.threads') });
  const pace = r.speedFactor != null ? tr('voiceSettings.speaks', { value: r.speedFactor >= 1 ? tr('voiceSettings.fasterThanRealTime', { value: formatDecimal(r.speedFactor, 1) }) : tr('voiceSettings.atRealTimeASmaller', { value: formatDecimal(r.speedFactor, 2) }) }) : '';
  return `<p class="vm-runtime" role="status">${tr('voiceSettings.runningOn', { where, pace })}</p>`;
}

function enginePanel(engine: TtsEngine, language: SpeechLanguage, opts: VoiceOptions, n: NeuralMenu | undefined): string {
  const models = modelsFor(language).filter((m) => m.engine === engine);
  const installed = n?.status?.installed ?? [];
  const inUse = models.find((m) => m.id === opts.model && installed.includes(m.id)) ?? null;
  // The voice list follows the model in use, else the first one on disk, so it can be tried.
  const showVoices = inUse ?? models.find((m) => installed.includes(m.id)) ?? null;
  const first = models[0] as VoiceModel;
  const licence = engine === 'piper'
    ? tr('voiceSettings.eachPiperVoiceIsIts')
    : `${first.license} · <a href="${esc(first.source)}" target="_blank" rel="noreferrer">${esc(first.source.replace('https://', ''))}</a>`;
  return `<p class="set-hint pad">${esc(tr(ENGINE_INFO[engine].summary))}</p>
    <ul class="vm-list" aria-label="${tr('voiceSettings.downloads', { value: esc(ENGINE_INFO[engine].name) })}">${models.map((m) => modelRow(m, opts, n)).join('')}</ul>
    ${showVoices ? voicePicker(showVoices, opts) : ''}
    ${runtimeLine(n, inUse)}
    <p class="set-hint pad vm-licence">${engine === 'piper' ? esc(licence) : licence}</p>`;
}

/* ---------------------------------------------------------------- section */

/** Read-aloud settings. `compact` is the review drawer: the voice in use, speed and Test. */
export function voiceSection(st: ReviewSettings, menu: FullVoiceMenu, compact = false): string {
  const language = menu.language ?? 'en';
  const opts = optionsFor(st.voice_options, language);
  const rate = clampRate(opts.rate);
  const n = menu.neural;
  const installed = n?.status?.installed ?? [];
  const active = activeEngine(opts, installed);
  const silent = active === 'system' && language !== 'en' && !menu.voices.length ? languageNotice(language) : '';
  const head = `<h3>${tr('settings.voice')}</h3>
    ${toggleRow(st.voice, 'voice', tr('voiceSettings.readAloud'), tr('voiceSettings.readAloudHelp'))}
    ${toggleRow(st.voice_skip_better ?? false, 'voice_skip_better', tr('voiceSettings.skipWasBetter'), tr('voiceSettings.leaveTheBetterMoveSection'))}${compact ? '' : languageRow(menu, language)}${silent}`;
  const error = n?.error ? `<p class="set-msg is-warn vm-err" role="alert">${icons.warn(15)}<span>${tr('voiceSettings.systemFallback', { value: esc(n.error.replace(/\.+$/, '')) })}</span></p>` : '';

  if (compact) {
    const model = active === 'system' ? null : findModel(opts.model);
    const picker = model
      ? voicePicker(model, opts) || `<p class="set-hint pad">${esc(model.family)} · ${esc(modelLabel(model))}</p>`
      : systemPanel(opts, menu, true);
    return `<section class="voice-sec">${head}
      ${picker}
      ${speedRow(rate)}
      <div class="set-row"><div class="set-text"><span class="set-hint">${tr('voiceSettings.naturalNeuralVoicesKokoroKitten')}</span></div>
        <div class="voice-pick is-end">${testButton()}<button class="chip-btn" data-action="goSettings" data-section="voice">${tr('voiceSettings.moreVoices')}</button></div></div>
      ${error}
    </section>`;
  }

  const engines = ENGINES.filter((e) => modelsFor(language).some((m) => m.engine === e));
  const panel: Panel = openPanel && (openPanel === 'system' || engines.includes(openPanel)) ? openPanel : active;
  const tabs = (['system', ...engines] as Panel[])
    .map((p) => {
      const name = p === 'system' ? tr('voiceSettings.system') : ENGINE_INFO[p].name;
      const hasDl = p !== 'system' && modelsFor(language).some((m) => m.engine === p && installed.includes(m.id));
      const sub = p === 'system' && (!menu.supported || silent)
        ? tr('voiceSettings.unavailable')
        : p === active
          ? tr('voiceSettings.inUse')
          : p === 'system'
            ? tr('voiceSettings.builtIn')
            : hasDl
              ? tr('voiceSettings.downloaded')
              : tr('voiceSettings.download');
      return `<button role="tab" class="vm-tab${p === active ? ' is-active' : ''}" data-action="voicePanel" data-panel="${p}" aria-selected="${p === panel}" aria-controls="voicePanel"><b>${esc(name)}</b><small>${sub}</small></button>`;
    })
    .join('');
  const body = panel === 'system' ? systemPanel(opts, menu, active === 'system') : enginePanel(panel, language, opts, n);
  const storage = n?.status
    ? `<p class="set-hint pad">${tr('voiceSettings.downloadPrivacy', { value: formatMB(n.status.disk_bytes), value2: esc(n.status.folder || tr('voiceSettings.theAppSDataFolder')) })}</p>`
    : '';
  const gpu = n?.gpuAvailable && engines.includes('kokoro')
    ? toggleRow(opts.gpu !== false, 'voice_gpu', tr('voiceSettings.kokoroGpu'), tr('voiceSettings.muchFasterWhereItWorks'))
    : '';
  return `<section class="voice-sec">${head}
    <div class="set-row is-stack"><div class="set-text"><span class="set-label">${tr('engine.dialog')}</span><span class="set-hint">${tr('voiceSettings.theBuiltInSystemVoice')}</span></div>
      <div class="vm-tabs" role="tablist" aria-label="${tr('voiceSettings.voiceEngine')}">${tabs}</div></div>
    <div id="voicePanel" class="vm-panel" role="tabpanel">${body}</div>
    ${speedRow(rate)}
    <div class="set-row"><div class="set-text"><span class="set-hint">${tr('voiceSettings.hearTheVoiceInUse')}</span></div><div class="voice-pick is-end">${testButton()}</div></div>
    ${error}
    ${gpu}
    ${storage}
    ${opts.name || opts.model || Object.keys(opts.by_language ?? {}).length || rate !== 1 || opts.pitch !== 1 ? `<div class="set-row"><div class="set-text"><span class="set-hint">${tr('voiceSettings.backToTheAutomaticSystem')}</span></div><button class="chip-btn" data-action="resetVoice">${icons.retry(14)}<span>${tr('settings.reset')}</span></button></div>` : ''}
  </section>`;
}

/* ---------------------------------------------------------------- events */

/** The drawer always shows the voice of the page's language, the Settings screen the one picked there. */
const formLanguage = (root: ParentNode): SpeechLanguage => speechLanguage(root.querySelector<HTMLSelectElement>('[data-voice="language"]')?.value) ?? documentLanguage();

/** The voice controls' current values, read from the form so Test plays what is on screen. */
export function voiceFromForm(root: ParentNode, st: ReviewSettings): VoiceOptions {
  const base = { ...DEFAULT_VOICE_OPTIONS, ...st.voice_options };
  const language = formLanguage(root);
  const name = root.querySelector<HTMLSelectElement>('[data-voice="name"]')?.value;
  const rate = root.querySelector<HTMLInputElement>('[data-voice="rate"]')?.value;
  const pitch = root.querySelector<HTMLInputElement>('[data-voice="pitch"]')?.value;
  const neural = root.querySelector<HTMLSelectElement>('[data-voice="neural"]')?.value;
  return {
    ...(name === undefined ? base : withVoice(base, language, { name: name || null })),
    rate: rate === undefined ? base.rate : clampRate(Number(rate)),
    pitch: pitch === undefined ? base.pitch : clampPitch(Number(pitch)),
    neural_voice: neural === undefined ? (base.neural_voice ?? null) : neural || null,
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
  const key = t.dataset?.['voice'];
  if (!key) return false;
  if (key === 'language') {
    openLanguage = speechLanguage((t as HTMLSelectElement).value);
    openPanel = null;
    void ctl.voice.refreshModels();
    return true;
  }
  const language = formLanguage(root);
  let options = voiceFromForm(root, ctl.store.state.settings);
  // Picking a system voice while a neural one is in use means "use this system voice".
  if (key === 'name') options = withVoice(options, language, { model: null });
  void ctl.updateSettings({ voice_options: options });
  ctl.voice.preview(options, language);
  return true;
}

async function useModel(ctl: Controller, id: string): Promise<void> {
  const m = findModel(id);
  if (!m) return;
  const st = ctl.store.state.settings;
  const base = { ...DEFAULT_VOICE_OPTIONS, ...st.voice_options };
  const voice = base.neural_voice && m.voices.some((v) => v.id === base.neural_voice) ? base.neural_voice : m.defaultVoice;
  const options: VoiceOptions = { ...withVoice(base, m.language, { model: id }), ...(m.language === 'en' ? { neural_voice: voice } : {}) };
  openPanel = m.engine;
  await ctl.updateSettings({ voice_options: options });
  void ctl.voice.warm(options, m.language).then(() => ctl.voice.preview(options, m.language));
}

/** Clicks in the voice section. True when the click was one of them. */
export function handleVoiceAction(ctl: Controller, el: HTMLElement, root: ParentNode): boolean {
  const d = el.dataset;
  const st = ctl.store.state.settings;
  const base = { ...DEFAULT_VOICE_OPTIONS, ...st.voice_options };
  switch (d['action']) {
    case 'voicePanel':
      openPanel = (d['panel'] as Panel) ?? null;
      ctl.voice.refreshModels();
      return true;
    case 'voiceDownload': {
      const id = d['model'] as string;
      void ctl.voice.downloadModel(id).then((ok) => {
        // A finished download is what the user wanted to hear: switch to it.
        if (ok) void useModel(ctl, id);
      });
      return true;
    }
    case 'voiceCancel':
      void ctl.voice.cancelDownload();
      return true;
    case 'voiceUse':
      void useModel(ctl, d['model'] as string);
      return true;
    case 'voiceUseSystem': {
      const options = withVoice(voiceFromForm(root, st), formLanguage(root), { model: null });
      void ctl.updateSettings({ voice_options: options });
      ctl.voice.preview(options, formLanguage(root));
      return true;
    }
    case 'voiceDelete': {
      const id = d['model'] as string;
      void ctl.voice.deleteModel(id).then(() => {
        const now = ctl.store.state.settings.voice_options;
        const language = findModel(id)?.language ?? 'en';
        if (optionsFor(now, language).model === id) void ctl.updateSettings({ voice_options: withVoice(now, language, { model: null }) });
      });
      return true;
    }
    case 'testVoice':
      ctl.voice.preview(voiceFromForm(root, st), formLanguage(root));
      return true;
    case 'resetVoice':
      ctl.voice.cancel();
      openPanel = null;
      void ctl.updateSettings({ voice_options: null });
      return true;
    case 'toggleSetting':
      if (d['key'] !== 'voice_gpu') return false;
      void ctl.updateSettings({ voice_options: { ...base, gpu: base.gpu === false } });
      return true;
    default:
      return false;
  }
}
