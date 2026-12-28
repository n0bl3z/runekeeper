<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { BuildManifest, BuildSetting, Id, Overrides, SettingValue } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import Button from './Button.svelte';
  import ManifestView from './ManifestView.svelte';
  import Notice from './Notice.svelte';

  /** Манифест готовой сборки с правкой настроек. Значения уходят в ядро все сразу. */
  let { profileId, manifest }: { profileId: Id; manifest: BuildManifest } = $props();

  function saved(rows: BuildSetting[]): Overrides {
    const list: Overrides = {};
    for (const row of rows)
      if (row.layer === 'user') (list[row.file] ??= {})[row.key] = row.effective;
    return list;
  }
  let draft = $state.raw<Overrides>(untrack(() => saved(manifest.settings)));
  let busy = $state(false);

  const settings = $derived(
    manifest.settings.map((row): BuildSetting => {
      if (row.layer === 'mandatory') return row;
      const own = draft[row.file]?.[row.key];
      return own === undefined
        ? { ...row, effective: row.author, layer: 'author' }
        : { ...row, effective: own, layer: 'user' };
    }),
  );
  const dirty = $derived(
    settings.some((row, i) => {
      const now = manifest.settings[i];
      return row.effective !== now.effective || row.layer !== now.layer;
    }),
  );

  function set(row: BuildSetting, value: SettingValue | undefined) {
    const file = { ...draft[row.file] };
    if (value === undefined) delete file[row.key];
    else file[row.key] = value;
    draft = { ...draft, [row.file]: file };
  }

  async function save() {
    busy = true;
    const done = await app.act(() => backend.configureOverhaul(profileId, draft));
    busy = false;
    if (done) app.notify(done.value.kept ? t.overhaul.settingsSavedKept : t.overhaul.settingsSaved);
  }
</script>

{#snippet after()}
  {#if manifest.drift.length}
    <Notice tone="warning">
      <strong>{t.overhaul.drift}</strong>
      {#each manifest.drift as file (file)}<code class="file small">{file}</code>{/each}
      <p>{t.overhaul.driftBody}</p>
    </Notice>
  {/if}
  {#if dirty || manifest.drift.length}
    <div class="row wrap" role="status">
      <Button variant="primary" disabled={busy} onclick={save}>
        {dirty ? t.overhaul.settingsSave : t.overhaul.driftFix}
      </Button>
      {#if dirty}
        <Button disabled={busy} onclick={() => (draft = saved(manifest.settings))}>
          {t.overhaul.settingsUndo}
        </Button>
        <span class="small muted">{t.overhaul.settingsUnsaved}</span>
      {/if}
    </div>
  {/if}
{/snippet}

<div class="stack">
  <ManifestView manifest={{ ...manifest, settings }} onset={set} {after} />
</div>

<style>
  .file {
    display: block;
  }
</style>
