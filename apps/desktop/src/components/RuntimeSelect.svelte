<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { ready } from '../lib/runtimes';
  import ProtonSetup from './ProtonSetup.svelte';
  import WineSetup from './WineSetup.svelte';
  import Select from './Select.svelte';

  let { installationId, value = $bindable() }: { installationId: string; value: string } = $props();
  const options = $derived(ready(app.runtimes, installationId));
  const plainWine = $derived(options.find((r) => r.id === value)?.plainWine);
  const manual = $derived(
    app.installations.find((i) => i.id === installationId)?.source === 'manual',
  );
  $effect(() => {
    if (!options.some((r) => r.id === value)) value = options[0]?.id ?? '';
  });
</script>

<div class="stack">
  {#if options.length}
    <Select
      label={t.profiles.runtime}
      bind:value
      options={options.map((r) => ({
        value: r.id,
        label: [r.name, r.version, manual && r.prefix].filter(Boolean).join(' · '),
      }))}
    />
  {:else}
    <p class="small muted">{manual ? t.welcome.chooseReady : t.settings.noRuntimes}</p>
  {/if}
  {#if manual}
    {#if plainWine}<p class="small">{t.welcome.wineWarning}</p>{/if}
    <details open={!options.length || plainWine}>
      <summary>{t.welcome.runtimeTitle}</summary>
      <ProtonSetup onchoose={(id) => (value = id)} />
      <WineSetup onchoose={(id) => (value = id)} />
    </details>
  {/if}
</div>
