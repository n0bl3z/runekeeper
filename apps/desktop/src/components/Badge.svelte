<script lang="ts">
  import type { Component, Snippet } from 'svelte';
  import { CircleCheck, CircleX, Info, TriangleAlert } from '../lib/icons';

  /** Статус всегда читается без цвета: иконка и текст обязательны. */
  let {
    tone = 'neutral',
    icon,
    children,
  }: {
    tone?: 'ok' | 'warning' | 'blocker' | 'info' | 'neutral';
    icon?: Component;
    children: Snippet;
  } = $props();

  const icons = { ok: CircleCheck, warning: TriangleAlert, blocker: CircleX, info: Info };
  const Icon = $derived(icon ?? (tone === 'neutral' ? undefined : icons[tone]));
</script>

<span class="badge {tone}">
  {#if Icon}<Icon />{/if}
  {@render children()}
</span>

<style>
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 27px;
    padding: 3px 9px;
    border: 1px solid var(--line);
    border-radius: var(--r-badge);
    background: #1d2326;
    color: var(--text-2);
    font-size: var(--fs-small);
    font-weight: 500;
    line-height: 1.3;
    white-space: nowrap;
  }
  .badge :global(svg) {
    width: 15px;
    height: 15px;
  }
  .ok {
    background: var(--ok-wash);
    border-color: var(--ok-line);
    color: var(--ok);
  }
  .warning {
    background: var(--warn-wash);
    border-color: var(--warn-line);
    color: var(--warn);
  }
  .blocker {
    background: var(--err-wash);
    border-color: var(--err-line);
    color: var(--err);
  }
</style>
