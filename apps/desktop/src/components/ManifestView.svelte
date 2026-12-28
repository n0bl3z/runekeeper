<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { BuildManifest, BuildSetting, SettingValue } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { detailText, issueText } from '../lib/text';
  import NeedsList from './NeedsList.svelte';
  import Notice from './Notice.svelte';
  import PartsList from './PartsList.svelte';
  import SettingsLayers from './SettingsLayers.svelte';

  /** Манифест сборки: причины, состав, слои настроек, перекрытия и исключённые файлы. */
  let {
    manifest,
    onset,
    after,
  }: {
    manifest: BuildManifest;
    onset: (row: BuildSetting, value: SettingValue | undefined) => void;
    /** Под таблицей настроек: сохранение в готовой сборке. */
    after?: Snippet;
  } = $props();

  const hint = $derived(
    manifest.saveHint &&
      [manifest.saveHint.file_name, ...manifest.saveHint.extensions].filter(Boolean).join(', '),
  );
</script>

<section class="stack part">
  <h3>{t.overhaul.limits}</h3>
  {#each manifest.issues as issue (issue.id)}
    {const text = $derived(issueText(issue))}
    <Notice tone={issue.severity}>
      <strong>{text.title(issue.subject)}</strong>
      <p>{text.fix}</p>
      {#each issue.files ?? [] as file (file)}<code class="file small">
          {detailText(file)}
        </code>{/each}
    </Notice>
  {/each}
</section>

<section class="stack part">
  <h3>{t.overhaul.order}</h3>
  <PartsList parts={manifest.components} />
</section>

<section class="stack part">
  <h3>{t.overhaul.settings}</h3>
  <p class="small muted">{t.overhaul.settingsHint}</p>
  <SettingsLayers settings={manifest.settings} {onset} />
  {@render after?.()}
</section>

<div class="two">
  <section class="stack part">
    <h3>{t.overhaul.needsList}</h3>
    <NeedsList needs={manifest.needs} />
    {#if hint}<p class="small muted">{t.overhaul.saveHint(hint)}</p>{/if}
  </section>
  <section class="stack part">
    <h3>{t.overhaul.collisions}</h3>
    {#each manifest.collisions.slice(0, 20) as item (item.path + item.winner)}
      <p class="small">
        <code>{item.path}</code><br />
        <span class="muted">
          {item.identical ? t.overhaul.identical : t.overhaul.collision(item.winner, item.previous)}
        </span>
      </p>
    {:else}<p class="small muted">{t.overhaul.noCollisions}</p>{/each}
    {#if manifest.collisionCount > 20}
      <p class="small muted">{t.install.more(manifest.collisionCount - 20)}</p>
    {/if}
  </section>
</div>

{#if manifest.excludedCount}
  <details class="small">
    <summary>{t.overhaul.excluded(manifest.excludedCount)}</summary>
    <ul class="muted">
      {#each manifest.excluded as path (path)}<li><code>{path}</code></li>{/each}
      {#if manifest.excludedCount > manifest.excluded.length}
        <li>{t.install.more(manifest.excludedCount - manifest.excluded.length)}</li>
      {/if}
    </ul>
  </details>
{/if}

<style>
  .part {
    gap: var(--s2);
  }
  .file {
    display: block;
    color: var(--text-2);
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--s5);
  }
  summary {
    min-height: 32px;
    cursor: pointer;
  }
</style>
