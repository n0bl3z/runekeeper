<script lang="ts">
  import { backend } from '../lib/api';
  import type {
    BackendError,
    Id,
    Snapshot,
    SnapshotRemovalPlan,
    SnapshotRemoved,
  } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { formatDateTime, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { errorText, issueText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';

  /** Удаление снимка истории: проверка запретов, показ освобождаемых версий и подтверждение. */
  let {
    profileId,
    snapshot,
    onremoved,
    onclose,
  }: {
    profileId: Id;
    snapshot: Snapshot;
    onremoved: (done: SnapshotRemoved) => void;
    onclose: () => void;
  } = $props();

  let plan = $state.raw<SnapshotRemovalPlan | null>(null);
  let removing = $state(false);
  let error = $state.raw<BackendError | null>(null);
  let attempt = $state(0);

  async function load() {
    plan = null;
    plan = await backend.planSnapshotRemoval(profileId, snapshot.id);
    return plan;
  }

  async function remove() {
    if (!plan || !plan.removable || removing) return;
    removing = true;
    error = null;
    try {
      const done = await backend.removeSnapshot(plan.id);
      app.notify(t.profiles.snapshotRemoved);
      if (done.stuck) {
        const text = issueText(done.stuck);
        app.notify(`${text.title('')}. ${text.fix}`, 'error');
      }
      onremoved(done);
      onclose();
      app.reload();
    } catch (e) {
      error = toBackendError(e);
      removing = false;
      attempt++;
    }
  }
</script>

<Dialog
  title={t.profiles.removeSnapshotTitle(formatDateTime(snapshot.createdAt))}
  onclose={() => !removing && onclose()}
>
  {#if error}
    <Notice tone="blocker">
      <strong>{errorText(error).title}</strong>
      <p>{errorText(error).body}</p>
    </Notice>
  {/if}
  {#key attempt}
    <Loader {load} rows={2}>
      {#snippet children(found)}
        {#if !found.removable && found.blocker}
          <Notice tone="blocker">
            <strong>{issueText(found.blocker).title(found.blocker.subject)}</strong>
            <p>{issueText(found.blocker).fix}</p>
          </Notice>
        {:else}
          <p>{t.profiles.removeSnapshotBody}</p>
          {#if found.freedVersions.length}
            <section>
              <h3>{t.profiles.removeSnapshotFreed(formatSize(found.freedBytes))}</h3>
              <ul>
                {#each found.freedVersions as v (v.versionId)}
                  <li>
                    <strong>{v.name}</strong>, {v.label} — {formatSize(v.sizeBytes)}
                  </li>
                {/each}
              </ul>
              <p class="small muted">{t.profiles.removeSnapshotKeepFiles}</p>
            </section>
          {:else}
            <p class="muted">{t.profiles.removeSnapshotNoFreed}</p>
          {/if}
        {/if}
      {/snippet}
    </Loader>
  {/key}
  {#snippet footer()}
    <Button disabled={removing} onclick={onclose}>{t.common.cancel}</Button>
    <Button variant="danger" disabled={removing || !plan?.removable} onclick={remove}>
      {t.profiles.removeSnapshotAction}
    </Button>
  {/snippet}
</Dialog>

<style>
  section {
    display: grid;
    gap: var(--s1);
  }
  ul {
    max-height: 200px;
    overflow-y: auto;
  }
  li {
    padding: 4px 0;
  }
</style>
