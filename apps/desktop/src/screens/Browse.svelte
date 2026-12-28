<script lang="ts">
  import { untrack } from 'svelte';
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Cover from '../components/Cover.svelte';
  import Empty from '../components/Empty.svelte';
  import InstallDialog from '../components/InstallDialog.svelte';
  import Notice from '../components/Notice.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Select from '../components/Select.svelte';
  import Tabs from '../components/Tabs.svelte';
  import ImportDialog from '../components/ImportDialog.svelte';
  import { backend } from '../lib/api';
  import type { Category, Id, Mod, ModSource } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatCount, formatDate, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import {
    Calendar,
    Download,
    Folder,
    FolderOpen,
    GitBranch,
    HardDrive,
    Layers,
    Puzzle,
    Search,
    Upload,
  } from '../lib/icons';
  import { href } from '../lib/router.svelte';

  // Без каталога полезна только вкладка с архивами.
  let source = $state<ModSource>(untrack(() => (app.info?.demo ? 'nexus' : 'local')));
  let category = $state<Category | 'all'>('all');
  let gameVersion = $state('all');
  let sort = $state<keyof typeof t.browse.sorts>('popular');
  let installing = $state<Mod | null>(null);
  let archive = $state<Id | null>(null);
  let picking = $state(false);

  async function pickOverhaul(folder: boolean) {
    picking = true;
    await app.pickOverhaul(folder);
    picking = false;
  }

  async function pick(folder: boolean) {
    picking = true;
    try {
      archive = await backend.pickArchive(folder);
    } catch (e) {
      app.fail(e);
    }
    picking = false;
  }

  const categories = Object.keys(t.categories) as Category[];
  const versions = $derived(
    [...new Set(app.mods.flatMap((m) => m.gameVersion ?? []))].sort().reverse(),
  );
  const order: Record<typeof sort, (a: Mod, b: Mod) => number> = {
    popular: (a, b) => (b.downloads ?? 0) - (a.downloads ?? 0),
    updated: (a, b) => b.updatedAt.localeCompare(a.updatedAt),
    name: (a, b) => a.name.localeCompare(b.name),
  };
  const found = $derived(
    app.mods
      .filter(
        (m) =>
          m.source === source &&
          (category === 'all' || m.categories.includes(category)) &&
          (gameVersion === 'all' || m.gameVersion === gameVersion),
      )
      .sort(order[sort]),
  );

  function reset() {
    category = 'all';
    gameVersion = 'all';
  }
</script>

<div class="stack">
  <PageHeader title={t.nav.browse} />
  <div class="row sources">
    <Tabs
      label={t.common.source}
      segmented
      panel="catalog"
      bind:value={source}
      tabs={[
        { value: 'nexus', label: t.sources.nexus, icon: Puzzle },
        { value: 'github', label: t.sources.github, icon: GitBranch },
        { value: 'local', label: t.browse.localTab, icon: Folder },
      ]}
    />
    {#if app.info?.demo && source !== 'local' && !app.can(source)}
      <div class="grow">
        <Notice tone="locked">
          {source === 'nexus' ? t.browse.lockedNexus : t.browse.lockedGithub}
        </Notice>
      </div>
    {/if}
  </div>

  <div id="catalog" role="tabpanel" aria-label={t.sources[source]} class="stack">
    {#if source === 'local'}
      <section class="drop">
        <Empty icon={Upload} title={t.browse.localTitle} body={t.browse.localBody}>
          <Button
            variant="primary"
            icon={FolderOpen}
            feature="install"
            disabled={picking}
            onclick={() => pick(false)}
          >
            {t.browse.pick}
          </Button>
          <Button
            icon={Folder}
            feature="folderImport"
            disabled={picking}
            onclick={() => pick(true)}
          >
            {t.browse.pickFolder}
          </Button>
        </Empty>
      </section>
      <section class="card big row wrap">
        <Layers size={34} strokeWidth={1.5} class="gold" aria-hidden="true" />
        <div class="grow">
          <h2>{t.overhaul.cardTitle}</h2>
          <p class="muted">{t.overhaul.cardBody}</p>
        </div>
        <Button
          icon={FolderOpen}
          feature="install"
          disabled={picking}
          onclick={() => pickOverhaul(false)}
        >
          {t.overhaul.pickZip}
        </Button>
        <Button
          icon={Folder}
          feature="install"
          disabled={picking}
          onclick={() => pickOverhaul(true)}
        >
          {t.overhaul.pickFolder}
        </Button>
      </section>
    {:else if !app.info?.demo && !app.can(source)}
      <section class="card">
        <Empty icon={Puzzle} title={t.browse.noCatalog} body={t.browse.noCatalogBody}>
          <Button feature={source}>{t.settings.connect}</Button>
        </Empty>
      </section>
    {:else}
      <div class="filters">
        <div class="row wrap chips" role="group" aria-label={t.browse.category}>
          <span class="small muted">{t.browse.category}</span>
          <button aria-pressed={category === 'all'} onclick={() => (category = 'all')}>
            {t.common.all}
          </button>
          {#each categories as c (c)}
            <button aria-pressed={category === c} onclick={() => (category = c)}>
              {t.categories[c]}
            </button>
          {/each}
        </div>
        <Select
          label={t.browse.gameVersion}
          inline
          bind:value={gameVersion}
          options={[
            { value: 'all', label: t.browse.anyVersion },
            ...versions.map((v) => ({ value: v, label: v })),
          ]}
        />
      </div>
      <div class="row spread bar">
        <p class="muted" aria-live="polite">{t.browse.found(found.length)}</p>
        <Select
          label={t.browse.sort}
          inline
          bind:value={sort}
          options={Object.entries(t.browse.sorts).map(([value, label]) => ({
            value: value as typeof sort,
            label,
          }))}
        />
      </div>

      {#if found.length}
        <ul class="grid">
          {#each found as mod (mod.id)}
            <li class="card mod">
              <a class="art" href={href('browse', mod.id)} aria-label={t.browse.details(mod.name)}>
                <Cover cover={mod.cover} />
                <span class="compat">
                  <Badge
                    tone={mod.compatibility === 'compatible'
                      ? 'ok'
                      : mod.compatibility === 'partial'
                        ? 'warning'
                        : 'neutral'}
                  >
                    {t.compatibility[mod.compatibility]} ({mod.gameVersion})
                  </Badge>
                </span>
              </a>
              <div class="body">
                <h2 class="clip" title={mod.name}>{mod.name}</h2>
                <p class="small muted clamp">{mod.summary}</p>
                <div class="row wrap tags">
                  {#each mod.categories as c (c)}<Badge>{t.categories[c]}</Badge>{/each}
                </div>
                <div class="row small muted meta">
                  {#if mod.downloads !== null}
                    <span title={t.browse.downloads}>
                      <Download size={15} />{formatCount(mod.downloads)}
                    </span>
                  {/if}
                  {#if mod.sizeBytes !== null}
                    <span title={t.browse.size}>
                      <HardDrive size={15} />{formatSize(mod.sizeBytes)}
                    </span>
                  {/if}
                  <span title={t.browse.updated(formatDate(mod.updatedAt))}>
                    <Calendar size={15} />{formatDate(mod.updatedAt)}
                  </span>
                </div>
                <Button variant="primary" icon={Download} onclick={() => (installing = mod)}>
                  {t.browse.install}
                </Button>
              </div>
            </li>
          {/each}
        </ul>
      {:else}
        <Empty icon={Search} title={t.browse.emptyTitle} body={t.browse.emptyBody}>
          <Button onclick={reset}>{t.browse.reset}</Button>
        </Empty>
      {/if}
    {/if}
  </div>
</div>

{#if archive}
  <ImportDialog
    id={archive}
    onclose={() => (archive = null)}
    onfolder={() => {
      archive = null;
      void pick(true);
    }}
  />
{/if}
{#if installing}<InstallDialog mod={installing} onclose={() => (installing = null)} />{/if}

<style>
  .big {
    gap: var(--s4);
    padding: 20px 24px;
  }
  .big .grow {
    flex-basis: 320px;
  }
  .sources {
    gap: var(--s4);
  }
  .drop {
    border: 1px dashed var(--line-strong);
    border-radius: var(--r-card);
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s3) var(--s5);
    padding-bottom: var(--s3);
    border-bottom: 1px solid var(--line);
  }
  .chips {
    gap: var(--s2);
  }
  .chips span {
    margin-right: 6px;
  }
  .chips button {
    min-height: 36px;
    padding: 0 15px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-badge);
    background: #151a1d;
    font-size: var(--fs-small);
  }
  .chips button:hover {
    background: var(--surface-3);
  }
  .chips button[aria-pressed='true'] {
    background: var(--gold);
    border-color: var(--gold-bright);
    color: var(--gold-ink);
    font-weight: 600;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--s4);
  }
  .mod {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .mod:hover {
    border-color: var(--line-strong);
  }
  .art {
    position: relative;
    display: block;
    height: 112px;
  }
  .art::after {
    content: '';
    position: absolute;
    inset: 40% 0 0;
    background: linear-gradient(transparent, var(--surface-2));
  }
  .art:focus-visible {
    outline-offset: -3px;
  }
  .compat {
    position: absolute;
    z-index: 1;
    top: 9px;
    left: 9px;
  }
  .body {
    display: grid;
    grid-template-rows: auto 1fr auto auto auto;
    flex: 1;
    gap: 7px;
    padding: 4px 15px 13px;
  }
  .tags {
    gap: 6px;
  }
  .meta {
    flex-wrap: wrap;
    gap: 4px 16px;
  }
  .meta span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
  }
</style>
