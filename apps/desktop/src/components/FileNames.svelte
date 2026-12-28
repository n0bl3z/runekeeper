<script lang="ts">
  import type { Names } from '../lib/api/types';
  import { t } from '../lib/i18n';

  /** Свёрнутый список файлов. Пустой не показывается. */
  let { title, names, open = false }: { title: string; names: Names; open?: boolean } = $props();
</script>

{#if names.total}
  <details class="small" {open}>
    <summary>{title}: {names.total}</summary>
    <ul>
      {#each names.paths as path (path)}<li><code>{path}</code></li>{/each}
      {#if names.total > names.paths.length}
        <li class="muted">{t.install.more(names.total - names.paths.length)}</li>
      {/if}
    </ul>
  </details>
{/if}

<style>
  summary {
    min-height: 24px;
    cursor: pointer;
  }
  ul {
    max-height: 180px;
    padding: var(--s1) 0 var(--s1) var(--s4);
    overflow-y: auto;
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
