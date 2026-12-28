<script lang="ts">
  import Button from '../components/Button.svelte';
  import Confirm from '../components/Confirm.svelte';
  import Notice from '../components/Notice.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import { backend } from '../lib/api';
  import type { Issue, Session } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { FileText, RefreshCw, TriangleAlert } from '../lib/icons';
  import { issueText } from '../lib/text';

  /** Заменяет Главную, пока есть сессия, за которой никто не следит. */
  let working = $state(false);
  let issues = $state.raw<Issue[]>([]);
  let dismissing = $state.raw<Session | null>(null);
  let leaving = $state.raw<Session | null>(null);

  /** Без отчёта в папке игры ничего нашего нет. */
  const dismissable = ({ proxy }: Session) =>
    !proxy ||
    proxy.state === 'missing' ||
    (proxy.state === 'found' && proxy.files.every((f) => f.state === 'placed'));
  const dismissBody = ({ proxy }: Session) =>
    !proxy
      ? t.recovery.dismissBody
      : proxy.state === 'missing'
        ? t.recovery.dismissMissing
        : t.recovery.dismissClean;

  const reason = ({ errorCode, status }: Session) =>
    status !== 'recovery_required' || !errorCode
      ? t.session.unwatched
      : (t.session.codes[errorCode] ?? t.session.otherCode(errorCode));

  /** ME3 этой сессии мешает её завершить. Просьбу выполняет восстановление. */
  const stuck = ['LAUNCHER_STILL_RUNNING', 'GAME_START_TIMEOUT', 'GAME_CLOSE_FAILED'];
  let closing = $state.raw<Session | null>(null);

  async function recover(close?: Session) {
    working = true;
    const result = await app.act(async () => {
      if (close) await backend.closeSession(close.id);
      return backend.recoverSession();
    });
    working = false;
    if (!result) return;
    issues = result.value.issues;
    // Об итоге завершённых сессий сообщает событие. Экран закроется сам.
    if (app.recovering.length) app.notify(t.recovery.still, 'error');
    else app.notify(t.recovery.done);
  }
</script>

<div class="stack">
  <PageHeader title={t.recovery.title} subtitle={t.recovery.subtitle} />
  {#each app.recovering as session (session.id)}
    <section class="card stack">
      <div class="row">
        <span class="warning">
          <TriangleAlert size={34} strokeWidth={1.6} aria-hidden="true" />
        </span>
        <div class="grow">
          <h2 class="clamp">{app.nameOf(session.profileId)}</h2>
          <p>{reason(session)}</p>
        </div>
      </div>
      {#if session.proxy}
        {const { state, files, folder } = $derived(session.proxy)}
        <div class="stack report">
          <p>{t.recovery.states[state === 'found' && !files.length ? 'clean' : state]}</p>
          <p class="small muted">{t.recovery.folder}</p>
          <code>{folder}</code>
          {#if files.length}
            <ul>
              {#each files as file (file.path)}
                <li><code>{file.path}</code> · {t.recovery.files[file.state]}</li>
              {/each}
            </ul>
          {/if}
          {#if files.some((f) => f.state !== 'placed') && state === 'found'}
            <p>{t.recovery.advice}</p>
          {/if}
        </div>
      {:else}
        <p class="muted">{t.recovery.body}</p>
      {/if}
      <div class="row wrap">
        <Button variant="primary" icon={RefreshCw} disabled={working} onclick={() => recover()}>
          {t.recovery.retry}
        </Button>
        <Button icon={FileText} feature="logs" onclick={() => (app.logOf = session.profileId)}>
          {t.doctor.log}
        </Button>
        {#if stuck.includes(session.errorCode ?? '') && app.profiles.find((p) => p.id === session.profileId)?.separateSave !== false}
          <Button variant="danger" disabled={working} onclick={() => (closing = session)}>
            {t.recovery.closeMe3}
          </Button>
        {/if}
        {#if dismissable(session)}
          <Button variant="danger" disabled={working} onclick={() => (dismissing = session)}>
            {t.recovery.dismiss}
          </Button>
        {/if}
        {#if session.proxy && session.proxy.state !== 'missing'}
          <Button variant="danger" disabled={working} onclick={() => (leaving = session)}>
            {t.recovery.leave}
          </Button>
        {/if}
      </div>
    </section>
  {/each}
  {#each issues as issue (issue.id)}
    <Notice tone="blocker">{issueText(issue).title(issue.subject)}. {issueText(issue).fix}</Notice>
  {/each}
</div>

{#if closing}
  {const session = $derived(closing)}
  <Confirm
    title={`${t.recovery.closeMe3}?`}
    body={t.recovery.closeMe3Body}
    action={t.recovery.closeMe3}
    onconfirm={() => void recover(session)}
    onclose={() => (closing = null)}
  />
{/if}

{#if dismissing}
  {const session = $derived(dismissing)}
  <Confirm
    title={t.recovery.dismissTitle}
    body={dismissBody(session)}
    action={t.recovery.dismissAction}
    onconfirm={() => void app.act(() => backend.dismissSession(session.id), t.recovery.dismissed)}
    onclose={() => (dismissing = null)}
  />
{/if}

{#if leaving?.proxy}
  {const { id, proxy } = $derived({ id: leaving.id, proxy: leaving.proxy })}
  <Confirm
    title={t.recovery.leaveTitle}
    body={proxy.state === 'found' ? t.recovery.leaveBody(proxy.folder) : t.recovery.leaveUnknown}
    action={t.recovery.leaveAction}
    onconfirm={() =>
      void app.act(() => backend.leaveSessionFiles(id, proxy.digest), t.recovery.left)}
    onclose={() => (leaving = null)}
  />
{/if}

<style>
  section {
    max-width: 820px;
    padding: var(--s5);
  }
  .report {
    gap: var(--s2);
  }
  ul {
    max-height: 220px;
    overflow-y: auto;
  }
  code {
    overflow-wrap: anywhere;
  }
</style>
