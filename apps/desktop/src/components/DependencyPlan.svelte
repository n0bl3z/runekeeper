<script lang="ts">
  import { backend } from '../lib/api';
  import type { DependencyPlan, DependencyStep, Id, Profile } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { href } from '../lib/router.svelte';
  import { issueText } from '../lib/text';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Loader from './Loader.svelte';
  import Locked from './Locked.svelte';

  /** План зависимостей. Каждый шаг — отдельная кнопка, сам он ничего не меняет. */
  let { profile }: { profile: Profile } = $props();

  let busy = $state(false);

  const nameOf = (id: Id | null) => (id && app.mod(id)?.name) || t.common.unknown;
  const label = (modId: Id, versionId: Id) =>
    app.mod(modId)?.versions.find((v) => v.id === versionId)?.label ?? '';
  const kinds = ['missing', 'conflicts', 'cycles', 'unknown'] as const;
  const quiet = (plan: DependencyPlan) =>
    !plan.steps.length && kinds.every((kind) => !plan[kind].length);

  function text(step: DependencyStep) {
    if (step.kind === 'enable') return t.deps.steps.enable(nameOf(step.modId));
    if (step.kind === 'add')
      return t.deps.steps.add(nameOf(step.modId), label(step.modId, step.versionId));
    if (step.kind === 'switch_version')
      return t.deps.steps.switch(
        nameOf(step.modId),
        label(step.modId, step.from),
        label(step.modId, step.to),
      );
    if (step.kind === 'install') {
      const wanted = [step.versionLabel, step.versionRange].filter(Boolean).join(', ');
      return t.deps.steps.install(step.name, wanted);
    }
    return t.deps.steps.reorder;
  }

  /** Порядок задаёт место каждому моду профиля. Пока моды не добавлены, применить его нельзя. */
  const ready = (ids: Id[]) =>
    ids.length === profile.mods.length &&
    ids.every((id) => profile.mods.some((m) => m.modId === id));

  async function run(step: DependencyStep) {
    if (step.kind === 'switch_version') {
      const { modId, to: versionId } = step;
      app.changing = { profileId: profile.id, change: { kind: 'set', modId, versionId } };
      return;
    }
    busy = true;
    if (step.kind === 'enable')
      await app.act(() => backend.setModEnabled(profile.id, step.modId, true), app.changed());
    if (step.kind === 'add')
      await app.addMod(profile.id, step.modId, step.versionId, app.changed());
    if (step.kind === 'reorder')
      await app.act(() => backend.setLoadOrder(profile.id, step.modIds), app.changed());
    busy = false;
  }
</script>

<section class="stack">
  <h3>{t.deps.plan}</h3>
  <Loader load={() => backend.resolveDependencies(profile.id)} rows={1}>
    {#snippet children(plan)}
      {#if plan.steps.length}
        <p class="small muted">{t.deps.planHint}</p>
        <Locked profileId={profile.id} quiet>
          <ol>
            {#each plan.steps as step (JSON.stringify(step))}
              <li class="row">
                <span class="grow">
                  {text(step)}
                  {#if step.kind === 'reorder'}
                    <span class="small muted">{step.modIds.map(nameOf).join(' → ')}</span>
                    {#if !ready(step.modIds)}
                      <span class="small muted">{t.deps.orderLater}</span>
                    {/if}
                  {/if}
                </span>
                {#if step.kind === 'install'}
                  <Button small href={href('browse')}>{t.deps.actions.install}</Button>
                {:else}
                  <Button
                    small
                    disabled={busy || (step.kind === 'reorder' && !ready(step.modIds))}
                    onclick={() => run(step)}
                  >
                    {t.deps.actions[step.kind]}
                  </Button>
                {/if}
              </li>
            {/each}
          </ol>
        </Locked>
      {/if}
      {#each kinds as kind (kind)}
        {#if plan[kind].length}
          <div>
            <h4>{plan.steps.length ? t.deps.left[kind] : t.deps.now[kind]}</h4>
            <ul>
              {#each plan[kind] as issue (issue.id)}
                <li class="row wrap">
                  <Badge tone={issue.severity}>{t.doctor.severity[issue.severity]}</Badge>
                  <span class="grow issue">
                    {issueText(issue).title(issue.subject)}
                    <span class="small muted">{issue.modIds.map(nameOf).join(', ')}</span>
                  </span>
                </li>
              {/each}
            </ul>
          </div>
        {/if}
      {/each}
      <p class="small muted">{quiet(plan) ? t.deps.quiet : t.deps.limits}</p>
    {/snippet}
  </Loader>
</section>

<style>
  section {
    gap: var(--s3);
  }
  h4 {
    margin-bottom: 2px;
    color: var(--text-2);
    font-size: var(--fs-small);
    font-weight: 600;
  }
  li {
    min-height: 52px;
    padding: 6px 0;
    border-top: 1px solid var(--line);
  }
  li .small {
    display: block;
  }
  .grow {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .issue {
    flex-basis: 220px;
  }
</style>
