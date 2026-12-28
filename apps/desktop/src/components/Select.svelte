<script lang="ts" generics="V extends string">
  import type { Component } from 'svelte';
  import { ChevronDown } from '../lib/icons';

  let {
    label,
    value = $bindable(),
    options,
    icon: Icon,
    inline = false,
    bare = false,
    onchange,
  }: {
    label: string;
    value: V;
    options: { value: V; label: string }[];
    icon?: Component;
    inline?: boolean;
    /** Подпись только для экранного диктора: в таблице её заменяет заголовок. */
    bare?: boolean;
    onchange?: (value: V) => void;
  } = $props();
</script>

<label class={{ inline }}>
  <span class={bare ? 'sr-only' : 'small muted'}>{label}</span>
  <span class="box">
    {#if Icon}<Icon />{/if}
    <select
      {value}
      class={{ pad: !!Icon }}
      onchange={(e) => {
        value = e.currentTarget.value as V;
        onchange?.(value);
      }}
    >
      {#each options as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
    </select>
    <ChevronDown size={17} class="chevron" />
  </span>
</label>

<style>
  label {
    display: grid;
    gap: 6px;
    min-width: 0;
  }
  .inline {
    display: flex;
    align-items: center;
    gap: var(--s3);
  }
  .inline > .small {
    white-space: nowrap;
  }
  .box {
    position: relative;
    display: block;
    min-width: 0;
    flex: 1;
  }
  .box > :global(svg) {
    position: absolute;
    top: 50%;
    left: 12px;
    width: 18px;
    height: 18px;
    translate: 0 -50%;
    pointer-events: none;
  }
  .box > :global(svg.chevron) {
    left: auto;
    right: 11px;
    color: var(--text-2);
  }
  select {
    appearance: none;
    width: 100%;
    height: 40px;
    padding: 0 36px 0 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    background: #12171a;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
  }
  select.pad {
    padding-left: 40px;
  }
  select:hover {
    border-color: #687073;
  }
</style>
