<script lang="ts">
  import { backend } from '../lib/api';
  import type { SavedRecipe, SettingValue } from '../lib/api/types';
  import { app, type PickedRecipe } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { FlaskConical } from '../lib/icons';
  import { errorText } from '../lib/text';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import NeedsList from './NeedsList.svelte';
  import Notice from './Notice.svelte';
  import PartsList from './PartsList.svelte';

  /** Чужой рецепт: что внутри, что он изменит, и сохранение. Отклонённый показывает причину. */
  let {
    picked,
    source,
    onsaved,
    onclose,
  }: {
    picked: PickedRecipe;
    /** SHA-256 источника, открытого в мастере. */
    source?: string;
    onsaved?: (recipe: SavedRecipe) => void;
    onclose: () => void;
  } = $props();

  const text = t.overhaul.recipe;
  const found = $derived(picked.found);
  let busy = $state(false);

  const show = (value: SettingValue) =>
    typeof value === 'boolean' ? (value ? t.overhaul.on : t.overhaul.off) : String(value);

  async function save() {
    if (!found) return;
    busy = true;
    const done = await app.act(() => backend.saveRecipe(found.id), text.done);
    busy = false;
    // Номер одноразовый: после отказа файл выбирают заново.
    if (done) onsaved?.(done.value);
    onclose();
  }
</script>

<Dialog title={text.title} wide {onclose}>
  {#if picked.error}
    {const reason = $derived(errorText(picked.error))}
    <Notice tone="blocker">
      <strong>{reason.title}</strong>
      <p>{reason.body}</p>
      <code class="small">{picked.error.details}</code>
    </Notice>
  {:else if found}
    <div class="row wrap">
      <Badge tone="warning" icon={FlaskConical}>{text.untested}</Badge>
      <p class="grow muted">{text.intro}</p>
    </div>
    <dl class="small">
      <dt>{text.mod}</dt>
      <dd>{found.name ?? text.unknownMod}</dd>
      <dt>{text.release}</dt>
      <dd>{found.version}</dd>
      <dt>{text.edition}</dt>
      <dd>{found.recipeVersion}</dd>
      <dt>{text.source}</dt>
      <dd>{found.provider} <code>{found.modId}</code></dd>
      <dt>{t.overhaul.hash}</dt>
      <dd><code>{found.hash}</code></dd>
    </dl>
    {#if !source}<Notice>{text.apply}</Notice>
    {:else if source === found.hash}<Notice>{text.fits}</Notice>
    {:else}<Notice tone="warning">{text.other}</Notice>{/if}
    {#if found.saved}<Notice>{text.saved}</Notice>
    {:else if found.current !== null}
      <Notice tone="warning">
        {found.current > found.recipeVersion
          ? text.older(found.current)
          : text.newer(found.current)}
      </Notice>
    {/if}
    {#if found.claims}<p class="small muted">{text.claims(found.claims)}</p>{/if}
    <section class="stack part">
      <h3>{t.overhaul.parts}</h3>
      <PartsList parts={found.components} />
    </section>
    <section class="stack part">
      <h3>{text.rules}</h3>
      {#if found.rules.length}
        <ul class="card small">
          {#each found.rules as rule (rule.file + rule.key + rule.mandatory)}
            <li>
              <code>{rule.key}</code>
              <span>
                {rule.mandatory ? text.only : text.oneOf}:
                <strong>{rule.values.map(show).join(', ')}</strong>
              </span>
              <code class="muted">{rule.file}</code>
            </li>
          {/each}
        </ul>
      {:else}<p class="small muted">{text.noRules}</p>{/if}
    </section>
    <section class="stack part">
      <h3>{t.overhaul.needsList}</h3>
      <NeedsList needs={found.needs} />
    </section>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>{found ? t.common.cancel : t.common.close}</Button>
    {#if found}
      <Button variant="primary" disabled={busy || found.saved} onclick={save}>{text.save}</Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .part {
    gap: var(--s2);
  }
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 6px var(--s4);
  }
  dt {
    color: var(--text-2);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  li {
    display: grid;
    grid-template-columns: 1fr 1fr 1.4fr;
    gap: var(--s3);
    padding: 9px var(--s3);
    overflow-wrap: anywhere;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
</style>
