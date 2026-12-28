<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import { backend } from '../lib/api';
  import type { Archive, BackendError, Id, LayoutChoice, TaskProgress } from '../lib/api/types';
  import { app, toBackendError } from '../lib/app.svelte';
  import { formatSize } from '../lib/format';
  import { t } from '../lib/i18n';
  import { Folder } from '../lib/icons';
  import { go } from '../lib/router.svelte';
  import { SplitDraft } from '../lib/split.svelte';
  import { errorText } from '../lib/text';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Dialog from './Dialog.svelte';
  import ErrorState from './ErrorState.svelte';
  import Loader from './Loader.svelte';
  import Notice from './Notice.svelte';
  import OptionalFiles from './OptionalFiles.svelte';
  import PlanView from './PlanView.svelte';
  import Select from './Select.svelte';
  import SplitEditor from './SplitEditor.svelte';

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

  /** Необязательные файлы, которые человек вернул в «один мод». */
  const taken = new SvelteSet<string>();
  /** Разделение папки на моды. null — делить нечего. */
  let draft = $state.raw<SplitDraft | null>(null);
  let splitting = $state(false);

  const root = (value: string) => (value === NONE ? null : value);
  const layout = $derived<LayoutChoice>({
    package_root: root(packageRoot),
    native_root: root(nativeRoot),
    service_files: [...taken].sort(),
  });
  const chosen = $derived(packageRoot !== NONE || nativeRoot !== NONE);
  const modId = $derived(target === NEW ? null : target);
  const filled = $derived(!!version.trim() && (splitting || !!modId || !!name.trim()));
  const ready = $derived(filled && (splitting ? !!draft?.ready : chosen));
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
      if (found.split) {
        draft = new SplitDraft(found);
        // Рядом с файлами игры DLL чаще части одного мода.
        splitting = !found.split.mods.some((m) => m.files.some((f) => f.role === 'package'));
      }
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
    if (installing || !ready) return;
    installing = true;
    progress = null;
    if (splitting) return installMany();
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

  async function installMany() {
    const profile = app.profiles.find((p) => p.id === profileId);
    const mods = draft!.request;
    const request = { mods, version, profileId: profile?.id ?? null };
    const result = await app.act(() => backend.installMods(id, request, (p) => (progress = p)));
    installing = false;
    if (!result) return;
    onclose();
    const { profileError } = result.value;
    if (profileError) {
      const { title, body } = errorText(profileError);
      app.notify(t.import.split.notAdded(mods.length, `${title}. ${body}`), 'error');
    } else {
      const { added, done } = t.import.split;
      app.notify(profile ? added(mods.length, profile.name) : done(mods.length));
    }
    if (profile && !profileError) go('profiles', profile.id);
    else go('mods');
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
      {#if draft}
        <fieldset class="two">
          <legend class="sr-only">{t.import.split.mode}</legend>
          {#each [true, false] as many (many)}
            <label class="mode">
              <input type="radio" name="{formId}-mode" value={many} bind:group={splitting} />
              <span>
                <strong>{many ? t.import.split.many : t.import.split.one}</strong>
                <span class="small muted">
                  {many
                    ? t.import.split.manyHint(archive.split!.mods.filter((m) => !m.loader).length)
                    : t.import.split.oneHint}
                </span>
              </span>
            </label>
          {/each}
        </fieldset>
      {/if}
      <div class="two">
        {#if !splitting}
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
        {/if}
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
        {#if !modId && !splitting}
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
        {#if !splitting}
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
        {/if}
      </div>
      <p id="{formId}-hint" class="small {filled ? 'muted' : 'blocker'}">
        {filled ? t.import.versionHint : t.import.required}
      </p>
      {#if draft && splitting}
        <SplitEditor {draft} />
        {#if draft.ready}
          {const mods = $derived(draft.request)}
          {#key JSON.stringify([mods.map((m) => m.files), profileId])}
            <Loader
              load={() => backend.previewMods(id, mods, profileId === LIBRARY ? null : profileId)}
              rows={1}
            >
              {#snippet children(collisions)}
                <PlanView
                  plan={{ items: [], counts: {}, total: 0, warnings: [], collisions }}
                  modId={id}
                />
              {/snippet}
            </Loader>
          {/key}
        {:else if !draft.chosen.length}
          <p class="small blocker" role="alert">{t.import.split.nothing}</p>
        {/if}
      {:else}
        {#if !archive.recommended}<Notice tone="warning">{t.import.choose}</Notice>{/if}
        <OptionalFiles files={archive.optional} {taken} />
        {#if chosen}
          {#key [packageRoot, nativeRoot, target, profileId, ...taken].join('\n')}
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
      {/if}
    </form>
  {/if}
  {#snippet footer()}
    <Button onclick={close}>{installing ? t.import.cancel : t.common.cancel}</Button>
    {#if archive && !installing}
      <Button
        variant="primary"
        disabled={!ready}
        onclick={() => (document.getElementById(formId) as HTMLFormElement).requestSubmit()}
      >
        {splitting && draft ? t.import.split.confirm(draft.chosen.length) : t.import.confirm}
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
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
  }
  .mode {
    grid-template-columns: auto 1fr;
    gap: var(--s3);
    align-items: start;
    padding: var(--s3);
    border: 1px solid var(--line-strong);
    border-radius: var(--r-control);
    cursor: pointer;
  }
  .mode:has(:checked) {
    border-color: var(--gold);
    background: var(--gold-wash);
  }
  .mode input {
    width: 20px;
    height: 20px;
    accent-color: var(--gold);
  }
  .mode .small {
    display: block;
  }
  progress {
    width: 100%;
    accent-color: var(--gold);
  }
</style>
