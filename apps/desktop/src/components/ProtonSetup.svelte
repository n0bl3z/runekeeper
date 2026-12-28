<script lang="ts">
  import { backend } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { protonGroups } from '../lib/runtimes';
  import Button from './Button.svelte';
  import Loader from './Loader.svelte';
  import Select from './Select.svelte';

  let { onchoose, profileId }: { onchoose?: (id: string) => void; profileId?: string } = $props();
  const groups = $derived(protonGroups(app.runtimes));
  let prefix = $derived(groups[0]?.[0].prefix ?? '');
  const versions = $derived(groups.find(([v]) => v.prefix === prefix) ?? []);
  let runner = $derived(versions[0]?.id ?? '');
  let copy = $state(true);
  let busy = $state(false);
  const w = t.welcome;

  async function configure() {
    busy = true;
    try {
      const configured = await app.act(() => backend.configureProton(runner, copy));
      if (!configured) return;
      const runtimeId = configured.value;
      if (profileId)
        await app.act(() => backend.updateProfile(profileId, { runtimeId }), app.changed());
      else onchoose?.(runtimeId);
    } finally {
      busy = false;
    }
  }
</script>

{#if runner}
  <fieldset class="stack" disabled={busy}>
    <legend>{w.proton}</legend>
    <Select
      label={w.prefixChoice}
      bind:value={prefix}
      onchange={() => onchoose?.('')}
      options={groups.map(([v], index) => ({
        value: v.prefix ?? '',
        label: [
          v.proton?.label,
          v.proton?.hasSaves && w.saves,
          groups.filter(([r]) => r.proton?.label === v.proton?.label).length > 1 &&
            '#' + (index + 1),
        ]
          .filter(Boolean)
          .join(' · '),
      }))}
    />
    <code class="small muted selectable">{prefix}</code>
    <Select
      label={w.protonChoice}
      bind:value={runner}
      onchange={() => onchoose?.('')}
      options={versions.map((r) => ({
        value: r.id,
        label: [r.name, r.version, r.proton?.preferred && w.preferred].filter(Boolean).join(' · '),
      }))}
    />
    <p class="small muted">{w.warning} {w.steam}</p>
    <label class="row">
      <input type="checkbox" bind:checked={copy} onchange={() => onchoose?.('')} />
      {w.copy}
    </label>
    {#if copy}
      {#key prefix}
        <Loader load={() => backend.protonSpace(runner)} rows={1}>
          {#snippet children(space)}
            <p class="small">{w.space(formatSize(space.bytes), formatSize(space.free))}</p>
            {#if space.free < space.bytes}
              <p class="small blocker">{w.full}</p>
            {:else}
              <div>
                <Button disabled={busy} onclick={configure}>{busy ? w.copying : w.useCopy}</Button>
              </div>
            {/if}
          {/snippet}
        </Loader>
      {/key}
    {:else}
      <p class="small warning">{w.original}</p>
      <div><Button disabled={busy} onclick={configure}>{w.useOriginal}</Button></div>
    {/if}
  </fieldset>
{/if}

<style>
  fieldset {
    border: 1px solid var(--line);
    padding: var(--s3);
    min-width: 0;
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
