<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { Dependency, DependencyInput, Mod, Relation } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Plus, X } from '../lib/icons';
  import { href } from '../lib/router.svelte';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';

  /** Связи версии мода. Свои можно указать и убрать, связи автора и рецепта только показаны. */
  let { mod }: { mod: Mod } = $props();

  const OTHER = '';
  let versionId = $state(untrack(() => mod.versions[0].id));
  let adding = $state(false);
  let relation = $state<Relation>('required');
  let target = $state(OTHER);
  let name = $state('');
  let range = $state('');
  let busy = $state(false);

  const version = $derived(mod.versions.find((v) => v.id === versionId) ?? mod.versions[0]);
  const others = $derived(app.mods.filter((m) => m.installed && m.id !== mod.id));
  /** Без второго мода в библиотеке такие связи ничего не требуют. */
  const nameable = $derived(relation === 'required' || relation === 'optional');
  const check = $derived(
    app.safeModes.find((s) => s.mods.includes(mod.id) || s.overhaul?.modId === mod.id),
  );
  const needs = (d: Dependency) => d.relation === 'required' || d.relation === 'optional';
  const present = (d: Dependency) => !!d.modId && !!app.mod(d.modId)?.installed;

  async function change(run: () => Promise<void>) {
    busy = true;
    const done = await app.act(run, app.changed());
    busy = false;
    return !!done;
  }

  async function add() {
    const item: DependencyInput = {
      relation,
      modId: target || null,
      name: target ? '' : name,
      versionRange: range.trim() || null,
    };
    if (!(await change(() => backend.addDependency(version.id, item)))) return;
    adding = false;
    target = OTHER;
    name = range = '';
  }

  const remove = (d: Dependency) =>
    change(() =>
      backend.removeDependency(version.id, {
        relation: d.relation,
        modId: d.modId,
        name: d.name,
        versionRange: null,
      }),
    );
</script>

<section class="card pad stack">
  <h2>{t.mod.dependencies}</h2>
  {#if mod.versions.length > 1}
    <Select
      label={t.common.version}
      bind:value={versionId}
      options={mod.versions.map((v) => ({ value: v.id, label: v.label }))}
    />
  {/if}
  {#if check}
    <Notice tone="locked">
      {t.deps.lockedByCheck}
      <a class="link" href={href('doctor', check.id)}>{t.safe.resume}</a>
    </Notice>
  {/if}
  <ul>
    {#each version.dependencies as d (`${d.relation} ${d.modId} ${d.name} ${d.evidence}`)}
      <li class="row wrap">
        <span class="grow dep">
          {d.name}
          <span class="small muted">
            {[d.versions, t.deps.evidence[d.evidence]].filter(Boolean).join(', ')}
          </span>
        </span>
        <Badge>{t.mod.relation[d.relation]}</Badge>
        {#if needs(d)}
          <Badge tone={present(d) ? 'ok' : 'warning'}>
            {present(d) ? t.mod.present : t.mod.absent}
          </Badge>
        {/if}
        {#if d.evidence === 'user'}
          <Button
            variant="ghost"
            small
            icon={X}
            label={t.deps.remove(d.name)}
            disabled={busy || !!check}
            onclick={() => remove(d)}
          />
        {/if}
      </li>
    {:else}<li class="muted">{t.deps.none}</li>{/each}
  </ul>
  {#if adding}
    <Select
      label={t.deps.relation}
      bind:value={relation}
      options={(Object.keys(t.mod.relation) as Relation[]).map((value) => ({
        value,
        label: t.mod.relation[value],
      }))}
    />
    <Select
      label={t.deps.target}
      bind:value={target}
      options={[
        { value: OTHER, label: nameable ? t.deps.other : t.common.choose },
        ...others.map((m) => ({ value: m.id, label: m.name })),
      ]}
    />
    {#if nameable && !target}
      <label class="field">
        <span class="small muted">{t.deps.name}</span>
        <input class="input" maxlength="200" bind:value={name} />
      </label>
      <p class="small muted">{t.deps.nameHint}</p>
    {/if}
    <label class="field">
      <span class="small muted">{t.deps.range}</span>
      <input class="input" placeholder=">=1.2, <2" bind:value={range} />
    </label>
    <p class="small muted">{t.deps.rangeHint}</p>
    <div class="row wrap">
      <Button onclick={() => (adding = false)}>{t.common.cancel}</Button>
      <Button
        variant="primary"
        disabled={busy || !!check || !(target || (nameable && name.trim()))}
        onclick={add}
      >
        {t.deps.save}
      </Button>
    </div>
  {:else}
    <div>
      <Button small icon={Plus} disabled={!!check} onclick={() => (adding = true)}>
        {t.deps.add}
      </Button>
    </div>
  {/if}
  <p class="small muted">{t.deps.hint}</p>
</section>

<style>
  .pad {
    padding: 18px 20px;
  }
  .dep {
    flex-basis: 170px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .dep .small {
    display: block;
  }
  li {
    min-height: 46px;
  }
  .field {
    display: grid;
    gap: 6px;
  }
  .link {
    color: var(--gold-bright);
  }
</style>
