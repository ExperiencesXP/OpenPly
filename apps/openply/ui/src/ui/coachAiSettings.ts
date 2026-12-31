import type { AppSource, CoachConnectionTest } from '../data/appTypes';
import type { CoachReasoning, ReviewSettings } from '../data/types';
import { documentLanguage, formatDecimal, t as tr, tn } from '../i18n';
import { coachAiConfigured, coachAiDefaultModel, coachAiModelChoices, coachAiPinned, coachErrorText, DEFAULT_LOCAL_MODEL, resolveCoachModel } from '../logic/coachChat';
import { SPEECH_LANGUAGES, speechLanguageName } from '../logic/speechLanguage';
import { escapeHtml, icons } from './icons';
import { row, seg, toggle } from './settings';

export const DEFAULT_OLLAMA_URL = 'http://localhost:11434';

export type CoachAiServer = 'ollama' | 'openai';

export interface CoachAiFormValues {
  provider: 'off' | CoachAiServer;
  /** The server URL: the local server's for `ollama`, the base URL for `openai`. */
  url: string;
  apiKey: string;
}

/** Discovered models for one provider, as Settings → Coach AI shows them. */
export interface CoachModelsState {
  provider: CoachAiServer;
  loading: boolean;
  error: string | null;
  models: string[];
}

/** The two checks the user can run here. Neither saves anything. */
export interface CoachSetupState {
  /** "Find Ollama on this computer": the models it lists, once asked. */
  find: { loading: boolean; models: string[] | null } | null;
  test: { provider: CoachAiServer; loading: boolean; result: CoachConnectionTest | null; error: string | null } | null;
}

/** Ollama runs these on its own servers, whatever the URL (`coach_ai::is_cloud_model`). */
export function isCloudModel(model: string): boolean {
  return /:(.*-)?cloud$/i.test(model.trim());
}

/** Finding a local server and testing the connection: each contacts a server only when clicked. */
export class CoachAiSetup {
  state: CoachSetupState = { find: null, test: null };
  private ticket = 0;

  constructor(private readonly source: Pick<AppSource, 'coachListModels' | 'coachTestConnection'>, private readonly changed: () => void) {}

  private set(patch: Partial<CoachSetupState>): void {
    this.state = { ...this.state, ...patch };
    this.changed();
  }

  /** The provider, URL or model changed: an earlier answer no longer describes it. */
  forget(): void {
    this.ticket++;
    this.state = { find: null, test: null };
  }

  async find(): Promise<void> {
    if (!this.source.coachListModels || this.state.find?.loading) return;
    const ticket = ++this.ticket;
    this.set({ find: { loading: true, models: null } });
    let models: string[] | null = null;
    try {
      models = (await this.source.coachListModels({ provider: 'ollama', url: DEFAULT_OLLAMA_URL })).models;
    } catch {
      // Not running, or not Ollama: the section says how to get it.
    }
    if (ticket === this.ticket) this.set({ find: { loading: false, models } });
  }

  async test(provider: CoachAiServer, url: string, apiKey: string): Promise<void> {
    if (!this.source.coachTestConnection || this.state.test?.loading) return;
    const ticket = ++this.ticket;
    this.set({ test: { provider, loading: true, result: null, error: null } });
    try {
      const result = await this.source.coachTestConnection({ provider, url: url || null, apiKey: apiKey || null });
      if (ticket === this.ticket) this.set({ test: { provider, loading: false, result, error: null } });
    } catch (e) {
      if (ticket === this.ticket) this.set({ test: { provider, loading: false, result: null, error: e instanceof Error ? e.message : String(e) } });
    }
  }
}

/** Switch Coach AI on with a model the local Ollama listed. */
export function useOllamaPatch(model: string): Partial<ReviewSettings> {
  return { coach_ai_provider: 'ollama', coach_ai_ollama_url: DEFAULT_OLLAMA_URL, coach_ai_ollama_model: model.trim() };
}

function findBlock(st: ReviewSettings, setup: CoachSetupState | null, desktop: boolean): string {
  const find = setup?.find ?? null;
  const command = `ollama pull ${DEFAULT_LOCAL_MODEL}`;
  const current = st.coach_ai_provider === 'ollama' ? coachAiDefaultModel(st) : '';
  let status = '';
  if (find?.loading) status = `<p class="set-hint" role="status">${escapeHtml(tr('coachAi.finding'))}</p>`;
  else if (find && !find.models) status = `<p class="set-hint is-wrong" role="status">${escapeHtml(tr('coachAi.notFound'))}</p>`;
  else if (find?.models && !find.models.length) status = `<p class="set-hint" role="status">${withCode(tr('coachAi.foundEmpty', { command: '\0' }), [command])}</p>`;
  else if (find?.models) {
    status = `<p class="set-hint" role="status">${escapeHtml(tn('coachAi.found', find.models.length))}</p>
      <ul class="ca-model-list">${find.models.map((m) => `<li class="ca-model">
        <span class="ca-model-name" title="${escapeHtml(m)}">${escapeHtml(m)}</span>
        ${isCloudModel(m) ? `<span class="set-hint">${escapeHtml(tr('coachAi.cloudModel'))}</span>` : ''}
        <button class="chip-btn" type="button" data-action="useOllamaModel" data-value="${escapeHtml(m)}" aria-label="${escapeHtml(tr('coachAi.use', { model: m }))}"${m === current ? ' disabled' : ''}>${escapeHtml(tr('coachAi.useShort'))}</button>
      </li>`).join('')}</ul>`;
  }
  return `<div class="set-row is-stack" data-coach-find>
    <div class="ca-models-actions"><button class="chip-btn" type="button" data-action="findOllama"${find?.loading || !desktop ? ' disabled' : ''}>${escapeHtml(tr('coachAi.find'))}</button></div>
    <span class="set-hint">${escapeHtml(tr('coachAi.findHint', { url: DEFAULT_OLLAMA_URL }))}</span>
    ${status}
  </div>`;
}

function testBlock(st: ReviewSettings, setup: CoachSetupState | null, desktop: boolean): string {
  const test = setup?.test && setup.test.provider === st.coach_ai_provider ? setup.test : null;
  const ready = desktop && coachAiConfigured(st) && !test?.loading;
  let status = '';
  if (test?.error) status = `<p class="set-hint is-wrong" role="status">${escapeHtml(coachErrorText(test.error))}</p>`;
  else if (test?.result) {
    const { model, elapsed_ms, on_this_computer, reasoning_refused } = test.result;
    const text = `${tr('coachAi.testOk', { model, seconds: formatDecimal(elapsed_ms / 1000, 1) })} ${tr(on_this_computer ? 'coachAi.testLocal' : 'coachAi.testRemote')}`;
    status = `<p class="set-hint is-ok" role="status">${escapeHtml(text)}</p>${reasoning_refused ? `<p class="set-hint is-wrong">${escapeHtml(tr('coachAi.reasoning.refused'))}</p>` : ''}`;
  }
  return `<div class="set-row is-stack" data-coach-test>
    <div class="ca-models-actions"><button class="chip-btn" type="button" data-action="testCoachAi"${ready ? '' : ' disabled'}>${escapeHtml(tr(test?.loading ? 'coachAi.testing' : 'coachAi.test'))}</button></div>
    <span class="set-hint">${escapeHtml(tr('coachAi.testHint'))}</span>
    ${status}
  </div>`;
}

/** Escaped text whose `\0` marks become code samples. */
function withCode(text: string, samples: string[]): string {
  let i = 0;
  return escapeHtml(text).replace(/\0/g, () => `<code>${escapeHtml(samples[i++] ?? '')}</code>`);
}

function validUrl(raw: string, label: string): string | null | { error: string } {
  const v = raw.trim();
  if (!v) return null;
  try {
    const parsed = new URL(v);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return { error: tr('coachAi.urlScheme', { field: label }) };
    if (parsed.username || parsed.password) return { error: tr('coachAi.urlKey') };
    return v;
  } catch {
    return { error: tr('coachAi.urlInvalid', { field: label }) };
  }
}

/** Validate the connection form; returns the settings patch to save or a message. The key is optional. */
export function coachAiPatch(values: CoachAiFormValues): { ok: true; patch: Partial<ReviewSettings> } | { ok: false; message: string } {
  if (values.provider === 'off') return { ok: true, patch: {} };
  const url = validUrl(values.url, tr(values.provider === 'ollama' ? 'coachAi.serverUrl' : 'coachAi.baseUrl'));
  if (url && typeof url === 'object') return { ok: false, message: url.error };
  if (values.provider === 'ollama') return { ok: true, patch: { coach_ai_ollama_url: url ?? DEFAULT_OLLAMA_URL } };
  if (!url) return { ok: false, message: tr('coachAi.urlMissing') };
  const patch: Partial<ReviewSettings> = { coach_ai_base_url: url };
  // An empty key field leaves the saved key alone (Clear removes it explicitly).
  if (values.apiKey.trim()) patch.coach_ai_api_key = values.apiKey.trim();
  return { ok: true, patch };
}

function pinnedKey(provider: CoachAiServer): 'coach_ai_ollama_pinned' | 'coach_ai_pinned' {
  return provider === 'ollama' ? 'coach_ai_ollama_pinned' : 'coach_ai_pinned';
}

function defaultKey(provider: CoachAiServer): 'coach_ai_ollama_model' | 'coach_ai_model' {
  return provider === 'ollama' ? 'coach_ai_ollama_model' : 'coach_ai_model';
}

/** Pin or unpin `model` for the active provider. */
export function pinPatch(st: ReviewSettings, provider: CoachAiServer, model: string, pinned: boolean): Partial<ReviewSettings> {
  const name = model.trim();
  const list = coachAiPinned({ ...st, coach_ai_provider: provider }).filter((m) => m !== name);
  if (pinned && name) list.push(name);
  return { [pinnedKey(provider)]: list } as Partial<ReviewSettings>;
}

/** Make `model` the default for the active provider. The default is always offered, pinned or not. */
export function defaultPatch(provider: CoachAiServer, model: string): Partial<ReviewSettings> {
  return { [defaultKey(provider)]: model.trim() } as Partial<ReviewSettings>;
}

/** Add a model typed by name: pinned, and the default when there is none yet. */
export function addModelPatch(st: ReviewSettings, provider: CoachAiServer, model: string): Partial<ReviewSettings> {
  const name = model.trim();
  if (!name) return {};
  const patch = pinPatch(st, provider, name, true);
  if (provider === 'openai' && !st.coach_ai_model?.trim()) {
    Object.assign(patch, defaultPatch(provider, name));
  }
  return patch;
}

function modelsBlock(st: ReviewSettings, provider: CoachAiServer, models: CoachModelsState | null, desktop: boolean): string {
  const scoped = { ...st, coach_ai_provider: provider };
  const def = coachAiDefaultModel(scoped);
  const pinned = coachAiPinned(scoped);
  const discovered = models?.provider === provider ? models.models : [];
  const all: string[] = [];
  for (const m of [def, ...pinned, ...discovered]) if (m && !all.includes(m)) all.push(m);
  const rows = all
    .map((m) => {
      const isDefault = m === def;
      const isPinned = isDefault || pinned.includes(m);
      const name = escapeHtml(m);
      return `<li class="ca-model${isPinned ? ' is-pinned' : ''}">
        <span class="ca-model-name" title="${name}">${name}</span>
        <label class="ca-model-opt" title="${escapeHtml(tr(isDefault ? 'coachAi.pinDefault' : 'coachAi.pinHint'))}"><input type="checkbox" data-action="pinCoachModel" value="${name}"${isPinned ? ' checked' : ''}${isDefault ? ' disabled' : ''}> ${escapeHtml(tr('coachAi.pin'))}</label>
        <label class="ca-model-opt"><input type="radio" name="caDefault-${provider}" data-action="defaultCoachModel" value="${name}"${isDefault ? ' checked' : ''}> ${escapeHtml(tr('coachAi.default'))}</label>
      </li>`;
    })
    .join('');
  const loading = models?.provider === provider && models.loading;
  const status = models?.provider === provider
    ? models.loading
      ? `<p class="set-hint" role="status">${escapeHtml(tr('coachAi.looking'))}</p>`
      : models.error
        ? `<p class="set-hint is-wrong" role="status">${escapeHtml(coachErrorText(models.error))}</p>`
        : `<p class="set-hint" role="status">${escapeHtml(models.models.length ? tn('coachAi.foundModels', models.models.length) : tr('coachAi.noModels'))}</p>`
    : '';
  return `<div class="set-row is-stack ca-models" data-coach-models>
    <div class="set-text"><span class="set-label">${escapeHtml(tr('coachAi.models'))}</span><span class="set-hint">${escapeHtml(tr('coachAi.modelsHint'))}</span></div>
    <div class="ca-models-actions">
      <button class="chip-btn" type="button" data-action="discoverCoachModels"${loading || !desktop ? ' disabled' : ''}>${escapeHtml(tr(loading ? 'coachAi.discovering' : 'coachAi.discover'))}</button>
    </div>
    ${status}
    ${rows ? `<ul class="ca-model-list">${rows}</ul>` : `<p class="set-hint">${escapeHtml(tr('coachAi.modelsEmpty'))}</p>`}
    <div class="ca-model-add">
      <label class="sr-only" for="caAddModel">${escapeHtml(tr('coachAi.addName'))}</label>
      <input id="caAddModel" class="set-input" type="text" spellcheck="false" autocomplete="off" placeholder="${escapeHtml(tr('coachAi.addName'))}">
      <button class="chip-btn" type="button" data-action="addCoachModel">${escapeHtml(tr('coachAi.add'))}</button>
    </div>
  </div>`;
}

const REASONING: CoachReasoning[] = ['default', 'off', 'low', 'medium', 'high', 'max'];

/** Values are fixed identifiers, so an unknown stored one shows as the default. */
function reasoningBlock(st: ReviewSettings): string {
  const label = tr('coachAi.reasoning');
  const picked = REASONING.find((level) => level === st.coach_ai_reasoning) ?? 'default';
  const options = REASONING.map((level) => `<option value="${level}"${level === picked ? ' selected' : ''}>${escapeHtml(tr(`coachAi.reasoning.${level}`))}</option>`).join('');
  return row(label, `<label class="sel"><select data-coach-reasoning aria-label="${escapeHtml(label)}">${options}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>`, tr('coachAi.reasoningHint'));
}

/** Only suggestions: any language can be typed. */
const LANGUAGE_SUGGESTIONS = SPEECH_LANGUAGES.filter((code) => code !== 'en').map(speechLanguageName);

function translationLanguageForm(st: ReviewSettings): string {
  const none = !st.coach_ai_translate_language && documentLanguage() === 'en';
  return `<form class="set-form" data-form="translateLanguage" autocomplete="off">
      <div class="set-row is-stack">
        <label class="set-label" for="caTranslateInto">${escapeHtml(tr('openingTranslation.language'))}</label>
        <input id="caTranslateInto" class="set-input" name="language" type="text" dir="auto" size="32" maxlength="40" spellcheck="false" list="caLanguages" aria-describedby="caTranslateIntoHint" value="${escapeHtml(st.coach_ai_translate_language ?? '')}">
        <datalist id="caLanguages">${LANGUAGE_SUGGESTIONS.map((l) => `<option value="${escapeHtml(l)}"></option>`).join('')}</datalist>
        <span class="set-hint" id="caTranslateIntoHint">${escapeHtml(tr(none ? 'openingTranslation.languageNeeded' : 'openingTranslation.languageHint'))}</span>
      </div>
      <div class="set-actions"><button class="chip-btn" type="submit" data-primary>${escapeHtml(tr('openingTranslation.saveLanguage'))}</button></div>
    </form>`;
}

/** Translating Wikibooks opening texts: the switch, then the model, which is the coach's unless changed. */
function translationBlock(st: ReviewSettings): string {
  const label = tr('openingTranslation.model');
  const picked = resolveCoachModel(st, st.coach_ai_translate_model);
  const own = coachAiDefaultModel(st);
  const options = coachAiModelChoices(st).map((m) => `<option value="${m === own ? '' : escapeHtml(m)}"${m === picked ? ' selected' : ''}>${escapeHtml(m === own ? tr('openingTranslation.coachModel', { model: m }) : m)}</option>`).join('');
  const select = `<label class="sel"><select data-translate-model aria-label="${escapeHtml(label)}">${options}</select><span class="sel-chev" aria-hidden="true">${icons.chevronDown(14)}</span></label>`;
  return `${toggle(st, 'coach_ai_translate_openings', tr('openingTranslation.setting'), tr('openingTranslation.settingHint'))}
    ${st.coach_ai_translate_openings ? row(label, select, tr('openingTranslation.modelHint')) + translationLanguageForm(st) : ''}`;
}

/** Settings → Coach AI: off by default; only the chosen provider's settings are shown. */
export function coachAiSection(
  st: ReviewSettings,
  msg: { ok: boolean; text: string } | null,
  desktop: boolean,
  models: CoachModelsState | null = null,
  setup: CoachSetupState | null = null,
): string {
  const provider = st.coach_ai_provider ?? 'off';
  const norm: ReviewSettings = { ...st, coach_ai_provider: provider };
  const keySaved = Boolean(st.coach_ai_api_key?.trim());
  const privacy = provider === 'off'
    ? tr('coachAi.privacyOff')
    : provider === 'ollama'
      ? tr('coachAi.privacyLocal')
      : `${tr('coachAi.privacyRemote')} ${tr(st.secrets_in_keychain === true ? 'coachAi.keyInKeychain' : 'coachAi.keyInArchive')}`;
  const status = provider !== 'off' && !coachAiConfigured(st)
    ? `<p class="set-hint pad is-wrong">${escapeHtml(tr('coachAi.notReady'))}</p>`
    : provider === 'ollama' && isCloudModel(coachAiDefaultModel(norm))
      ? `<p class="set-hint pad is-wrong">${escapeHtml(tr('coachAi.cloudWarn', { model: coachAiDefaultModel(norm) }))}</p>`
      : '';
  // Next to the form it is about; the models and tests below it can be a screen long.
  const problem = msg && !msg.ok ? `<p class="set-msg is-warn" role="alert">${icons.warn(15)}<span>${escapeHtml(msg.text)}</span></p>` : '';
  let fields = '';
  if (provider === 'ollama') {
    const def = coachAiDefaultModel(norm);
    fields = `
    <form class="set-form" data-form="coachAi" autocomplete="off" novalidate>
      <input type="hidden" name="provider" value="ollama">
      <div class="set-row is-stack">
        <label class="set-label" for="caUrl">${escapeHtml(tr('coachAi.serverUrl'))}</label>
        <input id="caUrl" class="set-input" name="url" type="url" spellcheck="false" value="${escapeHtml(st.coach_ai_ollama_url ?? DEFAULT_OLLAMA_URL)}" placeholder="${DEFAULT_OLLAMA_URL}">
        <span class="set-hint">${withCode(tr('coachAi.serverHint', { command: '\0' }), [`ollama pull ${def}`])}</span>
      </div>
      <div class="set-actions"><button class="chip-btn" type="submit" data-primary>${escapeHtml(tr('coachAi.save'))}</button></div>
      ${problem}
    </form>
    ${modelsBlock(st, 'ollama', models, desktop)}`;
  } else if (provider === 'openai') {
    fields = `
    <form class="set-form" data-form="coachAi" autocomplete="off" novalidate>
      <input type="hidden" name="provider" value="openai">
      <div class="set-row is-stack">
        <label class="set-label" for="caUrl">${escapeHtml(tr('coachAi.baseUrl'))}</label>
        <input id="caUrl" class="set-input" name="url" type="url" spellcheck="false" value="${escapeHtml(st.coach_ai_base_url ?? '')}" placeholder="https://api.example.com/v1">
        <label class="set-label" for="caKey">${escapeHtml(tr(keySaved ? 'coachAi.keySaved' : 'coachAi.key'))}</label>
        <input id="caKey" class="set-input" name="api_key" type="password" spellcheck="false" autocomplete="new-password" value="" placeholder="${escapeHtml(tr(keySaved ? 'coachAi.keyReplace' : 'coachAi.keyOptional'))}">
        <span class="set-hint">${withCode(tr('coachAi.keyEnv', { first: '\0', second: '\0' }), ['OPENPLY_COACH_AI_API_KEY', 'OPENAI_API_KEY'])}</span>
        ${keySaved ? `<button class="chip-btn" type="button" data-action="clearCoachAiKey">${escapeHtml(tr('coachAi.clearKey'))}</button>` : ''}
      </div>
      <div class="set-actions"><button class="chip-btn" type="submit" data-primary>${escapeHtml(tr('coachAi.save'))}</button></div>
      ${problem}
    </form>
    ${modelsBlock(st, 'openai', models, desktop)}`;
  }
  const on = provider !== 'off';
  return `<section>
    <h3>Coach AI <span class="set-badge">${escapeHtml(tr('coachAi.optional'))}</span></h3>
    <p class="set-hint pad">${escapeHtml(tr('coachAi.intro'))}</p>
    ${desktop ? '' : `<p class="set-hint pad">${escapeHtml(tr('coachAi.desktopOnly'))}</p>`}
    ${row(tr('coachAi.provider'), seg(norm, 'coach_ai_provider', [
      { value: 'off', label: tr('coachAi.off'), title: tr('coachAi.offHint') },
      { value: 'ollama', label: tr('coachAi.local'), title: tr('coachAi.localHint') },
      { value: 'openai', label: tr('coachAi.openai'), title: tr('coachAi.openaiHint') },
    ], tr('coachAi.providerLabel')))}
    <p class="set-hint pad" data-coach-ai-privacy>${escapeHtml(privacy)}</p>
    ${st.coach_ai_key_mismatch ? `<p class="set-hint pad is-wrong">${escapeHtml(tr('coachAi.keyMismatch'))}</p>` : ''}
    ${status}
    ${provider === 'openai' ? '' : findBlock(st, setup, desktop)}
    ${fields}
    ${on && coachAiConfigured(st) ? reasoningBlock(st) : ''}
    ${on ? testBlock(st, setup, desktop) : ''}
    ${on && coachAiConfigured(st) ? toggle(st, 'coach_ai_rewrite_notes', tr('coachAi.rewrite'), tr('coachAi.rewriteHint')) : ''}
    ${on && coachAiConfigured(st) ? toggle(st, 'coach_ai_separate', tr('oneCoach.separate'), tr('oneCoach.separateHint')) : ''}
    ${on && coachAiConfigured(st) ? translationBlock(norm) : ''}
    ${msg && (msg.ok || !on) ? `<p class="set-hint pad ${msg.ok ? 'is-ok' : 'is-wrong'}" role="status">${escapeHtml(msg.text)}</p>` : ''}
  </section>`;
}
