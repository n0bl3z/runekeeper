<script lang="ts">
  import RuntimeSelect from './RuntimeSelect.svelte';
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { Profile } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Select from './Select.svelte';

  let { profile }: { profile: Profile } = $props();
  let form = $state(
    untrack(() => ({
      name: profile.name,
      installationId: profile.installationId,
      runtimeId: profile.runtimeId,
    })),
  );
  const problem = $derived.by(() => {
    const name = form.name.trim().toLocaleLowerCase();
    if (!name) return t.profiles.nameRequired;
    return app.profiles.some((p) => p.id !== profile.id && p.name.toLocaleLowerCase() === name)
      ? t.profiles.nameTaken
      : null;
  });
  const id = $props.id();

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (problem || !form.runtimeId) return;
    const patch = { ...$state.snapshot(form), name: form.name.trim() };
    void app.act(() => backend.updateProfile(profile.id, patch), t.profiles.saved);
  }
</script>

<form class="stack" onsubmit={submit}>
  <label class="field">
    <span class="small muted">{t.profiles.name}</span>
    <input
      class="input"
      bind:value={form.name}
      maxlength="80"
      aria-invalid={!!problem}
      aria-describedby="{id}-error"
    />
  </label>
  {#if problem}<p id="{id}-error" class="small blocker" role="alert">{problem}</p>{/if}
  <Select
    label={t.profiles.installation}
    bind:value={form.installationId}
    options={app.installations.map((i) => ({ value: i.id, label: i.name }))}
  />
  <RuntimeSelect installationId={form.installationId} bind:value={form.runtimeId} />
  <div class="row">
    <p class="grow">
      <span class="small muted">{t.profiles.engine}</span><br />ME3 {profile.engineVersion ??
        t.common.notSelected}
    </p>
    {#if !profile.engineVersion}
      <Button small feature="engine" onclick={() => (app.engineOpen = true)}>
        {t.engine.open}
      </Button>
    {/if}
  </div>
  <div>
    <Button variant="primary" type="submit" disabled={!!problem || !form.runtimeId}>
      {t.profiles.save}
    </Button>
  </div>
</form>

<style>
  form {
    max-width: 560px;
  }
  .field {
    display: grid;
    gap: 6px;
  }
</style>
