import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS } from '../data/types';
import { coachAiPatch, coachAiSection, type CoachAiFormValues } from './coachAiSettings';

const base: CoachAiFormValues = { provider: 'ollama', ollamaUrl: '', ollamaModel: '', baseUrl: '', model: '', apiKey: '' };

describe('Settings → Coach AI', () => {
  it('fills Ollama defaults and leaves a saved key alone when the field is empty', () => {
    const r = coachAiPatch(base);
    expect(r.ok).toBe(true);
    if (!r.ok) return;
    expect(r.patch.coach_ai_ollama_url).toBe('http://localhost:11434');
    expect(r.patch.coach_ai_ollama_model).toBe('llama3.1');
    expect('coach_ai_api_key' in r.patch).toBe(false);
  });

  it('validates URLs and the OpenAI-compatible fields', () => {
    expect(coachAiPatch({ ...base, ollamaUrl: 'ftp://host' }).ok).toBe(false);
    expect(coachAiPatch({ ...base, provider: 'openai', baseUrl: 'https://u:p@api.test/v1', model: 'm' })).toMatchObject({ ok: false, message: expect.stringContaining('API key') });
    expect(coachAiPatch({ ...base, provider: 'openai', baseUrl: 'https://api.test/v1' }).ok).toBe(false);
    const r = coachAiPatch({ ...base, provider: 'openai', baseUrl: 'https://api.test/v1', model: 'm', apiKey: ' sk-1 ' });
    expect(r).toMatchObject({ ok: true, patch: { coach_ai_base_url: 'https://api.test/v1', coach_ai_model: 'm', coach_ai_api_key: 'sk-1' } });
  });

  it('is off by default with a privacy notice, and never renders the saved key', () => {
    const off = coachAiSection(DEFAULT_SETTINGS, null, true);
    expect(off).toContain('No language model is ever contacted');
    expect(off).not.toContain('type="submit"');

    const remote = coachAiSection({ ...DEFAULT_SETTINGS, coach_ai_provider: 'openai', coach_ai_base_url: 'https://api.test/v1', coach_ai_model: 'm', coach_ai_api_key: 'sk-secret-value' }, null, true);
    expect(remote).toContain('Remote.');
    expect(remote).toContain('never logged');
    expect(remote).toContain('Clear saved key');
    expect(remote).not.toContain('sk-secret-value');
    expect(remote).toContain('name="api_key" type="password"');
    expect(remote).toContain('OPENPLY_COACH_AI_API_KEY');
    expect(remote).toContain('OPENAI_API_KEY');

    expect(coachAiSection({ ...DEFAULT_SETTINGS, coach_ai_provider: 'ollama' }, null, true)).toContain('Local.');
  });
});
