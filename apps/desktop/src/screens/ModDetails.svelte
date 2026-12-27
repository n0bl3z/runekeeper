<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Confirm from '../components/Confirm.svelte';
  import Cover from '../components/Cover.svelte';
  import Empty from '../components/Empty.svelte';
  import InstallDialog from '../components/InstallDialog.svelte';
  import Toggle from '../components/Toggle.svelte';
  import { backend } from '../lib/api';
  import type { Id } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { formatDate, formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { Download, FileText, Puzzle, Settings } from '../lib/icons';
  import { href } from '../lib/router.svelte';

  let { id }: { id: Id } = $props();
  let installing = $state(false);
  let removing = $state(false);

  const mod = $derived(app.mod(id));
  const users = $derived(app.profiles.filter((p) => p.mods.some((m) => m.modId === id)));
</script>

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
          {#each mod.categories as c (c)}<Badge>{t.categories[c]}</Badge>{/each}
        </div>
      </div>
    </section>
    <div class="row wrap">
      <Button variant="primary" icon={Download} onclick={() => (installing = true)}>
        {t.browse.install}
      </Button>
      {#if mod.installed}
        <Button icon={Settings} feature="modConfig">{t.mod.config}</Button>
        <Button variant="danger" onclick={() => (removing = true)}>{t.mod.remove}</Button>
      {/if}
    </div>

    <div class="columns">
      <div class="stack">
        <section class="card pad stack">
          <h2>{t.mod.about}</h2>
          <p class="about">{mod.description}</p>
        </section>
        <section class="card pad stack">
          <h2>{t.mod.files(mod.files.length)}</h2>
          <ul>
            {#each mod.files as file (file)}
              <li class="row line"><FileText size={17} class="muted" /><code>{file}</code></li>
            {/each}
          </ul>
        </section>
      </div>
      <div class="stack">
        <section class="card pad">
          <dl>
            <dt>{t.common.version}</dt>
            <dd class="selectable">{mod.version}</dd>
            <dt>{t.mod.forGame}</dt>
            <dd>{mod.gameVersion}</dd>
            <dt>{t.common.author}</dt>
            <dd>{mod.author}</dd>
            <dt>{t.common.source}</dt>
            <dd>{t.sources[mod.source]}</dd>
            <dt>{t.browse.size}</dt>
            <dd>{formatSize(mod.sizeBytes)}</dd>
            <dt>{t.mod.updated}</dt>
            <dd>{formatDate(mod.updatedAt)}</dd>
          </dl>
        </section>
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
          {#each users as profile (profile.id)}
            <div class="row">
              <a class="grow clip link" href={href('profiles', profile.id)}>{profile.name}</a>
              <Toggle
                kind="switch"
                checked={profile.mods.find((m) => m.modId === id)?.enabled ?? false}
                label="{t.mods.toggle(mod.name)}: {profile.name}"
                onchange={(on) =>
                  app.act(() => backend.setModEnabled(profile.id, id, on), t.common.demoChanged)}
              />
            </div>
          {:else}<p class="muted">{t.mod.unused}</p>{/each}
        </section>
      </div>
    </div>
  </div>

  {#if installing}<InstallDialog {mod} onclose={() => (installing = false)} />{/if}
  {#if removing}
    <Confirm
      title={t.mod.removeTitle(mod.name)}
      body={t.mod.removeBody(users.length)}
      action={t.common.delete}
      feature="install"
      onclose={() => (removing = false)}
    />
  {/if}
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
