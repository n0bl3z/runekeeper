<script lang="ts">
  import { backend } from '../lib/api';
  import type { Id, OnProgress } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDateTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import ExitNotice from './ExitNotice.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';

  let { profileId, onclose }: { profileId: Id; onclose: () => void } = $props();
  async function load(onprogress: OnProgress) {
    const log = await backend.getSessionLog(profileId);
    // В старом журнале состава папки ещё нет. Ошибка текущей диагностики
    // не должна закрыть доступ к самому журналу.
    if (log?.exit?.loaders !== null) return { log };
    const checks = await backend.analyzeProfile(profileId, onprogress).catch(() => []);
    const currentLoaders = checks
      .flatMap((c) => c.issues)
      .find((i) => i.code === 'GAME_DIR_MODIFIED')?.subject;
    return { log, currentLoaders };
  }
</script>

<Dialog title={t.log.title(app.nameOf(profileId))} wide {onclose}>
  <Loader {load} rows={3}>
    {#snippet children({ log, currentLoaders })}
      {#if !log}
        <p class="muted">{t.log.empty}</p>
      {:else}
        {const code = $derived(log.session.errorCode)}
        {const active = $derived(!['completed', 'failed'].includes(log.session.status))}
        {#if log.exit}
          <ExitNotice exit={log.exit} {currentLoaders} />
        {:else}
          <p>
            <strong>{t.session.status[log.session.status]}</strong>
            {#if code}<span class="muted">{t.session.codes[code] ?? code}</span>{/if}
          </p>
        {/if}
        {#if active}<Notice>{t.log.active}</Notice>{/if}
        {#if log.lines.length}
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <div class="lines" tabindex="0" role="log" aria-label={t.log.label}>
            {#each log.lines as line, i (i)}
              <code class={{ muted: line.text !== null }}>
                {#if line.text !== null}{line.text}{:else}
                  {line.time ? formatDateTime(new Date(line.time * 1000).toISOString()) : ''}
                  {line.status ? t.session.status[line.status] : ''}
                  {line.code ?? ''}
                {/if}
              </code>
            {/each}
          </div>
        {:else}<p class="muted">{t.log.noLines}</p>{/if}
        {#if log.total > log.lines.length}
          <p class="small muted">{t.log.more(log.lines.length, log.total)}</p>
        {/if}
        <p class="small muted">{t.log.privacy}</p>
      {/if}
    {/snippet}
  </Loader>
  {#snippet footer()}<Button onclick={onclose}>{t.common.close}</Button>{/snippet}
</Dialog>

<style>
  .lines {
    display: grid;
    gap: 2px;
    max-height: 46vh;
    padding: var(--s3) var(--s4);
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: var(--r-control);
    background: #101517;
  }
</style>
