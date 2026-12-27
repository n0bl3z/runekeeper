<script lang="ts">
  import type { Component } from 'svelte';
  import type { Feature } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { EllipsisVertical, Lock } from '../lib/icons';
  import Button from './Button.svelte';

  export interface MenuItem {
    label: string;
    icon?: Component;
    feature?: Feature;
    danger?: boolean;
    run?: () => void;
  }

  let {
    label,
    items,
    text,
    primary = false,
    icon = EllipsisVertical,
  }: {
    label: string;
    items: MenuItem[];
    text?: string;
    primary?: boolean;
    icon?: Component;
  } = $props();

  let open = $state(false);
  let root: HTMLElement;
  let list = $state<HTMLElement>();

  $effect(() => {
    list?.querySelector('button')?.focus();
  });

  function close() {
    open = false;
    root.querySelector('button')?.focus();
  }

  function onkeydown(e: KeyboardEvent) {
    if (!open || !list) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
      return;
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const buttons = [...list.querySelectorAll('button')];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    buttons[(at + step + buttons.length) % buttons.length].focus();
  }

  function choose(item: MenuItem) {
    close();
    if (item.feature && !app.can(item.feature)) app.explainLock(item.feature);
    else item.run?.();
  }
</script>

<svelte:window onpointerdown={(e) => open && !root.contains(e.target as Node) && (open = false)} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="menu"
  bind:this={root}
  {onkeydown}
  onfocusout={(e) => {
    if (e.relatedTarget && !root.contains(e.relatedTarget as Node)) open = false;
  }}
>
  {#if text}
    <Button variant={primary ? 'primary' : 'secondary'} {icon} onclick={() => (open = !open)}>
      {text}
    </Button>
  {:else}
    <Button variant="ghost" small {icon} {label} onclick={() => (open = !open)} />
  {/if}
  {#if open}
    <div class="list" role="menu" aria-label={label} bind:this={list}>
      {#each items as item (item.label)}
        {const locked = $derived(!!item.feature && !app.can(item.feature))}
        <button
          role="menuitem"
          tabindex="-1"
          class={{ danger: item.danger, locked }}
          aria-disabled={locked || undefined}
          onclick={() => choose(item)}
        >
          {#if locked}<Lock size={16} />{:else if item.icon}<item.icon />{/if}
          <span class="grow">{item.label}</span>
          {#if locked && item.feature}<small>{t.stage(t.locked[item.feature].stage)}</small>{/if}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .menu {
    position: relative;
  }
  .list {
    position: absolute;
    z-index: 20;
    top: calc(100% + 4px);
    right: 0;
    min-width: 250px;
    max-width: 360px;
    padding: 5px;
    background: #1b2124;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    box-shadow: 0 12px 32px #000a;
  }
  .list button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 42px;
    padding: 6px 10px;
    border: 0;
    border-radius: 5px;
    background: none;
    text-align: left;
  }
  .list button:hover,
  .list button:focus-visible {
    background: var(--surface-3);
  }
  .list button :global(svg) {
    width: 17px;
    height: 17px;
  }
  .list .danger {
    color: var(--err);
  }
  .list .locked {
    color: var(--text-3);
    cursor: help;
  }
  small {
    font-size: 12.5px;
  }
</style>
