<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { href, router } from '../lib/router.svelte';
  import Button from './Button.svelte';
  import Notice from './Notice.svelte';

  /** Состояние запуска над любым экраном. На Главной восстановление занимает весь экран. */
  const shown = $derived(
    app.sessions.filter((s) => !s.needsRecovery || router.route.section !== 'home'),
  );
</script>

<div class={['stack', { shown: shown.length }]} role="status">
  {#each shown as session (session.id)}
    {const name = $derived(app.nameOf(session.profileId))}
    {#if session.needsRecovery}
      <Notice tone="warning">
        <div class="row spread">
          <p>{t.session.recoverFirst(name)}</p>
          <Button small href={href('home')}>{t.session.open}</Button>
        </div>
      </Notice>
    {:else}
      <Notice>
        <p>
          <strong>{t.session.status[session.status]}.</strong>
          {t.session.live(name)}
        </p>
      </Notice>
    {/if}
  {/each}
</div>

<style>
  .shown {
    margin-bottom: var(--s4);
  }
  strong {
    color: var(--text);
  }
</style>
