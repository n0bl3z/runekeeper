<script lang="ts">
  import type { Feature } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Notice from './Notice.svelte';

  /** Подтверждение опасного действия: последствия, отмена первой, действие названо глаголом. */
  let {
    title,
    body,
    action,
    feature,
    onconfirm,
    onclose,
  }: {
    title: string;
    body: string;
    action: string;
    feature?: Feature;
    onconfirm?: () => void;
    onclose: () => void;
  } = $props();
</script>

<Dialog {title} {onclose}>
  <p>{body}</p>
  {#if feature}
    <Notice tone="locked">
      {t.lockedReason(t.locked[feature].title, t.locked[feature].stage)}
    </Notice>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button
      variant="danger"
      {feature}
      onclick={() => {
        onconfirm?.();
        onclose();
      }}
    >
      {action}
    </Button>
  {/snippet}
</Dialog>
