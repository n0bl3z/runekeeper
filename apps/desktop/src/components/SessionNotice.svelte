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
  /** Незаконченный безопасный режим: иначе после перезапуска его легко забыть. */
  const checks = $derived(
    ['home', 'doctor'].includes(router.route.section) &&
      !app.safeModes.some((s) => s.id === router.route.id)
      ? app.safeModes.filter((s) => !app.sessionOf(s.copyProfileId))
      : [],
  );
</script>

<div class={['stack', { shown: shown.length + checks.length }]} role="status">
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
        {#if session.proxyFiles?.length}
          <p>{t.launch.proxyList} · {session.proxyFiles.join(', ')}</p>
        {/if}
        <p>
          <strong>{t.session.status[session.status]}.</strong>
          {app.checkOf(session.profileId) ? t.safe.live(name) : t.session.live(name)}
        </p>
      </Notice>
    {/if}
  {/each}
  {#each checks as check (check.id)}
    <Notice>
      <div class="row spread">
        <p>{t.safe.open(app.checkName(check))}</p>
        <Button small href={href('doctor', check.id)}>{t.safe.resume}</Button>
      </div>
    </Notice>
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
