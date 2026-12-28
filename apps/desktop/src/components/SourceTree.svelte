<script lang="ts">
  import { backend } from '../lib/api';
  import type { ComponentRole, Id, SourceEntry } from '../lib/api/types';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { ChevronDown, ChevronRight, FileText, Folder, Plus } from '../lib/icons';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Loader from './Loader.svelte';
  import SourceTree from './SourceTree.svelte';

  /** Дерево источника. Папка читается, когда её открыли: файлов бывают десятки тысяч. */
  let {
    id,
    folder = '',
    marked,
    readonly = false,
    onadd,
  }: {
    id: Id;
    folder?: string;
    marked: Set<string>;
    readonly?: boolean;
    onadd: (path: string, role: ComponentRole) => void;
  } = $props();

  // Верхняя папка обычно одна, её содержимое нужно сразу.
  let opened = $state<Record<string, boolean>>({});
  const name = (path: string) => path.slice(folder ? folder.length + 1 : 0);
  const load = async () => {
    const found = await backend.listOverhaulFolder(id, folder);
    if (!folder && found.folders.length === 1 && !found.files.length)
      opened[found.folders[0].path] = true;
    return found;
  };
</script>

{#snippet mark(entry: SourceEntry)}
  {#if entry.excluded}
    <Badge>{t.overhaul.skipped}</Badge>
  {:else if marked.has(entry.path)}
    <Badge tone="ok">{t.overhaul.added}</Badge>
  {:else if !readonly}
    <Button
      variant="ghost"
      small
      icon={Plus}
      label={t.overhaul.addPath(entry.path)}
      onclick={() => onadd(entry.path, entry.role ?? 'unknown')}
    />
  {/if}
{/snippet}

<Loader {load} rows={2}>
  {#snippet children(found)}
    <ul class={{ nested: !!folder }}>
      {#each found.folders as entry (entry.path)}
        <li>
          <div class="row line">
            <button
              class="open row grow"
              aria-expanded={!!opened[entry.path]}
              aria-label={(opened[entry.path] ? t.overhaul.closeFolder : t.overhaul.openFolder)(
                entry.path,
              )}
              onclick={() => (opened[entry.path] = !opened[entry.path])}
            >
              {#if opened[entry.path]}<ChevronDown size={16} />{:else}<ChevronRight
                  size={16}
                />{/if}
              <Folder size={17} />
              <span class="grow clip" title={entry.path}>{name(entry.path)}</span>
            </button>
            <span class="small muted size">
              {t.overhaul.files(entry.files)}, {formatSize(entry.sizeBytes)}
            </span>
            {@render mark(entry)}
          </div>
          {#if opened[entry.path]}
            <SourceTree {id} folder={entry.path} {marked} {readonly} {onadd} />
          {/if}
        </li>
      {/each}
      {#each found.files as entry (entry.path)}
        <li class="row line file">
          <FileText size={17} />
          <span class="grow clip" title={entry.path}>{name(entry.path)}</span>
          <span class="small muted size">{formatSize(entry.sizeBytes)}</span>
          {@render mark(entry)}
        </li>
      {/each}
    </ul>
    {#if found.total > found.folders.length + found.files.length}
      <p class="small muted">{t.overhaul.treeMore(found.total)}</p>
    {/if}
  {/snippet}
</Loader>

<style>
  .nested {
    margin-left: 13px;
    padding-left: 10px;
    border-left: 1px solid var(--line);
  }
  .line {
    min-height: 40px;
    gap: var(--s2);
  }
  .open {
    gap: var(--s2);
    min-height: 38px;
    padding: 0 var(--s1);
    border: 0;
    border-radius: 5px;
    background: none;
    text-align: left;
  }
  .open:hover {
    background: var(--surface-3);
  }
  .file {
    padding-left: 28px;
  }
  .size {
    white-space: nowrap;
  }
</style>
