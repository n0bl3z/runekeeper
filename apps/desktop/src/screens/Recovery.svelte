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

  const reason = ({ errorCode, status }: Session) =>
    status !== 'recovery_required' || !errorCode
      ? t.session.unwatched
      : (t.session.codes[errorCode] ?? t.session.otherCode(errorCode));

  /** Без папки игры убирать нечего, поэтому сессию можно закрыть. */
  const folderMissing = (session: Session) => session.errorCode === 'PROXY_FOLDER_MISSING';

  async function recover() {
    working = true;
    const result = await app.act(() => backend.recoverSession());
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
      {#if session.proxyFiles?.length}
        <p>{t.launch.proxyList} · {session.proxyFiles.join(', ')}</p>
        <code>{session.proxyRoot}</code>
      {/if}
      <p class="muted">
        {session.proxyFiles?.length ? t.recovery.proxyBody : t.recovery.body}
      </p>
      <div class="row wrap">
        <Button variant="primary" icon={RefreshCw} disabled={working} onclick={recover}>
          {t.recovery.retry}
        </Button>
        <Button icon={FileText} feature="logs" onclick={() => (app.logOf = session.profileId)}>
          {t.doctor.log}
        </Button>
        <Button
          variant="danger"
          disabled={working || (!!session.proxyFiles?.length && !folderMissing(session))}
          onclick={() => (dismissing = session)}
        >
          {t.recovery.dismiss}
        </Button>
      </div>
    </section>
  {/each}
  {#each issues as issue (issue.id)}
    <Notice tone="blocker">{issueText(issue).title(issue.subject)}. {issueText(issue).fix}</Notice>
  {/each}
</div>

{#if dismissing}
  {const { id } = $derived(dismissing)}
  {const missing = $derived(folderMissing(dismissing))}
  <Confirm
    title={t.recovery.dismissTitle}
    body={missing ? t.recovery.dismissMissing : t.recovery.dismissBody}
    action={t.recovery.dismissAction}
    onconfirm={() => void app.act(() => backend.dismissSession(id), t.recovery.dismissed)}
    onclose={() => (dismissing = null)}
  />
{/if}

<style>
  section {
    max-width: 820px;
    padding: var(--s5);
  }
</style>
