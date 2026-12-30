import { describe, expect, it } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import {
  checkAiReadiness,
  checkVoiceReadiness,
  errorNeedsSettingsAction,
} from './readiness';
import type { AsrModelSpec } from './types';

function makeModels(installed: boolean): AsrModelSpec[] {
  return [
    {
      id: 'tinyasr:en-ru-uk',
      label: 'TinyASR en-ru-uk (INT4)',
      languages: 'en, ru, uk',
      approxMb: 38,
      installed,
    },
  ];
}

describe('feature readiness checks', () => {
  it('flags a missing speech model and clears once installed', () => {
    const missing = checkVoiceReadiness(makeModels(false));
    expect(missing.ready).toBe(false);
    expect(missing.shortReason).toContain('not downloaded');
    expect(missing.message).toContain('TinyASR');

    expect(checkVoiceReadiness(makeModels(true)).ready).toBe(true);
    // The list is empty until the app has loaded it, which is no reason for a warning.
    expect(checkVoiceReadiness([]).ready).toBe(true);
  });

  it('requires API key for default Gemini unless a custom route is configured', () => {
    const s = structuredClone(defaultSettings);
    const missing = checkAiReadiness(s, {});
    expect(missing.ready).toBe(false);
    expect(missing.shortReason).toBe('Gemini API key not set');

    expect(checkAiReadiness(s, { gemini: true }).ready).toBe(true);

    const customSettings = structuredClone(defaultSettings);
    customSettings.routes = customSettings.routes.map((r) => ({
      ...r,
      enabled: r.provider === 'custom',
      baseUrl: r.provider === 'custom' ? 'https://api.deepseek.com' : r.baseUrl,
    }));
    expect(checkAiReadiness(customSettings, {}).ready).toBe(true);

    // Claude Code has its own sign-in, so it needs no key, but it must be active.
    const claudeCode = structuredClone(defaultSettings);
    claudeCode.routes = claudeCode.routes.map((r) => ({ ...r, enabled: r.provider === 'claude_code' }));
    expect(checkAiReadiness(claudeCode, {}).ready).toBe(true);

    // Setting ANY LLM key (e.g. Gemini) never blocks AI features even if another route was toggled active.
    const groqSelected = structuredClone(defaultSettings);
    groqSelected.routes = groqSelected.routes.map((r) => ({
      ...r,
      enabled: r.provider === 'groq',
    }));
    expect(checkAiReadiness(groqSelected, { gemini: true }).ready).toBe(true);

    // Custom key with disabled Custom or placeholder baseUrl must not mark AI ready.
    expect(checkAiReadiness(s, { custom: true }).ready).toBe(false);
  });

  it('identifies errors that should offer Set in Settings action', () => {
    expect(errorNeedsSettingsAction('Voice model (small.q5_0) not downloaded.')).toBe(true);
    expect(errorNeedsSettingsAction('Groq API key not set')).toBe(true);
    expect(errorNeedsSettingsAction('Copied snippet instead')).toBe(false);
  });
});
