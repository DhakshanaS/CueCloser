import type { AppSettings, AsrModelSpec, LlmProviderId } from './types';

export interface FeatureReadiness {
  ready: boolean;
  shortReason: string;
  message: string;
  needsSettings: boolean;
}

const PROVIDER_LABELS: Record<LlmProviderId, string> = {
  gemini: 'Gemini',
  groq: 'Groq',
  openrouter: 'OpenRouter',
  openai: 'OpenAI',
  anthropic: 'Anthropic',
  deepseek: 'DeepSeek',
  claude_code: 'Claude Code',
  custom: 'Custom',
};

const READY_STATUS: FeatureReadiness = {
  ready: true,
  shortReason: '',
  message: '',
  needsSettings: false,
};

/** Checks whether the speech model is downloaded. An empty list means it is not loaded yet. */
export function checkVoiceReadiness(asrModels: AsrModelSpec[]): FeatureReadiness {
  const missing = asrModels.find((m) => !m.installed);
  if (!missing) return READY_STATUS;
  return {
    ready: false,
    shortReason: 'Speech model not downloaded',
    message: `Speech model (${missing.label}) not downloaded. Open Settings -> Audio & Speech to download it.`,
    needsSettings: true,
  };
}

const AI_KEY_PROVIDERS: LlmProviderId[] = [
  'gemini',
  'groq',
  'openrouter',
  'openai',
  'anthropic',
  'deepseek',
];

/** Checks whether ANY AI provider key is configured or a custom endpoint is active. */
export function checkAiReadiness(
  settings: AppSettings,
  apiKeysConfigured: Record<string, boolean>
): FeatureReadiness {
  if (AI_KEY_PROVIDERS.some((p) => Boolean(apiKeysConfigured[p]))) {
    return READY_STATUS;
  }

  const enabled = settings.routes.filter((r) => r.enabled);
  const candidates = enabled.length > 0 ? enabled : settings.routes;
  if (candidates.length === 0) {
    return {
      ready: false,
      shortReason: 'No AI provider enabled',
      message: 'No AI provider enabled. Set one in Settings -> AI Models.',
      needsSettings: true,
    };
  }

  const hasLocalRoute = enabled.some((route) => {
    if (route.provider === 'claude_code') return true;
    if (route.provider === 'custom') {
      const base = route.baseUrl?.trim() ?? '';
      return base.length > 0 && base !== 'https://api.example.com/v1';
    }
    return false;
  });

  if (hasLocalRoute) return READY_STATUS;

  const primary = PROVIDER_LABELS[candidates[0].provider] ?? candidates[0].provider;
  return {
    ready: false,
    shortReason: `${primary} API key not set`,
    message: `AI API key not set (${primary}). Open Settings -> AI Models to add a key.`,
    needsSettings: true,
  };
}

/** Returns true when an error message refers to missing Settings credentials or models. */
export function errorNeedsSettingsAction(err: string): boolean {
  const lower = err.toLowerCase();
  return (
    lower.includes('settings') ||
    lower.includes('api key') ||
    lower.includes('not downloaded') ||
    lower.includes('not set') ||
    lower.includes('all ai routes failed') ||
    lower.includes('401') ||
    lower.includes('403')
  );
}
