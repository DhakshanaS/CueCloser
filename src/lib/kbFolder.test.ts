// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { defaultSettings } from '../stores/app.svelte';
import SettingsDrawer from '../windows/SettingsDrawer.svelte';

async function browse(picked: string | null) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const onSave = vi.fn();
  const onPickKbFolder = vi.fn().mockResolvedValue(picked);
  const onCheckKb = vi.fn(async (dir: string) => ({
    dir,
    files: 9,
    packages: 2,
    warnings: [],
    unfilled: [],
  }));
  const instance = mount(SettingsDrawer, {
    target,
    props: {
      settings: { ...structuredClone(defaultSettings), salesKbDir: 'C:\\old-kb' },
      stealth: { captureExcluded: true, nonActivating: true, layeredStripped: true, summary: 'ok' },
      apiKeysConfigured: {},
      asrModels: [],
      downloadProgress: null,
      profile: { targetRole: '', resumeSummary: '', jobDescription: '' },
      onSave,
      onSaveKey: vi.fn(),
      onDownloadAsr: vi.fn(),
      onSaveProfile: vi.fn(),
      onCheckKb,
      onPickKbFolder,
      onClose: vi.fn(),
      onQuit: vi.fn(),
    },
  });
  const click = (label: string) => {
    const button = [...target.querySelectorAll('button')].find((b) => b.textContent?.includes(label));
    button!.click();
    flushSync();
  };
  flushSync();
  click('Audio & Speech');
  click('Browse');
  await new Promise((r) => setTimeout(r));
  flushSync();
  const text = target.textContent ?? '';
  unmount(instance);
  target.remove();
  return { onSave, onPickKbFolder, onCheckKb, text };
}

describe('knowledge base folder in Settings', () => {
  it('saves the picked folder and shows what was loaded', async () => {
    const ui = await browse('D:\\my-kb');
    expect(ui.onPickKbFolder).toHaveBeenCalledWith('C:\\old-kb');
    expect(ui.onSave).toHaveBeenCalledWith(expect.objectContaining({ salesKbDir: 'D:\\my-kb' }));
    expect(ui.text).toContain('9 files and 2 prices loaded from D:\\my-kb');
  });

  it('changes nothing when the user cancels', async () => {
    const ui = await browse(null);
    expect(ui.onSave).not.toHaveBeenCalled();
    expect(ui.onCheckKb).not.toHaveBeenCalled();
  });
});
