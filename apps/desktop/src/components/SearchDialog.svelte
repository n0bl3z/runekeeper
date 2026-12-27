<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { ArrowRight, Layers, User } from '../lib/icons';
  import { href, sections } from '../lib/router.svelte';
  import Dialog from './Dialog.svelte';

  let { onclose }: { onclose: () => void } = $props();

  let query = $state('');
  let at = $state(0);
  let list = $state<HTMLElement>();

  const results = $derived.by(() => {
    const q = query.trim().toLocaleLowerCase();
    const all = [
      ...sections.map((s) => ({
        name: t.nav[s],
        kind: t.search.section,
        icon: ArrowRight,
        to: href(s),
      })),
      ...app.profiles.map((p) => ({
        name: p.name,
        kind: t.search.profile,
        icon: User,
        to: href('profiles', p.id),
      })),
      ...app.mods.map((m) => ({
        name: m.name,
        kind: t.search.mod,
        icon: Layers,
        to: href(m.installed ? 'mods' : 'browse', m.id),
      })),
    ];
    return all.filter((r) => r.name.toLocaleLowerCase().includes(q));
  });

  function open(to: string) {
    onclose();
    location.hash = to;
  }

  function onkeydown(e: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step && results.length) {
      e.preventDefault();
      at = (at + step + results.length) % results.length;
      list?.children[at]?.scrollIntoView?.({ block: 'nearest' });
    } else if (e.key === 'Enter' && results[at]) {
      e.preventDefault();
      open(results[at].to);
    }
  }
</script>

<Dialog title={t.search.title} {onclose}>
  <!-- svelte-ignore a11y_autofocus -->
  <input
    class="input"
    type="text"
    role="combobox"
    autofocus
    aria-label={t.search.placeholder}
    aria-expanded="true"
    aria-controls="search-results"
    aria-activedescendant={results[at] ? `search-${at}` : undefined}
    placeholder={t.search.placeholder}
    bind:value={query}
    oninput={() => (at = 0)}
    {onkeydown}
  />
  <p class="sr-only" aria-live="polite">{t.search.count(results.length)}</p>
  {#if results.length}
    <ul id="search-results" role="listbox" aria-label={t.search.title} bind:this={list}>
      {#each results as r, i (r.to)}
        <!-- Клавиатурой список управляет поле ввода (aria-activedescendant). -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          id="search-{i}"
          role="option"
          aria-selected={i === at}
          onclick={() => open(r.to)}
          onpointermove={() => (at = i)}
        >
          <r.icon size={18} aria-hidden="true" />
          <span class="grow clip">{r.name}</span>
          <span class="small muted">{r.kind}</span>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="muted">{t.search.empty(query)}</p>
  {/if}
</Dialog>

<style>
  ul {
    height: min(380px, 50vh);
    overflow-y: auto;
  }
  li {
    display: flex;
    align-items: center;
    gap: var(--s3);
    min-height: 44px;
    padding: 0 var(--s3);
    border-radius: var(--r-control);
    cursor: pointer;
  }
  li[aria-selected='true'] {
    background: var(--gold-wash);
    box-shadow: inset 0 0 0 1px var(--gold-line);
  }
</style>
