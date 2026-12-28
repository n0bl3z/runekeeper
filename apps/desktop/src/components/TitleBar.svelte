<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { ChevronRight, FlaskConical, House, Minus, Search, Square, X } from '../lib/icons';
  import { href, router } from '../lib/router.svelte';
  import { windowAction } from '../lib/window';

  let { onsearch, ondemo }: { onsearch: () => void; ondemo: () => void } = $props();

  const crumbs = $derived.by(() => {
    const { section, id } = router.route;
    if (section === 'welcome') return [];
    const leaf =
      id && (section === 'mods' || section === 'browse')
        ? app.mod(id)?.name
        : id &&
          (app.safeModes.some((s) => s.id === id)
            ? t.safe.title
            : app.profiles.find((p) => p.id === id)?.name);
    return [
      { label: t.nav[section], href: href(section) },
      ...(id && leaf ? [{ label: leaf, href: href(section, id) }] : []),
    ];
  });
</script>

<header data-tauri-drag-region>
  <nav aria-label={t.shell.crumbs}>
    <ol>
      <li>
        <a class="home" href={href('home')} aria-label={t.nav.home}><House size={20} /></a>
      </li>
      {#each crumbs as crumb, i (crumb.href)}
        <li class="crumb">
          <ChevronRight size={15} aria-hidden="true" />
          <a
            class="clip"
            href={crumb.href}
            title={crumb.label}
            aria-current={i === crumbs.length - 1 ? 'page' : undefined}
          >
            {crumb.label}
          </a>
        </li>
      {/each}
    </ol>
  </nav>
  <div class="gap" data-tauri-drag-region></div>
  {#if app.info?.demo}
    <button class="demo" onclick={ondemo}><FlaskConical size={16} />{t.shell.demo}</button>
  {/if}
  {#if router.route.section !== 'welcome'}
    <button class="search" onclick={onsearch} aria-keyshortcuts="Control+K">
      <Search size={18} />
      <span class="clip">{t.search.open}</span>
      <kbd>Ctrl K</kbd>
    </button>
  {/if}
  <div class="window">
    <button aria-label={t.shell.minimize} onclick={() => windowAction('minimize')}>
      <Minus size={18} />
    </button>
    <button aria-label={t.shell.maximize} onclick={() => windowAction('toggleMaximize')}>
      <Square size={15} />
    </button>
    <button class="close" aria-label={t.shell.close} onclick={() => windowAction('close')}>
      <X size={19} />
    </button>
  </div>
</header>

<style>
  header {
    display: flex;
    align-items: center;
    gap: var(--s3);
    height: var(--header);
    flex: none;
    padding-left: calc(var(--page) - 8px);
    background: #101417;
    border-bottom: 1px solid var(--line);
  }
  nav {
    min-width: 0;
  }
  ol,
  .crumb {
    display: flex;
    align-items: center;
    min-width: 0;
  }
  .crumb {
    gap: 6px;
    color: var(--text-3);
  }
  .crumb a {
    max-width: 280px;
    padding: 6px;
    color: var(--text-2);
    font-size: var(--fs-small);
  }
  .crumb a:hover,
  .crumb a[aria-current] {
    color: var(--text);
  }
  .home {
    display: grid;
    place-items: center;
    width: 38px;
    height: 38px;
    border-radius: 6px;
  }
  .home:hover {
    color: var(--gold-bright);
  }
  .gap {
    flex: 1;
    align-self: stretch;
  }
  .demo {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 34px;
    padding: 0 12px;
    border: 1px solid var(--warn-line);
    border-radius: 17px;
    background: var(--warn-wash);
    color: var(--warn);
    font-size: var(--fs-small);
    font-weight: 600;
    white-space: nowrap;
  }
  .demo:hover {
    border-color: var(--warn);
  }
  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    width: clamp(270px, 24vw, 380px);
    height: 38px;
    padding: 0 8px 0 13px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    background: #12171a;
    color: var(--text-2);
    text-align: left;
    font-size: var(--fs-small);
  }
  .search:hover {
    border-color: #687073;
  }
  .search span {
    flex: 1;
  }
  kbd {
    padding: 2px 7px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--surface-3);
    font: 12.5px var(--sans);
  }
  .window {
    display: flex;
    align-self: stretch;
  }
  .window button {
    display: grid;
    place-items: center;
    width: 46px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-2);
  }
  .window button:hover {
    background: var(--surface-3);
    color: var(--text);
  }
  .window .close:hover {
    background: #a33237;
    color: #fff;
  }
  .window button:focus-visible {
    outline-offset: -3px;
  }
</style>
