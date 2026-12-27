<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Confirm from '../components/Confirm.svelte';
  import Empty from '../components/Empty.svelte';
  import Loader from '../components/Loader.svelte';
  import Menu from '../components/Menu.svelte';
  import Notice from '../components/Notice.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Select from '../components/Select.svelte';
  import { backend } from '../lib/api';
  import type { Id, SaveBackup } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDateTime, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { History, Pin, Save } from '../lib/icons';

  let profileId = $state<Id | 'all'>('all');
  let asking = $state<{ kind: 'restore' | 'remove'; backup: SaveBackup } | null>(null);
  const nameOf = (id: Id) => app.profiles.find((p) => p.id === id)?.name ?? t.common.unknown;
</script>

<div class="stack">
  <PageHeader title={t.nav.saves} subtitle={t.saves.subtitle}>
    <Button variant="primary" icon={Save} feature="saves">{t.saves.create}</Button>
  </PageHeader>
  <Notice tone="warning">{t.saves.vanillaNotice}</Notice>

  <Loader load={() => backend.listBackups()}>
    {#snippet children(all)}
      {const backups = $derived(
        all.filter((b) => profileId === 'all' || b.profileId === profileId),
      )}
      {#if !all.length}
        <div class="card">
          <Empty icon={Save} title={t.saves.emptyTitle} body={t.saves.emptyBody} />
        </div>
      {:else}
        <div class="row spread bar">
          <p class="small muted grow">{t.saves.limit(app.settings?.backupLimit ?? 10)}</p>
          <div class="pick">
            <Select
              label={t.saves.profile}
              inline
              bind:value={profileId}
              options={[
                { value: 'all', label: t.saves.allProfiles },
                ...app.profiles.map((p) => ({ value: p.id, label: p.name })),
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
                  <tr>
                    <td>
                      <strong>{date}</strong>
                      <span class="row small muted">
                        {b.label ?? t.saves.auto}
                        {#if b.pinned}<Badge icon={Pin}>{t.saves.pinned}</Badge>{/if}
                      </span>
                    </td>
                    <td><span class="clamp">{nameOf(b.profileId)}</span></td>
                    <td class="muted">{formatSize(b.sizeBytes)}</td>
                    <td>
                      <Badge tone={b.verified ? 'ok' : 'warning'}>
                        {b.verified ? t.saves.verified : t.saves.unverified}
                      </Badge>
                    </td>
                    <td>
                      <div class="row end">
                        <Button
                          small
                          icon={History}
                          onclick={() => (asking = { kind: 'restore', backup: b })}
                        >
                          {t.saves.restore}
                        </Button>
                        <Menu
                          label={t.common.actionsFor(date)}
                          items={[
                            { label: t.saves.pin, feature: 'saves' },
                            {
                              label: t.saves.remove,
                              danger: true,
                              run: () => (asking = { kind: 'remove', backup: b }),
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
    {/snippet}
  </Loader>
</div>

{#if asking}
  {const { kind, backup } = $derived(asking)}
  {const date = $derived(formatDateTime(backup.createdAt))}
  <Confirm
    title={kind === 'restore' ? t.saves.restoreTitle : t.saves.removeTitle}
    body={kind === 'restore'
      ? t.saves.restoreBody(date, nameOf(backup.profileId))
      : t.saves.removeBody(date)}
    action={kind === 'restore' ? t.saves.restoreAction : t.common.delete}
    feature="saves"
    onclose={() => (asking = null)}
  />
{/if}

<style>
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
</style>
