<script lang="ts">
  import { backend } from '../lib/api';
  import type { BackendError, Leftover } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { formatDateTime, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { errorText, issueText } from '../lib/text';
  import Button from './Button.svelte';
  import Confirm from './Confirm.svelte';
  import Notice from './Notice.svelte';

  /** Папки удалённых версий, которые не стёрлись, и отложенные копии. Пока их нет, раздела не видно. */
  let list = $state.raw<Leftover[]>([]);
  let error = $state.raw<BackendError | null>(null);
  let removing = $state.raw<Leftover | null>(null);
  let attempt = $state(0);

  const title = (item: Leftover) =>
    item.kind === 'stuck'
      ? t.leftovers.kinds.stuck
      : `${t.leftovers.kinds[item.kind]}: ${[item.name ?? t.leftovers.lost, item.version].filter(Boolean).join(', ')}`;

  $effect(() => {
    void [attempt, app.revision];
    let stale = false;
    backend.listLeftovers().then(
      (found) => {
        if (stale) return;
        list = found;
        error = null;
      },
      (e) => !stale && (error = toBackendError(e)),
    );
    return () => (stale = true);
  });
</script>

{#if error}
  <Notice tone="warning">
    <strong>{errorText(error).title}</strong>
    <p>{errorText(error).body}</p>
  </Notice>
{:else if list.length}
  <section class="card">
    <h2>{t.leftovers.title}</h2>
    <p class="muted">{t.leftovers.hint}</p>
    <ul>
      {#each list as item (item.path)}
        <li class="row wrap">
          <div class="grow">
            <strong>{title(item)}</strong>
            {#if item.sizeBytes !== null && item.modified}
              <span class="small muted">
                {formatSize(item.sizeBytes)}, {formatDateTime(item.modified)}
              </span>
            {/if}
            <code class="small muted">{item.path}</code>
            {#if item.issue}
              <Notice tone="warning">
                <strong>{issueText(item.issue).title(item.issue.subject)}</strong>
                <p>{issueText(item.issue).fix}</p>
                <code>{item.issue.subject}</code>
              </Notice>
            {/if}
          </div>
          {#if item.id}
            <Button small variant="danger" onclick={() => (removing = item)}>
              {t.leftovers.remove}
            </Button>
          {:else}
            <Button small onclick={() => attempt++}>{t.leftovers.retry}</Button>
          {/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}
{#if removing}
  {const item = $derived(removing)}
  <Confirm
    title={t.leftovers.removeTitle}
    body={t.leftovers.removeBody(title(item), formatSize(item.sizeBytes ?? 0))}
    action={t.common.delete}
    onconfirm={() => void app.act(() => backend.removeLeftover(item.id ?? ''), t.leftovers.removed)}
    onclose={() => (removing = null)}
  />
{/if}

<style>
  section {
    display: grid;
    gap: var(--s2);
    padding: 18px 20px;
  }
  li {
    padding: var(--s3) 0;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .grow {
    display: grid;
    gap: var(--s1);
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
