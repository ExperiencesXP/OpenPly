import { describe, expect, it, vi } from 'vitest';
import { setLanguage } from '../i18n';
import { DEFAULT_SETTINGS, type ReviewSettings } from '../data/types';
import { addModelPatch, CoachAiSetup, coachAiPatch, coachAiSection, defaultPatch, isCloudModel, pinPatch, useOllamaPatch } from './coachAiSettings';

const local: ReviewSettings = { ...DEFAULT_SETTINGS, coach_ai_provider: 'ollama' };
const remote: ReviewSettings = { ...DEFAULT_SETTINGS, coach_ai_provider: 'openai', coach_ai_base_url: 'https://api.test/v1', coach_ai_model: 'm', coach_ai_api_key: 'sk-secret-value' };

describe('Settings → Coach AI', () => {
  it('fills the local default URL and leaves a saved key alone when the field is empty', () => {
    const r = coachAiPatch({ provider: 'ollama', url: '', apiKey: '' });
    expect(r).toEqual({ ok: true, patch: { coach_ai_ollama_url: 'http://localhost:11434' } });
    const o = coachAiPatch({ provider: 'openai', url: 'https://api.test/v1', apiKey: '' });
    expect(o.ok && 'coach_ai_api_key' in o.patch).toBe(false);
  });

  it('offers opening translation only when set up, with the coach’s model unless another offered one is picked', () => {
    const key = 'data-key="coach_ai_translate_openings"';
    expect(coachAiSection(DEFAULT_SETTINGS, null, true)).not.toContain(key);
    expect(coachAiSection({ ...remote, coach_ai_model: '' }, null, true)).not.toContain(key);
    const off = coachAiSection(remote, null, true);
    expect(off).toContain(`aria-checked="false" aria-label="Offer to translate Wikibooks opening texts" data-action="toggleSetting" ${key}`);
    expect(off).toContain('which may be a remote one');
    expect(off).not.toContain('data-translate-model');
    const on: ReviewSettings = { ...remote, coach_ai_translate_openings: true, coach_ai_pinned: ['other'] };
    expect(coachAiSection(on, null, true)).toContain('<option value="" selected>m (coach’s model)</option><option value="other">other</option>');
    expect(coachAiSection({ ...on, coach_ai_translate_model: 'other' }, null, true)).toContain('<option value="other" selected>');
    expect(coachAiSection({ ...on, coach_ai_translate_model: 'gone' }, null, true)).toContain('<option value="" selected>');
  });

  it('offers reasoning levels once a model is set, starting from the model’s own', () => {
    expect(coachAiSection(DEFAULT_SETTINGS, null, true)).not.toContain('data-coach-reasoning');
    expect(coachAiSection(remote, null, true)).toContain('<option value="default" selected>Model default</option><option value="off">');
    expect(coachAiSection({ ...local, coach_ai_reasoning: 'high' }, null, true)).toContain('<option value="high" selected>High</option>');
  });

  it('takes a language to translate into, and asks for one in English', () => {
    const on: ReviewSettings = { ...remote, coach_ai_translate_openings: true };
    expect(coachAiSection(remote, null, true)).not.toContain('caTranslateInto');
    setLanguage('en');
    expect(coachAiSection(on, null, true)).toContain('enter a language to get the Translate button.</span>');
    const typed = coachAiSection({ ...on, coach_ai_translate_language: '"Français' }, null, true);
    expect(typed).toContain('value="&quot;Français"');
    expect(typed).toContain('Leave it empty to use the language of OpenPly.');
    setLanguage('de');
    expect(coachAiSection(on, null, true)).toContain('Leer lassen');
    setLanguage('auto');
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
    expect(coachAiSection({ ...remote, coach_ai_key_mismatch: true }, null, true)).toContain('saved for a different server');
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

  it('looks for Ollama only when asked, on this computer, and turns nothing on', async () => {
    const coachListModels = vi.fn(async () => ({ models: ['small:4b', 'big:cloud'] }) as never);
    const setup = new CoachAiSetup({ coachListModels }, () => {});
    const before = coachAiSection(DEFAULT_SETTINGS, null, true, null, setup.state);
    expect(before).toContain('data-action="findOllama"');
    expect(before).not.toContain('useOllamaModel');
    expect(coachListModels).not.toHaveBeenCalled();
    await setup.find();
    expect(coachListModels).toHaveBeenCalledWith({ provider: 'ollama', url: 'http://localhost:11434' });
    const found = coachAiSection(DEFAULT_SETTINGS, null, true, null, setup.state);
    expect(found).toContain('data-action="useOllamaModel" data-value="small:4b"');
    expect(found.match(/prompts leave this computer/g)).toHaveLength(1);
    expect(useOllamaPatch('small:4b')).toEqual({ coach_ai_provider: 'ollama', coach_ai_ollama_url: 'http://localhost:11434', coach_ai_ollama_model: 'small:4b' });
  });

  it('says what to do when Ollama is not there or has no model', async () => {
    const away = new CoachAiSetup({ coachListModels: async () => { throw new Error('refused'); } }, () => {});
    await away.find();
    expect(coachAiSection(DEFAULT_SETTINGS, null, true, null, away.state)).toContain('Ollama did not answer on this computer');
    const empty = new CoachAiSetup({ coachListModels: async () => ({ models: [] }) as never }, () => {});
    await empty.find();
    expect(coachAiSection(DEFAULT_SETTINGS, null, true, null, empty.state)).toContain('<code>ollama pull ');
  });

  it('reports a connection test for the provider it was run against', async () => {
    const setup = new CoachAiSetup({ coachTestConnection: async () => ({ model: 'small:4b', elapsed_ms: 1240, on_this_computer: true, reasoning_refused: true }) }, () => {});
    await setup.test('ollama', '', '');
    expect(coachAiSection(local, null, true, null, setup.state)).toContain('small:4b answered in 1.2 s. Prompts stay on this computer.');
    expect(coachAiSection(local, null, true, null, setup.state)).toContain('does not accept a reasoning level');
    expect(coachAiSection(remote, null, true, null, setup.state)).not.toContain('answered in');
    setup.forget();
    expect(coachAiSection(local, null, true, null, setup.state)).not.toContain('answered in');
  });

  it('offers rewritten notes only with a model set up, off by default', () => {
    expect(coachAiSection(DEFAULT_SETTINGS, null, true)).not.toContain('coach_ai_rewrite_notes');
    expect(coachAiSection(local, null, true)).toMatch(/aria-checked="false"[^>]*data-key="coach_ai_rewrite_notes"/);
    expect(['a:cloud', 'a:120b-cloud', 'cloud', 'a:4b'].map(isCloudModel)).toEqual([true, true, false, false]);
  });
});
