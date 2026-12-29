// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import AnswerDeck from '../windows/AnswerDeck.svelte';
import { EMPTY_REPLY, applyReplyCard, type ReplyState } from './replyCard';
import type { ReplyCardEvent } from './types';

const ready: ReplyCardEvent = {
  seq: 1,
  status: 'ready',
  clientText: 'How much is Pro?',
  card: {
    kind: 'pricing',
    bullets: ['Pro is ₹9,999 per month', 'It covers support', 'Start with Pro?'],
    sources: ['shared/pricing.yaml#pro'],
    blocked: [],
  },
  model: 'haiku',
  latencyMs: 1200,
};

function cardText(reply: ReplyState): string | null {
  const target = document.createElement('div');
  const instance = mount(AnswerDeck, {
    target,
    props: {
      settings: structuredClone(defaultSettings),
      entries: [],
      activeIndex: 0,
      liveTranscript: null,
      reply,
      onChangeIndex: vi.fn(),
      onSubmitFollowUp: vi.fn(),
      onSolveTranscript: vi.fn(),
      onCopyText: vi.fn(),
      onAutoTypeText: vi.fn(),
      onClearHistory: vi.fn(),
      onClose: vi.fn(),
      onInputFocusChange: vi.fn(),
    },
  });
  flushSync();
  const text = target.querySelector('[data-testid="reply-card"]')?.textContent ?? null;
  unmount(instance);
  return text;
}

describe('reply cards', () => {
  it('keeps the last card while the next one loads, then replaces it', () => {
    const shown = applyReplyCard(EMPTY_REPLY, ready);
    const loading = applyReplyCard(shown, { seq: 2, status: 'loading', clientText: 'And support?' });
    expect(loading.loading).toBe(true);
    expect(loading.clientText).toBe('And support?');
    expect(loading.card).toEqual(ready.card);
    const failed = applyReplyCard(loading, { seq: 2, status: 'error', error: 'HTTP 401' });
    expect(failed.card).toBeNull();
    expect(failed.error).toBe('HTTP 401');
  });

  it('shows nothing when the AI had nothing to say', () => {
    const loading = applyReplyCard(applyReplyCard(EMPTY_REPLY, ready), { seq: 2, status: 'loading' });
    expect(cardText(applyReplyCard(loading, { seq: 2, status: 'empty', clientText: 'So, anyway.' }))).toBeNull();
  });

  it('ignores a card that is out of date', () => {
    const stopped = applyReplyCard(EMPTY_REPLY, { seq: 5, status: 'cancelled' });
    expect(applyReplyCard(stopped, ready)).toBe(stopped);
  });

  it('shows the bullets and the source, and nothing without a card', () => {
    const text = cardText(applyReplyCard(EMPTY_REPLY, ready));
    for (const bullet of ready.card!.bullets) expect(text).toContain(bullet);
    expect(text).toContain('Pricing');
    expect(text).toContain('shared/pricing.yaml#pro');
    expect(cardText(EMPTY_REPLY)).toBeNull();
  });
});
