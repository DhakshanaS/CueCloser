<script lang="ts">
  import {
    AlertCircle,
    Camera,
    Crop,
    EyeOff,
    GripVertical,
    Info,
    MessageSquare,
    Mic,
    MicOff,
    MousePointerClick,
    Settings,
    Shield,
    UserRound,
    X,
  } from 'lucide-svelte';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { getOsLabels } from '../lib/platform';
  import { errorNeedsSettingsAction } from '../lib/readiness';
  import { clientName } from '../lib/clientName';
  import type { AppSettings, AppUpdateState, AudioSourceMode, StealthStatus } from '../lib/types';

  interface Props {
    platformOs?: string;
    settings: AppSettings;
    stealth: StealthStatus;
    listening: boolean;
    answerOpen: boolean;
    voiceBlockedReason?: string | null;
    aiBlockedReason?: string | null;
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    updateState?: AppUpdateState | null;
    onSnap: () => void;
    onSnip: () => void;
    onToggleMic: () => void;
    onCycleAudioMode: (mode: AudioSourceMode) => void;
    onToggleAnswer: () => void;
    /** Opens the answer window, where the client is picked. */
    onPickClient?: () => void;
    onToggleClickThrough: () => void;
    onOpenSettings: () => void;
    onOpenUpdateSettings?: () => void;
    onHideAll: () => void;
    onDismissFeedback?: () => void;
  }

  let {
    platformOs = 'windows',
    settings,
    stealth,
    listening,
    answerOpen,
    voiceBlockedReason = null,
    aiBlockedReason = null,
    fileDragActive = false,
    dropFeedback = null,
    updateState = null,
    onSnap,
    onSnip,
    onToggleMic,
    onCycleAudioMode,
    onToggleAnswer,
    onPickClient = () => {},
    onToggleClickThrough,
    onOpenSettings,
    onOpenUpdateSettings = onOpenSettings,
    onHideAll,
    onDismissFeedback = () => {},
  }: Props = $props();

  const osLabels = $derived(getOsLabels(platformOs));
  const hasUpdateNotice = $derived(
    updateState?.status === 'available' ||
      updateState?.status === 'downloading' ||
      updateState?.status === 'installing'
  );
  const updateTooltip = $derived(
    updateState?.status === 'downloading'
      ? `Downloading update v${updateState.availableVersion ?? ''} (${updateState.percent}%). Click to open Settings`
      : updateState?.status === 'installing'
        ? `Installing update v${updateState.availableVersion ?? ''}...`
        : `New version v${updateState?.availableVersion ?? ''} available. Check Settings`
  );
  const surfaceStyle = $derived(
    settings.stealth.opaqueMode
      ? ''
      : `background: rgba(11, 13, 18, ${Math.max(0.35, Math.min(0.98, settings.stealth.opacity)).toFixed(2)});`
  );

  function nextAudioMode() {
    const order: AudioSourceMode[] = ['dual', 'loopback', 'mic'];
    const idx = order.indexOf(settings.audioSourceMode);
    onCycleAudioMode(order[(idx + 1) % order.length]);
  }
</script>

<div class="w-full h-full flex flex-col items-stretch p-1">
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onmousedown={handleDragRegionMouseDown}
    class="hud-surface h-[40px] w-full rounded-xl px-2 flex items-center justify-between gap-1 text-slate-200 select-none cursor-grab active:cursor-grabbing transition-shadow {settings.stealth.opaqueMode ? 'opaque-mode' : ''} {fileDragActive ? 'ring-1 ring-emerald-400/70' : ''}"
    style={surfaceStyle}
  >
    <!-- Drag Grip + Stealth LED -->
    <div
      class="flex items-center gap-1.5 pl-1 pr-1.5 py-1 cursor-grab active:cursor-grabbing shrink-0"
      title={dropFeedback ?? stealth.summary}
    >
      <GripVertical class="w-3.5 h-3.5 text-slate-500 pointer-events-none" />
      <span
        class="h-2 w-2 rounded-full pointer-events-none transition-colors {settings.stealth.clickThrough
          ? 'bg-amber-400 shadow-[0_0_8px_rgba(251,191,36,0.75)]'
          : stealth.captureExcluded
            ? 'bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.75)]'
            : 'bg-rose-400 shadow-[0_0_8px_rgba(251,113,133,0.75)]'}"
      ></span>
    </div>

    <!-- Capture Actions -->
    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        aria-disabled={Boolean(aiBlockedReason)}
        onclick={onSnap}
        class="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors {aiBlockedReason
          ? 'opacity-50 text-rose-300/90 hover:bg-rose-500/15 cursor-not-allowed'
          : 'hover:bg-white/10 text-slate-100 cursor-pointer'}"
        title={aiBlockedReason ?? `Ask AI about the screen (${osLabels.snapKey})`}
      >
        <Camera class="w-3.5 h-3.5 {aiBlockedReason ? 'text-rose-400' : 'text-emerald-300'}" />
        <span>Snap</span>
      </button>

      <button
        type="button"
        aria-disabled={Boolean(aiBlockedReason)}
        onclick={onSnip}
        class="inline-flex items-center justify-center rounded-lg p-1.5 transition-colors {aiBlockedReason
          ? 'opacity-50 text-rose-300/90 hover:bg-rose-500/15 cursor-not-allowed'
          : 'hover:bg-white/10 text-slate-300 hover:text-white cursor-pointer'}"
        title={aiBlockedReason ?? `Select region snip (${osLabels.snipKey})`}
      >
        <Crop class="w-3.5 h-3.5" />
      </button>
    </div>

    <div class="h-4 w-px bg-white/10 shrink-0"></div>

    <!-- Audio Control + Source Pill -->
    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        aria-disabled={Boolean(!listening && voiceBlockedReason)}
        onclick={onToggleMic}
        class="relative inline-flex items-center gap-1.5 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors {listening
          ? 'bg-cyan-500/20 text-cyan-200 border border-cyan-400/30 cursor-pointer'
          : voiceBlockedReason
            ? 'opacity-55 bg-rose-500/10 text-rose-300 border border-rose-400/25 hover:bg-rose-500/20 cursor-not-allowed'
            : 'hover:bg-white/10 text-slate-300 cursor-pointer'}"
        title={!listening && voiceBlockedReason
          ? voiceBlockedReason
          : `Toggle real-time speech listening (${osLabels.micKey})`}
      >
        {#if listening}
          <Mic class="w-3.5 h-3.5 text-cyan-300 led-pulse" />
          <span class="text-[10px] font-mono">LIVE</span>
        {:else if voiceBlockedReason}
          <MicOff class="w-3.5 h-3.5 text-rose-300" />
          <span class="h-1.5 w-1.5 rounded-full bg-rose-400"></span>
        {:else}
          <MicOff class="w-3.5 h-3.5 text-slate-400" />
        {/if}
      </button>

      <button
        type="button"
        onclick={nextAudioMode}
        class="rounded px-1.5 py-0.5 text-[10px] font-mono uppercase tracking-wider text-slate-400 hover:text-slate-100 hover:bg-white/10 transition-colors cursor-pointer"
        title="Audio channel mode: Dual / Loopback / Mic"
      >
        {settings.audioSourceMode === 'dual'
          ? 'DUAL'
          : settings.audioSourceMode === 'loopback'
            ? 'SYS'
            : 'MIC'}
      </button>

      <button
        type="button"
        onclick={onPickClient}
        class="inline-flex items-center gap-1 rounded-lg px-1.5 py-1 text-[11px] transition-colors cursor-pointer hover:bg-white/10 {settings.clientFile
          ? 'text-emerald-200'
          : 'text-slate-400'}"
        title={settings.clientFile
          ? `Client of the call: ${clientName(settings.clientFile)}. Click to change it in the answer window`
          : 'No client picked. Click to pick one in the answer window'}
      >
        <UserRound class="w-3.5 h-3.5 shrink-0" />
        <span class="truncate max-w-[96px]">
          {settings.clientFile ? clientName(settings.clientFile) : 'No client'}
        </span>
      </button>
    </div>

    <div class="h-4 w-px bg-white/10 shrink-0"></div>

    <!-- Right Controls -->
    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        onclick={onToggleAnswer}
        class="rounded-lg p-1.5 transition-colors cursor-pointer {answerOpen
          ? 'bg-white/15 text-white'
          : 'text-slate-300 hover:bg-white/10 hover:text-white'}"
        title={`Open Answer & Chat window (${osLabels.chatKey})`}
      >
        <MessageSquare class="w-3.5 h-3.5" />
      </button>

      {#if hasUpdateNotice}
        <button
          type="button"
          onclick={onOpenUpdateSettings}
          class="relative rounded-lg p-1.5 bg-emerald-500/15 text-emerald-300 hover:bg-emerald-500/25 border border-emerald-400/30 transition-colors cursor-pointer"
          title={updateTooltip}
        >
          <Info class="w-3.5 h-3.5" />
          <span class="absolute top-0.5 right-0.5 h-1.5 w-1.5 rounded-full bg-emerald-400 led-pulse"></span>
        </button>
      {/if}

      <button
        type="button"
        onclick={onOpenSettings}
        class="rounded-lg p-1.5 text-slate-300 hover:bg-white/10 hover:text-white transition-colors cursor-pointer"
        title={`Settings & API Keys (${osLabels.settingsKey})`}
      >
        {#if stealth.captureExcluded}
          <Settings class="w-3.5 h-3.5" />
        {:else}
          <Shield class="w-3.5 h-3.5 text-rose-400" />
        {/if}
      </button>

      <div class="h-3.5 w-px bg-white/10 mx-0.5 shrink-0"></div>

      <button
        type="button"
        onclick={onToggleClickThrough}
        class="rounded-lg p-1.5 transition-colors cursor-pointer {settings.stealth.clickThrough
          ? 'bg-amber-500/20 text-amber-300'
          : 'text-slate-300 hover:bg-white/10 hover:text-white'}"
        title={`Click through overlay: clicks pass through Toolbar & Answer Box (${osLabels.clickThroughKey})`}
      >
        <MousePointerClick class="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        onclick={onHideAll}
        class="rounded-lg p-1.5 text-slate-400 hover:bg-white/10 hover:text-slate-100 transition-colors cursor-pointer"
        title={`Hide OpenCluely (${osLabels.hideKey} · Panic clear ${osLabels.panicKey})`}
      >
        <EyeOff class="w-3.5 h-3.5" />
      </button>
    </div>
  </div>
  {#if dropFeedback}
    <div
      role="alert"
      class="mx-auto mt-1 max-w-[548px] flex items-center gap-1.5 rounded-lg border border-rose-400/35 bg-[#0b0d12]/95 px-2.5 py-1 text-[10px] text-rose-200 shadow-lg"
    >
      <AlertCircle class="w-3 h-3 text-rose-300 shrink-0" />
      <span class="truncate" title={dropFeedback}>{dropFeedback}</span>
      {#if errorNeedsSettingsAction(dropFeedback)}
        <button
          type="button"
          onclick={() => {
            onDismissFeedback();
            onOpenSettings();
          }}
          class="shrink-0 rounded bg-white/15 hover:bg-white/25 px-1.5 py-0.5 text-[9px] font-medium text-white cursor-pointer"
        >
          Set in Settings
        </button>
      {/if}
      <button
        type="button"
        onclick={onDismissFeedback}
        class="shrink-0 rounded p-0.5 text-slate-400 hover:bg-white/10 hover:text-white cursor-pointer"
        title="Dismiss error"
      >
        <X class="w-3 h-3" />
      </button>
    </div>
  {/if}
</div>
