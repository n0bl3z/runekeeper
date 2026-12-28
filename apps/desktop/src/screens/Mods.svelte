<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import BaseRow from '../components/BaseRow.svelte';
  import Button from '../components/Button.svelte';
  import Cover from '../components/Cover.svelte';
  import Empty from '../components/Empty.svelte';
  import Leftovers from '../components/Leftovers.svelte';
  import Loader from '../components/Loader.svelte';
  import Locked from '../components/Locked.svelte';
  import Menu from '../components/Menu.svelte';
  import ModTable from '../components/ModTable.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Select from '../components/Select.svelte';
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { Id, OnProgress, Profile } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { FileText, Folder, FolderOpen, Layers, Plus, Search } from '../lib/icons';
  import { href } from '../lib/router.svelte';

  type Filter = keyof typeof t.mods.filters;
  let profileId = $state(untrack(() => app.activeId ?? ''));
  let query = $state('');
  let filter = $state<Filter>('all');

  const profile = $derived(app.profiles.find((p) => p.id === profileId));
  const installed = $derived(app.mods.filter((m) => m.installed));
  const matches = (name: string) =>
    name.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase());
  /** Большие моды показаны все: каждый из них может стать основой новой сборки. */
  const overhauls = $derived(filter === 'overhaul');
  const outside = $derived(
    installed.filter(
      (m) =>
        matches(m.name) &&
        (overhauls
          ? m.kind === 'overhaul'
          : filter === 'all' &&
            m.id !== profile?.overhaul?.modId &&
            !profile?.mods.some((p) => p.modId === m.id)),
    ),
  );

  const load = async (onprogress: OnProgress) => {
    const checks = profileId ? await backend.analyzeProfile(profileId, onprogress) : [];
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
    <Menu
      text={t.overhaul.open}
      label={t.overhaul.open}
      icon={Layers}
      items={[
        { label: t.overhaul.pickZip, icon: FolderOpen, run: () => void app.pickOverhaul(false) },
        { label: t.overhaul.pickFolder, icon: Folder, run: () => void app.pickOverhaul(true) },
        {
          label: t.overhaul.recipe.open,
          icon: FileText,
          run: () => void app.pickRecipe().then((picked) => (app.recipe = picked)),
        },
      ]}
    />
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

    {#if profile && !overhauls}
      {#key profile.id}
        <Loader {load}>
          {#snippet children(conflicts)}
            {const visible = $derived(filtered(profile, conflicts))}
            <section class="card">
              {#if profile.overhaul && filter === 'all'}
                <div class="base"><BaseRow base={profile.overhaul} /></div>
              {/if}
              {#if !profile.mods.length}
                <Empty
                  icon={Layers}
                  title={profile.overhaul ? t.overhaul.noAddons : t.mods.emptyProfile}
                  body={profile.overhaul ? t.overhaul.noAddonsBody : t.mods.emptyProfileBody}
                />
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
      <h2>{overhauls ? t.overhaul.library : t.mods.notInProfile}</h2>
      <ul class="outside">
        {#each outside as mod (mod.id)}
          <li class="card row">
            <span class="thumb"><Cover cover={mod.cover} thumb /></span>
            <span class="grow">
              <a class="clamp" href={href('mods', mod.id)}>{mod.name}</a>
              <span class="small muted">{t.sources[mod.source]}, {mod.version}</span>
            </span>
            {#if mod.kind !== 'ordinary' && mod.kind !== 'unknown'}
              <Badge>{t.kinds[mod.kind]}</Badge>
            {/if}
            <span class={['row acts', { full: mod.kind === 'overhaul' }]}>
              {#if mod.kind === 'overhaul'}
                <Button small onclick={() => (app.building = mod)}>{app.buildLabel(mod.id)}</Button>
              {/if}
              <Button
                small
                icon={Plus}
                disabled={!profile || !!app.sessionOf(profile.id)}
                onclick={() => app.addMod(profileId, mod.id, mod.versions[0].id, app.changed())}
              >
                {t.mods.addToProfile}
              </Button>
            </span>
          </li>
        {/each}
      </ul>
    {:else if overhauls}
      <div class="card">
        <Empty icon={Layers} title={t.overhaul.libraryEmpty} body={t.overhaul.libraryEmptyBody} />
      </div>
    {/if}
  {/if}
  <Leftovers />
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
  .base {
    padding: var(--s3);
  }
  .outside {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(460px, 1fr));
    gap: var(--s3);
  }
  .outside li {
    flex-wrap: wrap;
    align-content: start;
    padding: 10px 14px 10px 10px;
  }
  .outside a {
    padding-block: 3px;
    font-weight: 600;
  }
  .outside a:hover {
    color: var(--gold-bright);
  }
  .acts {
    flex-wrap: wrap;
  }
  .acts.full {
    flex-basis: 100%;
  }
  .thumb {
    width: 48px;
    height: 48px;
    flex: none;
  }
</style>
