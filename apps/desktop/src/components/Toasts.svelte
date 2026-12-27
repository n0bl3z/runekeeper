<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { CircleX, Info } from '../lib/icons';
  import Button from './Button.svelte';
  import { X } from '../lib/icons';

  let root: HTMLElement;

  // Popover поднимает уведомления над открытым <dialog>; повторный показ нужен, чтобы оказаться выше него.
  $effect(() => {
    const show = app.toasts.length > 0;
    if (root.matches(':popover-open')) root.hidePopover();
    if (show) root.showPopover();
  });
</script>

<div class="toasts" popover="manual" role="status" aria-label={t.shell.notices} bind:this={root}>
  {#each app.toasts as toast (toast.id)}
    <div class="toast {toast.tone}">
      {#if toast.tone === 'error'}<CircleX size={19} />{:else}<Info size={19} />{/if}
      <span class="grow">{toast.text}</span>
      <Button
        variant="ghost"
        small
        icon={X}
        label={t.common.close}
        onclick={() => app.dismiss(toast.id)}
      />
    </div>
  {/each}
</div>

<style>
  .toasts {
    inset: auto 24px 24px auto;
    width: 400px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--text);
    overflow: visible;
  }
  .toast {
    display: flex;
    align-items: center;
    gap: var(--s3);
    margin-top: var(--s2);
    padding: 6px 6px 6px var(--s4);
    background: #20272a;
    border: 1px solid var(--gold-line);
    border-radius: var(--r-control);
    box-shadow: 0 10px 30px #0009;
    font-size: var(--fs-small);
  }
  .toast > :global(svg) {
    color: var(--gold);
  }
  .error {
    border-color: var(--err-line);
  }
  .error > :global(svg) {
    color: var(--err);
  }
</style>
