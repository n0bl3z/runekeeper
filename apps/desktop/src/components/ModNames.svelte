<script lang="ts">
  import type { Id } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { href } from '../lib/router.svelte';

  /** Моды по названиям, со ссылками на их страницы. */
  let { ids, onleave }: { ids: Id[]; onleave?: () => void } = $props();
</script>

<ul>
  {#each ids as id (id)}
    {const name = $derived(app.mod(id)?.name ?? t.common.unknown)}
    <li><a class="clip" href={href('mods', id)} title={name} onclick={onleave}>{name}</a></li>
  {/each}
</ul>

<style>
  ul {
    max-height: 220px;
    overflow-y: auto;
  }
  a {
    display: block;
    padding-block: 5px;
    color: var(--text);
    font-weight: 600;
  }
  a:hover {
    color: var(--gold-bright);
  }
</style>
