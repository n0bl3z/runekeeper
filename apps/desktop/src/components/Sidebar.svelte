<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import {
    Activity,
    Compass,
    Download,
    House,
    Layers,
    Monitor,
    Save,
    Settings,
    User,
  } from '../lib/icons';
  import { href, router, sections } from '../lib/router.svelte';

  const icons = {
    home: House,
    browse: Compass,
    mods: Layers,
    profiles: User,
    doctor: Activity,
    saves: Save,
    downloads: Download,
    settings: Settings,
  };
</script>

<aside>
  <a class="brand" href={href('home')} data-tauri-drag-region>
    <!-- Знак: разомкнутое кольцо, своё, не из игры. -->
    <svg viewBox="0 0 40 40" width="34" height="34" aria-hidden="true">
      <circle
        cx="20"
        cy="20"
        r="14.5"
        fill="none"
        stroke="currentColor"
        stroke-width="2.6"
        stroke-dasharray="78 13.1"
        transform="rotate(-62 20 20)"
      />
      <circle
        cx="20"
        cy="20"
        r="17.4"
        fill="none"
        stroke="currentColor"
        stroke-width="0.9"
        stroke-dasharray="40 69.3"
        transform="rotate(118 20 20)"
        opacity=".75"
      />
      <path
        d="M31 6.5l1.1 2.9 2.9 1.1-2.9 1.1L31 14.5l-1.1-2.9-2.9-1.1 2.9-1.1z"
        fill="currentColor"
      />
    </svg>
    <span>{t.brand}</span>
  </a>
  <nav aria-label={t.nav.label}>
    <ul>
      {#each sections as section (section)}
        {const Icon = $derived(icons[section])}
        <li>
          <a
            href={href(section)}
            aria-current={router.route.section === section ? 'page' : undefined}
          >
            <Icon size={21} strokeWidth={1.7} aria-hidden="true" />
            {t.nav[section]}
          </a>
        </li>
      {/each}
    </ul>
  </nav>
  {#if app.info}
    <div class="foot small muted">
      <span class="row"><Monitor size={17} aria-hidden="true" />{app.info.platform}</span>
      <span>v{app.info.version}</span>
    </div>
  {/if}
</aside>

<style>
  aside {
    display: flex;
    flex-direction: column;
    width: var(--sidebar);
    flex: none;
    background: var(--surface-1);
    border-right: 1px solid var(--line);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 11px;
    height: var(--header);
    padding: 0 20px;
    border-bottom: 1px solid var(--line);
    color: var(--gold);
  }
  .brand span {
    color: var(--title);
    font: 600 19px var(--serif);
    letter-spacing: 0.07em;
    text-transform: uppercase;
  }
  .brand > * {
    pointer-events: none;
  }
  nav {
    flex: 1;
    padding: 18px 10px;
    overflow-y: auto;
  }
  ul {
    display: grid;
    gap: 6px;
  }
  nav a {
    position: relative;
    display: flex;
    align-items: center;
    gap: 15px;
    min-height: 48px;
    padding: 0 16px;
    border-radius: var(--r-control);
    color: #d8dbd7;
    font-weight: 500;
  }
  nav a:hover {
    background: #1d2326;
  }
  nav a[aria-current] {
    background: linear-gradient(90deg, #5c4c30, #342e22);
    color: #fff3d8;
    font-weight: 600;
  }
  nav a[aria-current]::before {
    content: '';
    position: absolute;
    inset: 9px auto 9px 0;
    width: 3px;
    border-radius: 2px;
    background: var(--gold-bright);
  }
  .foot {
    display: flex;
    justify-content: space-between;
    margin: 0 18px;
    padding: 14px 4px;
    border-top: 1px solid var(--line);
  }
  .foot .row {
    gap: 9px;
  }
  @media (max-width: 1400px) {
    .brand {
      padding: 0 14px;
    }
    .brand span {
      font-size: 17px;
    }
    nav a {
      gap: 13px;
      padding: 0 13px;
    }
  }
</style>
