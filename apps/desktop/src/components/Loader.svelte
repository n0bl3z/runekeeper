<script lang="ts" generics="T">
  import type { Snippet } from 'svelte';
  import type { BackendError } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import ErrorState from './ErrorState.svelte';
  import Skeleton from './Skeleton.svelte';

  /** Данные одного экрана: загрузка, ошибка с повтором, обновление после app.act(). */
  let { load, children, rows }: { load: () => Promise<T>; children: Snippet<[T]>; rows?: number } =
    $props();

  let result = $state.raw<{ data: T } | { error: BackendError } | null>(null);
  let attempt = $state(0);

  $effect(() => {
    void [attempt, app.revision];
    let stale = false;
    load().then(
      (data) => !stale && (result = { data }),
      (e) => !stale && (result = { error: toBackendError(e) }),
    );
    return () => (stale = true);
  });

  function retry() {
    result = null;
    attempt++;
  }
</script>

{#if !result}
  <Skeleton {rows} />
{:else if 'error' in result}
  <ErrorState error={result.error} {retry} />
{:else}
  {@render children(result.data)}
{/if}
