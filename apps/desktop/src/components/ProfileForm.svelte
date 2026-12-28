<script lang="ts">
  import { untrack } from 'svelte';
  import type { NewProfile, Template } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';
  import Toggle from './Toggle.svelte';

  /** Поля нового профиля. brief — первый запуск, где игра и среда уже выбраны. */
  let {
    id,
    onsubmit,
    brief = false,
    defaults = {},
  }: {
    id: string;
    onsubmit: (input: NewProfile) => void;
    brief?: boolean;
    defaults?: Partial<NewProfile>;
  } = $props();

  let form = $state<NewProfile>(
    untrack(() => ({
      name: '',
      template: 'empty',
      installationId: app.installations[0]?.id ?? '',
      runtimeId: app.runtimes[0]?.id ?? '',
      separateSave: true,
      ...defaults,
    })),
  );
  let submitted = $state(false);
  let input: HTMLInputElement;

  const templates = Object.keys(t.profiles.templates) as Template[];
  const problem = $derived.by(() => {
    const name = form.name.trim().toLocaleLowerCase();
    if (!name) return t.profiles.nameRequired;
    if (app.profiles.some((p) => p.name.toLocaleLowerCase() === name)) return t.profiles.nameTaken;
    return null;
  });
  const shown = $derived(submitted ? problem : null);

  function submit(e: SubmitEvent) {
    e.preventDefault();
    submitted = true;
    if (problem) input.focus();
    else onsubmit({ ...$state.snapshot(form), name: form.name.trim() });
  }
</script>

<form {id} class="stack" onsubmit={submit} novalidate>
  <label class="field">
    <span class="small muted">{t.profiles.name}</span>
    <!-- svelte-ignore a11y_autofocus -->
    <input
      class="input"
      autofocus={!brief}
      bind:this={input}
      bind:value={form.name}
      maxlength="80"
      autocomplete="off"
      aria-invalid={!!shown}
      aria-describedby="{id}-error"
    />
  </label>
  <p id="{id}-error" class="small blocker" role="alert">{shown ?? ''}</p>

  <fieldset>
    <legend class="small muted">{t.profiles.template}</legend>
    <div class="templates">
      {#each templates as template (template)}
        <label class="template">
          <input class="sr-only" type="radio" value={template} bind:group={form.template} />
          <strong>{t.profiles.templates[template].name}</strong>
          <span class="small muted">{t.profiles.templates[template].hint}</span>
        </label>
      {/each}
    </div>
    <p class="small muted">{t.profiles.templateHint}</p>
  </fieldset>

  {#if !brief}
    <div class="two">
      <Select
        label={t.profiles.installation}
        bind:value={form.installationId}
        options={app.installations.map((i) => ({ value: i.id, label: i.name }))}
      />
      <Select
        label={t.profiles.runtime}
        bind:value={form.runtimeId}
        options={app.runtimes.map((r) => ({ value: r.id, label: `${r.name} ${r.version}`.trim() }))}
      />
    </div>
  {/if}

  <div class="row">
    <div class="grow">
      <h3>{t.profiles.separateSave}</h3>
      <p class="small muted">{t.profiles.separateSaveHint}</p>
    </div>
    <Toggle
      kind="switch"
      checked={form.separateSave}
      label={t.profiles.separateSave}
      onchange={(on) => (form.separateSave = on)}
    />
  </div>
  {#if !form.separateSave}<Notice tone="warning">{t.profiles.saveOffWarning}</Notice>{/if}
</form>

<style>
  .field {
    display: grid;
    gap: 6px;
  }
  [role='alert']:empty {
    display: none;
  }
  fieldset {
    display: grid;
    gap: var(--s2);
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    margin-bottom: 6px;
    padding: 0;
  }
  .templates {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(118px, 1fr));
    gap: var(--s2);
  }
  .template {
    position: relative;
    display: grid;
    gap: 2px;
    align-content: start;
    min-height: 84px;
    padding: var(--s3);
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    background: #12171a;
    cursor: pointer;
    line-height: 1.35;
  }
  .template:hover {
    border-color: #687073;
  }
  .template:has(:checked) {
    border-color: var(--gold);
    background: var(--gold-wash);
    box-shadow: inset 0 0 0 1px var(--gold);
  }
  .template:has(:focus-visible) {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--s4);
  }
</style>
