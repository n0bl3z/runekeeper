<script lang="ts">
  import RuntimeSelect from '../components/RuntimeSelect.svelte';
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Cover from '../components/Cover.svelte';
  import ExitNotice from '../components/ExitNotice.svelte';
  import Empty from '../components/Empty.svelte';
  import LaunchDialog from '../components/LaunchDialog.svelte';
  import Loader from '../components/Loader.svelte';
  import Locked from '../components/Locked.svelte';
  import Menu from '../components/Menu.svelte';
  import Notice from '../components/Notice.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import ProfileDialog from '../components/ProfileDialog.svelte';
  import Select from '../components/Select.svelte';
  import { backend } from '../lib/api';
  import type { Id, OnProgress } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import {
    Activity,
    ArrowRight,
    Check,
    CircleCheck,
    CircleX,
    FileText,
    Gamepad,
    HardDrive,
    Info,
    Layers,
    Play,
    Plus,
    Power,
    Save,
    TriangleAlert,
    User,
    Wrench,
  } from '../lib/icons';
  import { ready } from '../lib/runtimes';
  import { go, href } from '../lib/router.svelte';

  let launching = $state(false);
  let creating = $state(false);

  const profile = $derived(app.active);
  const installation = $derived(app.installations.find((i) => i.id === profile?.installationId));
  const runtime = $derived(app.runtimes.find((r) => r.id === profile?.runtimeId));
  const engine = $derived(profile?.engineVersion ?? t.common.notSelected);
  const enabled = $derived(
    profile?.mods.filter((m) => m.enabled).flatMap((m) => app.mod(m.modId) ?? []) ?? [],
  );

  /** Установку уже занимает сессия, возможно, другого профиля. */
  const session = $derived(app.sessions.find((s) => s.installationId === profile?.installationId));
  const failure = $derived(app.failure?.profileId === profile?.id ? app.failure : null);
  /** Для запуска нужна другая среда. */
  const unsupported = ['LAUNCH_NOT_SUPPORTED', 'STEAM_GAME_REQUIRED', 'RUNTIME_UNSUPPORTED'];

  const load = async (id: Id, onprogress: OnProgress) => {
    const [checks, backups, log] = await Promise.all([
      backend.analyzeProfile(id, onprogress),
      backend.listBackups(),
      backend.getSessionLog(id, true).catch(() => null),
    ]);
    const issues = checks.flatMap((c) => c.issues);
    return {
      checks,
      exit: log?.exit,
      loaders: issues.find((i) => i.code === 'GAME_DIR_MODIFIED')?.subject,
      blocked: issues.some((i) => i.severity === 'blocker'),
      unsupported: issues.some((i) => unsupported.includes(i.code)),
      warnings: issues.filter((i) => i.severity === 'warning').length,
      conflicts:
        checks.find((c) => c.id === 'conflicts')?.issues.filter((i) => i.severity !== 'info')
          .length ?? 0,
      backups: backups.filter((b) => b.profileId === id).length,
    };
  };
  const checkIcons = { ok: CircleCheck, info: Info, warning: TriangleAlert, blocker: CircleX };
</script>

<div class="stack home">
  <PageHeader title={t.nav.home} />
  {#if !profile}
    <div class="card">
      <Empty icon={User} title={t.home.emptyTitle} body={t.home.emptyBody}>
        <Button variant="primary" icon={Plus} onclick={() => (creating = true)}>
          {t.profiles.create}
        </Button>
      </Empty>
    </div>
  {:else}
    {#key profile.id}
      <Loader load={(p) => load(profile.id, p)}>
        {#snippet children(state)}
          <section class="hero card">
            <div class="art"><Cover cover={profile.cover} wide /></div>
            <div class="copy">
              <h2 class="clamp" title={profile.name}>{profile.name}</h2>
              <p>
                Elden Ring {installation?.gameVersion ?? ''} · ME3 {engine} · {runtime?.name ??
                  t.common.unknown}{runtime?.kind === 'steam_proton'
                  ? ' · ME3 Linux'
                  : ''}{runtime?.kind === 'wine_custom' ? ' · ' + t.support[runtime.status] : ''}
              </p>
              <div class="row wrap">
                {#if session}
                  <Button variant="primary" icon={Play} disabled>{t.home.playing}</Button>
                {:else if state.blocked}
                  <Button variant="primary" icon={Wrench} href={href('doctor', profile.id)}>
                    {t.home.fix}
                  </Button>
                {:else}
                  <Button variant="primary" icon={Play} onclick={() => (launching = true)}>
                    {t.home.play}
                  </Button>
                {/if}
                <Button icon={CircleCheck} href={href('doctor', profile.id)}>{t.home.check}</Button>
              </div>
              {#if session}
                <p class="small">{t.session.status[session.status]}</p>
              {:else if state.blocked}
                <p class="row small blocker">
                  <CircleX size={17} aria-hidden="true" />{state.unsupported
                    ? t.home.unsupportedHint
                    : t.home.blockedHint(profile.name)}
                </p>
              {/if}
            </div>
          </section>

          {#if installation?.source === 'manual' && !session && (runtime?.kind !== 'wine_custom' || runtime.status !== 'experimental') && app.can('wine') && app.info?.platform === 'Linux'}
            <div class="card wine stack">
              <RuntimeSelect
                installationId={profile.installationId}
                value={profile.runtimeId}
                profileId={profile.id}
              />
            </div>
          {/if}
          {#if !session && state.exit}
            <ExitNotice exit={state.exit} currentLoaders={state.loaders} profileId={profile.id} />
          {:else if failure}
            <Notice tone="blocker">
              <div class="row spread">
                <p>
                  <strong>{t.home.lastFailed}:</strong>
                  {t.session.codes[failure.errorCode ?? '']}
                </p>
                <Button
                  small
                  icon={FileText}
                  feature="logs"
                  onclick={() => (app.logOf = profile.id)}
                >
                  {t.doctor.log}
                </Button>
              </div>
            </Notice>
          {/if}

          <section class="strip card">
            <Locked profileId={profile.id} quiet>
              <Select
                label={t.home.installation}
                icon={HardDrive}
                value={profile.installationId}
                options={app.installations.map((i) => ({ value: i.id, label: i.name }))}
                onchange={(installationId) =>
                  app.act(() => {
                    const steam = app.installations.some(
                      (i) => i.id === installationId && i.source === 'steam',
                    );
                    const native = steam
                      ? ready(app.runtimes, installationId).find((r) => r.kind === 'steam_proton')
                      : undefined;
                    return backend.updateProfile(profile.id, {
                      installationId,
                      runtimeId: native?.id,
                    });
                  }, app.changed())}
              />
            </Locked>
            <div class="fact">
              <span class="small muted">{t.home.status}</span>
              {#if session}
                <span class="row"><Gamepad size={18} />{t.home.playing}</span>
              {:else if state.blocked}
                <span class="row blocker"><CircleX size={18} />{t.home.blocked}</span>
              {:else if state.warnings}
                <span class="row warning">
                  <TriangleAlert size={18} />{t.home.warnings(state.warnings)}
                </span>
              {:else}
                <span class="row ok"><CircleCheck size={18} />{t.home.ready}</span>
              {/if}
            </div>
            <Select
              label={t.home.profile}
              icon={Layers}
              value={profile.id}
              options={app.profiles.map((p) => ({ value: p.id, label: p.name }))}
              onchange={(id) => app.act(() => backend.setActiveProfile(id), app.changed())}
            />
            <div class="fact">
              <span class="small muted">{t.home.engine}</span>
              <span class="row"><Gamepad size={19} />ME3 {engine}</span>
            </div>
          </section>

          <section class="stats">
            <a class="stat card" href={href('mods')}>
              <span class="gold"><Layers size={34} strokeWidth={1.5} /></span>
              <span class="grow">{t.home.mods}<strong>{enabled.length}</strong></span>
              <Badge
                tone={enabled.length ? 'ok' : 'neutral'}
                icon={enabled.length ? Check : undefined}
              >
                {enabled.length ? t.home.enabled : t.home.none}
              </Badge>
            </a>
            <a
              class={['stat card', { attention: state.conflicts }]}
              href={href('doctor', profile.id)}
            >
              <span class={state.conflicts ? 'warning' : 'ok'}>
                {#if state.conflicts}<TriangleAlert size={34} strokeWidth={1.5} />
                {:else}<CircleCheck size={34} strokeWidth={1.5} />{/if}
              </span>
              <span class="grow">{t.home.conflicts}<strong>{state.conflicts}</strong></span>
              <Badge tone={state.conflicts ? 'warning' : 'ok'}>
                {state.conflicts ? t.home.attention : t.home.noConflicts}
              </Badge>
            </a>
            <a class="stat card" href={href('saves')}>
              <span class="ok"><Save size={34} strokeWidth={1.5} /></span>
              <span class="grow">{t.home.saves}<strong>{state.backups}</strong></span>
              <Badge
                tone={state.backups ? 'ok' : 'neutral'}
                icon={state.backups ? Check : undefined}
              >
                {state.backups ? t.home.available : t.home.none}
              </Badge>
            </a>
          </section>

          <div class="panels">
            <section class="card panel">
              <header class="row spread">
                <h2 class="row"><Layers size={22} class="gold" />{t.home.activeMods}</h2>
                <a class="link" href={href('mods')}>{t.home.allMods}<ArrowRight size={17} /></a>
              </header>
              {#if enabled.length}
                <Locked profileId={profile.id} quiet>
                  <ul class="mods">
                    {#each enabled.slice(0, 3) as mod (mod.id)}
                      <li class="row">
                        <span class="thumb"><Cover cover={mod.cover} thumb /></span>
                        <a class="grow" href={href('mods', mod.id)}>
                          <strong class="clip">{mod.name}</strong>
                          <span class="small muted clamp">{mod.summary}</span>
                        </a>
                        <span class="row small ok state"><i></i>{t.mods.enabled}</span>
                        <Menu
                          label={t.common.actionsFor(mod.name)}
                          items={[
                            {
                              label: t.common.open,
                              icon: ArrowRight,
                              run: () => go('mods', mod.id),
                            },
                            {
                              label: t.doctor.disable,
                              icon: Power,
                              run: () =>
                                app.act(
                                  () => backend.setModEnabled(profile.id, mod.id, false),
                                  t.doctor.disabled(mod.name),
                                ),
                            },
                          ]}
                        />
                      </li>
                    {/each}
                  </ul>
                </Locked>
              {:else}
                <Empty icon={Layers} title={t.home.emptyMods} body={t.home.emptyModsBody}>
                  <Button href={href('browse')}>{t.mods.add}</Button>
                </Empty>
              {/if}
            </section>

            <section class="card panel">
              <header class="row">
                <h2 class="row"><Activity size={22} class="gold" />{t.home.health}</h2>
              </header>
              <ul class="checks">
                {#each state.checks as check (check.id)}
                  {const Icon = $derived(checkIcons[check.severity])}
                  <li class="row">
                    <span class={check.severity}><Icon size={19} aria-hidden="true" /></span>
                    <span class="grow">{t.doctor.checks[check.id].name}</span>
                    <span class="small clip {check.issues.length ? check.severity : 'muted'}">
                      {check.issues.length
                        ? t.doctor.nIssues(check.issues.length)
                        : (check.value ?? t.doctor.severity.ok)}
                    </span>
                  </li>
                {/each}
              </ul>
              <div class="cta">
                <Button icon={Wrench} href={href('doctor', profile.id)}>{t.home.openDoctor}</Button>
              </div>
            </section>
          </div>
        {/snippet}
      </Loader>
    {/key}
  {/if}
</div>

{#if launching && profile}
  <LaunchDialog {profile} onclose={() => (launching = false)} />
{/if}
{#if creating}<ProfileDialog onclose={() => (creating = false)} />{/if}

<style>
  .wine {
    padding: 14px 20px;
  }

  .hero {
    position: relative;
    display: flex;
    align-items: center;
    min-height: 214px;
    overflow: hidden;
  }
  .art {
    position: absolute;
    inset: 0;
  }
  .art::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(90deg, #0d1113d9 20%, #0d111300 62%);
  }
  .copy {
    position: relative;
    display: grid;
    gap: 10px;
    max-width: 720px;
    padding: 22px 36px;
  }
  .copy h2 {
    font-size: var(--fs-display);
    font-weight: 500;
    line-height: 1.12;
  }
  .copy p {
    color: #d3d6d0;
    font-size: var(--fs-h3);
  }
  .copy p.small {
    font-size: var(--fs-small);
    color: var(--err);
    gap: 8px;
  }
  .copy .wrap {
    margin-top: 8px;
  }
  .copy :global(.btn) {
    min-width: 176px;
    min-height: 48px;
    font-size: var(--fs-h3);
  }
  .strip {
    display: grid;
    grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr) minmax(0, 1.25fr) auto;
    gap: var(--s5);
    padding: 12px 20px 14px;
  }
  .fact {
    display: grid;
    gap: 6px;
    padding-left: var(--s5);
    border-left: 1px solid var(--line);
  }
  .fact .row {
    gap: 9px;
    min-height: 40px;
    font-weight: 500;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--s4);
  }
  .stat {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s4);
    min-height: 88px;
    padding: 12px 20px;
  }
  .stat .grow {
    min-width: min-content;
  }
  .stat:hover {
    border-color: var(--line-strong);
  }
  .stat strong {
    display: block;
    font-size: 28px;
    font-weight: 500;
    line-height: 1.15;
    font-variant-numeric: tabular-nums;
  }
  .attention {
    background: linear-gradient(100deg, #2a2317, #1a1b19);
    border-color: var(--gold-line);
  }
  .panels {
    display: grid;
    grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr);
    gap: var(--s4);
  }
  .panel header {
    min-height: 54px;
    padding: 6px 20px;
    border-bottom: 1px solid var(--line);
  }
  .panel h2 {
    font-size: var(--fs-h2);
  }
  .mods {
    display: grid;
    gap: 9px;
    padding: 14px;
  }
  .mods li {
    gap: var(--s4);
    min-height: 82px;
    padding: 5px 8px 5px 5px;
    border: 1px solid var(--line);
    border-radius: var(--r-control);
    background: #1a2023;
  }
  .thumb {
    width: 156px;
    height: 72px;
    flex: none;
  }
  .mods a:hover strong {
    color: var(--gold-bright);
  }
  .mods strong {
    display: block;
    font-size: var(--fs-h3);
  }
  .state {
    gap: 8px;
  }
  .state i {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--ok);
  }
  .checks {
    padding: 6px 20px;
  }
  .checks li {
    min-height: 35px;
    border-bottom: 1px solid var(--line);
  }
  .checks li > span:first-child {
    display: grid;
  }
  .checks .clip {
    max-width: 55%;
  }
  .cta {
    display: grid;
    padding: 6px 18px 16px;
  }
  .cta :global(.btn) {
    border-color: var(--gold-line);
    color: var(--gold-bright);
  }
  @media (max-width: 1400px) {
    .hero {
      min-height: 176px;
    }
    .copy {
      padding: 14px 26px;
      gap: 6px;
    }
    .copy :global(.btn) {
      min-height: 44px;
    }
    .strip {
      gap: var(--s4);
      padding: 10px 16px 12px;
    }
    .fact {
      padding-left: var(--s4);
    }
    .stat {
      min-height: 74px;
      padding: 8px 16px;
      gap: var(--s3);
    }
    .thumb {
      width: 112px;
      height: 64px;
    }
    .mods li {
      min-height: 74px;
    }
  }
</style>
