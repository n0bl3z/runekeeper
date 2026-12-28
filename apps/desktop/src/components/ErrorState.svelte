<script lang="ts">
  import type { BackendError } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { CircleX, RefreshCw } from '../lib/icons';
  import { errorText } from '../lib/text';
  import Button from './Button.svelte';

  let { error, retry }: { error: BackendError; retry: () => void } = $props();
  const text = $derived(errorText(error));
</script>

<div class="error card" role="alert">
  <span class="blocker"><CircleX size={34} strokeWidth={1.6} aria-hidden="true" /></span>
  <div class="stack grow">
    <h2>{text.title}</h2>
    <p class="muted">{text.body}</p>
    <details class="small muted">
      <summary>{t.errors.details}</summary>
      <code>{error.code}: {error.details}</code>
    </details>
    <div><Button variant="primary" icon={RefreshCw} onclick={retry}>{t.common.retry}</Button></div>
  </div>
</div>

<style>
  .error {
    display: flex;
    gap: var(--s4);
    max-width: 680px;
    margin: 8vh auto;
    padding: var(--s6);
    border-color: var(--err-line);
  }
  summary {
    cursor: pointer;
    padding: 4px 0;
  }
</style>
