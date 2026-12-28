<script lang="ts">
  import type { Needs } from '../lib/api/types';
  import { t } from '../lib/i18n';

  /** Требования автора. Пустые не показываются. */
  let { needs: n }: { needs: Needs } = $props();

  const rows = $derived(
    [
      [t.overhaul.needs.gamePatches, n.gamePatches.join(', ')],
      [t.overhaul.needs.gameVersions, n.gameVersions.join(', ')],
      [t.overhaul.needs.dlc, n.dlc.join(', ')],
      [t.overhaul.needs.me3Versions, n.me3Versions.join(', ')],
      [t.overhaul.needs.runtimes, n.runtimes.map((r) => t.overhaul.runtimes[r]).join(', ')],
      [t.overhaul.needs.unsupportedStep, n.unsupportedStep ?? ''],
      [t.overhaul.needs.savePolicy, t.overhaul.savePolicies[n.savePolicy]],
    ].filter(([, value]) => value),
  );
</script>

<dl class="small">
  {#each rows as [name, value] (name)}<dt>{name}</dt>
    <dd>{value}</dd>{/each}
</dl>

<style>
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 6px var(--s4);
  }
  dt {
    color: var(--text-2);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
