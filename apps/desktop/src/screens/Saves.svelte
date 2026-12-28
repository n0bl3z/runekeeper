<script module lang="ts">
  import { SvelteMap } from 'svelte/reactivity';
  import type { Id } from '../lib/api/types';

  /** Итог сверки копий за этот запуск приложения: файлы копий сами не меняются. */
  const integrity = new SvelteMap<Id, 'verified' | 'damaged'>();
  let verifying = false;
</script>

<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Confirm from '../components/Confirm.svelte';
  import CreateBackupDialog from '../components/CreateBackupDialog.svelte';
  import Dialog from '../components/Dialog.svelte';
  import Empty from '../components/Empty.svelte';
  import Loader from '../components/Loader.svelte';
  import Menu from '../components/Menu.svelte';
  import Notice from '../components/Notice.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import PinDialog from '../components/PinDialog.svelte';
  import RestoreDialog from '../components/RestoreDialog.svelte';
  import Select from '../components/Select.svelte';
  import { backend } from '../lib/api';
  import type { SaveBackup } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDateTime, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { History, Pin, Save, X } from '../lib/icons';

  let filter = $state<Id | 'all' | 'lost'>('all');
  let creating = $state(false);
  let asking = $state.raw<{
    kind: 'restore' | 'remove' | 'pin';
    backup: SaveBackup;
  } | null>(null);
  let cleaning = $state(false);

  const nameOf = (b: SaveBackup) =>
    b.orphaned ? t.saves.lostName(b.profileName) : app.nameOf(b.profileId);
  const close = () => (asking = null);

  async function load() {
    const [all, extra] = await Promise.all([backend.listBackups(), backend.planRetention()]);
    void verify(all);
    return { all, extra };
  }

  /** По одной: сейвы большие, а страница уже показана. */
  async function verify(list: SaveBackup[]) {
    if (verifying) return;
    verifying = true;
    for (const { id } of list) {
      if (integrity.has(id)) continue;
      await backend.verifyBackup(id).then(
        () => integrity.set(id, 'verified'),
        () => integrity.set(id, 'damaged'),
      );
    }
    verifying = false;
  }

  function pin(backup: SaveBackup) {
    if (!backup.pinned) asking = { kind: 'pin', backup };
    else void app.act(() => backend.pinBackup(backup.id, false, null), t.saves.unpinnedDone);
  }

  async function removeExtra(ids: Id[]) {
    cleaning = false;
    const result = await app.act(() => backend.removeBackups(ids));
    if (result) app.notify(t.saves.extraDone(result.value));
  }
</script>

<div class="stack">
  <PageHeader title={t.nav.saves} subtitle={t.saves.subtitle}>
    <Button
      variant="primary"
      icon={Save}
      feature="saves"
      disabled={!app.profiles.length}
      onclick={() => (creating = true)}
    >
      {t.saves.create}
    </Button>
  </PageHeader>
  <Notice tone="warning">{t.saves.vanillaNotice}</Notice>

  <Loader {load}>
    {#snippet children({ all, extra })}
      {const backups = $derived(
        all.filter(
          (b) => filter === 'all' || (filter === 'lost' ? b.orphaned : b.profileId === filter),
        ),
      )}
      {#if !all.length}
        <div class="card">
          <Empty icon={Save} title={t.saves.emptyTitle} body={t.saves.emptyBody} />
        </div>
      {:else}
        {#if extra.ids.length}
          <Notice>
            <div class="row spread">
              <p>{t.saves.extra(extra.ids.length, formatSize(extra.sizeBytes))}</p>
              <Button small onclick={() => (cleaning = true)}>{t.saves.extraOpen}</Button>
            </div>
          </Notice>
        {/if}
        <div class="row spread bar">
          <p class="small muted grow">{t.saves.limit(app.settings?.backupLimit ?? 10)}</p>
          <div class="pick">
            <Select
              label={t.saves.profile}
              inline
              bind:value={filter}
              options={[
                { value: 'all', label: t.saves.allProfiles },
                ...app.profiles.map((p) => ({ value: p.id, label: p.name })),
                ...app.safeModes.map((s) => ({ value: s.copyProfileId, label: app.checkName(s) })),
                ...(all.some((b) => b.orphaned) ? [{ value: 'lost', label: t.saves.lost }] : []),
              ]}
            />
          </div>
        </div>
        <div class="card">
          {#if backups.length}
            <table>
              <thead>
                <tr>
                  <th class="date">{t.saves.date}</th>
                  <th>{t.saves.profile}</th>
                  <th class="size">{t.saves.size}</th>
                  <th class="check">{t.saves.integrity}</th>
                  <th class="act"><span class="sr-only">{t.common.more}</span></th>
                </tr>
              </thead>
              <tbody>
                {#each backups as b (b.id)}
                  {const date = $derived(formatDateTime(b.createdAt))}
                  {const state = $derived(integrity.get(b.id))}
                  <tr>
                    <td>
                      <strong>{date}</strong>
                      <span class="row small muted">
                        <span class="clip" title={b.label}>
                          {b.label ?? (b.vanilla ? t.saves.vanillaCopy : t.saves.auto)}
                        </span>
                        {#if b.pinned}<Badge icon={Pin}>{t.saves.pinned}</Badge>{/if}
                      </span>
                    </td>
                    <td><span class="clamp" title={nameOf(b)}>{nameOf(b)}</span></td>
                    <td class="muted">{formatSize(b.sizeBytes)}</td>
                    <td>
                      <Badge
                        tone={state === 'verified'
                          ? 'ok'
                          : state === 'damaged'
                            ? 'blocker'
                            : 'neutral'}
                      >
                        {t.saves[state ?? 'checking']}
                      </Badge>
                    </td>
                    <td>
                      <div class="row end">
                        <Button
                          small
                          icon={History}
                          feature="saves"
                          onclick={() => (asking = { kind: 'restore', backup: b })}
                        >
                          {t.saves.restore}
                        </Button>
                        <Menu
                          label={t.common.actionsFor(date)}
                          items={[
                            {
                              label: b.pinned ? t.saves.unpin : t.saves.pin,
                              icon: Pin,
                              feature: 'saves',
                              run: () => pin(b),
                            },
                            {
                              label: t.saves.remove,
                              icon: X,
                              danger: true,
                              feature: 'saves',
                              run: () =>
                                b.pinned
                                  ? app.notify(t.saves.removePinned, 'error')
                                  : (asking = { kind: 'remove', backup: b }),
                            },
                          ]}
                        />
                      </div>
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {:else}
            <Empty icon={Save} title={t.saves.emptyTitle} body={t.saves.emptyBody} />
          {/if}
        </div>
      {/if}

      {#if cleaning}
        <Dialog title={t.saves.extraTitle} onclose={() => (cleaning = false)}>
          <p>{t.saves.extraBody}</p>
          <ul>
            {#each all.filter((b) => extra.ids.includes(b.id)) as b (b.id)}
              <li class="row spread">
                <span class="clip">{formatDateTime(b.createdAt)}, {nameOf(b)}</span>
                <span class="muted">{formatSize(b.sizeBytes)}</span>
              </li>
            {/each}
          </ul>
          {#snippet footer()}
            <Button onclick={() => (cleaning = false)}>{t.common.cancel}</Button>
            <Button variant="danger" feature="saves" onclick={() => removeExtra(extra.ids)}>
              {t.common.delete}
            </Button>
          {/snippet}
        </Dialog>
      {/if}
    {/snippet}
  </Loader>
</div>

{#if creating}<CreateBackupDialog onclose={() => (creating = false)} />{/if}
{#if asking}
  {const { kind, backup } = $derived(asking)}
  {#if kind === 'restore'}
    <RestoreDialog {backup} onclose={close} />
  {:else if kind === 'pin'}
    <PinDialog {backup} onclose={close} />
  {:else}
    <Confirm
      title={t.saves.removeTitle}
      body={t.saves.removeBody(formatDateTime(backup.createdAt))}
      action={t.common.delete}
      onconfirm={() => void app.act(() => backend.removeBackups([backup.id]), t.saves.removed)}
      onclose={close}
    />
  {/if}
{/if}

<style>
  li {
    padding: 6px 0;
    border-top: 1px solid var(--line);
  }
  .pick {
    width: 340px;
  }
  table {
    width: 100%;
    border-spacing: 0;
    table-layout: fixed;
  }
  th,
  td {
    padding: 10px 20px;
    text-align: left;
  }
  th {
    color: var(--text-2);
    font-size: var(--fs-small);
    font-weight: 500;
  }
  td {
    height: 72px;
    border-top: 1px solid var(--line);
  }
  .date {
    width: 290px;
  }
  .size {
    width: 130px;
  }
  .check {
    width: 190px;
  }
  .act {
    width: 250px;
  }
  .end {
    justify-content: flex-end;
    gap: 4px;
  }
  /* Узкое окно: место нужно имени профиля. */
  @media (max-width: 1250px) {
    .date {
      width: 236px;
    }
    .size {
      width: 98px;
      white-space: nowrap;
    }
    .check {
      width: 150px;
    }
    .act {
      width: 214px;
    }
  }
</style>
