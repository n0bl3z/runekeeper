<script lang="ts" generics="V extends string">
  import type { Component } from 'svelte';
  import { tick } from 'svelte';
  import { Check, ChevronDown } from '../lib/icons';

  interface SelectOption<V extends string = string> {
    value: V;
    label: string;
    hint?: string;
    tone?: 'gold' | 'warning' | 'muted' | 'ok';
  }

  let {
    label,
    value = $bindable(),
    options,
    icon: Icon,
    inline = false,
    bare = false,
    disabled = false,
    onchange,
  }: {
    label: string;
    value: V;
    options: SelectOption<V>[];
    icon?: Component;
    inline?: boolean;
    /** Подпись только для экранного диктора: в таблице её заменяет заголовок. */
    bare?: boolean;
    disabled?: boolean;
    onchange?: (value: V) => void;
  } = $props();

  const uid = $props.id();
  const triggerId = `${uid}-trigger`;
  const labelId = `${uid}-label`;
  const listId = `${uid}-list`;

  let open = $state(false);
  let active = $state(0);
  let root: HTMLElement;
  let trigger: HTMLButtonElement;
  let list = $state<HTMLUListElement>();
  let box = $state({ top: 0, left: 0, width: 0, maxHeight: 320 });
  let typed = '';
  let typedAt = 0;

  const selectedIndex = $derived(
    Math.max(
      0,
      options.findIndex((o) => o.value === value),
    ),
  );
  const current = $derived(options.find((o) => o.value === value) ?? options[0]);
  const optionId = (index: number) => `${uid}-opt-${index}`;

  function place() {
    if (!trigger) return;
    const rect = trigger.getBoundingClientRect();
    const gap = 4;
    const margin = 12;
    const below = window.innerHeight - rect.bottom - margin - gap;
    const above = rect.top - margin - gap;
    const up = below < 180 && above > below;
    const maxHeight = Math.max(120, Math.min(340, up ? above : below));
    const estimated = Math.min(maxHeight, options.length * 46 + 12);
    const top = up ? Math.max(margin, rect.top - gap - estimated) : rect.bottom + gap;
    const width = Math.max(rect.width, 200);
    const left = Math.max(margin, Math.min(rect.left, window.innerWidth - width - margin));
    box = { top, left, width, maxHeight };
  }

  async function openList(startAt = selectedIndex) {
    if (disabled || !options.length) return;
    active = Math.max(0, Math.min(options.length - 1, startAt));
    place();
    open = true;
    await tick();
    scrollActive();
  }

  function closeList(refocus = false) {
    if (!open) return;
    open = false;
    if (refocus) trigger?.focus();
  }

  function commit(index: number) {
    const picked = options[index];
    closeList(true);
    if (!picked) return;
    if (picked.value !== value) {
      value = picked.value;
      onchange?.(value);
    }
  }

  function scrollActive() {
    const el = list?.children[active] as HTMLElement | undefined;
    el?.scrollIntoView?.({ block: 'nearest' });
  }

  function move(delta: number) {
    if (!options.length) return;
    active = Math.max(0, Math.min(options.length - 1, active + delta));
    scrollActive();
  }

  function typeahead(key: string) {
    const now = Date.now();
    typed = now - typedAt > 700 ? key.toLocaleLowerCase() : typed + key.toLocaleLowerCase();
    typedAt = now;
    const start = open ? active : selectedIndex;
    for (let i = 0; i < options.length; i++) {
      const idx = (start + i + (typed.length === 1 ? 1 : 0)) % options.length;
      if (options[idx].label.toLocaleLowerCase().startsWith(typed)) {
        if (open) {
          active = idx;
          scrollActive();
        } else {
          commit(idx);
        }
        return;
      }
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (disabled || !options.length) return;
    if (!open) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        void openList(selectedIndex);
      } else if (e.key === 'Home') {
        e.preventDefault();
        void openList(0);
      } else if (e.key === 'End') {
        e.preventDefault();
        void openList(options.length - 1);
      } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
        typeahead(e.key);
      }
      return;
    }

    switch (e.key) {
      case 'ArrowDown':
        e.preventDefault();
        move(1);
        break;
      case 'ArrowUp':
        e.preventDefault();
        move(-1);
        break;
      case 'Home':
        e.preventDefault();
        active = 0;
        scrollActive();
        break;
      case 'End':
        e.preventDefault();
        active = options.length - 1;
        scrollActive();
        break;
      case 'Enter':
      case ' ':
        e.preventDefault();
        commit(active);
        break;
      case 'Escape':
        e.preventDefault();
        e.stopPropagation();
        closeList(true);
        break;
      case 'Tab':
        closeList(false);
        break;
      default:
        if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
          typeahead(e.key);
        }
    }
  }
</script>

<svelte:window
  onpointerdown={(e) => open && !root.contains(e.target as Node) && closeList(false)}
  onresize={() => open && place()}
  onscroll={() => open && place()}
/>

<div
  class={{ field: true, inline }}
  bind:this={root}
  onfocusout={(e) => {
    if (open && e.relatedTarget && !root.contains(e.relatedTarget as Node)) closeList(false);
  }}
>
  <label id={labelId} for={triggerId} class={bare ? 'sr-only' : 'small muted caption'}>
    {label}
  </label>
  <div class="box">
    {#if Icon}<Icon />{/if}
    <button
      id={triggerId}
      type="button"
      class={{ trigger: true, pad: !!Icon, open }}
      role="combobox"
      aria-haspopup="listbox"
      aria-expanded={open}
      aria-controls={listId}
      aria-labelledby={labelId}
      aria-activedescendant={open ? optionId(active) : undefined}
      {disabled}
      title={current?.label ?? ''}
      bind:this={trigger}
      onclick={() => (open ? closeList(true) : void openList(selectedIndex))}
      {onkeydown}
    >
      <span class="clip">{current?.label ?? ''}</span>
      <ChevronDown size={17} class="chevron" />
    </button>

    {#if open}
      <ul
        id={listId}
        class="list"
        role="listbox"
        aria-labelledby={labelId}
        tabindex="-1"
        bind:this={list}
        style:top="{box.top}px"
        style:left="{box.left}px"
        style:width="{box.width}px"
        style:max-height="{box.maxHeight}px"
      >
        {#each options as o, i (o.value)}
          {const selected = $derived(o.value === value)}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <li
            id={optionId(i)}
            role="option"
            aria-selected={selected}
            data-value={o.value}
            class={{ option: true, active: i === active, selected }}
            onpointerenter={() => (active = i)}
            onpointerdown={(e) => e.preventDefault()}
            onclick={() => commit(i)}
          >
            <span class="check" aria-hidden="true">
              {#if selected}<Check size={15} />{/if}
            </span>
            <span class="copy">
              <span class="text">{o.label}</span>
              {#if o.hint}
                <span class={['hint', 'small', o.tone ?? 'muted']}>{o.hint}</span>
              {/if}
            </span>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .field {
    display: grid;
    gap: 6px;
    min-width: 0;
  }
  .inline {
    display: flex;
    align-items: center;
    gap: var(--s3);
  }
  .inline > .caption {
    white-space: nowrap;
  }
  .caption {
    cursor: default;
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
    color: var(--text-2);
  }
  .trigger {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s2);
    width: 100%;
    min-height: 40px;
    padding: 0 11px 0 12px;
    background: #12171a;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    color: var(--text);
    text-align: left;
  }
  .trigger.pad {
    padding-left: 40px;
  }
  .trigger:hover:not(:disabled) {
    border-color: #687073;
  }
  .trigger.open {
    border-color: var(--gold-line);
  }
  .trigger:disabled {
    opacity: 0.6;
    cursor: not-allowed;
  }
  .trigger > :global(svg.chevron) {
    color: var(--text-2);
    transition: rotate 0.12s ease;
  }
  .trigger.open > :global(svg.chevron) {
    rotate: 180deg;
  }
  .list {
    position: fixed;
    z-index: 60;
    padding: 5px;
    overflow-y: auto;
    background: #1b2124;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    box-shadow: 0 12px 32px #000a;
    font-family: var(--sans);
    font-size: var(--fs-body);
    color: var(--text);
  }
  .option {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    min-height: 38px;
    padding: 7px 10px;
    border-radius: 5px;
    cursor: pointer;
    line-height: 1.35;
  }
  .option.active {
    background: var(--surface-3);
  }
  .option.selected {
    background: var(--gold-wash);
    box-shadow: inset 3px 0 0 var(--gold);
  }
  .option.selected.active {
    background: var(--gold-wash);
    outline: 1px solid var(--gold-line);
    outline-offset: -1px;
  }
  .check {
    width: 16px;
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding-top: 3px;
    color: var(--gold);
  }
  .copy {
    display: grid;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }
  .text {
    overflow-wrap: anywhere;
  }
  .hint {
    line-height: 1.3;
  }
  @media (prefers-reduced-motion: reduce) {
    .trigger > :global(svg.chevron) {
      transition: none;
    }
  }
</style>
