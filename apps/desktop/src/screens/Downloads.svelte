<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Cover from '../components/Cover.svelte';
  import Empty from '../components/Empty.svelte';
  import Loader from '../components/Loader.svelte';
  import Notice from '../components/Notice.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import { backend } from '../lib/api';
  import type { Download as Item } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { Download, RefreshCw, X } from '../lib/icons';
  import { href } from '../lib/router.svelte';

  const tones = {
    active: 'info',
    queued: 'neutral',
    paused: 'neutral',
    done: 'ok',
    failed: 'blocker',
  } as const;
</script>

{#snippet list(title: string, items: Item[])}
  {#if items.length}
    <section class="stack">
      <h2>{title}</h2>
      <ul class="card">
        {#each items as d (d.id)}
          {const mod = $derived(app.mod(d.modId))}
          {#if mod}
            <li class="row">
              <span class="thumb"><Cover cover={mod.cover} thumb /></span>
              <div class="grow info">
                <div class="row spread">
                  <a class="clip" href={href('browse', mod.id)}>{mod.name}</a>
                  <span class="small muted">
                    {t.downloads.of(formatSize(d.receivedBytes), formatSize(d.totalBytes))}
                  </span>
                </div>
                {#if d.status !== 'done'}
                  <progress
                    class={d.status}
                    max={d.totalBytes}
                    value={d.receivedBytes}
                    aria-label={t.downloads.progress(mod.name)}
                  ></progress>
                {/if}
                {#if d.error}<p class="small blocker">{t.downloads.errors[d.error]}</p>{/if}
              </div>
              <Badge tone={tones[d.status]}>{t.downloads.status[d.status]}</Badge>
              {#if d.status === 'failed'}
                <Button small icon={RefreshCw} feature="downloads">{t.downloads.retry}</Button>
              {:else if d.status !== 'done'}
                <Button small icon={X} feature="downloads">{t.downloads.cancel}</Button>
              {/if}
            </li>
          {/if}
        {/each}
      </ul>
    </section>
  {/if}
{/snippet}

<div class="stack">
  <PageHeader title={t.nav.downloads} subtitle={t.downloads.subtitle}>
    <Button feature="downloads">{t.downloads.clear}</Button>
  </PageHeader>
  <Notice tone="locked">{app.info?.demo ? t.downloads.notice : t.downloads.noticeLocked}</Notice>
  <Loader load={() => backend.listDownloads()}>
    {#snippet children(items)}
      {#if items.length}
        <div class="stack">
          {@render list(
            t.downloads.current,
            items.filter((d) => d.status !== 'done'),
          )}
          {@render list(
            t.downloads.finished,
            items.filter((d) => d.status === 'done'),
          )}
        </div>
      {:else}
        <div class="card">
          <Empty icon={Download} title={t.downloads.emptyTitle} body={t.downloads.emptyBody}>
            <Button href={href('browse')}>{t.nav.browse}</Button>
          </Empty>
        </div>
      {/if}
    {/snippet}
  </Loader>
</div>

<style>
  li {
    gap: var(--s4);
    min-height: 88px;
    padding: 12px 18px 12px 12px;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .thumb {
    width: 124px;
    height: 62px;
    flex: none;
  }
  .info {
    display: grid;
    gap: 7px;
  }
  a {
    padding-block: 3px;
    font-size: var(--fs-h3);
    font-weight: 600;
  }
  a:hover {
    color: var(--gold-bright);
  }
  progress {
    appearance: none;
    width: 100%;
    height: 7px;
    overflow: hidden;
    border: 0;
    border-radius: 4px;
    background: #0e1315;
    accent-color: var(--gold);
  }
  progress::-webkit-progress-bar {
    background: #0e1315;
  }
  progress::-webkit-progress-value {
    background: var(--gold);
  }
  progress.failed::-webkit-progress-value {
    background: var(--err);
  }
</style>
