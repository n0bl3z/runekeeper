<script lang="ts">
  import { backend } from '../lib/api';
  import type { BackendError, Id, OnProgress, Profile } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { errorText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';

  /** Отчёт показывается целиком: в файл попадёт ровно этот текст. */
  let { profile, onclose }: { profile: Profile; onclose: () => void } = $props();
  let id = $state<Id | null>(null);
  let saving = $state(false);
  let error = $state.raw<BackendError | null>(null);

  async function load(onprogress: OnProgress) {
    const report = await backend.previewReport(profile.id, onprogress);
    id = report.id;
    return report.text;
  }

  async function save() {
    if (!id) return;
    saving = true;
    error = null;
    try {
      if (await backend.saveReport(id)) {
        onclose();
        app.notify(t.report.saved);
      }
    } catch (e) {
      error = toBackendError(e);
    }
    saving = false;
  }
</script>

<Dialog title={t.report.title(profile.name)} wide {onclose}>
  <Notice>{t.report.privacy}</Notice>
  {#if error}
    <Notice tone="blocker">
      <strong>{errorText(error).title}</strong>
      <p>{errorText(error).body}</p>
    </Notice>
  {/if}
  <Loader {load} rows={3}>
    {#snippet children(text)}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <pre class="selectable" tabindex="0" aria-label={t.report.preview}>{text}</pre>
    {/snippet}
  </Loader>
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.cancel}</Button>
    <Button variant="primary" disabled={!id || saving} onclick={save}>{t.report.save}</Button>
  {/snippet}
</Dialog>

<style>
  pre {
    max-height: 420px;
    margin: 0;
    padding: var(--s3) var(--s4);
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: var(--r-control);
    background: #12171a;
    font-size: var(--fs-small);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
