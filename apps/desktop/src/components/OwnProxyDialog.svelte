<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { BackendError, LoadOrder, OwnProxy, PickedProxy } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { X } from '../lib/icons';
  import { go } from '../lib/router.svelte';
  import { errorText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Notice from './Notice.svelte';
  import Select from './Select.svelte';
  import Toggle from './Toggle.svelte';

  /** Добавление и правка своей DLL. Рецепт с хешами собирает ядро. */
  let { item, onclose }: { item: OwnProxy | null; onclose: () => void } = $props();

  let dll = $state.raw<PickedProxy | null>(null);
  let added = $state.raw<PickedProxy[]>([]);
  let title = $state(untrack(() => item?.title ?? ''));
  let target = $state(untrack(() => item?.target ?? ''));
  let order = $state<LoadOrder | 'none'>(
    untrack(() => (item ? (item.loadOrder ?? 'none') : 'n,b')),
  );
  let kept = $state.raw(untrack(() => item?.files ?? []));
  let trusted = $state(false);
  let busy = $state(false);
  let error = $state.raw<BackendError | null>(null);

  const ready = $derived(
    (!!item || !!dll) && !!title.trim() && /[^.].*\.dll$/i.test(target.trim()) && (!dll || trusted),
  );
  const orders = (Object.keys(t.ownProxy.dialog.orders) as (LoadOrder | 'none')[]).map((value) => ({
    value,
    label: t.ownProxy.dialog.orders[value],
  }));

  async function run(work: () => Promise<void>) {
    busy = true;
    error = null;
    try {
      await work();
    } catch (e) {
      error = toBackendError(e);
    }
    busy = false;
  }

  const pickDll = () =>
    run(async () => {
      const found = await backend.pickOwnProxy('dll');
      if (!found) return;
      dll = found;
      trusted = false;
      title ||= found.name.replace(/\.dll$/i, '');
      // Подсказка не меняет того, что человек уже указал.
      target ||= found.target ?? '';
    });

  const pick = (kind: 'file' | 'folder') =>
    run(async () => {
      const found = await backend.pickOwnProxy(kind);
      if (found) added = [...added, found];
    });

  const save = () =>
    run(async () => {
      await backend.saveOwnProxy({
        id: item?.id ?? null,
        title: title.trim(),
        target: target.trim(),
        loadOrder: order === 'none' ? null : order,
        dll: dll?.id ?? null,
        add: added.map((x) => x.id),
        remove: (item?.files ?? []).filter((path) => !kept.includes(path)),
        trusted,
      });
      app.notify(app.changed());
      app.reload();
      onclose();
    });
</script>

{#snippet entry(name: string, drop: () => void)}
  <li class="row">
    <code class="grow">{name}</code>
    <Button variant="ghost" small icon={X} label={t.ownProxy.dialog.drop(name)} onclick={drop} />
  </li>
{/snippet}

<Dialog title={item ? t.ownProxy.dialog.edit(item.title) : t.ownProxy.dialog.add} {onclose}>
  {#if error}
    <Notice tone="blocker">
      <strong>{errorText(error).title}</strong>
      <p>{errorText(error).body}</p>
      <code>{error.details}</code>
    </Notice>
  {/if}
  <div class="row wrap">
    <div class="grow">
      <span class="small muted">{t.ownProxy.dialog.dll}</span>
      <p><strong>{dll?.name ?? item?.target ?? t.ownProxy.dialog.none}</strong></p>
    </div>
    <Button small disabled={busy} onclick={pickDll}>
      {item || dll ? t.ownProxy.dialog.repick : t.ownProxy.dialog.pick}
    </Button>
  </div>
  {#if dll && !dll.peX64}<Notice tone="warning"><p>{t.ownProxy.notPe}</p></Notice>{/if}
  {#if dll && !dll.target}
    <Notice>
      <strong>{t.ownProxy.dialog.plainTitle}</strong>
      <p>{t.ownProxy.dialog.plainBody}</p>
      <Button
        small
        onclick={() => {
          onclose();
          go('browse');
        }}
      >
        {t.ownProxy.dialog.import}
      </Button>
    </Notice>
  {/if}
  <label class="field">
    <span class="small muted">{t.ownProxy.dialog.name}</span>
    <input class="input" bind:value={title} maxlength="100" autocomplete="off" />
  </label>
  <label class="field">
    <span class="small muted">{t.ownProxy.dialog.target}</span>
    <input class="input" bind:value={target} autocomplete="off" spellcheck="false" />
    <span class="small muted">{t.ownProxy.dialog.targetHint}</span>
  </label>
  <Select label={t.ownProxy.dialog.order} bind:value={order} options={orders} />
  <div class="field">
    <span class="small muted">{t.ownProxy.dialog.companions}</span>
    {#if kept.length || added.length}
      <ul>
        {#each kept as path (path)}
          {@render entry(path, () => (kept = kept.filter((x) => x !== path)))}
        {/each}
        {#each added as x (x.id)}
          {@render entry(
            x.folder ? t.ownProxy.dialog.folder(x.name, x.files) : x.name,
            () => (added = added.filter((y) => y !== x)),
          )}
        {/each}
      </ul>
    {/if}
    <div class="row wrap">
      <Button small disabled={busy} onclick={() => pick('file')}>
        {t.ownProxy.dialog.addFile}
      </Button>
      <Button small disabled={busy} onclick={() => pick('folder')}>
        {t.ownProxy.dialog.addFolder}
      </Button>
    </div>
    <p class="small muted">{t.ownProxy.dialog.companionsHint}</p>
  </div>
  <Notice tone="warning">
    <strong>{t.ownProxy.unverified}</strong>
    <p>{t.ownProxy.risk}</p>
  </Notice>
  {#if dll}
    <div class="row">
      <Toggle checked={trusted} label={t.ownProxy.dialog.trust} onchange={(on) => (trusted = on)} />
      <span aria-hidden="true">{t.ownProxy.dialog.trust}</span>
    </div>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button variant="primary" disabled={!ready || busy} onclick={save}>
      {t.ownProxy.dialog.save}
    </Button>
  {/snippet}
</Dialog>

<style>
  .field {
    display: grid;
    gap: 6px;
  }
  ul {
    max-height: 180px;
    overflow-y: auto;
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
