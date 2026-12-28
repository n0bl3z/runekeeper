<script lang="ts">
  import { backend } from '../lib/api';
  import type { Id } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDateTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';

  let { profileId, onclose }: { profileId: Id; onclose: () => void } = $props();
</script>

<Dialog title={t.log.title(app.nameOf(profileId))} wide {onclose}>
  <Loader load={() => backend.getSessionLog(profileId)} rows={3}>
    {#snippet children(log)}
      {#if !log}
        <p class="muted">{t.log.empty}</p>
      {:else}
        {const code = $derived(log.session.errorCode)}
        {const active = $derived(!['completed', 'failed'].includes(log.session.status))}
        <p>
          <strong>{t.session.status[log.session.status]}</strong>
          {#if code}<span class="muted">{t.session.codes[code] ?? code}</span>{/if}
        </p>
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
