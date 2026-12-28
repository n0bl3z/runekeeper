<script lang="ts">
  import { tick } from 'svelte';
  import { backend } from '../lib/api';
  import type { Id, Profile } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Check, GripVertical, Minus } from '../lib/icons';
  import { href } from '../lib/router.svelte';
  import Badge from './Badge.svelte';
  import Cover from './Cover.svelte';
  import Toggle from './Toggle.svelte';

  /** Моды профиля в порядке загрузки. detailed добавляет источник, зависимости и совместимость. */
  let {
    profile,
    visible,
    conflicts = new Set(),
    detailed = false,
  }: {
    profile: Profile;
    /** Фильтр. Пока он задан, порядок менять нельзя: соседи не видны. */
    visible?: Set<Id>;
    conflicts?: Set<Id>;
    detailed?: boolean;
  } = $props();

  /** Порядок до ответа ядра. */
  let draft = $state<Id[] | null>(null);
  let dragging = $state<Id | null>(null);
  /** Место, куда попадёт мод. Строки двигаются только после отпускания: иначе DOM теряет захват указателя. */
  let target = $state(-1);
  let announce = $state('');
  let body: HTMLElement;

  const saved = $derived(profile.mods.map((m) => m.modId));
  const order = $derived(draft ?? saved);
  const rows = $derived(
    order.flatMap((id, i) => {
      const mod = app.mod(id);
      const entry = profile.mods.find((m) => m.modId === id);
      if (!mod || !entry || (visible && !visible.has(id))) return [];
      const own = mod.versions.find((v) => v.id === entry.versionId);
      const version = own?.label ?? mod.version;
      const links = (own?.dependencies ?? mod.dependencies).length;
      const other = mod.versions.find((v) => v.id !== entry.versionId)?.id;
      return [{ mod, version, links, other, enabled: entry.enabled, position: i + 1 }];
    }),
  );

  function moved(id: Id, to: number): Id[] {
    const next = order.filter((x) => x !== id);
    next.splice(to, 0, id);
    return next;
  }

  async function commit(next: Id[], id: Id) {
    draft = next;
    if (next.join() === saved.join()) {
      draft = null;
      return;
    }
    announce = t.mods.moved(app.mod(id)?.name ?? id, next.indexOf(id) + 1);
    await app.act(() => backend.setLoadOrder(profile.id, next));
    if (draft?.join() === next.join()) draft = null;
  }

  async function onkeydown(e: KeyboardEvent, id: Id) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step || visible) return;
    e.preventDefault();
    const handle = e.currentTarget as HTMLElement;
    const to = order.indexOf(id) + step;
    if (to < 0 || to >= order.length) return;
    void commit(moved(id, to), id);
    await tick();
    handle.focus();
  }

  function onpointerdown(e: PointerEvent, id: Id) {
    if (visible || e.button !== 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragging = id;
    target = order.indexOf(id);
  }

  function onpointermove(e: PointerEvent) {
    if (!dragging) return;
    const middles = [...body.children].map((row) => {
      const box = row.getBoundingClientRect();
      return box.top + box.height / 2;
    });
    const from = order.indexOf(dragging);
    let to = from;
    while (to > 0 && e.clientY < middles[to - 1]) to--;
    while (to < order.length - 1 && e.clientY > middles[to + 1]) to++;
    target = to;
  }

  function drop(save: boolean) {
    const id = dragging;
    dragging = null;
    if (id && save && target !== order.indexOf(id)) void commit(moved(id, target), id);
  }
</script>

<p class="sr-only" aria-live="polite">{announce}</p>
<table>
  <thead>
    <tr>
      <th class="num">{t.mods.order}</th>
      <th class="grip"><span class="sr-only">{t.profiles.reasons['order-changed']}</span></th>
      <th class="tick"><span class="sr-only">{t.common.status}</span></th>
      <th>{t.mods.name}</th>
      <th class="ver">{t.common.version}</th>
      {#if detailed}
        <th class="deps">{t.mods.deps}</th>
        <th class="compat">{t.mods.compat}</th>
      {/if}
      <th class="state">{t.common.status}</th>
    </tr>
  </thead>
  <tbody bind:this={body}>
    {#each rows as { mod, version, links, other, enabled, position } (mod.id)}
      {const shift = $derived(
        dragging && target === position - 1 ? target - order.indexOf(dragging) : 0,
      )}
      <tr
        class={{
          dragging: dragging === mod.id,
          off: !enabled,
          before: shift < 0,
          after: shift > 0,
        }}
      >
        <td class="num">{position}</td>
        <td class="grip">
          <button
            class="handle"
            aria-label={t.mods.drag(mod.name, position)}
            disabled={!!visible}
            title={visible ? t.mods.orderFiltered : t.mods.orderHint}
            onkeydown={(e) => onkeydown(e, mod.id)}
            onpointerdown={(e) => onpointerdown(e, mod.id)}
            {onpointermove}
            onpointerup={() => drop(true)}
            onpointercancel={() => drop(false)}
          >
            <GripVertical size={19} />
          </button>
        </td>
        <td class="tick">
          <Toggle
            checked={enabled}
            label={t.mods.toggle(mod.name)}
            onchange={(on) =>
              on
                ? app.act(() => backend.setModEnabled(profile.id, mod.id, true))
                : app.switchOff(profile.id, mod.id, '')}
          />
        </td>
        <td>
          <div class="row name">
            <span class="thumb"><Cover cover={mod.cover} thumb /></span>
            <span class="grow">
              <a class="clamp" href={href('mods', mod.id)} title={mod.name}>{mod.name}</a>
              {#if detailed}
                <span class="small muted">
                  {t.sources[mod.source]}{#if mod.kind !== 'ordinary' && mod.kind !== 'unknown'},
                    {t.kinds[mod.kind]}{/if}
                </span>
              {/if}
            </span>
            {#if conflicts.has(mod.id)}
              <a
                class="conflict"
                href={href('doctor', profile.id)}
                aria-label={t.mods.conflictOpen(mod.name)}
              >
                <Badge tone="warning">{t.mods.conflict}</Badge>
              </a>
            {/if}
          </div>
        </td>
        <td class="ver muted">
          <span class="clamp" title={version}>{version}</span>
          {#if detailed && other}
            <button
              class="switch small"
              aria-label="{t.versions.open} {mod.name}"
              onclick={() =>
                (app.changing = {
                  profileId: profile.id,
                  change: { kind: 'set', modId: mod.id, versionId: other },
                })}
            >
              {t.versions.open}
            </button>
          {/if}
        </td>
        {#if detailed}
          <td class="deps muted">{links}</td>
          <td class="compat">
            <Badge
              tone={mod.compatibility === 'compatible'
                ? 'ok'
                : mod.compatibility === 'partial'
                  ? 'warning'
                  : 'neutral'}
            >
              {t.compatibility[mod.compatibility]}
            </Badge>
          </td>
        {/if}
        <td class="state">
          {#if enabled}<Badge tone="ok" icon={Check}>{t.mods.enabled}</Badge>
          {:else}<Badge icon={Minus}>{t.mods.disabled}</Badge>{/if}
        </td>
      </tr>
    {/each}
  </tbody>
</table>

<style>
  table {
    width: 100%;
    border-spacing: 0;
    table-layout: fixed;
  }
  th {
    height: 42px;
    padding: 0 var(--s2);
    background: #1c2225;
    color: var(--text-2);
    font-size: var(--fs-small);
    font-weight: 500;
    text-align: left;
  }
  th:first-child {
    border-top-left-radius: 9px;
  }
  th:last-child {
    border-top-right-radius: 9px;
  }
  td {
    height: 58px;
    padding: 6px var(--s2);
    border-top: 1px solid var(--line);
  }
  tbody tr:hover {
    background: #1a2023;
  }
  .dragging,
  tbody tr.dragging:hover {
    background: var(--gold-wash);
    box-shadow: inset 0 0 0 1px var(--gold);
  }
  .before td {
    box-shadow: inset 0 2px var(--gold-bright);
  }
  .after td {
    box-shadow: inset 0 -2px var(--gold-bright);
  }
  .off .name {
    opacity: 0.68;
  }
  .num {
    width: 46px;
    text-align: center;
  }
  .grip {
    width: 46px;
  }
  .tick {
    width: 54px;
  }
  .ver {
    width: 116px;
  }
  .switch {
    min-height: 26px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--gold-bright);
    text-align: left;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .deps {
    width: 112px;
  }
  .compat {
    width: 176px;
  }
  .state {
    width: 138px;
  }
  .handle {
    display: grid;
    place-items: center;
    width: 38px;
    height: 40px;
    padding: 0;
    border: 0;
    border-radius: 5px;
    background: none;
    color: var(--text-2);
    cursor: grab;
    touch-action: none;
  }
  .handle:disabled {
    opacity: 0.3;
    cursor: not-allowed;
  }
  .dragging .handle {
    cursor: grabbing;
  }
  .thumb {
    width: 44px;
    height: 44px;
    flex: none;
  }
  .name a:not(.conflict) {
    padding-block: 3px;
    font-weight: 600;
    line-height: 1.3;
  }
  .name a:hover {
    color: var(--gold-bright);
  }
  .name .conflict {
    flex: none;
  }
  /* Узкое окно: название важнее обложки, отметка о конфликте уходит под него. */
  @media (max-width: 1250px) {
    .thumb {
      display: none;
    }
    .name {
      flex-wrap: wrap;
      gap: 4px;
    }
    .name .grow {
      flex-basis: 100%;
    }
    .deps {
      width: 98px;
    }
  }
</style>
