<script lang="ts">
  import { AlertCircle, Check, Loader2, UserRound } from 'lucide-svelte';
  import { clientName } from '../lib/clientName';
  import type { CallNotesEvent } from '../lib/types';
  import DropdownMenu from './DropdownMenu.svelte';

  interface Props {
    /** The picked file, or empty for no client. */
    client: string;
    clients: string[];
    listening: boolean;
    notes: CallNotesEvent | null;
    /** Reads the folder again, so a new file shows without a restart. */
    onRefresh: () => void;
    onSelect: (file: string) => void;
    onRetry: () => void;
  }

  let { client, clients, listening, notes, onRefresh, onSelect, onRetry }: Props = $props();

  const missing = $derived(client !== '' && !clients.includes(client));
  const options = $derived([
    {
      id: '',
      label: 'No client',
      description: clients.length
        ? 'Cards use no client file, and no call notes are written'
        : 'Add one .md file per client to the clients folder of your knowledge base',
    },
    ...(missing ? [{ id: client, label: `${clientName(client)} (file not found)` }] : []),
    ...clients.map((file) => ({ id: file, label: clientName(file) })),
  ]);
</script>

<div
  data-testid="client-bar"
  class="px-3 py-1 border-b border-white/10 text-[11px] flex items-center gap-2 shrink-0 min-w-0"
>
  <UserRound class="w-3.5 h-3.5 text-slate-400 shrink-0" />
  <span class="text-slate-400 shrink-0">Client</span>
  {#if listening}
    <span class="px-2 py-1 font-medium text-slate-200 truncate" title="Stop listening to pick another client">
      {client ? clientName(client) : 'No client'}
    </span>
  {:else}
    <DropdownMenu
      value={client}
      {options}
      compact={false}
      onOpenChange={(open) => {
        if (open) onRefresh();
      }}
      {onSelect}
    />
  {/if}

  {#if notes}
    <span class="ml-auto flex items-center gap-1.5 min-w-0" role="status">
      {#if notes.status === 'saving'}
        <Loader2 class="w-3 h-3 animate-spin shrink-0 text-emerald-300" />
        <span class="truncate text-slate-300">Writing call notes for {clientName(notes.client)}</span>
      {:else if notes.status === 'saved'}
        <Check class="w-3 h-3 shrink-0 text-emerald-300" />
        <span class="truncate text-emerald-200">Call notes saved for {clientName(notes.client)}</span>
      {:else if notes.status === 'empty'}
        <span class="truncate text-slate-400">Too little was said for call notes</span>
      {:else}
        <AlertCircle class="w-3 h-3 shrink-0 text-rose-300" />
        <span class="truncate text-rose-200" title={notes.error}>Call notes not saved: {notes.error}</span>
        <button
          type="button"
          onclick={onRetry}
          class="shrink-0 rounded bg-white/15 hover:bg-white/25 px-2 py-0.5 text-[10px] font-medium text-white cursor-pointer"
        >
          Retry
        </button>
      {/if}
    </span>
  {/if}
</div>
