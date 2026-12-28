<script lang="ts">
  import ProtonSetup from '../components/ProtonSetup.svelte';
  import { ready, protonGroups } from '../lib/runtimes';
  import WineSetup from '../components/WineSetup.svelte';
  import Badge from '../components/Badge.svelte';
  import Button from '../components/Button.svelte';
  import Cover from '../components/Cover.svelte';
  import Loader from '../components/Loader.svelte';
  import Notice from '../components/Notice.svelte';
  import ProfileForm from '../components/ProfileForm.svelte';
  import { backend } from '../lib/api';
  import type { Issue, NewProfile, SupportStatus } from '../lib/api/types';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Check, FolderOpen, Search } from '../lib/icons';
  import { go } from '../lib/router.svelte';
  import { issueText } from '../lib/text';

  const steps = ['game', 'runtime', 'profile'] as const;
  let at = $state(0);
  let searching = $state(false);
  let installationId = $state('');
  let runtimeId = $state('');
  /** null — ещё не искали. */
  let problems = $state.raw<Issue[] | null>(null);
  const step = $derived(steps[at]);
  const heading = $derived(t.welcome[`${step}Title`]);

  async function search() {
    searching = true;
    const found = await app.act(() => backend.discoverInstallations());
    if (found) problems = found.value.issues;
    searching = false;
  }

  async function addFolder() {
    const found = await app.act(() => backend.addManualInstallation());
    if (found?.value) {
      installationId = found.value.id;
      runtimeId = '';
    }
  }

  async function finish(input: NewProfile) {
    const result = await app.act(
      () => backend.createProfile({ ...input, installationId, runtimeId }),
      t.profiles.created(input.name),
    );
    if (result) go('home');
  }

  const manual = $derived(
    app.installations.find((i) => i.id === installationId)?.source === 'manual',
  );
  const available = $derived(ready(app.runtimes, installationId));
  const blocked = $derived(
    app.runtimes.flatMap((r) => {
      const reason = manual && r.proton ? r.proton.problem : r.unavailable?.[installationId];
      return reason ? [{ id: r.id, name: r.name, prefix: r.prefix, reason }] : [];
    }),
  );

  const tone = (s: SupportStatus) => (s === 'supported' ? 'ok' : 'warning');
</script>

{#snippet notices(issues: Issue[])}
  {#each issues as issue (issue.id)}
    {const text = $derived(issueText(issue))}
    <Notice tone={issue.severity}>{text.title(issue.subject)}. {text.fix}</Notice>
  {/each}
{/snippet}

{#snippet choice(
  group: string,
  item: { id: string; name: string; status: SupportStatus },
  hint: string,
  checked: boolean,
  pick: (id: string) => void,
)}
  <label class="choice row">
    <input type="radio" name={group} {checked} onchange={() => pick(item.id)} />
    <span class="grow">
      <strong>{item.name}</strong>
      <span class="small muted selectable">{hint}</span>
    </span>
    <Badge tone={tone(item.status)}>{t.support[item.status]}</Badge>
  </label>
{/snippet}

<div class="welcome card">
  <div class="side">
    <div class="art"><Cover cover="vigil" thumb /></div>
    <div class="intro">
      <h1>{t.welcome.title}</h1>
      <p>{t.welcome.subtitle}</p>
      <ol>
        {#each steps as s, i (s)}
          <li class={{ done: i < at }} aria-current={i === at ? 'step' : undefined}>
            <span class="dot">
              {#if i < at}<Check size={16} />{:else}{i + 1}{/if}
            </span>
            {t.welcome.steps[s]}
          </li>
        {/each}
      </ol>
    </div>
  </div>

  <div class="work">
    <div aria-live="polite">
      <span class="sr-only">{t.welcome.progress(at + 1)}</span>
      <h2>{heading}</h2>
      <p class="muted">{t.welcome[`${step}Body`]}</p>
    </div>

    <!-- Прокручивается только содержимое шага: шаги и кнопки видны всегда. -->
    <div class="stack content">
      {#if step === 'game'}
        {#each app.installations as i (i.id)}
          {@render choice('game', i, i.path, installationId === i.id, (id) => {
            installationId = id;
            runtimeId = '';
          })}
        {/each}
        {#if app.info?.demo && app.installations.length}
          <p class="small muted">{t.welcome.foundNote}</p>
        {/if}
        {#if problems}
          {#if !app.installations.length}
            <Notice tone="warning">{t.settings.noInstallations}</Notice>
          {/if}
          {@render notices(problems)}
        {/if}
        <div class="row wrap">
          <Button
            variant={app.installations.length ? 'secondary' : 'primary'}
            icon={Search}
            disabled={searching}
            onclick={search}
          >
            {searching ? t.welcome.searching : t.welcome.search}
          </Button>
          <Button icon={FolderOpen} feature="filePicker" onclick={addFolder}>
            {t.welcome.manual}
          </Button>
        </div>
      {:else if step === 'runtime'}
        {#if manual && !runtimeId}
          <ProtonSetup onchoose={(id) => (runtimeId = id)} />
        {/if}
        {#each available as r (r.id)}
          {@render choice(
            'runtime',
            r,
            [
              r.kind === 'steam_proton' ? t.welcome.native : r.version,
              r.plainWine && t.welcome.wineWarning,
              r.kind === 'wine_custom' && r.runner,
              r.prefix && t.welcome.prefix(r.prefix),
            ]
              .filter(Boolean)
              .join('. '),
            runtimeId === r.id,
            (id) => (runtimeId = id),
          )}
        {:else}{#if !manual}<Notice tone="warning">{t.settings.noRuntimes}</Notice>{/if}{/each}
        {#if manual}
          {#if runtimeId && protonGroups(app.runtimes).length}
            <div><Button small onclick={() => (runtimeId = '')}>{t.welcome.proton}</Button></div>
          {/if}
          <WineSetup onchoose={(id) => (runtimeId = id)} />
        {/if}
        {#if blocked.length}
          <details>
            <summary>{t.welcome.blocked}</summary>
            {#each blocked as item (item.id)}
              <p class="small muted selectable">
                {item.name} · {item.prefix ?? ''} — {item.reason}
              </p>
            {/each}
          </details>
        {/if}
        {#if runtimeId}
          {#key runtimeId}
            <Loader load={() => backend.validateRuntime(installationId, runtimeId)} rows={1}>
              {#snippet children(result)}{@render notices(result.issues)}{/snippet}
            </Loader>
          {/key}
        {/if}
      {:else}
        <ProfileForm
          id="first-profile"
          brief
          defaults={{ name: t.welcome.defaultName }}
          onsubmit={finish}
        />
      {/if}
    </div>

    <div class="row foot">
      <Button variant="ghost" onclick={() => go('home')}>{t.welcome.skip}</Button>
      <span class="grow"></span>
      {#if at > 0}<Button onclick={() => at--}>{t.common.back}</Button>{/if}
      {#if step === 'profile'}
        <Button
          variant="primary"
          onclick={() =>
            (document.getElementById('first-profile') as HTMLFormElement).requestSubmit()}
        >
          {t.welcome.finish}
        </Button>
      {:else}
        <Button
          variant="primary"
          disabled={!(step === 'game' ? installationId : available.some((r) => r.id === runtimeId))}
          onclick={() => at++}
        >
          {t.common.next}
        </Button>
      {/if}
    </div>
  </div>
</div>

<style>
  .welcome {
    display: grid;
    grid-template-rows: minmax(0, 1fr);
    grid-template-columns: clamp(230px, 31%, 720px) minmax(0, 1fr);
    height: 100%;
    overflow: hidden;
  }
  .side {
    position: relative;
    display: flex;
    align-items: flex-end;
    border-right: 1px solid var(--line);
  }
  .art {
    position: absolute;
    inset: 0;
  }
  .art::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(#0d111300, #0d1113d9 62%);
  }
  .intro {
    position: relative;
    display: grid;
    gap: var(--s3);
    padding: clamp(16px, 4vh, 32px);
  }
  ol {
    display: grid;
    gap: 10px;
    margin-top: var(--s4);
  }
  li {
    display: flex;
    align-items: center;
    gap: var(--s3);
    color: var(--text-2);
  }
  li[aria-current] {
    color: var(--title);
    font-weight: 600;
  }
  .dot {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border: 1px solid var(--line-strong);
    border-radius: 50%;
    background: #12171a;
  }
  li[aria-current] .dot {
    border-color: var(--gold);
    color: var(--gold);
  }
  .done .dot {
    background: var(--gold);
    border-color: var(--gold);
    color: var(--gold-ink);
  }
  .work {
    display: flex;
    flex-direction: column;
    gap: var(--s5);
    min-height: 0;
    padding: clamp(16px, 4vh, 32px) 32px;
  }
  .content {
    flex: 1;
    min-height: 0;
    /* Место для рамки фокуса, которую иначе срежет прокрутка. */
    margin: 0 -4px;
    padding: 4px;
    overflow-y: auto;
  }
  .work h2 {
    margin-bottom: 6px;
    font-size: 26px;
  }
  .choice {
    min-height: 74px;
    padding: 12px 18px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    background: #12171a;
    cursor: pointer;
  }
  .choice:hover {
    border-color: #687073;
  }
  .choice:has(:checked) {
    border-color: var(--gold);
    background: var(--gold-wash);
  }
  .choice strong,
  .choice .small {
    display: block;
  }
  .choice input {
    width: 20px;
    height: 20px;
    accent-color: var(--gold);
  }
  .foot {
    padding-top: var(--s4);
    border-top: 1px solid var(--line);
  }
</style>
