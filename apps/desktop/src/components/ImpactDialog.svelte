<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import ImpactList from './ImpactList.svelte';

  /** Предупреждение перед выключением мода, от которого зависят другие. */
  let { impact }: { impact: NonNullable<typeof app.impact> } = $props();

  const name = $derived(app.mod(impact.modId)?.name ?? t.common.unknown);
  const close = () => (app.impact = null);
  function confirm() {
    void app.applySwitchOff(impact);
    close();
  }
</script>

<Dialog title={impact.remove ? t.deps.leaveTitle(name) : t.deps.offTitle(name)} onclose={close}>
  <ImpactList issues={impact.issues} onleave={close} />
  <p class="muted">{t.deps.offBody}</p>
  {#snippet footer()}
    <Button onclick={close}>{t.common.cancel}</Button>
    <Button variant="danger" onclick={confirm}>
      {impact.remove ? t.deps.leave : t.deps.off}
    </Button>
  {/snippet}
</Dialog>
