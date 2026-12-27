<script lang="ts">
  import type { Snippet } from 'svelte';
  let { title, subtitle, children }: { title: string; subtitle?: string; children?: Snippet } =
    $props();
</script>

<div class="head row wrap spread">
  <div class="grow">
    <h1>{title}</h1>
    {#if subtitle}<p class="muted">{subtitle}</p>{/if}
  </div>
  {#if children}<div class="row wrap">{@render children()}</div>{/if}
</div>

<style>
  p {
    margin-top: 2px;
  }
</style>
