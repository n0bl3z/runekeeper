<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { backend } from '../lib/api';
  import type { NewProfile } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { go } from '../lib/router.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import ProfileForm from './ProfileForm.svelte';

  let { onclose }: { onclose: () => void } = $props();
  const formId = $props.id();
  let runtimeReady = $state(true);

  async function create(input: NewProfile) {
    const result = await app.act(
      () => backend.createProfile(input),
      t.profiles.created(input.name),
    );
    if (!result) return;
    onclose();
    go('profiles', result.value);
  }
</script>

<Dialog title={t.profiles.create} wide {onclose}>
  <ProfileForm id={formId} onsubmit={create} bind:runtimeReady />
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button
      variant="primary"
      disabled={!runtimeReady}
      onclick={() => (document.getElementById(formId) as HTMLFormElement).requestSubmit()}
    >
      {t.profiles.create}
    </Button>
  {/snippet}
</Dialog>
