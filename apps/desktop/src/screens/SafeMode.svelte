<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Confirm from '../components/Confirm.svelte';
  import LaunchDialog from '../components/LaunchDialog.svelte';
  import ModNames from '../components/ModNames.svelte';
  import Notice from '../components/Notice.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Toggle from '../components/Toggle.svelte';
  import { backend } from '../lib/api';
  import type { BackendError, Id, SafeMode, Verdict } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import {
    CircleCheck,
    CircleX,
    FileText,
    FlaskConical,
    Minus,
    Play,
    Power,
    RefreshCw,
  } from '../lib/icons';
  import { go, href } from '../lib/router.svelte';
  import { errorText } from '../lib/text';

  /** Пошаговый поиск причины сбоя в копии профиля. Состояние хранит ядро, окно его только показывает. */
  let { run }: { run: SafeMode } = $props();

  let launching = $state(false);
  let finishing = $state(false);
  let leaving = $state(false);
  let working = $state(false);
  let group = $state.raw<Id[]>([]);
  let error = $state.raw<BackendError | null>(null);

  const verdicts: { value: Verdict; icon: typeof CircleCheck }[] = [
    { value: 'works', icon: CircleCheck },
    { value: 'broken', icon: CircleX },
    { value: 'unclear', icon: Minus },
  ];
  const tones = { works: 'ok', broken: 'blocker', unclear: 'neutral' } as const;

  const source = $derived(app.profiles.find((p) => p.id === run.sourceProfileId));
  const nameOf = (id: Id) => app.mod(id)?.name ?? t.common.unknown;
  /** Множества ядра не упорядочены, показываем в порядке загрузки. */
  const ordered = (ids: Id[]) => run.mods.filter((id) => ids.includes(id));
  /** Все моды поиска: первым всегда проверяется полный набор. */
  const tested = $derived(
    run.step
      ? ordered([...run.step.enabled, ...run.step.disabled])
      : ordered(run.trials.flatMap((x) => x.enabled)),
  );
  const session = $derived(app.sessions.find((s) => s.installationId === run.installationId));
  const own = $derived(session?.profileId === run.copyProfileId);
  const locked = $derived(
    !session ? null : own ? t.safe.running : t.safe.otherSession(app.nameOf(session.profileId)),
  );
  const culprit = $derived(run.outcome?.kind === 'suspect' ? run.outcome.modId : null);
  const culpritOn = $derived(source?.mods.some((m) => m.modId === culprit && m.enabled));

  async function act(change: () => Promise<unknown>) {
    working = true;
    error = null;
    await app.act(change);
    working = false;
  }

  const rate = (verdict: Verdict) => act(() => backend.rateSafeMode(run.id, verdict));
  async function setGroup(ids: Id[]) {
    await act(() => backend.setSafeModeGroup(run.id, ids));
    group = [];
  }

  async function finish(leaveSave: boolean) {
    working = true;
    error = null;
    try {
      await backend.finishSafeMode(run.id, leaveSave);
      app.notify(leaveSave ? t.safe.finishedLeft : t.safe.finished);
      go('doctor', source?.id);
    } catch (e) {
      error = toBackendError(e);
    }
    working = false;
    app.reload();
  }
</script>

<div class="stack">
  <PageHeader title={t.safe.title} subtitle={app.checkName(run)}>
    <Button icon={FileText} feature="logs" onclick={() => (app.logOf = run.copyProfileId)}>
      {t.doctor.log}
    </Button>
    {#if !run.closing}
      <Button
        variant={run.outcome ? 'primary' : 'secondary'}
        disabled={working || !!locked}
        onclick={() => (finishing = true)}
      >
        {run.outcome ? t.safe.finish : t.safe.cancel}
      </Button>
    {/if}
  </PageHeader>

  <Notice>{source ? t.safe.untouched(source.name) : t.safe.orphan}</Notice>
  {#if locked}<Notice tone="locked">{locked}</Notice>{/if}
  {#if error}
    <Notice tone="blocker">
      <strong>{errorText(error).title}</strong>
      <p>{errorText(error).body}</p>
    </Notice>
  {/if}

  {#if run.closing}
    <section class="card stack">
      <h2>{t.safe.closingTitle}</h2>
      <p class="muted">{t.safe.closingBody}</p>
      <div class="row wrap">
        <Button
          variant="primary"
          icon={RefreshCw}
          disabled={working || !!locked}
          onclick={() => finish(false)}
        >
          {t.safe.closingRetry}
        </Button>
        {#if error?.code === 'SAFE_MODE_SAVE_UNAVAILABLE'}
          <Button variant="danger" disabled={working} onclick={() => (leaving = true)}>
            {t.safe.leave}
          </Button>
        {/if}
      </div>
    </section>
  {:else}
    {#if run.outcome}
      {const outcome = $derived(run.outcome)}
      <section class="card stack" aria-live="polite">
        {#if outcome.kind === 'suspect'}
          <h2>{t.safe.outcomes.suspect.title(nameOf(outcome.modId))}</h2>
          <p>{t.safe.outcomes.suspect.body}</p>
          {#if outcome.dependencies.length}
            <div>
              <p class="muted">{t.safe.outcomes.suspect.dependencies}</p>
              <ModNames ids={ordered(outcome.dependencies)} />
            </div>
          {/if}
          {#if source && culprit && culpritOn}
            <div>
              <Button
                icon={Power}
                disabled={!!app.sessionOf(source.id)}
                onclick={() =>
                  app.switchOff(source.id, culprit, t.doctor.disabled(nameOf(culprit)))}
              >
                {t.safe.disableIn(source.name)}
              </Button>
            </div>
          {/if}
        {:else if outcome.kind === 'undetermined'}
          <h2>{t.safe.outcomes.undetermined.title}</h2>
          <p>{t.safe.outcomes.undetermined.reasons[outcome.reason]}</p>
          <div>
            <p class="muted">{t.safe.outcomes.undetermined.suspects}</p>
            <ModNames ids={ordered(outcome.suspects)} />
          </div>
        {:else}
          <h2>{t.safe.outcomes[outcome.kind].title}</h2>
          <p>{t.safe.outcomes[outcome.kind].body}</p>
        {/if}
        <p class="small muted">{t.safe.outcomeNext}</p>
      </section>
    {/if}
    {#if run.step}
      {const step = $derived(run.step)}
      <section class="card stack" aria-live="polite">
        <div>
          <p class="small muted">{t.safe.step(run.trials.length + 1)}</p>
          <h2>{t.safe.stages[step.stage].title}</h2>
          <p class="muted">{t.safe.stages[step.stage].body}</p>
          {#if step.stage === 'no_mods' && run.overhaul}
            <p class="muted">{t.safe.baseStays}</p>
          {/if}
        </div>
        <div class="columns">
          <div>
            <h3>{t.safe.on(step.enabled.length)}</h3>
            <ModNames ids={ordered(step.enabled)} />
          </div>
          <div>
            <h3>{t.safe.off(step.disabled.length)}</h3>
            <ModNames ids={ordered(step.disabled)} />
          </div>
        </div>
        <div class="row wrap">
          <Button
            variant={run.launched ? 'secondary' : 'primary'}
            icon={Play}
            feature="launch"
            disabled={working || !!locked}
            onclick={() => (launching = true)}
          >
            {run.launched ? t.safe.again : t.safe.launch}
          </Button>
          {#if step.stage === 'custom'}
            <Button disabled={working || !!locked} onclick={() => setGroup([])}>
              {t.safe.groupReset}
            </Button>
          {/if}
        </div>
      </section>

      <section class="card stack">
        <h2>{t.safe.rateTitle}</h2>
        <p class="muted">{run.launched ? t.safe.rateBody : t.safe.rateLater}</p>
        <div class="row wrap">
          {#each verdicts as { value, icon } (value)}
            <Button
              {icon}
              disabled={working || !!locked || !run.launched}
              onclick={() => rate(value)}
            >
              {t.safe.verdicts[value]}
            </Button>
          {/each}
        </div>
      </section>
    {/if}

    <details class="card">
      <summary><h2>{t.safe.groupTitle}</h2></summary>
      <div class="stack">
        <p class="muted">{t.safe.groupBody}</p>
        <fieldset disabled={working || !!locked}>
          {#each tested as id (id)}
            <div class="row pick">
              <Toggle
                checked={group.includes(id)}
                label={t.safe.groupPick(nameOf(id))}
                onchange={(on) => (group = on ? [...group, id] : group.filter((x) => x !== id))}
              />
              <span class="clip" aria-hidden="true">{nameOf(id)}</span>
            </div>
          {/each}
        </fieldset>
        <div>
          <Button
            icon={FlaskConical}
            disabled={working || !!locked || !group.length}
            onclick={() => setGroup(group)}
          >
            {t.safe.groupApply}
          </Button>
        </div>
      </div>
    </details>

    {#if run.trials.length}
      <section class="card stack">
        <h2>{t.safe.history}</h2>
        <ol>
          {#each run.trials as trial, i (trial.sessionId)}
            <li class="row">
              <span class="muted">{i + 1}</span>
              <Badge tone={tones[trial.verdict]}>{t.safe.verdicts[trial.verdict]}</Badge>
              <span class="grow clip" title={ordered(trial.enabled).map(nameOf).join(', ')}>
                {trial.enabled.length
                  ? t.safe.trial(ordered(trial.enabled).map(nameOf).join(', '))
                  : t.safe.trialEmpty}
              </span>
            </li>
          {/each}
        </ol>
      </section>
    {/if}
  {/if}
  {#if !source && app.profiles.length}
    <div><Button href={href('doctor')}>{t.nav.doctor}</Button></div>
  {/if}
</div>

{#if launching}
  <LaunchDialog
    profile={{ id: run.copyProfileId, name: app.checkName(run), overhaul: run.overhaul }}
    check={run}
    onclose={() => (launching = false)}
  />
{/if}
{#if finishing}
  <Confirm
    title={run.outcome ? t.safe.finishTitle : t.safe.cancelTitle}
    body={t.safe.finishBody}
    action={run.outcome ? t.safe.finish : t.safe.cancelAction}
    onconfirm={() => void finish(false)}
    onclose={() => (finishing = false)}
  />
{/if}
{#if leaving}
  <Confirm
    title={t.safe.leaveTitle}
    body={t.safe.leaveBody}
    action={t.safe.leaveAction}
    onconfirm={() => void finish(true)}
    onclose={() => (leaving = false)}
  />
{/if}

<style>
  section,
  details {
    padding: 20px;
  }
  .columns {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--s5);
  }
  summary {
    cursor: pointer;
  }
  summary h2 {
    display: inline;
  }
  details .stack {
    margin-top: var(--s3);
  }
  fieldset {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  .pick {
    gap: var(--s1);
    min-width: 0;
  }
  li {
    min-height: 44px;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
</style>
