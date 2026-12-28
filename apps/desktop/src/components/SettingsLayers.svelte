<script lang="ts">
  import type { BuildSetting, SettingValue } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { FileText, Lock, User, X } from '../lib/icons';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Select from './Select.svelte';

  /** Слои настроек: значение автора, действующее и откуда оно. Без onset таблица только показывает. */
  let {
    settings,
    onset,
  }: {
    settings: BuildSetting[];
    /** undefined возвращает значение автора. */
    onset?: (row: BuildSetting, value: SettingValue | undefined) => void;
  } = $props();

  const files = $derived([...new Set(settings.map((s) => s.file))]);
  const icons = { author: FileText, user: User, mandatory: Lock };
  const show = (value: SettingValue) =>
    typeof value === 'boolean' ? (value ? t.overhaul.on : t.overhaul.off) : String(value);
  const options = (row: BuildSetting) =>
    row.allowed ?? (typeof row.author === 'boolean' ? [true, false] : null);

  const set = (row: BuildSetting, value: SettingValue) =>
    onset?.(row, value === row.author ? undefined : value);

  function change(row: BuildSetting, input: HTMLInputElement) {
    if (typeof row.author !== 'number') return set(row, input.value);
    if (input.value.trim() && Number.isFinite(Number(input.value)))
      return set(row, Number(input.value));
    input.value = String(row.effective);
  }
</script>

{#each files as file (file)}
  <div class="card">
    <table class="small">
      <caption><code>{file}</code></caption>
      <thead>
        <tr>
          <th>{t.overhaul.key}</th>
          <th class="value">{t.overhaul.author}</th>
          <th class="value">{t.overhaul.value}</th>
          <th class="layer">{t.overhaul.layer}</th>
        </tr>
      </thead>
      <tbody>
        {#each settings.filter((s) => s.file === file) as row (row.key)}
          {const list = $derived(options(row))}
          <tr>
            <td><code>{row.key}</code></td>
            <td class="muted">{show(row.author)}</td>
            <td>
              {#if !onset || row.layer === 'mandatory'}
                <strong>{show(row.effective)}</strong>
              {:else if list}
                <Select
                  bare
                  label={t.overhaul.valueOf(row.key)}
                  value={String(list.indexOf(row.effective))}
                  options={list.map((value, i) => ({ value: String(i), label: show(value) }))}
                  onchange={(i) => set(row, list[Number(i)])}
                />
              {:else}
                <input
                  class="input"
                  type={typeof row.author === 'number' ? 'number' : 'text'}
                  step="any"
                  aria-label={t.overhaul.valueOf(row.key)}
                  value={String(row.effective)}
                  onchange={(e) => change(row, e.currentTarget)}
                />
              {/if}
            </td>
            <td>
              <span
                class="row from"
                title={row.layer === 'mandatory' ? t.overhaul.layerLocked : null}
              >
                <Badge icon={icons[row.layer]} tone={row.layer === 'user' ? 'info' : 'neutral'}>
                  {t.overhaul.layers[row.layer]}
                </Badge>
                {#if onset && row.layer === 'user'}
                  <Button
                    variant="ghost"
                    small
                    icon={X}
                    label={t.overhaul.resetValue(row.key)}
                    onclick={() => onset(row, undefined)}
                  />
                {/if}
              </span>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{:else}<p class="muted">{t.overhaul.settingsNone}</p>{/each}

<style>
  table {
    width: 100%;
    border-spacing: 0;
    table-layout: fixed;
  }
  caption {
    padding: 10px var(--s3);
    text-align: left;
    color: var(--text-2);
  }
  th,
  td {
    padding: 7px var(--s3);
    border-top: 1px solid var(--line);
    text-align: left;
    overflow-wrap: anywhere;
  }
  th {
    color: var(--text-2);
    font-weight: 500;
  }
  .value {
    width: 22%;
  }
  .layer {
    width: 176px;
  }
  .from {
    gap: var(--s1);
  }
  .input {
    height: 38px;
    padding: 0 var(--s2);
  }
</style>
