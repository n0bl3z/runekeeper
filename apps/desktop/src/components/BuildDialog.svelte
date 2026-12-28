<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { BackendError, Mod } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { go } from '../lib/router.svelte';
  import { errorText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';

  /** Отдельный профиль на основе, которая уже есть в библиотеке. */
  let { mod, onclose }: { mod: Mod; onclose: () => void } = $props();

  let name = $state(untrack(() => app.freeName(mod.name)));
  let versionId = $state(untrack(() => mod.versions[0].id));
  let installationId = $state(app.active?.installationId ?? app.installations[0]?.id ?? '');
  let runtimeId = $state(app.active?.runtimeId ?? app.runtimes[0]?.id ?? '');
  let error = $state.raw<BackendError | null>(null);
  let busy = $state(false);
  const problem = $derived(
    !name.trim() ? t.profiles.nameRequired : app.nameTaken(name) ? t.profiles.nameTaken : null,
  );
  const formId = $props.id();

  async function create(e: SubmitEvent) {
    e.preventDefault();
    if (problem || busy) return;
    busy = true;
    error = null;
    const title = name.trim();
    try {
      const input = { name: title, installationId, runtimeId, modId: mod.id, versionId };
      const id = await backend.createOverhaulProfile(input);
      await app.act(async () => {}, t.overhaul.created(title));
      onclose();
      go('profiles', id);
    } catch (e) {
      error = toBackendError(e);
    }
    busy = false;
  }
</script>

<Dialog title={t.overhaul.buildTitle(mod.name)} {onclose}>
  <form id={formId} class="stack" onsubmit={create} novalidate>
    <p class="muted">{t.overhaul.buildBody}</p>
    {#if error}
      <Notice tone="blocker">
        <strong>{errorText(error).title}</strong>
        <p>{errorText(error).body}</p>
      </Notice>
    {/if}
    <label class="field">
      <span class="small muted">{t.overhaul.profileName}</span>
      <input
        class="input"
        bind:value={name}
        maxlength="80"
        aria-invalid={!!problem}
        aria-describedby="{formId}-error"
      />
      <span id="{formId}-error" class="small blocker" role="alert">{problem ?? ''}</span>
    </label>
    {#if mod.versions.length > 1}
      <Select
        label={t.common.version}
        bind:value={versionId}
        options={mod.versions.map((v) => ({ value: v.id, label: v.label }))}
      />
    {/if}
    <Select
      label={t.profiles.installation}
      bind:value={installationId}
      options={app.installations.map((i) => ({ value: i.id, label: i.name }))}
    />
    <Select
      label={t.profiles.runtime}
      bind:value={runtimeId}
      options={app.runtimes.map((r) => ({ value: r.id, label: `${r.name} ${r.version}`.trim() }))}
    />
  </form>
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button
      variant="primary"
      disabled={!!problem || busy || !installationId || !runtimeId}
      onclick={() => (document.getElementById(formId) as HTMLFormElement).requestSubmit()}
    >
      {t.overhaul.build}
    </Button>
  {/snippet}
</Dialog>

<style>
  .field {
    display: grid;
    gap: 6px;
  }
  [role='alert']:empty {
    display: none;
  }
</style>
