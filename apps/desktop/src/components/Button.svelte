<script lang="ts">
  import type { Component, Snippet } from 'svelte';
  import { app } from '../lib/app.svelte';
  import type { Feature } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { Lock } from '../lib/icons';

  let {
    variant = 'secondary',
    icon: Icon,
    label,
    feature,
    href,
    disabled = false,
    small = false,
    type = 'button',
    onclick,
    children,
  }: {
    variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
    icon?: Component;
    /** Имя для кнопки без текста. */
    label?: string;
    /** Функция ядра. Пока её нет, кнопка видна с замком и объясняет причину. */
    feature?: Feature;
    href?: string;
    disabled?: boolean;
    small?: boolean;
    type?: 'button' | 'submit';
    onclick?: (e: MouseEvent) => void;
    children?: Snippet;
  } = $props();

  const locked = $derived(!!feature && !app.can(feature));
  const reason = $derived(
    locked && feature
      ? t.lockedReason(t.locked[feature].title, t.locked[feature].stage)
      : undefined,
  );

  const id = $props.id();

  function click(e: MouseEvent) {
    if (locked && feature) {
      e.preventDefault();
      app.explainLock(feature);
    } else onclick?.(e);
  }
</script>

{#snippet content()}
  {#if locked}<Lock size={16} aria-hidden="true" />{:else if Icon}<Icon />{/if}
  {#if children}<span>{@render children()}</span>{/if}
{/snippet}

{#if href && !locked}
  <a
    class={['btn', variant, { small, bare: !children }]}
    {href}
    {onclick}
    aria-label={label}
    title={label}
  >
    {@render content()}
  </a>
{:else}
  <button
    class={['btn', variant, { small, locked, bare: !children }]}
    {type}
    {disabled}
    aria-label={label}
    aria-disabled={locked || undefined}
    aria-describedby={reason ? id : undefined}
    title={reason ?? label}
    onclick={click}
  >
    {@render content()}
  </button>
  {#if reason}<span {id} hidden>{reason}</span>{/if}
{/if}

<style>
  .btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    min-height: var(--control);
    padding: 6px 18px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    background: #151a1d;
    color: var(--text);
    font-weight: 600;
    line-height: 1.25;
    text-align: center;
    transition:
      background 0.12s,
      border-color 0.12s;
  }
  .btn :global(svg) {
    width: 19px;
    height: 19px;
    stroke-width: 1.8;
  }
  .btn:hover {
    background: var(--surface-3);
    border-color: #687073;
  }
  .primary {
    background: linear-gradient(180deg, #dfb96f, var(--gold-deep));
    border-color: #e2c07c;
    color: var(--gold-ink);
  }
  .primary:hover {
    background: linear-gradient(180deg, #ecca86, #cda25a);
    border-color: var(--gold-bright);
  }
  .danger {
    background: var(--err-wash);
    border-color: var(--err-line);
    color: var(--err);
  }
  .danger:hover {
    background: #45262a;
    border-color: var(--err);
  }
  .ghost {
    background: none;
    border-color: transparent;
    color: var(--text-2);
  }
  .ghost:hover {
    border-color: transparent;
    color: var(--text);
  }
  .small {
    min-height: 38px;
    padding: 4px 12px;
    font-size: var(--fs-small);
  }
  .bare {
    width: var(--control);
    padding: 0;
  }
  .bare.small {
    width: 38px;
  }
  .locked,
  .locked:hover {
    background: #14191b;
    border: 1px dashed var(--line-strong);
    color: var(--text-2);
    cursor: help;
  }
  .locked.ghost {
    border-color: transparent;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
</style>
