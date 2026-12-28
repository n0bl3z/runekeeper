<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type {
    BackendError,
    ChangePlan,
    Id,
    OnProgress,
    Profile,
    TaskProgress,
    VersionChange,
  } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { formatDateTime } from '../lib/format';
  import { t } from '../lib/i18n';
  import { ArrowRight } from '../lib/icons';
  import { href } from '../lib/router.svelte';
  import { errorText, issueText } from '../lib/text';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import FileNames from './FileNames.svelte';
  import IssueActions from './IssueActions.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import Progress from './Progress.svelte';
  import Select from './Select.svelte';

  /** Разница и последствия смены версии или отката. До подтверждения ничего не меняется. */
  let {
    profile,
    change,
    onclose,
  }: { profile: Profile; change: VersionChange; onclose: () => void } = $props();

  const ALL = 'all';
  /** Версия для «Сменить версию», мод для отката. */
  let choice = $state<string>(
    untrack(() => (change.kind === 'set' ? change.versionId : (change.modId ?? ALL))),
  );
  /** Моды, которые можно вернуть по одному: их знает план отката всей сборки. */
  let single = $state.raw<Id[]>([]);
  let plan = $state.raw<ChangePlan | null>(null);
  let attempt = $state(0);
  let applying = $state(false);
  let progress = $state.raw<TaskProgress | null>(null);
  let error = $state.raw<BackendError | null>(null);

  const snapshot = $derived(
    change.kind === 'rollback' ? profile.history.find((s) => s.id === change.snapshotId) : null,
  );
  const target = $derived(change.kind === 'set' ? app.mod(change.modId) : undefined);
  const current = $derived(
    target &&
      (profile.overhaul?.modId === target.id
        ? profile.overhaul.versionId
        : profile.mods.find((m) => m.modId === target.id)?.versionId),
  );
  const name = (id: Id) => app.mod(id)?.name ?? t.common.unknown;
  const same = (p: ChangePlan) =>
    !p.mods.length &&
    !p.orderChanged &&
    !p.settingsChanged &&
    p.other.every((x) => x.what === 'game');
  const text = (what: ChangePlan['other'][number]['what'], value: string | null) =>
    (what === 'mode' ? (t.versions.modes as Record<string, string>)[value ?? ''] : value) ??
    t.common.unknown;

  async function load(onprogress: OnProgress) {
    void attempt;
    const picked = choice;
    plan = null;
    const next: VersionChange =
      change.kind === 'set'
        ? { ...change, versionId: picked }
        : { ...change, modId: picked === ALL ? null : picked };
    const found = await backend.planVersionChange(profile.id, next, onprogress);
    if (picked !== choice) return found;
    plan = found;
    if (next.kind === 'rollback' && !next.modId)
      single = found.mods
        .filter((m) => m.before && m.after && m.before.label !== m.after.label)
        .map((m) => m.modId);
    return found;
  }

  async function apply() {
    if (!plan || applying) return;
    applying = true;
    error = null;
    progress = null;
    try {
      const checks = await backend.applyVersionChange(profile.id, plan.id, (p) => (progress = p));
      const blockers = checks.filter((c) => c.severity === 'blocker').length;
      app.notify(change.kind === 'set' ? t.versions.updated : t.versions.rolledBack);
      if (blockers) app.notify(t.versions.afterwards(blockers), 'error');
      // Последним: вместе с окном исчезают и его данные.
      onclose();
      app.reload();
    } catch (e) {
      error = toBackendError(e);
      applying = false;
      attempt++;
    }
  }
</script>

<Dialog
  title={target
    ? t.versions.changeTitle(target.name)
    : t.versions.rollbackTitle(formatDateTime(snapshot?.createdAt ?? profile.updatedAt))}
  wide
  onclose={() => !applying && onclose()}
>
  <Notice>
    {target ? t.versions.changeSaves : t.versions.rollbackSaves}
    <a href={href('saves')} onclick={onclose}>{t.errors.actions.restore_backup}</a>
  </Notice>
  {#if error}
    <Notice tone="blocker">
      <strong>{errorText(error).title}</strong>
      <p>{errorText(error).body}</p>
    </Notice>
  {/if}
  {#if applying}
    <Progress stage="verifying" {progress} />
  {:else}
    {#if target}
      <Select
        label={t.versions.target(profile.name)}
        bind:value={choice}
        options={target.versions
          .filter((v) => v.id !== current)
          .map((v) => ({ value: v.id, label: v.label }))}
      />
    {:else if single.length}
      <Select
        label={t.versions.scope}
        bind:value={choice}
        options={[
          { value: ALL, label: t.versions.whole },
          ...single.map((id) => ({ value: id, label: t.versions.only(name(id)) })),
        ]}
      />
    {/if}
    {#key `${choice} ${attempt}`}
      <Loader {load} rows={3}>
        {#snippet children(found)}
          {#if same(found)}
            <Notice>{t.versions.same}</Notice>
          {:else}
            <h3>{t.versions.difference}</h3>
          {/if}
          <ul class="changes">
            {#each found.mods as row (row.modId)}
              <li>
                <strong>{name(row.modId)}</strong>
                {#if row.base}<span class="small gold">{t.overhaul.base}</span>{/if}
                <span class="row wrap">
                  {#if row.before}{row.before.label}{:else}{t.versions.absent}{/if}
                  <ArrowRight size={16} aria-label={t.versions.becomes} />
                  {#if row.after}<b>{row.after.label}</b>{:else}<b>{t.versions.removed}</b>{/if}
                  {#if row.before && row.after && row.before.enabled !== row.after.enabled}
                    <span class="small muted">
                      {row.after.enabled ? t.versions.turnsOn : t.versions.turnsOff}
                    </span>
                  {/if}
                </span>
                {#if row.files}
                  <FileNames title={t.versions.files.changed} names={row.files.changed} />
                  <FileNames title={t.versions.files.added} names={row.files.added} />
                  <FileNames title={t.versions.files.removed} names={row.files.removed} />
                {/if}
                {#if row.after?.dependencies.length}
                  <p class="small muted">
                    {t.mod.dependencies}: {row.after.dependencies.join(', ')}
                  </p>
                {/if}
              </li>
            {/each}
            {#each found.other as row (row.what)}
              <li>
                <strong>{t.versions.what[row.what]}</strong>
                <span class="row wrap">
                  {text(row.what, row.before)}
                  <ArrowRight size={16} aria-label={t.versions.becomes} />
                  <b>{text(row.what, row.after)}</b>
                </span>
              </li>
            {/each}
            {#if found.orderChanged}<li>{t.versions.order}</li>{/if}
            {#if found.settingsChanged}<li>{t.versions.settings}</li>{/if}
          </ul>
          {#if found.gameChanged}<Notice tone="warning">{t.versions.game}</Notice>{/if}
          {#each found.checks as issue (issue.id)}
            {const about = $derived(issueText(issue))}
            <Notice tone={issue.severity}>
              <strong>{about.title(issue.subject)}</strong>
              {#if issue.severity !== 'info'}<p>{about.fix}</p>{/if}
              {#if issue.severity === 'blocker'}
                <div class="row wrap fixes">
                  <IssueActions
                    {issue}
                    profileId={profile.id}
                    retry={() => attempt++}
                    onleave={onclose}
                  />
                </div>
              {/if}
            </Notice>
          {/each}
        {/snippet}
      </Loader>
    {/key}
  {/if}
  {#snippet footer()}
    <Button disabled={applying} onclick={onclose}>{t.common.cancel}</Button>
    <Button
      variant="primary"
      disabled={applying || !plan || plan.blocked || same(plan)}
      onclick={apply}
    >
      {change.kind === 'set'
        ? t.versions.change
        : choice === ALL
          ? t.versions.rollbackAll
          : t.versions.rollbackOne}
    </Button>
  {/snippet}
</Dialog>

<style>
  .changes {
    border: 1px solid var(--line);
    border-radius: var(--r-control);
  }
  .changes:empty {
    display: none;
  }
  li {
    display: grid;
    gap: var(--s1);
    padding: 10px 14px;
    overflow-wrap: anywhere;
  }
  .changes > li + li {
    border-top: 1px solid var(--line);
  }
  .row {
    gap: 6px 10px;
  }
  a {
    color: var(--gold-bright);
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .fixes {
    margin-top: var(--s2);
  }
</style>
