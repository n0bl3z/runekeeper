<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { backend } from '../lib/api';
  import type { Archive, BackendError, Id, LayoutChoice, TaskProgress } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { Folder } from '../lib/icons';
  import { go } from '../lib/router.svelte';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import ErrorState from './ErrorState.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import PlanView from './PlanView.svelte';
  import Select from './Select.svelte';

  /** Архив или папка уже выбраны в системном диалоге: проверка, выбор папок и установка. */
  let {
    id,
    onclose,
    onfolder,
  }: {
    id: Id;
    onclose: () => void;
    /** Выбрать вместо архива распакованную папку. */
    onfolder: () => void;
  } = $props();

  // Путь в архиве не начинается с косой черты, поэтому совпадений с папкой нет.
  const NONE = '/none';
  const NEW = 'new';
  const LIBRARY = 'library';

  let archive = $state.raw<Archive | null>(null);
  let error = $state.raw<BackendError | null>(null);
  let progress = $state.raw<TaskProgress | null>(null);
  let installing = $state(false);

  let target = $state(NEW);
  let profileId = $state(
    untrack(() => (app.activeId && !app.sessionOf(app.activeId) ? app.activeId : LIBRARY)),
  );
  let name = $state('');
  let version = $state(new Date().toLocaleDateString('sv'));
  let packageRoot = $state(NONE);
  let nativeRoot = $state(NONE);

  const root = (value: string) => (value === NONE ? null : value);
  const layout = $derived<LayoutChoice>({
    package_root: root(packageRoot),
    native_root: root(nativeRoot),
  });
  const chosen = $derived(packageRoot !== NONE || nativeRoot !== NONE);
  const modId = $derived(target === NEW ? null : target);
  const filled = $derived(!!version.trim() && (!!modId || !!name.trim()));
  const folders = (list: string[]) => [
    { value: NONE, label: t.import.none },
    ...list.map((value) => ({
      value,
      label: value || (archive?.format === 'folder' ? t.import.rootFolder : t.import.root),
    })),
  ];

  async function inspect() {
    error = null;
    progress = null;
    try {
      const found = await backend.inspectArchive(id, (p) => (progress = p));
      name = found.suggestedName;
      packageRoot = found.recommended?.package_root ?? NONE;
      nativeRoot = found.recommended?.native_root ?? NONE;
      archive = found;
    } catch (e) {
      error = toBackendError(e);
    }
  }
  void inspect();
  onDestroy(() => void backend.discardArchive(id).catch(() => {}));

  /** Во время установки окно ждёт уборки, иначе результат остался бы неизвестен. */
  function close() {
    if (installing) void backend.cancelTask(id).catch(app.fail);
    else onclose();
  }

  async function install(e: SubmitEvent) {
    e.preventDefault();
    if (installing || !filled || !chosen) return;
    installing = true;
    progress = null;
    const title = (modId && app.mod(modId)?.name) || name.trim();
    const profile = app.profiles.find((p) => p.id === profileId);
    const result = await app.act(() =>
      backend.installMod(id, { layout, modId, name, version }, (p) => (progress = p)),
    );
    installing = false;
    if (!result) return;
    const done = result.value;
    onclose();
    if (!profile) {
      app.notify(done.alreadyInstalled ? t.import.already(title) : t.import.done(title));
      go('mods', done.modId);
      return;
    }
    const added = await app.addMod(
      profile.id,
      done.modId,
      done.versionId,
      t.import.added(title, profile.name),
    );
    if (!added) app.notify(t.import.notAdded(title), 'error');
    go('profiles', profile.id);
  }
  const formId = $props.id();
</script>

{#snippet bar(stage: TaskProgress['stage'])}
  <div class="stack" role="status">
    <p>{t.import.stages[progress?.stage ?? stage]}</p>
    <progress
      max={progress?.total || 1}
      value={progress?.done ?? 0}
      aria-label={t.import.stages[progress?.stage ?? stage]}
    ></progress>
    {#if progress}
      <p class="small muted">
        {t.import.progress(formatSize(progress.done), formatSize(progress.total))}
      </p>
    {/if}
  </div>
{/snippet}

{#snippet pickUnpacked()}
  <Button variant="primary" icon={Folder} onclick={onfolder}>{t.errors.pickUnpacked}</Button>
{/snippet}

<Dialog title={t.import.title} wide onclose={close}>
  {#if error}
    {const unpack = $derived(t.errors.unpack.includes(error.code))}
    <ErrorState {error} retry={inspect} action={unpack ? pickUnpacked : undefined} />
  {:else if !archive}
    {@render bar('hashing')}
  {:else if installing}
    {@render bar('extracting')}
  {:else}
    <form id={formId} class="stack" onsubmit={install}>
      <div class="row wrap">
        <Badge>{t.import.formats[archive.format]}, {formatSize(archive.sizeBytes)}</Badge>
        <p class="muted grow">{t.install.intro}</p>
      </div>
      {#each archive.installed as known (known.modId + known.version)}
        <Notice>
          {t.import.known(app.mod(known.modId)?.name ?? t.common.unknown, known.version)}
        </Notice>
      {/each}
      <div class="two">
        <Select
          label={t.import.target}
          bind:value={target}
          options={[
            { value: NEW, label: t.import.newMod },
            ...app.mods
              .filter((m) => m.installed && m.source === 'local')
              .map((m) => ({ value: m.id, label: t.import.newVersion(m.name) })),
          ]}
        />
        <Select
          label={t.import.profile}
          bind:value={profileId}
          options={[
            // Профиль с запущенной игрой менять нельзя, но в библиотеку мод поставить можно.
            ...app.profiles
              .filter((p) => !app.sessionOf(p.id))
              .map((p) => ({ value: p.id, label: p.name })),
            { value: LIBRARY, label: t.import.libraryOnly },
          ]}
        />
        {#if !modId}
          <label>
            <span class="small muted">{t.import.name}</span>
            <input class="input" bind:value={name} maxlength="120" aria-invalid={!name.trim()} />
          </label>
        {/if}
        <label>
          <span class="small muted">{t.import.version}</span>
          <input
            class="input"
            bind:value={version}
            maxlength="60"
            aria-invalid={!version.trim()}
            aria-describedby="{formId}-hint"
          />
        </label>
        <Select
          label={t.import.packageRoot}
          bind:value={packageRoot}
          options={folders(archive.packageRoots)}
        />
        <Select
          label={t.import.nativeRoot}
          bind:value={nativeRoot}
          options={folders(archive.nativeRoots)}
        />
      </div>
      <p id="{formId}-hint" class="small {filled ? 'muted' : 'blocker'}">
        {filled ? t.import.versionHint : t.import.required}
      </p>
      {#if !archive.recommended}<Notice tone="warning">{t.import.choose}</Notice>{/if}
      {#if chosen}
        {#key [packageRoot, nativeRoot, target, profileId].join('\n')}
          <Loader
            load={() =>
              backend.previewInstall(id, layout, modId, profileId === LIBRARY ? null : profileId)}
            rows={2}
          >
            {#snippet children(plan)}
              <PlanView {plan} modId={modId ?? id} />
              {#if plan.collisions.length}
                <p class="small muted">{t.import.collisionsHint}</p>
              {/if}
            {/snippet}
          </Loader>
        {/key}
      {/if}
    </form>
  {/if}
  {#snippet footer()}
    <Button onclick={close}>{installing ? t.import.cancel : t.common.cancel}</Button>
    {#if archive && !installing}
      <Button
        variant="primary"
        disabled={!filled || !chosen}
        onclick={() => (document.getElementById(formId) as HTMLFormElement).requestSubmit()}
      >
        {t.import.confirm}
      </Button>
    {/if}
  {/snippet}
</Dialog>

<style>
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--s4);
  }
  label {
    display: grid;
    gap: var(--s1);
  }
  progress {
    width: 100%;
    accent-color: var(--gold);
  }
</style>
