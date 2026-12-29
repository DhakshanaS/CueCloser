// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import AnswerDeck from '../windows/AnswerDeck.svelte';
import type { AudioSourceMode, TranscriptLine } from './types';

let cleanup = () => {};
afterEach(() => cleanup());

function show(
  props: { pending?: string; liveClient?: TranscriptLine; liveMe?: TranscriptLine; listening?: boolean } = {},
  audioSourceMode: AudioSourceMode = 'dual'
) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const onAnswerIt = vi.fn();
  const instance = mount(AnswerDeck, {
    target,
    props: {
      settings: { ...structuredClone(defaultSettings), audioSourceMode },
      entries: [],
      activeIndex: 0,
      onAnswerIt,
      onChangeIndex: vi.fn(),
      onSubmitFollowUp: vi.fn(),
      onCopyText: vi.fn(),
      onClearHistory: vi.fn(),
      onClose: vi.fn(),
      onInputFocusChange: vi.fn(),
      ...props,
    },
  });
  flushSync();
  cleanup = () => {
    void unmount(instance);
    target.remove();
  };
  const row = target.querySelector('[data-testid="client-words"]')!;
  const mine = target.querySelector('[data-testid="my-words"]')?.textContent ?? '';
  return { all: target.textContent ?? '', mine, text: row.textContent ?? '', button: row.querySelector('button')!, onAnswerIt };
}

const line = (speaker: 'me' | 'client', text: string, isFinal: boolean): TranscriptLine => ({
  id: 'x',
  speaker,
  text,
  timestamp: 1,
  isFinal,
});

describe('the client words and Answer it', () => {
  it('always shows the button, also before a call', () => {
    const ui = show();
    expect(ui.text).toContain('Start listening');
    ui.button.click();
    expect(ui.onAnswerIt).toHaveBeenCalledOnce();
  });

  it('adds the sentence that is being said to the collected words', () => {
    const live = show({ pending: 'We have 12 recruiters.', liveClient: line('client', 'what does', false) });
    expect(live.text).toContain('We have 12 recruiters. what does');
    cleanup();
    // The finished sentence is already in the collected words.
    const done = show({ pending: 'What does it cost?', liveClient: line('client', 'What does it cost?', true) });
    expect(done.text.match(/What does it cost/g)).toHaveLength(1);
  });

  it('shows the live words of both speakers at the same time', () => {
    const ui = show({
      pending: 'Is it safe?',
      liveClient: line('client', 'and who', false),
      liveMe: line('me', 'Let me see', false),
    });
    expect(ui.text).toContain('Is it safe? and who');
    expect(ui.mine).toContain('Let me see');
  });

  it('says that the client is not heard with the microphone only', () => {
    expect(show({ listening: true }, 'mic').all).toContain('The client is not heard');
    cleanup();
    expect(show({ listening: true }, 'loopback').all).not.toContain('The client is not heard');
  });
});
