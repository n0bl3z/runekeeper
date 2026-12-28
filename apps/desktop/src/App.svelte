<script lang="ts">
  import { untrack, type Component } from 'svelte';
  import AgentRequestDialog from './components/AgentRequestDialog.svelte';
  import BaseConflictDialog from './components/BaseConflictDialog.svelte';
  import BuildDialog from './components/BuildDialog.svelte';
  import Dialog from './components/Dialog.svelte';
  import EngineDialog from './components/EngineDialog.svelte';
  import ImpactDialog from './components/ImpactDialog.svelte';
  import ErrorState from './components/ErrorState.svelte';
  import LogDialog from './components/LogDialog.svelte';
  import OverhaulDialog from './components/OverhaulDialog.svelte';
  import RecipeDialog from './components/RecipeDialog.svelte';
  import SearchDialog from './components/SearchDialog.svelte';
  import SessionNotice from './components/SessionNotice.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import Skeleton from './components/Skeleton.svelte';
  import TitleBar from './components/TitleBar.svelte';
  import VersionDialog from './components/VersionDialog.svelte';
  import Toasts from './components/Toasts.svelte';
  import { app } from './lib/app.svelte';
  import { t } from './lib/i18n';
  import { go, router, type Section } from './lib/router.svelte';
  import Browse from './screens/Browse.svelte';
  import Doctor from './screens/Doctor.svelte';
  import Downloads from './screens/Downloads.svelte';
  import Home from './screens/Home.svelte';
  import ModDetails from './screens/ModDetails.svelte';
  import Mods from './screens/Mods.svelte';
  import Profiles from './screens/Profiles.svelte';
  import Recovery from './screens/Recovery.svelte';
  import Saves from './screens/Saves.svelte';
  import Settings from './screens/Settings.svelte';
  import Welcome from './screens/Welcome.svelte';

  const screens: Record<Section, Component> = {
    home: Home,
    browse: Browse,
    mods: Mods,
    profiles: Profiles,
    doctor: Doctor,
    saves: Saves,
    downloads: Downloads,
    settings: Settings,
  };

  const route = $derived(router.route);
  const modOpen = $derived(!!route.id && (route.section === 'mods' || route.section === 'browse'));

  let main: HTMLElement;
  let searching = $state(false);
  let explaining = $state(false);

  void app.load().then(() => {
    if (app.status !== 'ready' || app.profiles.length) return;
    // Фоновый поиск мог уже найти игру, поэтому в приложении важен только профиль.
    if (!app.info?.demo || !app.installations.length) go('welcome');
  });

  // Новый экран: прокрутка вверх и фокус на содержимое, кроме самого первого показа.
  let shown = untrack(() => route);
  $effect(() => {
    if (route === shown) return;
    shown = route;
    main.scrollTop = 0;
    main.focus({ preventScroll: true });
  });

  $effect(() => {
    const timer = setInterval(() => void app.watchAgent(), 1000);
    return () => clearInterval(timer);
  });

  function onkeydown(e: KeyboardEvent) {
    if (!(e.ctrlKey || e.metaKey) || e.code !== 'KeyK') return;
    e.preventDefault();
    if (app.status === 'ready' && route.section !== 'welcome' && !document.querySelector('dialog'))
      searching = true;
  }
</script>

<svelte:window {onkeydown} />
<svelte:head>
  <title>
    {route.section === 'welcome' ? t.welcome.title : t.nav[route.section]} — {t.brand}
  </title>
</svelte:head>

<div class="app">
  <button class="skip" onclick={() => main.focus()}>{t.shell.skip}</button>
  {#if route.section !== 'welcome'}<Sidebar />{/if}
  <div class="column">
    <TitleBar onsearch={() => (searching = true)} ondemo={() => (explaining = true)} />
    <main bind:this={main} tabindex="-1">
      {#if app.status === 'loading'}
        <Skeleton rows={5} />
      {:else if app.status === 'error' && app.error}
        <ErrorState error={app.error} retry={() => app.load()} />
      {:else if route.section === 'welcome'}
        <Welcome />
      {:else}
        <SessionNotice />
        {#if modOpen && route.id}
          {#key route.id}<ModDetails id={route.id} />{/key}
        {:else if route.section === 'home' && app.recovering.length}
          <Recovery />
        {:else}
          {const Screen = $derived(screens[route.section])}
          <Screen />
        {/if}
      {/if}
    </main>
  </div>
</div>

{#if searching}<SearchDialog onclose={() => (searching = false)} />{/if}
{#if explaining}
  <Dialog title={t.shell.demoTitle} onclose={() => (explaining = false)}>
    <p>{t.shell.demoBody}</p>
    <p class="muted">{t.shell.demoLocked}</p>
  </Dialog>
{/if}
{#if app.engineOpen}<EngineDialog onclose={() => (app.engineOpen = false)} />{/if}
{#if app.logOf}<LogDialog profileId={app.logOf} onclose={() => (app.logOf = null)} />{/if}
{#if app.importing}
  {#key app.importing}
    <OverhaulDialog id={app.importing} onclose={() => (app.importing = null)} />
  {/key}
{/if}
{#if app.recipe}<RecipeDialog picked={app.recipe} onclose={() => (app.recipe = null)} />{/if}
{#if app.building}
  <BuildDialog mod={app.building} onclose={() => (app.building = null)} />
{/if}
{#if app.changing}
  {const profile = $derived(app.profiles.find((p) => p.id === app.changing?.profileId))}
  {#if profile}
    <VersionDialog {profile} change={app.changing.change} onclose={() => (app.changing = null)} />
  {/if}
{/if}
{#if app.impact}<ImpactDialog impact={app.impact} />{/if}
{#if app.baseConflict}
  {const profile = $derived(app.profiles.find((p) => p.id === app.baseConflict?.profileId))}
  {const mod = $derived(app.mod(app.baseConflict?.modId ?? ''))}
  {#if profile && mod}
    <BaseConflictDialog {profile} {mod} onclose={() => (app.baseConflict = null)} />
  {/if}
{/if}
{#if app.agentRequests.length}
  {const request = $derived(app.agentRequests[0])}
  {#key request.id}<AgentRequestDialog {request} />{/key}
{/if}
<Toasts />

<style>
  .app {
    display: flex;
    height: 100%;
  }
  .column {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  main {
    flex: 1;
    min-height: 0;
    padding: 20px var(--page) var(--page);
    overflow-y: auto;
  }
  main:focus {
    outline: none;
  }
  .skip {
    position: fixed;
    z-index: 30;
    top: 8px;
    left: 8px;
    padding: 10px 16px;
    border: 1px solid var(--gold);
    border-radius: var(--r-control);
    background: var(--surface-3);
  }
  .skip:not(:focus) {
    clip-path: inset(50%);
  }
</style>
