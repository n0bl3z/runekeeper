<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Id } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import Notice from './Notice.svelte';

  /** Пока идёт сессия профиля, все кнопки и поля внутри выключены, а причина видна. */
  let {
    profileId,
    quiet = false,
    children,
  }: { profileId: Id; quiet?: boolean; children: Snippet } = $props();
  const reason = $derived(app.lockReason(profileId));
</script>

{#if reason && !quiet}<div class="reason"><Notice tone="locked">{reason}</Notice></div>{/if}
<fieldset disabled={!!reason} title={reason}>{@render children()}</fieldset>

<style>
  fieldset {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  fieldset:disabled :global(:is(button, input, select)) {
    cursor: not-allowed;
    opacity: 0.55;
  }
  .reason {
    margin-bottom: var(--s3);
  }
</style>
