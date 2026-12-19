import type { ReviewSettings } from '../data/types';
import { coachAiConfigured } from '../logic/coachChat';
import { escapeHtml } from './icons';
import { row, seg } from './settings';

export const DEFAULT_OLLAMA_URL = 'http://localhost:11434';
export const DEFAULT_OLLAMA_MODEL = 'llama3.1';

export interface CoachAiFormValues {
  provider: 'off' | 'ollama' | 'openai';
  ollamaUrl: string;
  ollamaModel: string;
  baseUrl: string;
  model: string;
  apiKey: string;
}

/** Validate the form; returns the settings patch to save or a message. The key is optional. */
export function coachAiPatch(values: CoachAiFormValues): { ok: true; patch: Partial<ReviewSettings> } | { ok: false; message: string } {
  const url = (raw: string, label: string): string | null | { error: string } => {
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
  };
  const ollamaUrl = url(values.ollamaUrl, 'The Ollama URL');
  if (ollamaUrl && typeof ollamaUrl === 'object') return { ok: false, message: ollamaUrl.error };
  const baseUrl = url(values.baseUrl, 'The base URL');
  if (baseUrl && typeof baseUrl === 'object') return { ok: false, message: baseUrl.error };
  if (values.provider === 'openai' && (!baseUrl || !values.model.trim())) {
    return { ok: false, message: 'An OpenAI-compatible endpoint needs a base URL and a model name.' };
  }
  const patch: Partial<ReviewSettings> = {
    coach_ai_ollama_url: (ollamaUrl as string | null) ?? DEFAULT_OLLAMA_URL,
    coach_ai_ollama_model: values.ollamaModel.trim() || DEFAULT_OLLAMA_MODEL,
    coach_ai_base_url: (baseUrl as string | null) ?? '',
    coach_ai_model: values.model.trim(),
  };
  // An empty key field leaves the saved key alone (Clear removes it explicitly).
  if (values.apiKey.trim()) patch.coach_ai_api_key = values.apiKey.trim();
  return { ok: true, patch };
}

/** Settings → Coach AI: off by default, with a plain privacy notice for each provider. */
export function coachAiSection(st: ReviewSettings, msg: { ok: boolean; text: string } | null, desktop: boolean): string {
  const provider = st.coach_ai_provider ?? 'off';
  const norm: ReviewSettings = { ...st, coach_ai_provider: provider };
  const keySaved = Boolean(st.coach_ai_api_key?.trim());
  const privacy = provider === 'off'
    ? 'Off. No language model is ever contacted. “Why not…?” in Review and every coach explanation keep working fully offline, from the local engine.'
    : provider === 'ollama'
      ? 'Local. Questions and the verified facts about the position (FEN, legal moves, engine lines, the grade, motifs and principles) are sent only to the Ollama server at the URL below. With the default localhost URL nothing leaves this computer.'
      : 'Remote. Your question and the verified facts about the position or your insights (FEN, legal moves, engine lines, grades, motifs, principles, established claims and game labels with opponent names) are sent to the endpoint below, under its own privacy policy. The API key is never shown again, never logged and sent only to that endpoint. A pasted key is stored in your local archive.';
  const status = provider !== 'off' && !coachAiConfigured(st)
    ? '<p class="set-hint pad is-wrong">Not ready yet: add a base URL and a model name, then Save.</p>'
    : '';
  return `<section>
    <h3>Coach AI <span class="set-badge">Optional</span></h3>
    <p class="set-hint pad">An opt-in chat (“Ask Coach”) in Review and Insights. It is strictly grounded: the model receives only facts OpenPly verified with the engine and its grading, every move it mentions is re-checked for legality, and engine-verified moves become clickable lines. It never replaces the deterministic coach.</p>
    ${desktop ? '' : '<p class="set-hint pad">Coach AI needs the desktop app; the browser preview cannot reach a model.</p>'}
    ${row('Provider', seg(norm, 'coach_ai_provider', [
      { value: 'off', label: 'Off', title: 'No language model (default)' },
      { value: 'ollama', label: 'Local Ollama', title: 'A model running on this computer' },
      { value: 'openai', label: 'OpenAI-compatible', title: 'Your own endpoint and API key' },
    ], 'Coach AI provider'))}
    <p class="set-hint pad" data-coach-ai-privacy>${escapeHtml(privacy)}</p>
    ${status}
    <form class="set-form" data-form="coachAi" autocomplete="off">
      <input type="hidden" name="provider" value="${provider}">
      <div class="set-row is-stack"${provider === 'ollama' ? '' : ' hidden'}>
        <label class="set-label" for="caOllamaUrl">Ollama URL</label>
        <input id="caOllamaUrl" class="set-input" name="ollama_url" type="url" spellcheck="false" value="${escapeHtml(st.coach_ai_ollama_url ?? DEFAULT_OLLAMA_URL)}" placeholder="${DEFAULT_OLLAMA_URL}">
        <label class="set-label" for="caOllamaModel">Model</label>
        <input id="caOllamaModel" class="set-input" name="ollama_model" type="text" spellcheck="false" value="${escapeHtml(st.coach_ai_ollama_model ?? DEFAULT_OLLAMA_MODEL)}" placeholder="${DEFAULT_OLLAMA_MODEL}">
        <span class="set-hint">Install Ollama, run <code>ollama pull ${escapeHtml(st.coach_ai_ollama_model?.trim() || DEFAULT_OLLAMA_MODEL)}</code>, and keep it running.</span>
      </div>
      <div class="set-row is-stack"${provider === 'openai' ? '' : ' hidden'}>
        <label class="set-label" for="caBaseUrl">Base URL</label>
        <input id="caBaseUrl" class="set-input" name="base_url" type="url" spellcheck="false" value="${escapeHtml(st.coach_ai_base_url ?? '')}" placeholder="https://api.example.com/v1">
        <label class="set-label" for="caModel">Model</label>
        <input id="caModel" class="set-input" name="model" type="text" spellcheck="false" value="${escapeHtml(st.coach_ai_model ?? '')}" placeholder="model name">
        <label class="set-label" for="caKey">API key${keySaved ? ' (saved)' : ''}</label>
        <input id="caKey" class="set-input" name="api_key" type="password" spellcheck="false" autocomplete="new-password" value="" placeholder="${keySaved ? 'Saved — type a new key to replace it' : 'Optional for local servers'}">
        <span class="set-hint">Leave empty to use <code>OPENPLY_COACH_AI_API_KEY</code> or <code>OPENAI_API_KEY</code>. A key saved here overrides the environment.</span>
        ${keySaved ? '<button class="chip-btn" type="button" data-action="clearCoachAiKey">Clear saved key</button>' : ''}
      </div>
      ${provider === 'off' ? '' : '<div class="set-actions"><button class="chip-btn" type="submit" data-primary>Save</button></div>'}
    </form>
    ${msg ? `<p class="set-hint pad ${msg.ok ? 'is-ok' : 'is-wrong'}" role="status">${escapeHtml(msg.text)}</p>` : ''}
  </section>`;
}
