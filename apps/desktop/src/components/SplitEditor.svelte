<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import type { FileHint } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { NEW_PART, NOBODY, type Part, type SplitDraft } from '../lib/split.svelte';
  import Badge from './Badge.svelte';
  import Notice from './Notice.svelte';
  import OptionalFiles from './OptionalFiles.svelte';
  import Select from './Select.svelte';
  import Toggle from './Toggle.svelte';

  /** Моды, на которые делится папка: перенос файлов, объединение и разделение. */
  let { draft }: { draft: SplitDraft } = $props();
  const text = t.import.split;
  /** Содержимое рисуется только у раскрытых: файлов бывают тысячи. */
  const opened = new SvelteSet<string>();
  const toggle = (key: string) => (e: Event) =>
    (e.currentTarget as HTMLDetailsElement).open ? opened.add(key) : opened.delete(key);

  const isLoader = (part: Part) => part.files.some((f) => f.role === 'loader');
  const loose = $derived(draft.shown(draft.loose));
  const places = $derived([
    ...draft.parts.map((p) => ({ value: p.id, label: p.name })),
    { value: NEW_PART, label: text.newMod },
    { value: NOBODY, label: text.nobody },
  ]);
  /** Папка с несколькими файлами — одна строка: переносится целиком. */
  function rows(files: FileHint[]) {
    const dirs: Record<string, FileHint[]> = {};
    for (const file of files) {
      const [top, ...rest] = file.path.split('/');
      (dirs[rest.length ? `${top}/` : file.path] ??= []).push(file);
    }
    return Object.entries(dirs).map(([name, files]) => ({ name, files }));
  }
</script>

{#snippet place(path: string, files: FileHint[], owner: string)}
  <div class="place">
    <Select
      bare
      label={text.move(path)}
      value={owner}
      options={places}
      onchange={(to) => to !== owner && draft.move(files, to)}
    />
  </div>
{/snippet}

{#snippet fileRow(file: FileHint, owner: string)}
  <li class="file">
    <span class="grow">
      <code>{file.path}</code>
      <span class="muted">{t.install.roles[file.role]}</span>
    </span>
    {@render place(file.path, [file], owner)}
  </li>
{/snippet}

{#snippet list(files: FileHint[], owner: string)}
  <ul class="files small">
    {#each rows(files) as row (row.name)}
      {#if row.files.length === 1}
        {@render fileRow(row.files[0], owner)}
      {:else}
        {const key = $derived(`${owner}:${row.name}`)}
        <li>
          <div class="file">
            <span class="grow">
              <code>{row.name}</code>
              <span class="muted">{text.files(row.files.length)}</span>
            </span>
            {@render place(row.name, row.files, owner)}
          </div>
          <details ontoggle={toggle(key)}>
            <summary>{text.oneByOne}</summary>
            {#if opened.has(key)}
              <ul>
                {#each row.files as file (file.path)}{@render fileRow(file, owner)}{/each}
              </ul>
            {/if}
          </details>
        </li>
      {/if}
    {/each}
  </ul>
{/snippet}

<section class="stack">
  <div>
    <h3>{text.title}</h3>
    <p class="small muted">{text.guess}</p>
  </div>
  {#if draft.parts.some(isLoader)}<Notice tone="warning">{t.import.loader}</Notice>{/if}
  <ul class="parts">
    {#each draft.parts as part, i (part.id)}
      {const files = $derived(draft.shown(part.files))}
      {const problem = $derived(part.on ? draft.problem(part) : null)}
      <li class={['card', { off: !part.on }]}>
        <div class="row">
          <Toggle
            checked={part.on}
            label={text.include(part.name)}
            onchange={(on) => (draft.parts[i].on = on)}
          />
          <input
            class="input grow"
            aria-label={text.nameOf(part.name)}
            aria-invalid={problem === 'noName'}
            maxlength="120"
            bind:value={draft.parts[i].name}
          />
          {#if isLoader(part)}<Badge tone="warning">{t.install.roles.loader}</Badge>{/if}
        </div>
        {#if problem}<p class="small blocker" role="alert">{text[problem]}</p>{/if}
        <details class="small" ontoggle={toggle(part.id)}>
          <summary aria-label={text.filesOf(part.name)}>
            {text.files(files.length)}:
            <span class="muted">
              {files
                .slice(0, 4)
                .map((f) => f.path)
                .join(', ')}{files.length > 4 ? '…' : ''}
            </span>
          </summary>
          {#if opened.has(part.id)}
            {@render list(files, part.id)}
            {#if draft.parts.length > 1}
              <div class="merge">
                <Select
                  bare
                  label={text.merge(part.name)}
                  value=""
                  options={[
                    { value: '', label: text.mergeWith },
                    ...draft.parts
                      .filter((p) => p.id !== part.id)
                      .map((p) => ({ value: p.id, label: p.name })),
                  ]}
                  onchange={(to) => to && draft.move(part.files, to)}
                />
              </div>
            {/if}
          {/if}
        </details>
      </li>
    {/each}
  </ul>
  {#if loose.length}
    <div class="card loose">
      <h3>{text.loose(loose.length)}</h3>
      <p class="small muted">{text.looseHint}</p>
      {@render list(loose, NOBODY)}
    </div>
  {/if}
  <OptionalFiles files={draft.optional} taken={draft.taken} />
</section>

<style>
  .parts {
    display: grid;
    gap: var(--s2);
  }
  .card {
    padding: var(--s3);
  }
  .off .input,
  .off details {
    opacity: 0.65;
  }
  .input {
    min-width: 0;
  }
  summary {
    min-height: 24px;
    padding-top: var(--s2);
    cursor: pointer;
    overflow-wrap: anywhere;
  }
  .files {
    margin-top: var(--s2);
  }
  .file {
    display: flex;
    align-items: center;
    gap: var(--s3);
    min-height: 48px;
    border-top: 1px solid var(--line);
  }
  .files details {
    padding: 0 0 var(--s2) var(--s4);
  }
  code {
    display: block;
    overflow-wrap: anywhere;
  }
  .place {
    flex: 0 0 210px;
    min-width: 0;
  }
  .merge {
    max-width: 260px;
    margin-top: var(--s3);
  }
</style>
