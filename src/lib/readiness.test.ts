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
      engine: 'tinyasr',
      label: 'TinyASR en-ru-uk (INT4)',
      languages: 'en, ru, uk',
      approxMb: 38,
      installed,
      available: true,
    },
    {
      id: 'moonshine:streaming-tiny',
      engine: 'moonshine_streaming',
      label: 'Moonshine Streaming tiny (English)',
      languages: 'en',
      approxMb: 0,
      installed: false,
      available: false,
    },
  ];
}

describe('feature readiness checks', () => {
  it('flags a missing TinyASR model and clears once installed', () => {
    const s = structuredClone(defaultSettings);
    expect(s.sttEngine).toBe('tinyasr');
    const missing = checkVoiceReadiness(s, {}, makeModels(false));
    expect(missing.ready).toBe(false);
    expect(missing.shortReason).toContain('not downloaded');
    expect(missing.message).toContain('TinyASR');

    const ready = checkVoiceReadiness(s, {}, makeModels(true));
    expect(ready.ready).toBe(true);
  });

  it('explains that Moonshine is not built in yet', () => {
    const s = structuredClone(defaultSettings);
    s.sttEngine = 'moonshine_streaming';
    const blocked = checkVoiceReadiness(s, {}, makeModels(true));
    expect(blocked.ready).toBe(false);
    expect(blocked.message).toContain('TinyASR');
  });

  it('flags missing cloud voice STT API keys', () => {
    const s = structuredClone(defaultSettings);
    s.sttEngine = 'groq_whisper';
    expect(checkVoiceReadiness(s, {}, []).ready).toBe(false);
    expect(checkVoiceReadiness(s, { groq: true }, []).ready).toBe(true);

    s.sttEngine = 'deepgram';
    expect(checkVoiceReadiness(s, {}, []).ready).toBe(false);
    expect(checkVoiceReadiness(s, { deepgram: true }, []).ready).toBe(true);

    s.sttEngine = 'azure_rest';
    expect(checkVoiceReadiness(s, {}, []).ready).toBe(false);
    expect(checkVoiceReadiness(s, { azure_speech: true }, []).ready).toBe(false);
    expect(checkVoiceReadiness(s, { azure_speech: true, azure_region: true }, []).ready).toBe(true);

    s.sttEngine = 'gemini_live';
    const missing = checkVoiceReadiness(s, {}, []);
    expect(missing.ready).toBe(false);
    expect(missing.message).toContain('Settings -> AI Models');
    expect(checkVoiceReadiness(s, { gemini: true }, []).ready).toBe(true);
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

    // Voice-only Deepgram STT key alone must not count as an LLM key.
    expect(checkAiReadiness(s, { deepgram: true }).ready).toBe(false);

    // Custom key with disabled Custom or placeholder baseUrl must not mark AI ready.
    expect(checkAiReadiness(s, { custom: true }).ready).toBe(false);
  });

  it('identifies errors that should offer Set in Settings action', () => {
    expect(errorNeedsSettingsAction('Voice model (small.q5_0) not downloaded.')).toBe(true);
    expect(errorNeedsSettingsAction('Groq API key not set')).toBe(true);
    expect(errorNeedsSettingsAction('Copied snippet instead')).toBe(false);
  });
});
