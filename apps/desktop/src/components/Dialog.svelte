<script lang="ts">
  import type { Snippet } from 'svelte';
  import { t } from '../lib/i18n';
  import { X } from '../lib/icons';
  import Button from './Button.svelte';

  /** Нативный <dialog>: Escape, ловушка фокуса и возврат фокуса работают сами. */
  let {
    title,
    wide = false,
    onclose,
    children,
    footer,
  }: {
    title: string;
    wide?: boolean;
    onclose: () => void;
    children: Snippet;
    footer?: Snippet;
  } = $props();

  let dialog: HTMLDialogElement;
  const id = $props.id();

  $effect(() => {
    const opener = document.activeElement;
    dialog.showModal();
    return () => {
      dialog.close();
      if (opener instanceof HTMLElement) opener.focus();
    };
  });
</script>

<dialog
  bind:this={dialog}
  class={{ wide }}
  aria-labelledby={id}
  oncancel={(e) => {
    if (e.target !== dialog) return;
    e.preventDefault();
    onclose();
  }}
>
  <header class="row spread">
    <h2 {id} class="clamp">{title}</h2>
    <Button variant="ghost" small icon={X} label={t.common.close} onclick={onclose} />
  </header>
  <div class="body stack">{@render children()}</div>
  {#if footer}<footer class="row wrap">{@render footer()}</footer>{/if}
</dialog>

<style>
  dialog {
    width: min(560px, calc(100vw - 48px));
    max-height: calc(100vh - 48px);
    padding: 0;
    overflow: hidden;
    background: var(--surface-2);
    color: var(--text);
    border: 1px solid var(--gold-line);
    border-radius: 12px;
    box-shadow: 0 24px 80px #000a;
  }
  dialog[open] {
    display: flex;
    flex-direction: column;
  }
  dialog.wide {
    width: min(860px, calc(100vw - 48px));
  }
  dialog::backdrop {
    background: #06090acc;
  }
  header {
    padding: var(--s4) var(--s4) var(--s3) var(--s5);
  }
  .body {
    padding: var(--s1) var(--s5) var(--s5);
    overflow-y: auto;
  }
  footer {
    justify-content: flex-end;
    padding: var(--s3) var(--s5);
    border-top: 1px solid var(--line);
    background: var(--surface-1);
  }
</style>
