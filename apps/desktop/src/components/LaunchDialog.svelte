<script lang="ts">
  import { untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type {
    Accounts,
    BackendError,
    Issue,
    LaunchPlan,
    LaunchRequest,
    OnProgress,
    Profile,
    SafeMode,
  } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { t } from '../lib/i18n';
  import { Play } from '../lib/icons';
  import { go } from '../lib/router.svelte';
  import { errorText, issueText } from '../lib/text';
  import AccountSelect from './AccountSelect.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import FileNames from './FileNames.svelte';
  import IssueActions from './IssueActions.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import Skeleton from './Skeleton.svelte';
  import Toggle from './Toggle.svelte';

  let {
    profile,
    check,
    onclose,
  }: {
    profile: Pick<Profile, 'id' | 'name' | 'overhaul'>;
    /** Запускается шаг безопасного режима, а profile — диагностическая копия. */
    check?: SafeMode;
    onclose: () => void;
  } = $props();

  let found = $state.raw<Accounts | null>(null);
  let accountRef = $state<string | null>(null);
  let copyAllowed = $state(false);
  let modProxies = $state(false);
  /** Ответ о чужих DLL относится к составу, который показали. */
  let foreignSeen = '';
  let foreignOk = $state(false);
  let foreignRemember = $state(false);
  let accepted = $state(false);
  /** Что именно копируется в проверке, знает только ядро. */
  let copied = $state('');
  let attempt = $state(0);
  let plan = $state.raw<LaunchPlan | null>(null);
  let warned = $state(false);
  let starting = $state(false);
  let error = $state.raw<BackendError | null>(null);

  const consent = $derived(check ? t.safe.copy(copied) : t.launch.firstCopy);

  const request = $derived<LaunchRequest>({
    profileId: profile.id,
    accountRef,
    confirmFirstCopy: copyAllowed,
    ...(modProxies ? { modProxies } : {}),
  });

  /** Эти причины закрывают поля окна, а не исправления на других экранах. */
  const asked = (issue: Issue) =>
    issue.code === 'ACCOUNT_NOT_SELECTED' || issue.code === 'FIRST_COPY_CONFIRMATION';

  // Без списка аккаунтов причину назовёт сама проверка.
  void backend
    .listAccounts(untrack(() => profile.id))
    .catch((): Accounts => ({ accounts: [], lastUsed: null }))
    .then((accounts) => {
      accountRef = accounts.lastUsed;
      found = accounts;
    });

  /** Повторяется при каждом изменении выбора: старый план с новыми ответами не запустить. */
  async function load(onprogress: OnProgress) {
    void attempt;
    const current = request;
    plan = null;
    const result = await backend.preflight(current, onprogress);
    if (current !== request) return result.checks;
    copied = result.checks.find((i) => i.code === 'FIRST_COPY_CONFIRMATION')?.message ?? copied;
    plan = result.plan;
    const foreign = plan?.foreignDlls;
    if (foreign && foreign.confirmation !== foreignSeen) {
      foreignSeen = foreign.confirmation;
      foreignOk = foreignRemember = foreign.remembered;
    }
    if (plan?.proxy) accepted = false;
    warned =
      !!plan?.proxy ||
      result.checks.some(
        (i) => i.severity === 'warning' && !(foreign && i.code === 'GAME_DIR_MODIFIED'),
      );
    return result.checks;
  }

  async function resetSettings() {
    const done = await app.act(
      () => backend.resetProxySettings(profile.id),
      t.launch.proxyResetDone,
    );
    if (done) attempt++;
  }

  async function start() {
    starting = true;
    error = null;
    try {
      await backend.startSession({
        ...request,
        ...(plan?.proxy ? { proxy: plan.proxy.confirmation } : {}),
        ...(plan?.foreignDlls
          ? { foreignDlls: plan.foreignDlls.confirmation, rememberForeignDlls: foreignRemember }
          : {}),
      });
      app.failure = null;
      onclose();
      if (!check) go('home');
    } catch (e) {
      error = toBackendError(e);
      attempt++;
    }
    starting = false;
    app.reload();
  }
</script>

<Dialog title={check ? profile.name : `${t.launch.title}: ${profile.name}`} {onclose}>
  {#if check}<p class="muted">{t.safe.launchHint}</p>{/if}
  {#if !found}
    <Skeleton rows={2} />
  {:else}
    {#if error}
      <Notice tone="blocker">
        <strong>{errorText(error).title}</strong>
        <p>{errorText(error).body}</p>
      </Notice>
    {/if}
    <!-- Обычное сохранение основе не передаётся, выбирать аккаунт незачем. -->
    {#if found.accounts.length && !profile.overhaul}
      <AccountSelect
        accounts={found.accounts}
        value={accountRef}
        onchange={(id) => {
          accountRef = id;
          copyAllowed = false;
        }}
      />
    {/if}
    <Loader {load} rows={2}>
      {#snippet children(checks)}
        {#each checks.filter((i) => !asked(i) && !(plan?.foreignDlls && i.code === 'GAME_DIR_MODIFIED')) as issue (issue.id)}
          {const text = $derived(issueText(issue))}
          <Notice tone={issue.severity}>
            <strong>{text.title(issue.subject)}</strong>
            {#if ['GAME_DIR_MODIFIED', 'GAME_UNKNOWN_DLL', 'PROXY_CHANGED', 'PROXY_ENV_CONFLICT', 'PROXY_OCCUPIED', 'PROXY_RECIPE', 'PROXY_SAME_NAME', 'PROXY_STORAGE_CHANGED'].includes(issue.code)}
              <code>{issue.subject}</code>
            {/if}
            {#if issue.severity !== 'info'}<p>{text.fix}</p>{/if}
            {#if issue.severity === 'blocker'}
              <div class="row wrap fixes">
                <IssueActions
                  {issue}
                  profileId={check?.sourceProfileId ?? profile.id}
                  retry={() => attempt++}
                  onleave={onclose}
                />
              </div>
            {/if}
          </Notice>
        {/each}
        {#if copyAllowed || checks.some((i) => i.code === 'FIRST_COPY_CONFIRMATION')}
          <div class="row">
            <Toggle checked={copyAllowed} label={consent} onchange={(on) => (copyAllowed = on)} />
            <span aria-hidden="true">{consent}</span>
          </div>
        {/if}
        {#if !check && !profile.overhaul && (modProxies || checks.some((i) => i.code === 'PROXY_NOT_LOADED'))}
          <div class="row">
            <Toggle
              checked={modProxies}
              label={t.launch.proxy}
              onchange={(on) => (modProxies = on)}
            />
            <span aria-hidden="true">{t.launch.proxy}</span>
          </div>
        {/if}
        {#if plan?.foreignDlls}
          <Notice tone="warning">
            <strong>{t.launch.foreignTitle}</strong>
            <p>{t.launch.foreignBody}</p>
            {#each plan.foreignDlls.files as [name, sha256] (name)}
              <details class="small">
                <summary>{name} · SHA-256</summary>
                <code>{sha256}</code>
              </details>
            {/each}
            <p>{t.launch.foreignRisk}</p>
            <div class="row">
              <Toggle
                checked={foreignOk}
                label={t.launch.foreignAccept}
                onchange={(on) => (foreignOk = on)}
              />
              <span aria-hidden="true">{t.launch.foreignAccept}</span>
            </div>
            <div class="row">
              <Toggle
                checked={foreignRemember}
                label={t.launch.foreignRemember}
                onchange={(on) => (foreignRemember = on)}
              />
              <span aria-hidden="true">{t.launch.foreignRemember}</span>
            </div>
          </Notice>
        {/if}
        {#if plan?.proxy}
          {const nested = $derived(plan.proxy.files.filter((f) => f.name.includes('/')))}
          <Notice tone="warning">
            <strong>{t.launch.proxyList}</strong>
            <p>{t.launch.proxyRisk}</p>
            <p>{t.launch.foreignRisk}</p>
            <FileNames
              title={t.ownProxy.files}
              names={{ paths: nested.map((f) => f.name), total: nested.length }}
            />
            {#each plan.proxy.files.filter((f) => !f.name.includes('/')) as file (file.name)}
              <p>
                {file.name} · {file.keepExisting
                  ? t.launch.proxyKeep
                  : /\.dll$/i.test(file.name)
                    ? t.launch.proxyRemove
                    : t.launch.proxySettings}
              </p>
              {#if file.base}<p><strong>{t.launch.proxySaved}</strong></p>{/if}
              <details class="small">
                <summary>SHA-256 · {file.name}</summary>
                <code>{file.source} → {plan.proxy.root}/{file.name}</code>
                <code>{file.sha256}</code>
              </details>
            {/each}
            {#if plan.proxy.files.some((f) => f.base)}
              <div>
                <Button small onclick={resetSettings}>{t.launch.proxyReset}</Button>
              </div>
            {/if}
          </Notice>
        {/if}
        {#if plan}
          <p class="muted">{t.launch.intro}</p>
          <ol>
            <li>{t.launch.steps.check}</li>
            <li>{t.launch.steps.snapshot}</li>
            <li>
              {plan.copiesProfileSave
                ? t.safe.copyStep(plan.copiesProfileSave, plan.saveName)
                : plan.copiesVanillaSave
                  ? t.launch.steps.firstCopy(plan.saveName)
                  : plan.backsUpSave
                    ? t.launch.steps.backup(plan.saveName)
                    : t.launch.steps.noSave}
            </li>
            <li>{plan.mode === 'vanilla' ? t.launch.steps.vanilla : t.launch.steps.modded}</li>
          </ol>
          <details class="small muted">
            <summary>{t.launch.command}</summary>
            {#each Object.entries(plan.envOverrides ?? {}) as [key, value] (key)}
              <code>{key}={value}</code>
            {/each}
            <code>{[plan.program, ...plan.argv].join(' ')}</code>
          </details>
          {#if warned}
            <div class="row">
              <Toggle
                checked={accepted}
                label={t.launch.accept}
                onchange={(on) => (accepted = on)}
              />
              <span aria-hidden="true">{t.launch.accept}</span>
            </div>
          {/if}
        {/if}
      {/snippet}
    </Loader>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>{t.common.close}</Button>
    <Button
      variant="primary"
      icon={Play}
      feature="launch"
      disabled={!plan || starting || (warned && !accepted) || (!!plan.foreignDlls && !foreignOk)}
      onclick={start}
    >
      {starting ? t.launch.starting : t.launch.run}
    </Button>
  {/snippet}
</Dialog>

<style>
  ol {
    display: grid;
    gap: var(--s2);
    padding-left: 1.4em;
    list-style: decimal;
  }
  li::marker {
    color: var(--gold);
  }
  .fixes {
    margin-top: var(--s2);
  }
  summary {
    cursor: pointer;
    padding: 4px 0;
  }
</style>
