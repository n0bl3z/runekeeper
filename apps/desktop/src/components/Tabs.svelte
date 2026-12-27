<script lang="ts" generics="V extends string">
  import type { Component } from 'svelte';

  let {
    label,
    value = $bindable(),
    tabs,
    segmented = false,
    panel,
  }: {
    label: string;
    value: V;
    tabs: { value: V; label: string; icon?: Component }[];
    segmented?: boolean;
    /** id области, которую переключают вкладки. */
    panel: string;
  } = $props();

  function onkeydown(e: KeyboardEvent) {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const at = tabs.findIndex((x) => x.value === value);
    const next = (at + step + tabs.length) % tabs.length;
    value = tabs[next].value;
    (e.currentTarget as HTMLElement).querySelectorAll('button')[next].focus();
  }
</script>

<div role="tablist" tabindex="-1" aria-label={label} class={{ segmented }} {onkeydown}>
  {#each tabs as tab (tab.value)}
    <button
      role="tab"
      aria-selected={value === tab.value}
      aria-controls={panel}
      tabindex={value === tab.value ? 0 : -1}
      onclick={() => (value = tab.value)}
    >
      {#if tab.icon}<tab.icon />{/if}
      {tab.label}
    </button>
  {/each}
</div>

<style>
  div {
    display: flex;
    border-bottom: 1px solid var(--line);
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    min-height: 48px;
    padding: 0 22px;
    border: 0;
    border-bottom: 3px solid transparent;
    margin-bottom: -1px;
    background: none;
    color: var(--text-2);
    font-weight: 500;
  }
  button :global(svg) {
    width: 20px;
    height: 20px;
  }
  button:hover {
    color: var(--text);
  }
  button[aria-selected='true'] {
    border-bottom-color: var(--gold);
    color: var(--gold-bright);
    font-weight: 600;
  }
  button:focus-visible {
    outline-offset: -3px;
  }
  .segmented {
    width: fit-content;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    overflow: hidden;
  }
  .segmented button {
    min-width: 170px;
    min-height: 42px;
    margin: 0;
    border-bottom: 0;
  }
  .segmented button + button {
    border-left: 1px solid var(--line-strong);
  }
  .segmented button[aria-selected='true'] {
    background: linear-gradient(90deg, #6d5835, #54452c);
    color: #fff6df;
  }
</style>
