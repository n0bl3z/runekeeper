<script lang="ts">
  import type { Id, SessionLog } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { FileText } from '../lib/icons';
  import Button from './Button.svelte';
  import Notice from './Notice.svelte';

  let {
    exit,
    profileId,
    currentLoaders,
  }: {
    exit: NonNullable<SessionLog['exit']>;
    profileId?: Id;
    currentLoaders?: string | null;
  } = $props();
  const loaders = $derived(
    exit.loaders === null
      ? currentLoaders && t.exit.now(currentLoaders)
      : exit.loaders.length
        ? t.exit.previous(exit.loaders.join(', '))
        : null,
  );
</script>

<Notice tone={exit.exception || exit.launcherExit ? 'blocker' : 'warning'}>
  <div class="row spread">
    <strong>{exit.early ? t.exit.early : t.exit.exception}</strong>
    {#if profileId}
      <Button small icon={FileText} feature="logs" onclick={() => (app.logOf = profileId ?? null)}>
        {t.doctor.log}
      </Button>
    {/if}
  </div>
  <p>
    {exit.exception
      ? t.exit.reason(exit.exception)
      : exit.launcherExit
        ? t.session.codes.GAME_CRASHED
        : t.exit.short}
    {#if exit.launcherExit !== null}{t.exit.launcher(exit.launcherExit)}{/if}
  </p>
  {#if exit.recent.length}
    <div class="selectable">
      <strong>{t.exit.recent}</strong>
      {#each exit.recent as line, i (i)}<code>{line}</code>{/each}
    </div>
  {/if}
  {#if loaders}
    <p><strong>{loaders}</strong> {t.launch.foreignBody} {t.exit.compare}</p>
  {/if}
  <p>{t.exit.action}</p>
</Notice>

<style>
  code {
    display: block;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  p,
  .selectable {
    margin-top: var(--s2);
  }
</style>
