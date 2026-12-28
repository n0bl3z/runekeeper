<script lang="ts">
  import { backend } from '../lib/api';
  import type { BackendError, Engine, TaskProgress } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { Download } from '../lib/icons';
  import { errorText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';

  /** Скачивание начинается только по кнопке: до неё видно, что, откуда и куда попадёт. */
  let { onclose }: { onclose: () => void } = $props();

  let engine = $state.raw<Engine | null>(null);
  let progress = $state.raw<TaskProgress | null>(null);
  let installing = $state(false);
  let error = $state.raw<BackendError | null>(null);

  const load = async () => (engine = await backend.getEngine());
  const stage = $derived(progress?.stage === 'extracting' ? 'extracting' : 'downloading');

  async function install({ id, version }: Engine) {
    installing = true;
    error = null;
    progress = null;
    try {
      await backend.installEngine(id, (p) => (progress = p));
      app.notify(t.engine.done(version));
      onclose();
    } catch (e) {
      error = toBackendError(e);
    }
    installing = false;
    app.reload();
  }

  /** Результат отмены сообщит сама установка. */
  function close() {
    if (installing && engine) void backend.cancelTask(engine.id).catch(app.fail);
    else onclose();
  }
</script>

<Dialog title={t.engine.title(engine?.version ?? '')} onclose={close}>
  <Loader {load} rows={2}>
    {#snippet children(e)}
      <p>{t.engine.intro}</p>
      <dl>
        <dt>{t.engine.source}</dt>
        <dd><code>{e.url}</code></dd>
        <dt>{t.engine.size}</dt>
        <dd>{formatSize(e.sizeBytes)}</dd>
        <dt>{t.engine.folder}</dt>
        <dd><code>{e.folder}</code></dd>
        <dt>{t.engine.hash}</dt>
        <dd>
          <code>{e.sha256}</code>
          <p class="small muted">{t.engine.hashNote}</p>
        </dd>
      </dl>
      {#if !e.supported}
        <Notice tone="warning">{t.engine.unsupported}</Notice>
      {:else if installing}
        <div class="stack" role="status">
          <p>{t.engine.stages[stage]}</p>
          <progress
            max={progress?.total || 1}
            value={progress?.done ?? 0}
            aria-label={t.engine.stages[stage]}
          ></progress>
          {#if progress && stage === 'downloading'}
            <p class="small muted">
              {t.import.progress(formatSize(progress.done), formatSize(progress.total))}
            </p>
          {/if}
        </div>
      {:else if error}
        <Notice tone={error.code === 'CANCELLED' ? 'info' : 'blocker'}>
          <strong>{errorText(error).title}</strong>
          <p>{errorText(error).body}</p>
          <details>
            <summary>{t.errors.details}</summary>
            <code>{error.code}: {error.details}</code>
          </details>
        </Notice>
      {:else}
        <p class="small muted">{e.installed ? t.engine.ready(e.version) : t.engine.offline}</p>
      {/if}
    {/snippet}
  </Loader>
  {#snippet footer()}
    <Button onclick={close} disabled={installing && stage === 'extracting'}>
      {installing ? t.engine.cancel : t.common.close}
    </Button>
    {#if engine?.supported && !installing}
      {const target = $derived(engine)}
      <Button variant="primary" icon={Download} feature="engine" onclick={() => install(target)}>
        {target.installed ? t.engine.reinstall : t.engine.install}
      </Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--s2) var(--s4);
  }
  dt {
    color: var(--text-2);
  }
  progress {
    width: 100%;
    accent-color: var(--gold);
  }
  summary {
    cursor: pointer;
    padding: 4px 0;
  }
</style>
