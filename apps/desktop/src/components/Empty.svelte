<script lang="ts">
  import type { Component, Snippet } from 'svelte';

  let {
    icon: Icon,
    title,
    body,
    children,
  }: { icon: Component; title: string; body: string; children?: Snippet } = $props();
</script>

<div class="empty">
  <div class="mark" aria-hidden="true"><Icon /></div>
  <h2>{title}</h2>
  <p class="muted">{body}</p>
  {#if children}<div class="row wrap actions">{@render children()}</div>{/if}
</div>

<style>
  .empty {
    display: grid;
    justify-items: center;
    align-content: center;
    gap: var(--s2);
    min-height: 260px;
    padding: var(--s6);
    text-align: center;
  }
  p {
    max-width: 52ch;
  }
  .mark {
    display: grid;
    place-items: center;
    width: 64px;
    height: 64px;
    margin-bottom: var(--s2);
    border: 1px solid var(--gold-line);
    border-radius: 50%;
    color: var(--gold);
  }
  .mark :global(svg) {
    width: 28px;
    height: 28px;
    stroke-width: 1.5;
  }
  .actions {
    justify-content: center;
    margin-top: var(--s3);
  }
</style>
