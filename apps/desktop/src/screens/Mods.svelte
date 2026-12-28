<script lang="ts">
  import Button from '../components/Button.svelte';
  import Cover from '../components/Cover.svelte';
  import Empty from '../components/Empty.svelte';
  import Loader from '../components/Loader.svelte';
  import Locked from '../components/Locked.svelte';
  import ModTable from '../components/ModTable.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Select from '../components/Select.svelte';
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { Id, Profile } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Layers, Plus, Search } from '../lib/icons';
  import { href } from '../lib/router.svelte';

  type Filter = keyof typeof t.mods.filters;
  let profileId = $state(untrack(() => app.activeId ?? ''));
  let query = $state('');
  let filter = $state<Filter>('all');

  const profile = $derived(app.profiles.find((p) => p.id === profileId));
  const installed = $derived(app.mods.filter((m) => m.installed));
  const matches = (name: string) =>
    name.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase());
  const outside = $derived(
    filter === 'all'
      ? installed.filter((m) => matches(m.name) && !profile?.mods.some((p) => p.modId === m.id))
      : [],
  );

  const load = async () => {
    const checks = profileId ? await backend.analyzeProfile(profileId) : [];
    const conflicts = checks.find((c) => c.id === 'conflicts')?.issues ?? [];
    return new Set(conflicts.filter((i) => i.severity !== 'info').flatMap((i) => i.modIds));
  };

  function filtered(p: Profile, conflicts: Set<Id>) {
    if (filter === 'all' && !query.trim()) return undefined;
    return new Set(
      p.mods
        .filter(
          (m) =>
            matches(app.mod(m.modId)?.name ?? '') &&
            (filter === 'all' ||
              (filter === 'conflicts'
                ? conflicts.has(m.modId)
                : m.enabled === (filter === 'enabled'))),
        )
        .map((m) => m.modId),
    );
  }
</script>

<div class="stack">
  <PageHeader title={t.nav.mods} subtitle={t.mods.subtitle}>
    <Button variant="primary" icon={Plus} href={href('browse')}>{t.mods.add}</Button>
  </PageHeader>

  {#if !installed.length}
    <div class="card">
      <Empty icon={Layers} title={t.mods.emptyTitle} body={t.mods.emptyBody}>
        <Button variant="primary" icon={Plus} href={href('browse')}>{t.mods.add}</Button>
      </Empty>
    </div>
  {:else}
    <div class="bar">
      <label class="search">
        <span class="sr-only">{t.mods.filter}</span>
        <Search size={18} />
        <input class="input" type="search" placeholder={t.mods.filter} bind:value={query} />
      </label>
      <Select
        label={t.mods.show}
        inline
        bind:value={filter}
        options={Object.entries(t.mods.filters).map(([value, label]) => ({
          value: value as Filter,
          label,
        }))}
      />
      <Select
        label={t.mods.profile}
        inline
        bind:value={profileId}
        options={app.profiles.map((p) => ({ value: p.id, label: p.name }))}
      />
    </div>

    {#if profile}
      {#key profile.id}
        <Loader {load}>
          {#snippet children(conflicts)}
            {const visible = $derived(filtered(profile, conflicts))}
            <section class="card">
              {#if !profile.mods.length}
                <Empty icon={Layers} title={t.mods.emptyProfile} body={t.mods.emptyProfileBody} />
              {:else if visible && !visible.size}
                <Empty icon={Search} title={t.mods.emptyFilter} body={t.mods.emptyFilterBody}>
                  <Button
                    onclick={() => {
                      query = '';
                      filter = 'all';
                    }}
                  >
                    {t.browse.reset}
                  </Button>
                </Empty>
              {:else}
                <Locked profileId={profile.id}>
                  <ModTable {profile} {visible} {conflicts} detailed />
                </Locked>
              {/if}
            </section>
            {#if profile.mods.length > 1}
              <p class="small muted">{visible ? t.mods.orderFiltered : t.mods.orderHint}</p>
            {/if}
          {/snippet}
        </Loader>
      {/key}
    {/if}

    {#if outside.length}
      <h2>{t.mods.notInProfile}</h2>
      <ul class="outside">
        {#each outside as mod (mod.id)}
          <li class="card row">
            <span class="thumb"><Cover cover={mod.cover} thumb /></span>
            <span class="grow">
              <a class="clamp" href={href('mods', mod.id)}>{mod.name}</a>
              <span class="small muted">{t.sources[mod.source]}, {mod.version}</span>
            </span>
            <Button
              small
              icon={Plus}
              disabled={!profile || !!app.sessionOf(profile.id)}
              onclick={() =>
                app.act(
                  () => backend.setProfileMod(profileId, mod.id, mod.versions[0].id),
                  app.changed(),
                )}
            >
              {t.mods.addToProfile}
            </Button>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
</div>

<style>
  .bar {
    display: grid;
    grid-template-columns: minmax(200px, 1fr) auto minmax(260px, auto);
    gap: var(--s5);
    align-items: center;
  }
  .search {
    position: relative;
  }
  .search :global(svg) {
    position: absolute;
    top: 50%;
    left: 13px;
    translate: 0 -50%;
    color: var(--text-2);
  }
  .search input {
    height: 40px;
    padding-left: 42px;
  }
  .outside {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(460px, 1fr));
    gap: var(--s3);
  }
  .outside li {
    padding: 10px 14px 10px 10px;
  }
  .outside a {
    padding-block: 3px;
    font-weight: 600;
  }
  .outside a:hover {
    color: var(--gold-bright);
  }
  .thumb {
    width: 48px;
    height: 48px;
    flex: none;
  }
</style>
