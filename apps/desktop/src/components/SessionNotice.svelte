<script lang="ts">
  import type { Session } from '../lib/api/types';
  import { backend } from '../lib/api';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { href, router } from '../lib/router.svelte';
  import Button from './Button.svelte';
  import Confirm from './Confirm.svelte';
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
  /** Обычную игру запускает Steam: доказать, что она наша, нельзя, поэтому закрывает её человек. */
  const vanilla = (s: Session) =>
    app.profiles.find((p) => p.id === s.profileId)?.separateSave === false;
  const closable = (s: Session) =>
    !s.needsRecovery &&
    ['starting', 'running'].includes(s.status) &&
    s.closing?.state !== 'requested' &&
    !vanilla(s);
  let working = $state(false);
  async function act(change: () => Promise<void>) {
    working = true;
    await app.act(change);
    working = false;
  }
  let confirming = $state<Session | null>(null);
  /** Пока шло подтверждение, игра могла закрыться сама. */
  const asked = $derived(shown.find((s) => s.id === confirming?.id && closable(s)));
  const close = (session: Session) => void act(() => backend.closeSession(session.id));

  let now = $state(Date.now());
  const counting = $derived(shown.some((s) => s.closing?.state === 'hung'));
  $effect(() => {
    if (!counting) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 500);
    return () => clearInterval(timer);
  });
  const left = (at: number) => Math.max(0, Math.ceil(at - now / 1000));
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
    {:else if session.closing?.state === 'hung'}
      <Notice tone="warning">
        <div class="row spread">
          <p>
            <strong>{t.session.hung}.</strong>
            {t.session.hungBody}
            <span role="timer">{t.session.hungIn(left(session.closing.at))}</span>
          </p>
          <div class="row actions">
            <Button
              small
              disabled={working}
              onclick={() => void act(() => backend.keepSession(session.id))}
            >
              {t.session.keep}
            </Button>
            <Button small variant="danger" disabled={working} onclick={() => close(session)}>
              {t.session.closeNow}
            </Button>
          </div>
        </div>
      </Notice>
    {:else}
      <Notice>
        {#if session.proxyFiles?.length}
          <p>{t.launch.proxyList} · {session.proxyFiles.join(', ')}</p>
        {/if}
        {const closing = $derived(session.closing?.state === 'requested')}
        <div class="row spread">
          <p>
            <strong>
              {closing && session.status !== 'cleaning'
                ? t.session.closing
                : t.session.status[session.status]}.
            </strong>
            {app.checkOf(session.profileId) ? t.safe.live(name) : t.session.live(name)}
            {#if vanilla(session)}{t.session.bySteam}{/if}
          </p>
          {#if closable(session)}
            <Button
              small
              variant="danger"
              disabled={working}
              onclick={() => (confirming = session)}
            >
              {t.session.close}
            </Button>
          {/if}
        </div>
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

{#if asked}
  <Confirm
    title={t.session.closeTitle}
    body={t.session.closeBody}
    action={t.session.close}
    onconfirm={() => close(asked)}
    onclose={() => (confirming = null)}
  />
{/if}

<style>
  .shown {
    margin-bottom: var(--s4);
  }
  .actions {
    flex: none;
    white-space: nowrap;
  }
  strong {
    color: var(--text);
  }
</style>
