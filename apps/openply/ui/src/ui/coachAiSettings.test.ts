import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS, type ReviewSettings } from '../data/types';
import { addModelPatch, coachAiPatch, coachAiSection, defaultPatch, pinPatch } from './coachAiSettings';

const local: ReviewSettings = { ...DEFAULT_SETTINGS, coach_ai_provider: 'ollama' };
const remote: ReviewSettings = { ...DEFAULT_SETTINGS, coach_ai_provider: 'openai', coach_ai_base_url: 'https://api.test/v1', coach_ai_model: 'm', coach_ai_api_key: 'sk-secret-value' };

describe('Settings → Coach AI', () => {
  it('fills the local default URL and leaves a saved key alone when the field is empty', () => {
    const r = coachAiPatch({ provider: 'ollama', url: '', apiKey: '' });
    expect(r).toEqual({ ok: true, patch: { coach_ai_ollama_url: 'http://localhost:11434' } });
    const o = coachAiPatch({ provider: 'openai', url: 'https://api.test/v1', apiKey: '' });
    expect(o.ok && 'coach_ai_api_key' in o.patch).toBe(false);
  });

  it('validates URLs', () => {
    expect(coachAiPatch({ provider: 'ollama', url: 'ftp://host', apiKey: '' }).ok).toBe(false);
    expect(coachAiPatch({ provider: 'openai', url: 'https://u:p@api.test/v1', apiKey: '' })).toMatchObject({ ok: false, message: expect.stringContaining('API key') });
    expect(coachAiPatch({ provider: 'openai', url: '', apiKey: '' }).ok).toBe(false);
    expect(coachAiPatch({ provider: 'openai', url: 'https://api.test/v1', apiKey: ' sk-1 ' })).toMatchObject({ ok: true, patch: { coach_ai_base_url: 'https://api.test/v1', coach_ai_api_key: 'sk-1' } });
  });

  it('shows no settings while off, and only the chosen provider’s settings otherwise', () => {
    const off = coachAiSection(DEFAULT_SETTINGS, null, true);
    expect(off).toContain('No language model is ever contacted');
    expect(off).not.toContain('<form');
    expect(off).not.toContain('data-coach-models');

    const loc = coachAiSection(local, null, true);
    expect(loc).toContain('Local.');
    expect(loc).toContain('>Local<');
    expect(loc).not.toContain('Ollama<');
    expect(loc).toContain('Server URL');
    expect(loc).not.toContain('name="api_key"');
    expect(loc).toContain('qwen4:35b-a3b');

    const rem = coachAiSection(remote, null, true);
    expect(rem).toContain('Remote.');
    expect(rem).not.toContain('Server URL');
    expect(rem).toContain('Clear saved key');
    expect(rem).not.toContain('sk-secret-value');
    expect(rem).toContain('name="api_key" type="password"');
    expect(rem).toContain('OPENPLY_COACH_AI_API_KEY');
    expect(rem).toContain('OPENAI_API_KEY');
    expect(rem).toContain('stored in your local archive because no system keychain is available');
    expect(coachAiSection({ ...remote, secrets_in_keychain: true }, null, true)).toContain('stored in your system keychain');
  });

  it('lists discovered models with pin and default controls', () => {
    const html = coachAiSection({ ...remote, coach_ai_pinned: ['b'] }, null, true, { provider: 'openai', loading: false, error: null, models: ['a', 'b', '<x>'] });
    expect(html).toContain('Found 3 models');
    expect(html).toMatch(/value="m" checked disabled> Pin/);
    expect(html).toMatch(/value="b" checked> Pin/);
    expect(html).toMatch(/value="a"> Pin/);
    expect(html).toMatch(/data-action="defaultCoachModel" value="m" checked/);
    expect(html).not.toContain('<x>');
    // Another provider's discovery is not shown.
    expect(coachAiSection(local, null, true, { provider: 'openai', loading: false, error: null, models: ['a'] })).not.toContain('Found');
  });

  it('pins, unpins, sets the default and adds models per provider', () => {
    expect(pinPatch({ ...remote, coach_ai_pinned: ['a'] }, 'openai', 'b', true)).toEqual({ coach_ai_pinned: ['a', 'b'] });
    expect(pinPatch({ ...remote, coach_ai_pinned: ['a', 'b'] }, 'openai', 'a', false)).toEqual({ coach_ai_pinned: ['b'] });
    expect(pinPatch(local, 'ollama', 'llama3.1', true)).toEqual({ coach_ai_ollama_pinned: ['llama3.1'] });
    expect(defaultPatch('ollama', ' q ')).toEqual({ coach_ai_ollama_model: 'q' });
    expect(addModelPatch({ ...remote, coach_ai_model: null }, 'openai', 'n')).toEqual({ coach_ai_pinned: ['n'], coach_ai_model: 'n' });
    expect(addModelPatch(remote, 'openai', 'n')).toEqual({ coach_ai_pinned: ['n'] });
  });
});
