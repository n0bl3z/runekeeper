<script lang="ts">
  import { backend } from '../lib/api';
  import type {
    BackendError,
    Id,
    Integrity,
    Mod,
    ModVersion,
    TaskProgress,
  } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { formatDate } from '../lib/format';
  import { t } from '../lib/i18n';
  import { errorText } from '../lib/text';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import FileNames from './FileNames.svelte';
  import Notice from './Notice.svelte';
  import Progress from './Progress.svelte';
  import RemoveVersionDialog from './RemoveVersionDialog.svelte';

  /** Установленные версии: сверка файлов, восстановление и удаление. */
  let { mod }: { mod: Mod } = $props();

  let checked = $state.raw<Record<Id, Integrity>>({});
  let busy = $state<{ id: Id; stage: TaskProgress['stage'] } | null>(null);
  let progress = $state.raw<TaskProgress | null>(null);
  let failed = $state.raw<{ id: Id; error: BackendError } | null>(null);
  let removing = $state.raw<ModVersion | null>(null);

  const used = (id: Id) =>
    app.profiles.filter(
      (p) => p.overhaul?.versionId === id || p.mods.some((m) => m.versionId === id),
    ).length;
  const onprogress = (p: TaskProgress) => (progress = p);

  /** Одно долгое действие за раз. */
  async function run(id: Id, stage: TaskProgress['stage'], work: () => Promise<void>) {
    if (busy) return;
    busy = { id, stage };
    progress = null;
    failed = null;
    try {
      await work();
    } catch (e) {
      failed = { id, error: toBackendError(e) };
    }
    busy = null;
  }

  const verify = async (id: Id) => {
    checked = { ...checked, [id]: await backend.verifyModVersion(id, onprogress) };
  };

  async function restore({ id, managed }: ModVersion, folder: boolean) {
    const source = await (managed ? backend.pickOverhaul : backend.pickArchive)(folder);
    if (!source) return;
    try {
      await (managed ? backend.inspectOverhaul : backend.inspectArchive)(source, onprogress);
      await backend.repairModVersion(id, source, managed, onprogress);
    } finally {
      void (managed ? backend.discardOverhaul : backend.discardArchive)(source).catch(() => {});
    }
    await verify(id);
    app.notify(t.integrity.repaired);
    app.reload();
  }
</script>

<section class="card pad stack">
  <h2>{t.versions.installed}</h2>
  <ul>
    {#each mod.versions as version (version.id)}
      {const found = $derived(checked[version.id])}
      <li>
        <div class="row wrap">
          <span class="grow name">
            <strong class="clip" title={version.label}>{version.label}</strong>
            <span class="small muted">
              {t.versions.added(formatDate(version.installedAt))}, {t.versions.usedBy(
                used(version.id),
              )}
            </span>
          </span>
          {#if found}
            <Badge tone={found.intact ? 'ok' : 'blocker'}>
              {found.intact ? t.integrity.intact : t.integrity.damaged}
            </Badge>
          {/if}
        </div>
        {#if busy?.id === version.id}
          <Progress stage={busy.stage} {progress} />
        {:else}
          {#if found && !found.intact}
            <Notice tone="blocker">
              <FileNames title={t.integrity.missing} names={found.missing} open />
              <FileNames title={t.integrity.changed} names={found.changed} open />
              <FileNames title={t.integrity.extra} names={found.extra} open />
              <p>{t.integrity.hint}</p>
            </Notice>
          {/if}
          {#if failed?.id === version.id}
            <Notice tone="blocker">
              <strong>{errorText(failed.error).title}</strong>
              <p>{errorText(failed.error).body}</p>
            </Notice>
          {/if}
          <div class="row wrap">
            {#if found && !found.intact}
              <Button
                small
                variant="primary"
                disabled={!!busy}
                onclick={() => run(version.id, 'hashing', () => restore(version, version.folder))}
              >
                {version.folder ? t.integrity.repairFolder : t.integrity.repair}
              </Button>
              {#if version.managed}
                <Button
                  small
                  disabled={!!busy}
                  onclick={() => run(version.id, 'hashing', () => restore(version, true))}
                >
                  {t.integrity.repairFolder}
                </Button>
              {/if}
            {/if}
            <Button
              small
              disabled={!!busy}
              onclick={() => run(version.id, 'verifying', () => verify(version.id))}
            >
              {t.integrity.verify}
            </Button>
            <Button
              small
              variant="danger"
              disabled={!!busy}
              onclick={() => (removing = version)}
              label={t.removal.open(version.label)}
            >
              {t.removal.short}
            </Button>
          </div>
        {/if}
      </li>
    {/each}
  </ul>
</section>
{#if removing}
  <RemoveVersionDialog {mod} version={removing} onclose={() => (removing = null)} />
{/if}

<style>
  .pad {
    padding: 18px 20px;
  }
  li {
    display: grid;
    gap: var(--s3);
    padding: var(--s3) 0;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .name strong {
    display: block;
  }
</style>
