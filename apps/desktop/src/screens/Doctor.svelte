<script lang="ts">
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Cover from '../components/Cover.svelte';
  import DependencyPlan from '../components/DependencyPlan.svelte';
  import Empty from '../components/Empty.svelte';
  import IssueActions from '../components/IssueActions.svelte';
  import Loader from '../components/Loader.svelte';
  import Locked from '../components/Locked.svelte';
  import Menu from '../components/Menu.svelte';
  import Notice from '../components/Notice.svelte';
  import ReportDialog from '../components/ReportDialog.svelte';
  import SafeModeDialog from '../components/SafeModeDialog.svelte';
  import Select from '../components/Select.svelte';
  import { backend } from '../lib/api';
  import type { Check, CheckId, Severity } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import {
    Activity,
    ArrowUpDown,
    Boxes,
    ChevronRight,
    CircleCheck,
    CircleX,
    FileText,
    Files,
    FolderOpen,
    Gamepad,
    Info,
    Layers,
    Monitor,
    Power,
    Puzzle,
    RefreshCw,
    Save,
    Stethoscope,
    TriangleAlert,
    Wrench,
  } from '../lib/icons';
  import { go, href, router } from '../lib/router.svelte';
  import { detailText, issueText } from '../lib/text';
  import SafeMode from './SafeMode.svelte';

  const icons = {
    overhaul: Layers,
    game: Gamepad,
    engine: Boxes,
    runtime: Monitor,
    dependencies: Puzzle,
    conflicts: Files,
    saves: Save,
    folder: FolderOpen,
  };
  const severityIcons = { ok: CircleCheck, info: Info, warning: TriangleAlert, blocker: CircleX };

  const profile = $derived(app.profiles.find((p) => p.id === router.route.id) ?? app.active);
  /** Адрес с номером проверки открывает её вместо диагностики профиля. */
  const opened = $derived(app.safeModes.find((s) => s.id === router.route.id));
  const current = $derived(app.safeModes.find((s) => s.sourceProfileId === profile?.id));
  /** Отключить можно мод из списка профиля, но не основу. */
  const listed = (ids: string[]) => ids.filter((id) => profile?.mods.some((m) => m.modId === id));
  /** Об основе, дополнениях или повреждении: подробности здесь — не файл, который меняют моды. */
  const aboutBase = (check: Check, code: string) =>
    check.id === 'overhaul' || code.startsWith('OVERHAUL_') || code === 'MOD_FILES_DAMAGED';
  let picked = $state<CheckId | null>(null);
  let reporting = $state(false);
  let explaining = $state(false);

  const rank: Severity[] = ['blocker', 'warning', 'info', 'ok'];
  const worst = (checks: Check[]) =>
    [...checks].sort((a, b) => rank.indexOf(a.severity) - rank.indexOf(b.severity))[0];
  const count = (checks: Check[], severity: Severity) =>
    severity === 'ok'
      ? checks.filter((c) => c.severity === 'ok').length
      : checks.flatMap((c) => c.issues).filter((i) => i.severity === severity).length;
</script>

{#if opened}
  {#key opened.id}<SafeMode run={opened} />{/key}
{:else if !profile}
  <Empty icon={Stethoscope} title={t.doctor.noProfile} body={t.doctor.noProfileBody}>
    <Button variant="primary" href={href('profiles')}>{t.nav.profiles}</Button>
  </Empty>
{:else}
  <div class="page">
    <div class="backdrop" aria-hidden="true"><Cover cover={profile.cover} wide /></div>
    <div class="top row spread">
      <div class="row heading">
        <span class="mark"><Stethoscope size={34} strokeWidth={1.6} /></span>
        <div>
          <h1>{t.doctor.title}</h1>
          <p>{t.doctor.subtitle}</p>
        </div>
      </div>
      <div class="picker">
        <Select
          label={t.doctor.profile}
          value={profile.id}
          options={app.profiles.map((p) => ({ value: p.id, label: p.name }))}
          onchange={(id) => {
            picked = null;
            go('doctor', id);
          }}
        />
      </div>
    </div>

    {#key profile.id}
      <Loader load={(p) => backend.analyzeProfile(profile.id, p)} rows={5}>
        {#snippet children(checks)}
          {const check = $derived(checks.find((c) => c.id === picked) ?? worst(checks))}
          <div class="summary row wrap">
            <span class="count ok">
              <CircleCheck size={24} />{t.doctor.passed(count(checks, 'ok'))}
            </span>
            <span class={['count', { warning: count(checks, 'warning') }]}>
              <TriangleAlert size={24} />{t.doctor.warnings(count(checks, 'warning'))}
            </span>
            <span class={['count', { blocker: count(checks, 'blocker') }]}>
              <CircleX size={24} />{t.doctor.errors(count(checks, 'blocker'))}
            </span>
            <span class="grow"></span>
            <Button
              icon={FolderOpen}
              onclick={() => {
                picked = 'folder';
                void app.act(() => backend.discoverInstallations(), t.doctor.rerunDone);
              }}
            >
              {t.launch.proxyInspect}
            </Button>
            <Button feature="report" onclick={() => (reporting = true)}>{t.doctor.report}</Button>
            <Button
              variant="primary"
              icon={RefreshCw}
              onclick={() => app.act(() => backend.discoverInstallations(), t.doctor.rerunDone)}
            >
              {t.doctor.rerun}
            </Button>
          </div>

          <div class="split">
            <section class="card list">
              <h2>{t.doctor.list}</h2>
              <ul>
                {#each checks as c (c.id)}
                  {const Icon = $derived(icons[c.id])}
                  <li>
                    <button
                      class="check"
                      aria-current={c.id === check.id ? 'true' : undefined}
                      onclick={() => (picked = c.id)}
                    >
                      <Icon size={27} strokeWidth={1.5} aria-hidden="true" />
                      <span class="grow">
                        <strong>{t.doctor.checks[c.id].name}</strong>
                        <span class="small muted">{t.doctor.checks[c.id].hint}</span>
                      </span>
                      <span class="result small">
                        <Badge tone={c.severity}>{t.doctor.severity[c.severity]}</Badge>
                        <span class="clip">
                          {c.issues.length
                            ? t.doctor.nIssues(c.issues.length)
                            : (c.value ?? t.doctor.noIssues)}
                        </span>
                      </span>
                      <ChevronRight size={20} aria-hidden="true" />
                    </button>
                  </li>
                {/each}
              </ul>
            </section>

            <div class="stack" aria-live="polite">
              {#if check.id === 'dependencies'}
                <section class="card issue"><DependencyPlan {profile} /></section>
              {/if}
              {#each check.issues as issue (issue.id)}
                {const text = $derived(issueText(issue))}
                {const Icon = $derived(severityIcons[issue.severity])}
                <section class="card issue">
                  <div class="row lead">
                    <span class="sign {issue.severity}"><Icon size={26} /></span>
                    <div class="grow">
                      <h2>{text.title(issue.subject)}</h2>
                      {#if text.lead}<p class="muted">{text.lead}</p>{/if}
                    </div>
                  </div>
                  {#if issue.modIds.length}
                    <ul class="mods">
                      {#each issue.modIds.flatMap((id) => app.mod(id) ?? []) as mod (mod.id)}
                        <li class="row">
                          <span class="thumb"><Cover cover={mod.cover} thumb /></span>
                          <a class="grow" href={href('mods', mod.id)}>
                            <strong class="clip">{mod.name}</strong>
                            <span class="small muted clamp">{mod.summary}</span>
                          </a>
                          {#if !aboutBase(check, issue.code) && (check.id !== 'dependencies' || issue.code === 'MISSING_DEPENDENCY')}
                            <span class="touches small">
                              {issue.code === 'MISSING_DEPENDENCY'
                                ? t.doctor.needs
                                : t.doctor.changes}
                              <code>{issue.subject}</code>
                            </span>
                          {/if}
                        </li>
                      {/each}
                    </ul>
                  {/if}
                  {#if aboutBase(check, issue.code) && issue.files?.length}
                    <p class="small muted pad">
                      {t.doctor.details}:
                      {#each issue.files as file (file)}<code class="detail">
                          {detailText(file)}
                        </code>{/each}
                    </p>
                  {:else if (issue.fileCount ?? 0) > 1}
                    <p class="small muted pad">{t.doctor.moreFiles(issue.fileCount!)}</p>
                  {/if}
                  {#if text.problem}
                    <div class="block">
                      <Info size={22} class="gold" />
                      <div>
                        <h3>{t.doctor.problem}</h3>
                        <p class="muted">{text.problem}</p>
                      </div>
                    </div>
                  {/if}
                  <div class="block">
                    <Wrench size={22} class="gold" />
                    <div>
                      <h3>{t.doctor.actions}</h3>
                      <p class="muted">{text.fix}</p>
                    </div>
                  </div>
                  {#if issue.message}
                    <details class="small muted pad">
                      <summary>{t.errors.details}</summary>
                      <code>{issue.code}: {issue.subject}</code>
                    </details>
                  {/if}
                  <div class="row wrap actions">
                    {#if issue.code === 'SAVE_ISOLATION_UNVERIFIED' && !profile.separateSave}
                      <Button
                        variant="primary"
                        icon={Save}
                        onclick={() =>
                          app.act(
                            () => backend.updateProfile(profile.id, { separateSave: true }),
                            app.changed(),
                          )}
                      >
                        {t.doctor.enableSave}
                      </Button>
                    {:else if issue.code === 'MISSING_DEPENDENCY'}
                      <Button variant="primary" icon={Puzzle} href={href('browse')}>
                        {t.nav.browse}
                      </Button>
                    {:else if issue.code === 'FILE_OVERWRITE' || issue.code === 'MERGE_REQUIRED'}
                      <Button
                        variant={issue.code === 'MERGE_REQUIRED' ? 'secondary' : 'primary'}
                        icon={ArrowUpDown}
                        href={href('profiles', profile.id)}
                      >
                        {t.doctor.order}
                      </Button>
                    {:else}
                      <IssueActions {issue} profileId={profile.id} primary />
                    {/if}
                    {#if listed(issue.modIds).length}
                      <Locked profileId={profile.id} quiet>
                        <Menu
                          text={t.doctor.disable}
                          primary={issue.code === 'MERGE_REQUIRED'}
                          icon={Power}
                          label={t.doctor.disableWhich}
                          items={listed(issue.modIds).map((id) => {
                            const name = app.mod(id)?.name ?? id;
                            return {
                              label: name,
                              run: () =>
                                void app.switchOff(profile.id, id, t.doctor.disabled(name)),
                            };
                          })}
                        />
                      </Locked>
                    {/if}
                    <Button icon={FileText} feature="logs" onclick={() => (app.logOf = profile.id)}>
                      {t.doctor.log}
                    </Button>
                  </div>
                </section>
              {:else}
                <section class="card">
                  <Empty
                    icon={CircleCheck}
                    title={t.doctor.okTitle(t.doctor.checks[check.id].name)}
                    body={t.doctor.okBody}
                  />
                </section>
              {/each}
              <Notice>
                {t.doctor.disclaimer}
                <span class="safe">
                  {#if current}
                    <Button small icon={Activity} href={href('doctor', current.id)}>
                      {t.safe.resume}
                    </Button>
                  {:else}
                    <Button
                      small
                      icon={Activity}
                      feature="safeMode"
                      onclick={() => (explaining = true)}
                    >
                      {t.doctor.safeMode}
                    </Button>
                  {/if}
                </span>
              </Notice>
            </div>
          </div>
        {/snippet}
      </Loader>
    {/key}
  </div>
  {#if explaining}<SafeModeDialog {profile} onclose={() => (explaining = false)} />{/if}
  {#if reporting}<ReportDialog {profile} onclose={() => (reporting = false)} />{/if}
{/if}

<style>
  .detail {
    display: block;
  }
  .pad {
    padding: 0 var(--s5);
  }
  .page {
    position: relative;
    display: grid;
    gap: var(--s5);
  }
  .backdrop {
    position: absolute;
    inset: -20px calc(var(--page) * -1) auto;
    height: 190px;
  }
  .backdrop::after {
    content: '';
    position: absolute;
    inset: 0;
    background:
      linear-gradient(#0d111300 30%, var(--bg)),
      linear-gradient(90deg, var(--bg) 18%, #0d111300 70%);
  }
  .page > :global(:not(.backdrop)) {
    position: relative;
  }
  .heading {
    gap: 18px;
  }
  .heading p {
    margin-top: 3px;
    color: #d3d6d0;
  }
  .mark {
    display: grid;
    place-items: center;
    width: 70px;
    height: 70px;
    border: 1px solid var(--line-strong);
    border-radius: 12px;
    background: #1a2023;
    color: var(--title);
  }
  .picker {
    width: 300px;
    padding: 10px 12px 12px;
    border-radius: var(--r-card);
    background: #0d1113c9;
  }
  .count {
    display: inline-flex;
    align-items: center;
    gap: 12px;
    min-height: 54px;
    padding: 0 26px 0 20px;
    border: 1px solid var(--line);
    border-radius: var(--r-control);
    background: var(--surface-2);
    color: var(--text-2);
    font-size: var(--fs-h3);
    font-weight: 600;
  }
  .count.ok {
    background: var(--ok-wash);
    border-color: var(--ok-line);
    color: var(--ok);
  }
  .count.warning {
    background: var(--warn-wash);
    border-color: var(--warn-line);
    color: var(--warn);
  }
  .count.blocker {
    background: var(--err-wash);
    border-color: var(--err-line);
    color: var(--err);
  }
  .split {
    display: grid;
    grid-template-columns: minmax(0, 0.75fr) minmax(0, 1fr);
    gap: 18px;
    align-items: start;
  }
  .list {
    overflow: hidden;
  }
  .list h2 {
    padding: 16px 20px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: var(--s4);
    width: 100%;
    min-height: 76px;
    padding: 8px 12px 8px 20px;
    border: 1px solid transparent;
    border-top-color: var(--line);
    background: none;
    text-align: left;
  }
  .check:hover {
    background: #1c2225;
  }
  .check[aria-current] {
    border-color: var(--gold);
    border-radius: var(--r-control);
    background: var(--gold-wash);
  }
  .check:focus-visible {
    outline-offset: -4px;
  }
  .check strong {
    display: block;
    font-size: var(--fs-h3);
    font-weight: 600;
  }
  .result {
    display: grid;
    justify-items: center;
    gap: 4px;
    min-width: 124px;
    max-width: 150px;
  }
  .result .clip {
    max-width: 100%;
  }
  .issue {
    padding: 20px;
  }
  .lead {
    gap: var(--s4);
    margin-bottom: 14px;
  }
  .lead h2 {
    font-size: calc(var(--fs-h2) + 3px);
    overflow-wrap: anywhere;
  }
  .sign {
    display: grid;
    place-items: center;
    width: 48px;
    height: 48px;
    flex: none;
    border: 1px solid currentColor;
    border-radius: var(--r-control);
  }
  .sign.blocker {
    background: var(--err-wash);
  }
  .sign.warning {
    background: var(--warn-wash);
  }
  .mods {
    border: 1px solid var(--line);
    border-radius: var(--r-control);
  }
  .mods li {
    gap: var(--s4);
    padding: 10px 14px 10px 10px;
  }
  .mods li + li {
    border-top: 1px solid var(--line);
  }
  .mods strong {
    display: block;
  }
  .mods a:hover strong {
    color: var(--gold-bright);
  }
  .thumb {
    width: 124px;
    height: 58px;
    flex: none;
  }
  .touches {
    max-width: 250px;
    padding: 5px 10px;
    border: 1px solid var(--line);
    border-radius: var(--r-badge);
    background: #12171a;
    color: var(--text-2);
  }
  .touches code {
    color: var(--text);
  }
  .block {
    display: flex;
    gap: var(--s3);
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  .block p {
    max-width: 72ch;
    margin-top: 3px;
  }
  .actions {
    margin-top: 16px;
  }
  .safe {
    display: block;
    margin-top: 10px;
  }
  @media (max-width: 1400px) {
    .count {
      min-height: 46px;
      padding: 0 16px 0 13px;
    }
    .check {
      min-height: 64px;
      padding: 6px 8px 6px 14px;
      gap: var(--s3);
    }
    .mark {
      width: 60px;
      height: 60px;
    }
    .thumb {
      width: 64px;
      height: 54px;
    }
    .issue {
      padding: 16px;
    }
    .touches {
      max-width: 150px;
    }
  }
</style>
