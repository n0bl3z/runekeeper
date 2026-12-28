<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { ContentKind, Id, Mod } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Confirm from './Confirm.svelte';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';
  import Toggle from './Toggle.svelte';

  /** Ручная классификация мода и цель дополнения. */
  let { mod }: { mod: Mod } = $props();

  const NONE = '';
  let asking = $state(false);
  let versionId = $state(untrack(() => mod.versions[0].id));
  const version = $derived(mod.versions.find((v) => v.id === versionId) ?? mod.versions[0]);
  const target = $derived(version.addonTarget);
  const bases = $derived(app.mods.filter((m) => m.kind === 'overhaul' && m.installed));
  const base = $derived(bases.find((m) => m.id === target?.modId));

  const classify = (kind: ContentKind) =>
    app.act(() => backend.classifyMod(mod.id, kind), app.changed());
  const aim = (modId: Id, versionIds: Id[]) =>
    app.act(
      () => backend.setAddonTarget(version.id, modId === NONE ? null : { modId, versionIds }),
      app.changed(),
    );
</script>

<section class="card pad stack">
  <h2>{t.overhaul.purpose}</h2>
  {#if mod.kind === 'overhaul'}
    <p><strong>{t.kinds.overhaul}</strong></p>
    <p class="small muted">{t.overhaul.purposeFixed}</p>
    <div><Button onclick={() => (app.building = mod)}>{app.buildLabel(mod.id)}</Button></div>
  {:else}
    {#key [mod.kind, asking].join()}
      <Select
        label={t.overhaul.purpose}
        value={mod.kind}
        options={(Object.keys(t.kinds) as ContentKind[]).map((value) => ({
          value,
          label: t.kinds[value],
        }))}
        onchange={(kind) => {
          if (kind === 'overhaul') asking = true;
          else void classify(kind);
        }}
      />
    {/key}
    <p class="small muted">{t.overhaul.purposeHint}</p>
    {#if mod.kind === 'overhaul_addon' || mod.kind === 'compatibility_patch'}
      {#if mod.versions.length > 1}
        <Select
          label={t.overhaul.addonVersion}
          bind:value={versionId}
          options={mod.versions.map((v) => ({ value: v.id, label: v.label }))}
        />
      {/if}
      <Select
        label={t.overhaul.target}
        value={target?.modId ?? NONE}
        options={[
          { value: NONE, label: t.overhaul.targetNone },
          ...bases.map((m) => ({ value: m.id, label: m.name })),
          ...(target && !base ? [{ value: target.modId, label: t.overhaul.baseMissing }] : []),
        ]}
        onchange={(id) => aim(id, [])}
      />
      {#if target && base}
        <div role="group" aria-label={t.overhaul.targetVersions}>
          <span class="small muted">{t.overhaul.targetVersions}</span>
          {#each base.versions as v (v.id)}
            <div class="row version">
              <Toggle
                checked={target.versionIds.includes(v.id)}
                label="{base.name} {v.label}"
                onchange={(on) =>
                  aim(
                    base.id,
                    on ? [...target.versionIds, v.id] : target.versionIds.filter((x) => x !== v.id),
                  )}
              />
              <span aria-hidden="true">{v.label}</span>
            </div>
          {/each}
        </div>
      {/if}
      <Notice>{t.overhaul.targetHint}</Notice>
    {/if}
  {/if}
</section>

{#if asking}
  <Confirm
    title={t.overhaul.purposeTitle(mod.name)}
    body={t.overhaul.purposeBody}
    action={t.overhaul.purposeAction}
    onconfirm={() => classify('overhaul')}
    onclose={() => (asking = false)}
  />
{/if}

<style>
  .pad {
    padding: 18px 20px;
  }
  .version {
    gap: 0;
  }
</style>
