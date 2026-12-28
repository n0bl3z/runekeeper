<script lang="ts">
  import WineSetup from '../components/WineSetup.svelte';
  import type { Component, Snippet } from 'svelte';
  import AgentAccess from '../components/AgentAccess.svelte';
  import { untrack } from 'svelte';
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import OwnProxies from '../components/OwnProxies.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Select from '../components/Select.svelte';
  import { backend } from '../lib/api';
  import { scenarioFromUrl, scenarios, type Scenario } from '../lib/api/mock';
  import type { SupportStatus } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import {
    Boxes,
    Compass,
    FlaskConical,
    Folder,
    FolderOpen,
    Gamepad,
    GitBranch,
    HardDrive,
    Layers,
    Monitor,
    Power,
    Puzzle,
    Save,
    Search,
  } from '../lib/icons';

  let limit = $state(untrack(() => String(app.settings?.backupLimit ?? 10)));
  const limitOk = $derived(/^\d+$/.test(limit) && +limit >= 1 && +limit <= 50);

  const tone = (s: SupportStatus) =>
    s === 'supported' || s === 'configured'
      ? 'ok'
      : s === 'missing' || s === 'unsupported'
        ? 'blocker'
        : s === 'experimental'
          ? 'warning'
          : 'info';

  async function discover() {
    const result = await app.act(() => backend.discoverInstallations());
    if (result) app.notify(t.settings.found(result.value.installations.length));
  }

  async function addFolder() {
    const result = await app.act(() => backend.addManualInstallation());
    if (result?.value) app.notify(t.settings.added(result.value.name));
  }

  function saveLimit(e: SubmitEvent) {
    e.preventDefault();
    if (limitOk) void app.act(() => backend.updateSettings({ backupLimit: +limit }), app.changed());
  }

  function openScenario(scenario: Scenario) {
    location.href = `${location.pathname}${scenario === 'default' ? '' : `?demo=${scenario}`}#/home`;
  }
</script>

{#snippet section(title: string, Icon: Component, content: Snippet)}
  <section class="card">
    <h2 class="row"><Icon />{title}</h2>
    {@render content()}
  </section>
{/snippet}

<div class="stack">
  <PageHeader title={t.nav.settings} subtitle={t.settings.subtitle} />
  <div class="grid">
    <div class="stack">
      {#snippet game()}
        <h3>{t.settings.installations}</h3>
        {#each app.installations as i (i.id)}
          <div class="line row">
            <HardDrive size={20} class="muted" />
            <div class="grow">
              <strong>{i.name}</strong>
              <code class="muted">{i.path}</code>
            </div>
            <Badge tone={tone(i.status)}>{t.support[i.status]}</Badge>
          </div>
        {:else}<p class="muted">{t.settings.noInstallations}</p>{/each}
        <div class="row wrap">
          <Button small icon={Search} onclick={discover}>{t.settings.find}</Button>
          <Button small icon={FolderOpen} feature="filePicker" onclick={addFolder}>
            {t.settings.addManual}
          </Button>
        </div>
        <h3>{t.settings.runtimes}</h3>
        <WineSetup />
        {#each app.runtimes as r (r.id)}
          <div class="line row">
            <Monitor size={20} class="muted" />
            <div class="grow">
              <strong>{r.name} {r.version}</strong>
              {#if r.kind === 'wine_custom' && r.runner}<code class="muted">{r.runner}</code>{/if}
              {#if r.prefix}<code class="muted">{r.prefix}</code>{/if}
            </div>
            <Badge tone={tone(r.status)}>{t.support[r.status]}</Badge>
          </div>
        {:else}<p class="muted">{t.settings.noRuntimes}</p>{/each}
        <div class="line row">
          <Layers size={20} class="muted" />
          <div class="grow">
            <strong>
              {t.settings.engine}: {app.settings?.engineVersion ?? t.common.notSelected}
            </strong>
            <p class="small muted">{t.settings.engineHint}</p>
          </div>
          <Button small feature="engine" onclick={() => (app.engineOpen = true)}>
            {t.engine.open}
          </Button>
        </div>
      {/snippet}
      {@render section(t.settings.game, Gamepad, game)}

      {#snippet library()}
        <div class="line row">
          <div class="grow">
            <strong>{t.settings.libraryPath}</strong>
            <code class="muted">{app.settings?.libraryPath}</code>
            <p class="small muted">{t.settings.libraryHint}</p>
          </div>
          <Button small feature="moveLibrary">{t.settings.move}</Button>
        </div>
      {/snippet}
      {@render section(t.settings.library, Folder, library)}

      {#snippet proxies()}<OwnProxies />{/snippet}
      {@render section(t.ownProxy.title, Boxes, proxies)}
    </div>

    <div class="stack">
      {#snippet saves()}
        <form class="line row" onsubmit={saveLimit}>
          <label class="grow" for="limit">
            <strong>{t.settings.backupLimit}</strong>
            <span id="limit-hint" class="small {limitOk ? 'muted' : 'blocker'}">
              {limitOk ? t.settings.backupHint : t.settings.backupInvalid}
            </span>
          </label>
          <input
            id="limit"
            class="input limit"
            inputmode="numeric"
            bind:value={limit}
            aria-invalid={!limitOk}
            aria-describedby="limit-hint"
          />
          <Button small type="submit" feature="saves" disabled={!limitOk}>
            {t.common.save}
          </Button>
        </form>
      {/snippet}
      {@render section(t.settings.saves, Save, saves)}

      {#snippet sources()}
        <div class="line row">
          <Puzzle size={20} class="muted" />
          <div class="grow">
            <strong>{t.sources.nexus}</strong>
            <p class="small muted">{t.settings.nexusHint}</p>
          </div>
          <Button small feature="nexus">{t.settings.connect}</Button>
        </div>
        <div class="line row">
          <GitBranch size={20} class="muted" />
          <div class="grow">
            <strong>{t.sources.github}</strong>
            <p class="small muted">{t.settings.githubHint}</p>
          </div>
          <Button small feature="github">{t.settings.connect}</Button>
        </div>
      {/snippet}
      {@render section(t.settings.sources, Compass, sources)}

      {#snippet ui()}
        <div class="line row">
          <div class="grow">
            <strong>{t.settings.language}</strong>
            <p class="small muted">{t.settings.russian}</p>
          </div>
          <Button small feature="english">{t.settings.english}</Button>
        </div>
      {/snippet}
      {@render section(t.settings.interface, Monitor, ui)}

      {#snippet agent()}<AgentAccess />{/snippet}
      {@render section(t.agent.title, Power, agent)}

      {#if app.info?.demo}
        {#snippet demo()}
          <Select
            label={t.settings.scenario}
            value={scenarioFromUrl(location.search)}
            options={scenarios.map((s) => ({ value: s, label: t.settings.scenarios[s] }))}
            onchange={openScenario}
          />
          <p class="small muted">{t.settings.scenarioHint}</p>
        {/snippet}
        {@render section(t.settings.demo, FlaskConical, demo)}
      {/if}
    </div>
  </div>
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr);
    gap: var(--s4);
    align-items: start;
  }
  section {
    display: grid;
    gap: var(--s3);
    padding: 18px 20px 20px;
  }
  h2 :global(svg) {
    width: 22px;
    height: 22px;
    color: var(--gold);
  }
  h3 {
    margin-top: var(--s2);
    color: var(--text-2);
    font-size: var(--fs-small);
    font-weight: 500;
  }
  .line {
    min-height: 56px;
    padding: 10px 14px;
    border: 1px solid var(--line);
    border-radius: var(--r-control);
    background: #12171a;
  }
  .line strong,
  .line code,
  .line label span {
    display: block;
  }
  .line strong {
    font-weight: 600;
  }
  .limit {
    width: 68px;
    height: 40px;
    text-align: center;
  }
</style>
