<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import BaseRow from '../components/BaseRow.svelte';
  import BuildSettings from '../components/BuildSettings.svelte';
  import Button from '../components/Button.svelte';
  import Confirm from '../components/Confirm.svelte';
  import Cover from '../components/Cover.svelte';
  import DependencyPlan from '../components/DependencyPlan.svelte';
  import Empty from '../components/Empty.svelte';
  import LaunchDialog from '../components/LaunchDialog.svelte';
  import Loader from '../components/Loader.svelte';
  import Locked from '../components/Locked.svelte';
  import Menu, { type MenuItem } from '../components/Menu.svelte';
  import ModTable from '../components/ModTable.svelte';
  import Notice from '../components/Notice.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import ProfileDialog from '../components/ProfileDialog.svelte';
  import RemoveSnapshotDialog from '../components/RemoveSnapshotDialog.svelte';
  import StrategyBadges from '../components/StrategyBadges.svelte';
  import Tabs from '../components/Tabs.svelte';
  import Toggle from '../components/Toggle.svelte';
  import { backend } from '../lib/api';
  import type { Profile, Snapshot, SnapshotRemoved } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDateTime, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import {
    Check,
    Files,
    Gamepad,
    History,
    Layers,
    Play,
    Plus,
    Power,
    Save,
    Settings,
    Upload,
    User,
    X,
  } from '../lib/icons';
  import { go, href, router } from '../lib/router.svelte';
  import ProfileSettings from '../components/ProfileSettings.svelte';

  let creating = $state(false);
  let launching = $state(false);
  let removing = $state<Profile | null>(null);
  let removingSnapshot = $state<{ profileId: Profile['id']; snapshot: Snapshot } | null>(null);
  let removedSnapshot = $state<{ profileId: Profile['id']; result: SnapshotRemoved } | null>(null);
  let tab = $state<'mods' | 'settings' | 'history'>('mods');

  const selected = $derived(
    app.profiles.find((p) => p.id === router.route.id) ?? app.active ?? app.profiles[0],
  );
  const installation = $derived(app.installations.find((i) => i.id === selected?.installationId));

  async function clone(profile: Profile) {
    const taken = new Set(app.profiles.map((p) => p.name));
    let name = t.profiles.cloneName(profile.name);
    while (taken.has(name)) name = t.profiles.cloneName(name);
    const result = await app.act(
      () => backend.cloneProfile(profile.id, name),
      t.profiles.created(name),
    );
    if (result) go('profiles', result.value);
  }

  async function remove(profile: Profile) {
    const result = await app.act(
      () => backend.removeProfile(profile.id),
      t.profiles.removed(profile.name),
    );
    if (result && router.route.id === profile.id) go('profiles');
  }

  function askRemove(profile: Profile) {
    const reason = app.lockReason(profile.id);
    if (reason) app.notify(reason, 'error');
    else removing = profile;
  }

  const actions = (profile: Profile): MenuItem[] => [
    ...(profile.id === app.activeId
      ? []
      : [
          {
            label: t.profiles.makeActive,
            icon: Power,
            run: () => void app.act(() => backend.setActiveProfile(profile.id), app.changed()),
          },
        ]),
    { label: t.profiles.clone, icon: Files, run: () => void clone(profile) },
    { label: t.profiles.compare, feature: 'compare' },
    { label: t.profiles.export, feature: 'packs' },
    { label: t.profiles.remove, icon: X, danger: true, run: () => askRemove(profile) },
  ];
</script>

<div class="page">
  <PageHeader title={t.nav.profiles} subtitle={t.profiles.subtitle}>
    <Button feature="packs">{t.profiles.import}</Button>
    <Button variant="primary" icon={Plus} onclick={() => (creating = true)}>
      {t.profiles.create}
    </Button>
  </PageHeader>

  {#if !selected}
    <div class="card">
      <Empty icon={User} title={t.profiles.emptyTitle} body={t.profiles.emptyBody}>
        <Button variant="primary" icon={Plus} onclick={() => (creating = true)}>
          {t.profiles.create}
        </Button>
      </Empty>
    </div>
  {:else}
    <div class="split">
      <ul class="list" aria-label={t.profiles.list}>
        {#each app.profiles as profile (profile.id)}
          <li>
            <a
              class="item card"
              href={href('profiles', profile.id)}
              aria-current={profile.id === selected.id ? 'true' : undefined}
            >
              <span class="art"><Cover cover={profile.cover} /></span>
              <strong class="clamp" title={profile.name}>{profile.name}</strong>
              <span class="row spread">
                <span class="row small count">
                  <Layers size={17} />{t.common.nMods(profile.mods.length)}
                </span>
                {#if profile.id === app.activeId}
                  <Badge tone="ok" icon={Check}>{t.profiles.active}</Badge>
                {/if}
              </span>
            </a>
            <div class="menu">
              <Menu label={t.common.actionsFor(profile.name)} items={actions(profile)} />
            </div>
          </li>
        {/each}
      </ul>

      <section class="detail card">
        <div class="banner">
          <div class="cover"><Cover cover={selected.cover} wide /></div>
          <div class="title grow">
            {#if selected.overhaul}
              <div class="row badges"><StrategyBadges base={selected.overhaul} /></div>
            {/if}
            <h2 class="clamp" title={selected.name}>{selected.name}</h2>
            <p class="row wrap small">
              <span><Layers size={16} />{t.common.nMods(selected.mods.length)}</span>
              <span><Gamepad size={16} />{installation?.name}</span>
              <span>
                <History size={16} />{t.profiles.updated(formatDateTime(selected.updatedAt))}
              </span>
            </p>
          </div>
          {const session = $derived(
            app.sessions.find((s) => s.installationId === selected.installationId),
          )}
          <Button
            variant="primary"
            icon={Play}
            disabled={!!session}
            onclick={() => (launching = true)}
          >
            {session ? t.home.playing : t.home.play}
          </Button>
          <Button icon={Upload} feature="packs">{t.profiles.export}</Button>
        </div>
        <Tabs
          label={selected.name}
          panel="profile-panel"
          bind:value={tab}
          tabs={[
            {
              value: 'mods',
              label: selected.overhaul ? t.profiles.addons : t.profiles.tabs.mods,
              icon: Layers,
            },
            { value: 'settings', label: t.profiles.tabs.settings, icon: Settings },
            { value: 'history', label: t.profiles.tabs.history, icon: History },
          ]}
        />
        <div id="profile-panel" role="tabpanel" aria-label={t.profiles.tabs[tab]} class="panel">
          {#key selected.id}
            {#if tab === 'mods'}
              {#if selected.overhaul}<BaseRow base={selected.overhaul} status={false} />{/if}
              {#if selected.mods.length}
                <div class="table">
                  <Locked profileId={selected.id}><ModTable profile={selected} /></Locked>
                </div>
                <DependencyPlan profile={selected} />
              {:else}
                <Empty
                  icon={Layers}
                  title={selected.overhaul ? t.overhaul.noAddons : t.mods.emptyProfile}
                  body={selected.overhaul ? t.overhaul.noAddonsBody : t.mods.emptyProfileBody}
                >
                  {#if selected.overhaul}
                    <Button icon={Layers} href={href('mods')}>{t.nav.mods}</Button>
                  {:else}
                    <Button icon={Plus} href={href('browse')}>{t.mods.add}</Button>
                  {/if}
                </Empty>
              {/if}
            {:else if tab === 'settings'}
              <Locked profileId={selected.id}><ProfileSettings profile={selected} /></Locked>
              {#if selected.overhaul}
                <Loader load={() => backend.getOverhaul(selected.id)} rows={3}>
                  {#snippet children(manifest)}
                    {#if manifest}
                      <Locked profileId={selected.id} quiet>
                        <BuildSettings profileId={selected.id} {manifest} />
                      </Locked>
                    {:else}<Notice>{t.overhaul.noManifest}</Notice>{/if}
                  {/snippet}
                </Loader>
              {/if}
            {:else}
              <Notice>{t.profiles.historyHint}</Notice>
              {#if removedSnapshot?.profileId === selected.id}
                <Notice>
                  {#if removedSnapshot.result.freedVersions.length}
                    <strong>
                      {t.profiles.snapshotFreedTitle(formatSize(removedSnapshot.result.freedBytes))}
                    </strong>
                    <ul class="freed">
                      {#each removedSnapshot.result.freedVersions as v (v.versionId)}
                        <li>
                          <a href={href('mods', v.modId)}>{v.name}</a>, {v.label} — {formatSize(
                            v.sizeBytes,
                          )}
                        </li>
                      {/each}
                    </ul>
                    <p class="small">{t.profiles.snapshotFreedHint}</p>
                  {:else}
                    <p>{t.profiles.snapshotRemovedNoFreed}</p>
                  {/if}
                </Notice>
              {/if}
              <ol class="history">
                {#each selected.history as snapshot (snapshot.id)}
                  <li class="row wrap">
                    <span class="grow">
                      <span class="row wrap snap-head">
                        <strong>
                          {snapshot.reason
                            ? t.profiles.reasons[snapshot.reason]
                            : t.profiles.snapshot}
                        </strong>
                        {#if snapshot.current}
                          <Badge tone="ok" icon={Check}>{t.profiles.currentSnapshot}</Badge>
                        {/if}
                      </span>
                      <span class="small muted">
                        {formatDateTime(snapshot.createdAt)}, {t.common.nMods(snapshot.modCount)}
                      </span>
                    </span>
                    <div class="row wrap snap-actions">
                      <Button
                        small
                        icon={History}
                        feature="rollback"
                        onclick={() =>
                          (app.changing = {
                            profileId: selected.id,
                            change: { kind: 'rollback', snapshotId: snapshot.id, modId: null },
                          })}
                      >
                        {t.profiles.rollback}
                      </Button>
                      <Button
                        small
                        variant="danger"
                        feature="snapshotRemoval"
                        label={t.profiles.removeSnapshotOpen(
                          formatDateTime(snapshot.createdAt),
                          snapshot.current,
                        )}
                        onclick={() => (removingSnapshot = { profileId: selected.id, snapshot })}
                      >
                        {t.removal.short}
                      </Button>
                    </div>
                  </li>
                {:else}<li class="muted">{t.profiles.noHistory}</li>{/each}
              </ol>
            {/if}
          {/key}
        </div>
        <div class="save row">
          <span class="muted"><Save size={26} strokeWidth={1.5} /></span>
          <div class="grow">
            {#if selected.overhaul}
              <h3>{t.overhaul.saveTitle}</h3>
              <p class="small warning">{t.overhaul.saveClosed}</p>
            {:else}
              <h3>{t.profiles.separateSave}</h3>
              <p class="small {selected.separateSave ? 'muted' : 'warning'}">
                {selected.separateSave ? t.profiles.separateSaveHint : t.profiles.saveOffWarning}
              </p>
            {/if}
          </div>
          {#if selected.overhaul}
            <Button small href={href('doctor', selected.id)}>{t.overhaul.why}</Button>
          {:else}<Locked profileId={selected.id} quiet>
              <Toggle
                kind="switch"
                checked={selected.separateSave}
                label={t.profiles.separateSave}
                onchange={(separateSave) =>
                  app.act(
                    () => backend.updateProfile(selected.id, { separateSave }),
                    app.changed(),
                  )}
              />
            </Locked>{/if}
        </div>
      </section>
    </div>
  {/if}
</div>

{#if creating}<ProfileDialog onclose={() => (creating = false)} />{/if}
{#if launching && selected}
  <LaunchDialog profile={selected} onclose={() => (launching = false)} />
{/if}
{#if removing}
  {const profile = $derived(removing)}
  <Confirm
    title={t.profiles.removeTitle(profile.name)}
    body={t.profiles.removeBody}
    action={t.common.delete}
    onconfirm={() => remove(profile)}
    onclose={() => (removing = null)}
  />
{/if}
{#if removingSnapshot}
  <RemoveSnapshotDialog
    profileId={removingSnapshot.profileId}
    snapshot={removingSnapshot.snapshot}
    onremoved={(result) => (removedSnapshot = { profileId: removingSnapshot!.profileId, result })}
    onclose={() => (removingSnapshot = null)}
  />
{/if}

<style>
  .page {
    display: flex;
    flex-direction: column;
    gap: var(--s4);
    min-height: 100%;
  }
  .split {
    display: grid;
    grid-template-columns: 340px minmax(0, 1fr);
    gap: 20px;
    flex: 1;
  }
  .list {
    display: grid;
    align-content: start;
    gap: 12px;
  }
  .list li {
    position: relative;
  }
  .item {
    position: relative;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    gap: 6px;
    height: 150px;
    padding: 14px 16px;
    overflow: hidden;
  }
  .item > :not(.art) {
    position: relative;
  }
  .item:hover {
    border-color: var(--line-strong);
  }
  .item[aria-current] {
    border-color: var(--gold);
    box-shadow: 0 0 0 1px var(--gold);
  }
  .item strong {
    padding-right: 30px;
    color: var(--title);
    font: 600 23px/1.2 var(--serif);
  }
  .art,
  .cover {
    position: absolute;
    inset: 0;
  }
  .art::after,
  .cover::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(#0d111300 20%, #0d1113e0);
  }
  .count {
    gap: 8px;
  }
  .menu {
    position: absolute;
    top: 8px;
    right: 8px;
  }
  .detail {
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow: hidden;
  }
  .banner {
    position: relative;
    display: flex;
    align-items: flex-end;
    gap: var(--s3);
    min-height: 158px;
    padding: 18px 22px 12px;
  }
  .banner > :global(:not(.cover)) {
    position: relative;
  }
  .cover::after {
    background: linear-gradient(#0d111322, #171c1f 96%);
  }
  .title h2 {
    font-size: calc(var(--fs-display) - 6px);
  }
  .title p {
    gap: 4px 20px;
    margin-top: 8px;
  }
  .title p span {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }
  .badges {
    gap: var(--s2);
    margin-bottom: 6px;
  }
  .panel {
    display: grid;
    align-content: start;
    gap: var(--s4);
    flex: 1;
    padding: 18px;
  }
  .table {
    border: 1px solid var(--line);
    border-radius: var(--r-card);
  }
  .history li {
    gap: var(--s3);
    min-height: 66px;
    padding: var(--s2) 0;
    border-bottom: 1px solid var(--line);
  }
  .history strong {
    display: block;
    font-weight: 600;
  }
  .snap-head {
    gap: var(--s2);
  }
  .snap-actions {
    gap: var(--s2);
  }
  .freed li {
    padding: 2px 0;
  }
  .freed a {
    color: var(--gold-bright);
  }
  .save {
    gap: var(--s4);
    margin: 0 20px;
    padding: 16px 4px;
    border-top: 1px solid var(--line);
  }
  .save > .muted {
    display: grid;
  }
  @media (max-width: 1400px) {
    .split {
      grid-template-columns: 262px minmax(0, 1fr);
      gap: 14px;
    }
    .item {
      height: 122px;
      padding: 10px 13px;
    }
    .item strong {
      font-size: 19px;
    }
    .banner {
      min-height: 124px;
      padding: 12px 16px 10px;
    }
    .panel {
      padding: 14px;
    }
  }
</style>
