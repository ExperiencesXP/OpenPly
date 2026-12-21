import type { ReviewSettings } from '../data/types';
import { coachAiConfigured, coachAiDefaultModel, coachAiPinned, DEFAULT_LOCAL_MODEL } from '../logic/coachChat';
import { escapeHtml } from './icons';
import { row, seg } from './settings';

export const DEFAULT_OLLAMA_URL = 'http://localhost:11434';
/** The local server's default model (re-exported under its historical name). */
export const DEFAULT_OLLAMA_MODEL = DEFAULT_LOCAL_MODEL;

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

function validUrl(raw: string, label: string): string | null | { error: string } {
  const v = raw.trim();
  if (!v) return null;
  try {
    const parsed = new URL(v);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return { error: `${label} must start with http:// or https://.` };
    if (parsed.username || parsed.password) return { error: 'Put the API key in its own field, not in the URL.' };
    return v;
  } catch {
    return { error: `${label} is not a valid URL.` };
  }
}

/** Validate the connection form; returns the settings patch to save or a message. The key is optional. */
export function coachAiPatch(values: CoachAiFormValues): { ok: true; patch: Partial<ReviewSettings> } | { ok: false; message: string } {
  if (values.provider === 'off') return { ok: true, patch: {} };
  const url = validUrl(values.url, values.provider === 'ollama' ? 'The server URL' : 'The base URL');
  if (url && typeof url === 'object') return { ok: false, message: url.error };
  if (values.provider === 'ollama') return { ok: true, patch: { coach_ai_ollama_url: url ?? DEFAULT_OLLAMA_URL } };
  if (!url) return { ok: false, message: 'An OpenAI-compatible endpoint needs a base URL.' };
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
        <label class="ca-model-opt" title="${isDefault ? 'The default is always offered' : 'Offer this model in every Ask Coach box'}"><input type="checkbox" data-action="pinCoachModel" value="${name}"${isPinned ? ' checked' : ''}${isDefault ? ' disabled' : ''}> Pin</label>
        <label class="ca-model-opt"><input type="radio" name="caDefault-${provider}" data-action="defaultCoachModel" value="${name}"${isDefault ? ' checked' : ''}> Default</label>
      </li>`;
    })
    .join('');
  const loading = models?.provider === provider && models.loading;
  const status = models?.provider === provider
    ? models.loading
      ? '<p class="set-hint" role="status">Looking for models…</p>'
      : models.error
        ? `<p class="set-hint is-wrong" role="status">${escapeHtml(models.error)}</p>`
        : `<p class="set-hint" role="status">${models.models.length ? `Found ${models.models.length} model${models.models.length === 1 ? '' : 's'}. Pin the ones each Ask Coach box should offer.` : 'The server lists no models.'}</p>`
    : '';
  return `<div class="set-row is-stack ca-models" data-coach-models>
    <div class="set-text"><span class="set-label">Models</span><span class="set-hint">Each Ask Coach box can switch between the default and the pinned models.</span></div>
    <div class="ca-models-actions">
      <button class="chip-btn" type="button" data-action="discoverCoachModels"${loading || !desktop ? ' disabled' : ''}>${loading ? 'Discovering…' : 'Discover models'}</button>
    </div>
    ${status}
    ${rows ? `<ul class="ca-model-list">${rows}</ul>` : '<p class="set-hint">No models yet. Discover them from the server, or add one by name.</p>'}
    <div class="ca-model-add">
      <label class="sr-only" for="caAddModel">Add a model by name</label>
      <input id="caAddModel" class="set-input" type="text" spellcheck="false" autocomplete="off" placeholder="Add a model by name">
      <button class="chip-btn" type="button" data-action="addCoachModel">Add</button>
    </div>
  </div>`;
}

/** Settings → Coach AI: off by default; only the chosen provider's settings are shown. */
export function coachAiSection(
  st: ReviewSettings,
  msg: { ok: boolean; text: string } | null,
  desktop: boolean,
  models: CoachModelsState | null = null,
): string {
  const provider = st.coach_ai_provider ?? 'off';
  const norm: ReviewSettings = { ...st, coach_ai_provider: provider };
  const keySaved = Boolean(st.coach_ai_api_key?.trim());
  const privacy = provider === 'off'
    ? 'Off. No language model is ever contacted.'
    : provider === 'ollama'
      ? 'Local. Questions and the verified facts about the position or game (FEN, board observations, opening book matches, legal moves, engine lines, grades, motifs and principles) are sent only to the server at the URL below. With the default localhost URL nothing leaves this computer.'
      : `Remote. Your question and the verified facts about the position, game or your insights (FEN, board observations, opening book matches, legal moves, engine lines, grades, motifs, principles, established claims and game labels with opponent names) are sent to the endpoint below, under its own privacy policy. The API key is never shown again, never logged and sent only to that endpoint. ${st.secrets_in_keychain ? 'A pasted key is stored in your system keychain.' : 'A pasted key is stored in your local archive because no system keychain is available.'}`;
  const status = provider !== 'off' && !coachAiConfigured(st)
    ? '<p class="set-hint pad is-wrong">Not ready yet: save a base URL, then discover models and choose a default.</p>'
    : '';
  let fields = '';
  if (provider === 'ollama') {
    const def = coachAiDefaultModel(norm);
    fields = `
    <form class="set-form" data-form="coachAi" autocomplete="off">
      <input type="hidden" name="provider" value="ollama">
      <div class="set-row is-stack">
        <label class="set-label" for="caUrl">Server URL</label>
        <input id="caUrl" class="set-input" name="url" type="url" spellcheck="false" value="${escapeHtml(st.coach_ai_ollama_url ?? DEFAULT_OLLAMA_URL)}" placeholder="${DEFAULT_OLLAMA_URL}">
        <span class="set-hint">Any Ollama-compatible local server. With Ollama: run <code>ollama pull ${escapeHtml(def)}</code> and keep it running.</span>
      </div>
      <div class="set-actions"><button class="chip-btn" type="submit" data-primary>Save</button></div>
    </form>
    ${modelsBlock(st, 'ollama', models, desktop)}`;
  } else if (provider === 'openai') {
    fields = `
    <form class="set-form" data-form="coachAi" autocomplete="off">
      <input type="hidden" name="provider" value="openai">
      <div class="set-row is-stack">
        <label class="set-label" for="caUrl">Base URL</label>
        <input id="caUrl" class="set-input" name="url" type="url" spellcheck="false" value="${escapeHtml(st.coach_ai_base_url ?? '')}" placeholder="https://api.example.com/v1">
        <label class="set-label" for="caKey">API key${keySaved ? ' (saved)' : ''}</label>
        <input id="caKey" class="set-input" name="api_key" type="password" spellcheck="false" autocomplete="new-password" value="" placeholder="${keySaved ? 'Saved — type a new key to replace it' : 'Optional for local servers'}">
        <span class="set-hint">Leave empty to use <code>OPENPLY_COACH_AI_API_KEY</code> or <code>OPENAI_API_KEY</code>. A key saved here overrides the environment.</span>
        ${keySaved ? '<button class="chip-btn" type="button" data-action="clearCoachAiKey">Clear saved key</button>' : ''}
      </div>
      <div class="set-actions"><button class="chip-btn" type="submit" data-primary>Save</button></div>
    </form>
    ${modelsBlock(st, 'openai', models, desktop)}`;
  }
  return `<section>
    <h3>Coach AI <span class="set-badge">Optional</span></h3>
    <p class="set-hint pad">An opt-in chat (“Ask Coach”) in Review, the Analysis board and Insights. The model uses chess theory to explain board positions, opening book moves and engine lines. Its interpretations can be wrong. OpenPly checks moves for legality and makes engine lines clickable. Insights answers use the selected report. It never replaces the deterministic coach.</p>
    ${desktop ? '' : '<p class="set-hint pad">Coach AI needs the desktop app; the browser preview cannot reach a model.</p>'}
    ${row('Provider', seg(norm, 'coach_ai_provider', [
      { value: 'off', label: 'Off', title: 'No language model (default)' },
      { value: 'ollama', label: 'Local', title: 'A model running on this computer' },
      { value: 'openai', label: 'OpenAI-compatible', title: 'Your own endpoint and API key' },
    ], 'Coach AI provider'))}
    <p class="set-hint pad" data-coach-ai-privacy>${escapeHtml(privacy)}</p>
    ${status}
    ${fields}
    ${msg ? `<p class="set-hint pad ${msg.ok ? 'is-ok' : 'is-wrong'}" role="status">${escapeHtml(msg.text)}</p>` : ''}
  </section>`;
}
