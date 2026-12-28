<script lang="ts">
  import type { BuildManifest, BuildSetting, SettingValue } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { detailText, issueText } from '../lib/text';
  import Badge from './Badge.svelte';
  import Notice from './Notice.svelte';
  import SettingsLayers from './SettingsLayers.svelte';

  /** Манифест сборки: причины, состав, слои настроек, перекрытия и исключённые файлы. */
  let {
    manifest,
    onset,
  }: {
    manifest: BuildManifest;
    onset?: (row: BuildSetting, value: SettingValue | undefined) => void;
  } = $props();

  const needs = $derived.by(() => {
    const { needs: n } = manifest;
    const rows: [string, string][] = [
      [t.overhaul.needs.gamePatches, n.gamePatches.join(', ')],
      [t.overhaul.needs.gameVersions, n.gameVersions.join(', ')],
      [t.overhaul.needs.dlc, n.dlc.join(', ')],
      [t.overhaul.needs.me3Versions, n.me3Versions.join(', ')],
      [t.overhaul.needs.runtimes, n.runtimes.map((r) => t.overhaul.runtimes[r]).join(', ')],
      [t.overhaul.needs.unsupportedStep, n.unsupportedStep ?? ''],
      [t.overhaul.needs.savePolicy, t.overhaul.savePolicies[n.savePolicy]],
    ];
    return rows.filter(([, value]) => value);
  });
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
  <ol class="card small">
    {#each manifest.components as item, i (item.path)}
      <li class="row">
        <span class="muted">{i + 1}</span>
        <code class="grow">{item.path === '.' ? t.overhaul.treeRoot : item.path}</code>
        <Badge>{t.overhaul.roles[item.role]}</Badge>
        <span class="muted need">{item.required ? t.overhaul.mandatory : t.overhaul.optional}</span>
      </li>
    {/each}
  </ol>
</section>

<section class="stack part">
  <h3>{t.overhaul.settings}</h3>
  <p class="small muted">
    {t.overhaul.settingsHint}
    {#if !onset}{t.overhaul.settingsFixed}{/if}
  </p>
  <SettingsLayers settings={manifest.settings} {onset} />
</section>

<div class="two">
  <section class="stack part">
    <h3>{t.overhaul.needsList}</h3>
    <dl class="small">
      {#each needs as [name, value] (name)}<dt>{name}</dt>
        <dd>{value}</dd>{/each}
    </dl>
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
  ol li {
    min-height: 40px;
    padding: 5px var(--s3);
  }
  ol li + li {
    border-top: 1px solid var(--line);
  }
  .need {
    width: 116px;
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--s5);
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
  summary {
    min-height: 32px;
    cursor: pointer;
  }
</style>
