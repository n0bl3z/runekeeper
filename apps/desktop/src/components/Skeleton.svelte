<script lang="ts">
  import { t } from '../lib/i18n';
  let { rows = 3 }: { rows?: number } = $props();
</script>

<div class="stack" role="status" aria-label={t.common.loading}>
  {#each { length: rows }, i (i)}<div class="bone card"></div>{/each}
</div>

<style>
  .bone {
    height: 92px;
    animation: pulse 1.6s ease-in-out infinite alternate;
  }
  @keyframes pulse {
    to {
      opacity: 0.45;
    }
  }
</style>
