<script lang="ts">
  import { backend } from '../lib/api';
  import type { BackendError, Profile } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Activity } from '../lib/icons';
  import { go } from '../lib/router.svelte';
  import { errorText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Notice from './Notice.svelte';

  /** Что такое безопасный режим и чего он не тронет. Игра отсюда не запускается. */
  let { profile, onclose }: { profile: Profile; onclose: () => void } = $props();

  let working = $state(false);
  let error = $state.raw<BackendError | null>(null);

  const enabled = $derived(profile.mods.filter((m) => m.enabled).length);
  const manual = $derived(
    app.installations.find((i) => i.id === profile.installationId)?.source === 'manual',
  );
  const refusal = $derived(
    !profile.overhaul && !profile.separateSave
      ? t.safe.refuseVanilla
      : !enabled
        ? t.safe.refuseEmpty
        : null,
  );

  async function start() {
    working = true;
    error = null;
    try {
      const run = await backend.startSafeMode(profile.id);
      app.safeModes = [...app.safeModes, run];
      onclose();
      go('doctor', run.id);
      app.reload();
    } catch (e) {
      error = toBackendError(e);
      working = false;
    }
  }
</script>

<Dialog title={t.safe.title} {onclose}>
  {#if error}
    <Notice tone="blocker">
      <strong>{errorText(error).title}</strong>
      <p>{errorText(error).body}</p>
    </Notice>
  {/if}
  <p>{t.safe.intro(profile.name)}</p>
  <ul>
    {#each t.safe.promises as line (line)}<li>{line}</li>{/each}
  </ul>
  <p class="muted">{t.safe.limits}</p>
  {#if refusal}
    <Notice tone="locked">{refusal}</Notice>
  {:else if profile.overhaul}
    <Notice tone="warning">{t.safe.closedOverhaul}</Notice>
  {:else if manual}
    <Notice tone="warning">{t.safe.closedManual}</Notice>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button
      variant="primary"
      icon={Activity}
      feature="safeMode"
      disabled={working || !!refusal}
      onclick={start}
    >
      {t.safe.start}
    </Button>
  {/snippet}
</Dialog>

<style>
  ul {
    display: grid;
    gap: var(--s2);
    padding-left: 1.4em;
    list-style: disc;
  }
  li::marker {
    color: var(--gold);
  }
</style>
