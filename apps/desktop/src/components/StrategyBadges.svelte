<script lang="ts">
  import type { Base } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { app } from '../lib/app.svelte';
  import { Boxes, FlaskConical, Lock } from '../lib/icons';
  import Badge from './Badge.svelte';

  /** Способ запуска основы. Непроверенная сборка дополнительно помечена Experimental. */
  let { base }: { base: Base } = $props();
  const managed = $derived(base.launchStrategy === 'me3_managed');
  const verified = $derived(app.mod(base.modId)?.compatibility === 'compatible');
</script>

{#if managed}
  <span title={t.overhaul.strategyHints.me3_managed}>
    <Badge icon={Boxes}>{t.overhaul.strategies.me3_managed}</Badge>
  </span>
  {#if !verified}
    <span title={t.overhaul.strategyHints.experimental}>
      <Badge tone="warning" icon={FlaskConical}>{t.overhaul.strategies.experimental}</Badge>
    </span>
  {/if}
{:else}
  <span title={t.overhaul.strategyHints.import_only}>
    <Badge icon={Lock}>{t.overhaul.strategies.import_only}</Badge>
  </span>
{/if}

<style>
  span {
    flex: none;
  }
</style>
