// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import AnswerDeck from '../windows/AnswerDeck.svelte';
import CommandPill from '../windows/CommandPill.svelte';
import Onboarding from '../windows/Onboarding.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';

describe('CommandPill', () => {
  it('offers no answer modes or coding languages', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const instance = mount(CommandPill, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        listening: false,
        answerOpen: false,
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings: vi.fn(),
        onHideAll: vi.fn(),
      },
    });
    flushSync();

    // The answer modes and coding languages of the interview app are gone.
    for (const word of ['DSA', 'C++', 'System Design']) {
      expect(target.textContent).not.toContain(word);
    }
    expect(target.querySelector('[aria-haspopup="listbox"]')).toBeNull();
    expect(target.textContent).toContain('Snap');

    unmount(instance);
    target.remove();
  });

});

describe('SettingsDrawer tabs & API key UI', () => {
  it('switches across all settings tabs and saves API keys', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onSaveKey = vi.fn();
    const instance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        asrModels: [],
        downloadProgress: null,
        onSave: vi.fn(),
        onSaveKey,
        onDownloadAsr: vi.fn(),
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const findTab = (label: string) =>
      Array.from(target.querySelectorAll('button')).find((b) =>
        b.textContent?.includes(label)
      ) as HTMLButtonElement;

    findTab('Audio & Speech').click();
    flushSync();
    expect(target.textContent).toContain('Voice Recognition Engine');

    findTab('Screen').click();
    flushSync();
    expect(target.textContent).toContain('Fast Local Screen Reader');
    for (const gone of ['Resume', 'Coding Language', 'Auto-Type', 'Tap-to-Type']) {
      expect(target.textContent).not.toContain(gone);
    }

    findTab('Stealth & Keys').click();
    flushSync();
    expect(target.textContent).toContain('Global Shortcuts');

    findTab('AI Models').click();
    flushSync();
    expect(target.textContent).toContain('Google Gemini');
    expect(target.textContent).toContain('OpenAI');
    expect(target.textContent).toContain('Anthropic Claude');

    const geminiInput = target.querySelector('input[type="password"]') as HTMLInputElement;
    geminiInput.value = 'test-gemini-key';
    geminiInput.dispatchEvent(new Event('input', { bubbles: true }));
    const saveBtn = Array.from(target.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Save'
    ) as HTMLButtonElement;
    saveBtn.click();
    flushSync();
    expect(onSaveKey).toHaveBeenCalledWith('gemini', 'test-gemini-key');

    unmount(instance);
    target.remove();
  });
});

describe('Onboarding Step 2 API key setup', () => {
  it('allows selecting provider and saving API key directly in onboarding', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onSaveKey = vi.fn();
    const onOpenUrl = vi.fn();
    const instance = mount(Onboarding, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        githubStats: {
          stars: 1229,
          downloads: 10626,
          forks: 289,
          repoUrl: 'https://github.com/TechyCSR/OpenCluely',
        },
        onSaveKey,
        onOpenUrl,
        onFinish: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('@OpenCluely V2');
    expect(target.querySelector('.opaque-mode')).not.toBeNull();
    expect(target.textContent).toContain('Initializing Invisible Copilot');
    expect(target.textContent).toContain('1,229 stars');
    expect(target.textContent).toContain('10,626 downloads');
    const skipBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Skip')
    ) as HTMLButtonElement;
    skipBtn.click();
    flushSync();
    expect(target.textContent).toContain('Invisible on Screen Share');
    expect(target.textContent).toContain('Invisible Audio Input');
    expect(target.textContent).toContain('Stealth Screen & Focus');
    expect(target.textContent).toContain('Live Reply Cards');

    const repoBadge = target.querySelector('button[title="Open TechyCSR/OpenCluely on GitHub"]') as HTMLButtonElement;
    expect(repoBadge.textContent).toContain('1,229');
    expect(repoBadge.textContent).toContain('10,626');
    repoBadge.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://github.com/TechyCSR/OpenCluely');

    const continueBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Continue')
    ) as HTMLButtonElement;
    continueBtn.click();
    flushSync();

    expect(target.textContent).toContain('gemini API Key');
    const keyInput = target.querySelector('input[type="password"]') as HTMLInputElement;
    keyInput.value = 'AIza-demo-test-key';
    keyInput.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    const saveKeyBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Save Key')
    ) as HTMLButtonElement;
    saveKeyBtn.click();
    flushSync();

    expect(onSaveKey).toHaveBeenCalledWith('gemini', 'AIza-demo-test-key');

    unmount(instance);
    target.remove();
  });
});

describe('Pill settings click', () => {
  it('triggers Settings and Snip buttons', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onOpenSettings = vi.fn();
    const onSnip = vi.fn();
    const instance = mount(CommandPill, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        listening: false,
        answerOpen: false,
        onSnap: vi.fn(),
        onSnip,
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings,
        onHideAll: vi.fn(),
      },
    });
    flushSync();

    const settingsBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.title.includes('Settings & API Keys')
    ) as HTMLButtonElement;
    settingsBtn.click();
    flushSync();
    expect(onOpenSettings).toHaveBeenCalledTimes(1);

    const snipBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.title.includes('Select region snip')
    ) as HTMLButtonElement;
    snipBtn.click();
    flushSync();
    expect(onSnip).toHaveBeenCalledTimes(1);

    unmount(instance);
    target.remove();
  });
});

describe('Single-session AnswerDeck, Voice Input, Guide & Logs, and speech model controls', () => {
  it('renders single-session multi-source turns, loading state, voice button, New Session, and @TechyCSR link', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onToggleMic = vi.fn();
    const onClearHistory = vi.fn();
    const onOpenUrl = vi.fn();
    const onCopyText = vi.fn();
    const onSelectSession = vi.fn();
    const onCreateSession = vi.fn();
    const onDeleteSession = vi.fn();
    const sessionEntries = [
      {
        id: 't1',
        prompt: 'Screen problem',
        source: 'screen' as const,
        content: 'Use two pointers.\n\n```python\ndef two_sum(nums, target):\n    return [0, 1]\n```',
        streaming: false,
        createdAt: Date.now() - 1000,
      },
      {
        id: 't2',
        prompt: 'Capturing selected region and analyzing...',
        source: 'snip' as const,
        content: '',
        streaming: true,
        createdAt: Date.now(),
      },
    ];
    const instance = mount(AnswerDeck, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        sessions: [
          { id: 'c1', title: 'Chat 1', createdAt: 1, updatedAt: 1, entries: [] },
          { id: 'c2', title: 'Chat 2', createdAt: 2, updatedAt: 2, entries: sessionEntries },
        ],
        activeSessionId: 'c2',
        entries: sessionEntries,
        activeIndex: 1,
        liveTranscript: null,
        listening: false,
        onSelectSession,
        onCreateSession,
        onDeleteSession,
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onToggleMic,
        onOpenUrl,
        onCopyText,
        onClearHistory,
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('Use two pointers.');
    expect(target.textContent).toContain('Snip');
    expect(target.textContent).toContain('Analyzing context & generating answer...');
    expect(target.querySelector('.prose-hud')?.textContent).toContain('def two_sum');
    expect(target.querySelector('aside')).toBeNull();
    expect(target.textContent).toContain('2/2 · Chat 2');
    expect(target.textContent).toContain('@TechyCSR');
    expect(target.textContent).toContain('@OpenCluely');

    const prevChatBtn = target.querySelector('button[title="Previous saved chat"]') as HTMLButtonElement;
    prevChatBtn.click();
    expect(onSelectSession).toHaveBeenCalledWith('c1');

    const micBtn = target.querySelector('button[title*="Voice input"]') as HTMLButtonElement;
    micBtn.click();
    expect(onToggleMic).toHaveBeenCalledTimes(1);

    const copyBtn = target.querySelector('button[data-action="copy-code"]') as HTMLButtonElement;
    copyBtn.click();
    expect(onCopyText).toHaveBeenCalledWith('def two_sum(nums, target):\n    return [0, 1]');

    const newChatBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('New Chat')
    ) as HTMLButtonElement;
    newChatBtn.click();
    expect(onCreateSession).toHaveBeenCalledTimes(1);

    const deleteChatBtn = target.querySelector('button[title="Delete active chat"]') as HTMLButtonElement;
    deleteChatBtn.click();
    expect(onDeleteSession).toHaveBeenCalledWith('c2');

    const authorBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('@TechyCSR')
    ) as HTMLButtonElement;
    authorBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://techycsr.dev');

    const xBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('@OpenCluely')
    ) as HTMLButtonElement;
    xBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://x.com/OpenCluely');

    unmount(instance);
    target.remove();
  });

  it('opens Guide & Logs tab and exposes Pause/Cancel on speech model download', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onPauseDownload = vi.fn();
    const onCancelDownload = vi.fn();
    const onRefreshLogs = vi.fn();
    const onOpenUrl = vi.fn();
    const onResetDefaults = vi.fn();
    const onRestartOnboarding = vi.fn();
    const instance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        asrModels: [],
        downloadProgress: {
          modelId: 'small.q5_0',
          downloadedBytes: 5_242_880,
          totalBytes: 10_485_760,
          percent: 50,
          done: false,
          status: 'downloading',
          error: null,
        },
        githubStats: {
          stars: 1229,
          downloads: 10626,
          forks: 289,
          repoUrl: 'https://github.com/TechyCSR/OpenCluely',
        },
        logs: [
          { id: 1, timestampMs: 1700000000000, level: 'ERROR', source: 'ai::router', message: 'test err' },
        ],
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadAsr: vi.fn(),
        onPauseDownload,
        onResumeDownload: vi.fn(),
        onCancelDownload,
        onRefreshLogs,
        onClearLogs: vi.fn(),
        onCopyText: vi.fn(),
        onOpenUrl,
        onResetDefaults,
        onRestartOnboarding,
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    expect(target.querySelector('button[title="Start from the Onboarding setup screen"]')).toBeNull();
    const starsBtn = target.querySelector('button[title="Star TechyCSR/OpenCluely on GitHub"]') as HTMLButtonElement;
    expect(starsBtn.textContent).toContain('1,229');
    starsBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://github.com/TechyCSR/OpenCluely');

    const resetBtn = target.querySelector('button[title="Reset all settings to default values"]') as HTMLButtonElement;
    resetBtn.click();
    flushSync();
    expect(onResetDefaults).toHaveBeenCalledTimes(1);
    expect(target.textContent).toContain('All settings restored to factory defaults');

    const voiceTab = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Audio & Speech')
    ) as HTMLButtonElement;
    voiceTab.click();
    flushSync();

    const infoBtn = target.querySelector('button[title="What does this do?"]') as HTMLButtonElement;
    expect(infoBtn).not.toBeNull();
    infoBtn.click();
    flushSync();
    expect(target.textContent).toContain('turn speech into text on your PC as people speak, with no API cost');

    const pauseBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Pause')
    ) as HTMLButtonElement;
    const cancelBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Cancel')
    ) as HTMLButtonElement;
    pauseBtn.click();
    cancelBtn.click();
    expect(onPauseDownload).toHaveBeenCalledTimes(1);
    expect(onCancelDownload).toHaveBeenCalledTimes(1);

    const logsTab = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Guide & Logs')
    ) as HTMLButtonElement;
    logsTab.click();
    flushSync();
    expect(onRefreshLogs).toHaveBeenCalledTimes(1);
    expect(target.textContent).toContain('Quick Start (0 to 10 Workflow)');
    expect(target.textContent).toContain('test err');
    expect(target.textContent).toContain('@TechyCSR');
    expect(target.textContent).toContain('@OpenCluely');

    const onboardingBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Start from Onboarding')
    ) as HTMLButtonElement;
    onboardingBtn.click();
    expect(onRestartOnboarding).toHaveBeenCalledTimes(1);

    const aboutTab = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.trim() === 'About'
    ) as HTMLButtonElement;
    aboutTab.click();
    flushSync();
    expect(target.textContent).toContain('@OpenCluely V2');
    expect(target.textContent).toContain('Author & Maintainer');
    expect(target.textContent).toContain('Website · techycsr.dev');
    const websiteBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Website · techycsr.dev')
    ) as HTMLButtonElement;
    websiteBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://techycsr.dev');

    const xBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('@OpenCluely')
    ) as HTMLButtonElement;
    xBtn.click();
    expect(onOpenUrl).toHaveBeenCalledWith('https://x.com/OpenCluely');

    unmount(instance);
    target.remove();
  });

  it('closes an open menu on Escape without closing Settings', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onClose = vi.fn();
    const settingsInstance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        asrModels: [],
        downloadProgress: null,
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadAsr: vi.fn(),
        onClose,
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const voiceTab = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Audio & Speech')
    ) as HTMLButtonElement;
    voiceTab.click();
    flushSync();

    const engineBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('TinyASR (on this PC)')
    ) as HTMLButtonElement;
    engineBtn.click();
    flushSync();
    expect(target.querySelector('[role="listbox"]')).not.toBeNull();

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    flushSync();
    expect(target.querySelector('[role="listbox"]')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();

    unmount(settingsInstance);
    target.remove();
  });

  it('marks blocked mic/snap/snip controls aria-disabled and renders Set in Settings alert banner', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onToggleMic = vi.fn();
    const onOpenSettings = vi.fn();
    const onDismissFeedback = vi.fn();
    const instance = mount(CommandPill, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        listening: false,
        answerOpen: false,
        voiceBlockedReason: 'Voice model (small.q5_0) not downloaded. Open Settings -> Audio & Speech.',
        aiBlockedReason: 'AI API key not set (Gemini). Open Settings -> AI Models.',
        dropFeedback: 'Voice model (small.q5_0) not downloaded. Open Settings -> Audio & Speech.',
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic,
        onCycleAudioMode: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings,
        onHideAll: vi.fn(),
        onDismissFeedback,
      },
    });
    flushSync();

    const snapBtn = target.querySelector('button[title*="AI API key not set"]') as HTMLButtonElement;
    const micBtn = target.querySelector('button[title*="Voice model (small.q5_0) not downloaded"]') as HTMLButtonElement;
    expect(snapBtn.getAttribute('aria-disabled')).toBe('true');
    expect(micBtn.getAttribute('aria-disabled')).toBe('true');

    micBtn.click();
    expect(onToggleMic).toHaveBeenCalledTimes(1);

    const alert = target.querySelector('[role="alert"]') as HTMLElement;
    expect(alert.textContent).toContain('Voice model (small.q5_0) not downloaded');

    const settingsBtn = Array.from(alert.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Set in Settings')
    ) as HTMLButtonElement;
    settingsBtn.click();
    expect(onDismissFeedback).toHaveBeenCalledTimes(1);
    expect(onOpenSettings).toHaveBeenCalledTimes(1);

    unmount(instance);
    target.remove();
  });

  it('surfaces update indicator in CommandPill, Settings header, and About section', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);

    const onOpenUpdateSettings = vi.fn();
    const pill = mount(CommandPill, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        listening: false,
        answerOpen: false,
        updateState: {
          currentVersion: '2.0.3',
          status: 'available',
          availableVersion: '2.0.4',
          releaseNotes: 'Auto-updater improvements',
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          canCancel: false,
        },
        onSnap: vi.fn(),
        onSnip: vi.fn(),
        onToggleMic: vi.fn(),
        onCycleAudioMode: vi.fn(),
        onToggleAnswer: vi.fn(),
        onToggleClickThrough: vi.fn(),
        onOpenSettings: vi.fn(),
        onOpenUpdateSettings,
        onHideAll: vi.fn(),
      },
    });
    flushSync();

    const pillUpdateBtn = target.querySelector(
      'button[title*="New version v2.0.4 available"]'
    ) as HTMLButtonElement | null;
    expect(pillUpdateBtn).not.toBeNull();
    pillUpdateBtn!.click();
    expect(onOpenUpdateSettings).toHaveBeenCalledTimes(1);

    unmount(pill);
    target.innerHTML = '';

    const onCheckForUpdate = vi.fn();
    const onInstallUpdate = vi.fn();
    const onCancelUpdate = vi.fn();
    const settingsInstance = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        asrModels: [],
        downloadProgress: null,
        updateState: {
          currentVersion: '2.0.3',
          status: 'available',
          availableVersion: '2.0.4',
          releaseNotes: 'Auto-updater improvements',
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          canCancel: false,
        },
        requestedTab: { tab: 'about', tick: 1 },
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadAsr: vi.fn(),
        onCheckForUpdate,
        onInstallUpdate,
        onCancelUpdate,
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const headerInstall = target.querySelector(
      'button[title*="New version available"]'
    ) as HTMLButtonElement | null;
    expect(headerInstall).not.toBeNull();
    expect(headerInstall!.textContent).toContain('Install v2.0.4');
    headerInstall!.click();
    expect(onInstallUpdate).toHaveBeenCalledTimes(1);

    expect(target.textContent).toContain('App Updates');
    expect(target.textContent).toContain('Auto-updater improvements');
    const checkBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Check for Updates')
    ) as HTMLButtonElement | undefined;
    expect(checkBtn).toBeDefined();
    checkBtn!.click();
    expect(onCheckForUpdate).toHaveBeenCalledTimes(1);

    unmount(settingsInstance);
    target.innerHTML = '';

    const downloadingSettings = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        asrModels: [],
        downloadProgress: null,
        updateState: {
          currentVersion: '2.0.3',
          status: 'downloading',
          availableVersion: '2.0.4',
          downloadedBytes: 5 * 1024 * 1024,
          totalBytes: 10 * 1024 * 1024,
          percent: 50,
          canCancel: true,
        },
        requestedTab: { tab: 'about', tick: 2 },
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadAsr: vi.fn(),
        onCheckForUpdate,
        onInstallUpdate,
        onCancelUpdate,
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    expect(target.textContent).toContain('Updating 50%');
    const cancelBtn = Array.from(target.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Cancel Download')
    ) as HTMLButtonElement | undefined;
    expect(cancelBtn).toBeDefined();
    cancelBtn!.click();
    expect(onCancelUpdate).toHaveBeenCalledTimes(1);

    unmount(downloadingSettings);
    target.innerHTML = '';

    const idleSettings = mount(SettingsDrawer, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        stealth: {
          captureExcluded: true,
          nonActivating: true,
          layeredStripped: true,
          summary: 'ok',
        },
        apiKeysConfigured: {},
        asrModels: [],
        downloadProgress: null,
        updateState: {
          currentVersion: '2.0.3',
          status: 'idle',
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          canCancel: false,
        },
        onSave: vi.fn(),
        onSaveKey: vi.fn(),
        onDownloadAsr: vi.fn(),
        onCheckForUpdate,
        onInstallUpdate,
        onCancelUpdate,
        onClose: vi.fn(),
        onQuit: vi.fn(),
      },
    });
    flushSync();

    const headerCheckBtn = target.querySelector(
      'button[title="Check for the latest OpenCluely version"]'
    ) as HTMLButtonElement | null;
    expect(headerCheckBtn).not.toBeNull();
    expect(headerCheckBtn!.textContent).toContain('Check Updates');
    headerCheckBtn!.click();
    expect(onCheckForUpdate).toHaveBeenCalledTimes(2);

    unmount(idleSettings);
    target.remove();
  });
});

describe('AnswerDeck cut answers', () => {
  it('keeps the streamed text visible above the error', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const instance = mount(AnswerDeck, {
      target,
      props: {
        settings: structuredClone(defaultSettings),
        entries: [
          {
            id: 'cut-1',
            prompt: 'Design a rate limiter',
            source: 'chat',
            content: 'Use a token bucket per client key.',
            streaming: false,
            error: 'SSE stream error: connection reset',
            createdAt: Date.now(),
          },
          {
            id: 'failed-2',
            prompt: 'Explain sharding',
            source: 'chat',
            content: '',
            streaming: false,
            error: 'All AI routes failed: gemini: HTTP 429',
            createdAt: Date.now(),
          },
        ],
        activeIndex: 0,
        liveTranscript: null,
        onChangeIndex: vi.fn(),
        onSubmitFollowUp: vi.fn(),
        onSolveTranscript: vi.fn(),
        onCopyText: vi.fn(),
        onClearHistory: vi.fn(),
        onClose: vi.fn(),
        onInputFocusChange: vi.fn(),
      },
    });
    flushSync();

    const text = target.textContent ?? '';
    expect(text).toContain('Use a token bucket per client key.');
    expect(text).toContain('SSE stream error: connection reset');
    expect(text.indexOf('Use a token bucket')).toBeLessThan(text.indexOf('SSE stream error'));
    expect(text).toContain('All AI routes failed: gemini: HTTP 429');
    expect(text).not.toContain('Analyzing context');

    unmount(instance);
    target.remove();
  });
});
