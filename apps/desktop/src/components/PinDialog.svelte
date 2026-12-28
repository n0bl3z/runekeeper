<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { SaveBackup } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';

  let { backup, onclose }: { backup: SaveBackup; onclose: () => void } = $props();
  let label = $state(untrack(() => backup.label ?? ''));
  const id = $props.id();

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    const done = await app.act(
      () => backend.pinBackup(backup.id, true, label.trim() || null),
      t.saves.pinnedDone,
    );
    if (done) onclose();
  }
</script>

<Dialog title={t.saves.pinTitle} {onclose}>
  <form {id} class="stack" onsubmit={submit}>
    <p class="muted">{t.saves.pinBody}</p>
    <label>
      <span class="small muted">{t.saves.pinLabel}</span>
      <input class="input" bind:value={label} maxlength="60" autocomplete="off" />
    </label>
  </form>
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button
      variant="primary"
      onclick={() => (document.getElementById(id) as HTMLFormElement).requestSubmit()}
    >
      {t.saves.pinAction}
    </Button>
  {/snippet}
</Dialog>

<style>
  label {
    display: grid;
    gap: 6px;
  }
</style>
