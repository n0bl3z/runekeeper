<script lang="ts">
  import type { Snippet } from 'svelte';
  import { CircleX, Info, Lock, TriangleAlert } from '../lib/icons';

  let {
    tone = 'info',
    children,
  }: { tone?: 'info' | 'warning' | 'blocker' | 'locked'; children: Snippet } = $props();
  const icons = { info: Info, warning: TriangleAlert, blocker: CircleX, locked: Lock };
  const Icon = $derived(icons[tone]);
</script>

<div class="notice {tone}">
  <Icon size={19} aria-hidden="true" />
  <div class="grow">{@render children()}</div>
</div>

<style>
  .notice {
    display: flex;
    align-items: flex-start;
    gap: var(--s3);
    padding: 11px var(--s4);
    border: 1px solid var(--line);
    border-radius: var(--r-control);
    background: #13181a;
    color: var(--text-2);
    font-size: var(--fs-small);
  }
  .notice :global(svg) {
    margin-top: 1px;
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
  .locked {
    border-style: dashed;
    border-color: var(--line-strong);
  }
</style>
