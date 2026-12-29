import type { CardKind, ReplyCard, ReplyCardEvent } from './types';

export interface ReplyState {
  seq: number;
  loading: boolean;
  /** The bullets are here and the full answer is still being written. */
  writing: boolean;
  clientText: string;
  card: ReplyCard | null;
  error: string | null;
  warning: string | null;
  model: string;
  latencyMs: number | null;
}

export const EMPTY_REPLY: ReplyState = {
  seq: 0,
  loading: false,
  writing: false,
  clientText: '',
  card: null,
  error: null,
  warning: null,
  model: '',
  latencyMs: null,
};

export const CARD_LABELS: Record<CardKind, string> = {
  answer: 'Answer',
  pricing: 'Pricing',
  objection: 'Objection',
  next_q: 'Next question',
};

/** Applies one `copilot:card` event. The last card stays visible while the next one loads. */
export function applyReplyCard(state: ReplyState, event: ReplyCardEvent): ReplyState {
  if (event.seq < state.seq) return state;
  const clientText = event.clientText ?? state.clientText;
  switch (event.status) {
    case 'loading':
      return { ...state, seq: event.seq, loading: true, writing: false, clientText, error: null };
    case 'bullets':
      return { ...EMPTY_REPLY, seq: event.seq, writing: true, clientText, card: event.card ?? null };
    case 'ready':
      return {
        seq: event.seq,
        loading: false,
        writing: false,
        clientText,
        card: event.card ?? null,
        error: null,
        warning: event.warning ?? null,
        model: event.model ?? '',
        latencyMs: event.latencyMs ?? null,
      };
    case 'error':
      // You may be reading these bullets aloud. Only the full answer is missing.
      if (state.writing) {
        return { ...state, writing: false, error: event.error ?? 'The full answer failed' };
      }
      // The old card answers another question, so it goes away.
      return {
        ...EMPTY_REPLY,
        seq: event.seq,
        clientText,
        error: event.error ?? 'The reply card failed',
      };
    case 'empty':
      // Nothing to say, and the old card answers another question.
      return { ...EMPTY_REPLY, seq: event.seq };
    case 'cancelled':
      return { ...state, seq: event.seq, loading: false, writing: false };
  }
}
