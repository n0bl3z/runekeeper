<script lang="ts">
  import type { SvelteSet } from 'svelte/reactivity';
  import type { FileHint } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import Notice from './Notice.svelte';

  /** Файлы, которые не ставятся, пока человек их не отметит. */
  let { files, taken }: { files: FileHint[]; taken: SvelteSet<string> } = $props();
  const loaders = $derived(files.filter((f) => f.role === 'loader'));
  const rest = $derived(files.filter((f) => f.role !== 'loader'));
  let open = $state(false);
</script>

{#snippet list(files: FileHint[])}
  <ul>
    {#each files as file (file.path)}
      <li>
        <label class="row">
          <input
            type="checkbox"
            aria-label={t.import.take(file.path)}
            checked={taken.has(file.path)}
            onchange={(e) =>
              e.currentTarget.checked ? taken.add(file.path) : taken.delete(file.path)}
          />
          <code class="grow">{file.path}</code>
          <span class="muted">{t.install.roles[file.role]}</span>
        </label>
      </li>
    {/each}
  </ul>
{/snippet}

{#if loaders.length}
  <Notice tone="warning">
    {t.import.loader}
    {@render list(loaders)}
  </Notice>
{/if}
{#if rest.length}
  <details class="card small" bind:open>
    <summary>{t.import.optional(rest.length)}</summary>
    {#if open}
      <div class="body">
        <p class="muted">{t.import.optionalHint}</p>
        {@render list(rest)}
      </div>
    {/if}
  </details>
{/if}

<style>
  summary {
    padding: 10px var(--s3);
    cursor: pointer;
  }
  .body {
    padding: 0 var(--s3) var(--s3);
  }
  ul {
    max-height: 260px;
    margin-top: var(--s2);
    overflow-y: auto;
  }
  label {
    min-height: 32px;
    cursor: pointer;
  }
  code {
    overflow-wrap: anywhere;
  }
  input {
    width: 18px;
    height: 18px;
    accent-color: var(--gold);
  }
</style>
