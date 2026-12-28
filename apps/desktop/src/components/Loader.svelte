<script lang="ts" generics="T">
  import type { Snippet } from 'svelte';
  import type { BackendError, OnProgress, TaskProgress } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import ErrorState from './ErrorState.svelte';
  import Progress from './Progress.svelte';
  import Skeleton from './Skeleton.svelte';

  /** Данные одного экрана: загрузка, ошибка с повтором, обновление после app.act(). */
  let {
    load,
    children,
    rows,
  }: {
    /** Кто сообщает о ходе, тот покажет полосу вместо заготовок. */
    load: (onprogress: OnProgress) => Promise<T>;
    children: Snippet<[T]>;
    rows?: number;
  } = $props();

  let result = $state.raw<{ data: T } | { error: BackendError } | null>(null);
  let attempt = $state(0);
  let progress = $state.raw<TaskProgress | null>(null);

  $effect(() => {
    void [attempt, app.revision];
    let stale = false;
    load((p) => !stale && (progress = p))
      .then(
        (data) => !stale && (result = { data }),
        (e) => !stale && (result = { error: toBackendError(e) }),
      )
      .finally(() => !stale && (progress = null));
    return () => {
      stale = true;
      progress = null;
    };
  });

  function retry() {
    result = null;
    attempt++;
  }
</script>

{#if progress}<Progress stage="verifying" {progress} />{/if}
{#if !result}
  {#if !progress}<Skeleton {rows} />{/if}
{:else if 'error' in result}
  <ErrorState error={result.error} {retry} />
{:else}
  {@render children(result.data)}
{/if}
