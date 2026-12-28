<script lang="ts">
  import type { TaskProgress } from '../lib/api/types';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';

  /** Ход долгого действия. Пока чисел нет, полоса без значения. */
  let { stage, progress }: { stage: TaskProgress['stage']; progress: TaskProgress | null } =
    $props();
  const label = $derived(t.import.stages[progress?.stage ?? stage]);
</script>

<div class="stack" role="status">
  <p>{label}</p>
  <progress max={progress?.total || 1} value={progress?.done} aria-label={label}></progress>
  {#if progress}
    <p class="small muted">
      {t.import.progress(formatSize(progress.done), formatSize(progress.total))}
    </p>
  {/if}
</div>

<style>
  .stack {
    gap: var(--s2);
  }
  progress {
    width: 100%;
    accent-color: var(--gold);
  }
</style>
