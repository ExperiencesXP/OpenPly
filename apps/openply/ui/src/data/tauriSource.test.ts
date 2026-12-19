import { describe, expect, it } from 'vitest';
import { SAVED_TOKEN, settingsForShell, settingsFromShell } from './tauriSource';
import { DEFAULT_SETTINGS, type ReviewSettings } from './types';

describe('saved tokens between the shell and the page', () => {
  it('turns presence flags into a placeholder the settings screens read as "set"', () => {
    const fromShell = settingsFromShell({
      ...DEFAULT_SETTINGS,
      update_github_token: null,
      lichess_explorer_token: null,
      has_update_github_token: true,
      has_lichess_explorer_token: false,
    });
    expect(fromShell.update_github_token).toBe(SAVED_TOKEN);
    expect(fromShell.update_github_token?.trim()).toBeTruthy();
    expect(fromShell.lichess_explorer_token).toBeNull();
    expect('has_update_github_token' in fromShell).toBe(false);
  });

  it('never sends the placeholder back, so the shell keeps the stored token', () => {
    const page: ReviewSettings = {
      ...DEFAULT_SETTINGS,
      update_github_token: SAVED_TOKEN,
      lichess_explorer_token: 'lip_new',
    };
    const wire = settingsForShell(page);
    expect(wire.update_github_token).toBeNull();
    expect(wire.lichess_explorer_token).toBe('lip_new');
  });

  it('passes an explicit clear through unchanged', () => {
    const wire = settingsForShell({ ...DEFAULT_SETTINGS, update_github_token: '' });
    expect(wire.update_github_token).toBe('');
  });
});

describe('the Coach AI key between the shell and the page', () => {
  it('shows a saved key only as the placeholder and never sends it back', () => {
    const fromShell = settingsFromShell({
      ...DEFAULT_SETTINGS,
      coach_ai_provider: 'openai',
      coach_ai_api_key: null,
      has_coach_ai_api_key: true,
    });
    expect(fromShell.coach_ai_api_key).toBe(SAVED_TOKEN);
    expect('has_coach_ai_api_key' in fromShell).toBe(false);
    expect(settingsForShell(fromShell).coach_ai_api_key).toBeNull();
    expect(settingsForShell({ ...fromShell, coach_ai_api_key: '' }).coach_ai_api_key).toBe('');
    expect(settingsForShell({ ...fromShell, coach_ai_api_key: 'sk-new' }).coach_ai_api_key).toBe('sk-new');
  });
});
