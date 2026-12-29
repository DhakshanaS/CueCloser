import type { LlmProviderId } from './types';

export interface ProviderPresetMeta {
  id: LlmProviderId;
  name: string;
  defaultModel: string;
  requiresKey: boolean;
  defaultBaseUrl?: string;
  hint: string;
}

export const PROVIDER_PRESETS: readonly ProviderPresetMeta[] = [
  {
    id: 'gemini',
    name: 'Google Gemini',
    defaultModel: 'gemini-2.5-flash',
    requiresKey: true,
    hint: 'Fast multimodal default via Google AI Studio key.',
  },
  {
    id: 'groq',
    name: 'Groq',
    defaultModel: 'openai/gpt-oss-120b',
    requiresKey: true,
    hint: 'Sub-300ms token generation & fast Whisper fallback.',
  },
  {
    id: 'openrouter',
    name: 'OpenRouter',
    defaultModel: 'openrouter/auto',
    requiresKey: true,
    hint: 'Access free and frontier models behind one BYOK key.',
  },
  {
    id: 'openai',
    name: 'OpenAI',
    defaultModel: 'gpt-4.1-mini',
    requiresKey: true,
    hint: 'Vision & reasoning fallback via OpenAI key.',
  },
  {
    id: 'anthropic',
    name: 'Anthropic Claude',
    defaultModel: 'claude-haiku-5-5',
    requiresKey: true,
    hint: 'Fast, low-cost replies during a live call.',
  },
  {
    id: 'deepseek',
    name: 'DeepSeek',
    defaultModel: 'deepseek-flash',
    requiresKey: true,
    hint: 'DeepSeek API, with thinking turned off for fast replies.',
  },
  {
    id: 'claude_code',
    name: 'Claude Code',
    defaultModel: 'haiku',
    requiresKey: false,
    hint: 'Uses Claude Code on this PC with your own sign-in. Text only, slower than an API key.',
  },
  {
    id: 'custom',
    name: 'OpenAI-Compatible',
    defaultModel: 'llama-3.3-70b-instruct',
    requiresKey: false,
    defaultBaseUrl: 'http://127.0.0.1:1234/v1',
    hint: 'Meta, DeepSeek, LM Studio, or vLLM compatible endpoint.',
  },
];

export interface ShortcutMeta {
  keys: string;
  action: string;
}

export const GLOBAL_SHORTCUTS: readonly ShortcutMeta[] = [
  { keys: 'Ctrl+Shift+S', action: 'Ask AI about the full screen' },
  { keys: 'Ctrl+Shift+A', action: 'Ask AI about a screen area' },
  { keys: 'Ctrl+Shift+V', action: 'Hide / show OpenCluely' },
  { keys: 'Alt+A', action: 'Click through overlay toggle' },
  { keys: 'Alt+R', action: 'Start / stop voice listening' },
  { keys: 'Ctrl+Shift+C', action: 'Open Answer & Chat box' },
  { keys: 'Ctrl+,', action: 'Open / close Settings' },
  { keys: 'Ctrl+Alt+Q', action: 'Hide everything & clear session' },
  { keys: 'Esc', action: 'Cancel snip' },
];
