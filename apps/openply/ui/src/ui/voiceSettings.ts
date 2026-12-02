/**
 * The Voice settings: read-aloud on/off, which engine (the system's voices or a downloadable neural
 * model), which voice, speed, and the downloads themselves.
 *
 * Rendering is a pure function of the settings and `Voice.menu()`; clicks and changes come back
 * through `handleVoiceAction` / `handleVoiceChange`. The Settings screen shows everything; the
 * review's drawer shows the compact form (voice, speed, Test) with a link to the rest.
 */
import { DEFAULT_VOICE_OPTIONS, type ReviewSettings, type VoiceOptions } from '../data/types';
import { PITCH_RANGE, QUALITY_LABEL, RATE_RANGE, clampPitch, clampRate, voiceQuality, type VoiceLike, type VoiceMenu } from '../logic/speech';
import { CATALOG, ENGINE_INFO, findModel, formatMB, missingBytes, modelBytes, type CatalogVoice, type TtsEngine, type VoiceModel } from '../tts/catalog';
import type { Controller } from '../state/actions';
import { escapeHtml as esc, icons } from './icons';
import type { NeuralMenu } from './voice';

export type FullVoiceMenu = VoiceMenu & { neural?: NeuralMenu };
type Panel = 'system' | TtsEngine;

const ENGINES: TtsEngine[] = ['kokoro', 'kitten', 'piper'];

/** Which engine's panel is open. View state only; picking a voice is what changes the setting. */
let openPanel: Panel | null = null;

export function voicePanelKey(): string {
  return openPanel ?? '';
}

const fmtRate = (n: number) => `${n.toFixed(2).replace(/0$/, '')}×`;
const fmtPitch = (n: number) => (Math.abs(n - 1) < 0.001 ? 'Normal' : `${n > 1 ? '+' : '−'}${Math.round(Math.abs(n - 1) * 100)}%`);

function toggleRow(on: boolean, key: string, label: string, hint: string): string {
  return `<div class="set-row"><div class="set-text"><span class="set-label">${esc(label)}</span><span class="set-hint">${esc(hint)}</span></div>
    <button class="switch" role="switch" aria-checked="${on}" aria-label="${esc(label)}" data-action="toggleSetting" data-key="${key}"><span class="switch-track"><span class="switch-thumb"></span></span></button></div>`;
}

function systemVoiceLabel(v: VoiceLike): string {
  return `${v.name} — ${QUALITY_LABEL[voiceQuality(v)]}${v.localService ? '' : ', online'}`;
}

function neuralVoiceLabel(v: CatalogVoice): string {
  const bits = [v.accent === 'US' ? 'American' : v.accent === 'UK' ? 'British' : v.accent, v.gender];
  if (v.grade) bits.push(`grade ${v.grade}`);
  return `${v.name} — ${bits.join(', ')}`;
}

/** The engine whose voice is in use: the chosen model's, once it is on disk. */
function activeEngine(opts: VoiceOptions, installed: readonly string[]): Panel {
  const m = findModel(opts.model);
  return m && installed.includes(m.id) ? m.engine : 'system';
}

function speedRow(rate: number): string {
  return `<div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voiceRate">Speed</label></div>
      <div class="voice-range"><input id="voiceRate" class="voice-slider" type="range" data-voice="rate" min="${RATE_RANGE.min}" max="${RATE_RANGE.max}" step="${RATE_RANGE.step}" value="${rate}" aria-valuetext="${fmtRate(rate)}"><output data-voice-out="rate">${fmtRate(rate)}</output></div></div>`;
}

function testButton(): string {
  return `<button class="chip-btn" data-action="testVoice" title="Hear a sample sentence">${icons.speaker(14)}<span>Test</span></button>`;
}

/* --------------------------------------------------------------- system */

function systemPanel(opts: VoiceOptions, menu: FullVoiceMenu, active: boolean): string {
  if (!menu.supported) return `<p class="set-hint pad">This system offers no speech synthesis of its own. Download a voice above to read aloud.</p>`;
  const saved = opts.name;
  const missing = saved && !menu.voices.some((v) => v.name === saved);
  const autoName = menu.auto ? `Automatic (${esc(menu.auto.name)})` : 'Automatic';
  const options = [
    `<option value="" ${!saved || missing ? 'selected' : ''}>${autoName}</option>`,
    ...menu.voices.map((v) => `<option value="${esc(v.name)}" ${v.name === saved ? 'selected' : ''}>${esc(systemVoiceLabel(v))}</option>`),
  ].join('');
  const hasGood = menu.voices.some((v) => voiceQuality(v) === 'natural' || voiceQuality(v) === 'enhanced');
  const tip = menu.voices.length === 0
    ? 'Loading the system’s voices…'
    : missing
      ? `“${esc(saved)}” is not installed on this computer, so the automatic voice is used.`
      : hasGood
        ? 'Natural and Enhanced voices sound the most human. Online voices need an internet connection.'
        : 'Only basic voices are installed here. The downloadable voices above sound far better.';
  const pitch = clampPitch(opts.pitch);
  return `<div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voiceName">System voice</label><span class="set-hint">${tip}</span></div>
      <div class="voice-pick"><select id="voiceName" class="voice-select" data-voice="name">${options}</select>
      ${active ? '' : `<button class="chip-btn" data-action="voiceUseSystem">Use</button>`}</div></div>
    <div class="set-row is-stack"><div class="set-text"><label class="set-label" for="voicePitch">Pitch</label><span class="set-hint">System voices only.</span></div>
      <div class="voice-range"><input id="voicePitch" class="voice-slider" type="range" data-voice="pitch" min="${PITCH_RANGE.min}" max="${PITCH_RANGE.max}" step="${PITCH_RANGE.step}" value="${pitch}" aria-valuetext="${fmtPitch(pitch)}"><output data-voice-out="pitch">${fmtPitch(pitch)}</output></div></div>`;
}

/* --------------------------------------------------------------- neural */

function progress(n: NeuralMenu | undefined, id: string): { pct: number; text: string } | null {
  const d = n?.status?.download;
  if (!d || d.model_id !== id || d.phase !== 'downloading') return null;
  const pct = d.total_bytes ? Math.min(100, Math.floor((d.downloaded_bytes / d.total_bytes) * 100)) : 0;
  return { pct, text: `${formatMB(d.downloaded_bytes)} of ${formatMB(d.total_bytes)}` };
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
    action = `<div class="vm-progress" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${prog.pct}" aria-label="Downloading ${esc(m.label)}"><i style="width:${prog.pct}%"></i></div><span class="vm-size">${prog.text}</span><button class="chip-btn" data-action="voiceCancel">Cancel</button>`;
  } else if (inUse) {
    action = `<span class="vm-state is-on">${icons.check(14)}In use</span><button class="icon-btn vm-del" data-action="voiceDelete" data-model="${m.id}" aria-label="Delete ${esc(m.family)} ${esc(m.label)}" title="Delete (${formatMB(total)})">${icons.trash(15)}</button>`;
  } else if (installed) {
    action = `<button class="chip-btn" data-primary data-action="voiceUse" data-model="${m.id}">Use</button><button class="icon-btn vm-del" data-action="voiceDelete" data-model="${m.id}" aria-label="Delete ${esc(m.family)} ${esc(m.label)}" title="Delete (${formatMB(total)})">${icons.trash(15)}</button>`;
  } else {
    const label = need < total ? `Download ${formatMB(need)} more` : `Download ${formatMB(need)}`;
    action = `<button class="chip-btn" data-action="voiceDownload" data-model="${m.id}"${busy ? ' disabled title="Another voice is downloading"' : ''}>${icons.download(14)}<span>${label}</span></button>`;
  }
  const failed = st?.download.model_id === m.id && (st.download.phase === 'failed') && st.download.error;
  return `<li class="vm-row${inUse ? ' is-active' : ''}" data-model-row="${m.id}">
    <div class="vm-text"><span class="vm-name">${esc(m.label)}</span><span class="vm-blurb">${esc(m.blurb)}</span>${m.engine === 'piper' ? `<span class="vm-meta">${esc(m.license)} · <a href="${esc(m.modelCard ?? m.source)}" target="_blank" rel="noreferrer">model card</a></span>` : ''}${failed ? `<span class="vm-error" role="alert">${esc(failed)}</span>` : ''}</div>
    <div class="vm-action">${action}</div></li>`;
}

function voicePicker(m: VoiceModel, opts: VoiceOptions): string {
  if (m.voices.length < 2) return '';
  const chosen = opts.neural_voice && m.voices.some((v) => v.id === opts.neural_voice) ? opts.neural_voice : m.defaultVoice;
  const groups = new Map<string, CatalogVoice[]>();
  for (const v of m.voices) {
    const g = `${v.accent === 'US' ? 'American' : v.accent === 'UK' ? 'British' : v.accent} ${v.gender === 'female' ? 'women' : 'men'}`;
    groups.set(g, [...(groups.get(g) ?? []), v]);
  }
  const optionsHtml = [...groups]
    .map(([g, vs]) => `<optgroup label="${esc(g)}">${vs.map((v) => `<option value="${esc(v.id)}"${v.id === chosen ? ' selected' : ''}>${esc(neuralVoiceLabel(v))}</option>`).join('')}</optgroup>`)
    .join('');
  return `<div class="set-row is-stack"><div class="set-text"><label class="set-label" for="neuralVoice">Voice</label>${m.engine === 'kokoro' ? '<span class="set-hint">Grades are Kokoro’s own: Heart and Bella are the most polished.</span>' : ''}</div>
    <div class="voice-pick"><select id="neuralVoice" class="voice-select" data-voice="neural">${optionsHtml}</select></div></div>`;
}

function runtimeLine(n: NeuralMenu | undefined, model: VoiceModel | null): string {
  if (!n || !model) return '';
  if (n.warming) return `<p class="vm-runtime" role="status">Loading ${esc(model.family)} into memory…</p>`;
  const r = n.runtime;
  if (!r || r.model !== model.id) return '';
  const where = r.backend === 'webgpu' ? 'the graphics card (WebGPU)' : `the processor, ${r.threads} ${r.threads === 1 ? 'thread' : 'threads'}`;
  const pace = r.speedFactor != null ? ` · speaks ${r.speedFactor >= 1 ? `${r.speedFactor.toFixed(1)}× faster than real time` : `at ${r.speedFactor.toFixed(2)}× real time; a smaller model will keep up better`}` : '';
  return `<p class="vm-runtime" role="status">Running on ${where}${pace}.</p>`;
}

function enginePanel(engine: TtsEngine, opts: VoiceOptions, n: NeuralMenu | undefined): string {
  const models = CATALOG.models.filter((m) => m.engine === engine);
  const installed = n?.status?.installed ?? [];
  const inUse = models.find((m) => m.id === opts.model && installed.includes(m.id)) ?? null;
  // The voice list follows the model in use, else the first one on disk, so it can be tried.
  const showVoices = inUse ?? models.find((m) => installed.includes(m.id)) ?? null;
  const first = models[0] as VoiceModel;
  const licence = engine === 'piper'
    ? 'Each Piper voice is its own download and carries its own licence; check the model card before using a voice outside personal study.'
    : `${first.license} · <a href="${esc(first.source)}" target="_blank" rel="noreferrer">${esc(first.source.replace('https://', ''))}</a>`;
  return `<p class="set-hint pad">${esc(ENGINE_INFO[engine].summary)}</p>
    <ul class="vm-list" aria-label="${esc(ENGINE_INFO[engine].name)} downloads">${models.map((m) => modelRow(m, opts, n)).join('')}</ul>
    ${showVoices ? voicePicker(showVoices, opts) : ''}
    ${runtimeLine(n, inUse)}
    <p class="set-hint pad vm-licence">${engine === 'piper' ? esc(licence) : licence}</p>`;
}

/* ---------------------------------------------------------------- section */

/** Read-aloud settings. `compact` is the review drawer: the voice in use, speed and Test. */
export function voiceSection(st: ReviewSettings, menu: FullVoiceMenu, compact = false): string {
  const opts = { ...DEFAULT_VOICE_OPTIONS, ...st.voice_options };
  const rate = clampRate(opts.rate);
  const n = menu.neural;
  const installed = n?.status?.installed ?? [];
  const active = activeEngine(opts, installed);
  const head = `<h3>Voice</h3>
    ${toggleRow(st.voice, 'voice', 'Read aloud', 'Reads the coach card; with autoplay it waits for the voice before moving on.')}
    ${toggleRow(st.voice_skip_better ?? false, 'voice_skip_better', 'Skip “was better”', 'Leave the better-move section out of coach narration.')}`;
  const error = n?.error ? `<p class="set-msg is-warn vm-err" role="alert">${icons.warn(15)}<span>${esc(n.error.replace(/\.+$/, ''))}. The system voice read the card instead.</span></p>` : '';

  if (compact) {
    const model = active === 'system' ? null : findModel(opts.model);
    const picker = model
      ? voicePicker(model, opts) || `<p class="set-hint pad">${esc(model.family)} · ${esc(model.label)}</p>`
      : systemPanel(opts, menu, true);
    return `<section class="voice-sec">${head}
      ${picker}
      ${speedRow(rate)}
      <div class="set-row"><div class="set-text"><span class="set-hint">Natural neural voices (Kokoro, Kitten, Piper) download once and run on this computer.</span></div>
        <div class="voice-pick is-end">${testButton()}<button class="chip-btn" data-action="goSettings" data-section="voice">More voices</button></div></div>
      ${error}
    </section>`;
  }

  const panel: Panel = openPanel ?? active;
  const tabs = (['system', ...ENGINES] as Panel[])
    .map((p) => {
      const name = p === 'system' ? 'System' : ENGINE_INFO[p].name;
      const hasDl = p !== 'system' && CATALOG.models.some((m) => m.engine === p && installed.includes(m.id));
      const sub = p === 'system' && !menu.supported
        ? 'Unavailable'
        : p === active
          ? 'In use'
          : p === 'system'
            ? 'Built in'
            : hasDl
              ? 'Downloaded'
              : 'Download';
      return `<button role="tab" class="vm-tab${p === active ? ' is-active' : ''}" data-action="voicePanel" data-panel="${p}" aria-selected="${p === panel}" aria-controls="voicePanel"><b>${esc(name)}</b><small>${sub}</small></button>`;
    })
    .join('');
  const body = panel === 'system' ? systemPanel(opts, menu, active === 'system') : enginePanel(panel, opts, n);
  const storage = n?.status
    ? `<p class="set-hint pad">Downloaded voices: ${formatMB(n.status.disk_bytes)} in ${esc(n.status.folder || 'the app’s data folder')}. They are fetched once from Hugging Face, checked against a fixed checksum, and run entirely on this computer; nothing you review is sent anywhere.</p>`
    : '';
  const gpu = n?.gpuAvailable
    ? toggleRow(opts.gpu !== false, 'voice_gpu', 'Use the graphics card for Kokoro', 'Much faster where it works. Turn off if speech stutters or sounds wrong.')
    : '';
  return `<section class="voice-sec">${head}
    <div class="set-row is-stack"><div class="set-text"><span class="set-label">Engine</span><span class="set-hint">The built-in system voice, or a natural-sounding voice model you download once.</span></div>
      <div class="vm-tabs" role="tablist" aria-label="Voice engine">${tabs}</div></div>
    <div id="voicePanel" class="vm-panel" role="tabpanel">${body}</div>
    ${speedRow(rate)}
    <div class="set-row"><div class="set-text"><span class="set-hint">Hear the voice in use on a sample coach sentence.</span></div><div class="voice-pick is-end">${testButton()}</div></div>
    ${error}
    ${gpu}
    ${storage}
    ${opts.name || opts.model || rate !== 1 || opts.pitch !== 1 ? `<div class="set-row"><div class="set-text"><span class="set-hint">Back to the automatic system voice at normal speed and pitch. Downloads stay on disk.</span></div><button class="chip-btn" data-action="resetVoice">${icons.retry(14)}<span>Reset</span></button></div>` : ''}
  </section>`;
}

/* ---------------------------------------------------------------- events */

/** The voice controls' current values, read from the form so Test plays what is on screen. */
export function voiceFromForm(root: ParentNode, st: ReviewSettings): VoiceOptions {
  const base = { ...DEFAULT_VOICE_OPTIONS, ...st.voice_options };
  const name = root.querySelector<HTMLSelectElement>('[data-voice="name"]')?.value;
  const rate = root.querySelector<HTMLInputElement>('[data-voice="rate"]')?.value;
  const pitch = root.querySelector<HTMLInputElement>('[data-voice="pitch"]')?.value;
  const neural = root.querySelector<HTMLSelectElement>('[data-voice="neural"]')?.value;
  return {
    ...base,
    name: name === undefined ? base.name : name || null,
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
  let options = voiceFromForm(root, ctl.store.state.settings);
  // Picking a system voice while a neural one is in use means "use this system voice".
  if (key === 'name') options = { ...options, model: null };
  void ctl.updateSettings({ voice_options: options });
  ctl.voice.preview(options);
  return true;
}

async function useModel(ctl: Controller, id: string): Promise<void> {
  const m = findModel(id);
  if (!m) return;
  const st = ctl.store.state.settings;
  const base = { ...DEFAULT_VOICE_OPTIONS, ...st.voice_options };
  const voice = base.neural_voice && m.voices.some((v) => v.id === base.neural_voice) ? base.neural_voice : m.defaultVoice;
  const options: VoiceOptions = { ...base, model: id, neural_voice: voice };
  openPanel = m.engine;
  await ctl.updateSettings({ voice_options: options });
  void ctl.voice.warm(options).then(() => ctl.voice.preview(options));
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
      const options = { ...voiceFromForm(root, st), model: null };
      void ctl.updateSettings({ voice_options: options });
      ctl.voice.preview(options);
      return true;
    }
    case 'voiceDelete': {
      const id = d['model'] as string;
      void ctl.voice.deleteModel(id).then(() => {
        if (base.model === id) void ctl.updateSettings({ voice_options: { ...base, model: null } });
      });
      return true;
    }
    case 'testVoice':
      ctl.voice.preview(voiceFromForm(root, st));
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
