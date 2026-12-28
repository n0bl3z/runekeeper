<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { runtimeChoices } from '../lib/runtimes';
  import Button from './Button.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';
  import WineSetup from './WineSetup.svelte';

  let {
    installationId,
    value = $bindable(''),
    profileId,
  }: {
    installationId: string;
    value?: string;
    /** Если задан (например, на главной), выбор или подготовка сразу обновляет профиль. */
    profileId?: string;
  } = $props();

  const w = t.welcome;
  const manual = $derived(
    app.installations.find((i) => i.id === installationId)?.source === 'manual',
  );
  const choices = $derived(runtimeChoices(app.runtimes, installationId, manual));

  let picked = $state(untrack(() => value));
  let copy = $state(true);
  let busy = $state(false);

  const selected = $derived(choices.find((c) => c.id === picked));
  const plainWine = $derived(selected?.runtime.plainWine ?? false);

  // Держим выбранный пункт согласованным со списком и привязкой value.
  $effect(() => {
    const validValue = value && choices.find((c) => c.id === value && c.prepared);
    if (validValue) {
      if (picked !== validValue.id && !choices.some((c) => c.id === picked && !c.prepared)) {
        picked = validValue.id;
      }
      return;
    }
    if (!choices.some((c) => c.id === picked)) {
      const first = choices[0];
      picked = first?.id ?? '';
      value = first?.prepared ? first.id : '';
    } else if (value) {
      value = '';
    }
  });

  async function choose(id: string) {
    picked = id;
    const item = choices.find((c) => c.id === id);
    if (!item || !item.prepared) {
      value = '';
      return;
    }
    value = item.id;
    if (profileId) {
      await app.act(() => backend.updateProfile(profileId, { runtimeId: item.id }), app.changed());
    }
  }

  async function prepare() {
    if (!selected || selected.prepared) return;
    busy = true;
    try {
      const configured = await app.act(() => backend.configureProton(selected.id, copy));
      if (!configured) return;
      const runtimeId = configured.value;
      picked = runtimeId;
      value = runtimeId;
      if (profileId) {
        await app.act(() => backend.updateProfile(profileId, { runtimeId }), app.changed());
      }
    } finally {
      busy = false;
    }
  }

  function onWineChosen(runtimeId: string) {
    picked = runtimeId;
    value = runtimeId;
  }
</script>

<div class="stack">
  {#if choices.length}
    <Select
      label={t.profiles.runtime}
      value={picked}
      disabled={busy}
      onchange={choose}
      options={choices.map((c) => ({
        value: c.id,
        label: c.label,
        hint: c.hint,
        tone: c.tone,
      }))}
    />
  {:else}
    <p class="small muted">{manual ? w.chooseReady : t.settings.noRuntimes}</p>
  {/if}

  {#if selected && !selected.prepared}
    <fieldset class="prep stack" disabled={busy}>
      <legend class="small muted">{w.proton}</legend>
      {#if selected.runtime.prefix}
        <code class="small muted selectable">{selected.runtime.prefix}</code>
      {/if}
      <p class="small muted">{w.warning} {w.steam}</p>
      <label class="row">
        <input type="checkbox" bind:checked={copy} />
        {w.copy}
      </label>
      {#if copy}
        {#key selected.id}
          <Loader load={() => backend.protonSpace(selected.id)} rows={1}>
            {#snippet children(space)}
              <p class="small">{w.space(formatSize(space.bytes), formatSize(space.free))}</p>
              {#if space.free < space.bytes}
                <p class="small blocker">{w.full}</p>
              {:else}
                <div>
                  <Button disabled={busy} onclick={prepare}>
                    {busy ? w.copying : w.useCopy}
                  </Button>
                </div>
              {/if}
            {/snippet}
          </Loader>
        {/key}
      {:else}
        <p class="small warning">{w.original}</p>
        <div>
          <Button disabled={busy} onclick={prepare}>{w.useOriginal}</Button>
        </div>
      {/if}
      {#if !profileId}
        <Notice tone="warning">{w.prepareToSave}</Notice>
      {/if}
    </fieldset>
  {:else if plainWine}
    <Notice tone="warning">{w.wineWarning}</Notice>
  {/if}

  {#if manual}
    <WineSetup {profileId} onchoose={onWineChosen} />
  {/if}
</div>

<style>
  .prep {
    margin: 0;
    padding: var(--s3);
    border: 1px solid var(--gold-line);
    border-radius: var(--r-control);
    background: var(--surface-1);
    min-width: 0;
  }
  .prep legend {
    padding: 0 6px;
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
