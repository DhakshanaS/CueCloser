// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ClientBar from '../components/ClientBar.svelte';
import type { CallNotesEvent } from './types';

let cleanup = () => {};
afterEach(() => cleanup());

function show(props: { client?: string; listening?: boolean; notes?: CallNotesEvent } = {}) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const actions = { onRefresh: vi.fn(), onSelect: vi.fn(), onRetry: vi.fn() };
  const instance = mount(ClientBar, {
    target,
    props: {
      client: '',
      clients: ['acme.md', 'beta.md'],
      listening: false,
      notes: null,
      ...props,
      ...actions,
    },
  });
  flushSync();
  cleanup = () => {
    void unmount(instance);
    target.remove();
  };
  const click = (label: string) => {
    [...target.querySelectorAll('button')].find((b) => b.textContent?.includes(label))!.click();
    flushSync();
  };
  return { target, click, ...actions };
}

describe('client picker', () => {
  it('reads the folder again when it opens, and picks a file', () => {
    const ui = show();
    ui.click('No client');
    expect(ui.onRefresh).toHaveBeenCalledOnce();
    ui.click('beta');
    expect(ui.onSelect).toHaveBeenCalledWith('beta.md');
  });

  it('keeps the client during a call', () => {
    const ui = show({ client: 'acme.md', listening: true });
    expect(ui.target.textContent).toContain('acme');
    expect(ui.target.querySelector('button')).toBeNull();
  });

  it('says when the picked file is gone', () => {
    expect(show({ client: 'gone.md' }).target.textContent).toContain('gone (file not found)');
  });

  it('offers to write failed notes again', () => {
    const ui = show({ notes: { status: 'error', client: 'acme.md', error: 'HTTP 529' } });
    expect(ui.target.textContent).toContain('HTTP 529');
    ui.click('Retry');
    expect(ui.onRetry).toHaveBeenCalledOnce();
  });
});
