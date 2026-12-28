<script lang="ts">
  import { backend } from '../lib/api';
  import type {
    BackendError,
    Id,
    Mod,
    ModVersion,
    OnProgress,
    RemovalPlan,
    TaskProgress,
  } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { formatDateTime, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { go } from '../lib/router.svelte';
  import { errorText, issueText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import FileNames from './FileNames.svelte';
  import ImpactList from './ImpactList.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import Progress from './Progress.svelte';

  /** Удаление версии: сначала ссылки и посторонние файлы, потом подтверждение. */
  let { mod, version, onclose }: { mod: Mod; version: ModVersion; onclose: () => void } = $props();

  let plan = $state.raw<RemovalPlan | null>(null);
  let removing = $state(false);
  let progress = $state.raw<TaskProgress | null>(null);
  let error = $state.raw<BackendError | null>(null);
  let attempt = $state(0);

  const sessions = (ids: Id[]) => ids.map(app.nameOf).join(', ');

  async function load(onprogress: OnProgress) {
    plan = null;
    plan = await backend.planVersionRemoval(version.id, onprogress);
    return plan;
  }

  async function remove() {
    if (!plan || removing) return;
    removing = true;
    error = null;
    progress = null;
    const last = mod.versions.length === 1;
    try {
      const stuck = await backend.removeModVersion(plan.id, (p) => (progress = p));
      app.notify(t.removal.done(mod.name, version.label));
      if (stuck) app.notify(`${issueText(stuck).title('')}. ${issueText(stuck).fix}`, 'error');
      // Страницы мода без версий больше нет, а застрявшая папка видна в общем списке.
      if (last || stuck) go('mods');
      // Последним: вместе с окном исчезают и его данные.
      onclose();
      app.reload();
    } catch (e) {
      error = toBackendError(e);
      removing = false;
      attempt++;
    }
  }
</script>

<Dialog title={t.removal.title(mod.name, version.label)} onclose={() => !removing && onclose()}>
  {#if error}
    <Notice tone="blocker">
      <strong>{errorText(error).title}</strong>
      <p>{errorText(error).body}</p>
    </Notice>
  {/if}
  {#if removing}
    <Progress stage="verifying" {progress} />
  {:else}
    {#key attempt}
      <Loader {load} rows={2}>
        {#snippet children(found)}
          {#if found.files}
            <p>{t.removal.body(found.fileCount, formatSize(found.sizeBytes))}</p>
            <p class="muted">{t.removal.free}</p>
            <ImpactList issues={found.impact} onleave={onclose} />
            {#if found.files.extra.total || found.files.changed.total}
              <Notice tone="warning">
                <strong>{t.removal.foreign}</strong>
                <FileNames title={t.integrity.extra} names={found.files.extra} open />
                <FileNames title={t.integrity.changed} names={found.files.changed} open />
              </Notice>
            {/if}
          {:else}
            <Notice tone="blocker"><strong>{t.removal.used}</strong></Notice>
            {#if found.sessions.length}
              <p>{t.removal.session(sessions(found.sessions))}</p>
            {/if}
            {#if found.profiles.length}
              <section>
                <h3>{t.removal.profiles}</h3>
                <ul>
                  {#each found.profiles as id (id)}
                    <li>
                      <a href={app.linkOf(id)} onclick={onclose}>{app.nameOf(id)}</a>
                    </li>
                  {/each}
                </ul>
                <p class="small muted">{t.removal.profilesHint}</p>
              </section>
            {/if}
            {#if found.snapshots.length}
              <section>
                <h3>{t.removal.snapshots}</h3>
                <ul>
                  {#each found.snapshots as s (s.id)}
                    <li>
                      <a href={app.linkOf(s.profileId)} onclick={onclose}>
                        {app.nameOf(s.profileId)}
                      </a>, {formatDateTime(s.createdAt)}
                    </li>
                  {/each}
                </ul>
                <p class="small muted">{t.removal.snapshotsHint}</p>
              </section>
            {/if}
          {/if}
        {/snippet}
      </Loader>
    {/key}
  {/if}
  {#snippet footer()}
    <Button disabled={removing} onclick={onclose}>{t.common.cancel}</Button>
    <Button variant="danger" disabled={removing || !plan?.removable} onclick={remove}>
      {t.removal.action}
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
  li a {
    display: inline-block;
    padding-block: 3px;
    color: var(--gold-bright);
  }
</style>
