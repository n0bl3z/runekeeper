<script lang="ts">
  import type { BuildComponent } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import Badge from './Badge.svelte';

  /** Состав сборки в порядке загрузки. */
  let { parts }: { parts: BuildComponent[] } = $props();
</script>

<ol class="card small">
  {#each parts as item, i (item.path)}
    <li class="row">
      <span class="muted">{i + 1}</span>
      <code class="grow">{item.path === '.' ? t.overhaul.treeRoot : item.path}</code>
      <Badge>{t.overhaul.roles[item.role]}</Badge>
      <span class="muted need">{item.required ? t.overhaul.mandatory : t.overhaul.optional}</span>
    </li>
  {/each}
</ol>

<style>
  li {
    min-height: 40px;
    padding: 5px var(--s3);
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .need {
    width: 116px;
  }
</style>
