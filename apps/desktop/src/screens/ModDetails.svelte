<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Cover from '../components/Cover.svelte';
  import Empty from '../components/Empty.svelte';
  import Loader from '../components/Loader.svelte';
  import Locked from '../components/Locked.svelte';
  import ModVersions from '../components/ModVersions.svelte';
  import ModPurpose from '../components/ModPurpose.svelte';
  import InstallDialog from '../components/InstallDialog.svelte';
  import Toggle from '../components/Toggle.svelte';
  import { backend } from '../lib/api';
  import type { Id } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDate, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { Download, FileText, Puzzle, Settings, X } from '../lib/icons';
  import { href } from '../lib/router.svelte';

  let { id }: { id: Id } = $props();
  let installing = $state(false);

  const mod = $derived(app.mod(id));
  const users = $derived(app.profiles.filter((p) => p.mods.some((m) => m.modId === id)));
  const builds = $derived(app.profiles.filter((p) => p.overhaul?.modId === id));

  /** Открывает окно с разницей. Предлагается самая новая из остальных версий. */
  function change(profileId: Id, current: Id | undefined) {
    const other = mod?.versions.find((v) => v.id !== current);
    if (other)
      app.changing = { profileId, change: { kind: 'set', modId: id, versionId: other.id } };
  }
</script>

{#snippet switcher(profileId: Id, current: Id | undefined)}
  {#if mod && mod.versions.length > 1}
    <Button
      small
      label={t.mod.versionIn(app.nameOf(profileId))}
      onclick={() => change(profileId, current)}
    >
      {t.versions.open}
    </Button>
  {/if}
{/snippet}

{#if !mod}
  <Empty icon={Puzzle} title={t.mod.notFound} body={t.mod.notFoundBody}>
    <Button href={href('mods')}>{t.nav.mods}</Button>
  </Empty>
{:else}
  <div class="stack">
    <section class="hero card">
      <div class="art"><Cover cover={mod.cover} wide /></div>
      <div class="copy">
        <h1 class="clamp" title={mod.name}>{mod.name}</h1>
        <p>{mod.summary}</p>
        <div class="row wrap">
          <Badge
            tone={mod.compatibility === 'compatible'
              ? 'ok'
              : mod.compatibility === 'partial'
                ? 'warning'
                : 'neutral'}
          >
            {t.compatibility[mod.compatibility]}
          </Badge>
          {#if mod.kind !== 'unknown'}<Badge>{t.kinds[mod.kind]}</Badge>{/if}
          {#each mod.categories as c (c)}<Badge>{t.categories[c]}</Badge>{/each}
        </div>
      </div>
    </section>
    <div class="row wrap">
      {#if mod.source !== 'local'}
        <Button variant="primary" icon={Download} onclick={() => (installing = true)}>
          {t.browse.install}
        </Button>
      {/if}
      {#if mod.installed}
        <Button icon={Settings} feature="modConfig">{t.mod.config}</Button>
      {/if}
    </div>

    <div class="columns">
      <div class="stack">
        <section class="card pad stack">
          <h2>{t.mod.about}</h2>
          <p class="about">{mod.description}</p>
        </section>
        <section class="card pad stack">
          {#key mod.versions[0].id}
            <Loader load={() => backend.listModFiles(mod.versions[0].id)} rows={2}>
              {#snippet children(files)}
                <h2>{t.mod.files(files.total)}, {formatSize(files.sizeBytes)}</h2>
                <ul>
                  {#each files.paths as file (file)}
                    <li class="row line">
                      <FileText size={17} class="muted" /><code>{file}</code>
                    </li>
                  {/each}
                </ul>
                {#if files.total > files.paths.length}
                  <p class="muted">{t.install.more(files.total - files.paths.length)}</p>
                {/if}
              {/snippet}
            </Loader>
          {/key}
        </section>
      </div>
      <div class="stack">
        <section class="card pad">
          <dl>
            <dt>{t.common.version}</dt>
            <dd class="selectable">{mod.version}</dd>
            <dt>{t.mod.forGame}</dt>
            <dd>{mod.gameVersion ?? t.common.unknown}</dd>
            <dt>{t.common.author}</dt>
            <dd>{mod.author ?? t.common.unknown}</dd>
            <dt>{t.common.source}</dt>
            <dd>{t.sources[mod.source]}</dd>
            <dt>{t.mod.updated}</dt>
            <dd>{formatDate(mod.updatedAt)}</dd>
          </dl>
        </section>
        {#if mod.installed}
          {#key mod.id}
            <ModVersions {mod} />
            <ModPurpose {mod} />
          {/key}
        {/if}
        <section class="card pad stack">
          <h2>{t.mod.dependencies}</h2>
          {#each mod.dependencies as d (d.name)}
            {const present = $derived(!!d.modId && !!app.mod(d.modId)?.installed)}
            <div class="row wrap">
              <span class="grow dep">{d.name}</span>
              <Badge>{t.mod.relation[d.relation]}</Badge>
              <Badge tone={present ? 'ok' : 'warning'}>
                {present ? t.mod.present : t.mod.absent}
              </Badge>
            </div>
          {:else}<p class="muted">{t.install.noDependencies}</p>{/each}
        </section>
        <section class="card pad stack">
          <h2>{t.mod.usedIn}</h2>
          {#each builds as profile (profile.id)}
            <div class="row wrap">
              <a class="grow clip link" href={href('profiles', profile.id)}>{profile.name}</a>
              <Badge>{t.overhaul.base}</Badge>
              <span class="small muted">
                {mod.versions.find((v) => v.id === profile.overhaul?.versionId)?.label}
              </span>
              {@render switcher(profile.id, profile.overhaul?.versionId)}
            </div>
          {/each}
          {#each users as profile (profile.id)}
            <Locked profileId={profile.id}>
              <div class="row">
                <a class="grow clip link" href={href('profiles', profile.id)}>{profile.name}</a>
                <Toggle
                  kind="switch"
                  checked={profile.mods.find((m) => m.modId === id)?.enabled ?? false}
                  label="{t.mods.toggle(mod.name)}: {profile.name}"
                  onchange={(on) =>
                    app.act(() => backend.setModEnabled(profile.id, id, on), app.changed())}
                />
                <Button
                  variant="ghost"
                  small
                  icon={X}
                  label={t.mod.leave(profile.name)}
                  onclick={() =>
                    app.act(
                      () => backend.removeProfileMod(profile.id, id),
                      t.mod.left(profile.name),
                    )}
                />
              </div>
              {const current = $derived(profile.mods.find((m) => m.modId === id)?.versionId)}
              <div class="row wrap">
                <span class="grow small muted">
                  {t.common.version}: {mod.versions.find((v) => v.id === current)?.label}
                </span>
                {@render switcher(profile.id, current)}
              </div>
            </Locked>
          {:else}{#if !builds.length}<p class="muted">{t.mod.unused}</p>{/if}{/each}
        </section>
      </div>
    </div>
  </div>

  {#if installing}<InstallDialog {mod} onclose={() => (installing = false)} />{/if}
{/if}

<style>
  .hero {
    position: relative;
    display: flex;
    align-items: flex-end;
    min-height: 220px;
    overflow: hidden;
  }
  .art {
    position: absolute;
    inset: 0;
  }
  .art::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(90deg, #0d1113ee 10%, #0d111399 50%, #0d111322);
  }
  .copy {
    position: relative;
    display: grid;
    gap: var(--s3);
    max-width: 860px;
    padding: 24px 32px;
  }
  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1.5fr) minmax(0, 1fr);
    gap: var(--s4);
  }
  .pad {
    padding: 18px 20px;
  }
  .dep {
    flex-basis: 170px;
  }
  .about {
    max-width: 70ch;
  }
  .line {
    min-height: 40px;
    border-top: 1px solid var(--line);
  }
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 10px var(--s5);
  }
  dt {
    color: var(--text-2);
  }
  dd {
    text-align: right;
    overflow-wrap: anywhere;
  }
</style>
