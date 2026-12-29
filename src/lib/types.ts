export type HudWindowLabel = 'pill' | 'answer' | 'snipper' | 'settings' | 'onboarding';

export type AudioSourceMode = 'mic' | 'loopback' | 'dual';

export type LlmProviderId =
  | 'gemini'
  | 'groq'
  | 'openrouter'
  | 'openai'
  | 'anthropic'
  | 'deepseek'
  | 'claude_code'
  | 'custom';

export type SttEngineMode =
  | 'tinyasr'
  | 'moonshine_streaming'
  | 'groq_whisper'
  | 'deepgram'
  | 'azure_rest'
  | 'gemini_live';

/** Engines that run on this PC and stream (Settings -> Audio & Speech dropdown). */
export const STREAMING_ENGINES: readonly SttEngineMode[] = ['tinyasr', 'moonshine_streaming'];

export interface StealthConfig {
  excludeFromCapture: boolean;
  nonActivating: boolean;
  opaqueMode: boolean;
  clickThrough: boolean;
  lockCursor: boolean;
  opacity: number;
}

export interface StealthStatus {
  captureExcluded: boolean;
  nonActivating: boolean;
  layeredStripped: boolean;
  summary: string;
}

export interface HudVisibilitySnapshot {
  hudVisible: boolean;
  answerOpen: boolean;
  settingsOpen: boolean;
  snipperOpen: boolean;
  onboardingOpen: boolean;
  focusUnlocked: boolean;
}

export interface PlatformInfo {
  os: string;
  stealth: StealthStatus;
}

export interface CodingLanguageMeta {
  id: string;
  label: string;
  shortLabel: string;
  shikiLang: string;
}

export interface SkillMeta {
  id: string;
  name: string;
  shortLabel: string;
  description: string;
  requiresCodeLanguage?: boolean;
}

export interface ProviderRoute {
  provider: LlmProviderId;
  model: string;
  baseUrl?: string;
  enabled: boolean;
}

/** Reply of one short test prompt sent through a route. */
export interface RouteTestReport {
  reply: string;
  elapsedMs: number;
}

export interface AnswerEntry {
  id: string;
  prompt: string;
  source: 'screen' | 'snip' | 'voice' | 'chat';
  skillId: string;
  provider?: string;
  model?: string;
  latencyMs?: number;
  ocrElapsedMs?: number;
  content: string;
  streaming: boolean;
  error?: string;
  createdAt: number;
}

export interface ChatSession {
  id: string;
  title: string;
  createdAt: number;
  updatedAt: number;
  entries: AnswerEntry[];
}

export interface ChatStorePayload {
  sessions: ChatSession[];
  activeSessionId: string;
}

export interface GitHubRepoStats {
  stars: number;
  downloads: number;
  forks: number;
  repoUrl: string;
}

export interface TranscriptLine {
  id: string;
  /** 'client' = speaker loopback, 'me' = microphone. */
  speaker: 'me' | 'client';
  text: string;
  timestamp: number;
  isFinal: boolean;
}

export interface StreamDelta {
  sessionId?: string;
  requestId: string;
  kind: 'start' | 'chunk' | 'done' | 'error';
  provider?: string;
  model?: string;
  text?: string;
  error?: string;
  latencyMs?: number;
}

export interface AsrModelSpec {
  id: string;
  engine: SttEngineMode;
  label: string;
  languages: string;
  approxMb: number;
  installed: boolean;
  /** False while the engine is not built into this version yet. */
  available: boolean;
}

/** Sent when a speaker finishes a turn; a client turn end fires a reply card. */
export interface TurnEndEvent {
  id: string;
  speaker: 'me' | 'client';
  text: string;
  /** Engine end-of-turn probability; 0 when the turn ended on silence alone. */
  confidence: number;
  timestamp: number;
}

export type CardKind = 'answer' | 'pricing' | 'objection' | 'next_q';

export interface ReplyCard {
  kind: CardKind;
  bullets: string[];
  sources: string[];
  /** Why bullets were replaced, such as a price that pricing.yaml does not hold. */
  blocked: string[];
}

export interface ReplyCardEvent {
  /** Grows with each card; an event with a lower number is out of date. */
  seq: number;
  status: 'loading' | 'ready' | 'empty' | 'error' | 'cancelled';
  clientText?: string | null;
  card?: ReplyCard | null;
  warning?: string | null;
  error?: string | null;
  provider?: string | null;
  model?: string | null;
  latencyMs?: number | null;
}

export interface KbStatus {
  dir: string;
  files: number;
  packages: number;
  warnings: string[];
  unfilled: string[];
}

export interface ModelDownloadProgress {
  modelId: string;
  downloadedBytes: number;
  totalBytes?: number;
  percent: number;
  done: boolean;
  status: 'downloading' | 'paused' | 'cancelled' | 'error' | 'done';
  error?: string | null;
}

export interface LogEntry {
  id: number;
  timestampMs: number;
  level: string;
  source: string;
  message: string;
}

export interface CandidateProfile {
  resumeSummary: string;
  targetRole: string;
  jobDescription: string;
}

export interface CaptureRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface AnswerInitPayload {
  sessionId?: string;
  requestId: string;
  prompt: string;
  source: 'screen' | 'snip' | 'voice' | 'chat';
  skillId: string;
  ocrElapsedMs?: number;
}

export interface TyperStatusPayload {
  state: 'idle' | 'countdown' | 'typing' | 'paused' | 'tap' | 'done' | 'cancelled';
  typedChars: number;
  totalChars: number;
  remainingSecs?: number | null;
}

export type AppUpdateStatus =
  | 'idle'
  | 'checking'
  | 'available'
  | 'up_to_date'
  | 'downloading'
  | 'installing'
  | 'error';

export interface AppUpdateState {
  currentVersion: string;
  status: AppUpdateStatus;
  availableVersion?: string | null;
  releaseNotes?: string | null;
  pubDate?: string | null;
  downloadedBytes: number;
  totalBytes?: number | null;
  percent: number;
  error?: string | null;
  canCancel: boolean;
}

export interface AppSettings {
  codingLanguage: string;
  activeSkill: string;
  audioSourceMode: AudioSourceMode;
  sttEngine: SttEngineMode;
  /** Live API model for the Gemini Live voice engine. */
  geminiLiveModel: string;
  asrLanguage: string;
  /** Pause after the client's last word before a turn ends (ms). */
  vadSilenceMs: number;
  /** Words the speech engine should favour (product names, SKUs, client names). */
  asrBiasTerms: string[];
  liveCaptions: boolean;
  /** Show a reply card each time the client finishes a turn. */
  autoReply: boolean;
  /** Knowledge base folder; empty means the sales-kb folder that comes with the app. */
  salesKbDir: string;
  ocrPreferTextFastPath: boolean;
  liveWatchEnabled: boolean;
  liveWatchIntervalMs: number;
  stealth: StealthConfig;
  windowGapPx: number;
  routes: ProviderRoute[];
  typerWpm: number;
  typerTrimIndent: boolean;
  typerDelaySecs: number;
  typerTapEnabled: boolean;
  onboardingCompleted: boolean;
}
